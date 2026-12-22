//! The files of one worktree: which are in scope, what they contain, and how they compare with the
//! commit under them. See "Snapshot identity" in docs/architecture.md (EXP-FRESH-005).
mod compare;
mod git;
mod read;
mod scope;
mod stamp;
mod walk;

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::snapshot::{Base, ContentState, Sha256, WORKTREE_RULE};
use compare::Compare;
pub use git::GitError;
use git::{Facts, Git, Tree};
pub use scope::{Scope, ScopeError};
use stamp::Stamp;
use walk::Kind;

/// What lies at one path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    File {
        sha256: Sha256,
    },
    /// A symlink or junction, by the digest of its target text. It is not followed.
    Link {
        sha256: Sha256,
    },
    /// Its files are not listed. `None` if nothing is checked out there.
    Submodule {
        commit: Option<String>,
    },
    /// It is there and could not be read, or kept changing.
    Unread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The name is not UTF-8 or contains a line break.
    UnsupportedName,
    /// A Git repository that this one does not record as a submodule.
    NestedRepository,
    /// A pipe, a socket or a device.
    NotAFile,
}

/// Something in scope that is not in the digest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Skipped {
    pub path: String,
    pub why: Why,
}

/// Recorded paths that this filesystem cannot keep apart, or spells in another way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Collision {
    /// The path that Git records and that is not on disk under that name.
    pub recorded: String,
    /// The path on disk that differs only in case or Unicode spelling.
    pub on_disk: String,
}

/// The files in scope at one moment, as far as one pass over them can say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub entries: BTreeMap<String, Entry>,
    pub digest: Sha256,
    pub skipped: Vec<Skipped>,
    pub collisions: Vec<Collision>,
    /// As Git sees it. `None` is unknown.
    pub uncommitted_changes: Option<bool>,
    pub content_state: ContentState,
    /// Only if the whole repository was granted.
    pub base: Option<Base>,
    /// Why Git could not be asked. Tracked files that are also ignored may then be missing.
    pub git_error: Option<GitError>,
}

pub struct Worktree {
    /// The top directory of the worktree.
    pub root: PathBuf,
    /// What the launcher allows. It alone decides whether the base commit is shown.
    pub grant: Scope,
    /// Ignore rules from outside the worktree, in the format of `.gitignore`. zexplore does not
    /// read the user's global ignore file, because it lies outside the grant.
    pub outer_ignore_rules: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListError {
    Scope(ScopeError),
    /// The commit or the Git index kept changing.
    Moving,
}

/// `zexplore-worktree-1` over entries in the byte order of their paths.
pub fn digest(entries: &BTreeMap<String, Entry>) -> Sha256 {
    let mut text = format!("{WORKTREE_RULE}\n");
    for (path, entry) in entries {
        let (kind, value) = match entry {
            Entry::File { sha256 } => ("file", sha256.as_str()),
            Entry::Link { sha256 } => ("link", sha256.as_str()),
            Entry::Submodule { commit } => ("submodule", commit.as_deref().unwrap_or("-")),
            Entry::Unread => ("unread", "-"),
        };
        text += &format!("{kind} {value}  {path}\n");
    }
    read::sha256(text.as_bytes())
}

/// One path as it was read, with what the comparison with Git needs.
#[derive(Clone)]
struct Reading {
    entry: Entry,
    object: Option<String>,
    /// Git's name for the bytes without carriage returns, once it was needed.
    unix_object: Option<String>,
    /// Of a file.
    stamp: Option<Stamp>,
    /// Whether an equal stamp later means equal bytes.
    settled: bool,
}

/// What the last pass over a worktree found. The next one reads only files that may have changed
/// since. Start with an empty one to read every file.
#[derive(Default)]
pub struct Known {
    scope: Option<Scope>,
    facts: Option<Facts>,
    readings: BTreeMap<String, Reading>,
    /// How many files the last pass opened to read their bytes.
    pub files_read: usize,
}

/// How a path differs between two listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Deleted,
}

/// The paths that differ. A file that could not be read counts as changed.
pub fn changes(
    before: &BTreeMap<String, Entry>,
    after: &BTreeMap<String, Entry>,
) -> BTreeMap<String, Change> {
    let gone = before.keys().filter(|path| !after.contains_key(*path));
    let mut changes: BTreeMap<_, _> = gone.map(|path| (path.clone(), Change::Deleted)).collect();
    for (path, entry) in after {
        let change = match before.get(path) {
            None => Change::Added,
            Some(old) if old != entry || *entry == Entry::Unread => Change::Changed,
            Some(_) => continue,
        };
        changes.insert(path.clone(), change);
    }
    changes
}

impl Worktree {
    /// Lists the files in `narrowed`, or in the whole grant, and reads every byte of them.
    pub fn list(&self, narrowed: Option<&[String]>) -> Result<Listing, ListError> {
        self.check(narrowed, &mut Known::default())
    }

    /// Like `list`, but reads only files that may have changed since the pass that filled `known`.
    pub fn check(
        &self,
        narrowed: Option<&[String]>,
        known: &mut Known,
    ) -> Result<Listing, ListError> {
        let scope = match narrowed {
            Some(paths) => self.grant.narrow(paths).map_err(ListError::Scope)?,
            None => self.grant.clone(),
        };
        if known.scope.as_ref() != Some(&scope) {
            *known = Known::default();
            known.scope = Some(scope.clone());
        }
        for _ in 0..3 {
            if let Some(listing) = self.check_once(&scope, known) {
                return Ok(listing);
            }
        }
        Err(ListError::Moving)
    }

