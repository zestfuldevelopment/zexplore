//! What Git recorded, read without running anything that the repository supplies.
//!
//! A repository's own settings can name commands. `core.fsmonitor` runs on almost every call, and
//! a clean filter runs when Git compares file contents. So this module turns the first off, never
//! asks Git to look at a file, and compares contents itself. It never fetches or writes.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use super::read;
use super::scope::Scope;
use crate::budget::Budget;
use crate::snapshot::{Base, Sha256};

pub(crate) const LINK: &str = "120000";
pub(crate) const SUBMODULE: &str = "160000";
const EXECUTABLE: &str = "100755";

/// Git could not answer. The text is for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitError(pub String);

/// What a tree or the Git index holds at one path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub mode: String,
    pub object: String,
}

impl Recorded {
    pub fn is_executable(&self) -> bool {
        self.mode == EXECUTABLE
    }
}

pub(crate) type Tree = BTreeMap<String, Recorded>;

/// The commit that is checked out, and where Git keeps what goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub object_format: String,
    /// `None` before the first commit.
    pub base: Option<Base>,
    index: PathBuf,
    pub exclude: PathBuf,
}

/// What the user, the machine or the repository set for Git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub ignore_case: bool,
    /// Whether Git makes links, and not files that hold the target.
    pub links: bool,
    /// Whether the executable bit counts.
    pub executable: bool,
    /// Whether line endings are converted in files without an attribute that decides it.
    pub converts: bool,
}

/// The paths of a tree or of the Git index, in one scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recording {
    pub tree: Tree,
    /// Paths with a merge conflict.
    pub unmerged: BTreeSet<String>,
    /// Paths that a sparse checkout leaves out of the worktree.
    pub sparse: BTreeSet<String>,
    /// Recorded paths that are not UTF-8 or contain a line break.
    pub unsupported: Vec<String>,
}

/// What Git recorded in one scope, with what shows later that it still holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub head: Head,
    pub commit: Arc<Recording>,
    pub index: Arc<Recording>,
    pub settings: Settings,
    /// Of the bytes of the Git index file. `None` if it could not be read or is missing.
    index_digest: Option<Sha256>,
}

pub(crate) struct Git<'a> {
    pub root: &'a Path,
    pub budget: Option<&'a Budget>,
}

