//! What Git recorded, read without running anything that the repository supplies.
//!
//! A repository's own settings can name commands. `core.fsmonitor` runs on almost every call, and
//! a clean filter runs when Git compares file contents. So this module turns the first off, never
//! asks Git to look at a file, and compares contents itself. It never fetches or writes.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::SystemTime;

use super::scope::Scope;
use super::stamp::Stamp;
use crate::snapshot::Base;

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
    /// `None` if there is no index file.
    index_stamp: Option<Stamp>,
    /// Whether an equal stamp later means the same index.
    settled: bool,
}

pub(crate) struct Git<'a> {
    pub root: &'a Path,
}

impl Git<'_> {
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
        let out = self
            .command()
            .args(args)
            .output()
            .map_err(|e| GitError(format!("git does not start: {e}")))?;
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
    /// of the same tree, and those of a Git index file that nobody touched.
    pub fn facts(&self, scope: &Scope, known: Option<&Facts>) -> Result<Facts, GitError> {
        let now = SystemTime::now();
        let head = self.head()?;
        let known = known.filter(|known| known.head.object_format == head.object_format);
        let tree_id = |head: &Head| head.base.as_ref().map(|base| base.tree_id.clone());
        let commit = match (known, tree_id(&head)) {
            (Some(known), tree) if tree_id(&known.head) == tree => known.commit.clone(),
            (_, None) => Arc::default(),
            (_, Some(tree)) => {
                self.recording(scope, &["ls-tree", "-r", "-z", "--full-tree", &tree])?
            }
        };
        let index_stamp = Stamp::of_path(&head.index);
        let same_index = |known: &&Facts| known.settled && known.index_stamp == index_stamp;
        let index = match known.filter(same_index) {
            Some(known) => known.index.clone(),
            None => self.recording(scope, &["ls-files", "-s", "-t", "-z"])?,
        };
        Ok(Facts {
            settled: index_stamp
                .as_ref()
                .is_some_and(|stamp| stamp.is_settled(now)),
            head,
            commit,
            index,
            index_stamp,
        })
    }

    /// Whether HEAD and the Git index are still the ones that `facts` came from.
    pub fn still_hold(&self, facts: &Facts) -> bool {
        self.head().is_ok_and(|head| head == facts.head)
            && Stamp::of_path(&facts.head.index) == facts.index_stamp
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

    /// A true or false setting, or `None` if it is unset or has another value.
    pub fn flag(&self, name: &str) -> Option<bool> {
        let value = self.line(&["config", "--type=bool", "--get", name]).ok()?;
        value.parse().ok()
    }

    pub fn setting(&self, name: &str) -> Option<String> {
        self.line(&["config", "--get", name]).ok()
    }

    /// The attributes that make Git convert these files, as `path -> name -> value`. It reads
    /// `.gitattributes` and runs no filter.
    pub fn attributes(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>, GitError> {
        let failed = |e: std::io::Error| GitError(format!("git check-attr: {e}"));
        let names = ["text", "eol", "crlf", "filter", "ident"];
        let mut child = self
            .command()
            .args(["check-attr", "-z", "--stdin"])
            .args(names)
            .arg("working-tree-encoding")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let mut input = child.stdin.take().expect("stdin is piped");
        let request = paths.join("\0") + "\0";
        // Write from a thread: Git fills its output pipe while it still reads.
        let writer = std::thread::spawn(move || input.write_all(request.as_bytes()));
        let out = child.wait_with_output().map_err(failed)?;
        writer.join().expect("the writer returns").map_err(failed)?;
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

fn split(record: &[u8]) -> Result<(Vec<&str>, &[u8]), GitError> {
    let tab = record.iter().position(|b| *b == b'\t');
    let facts = tab.and_then(|at| std::str::from_utf8(&record[..at]).ok());
    match (tab, facts) {
        (Some(at), Some(facts)) => Ok((facts.split_whitespace().collect(), &record[at + 1..])),
        _ => Err(GitError("unexpected git output".into())),
    }
}
