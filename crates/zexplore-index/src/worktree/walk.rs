//! Listing the files in scope. Names come from the directory listing and never from a guess, so
//! `Readme` and `README` stay apart even where the filesystem would open either.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::git::{SUBMODULE, Tree};
use super::scope::Scope;
use super::{Limit, Skipped, Why, read};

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
    pub ignored: Vec<Ignored>,
}

/// An ignored file, or a directory that was not entered because it is ignored.
#[derive(Clone, Debug)]
pub(crate) struct Ignored {
    pub path: String,
    is_directory: bool,
}

/// Whether there is an ignored file at all. An empty directory is none.
pub(crate) fn any_file(ignored: &[Ignored], root: &Path) -> bool {
    if ignored.iter().any(|i| !i.is_directory) {
        return true;
    }
    let found = AtomicBool::new(false);
    in_parallel(ignored, 64, |part| {
        for directory in part {
            if found.load(Ordering::Relaxed) {
                return;
            }
            if holds_a_file(&root.join(&directory.path)) {
                found.store(true, Ordering::Relaxed);
            }
        }
    });
    found.into_inner()
}

/// The rules of one `.gitignore`, for paths below its directory, and those that it can override.
struct Rules {
    directory: String,
    matcher: Gitignore,
    above: Option<Arc<Rules>>,
}

/// A directory that is still to be listed.
struct Place {
    directory: String,
    /// Whether a rule matches it or a directory above. Tracked files in it count all the same.
    ignored: bool,
    rules: Arc<Rules>,
}

struct Walker<'a> {
    root: &'a Path,
    grant: &'a Scope,
    tracked: &'a Tree,
    /// Whether ignore rules match without regard to case, as Git is set to.
    ignore_case: bool,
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
    ignore_case: bool,
    limit: &Limit,
) -> Walk {
    let walker = Walker {
        root,
        grant,
        tracked,
        ignore_case,
    };
    let top = || Place {
        directory: String::new(),
        ignored: false,
        rules: Arc::new(Rules {
            directory: String::new(),
            matcher: matcher(outer_rules, ignore_case),
            above: None,
        }),
    };
    let (mut walk, mut places) = (Walk::default(), Vec::new());
    match scope.starts() {
        None => places.push(top()),
        Some(starts) => {
            for start in starts {
                walker.start(top(), start, &mut walk, &mut places);
            }
        }
    }
    // One level of directories at a time, shared among threads if there are many.
    while !places.is_empty() {
        let parts = in_parallel(&places, 64, |part| {
            let (mut walk, mut below) = (Walk::default(), Vec::new());
            for place in part.iter().take_while(|_| !limit.is_over()) {
                walker.directory(place, &mut walk, &mut below);
            }
            (walk, below)
        });
        places.clear();
        for (part, below) in parts {
            walk.found.extend(part.found);
            walk.skipped.extend(part.skipped);
            walk.ignored.extend(part.ignored);
            places.extend(below);
        }
    }
    walk
}

/// Applies `work` to parts of `items`, in order, on up to eight threads. Fewer than `few` items
/// are not worth a thread.
pub(crate) fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    few: usize,
    work: impl Fn(&[T]) -> R + Sync,
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    if threads == 1 || items.len() < few {
        return vec![work(items)];
    }
    std::thread::scope(|scope| {
        let work = &work;
        let parts: Vec<_> = items
            .chunks(items.len().div_ceil(threads))
            .map(|part| scope.spawn(move || work(part)))
            .collect();
        let done = parts.into_iter();
        done.map(|part| part.join().expect("the work does not panic"))
            .collect()
    })
}