impl Git<'_> {
    pub fn is_worktree_root(&self) -> bool {
        self.line(&["rev-parse", "--is-inside-work-tree", "--show-prefix"])
            .is_ok_and(|answer| answer == "true")
    }

    fn command(&self) -> Command {
        let mut command = Command::new("git");
        // A caller's GIT_DIR and the like would point at another repository.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .args(["--no-optional-locks", "--literal-pathspecs"])
            .args(["-c", "core.fsmonitor=false", "-c", "protocol.allow=never"])
            .arg("-C")
            .arg(self.root)
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let out = capture(self.command().args(args), self.budget, None)
            .map_err(|e| GitError(format!("git {}: {e}", args[0])))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let error = String::from_utf8_lossy(&out.stderr);
        Err(GitError(format!("git {}: {}", args[0], error.trim())))
    }

    fn line(&self, args: &[&str]) -> Result<String, GitError> {
        let out = String::from_utf8(self.run(args)?)
            .map_err(|_| GitError(format!("git {}: not UTF-8", args[0])))?;
        Ok(out.trim_end_matches(['\n', '\r']).into())
    }

    /// The commit that is checked out, or `None` before the first one.
    pub fn head_commit(&self) -> Result<Option<String>, GitError> {
        match self.line(&["rev-parse", "--quiet", "--verify", "HEAD^{commit}"]) {
            Ok(commit) => Ok(Some(commit)),
            Err(_) if self.is_unborn() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether HEAD names a branch without a commit. A broken repository is something else.
    fn is_unborn(&self) -> bool {
        self.line(&["symbolic-ref", "--quiet", "HEAD"])
            .is_ok_and(|branch| {
                let args = ["show-ref", "--verify", "--quiet", &branch];
                self.run(&args).is_err()
            })
    }

    /// Fails if `root` is not the top of a worktree, because paths would then be wrong.
    pub fn head(&self) -> Result<Head, GitError> {
        let places = ["--show-cdup", "--show-object-format", "--git-path", "index"];
        let mut args = vec!["rev-parse"];
        args.extend(places);
        args.extend(["--git-path", "info/exclude"]);
        let without = args.len();
        args.extend(["HEAD^{commit}", "HEAD^{tree}"]);
        let out = match self.line(&args) {
            Ok(out) => out,
            Err(_) if self.is_unborn() => self.line(&args[..without])?,
            Err(error) => return Err(error),
        };
        let lines: Vec<&str> = out.split('\n').collect();
        let (up, object_format, index, exclude, base) = match lines[..] {
            [up, format, index, exclude] => (up, format, index, exclude, None),
            [up, format, index, exclude, revision, tree_id] => {
                let base = Base {
                    revision: revision.into(),
                    tree_id: tree_id.into(),
                    object_format: format.into(),
                };
                (up, format, index, exclude, Some(base))
            }
            _ => return Err(GitError("unexpected rev-parse output".into())),
        };
        if !up.is_empty() {
            return Err(GitError("not the top of the worktree".into()));
        }
        Ok(Head {
            object_format: object_format.into(),
            base,
            index: self.root.join(index),
            exclude: self.root.join(exclude),
        })
    }

    /// What Git recorded in `scope`. Of `known`, it uses again what cannot have changed: the paths
    /// of the same tree, and those of a Git index file with the same bytes.
    pub fn facts(&self, scope: &Scope, known: Option<&Facts>) -> Result<Facts, GitError> {
        let (head, settings) = std::thread::scope(|scope| {
            let settings = scope.spawn(|| self.settings());
            (self.head(), settings.join().expect("it does not panic"))
        });
        let (head, settings) = (head?, settings?);
        let known = known.filter(|known| known.head.object_format == head.object_format);
        let tree_id = |head: &Head| head.base.as_ref().map(|base| base.tree_id.clone());
        let commit = match (known, tree_id(&head)) {
            (Some(known), tree) if tree_id(&known.head) == tree => known.commit.clone(),
            (_, None) => Arc::default(),
            (_, Some(tree)) => {
                self.recording(scope, &["ls-tree", "-r", "-z", "--full-tree", &tree])?
            }
        };
        let index_digest = digest_of(&head.index);
        let same_index =
            |known: &&Facts| index_digest.is_some() && known.index_digest == index_digest;
        let index = match known.filter(same_index) {
            Some(known) => known.index.clone(),
            None => self.recording(scope, &["ls-files", "-s", "-t", "-z"])?,
        };
        Ok(Facts {
            head,
            commit,
            index,
            settings,
            index_digest,
        })
    }

    /// Whether HEAD and the Git index are still the ones that `facts` came from.
    pub fn still_hold(&self, facts: &Facts) -> bool {
        self.head().is_ok_and(|head| head == facts.head)
            && digest_of(&facts.head.index) == facts.index_digest
    }

    /// Reads the output of `ls-tree` (`<mode> <type> <object>\t<path>`) or of `ls-files`
    /// (`<tag> <mode> <object> <stage>\t<path>`).
    fn recording(&self, scope: &Scope, args: &[&str]) -> Result<Arc<Recording>, GitError> {
        let is_tree = args[0] == "ls-tree";
        let mut args = args.to_vec();
        args.push("--");
        let starts = scope.starts().unwrap_or_default();
        args.extend(starts.iter().map(String::as_str));
        let mut recording = Recording::default();
        for record in self.run(&args)?.split(|b| *b == 0) {
            if record.is_empty() {
                continue;
            }
            let (facts, path) = split(record)?;
            let (tag, mode, object, stage) = match facts[..] {
                [mode, _, object] if is_tree => ("H", mode, object, "0"),
                [tag, mode, object, stage] if !is_tree => (tag, mode, object, stage),
                _ => return Err(GitError(format!("unexpected {} output", args[0]))),
            };
            match std::str::from_utf8(path) {
                Ok(path) if !path.contains('\n') => {
                    if stage != "0" {
                        recording.unmerged.insert(path.into());
                    }
                    if tag == "S" {
                        recording.sparse.insert(path.into());
                    }
                    let (mode, object) = (mode.into(), object.into());
                    let recorded = Recorded { mode, object };
                    recording.tree.insert(path.into(), recorded);
                }
                _ => {
                    let path = String::from_utf8_lossy(path).into_owned();
                    recording.unsupported.push(path);
                }
            }
        }
        Ok(Arc::new(recording))
    }

    fn settings(&self) -> Result<Settings, GitError> {
        let names = r"^core\.(ignorecase|symlinks|filemode|autocrlf)$";
        let args = ["config", "-z", "--get-regexp", names];
        let failed = |e: io::Error| GitError(format!("git config: {e}"));
        let out = capture(self.command().args(args), self.budget, None).map_err(failed)?;
        // 1 means that none is set.
        if !matches!(out.status.code(), Some(0 | 1)) {
            let error = String::from_utf8_lossy(&out.stderr);
            return Err(GitError(format!("git config: {}", error.trim())));
        }
        let mut settings = Settings {
            ignore_case: false,
            links: true,
            executable: true,
            converts: false,
        };
        // `<name>\n<value>`, or only the name, which means true. The last one counts.
        for record in String::from_utf8_lossy(&out.stdout).split_terminator('\0') {
            let (name, value) = record.split_once('\n').unwrap_or((record, "true"));
            let value = value.to_lowercase();
            let on = !matches!(value.as_str(), "" | "false" | "no" | "off" | "0");
            match name {
                "core.ignorecase" => settings.ignore_case = on,
                "core.symlinks" => settings.links = on,
                "core.filemode" => settings.executable = on,
                "core.autocrlf" => settings.converts = on,
                _ => {}
            }
        }
        Ok(settings)
    }

    /// The attributes that make Git convert these files, as `path -> name -> value`. It reads
    /// `.gitattributes` and runs no filter.
    pub fn attributes(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>, GitError> {
        let failed = |e: io::Error| GitError(format!("git check-attr: {e}"));
        let names = ["text", "eol", "crlf", "filter", "ident"];
        let mut command = self.command();
        command
            .args(["check-attr", "-z", "--stdin"])
            .args(names)
            .arg("working-tree-encoding");
        let request = paths.join("\0") + "\0";
        let out = capture(&mut command, self.budget, Some(request)).map_err(failed)?;
        if !out.status.success() {
            return Err(GitError("git check-attr failed".into()));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let fields: Vec<&str> = text.split_terminator('\0').collect();
        let mut attributes = BTreeMap::<String, BTreeMap<String, String>>::new();
        for field in fields.as_chunks::<3>().0 {
            let of = attributes.entry(field[0].into()).or_default();
            of.insert(field[1].into(), field[2].into());
        }
        Ok(attributes)
    }
}

/// Reads both pipes while checking the deadline. On a timeout, reap this command before returning.
fn capture(
    command: &mut Command,
    budget: Option<&Budget>,
    input: Option<String>,
) -> io::Result<Output> {
    if budget.is_none() && input.is_none() {
        return command.output();
    }
    if budget.is_some_and(|budget| budget.stop().is_some()) {
        return Err(io::ErrorKind::TimedOut.into());
    }
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    std::thread::scope(|scope| {
        // Git can fill an output pipe while it still reads the input.
        let write = input.map(|text| {
            let mut stdin = child.stdin.take().expect("stdin is piped");
            scope.spawn(move || stdin.write_all(text.as_bytes()))
        });
        let (closed, pipes) = mpsc::channel();
        let stdout_closed = closed.clone();
        let stdout = scope.spawn(move || read_pipe(stdout, stdout_closed));
        let stderr = scope.spawn(move || read_pipe(stderr, closed));
        let status = wait_for(&mut child, budget, pipes);
        if status.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let status = status?;
        if let Some(write) = write {
            let written = write.join().expect("the writer returns");
            if status.success() {
                written?;
            }
        }
        Ok(Output {
            status,
            stdout: stdout.join().expect("stdout returns")?,
            stderr: stderr.join().expect("stderr returns")?,
        })
    })
}

fn read_pipe(mut pipe: impl Read, closed: mpsc::Sender<()>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let result = pipe.read_to_end(&mut bytes);
    drop(pipe);
    let _ = closed.send(());
    result.map(|_| bytes)
}

fn wait_for(
    child: &mut Child,
    budget: Option<&Budget>,
    pipes: mpsc::Receiver<()>,
) -> io::Result<ExitStatus> {
    let Some(budget) = budget else {
        return child.wait();
    };
    let mut open = 2;
    while open > 0 {
        if budget.stop().is_some() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match pipes.recv_timeout(budget.remaining(Duration::from_millis(5))) {
            Ok(()) => open -= 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
    // Both readers usually finish just before Git can be reaped. Give that
    // short gap a few quick checks while backing off if output closed early.
    let mut interval = Duration::from_micros(100);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if budget.stop().is_some() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(budget.remaining(interval));
        interval = (interval * 2).min(Duration::from_millis(5));
    }
}

fn digest_of(path: &Path) -> Option<Sha256> {
    Some(read::sha256(&std::fs::read(path).ok()?))
}

fn split(record: &[u8]) -> Result<(Vec<&str>, &[u8]), GitError> {
    let tab = record.iter().position(|b| *b == b'\t');
    let facts = tab.and_then(|at| std::str::from_utf8(&record[..at]).ok());
    match (tab, facts) {
        (Some(at), Some(facts)) => Ok((facts.split_whitespace().collect(), &record[at + 1..])),
        _ => Err(GitError("unexpected git output".into())),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn exp_res_004_a_git_command_cannot_wait_past_the_deadline() {
        for script in ["exec sleep 10", "exec 1>&- 2>&-; exec sleep 10"] {
            let now = std::time::Instant::now();
            let budget = Budget::until(Some(now + Duration::from_millis(100)));
            let error =
                capture(Command::new("sh").args(["-c", script]), Some(&budget), None).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{script}");
            assert!(now.elapsed() < Duration::from_secs(5), "{script}");
        }
    }

    #[test]
    fn exp_res_004_reaps_the_exit_status_after_both_pipes_close() {
        let budget = Budget::until(Some(std::time::Instant::now() + Duration::from_secs(5)));
        let output = capture(
            Command::new("sh").args(["-c", "exec 1>&- 2>&-; sleep 0.02; exit 7"]),
            Some(&budget),
            None,
        )
        .unwrap();
        assert_eq!(output.status.code(), Some(7));
        assert!(output.stdout.is_empty());
        assert!(output.stderr.is_empty());
    }
}
