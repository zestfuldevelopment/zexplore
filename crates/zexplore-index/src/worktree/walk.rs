//! Listing the files in scope. Names come from the directory listing and never from a guess, so
//! `Readme` and `README` stay apart even where the filesystem would open either.
use std::fs;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::git::{SUBMODULE, Tree};
use super::scope::Scope;
use super::{Skipped, Why, read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Link,
    Submodule,
    /// A directory that could not be listed.
    Unlisted,
}

#[derive(Debug, Default)]
pub(crate) struct Walk {
    pub found: Vec<(String, Kind)>,
    pub skipped: Vec<Skipped>,
    /// Whether an ignored file lies in scope.
    pub ignored: bool,
}

/// The rules of one `.gitignore`, for paths below its directory.
struct Rules {
    directory: String,
    matcher: Gitignore,
}

struct Walker<'a> {
    root: &'a Path,
    grant: &'a Scope,
    tracked: &'a Tree,
    rules: Vec<Rules>,
    walk: Walk,
}

/// Lists the regular files, links and submodules in `scope`: every tracked one, and every other
/// one that is not ignored. No link is followed. Ignore files outside the grant are not read.
/// `outer_rules` come from outside the worktree and have the lowest priority.
pub(crate) fn walk(
    root: &Path,
    grant: &Scope,
    scope: &Scope,
    tracked: &Tree,
    outer_rules: &str,
) -> Walk {
    let mut walker = Walker {
        root,
        grant,
        tracked,
        rules: vec![Rules {
            directory: String::new(),
            matcher: matcher(outer_rules),
        }],
        walk: Walk::default(),
    };
    match scope.starts() {
        None => walker.directory("", false),
        Some(starts) => {
            for start in starts {
                walker.start(start);
                walker.rules.truncate(1);
            }
        }
    }
    walker.walk
}

fn matcher(rules: &str) -> Gitignore {
    let mut builder = GitignoreBuilder::new("");
    for line in rules.trim_start_matches('\u{feff}').lines() {
        // Git skips a pattern that it cannot read, and so does this.
        let _ = builder.add_line(None, line);
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.into()
    } else {
        format!("{directory}/{name}")
    }
}

/// Whether a directory holds any file at all. It stops at the first one.
fn holds_a_file(directory: &Path) -> bool {
    let Ok(entries) = fs::read_dir(directory) else {
        return true;
    };
    entries.flatten().any(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => holds_a_file(&entry.path()),
        _ => true,
    })
}

impl Walker<'_> {
    fn on_disk(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn skip(&mut self, path: String, why: Why) {
        self.walk.skipped.push(Skipped { path, why });
    }

    fn is_ignored(&self, path: &str, is_directory: bool) -> bool {
        let matched = self.rules.iter().rev().find_map(|rules| {
            let below = path.strip_prefix(rules.directory.as_str())?;
            let found = rules
                .matcher
                .matched(below.trim_start_matches('/'), is_directory);
            (!found.is_none()).then(|| found.is_ignore())
        });
        matched.unwrap_or(false)
    }

    /// Reads the `.gitignore` of a directory, if the caller may see it. Git does not follow a link
    /// there, and neither does this.
    fn add_rules(&mut self, directory: &str) {
        let path = join(directory, ".gitignore");
        if !self.grant.contains(&path) {
            return;
        }
        let Ok(mut file) = read::open(&self.on_disk(&path)) else {
            return;
        };
        let mut bytes = Vec::new();
        if std::io::Read::read_to_end(&mut file, &mut bytes).is_ok() {
            self.rules.push(Rules {
                directory: directory.into(),
                matcher: matcher(&String::from_utf8_lossy(&bytes)),
            });
        }
    }

    /// Goes down to a path of the scope, one listed name at a time. A link on the way is not
    /// followed, so there is nothing at the path then.
    fn start(&mut self, start: &str) {
        let (mut directory, mut ignored) = (String::new(), false);
        let mut names = start.split('/').peekable();
        while let Some(name) = names.next() {
            self.add_rules(&directory);
            let Ok(entries) = fs::read_dir(self.on_disk(&directory)) else {
                return;
            };
            let Some(entry) = entries.flatten().find(|entry| entry.file_name() == name) else {
                return;
            };
            if names.peek().is_none() {
                return self.entry(&directory, name, &entry, ignored);
            }
            let path = join(&directory, name);
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || self.is_repository(&path) {
                return;
            }
            ignored = ignored || self.is_ignored(&path, true);
            directory = path;
        }
    }

    fn is_submodule(&self, path: &str) -> bool {
        let recorded = self.tracked.get(path);
        recorded.is_some_and(|recorded| recorded.mode == SUBMODULE)
    }

    /// Whether a directory below the root has a `.git` of its own.
    fn is_repository(&self, path: &str) -> bool {
        self.is_submodule(path) || fs::symlink_metadata(self.on_disk(path).join(".git")).is_ok()
    }

    fn tracks_below(&self, path: &str) -> bool {
        let below = format!("{path}/");
        let next = self.tracked.range(below.clone()..).next();
        next.is_some_and(|(tracked, _)| tracked.starts_with(&below))
    }

    fn directory(&mut self, directory: &str, ignored: bool) {
        let listed = fs::read_dir(self.on_disk(directory)).and_then(Iterator::collect);
        let Ok(entries): Result<Vec<_>, _> = listed else {
            self.walk.found.push((directory.into(), Kind::Unlisted));
            return;
        };
        let holds = |wanted: &str| {
            let is = |entry: &fs::DirEntry| entry.file_name().eq_ignore_ascii_case(wanted);
            entries.iter().any(is)
        };
        if !directory.is_empty() && holds(".git") {
            self.skip(directory.into(), Why::NestedRepository);
            return;
        }
        let depth = self.rules.len();
        if holds(".gitignore") {
            self.add_rules(directory);
        }
        for entry in entries {
            match entry.file_name().to_str() {
                Some(name) if name.eq_ignore_ascii_case(".git") => {}
                Some(name) if !name.contains('\n') => {
                    self.entry(directory, name, &entry, ignored);
                }
                _ => {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    self.skip(join(directory, &name), Why::UnsupportedName);
                }
            }
        }
        self.rules.truncate(depth);
    }

    fn entry(&mut self, directory: &str, name: &str, entry: &fs::DirEntry, ignored: bool) {
        let path = join(directory, name);
        let Ok(kind) = entry.file_type() else {
            self.walk.found.push((path, Kind::File));
            return;
        };
        let ignored = ignored || self.is_ignored(&path, kind.is_dir());
        // On Windows a junction counts as a link here, so it is not entered either.
        if kind.is_dir() {
            if self.is_submodule(&path) {
                self.walk.found.push((path, Kind::Submodule));
            } else if ignored && !self.tracks_below(&path) {
                self.walk.ignored |= self.walk.ignored || holds_a_file(&self.on_disk(&path));
            } else {
                self.directory(&path, ignored);
            }
        } else if ignored && !self.tracked.contains_key(&path) {
            self.walk.ignored = true;
        } else if kind.is_symlink() {
            self.walk.found.push((path, Kind::Link));
        } else if kind.is_file() {
            self.walk.found.push((path, Kind::File));
        } else {
            self.skip(path, Why::NotAFile);
        }
    }
}