fn matcher(rules: &str, ignore_case: bool) -> Gitignore {
    let mut builder = GitignoreBuilder::new("");
    builder
        .case_insensitive(ignore_case)
        .expect("the setting is always accepted");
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

fn holds(entries: &[fs::DirEntry], name: &str) -> bool {
    let is = |entry: &fs::DirEntry| entry.file_name().eq_ignore_ascii_case(name);
    entries.iter().any(is)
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

    /// Reads the `.gitignore` of a directory, if the caller may see it. Git does not follow a link
    /// there, and neither does this.
    fn rules_in(&self, directory: &str, above: &Arc<Rules>) -> Option<Arc<Rules>> {
        let path = join(directory, ".gitignore");
        if !self.grant.contains(&path) {
            return None;
        }
        let mut bytes = Vec::new();
        let mut file = read::open(&self.on_disk(&path)).ok()?;
        std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
        Some(Arc::new(Rules {
            directory: directory.into(),
            matcher: matcher(&String::from_utf8_lossy(&bytes), self.ignore_case),
            above: Some(above.clone()),
        }))
    }

    /// Goes down to a path of the scope, one listed name at a time. A link on the way is not
    /// followed, so there is nothing at the path then. A directory that cannot be listed does not
    /// show that the path is absent.
    fn start(&self, mut place: Place, start: &str, walk: &mut Walk, below: &mut Vec<Place>) {
        let mut names = start.split('/').peekable();
        while let Some(name) = names.next() {
            let Ok(entries) = self.entries(&place.directory) else {
                walk.found.push((start.into(), Kind::Unlisted));
                return;
            };
            if !place.directory.is_empty() && holds(&entries, ".git") {
                let (path, why) = (start.into(), Why::NestedRepository);
                walk.skipped.push(Skipped { path, why });
                return;
            }
            if let Some(rules) = self.rules_in(&place.directory, &place.rules) {
                place.rules = rules;
            }
            let Some(entry) = entries.iter().find(|entry| entry.file_name() == name) else {
                return;
            };
            if names.peek().is_none() {
                return self.entry(&place, name, entry, walk, below);
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {}
                Ok(_) => return,
                Err(_) => {
                    walk.found.push((start.into(), Kind::Unlisted));
                    return;
                }
            }
            let path = join(&place.directory, name);
            place.ignored |= is_ignored(&place.rules, &path, true);
            place.directory = path;
        }
    }

    /// Everything in a directory, or an error if any of it could not be listed.
    fn entries(&self, directory: &str) -> std::io::Result<Vec<fs::DirEntry>> {
        fs::read_dir(self.on_disk(directory))?.collect()
    }

    fn is_submodule(&self, path: &str) -> bool {
        let recorded = self.tracked.get(path);
        recorded.is_some_and(|recorded| recorded.mode == SUBMODULE)
    }

    fn tracks_below(&self, path: &str) -> bool {
        let below = format!("{path}/");
        let next = self.tracked.range(below.clone()..).next();
        next.is_some_and(|(tracked, _)| tracked.starts_with(&below))
    }

    fn directory(&self, place: &Place, walk: &mut Walk, below: &mut Vec<Place>) {
        let directory = place.directory.as_str();
        let Ok(entries) = self.entries(directory) else {
            walk.found.push((directory.into(), Kind::Unlisted));
            return;
        };
        if !directory.is_empty() && holds(&entries, ".git") {
            let (path, why) = (directory.into(), Why::NestedRepository);
            walk.skipped.push(Skipped { path, why });
            return;
        }
        let own = holds(&entries, ".gitignore").then(|| self.rules_in(directory, &place.rules));
        let place = Place {
            directory: directory.into(),
            ignored: place.ignored,
            rules: own.flatten().unwrap_or_else(|| place.rules.clone()),
        };
        for entry in &entries {
            match entry.file_name().to_str() {
                Some(name) if name.eq_ignore_ascii_case(".git") => {}
                Some(name) if !name.contains('\n') => self.entry(&place, name, entry, walk, below),
                _ => {
                    let path = join(directory, &entry.file_name().to_string_lossy());
                    let why = Why::UnsupportedName;
                    walk.skipped.push(Skipped { path, why });
                }
            }
        }
    }

    fn entry(
        &self,
        place: &Place,
        name: &str,
        entry: &fs::DirEntry,
        walk: &mut Walk,
        below: &mut Vec<Place>,
    ) {
        let path = join(&place.directory, name);
        let Ok(kind) = entry.file_type() else {
            walk.found.push((path, Kind::File));
            return;
        };
        let ignored = place.ignored || is_ignored(&place.rules, &path, kind.is_dir());
        // On Windows a junction counts as a link here, so it is not entered either.
        if kind.is_dir() {
            if self.is_submodule(&path) {
                walk.found.push((path, Kind::Submodule));
            } else if ignored && !self.tracks_below(&path) {
                let is_directory = true;
                walk.ignored.push(Ignored { path, is_directory });
            } else {
                below.push(Place {
                    directory: path,
                    ignored,
                    rules: place.rules.clone(),
                });
            }
        } else if ignored && !self.tracked.contains_key(&path) {
            let is_directory = false;
            walk.ignored.push(Ignored { path, is_directory });
        } else if kind.is_symlink() {
            walk.found.push((path, Kind::Link));
        } else if kind.is_file() {
            walk.found.push((path, Kind::File));
        } else {
            let why = Why::NotAFile;
            walk.skipped.push(Skipped { path, why });
        }
    }
}

/// The last matching rule of the deepest `.gitignore` that has one decides.
fn is_ignored(rules: &Arc<Rules>, path: &str, is_directory: bool) -> bool {
    let mut next = Some(rules);
    while let Some(rules) = next {
        if let Some(below) = path.strip_prefix(rules.directory.as_str()) {
            let below = below.trim_start_matches('/');
            let found = rules.matcher.matched(below, is_directory);
            if !found.is_none() {
                return found.is_ignore();
            }
        }
        next = rules.above.as_ref();
    }
    false
}