    /// `None` if Git's records changed during the pass, because they would not fit the files.
    fn check_once(&self, scope: &Scope, known: &mut Known) -> Option<Listing> {
        let git = Git { root: &self.root };
        // Without this test Git would look for a repository in the directories above.
        let is_git = std::fs::symlink_metadata(self.root.join(".git")).is_ok();
        let facts = is_git.then(|| git.facts(scope, known.facts.as_ref()));
        let (facts, git_error) = match facts {
            Some(Ok(facts)) => (Some(facts), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let format = |facts: &Facts| facts.head.object_format.clone();
        let object_format = facts.as_ref().map(format);
        if object_format != known.facts.as_ref().map(format) {
            // The names that Git gives to contents are other ones now.
            known.readings.clear();
        }
        let nothing = Tree::new();
        let tracked = facts.as_ref().map_or(&nothing, |facts| &facts.index.tree);
        let mut rules = self.outer_ignore_rules.clone();
        if let Some(facts) = facts.as_ref().filter(|_| self.grant.is_whole()) {
            let text = std::fs::read(&facts.head.exclude).unwrap_or_default();
            rules += "\n";
            rules += &String::from_utf8_lossy(&text);
        }
        let walk = walk::walk(&self.root, &self.grant, scope, tracked, &rules);
        let (mut readings, files_read) =
            self.read(&walk.found, object_format.as_deref(), &known.readings);

        let mut listing = Listing {
            digest: read::sha256(b""),
            entries: BTreeMap::new(),
            collisions: compare::collisions(tracked, &readings),
            skipped: walk.skipped,
            uncommitted_changes: None,
            content_state: ContentState::Unknown,
            base: None,
            git_error,
        };
        if !is_git {
            listing.content_state = ContentState::NotGit;
        }
        let mut still_holds = true;
        if let Some(facts) = &facts {
            for recording in [&facts.commit, &facts.index] {
                let skipped = recording.unsupported.iter().map(|path| Skipped {
                    path: path.clone(),
                    why: Why::UnsupportedName,
                });
                listing.skipped.extend(skipped);
            }
            let whole_grant = self.grant.is_whole();
            let compare = Compare {
                git: &git,
                whole_grant,
            };
            listing.content_state =
                compare::content_state(facts, &readings, &listing, walk.ignored);
            listing.uncommitted_changes = compare.uncommitted(facts, &mut readings, &listing);
            listing.base = facts.head.base.clone().filter(|_| whole_grant);
            still_holds = git.still_hold(facts);
        }
        listing.skipped.sort();
        listing.skipped.dedup();
        let entries = readings.iter();
        let entries = entries.map(|(path, reading)| (path.clone(), reading.entry.clone()));
        listing.entries = entries.collect();
        listing.digest = digest(&listing.entries);
        known.facts = facts;
        known.readings = readings;
        known.files_read = files_read;
        still_holds.then_some(listing)
    }

    /// Also returns how many files had to be opened for their bytes.
    fn read(
        &self,
        found: &[(String, Kind)],
        format: Option<&str>,
        known: &BTreeMap<String, Reading>,
    ) -> (BTreeMap<String, Reading>, usize) {
        let trusted = stamp::trusted_device(&self.root);
        let one = |(path, kind): &(String, Kind)| {
            let old = known.get(path).filter(|_| *kind == Kind::File);
            match old.filter(|old| self.still_holds(path, old, trusted)) {
                Some(old) => (path.clone(), old.clone(), false),
                None => {
                    let reading = self.read_one(path, *kind, format);
                    (path.clone(), reading, *kind == Kind::File)
                }
            }
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let size = found.len().div_ceil(threads).max(1);
        let parts: Vec<Vec<_>> = std::thread::scope(|threads| {
            let part = |part| threads.spawn(move || Vec::from_iter(<[_]>::iter(part).map(one)));
            let parts: Vec<_> = found.chunks(size).map(part).collect();
            let done = parts.into_iter();
            done.map(|part| part.join().expect("reading does not panic"))
                .collect()
        });
        let mut files_read = 0;
        let readings = parts.into_iter().flatten().map(|(path, reading, read)| {
            files_read += usize::from(read);
            (path, reading)
        });
        (readings.collect(), files_read)
    }

    /// Whether the file certainly has the bytes that were read before.
    fn still_holds(&self, path: &str, old: &Reading, trusted: Option<u64>) -> bool {
        let Some(stamp) = old.stamp.as_ref().filter(|_| old.settled) else {
            return false;
        };
        trusted == Some(stamp.device)
            && Stamp::of_path(&self.root.join(path)).is_ok_and(|now| now == *stamp)
    }

    fn read_one(&self, path: &str, kind: Kind, format: Option<&str>) -> Reading {
        let on_disk = self.root.join(path);
        let mut reading = Reading {
            entry: Entry::Unread,
            object: None,
            unix_object: None,
            stamp: None,
            settled: false,
        };
        match kind {
            Kind::File => {
                if let Some(contents) = read::contents(&on_disk, format) {
                    let sha256 = contents.sha256;
                    reading.entry = Entry::File { sha256 };
                    reading.object = contents.object;
                    reading.stamp = Some(contents.stamp);
                    reading.settled = contents.settled;
                }
            }
            Kind::Link => {
                if let Some(target) = read::link_target(&on_disk) {
                    let sha256 = read::sha256(&target);
                    reading.entry = Entry::Link { sha256 };
                    reading.object = format.and_then(|format| read::object_name(format, &target));
                }
            }
            Kind::Submodule => {
                // Without its own `.git`, Git would answer for the repository around it.
                let checked_out = std::fs::symlink_metadata(on_disk.join(".git")).is_ok();
                let commit = checked_out.then(|| Git { root: &on_disk }.head_commit());
                if let Ok(commit) = commit.unwrap_or(Ok(None)) {
                    reading.entry = Entry::Submodule { commit };
                }
            }
            Kind::Unlisted => {}
        }
        reading
    }
}
