//! Reads committed blobs. Attributes such as eol or export-ignore never apply,
//! because no checkout or archive is involved.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::Result;

pub enum Entry {
    File {
        path: String,
        bytes: Vec<u8>,
        executable: bool,
    },
    Symlink {
        path: String,
    },
    Submodule {
        path: String,
    },
}

fn git(repo: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

/// Every entry below `subdir` at `commit`, with paths relative to `subdir`.
pub fn entries(repo: &Path, commit: &str, subdir: Option<&str>) -> Result<Vec<Entry>> {
    if commit.len() < 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{commit:?} is not a full commit id"));
    }
    let tree = match subdir {
        Some(dir) => format!("{commit}:{dir}"),
        None => format!("{commit}^{{tree}}"),
    };
    let listing = git(repo)
        .args(["ls-tree", "-r", "-z", "--full-tree", &tree])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !listing.status.success() {
        return Err(format!(
            "git ls-tree {tree}: {}",
            String::from_utf8_lossy(&listing.stderr).trim()
        ));
    }
    let mut listed = Vec::new();
    for record in listing.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let record =
            std::str::from_utf8(record).map_err(|_| "a tracked path is not UTF-8".to_string())?;
        let (meta, path) = record.split_once('\t').ok_or("unexpected ls-tree output")?;
        let mut meta = meta.split(' ');
        let (mode, _kind, id) = (meta.next(), meta.next(), meta.next());
        listed.push((
            mode.ok_or("unexpected ls-tree output")?.to_string(),
            id.ok_or("unexpected ls-tree output")?.to_string(),
            path.to_string(),
        ));
    }

    let mut child = git(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    let mut ask = child.stdin.take().expect("piped");
    let mut answer = BufReader::new(child.stdout.take().expect("piped"));
    let io = |e: std::io::Error| format!("git cat-file: {e}");
    let mut out = Vec::with_capacity(listed.len());
    for (mode, id, path) in listed {
        match mode.as_str() {
            "120000" => out.push(Entry::Symlink { path }),
            "160000" => out.push(Entry::Submodule { path }),
            _ => {
                writeln!(ask, "{id}").map_err(io)?;
                ask.flush().map_err(io)?;
                let mut header = String::new();
                answer.read_line(&mut header).map_err(io)?;
                let size: usize = header
                    .trim_end()
                    .rsplit(' ')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("{path}: object {id} is not in this clone"))?;
                let mut bytes = vec![0; size + 1];
                answer.read_exact(&mut bytes).map_err(io)?;
                bytes.pop();
                out.push(Entry::File {
                    path,
                    bytes,
                    executable: mode == "100755",
                });
            }
        }
    }
    drop(ask);
    child.wait().map_err(io)?;
    Ok(out)
}

/// Turns a directory into a repository with one commit and no remote. The
/// identity and date are fixed, so equal files give an equal commit.
pub fn commit_all(dir: &Path) -> Result<()> {
    let run = |args: &[&str]| -> Result<()> {
        let mut cmd = git(dir);
        for who in ["AUTHOR", "COMMITTER"] {
            cmd.env(format!("GIT_{who}_NAME"), "corpus")
                .env(format!("GIT_{who}_EMAIL"), "corpus@example.invalid")
                .env(format!("GIT_{who}_DATE"), "2000-01-01T00:00:00Z");
        }
        let out = cmd
            .args(args)
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "git {}: {}",
                args[0],
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    };
    run(&["init", "-q", "--template=", "--initial-branch=main"])?;
    // Overrides the repository's own attributes, which could rewrite bytes.
    let info = dir.join(".git/info");
    std::fs::create_dir_all(&info)
        .and_then(|()| std::fs::write(info.join("attributes"), "* -text -filter -ident\n"))
        .map_err(|e| format!("{}: {e}", info.display()))?;
    run(&["add", "--all", "--force", "."])?;
    run(&[
        "commit",
        "-q",
        "--no-verify",
        "--allow-empty",
        "-m",
        "Corpus snapshot",
    ])
}

/// True when `dir` is inside a repository. Unclear answers count as true.
pub fn inside_repository(dir: &Path) -> Result<bool> {
    let out = git(dir)
        .env("LC_ALL", "C")
        .args(["rev-parse", "--git-dir"])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    let refused = String::from_utf8_lossy(&out.stderr).contains("not a git repository");
    Ok(out.status.success() || !refused)
}
