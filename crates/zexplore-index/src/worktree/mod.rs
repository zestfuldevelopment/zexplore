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
use std::time::Instant;

use crate::budget::Budget;
use crate::snapshot::{Base, ContentState, Sha256, WORKTREE_RULE};
use compare::{Compare, Unix};
pub use git::GitError;
use git::{Facts, Git, Tree};
pub(crate) use read::sha256;
pub use scope::{Scope, ScopeError};
use stamp::Stamp;
use walk::Kind;
pub(crate) use walk::in_parallel;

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
    /// The time was up. Which files changed is not known, so no list of them is complete.
    Stopped,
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
    /// Once the comparison with Git needed it.
    unix: Option<Unix>,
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
    /// Git's object format, which decides how `Reading::object` names contents.
    object_format: Option<String>,
    readings: BTreeMap<String, Reading>,
    /// How many files the last pass opened to read their bytes.
    pub files_read: usize,
}

/// The first word of a saved context. Change it with the text of a record.
const RECORDS: &str = "zexplore-known-1";

impl Known {
    fn context_of(object_format: Option<&str>) -> Option<String> {
        let format = object_format.unwrap_or("-");
        Some(format!("{RECORDS} {format} {}", stamp::boot()?))
    }

    /// What `restore` needs besides the records. `None` where no record is ever used again.
    pub fn context(&self) -> Option<String> {
        Known::context_of(self.object_format.as_deref())
    }

    /// Every path of the last pass, with text from which another process can go on.
    pub fn records(&self) -> impl Iterator<Item = (&str, &Entry, String)> {
        self.readings.iter().map(|(path, reading)| {
            let or_none = |name: &Option<String>| name.clone().unwrap_or_else(|| "-".into());
            let kept = reading.stamp.as_ref().filter(|_| reading.settled);
            let record = kept.map(|stamp| format!("{} {}", or_none(&reading.object), stamp.save()));
            (path.as_str(), &reading.entry, record.unwrap_or_default())
        })
    }

    /// What `records` gave for `scope`. A file whose record is missing, damaged or from before a
    /// restart of the machine is read again.
    pub fn restore(
        scope: Scope,
        context: &str,
        records: impl IntoIterator<Item = (String, Entry, String)>,
    ) -> Known {
        let mut known = Known {
            scope: Some(scope),
            ..Known::default()
        };
        let format = match context.split(' ').nth(1) {
            None | Some("-") => None,
            Some(format) => Some(format.to_owned()),
        };
        if Known::context_of(format.as_deref()).as_deref() != Some(context) {
            return known;
        }
        known.object_format = format;
        for (path, entry, record) in records {
            let fields: Vec<&str> = record.splitn(2, ' ').collect();
            let [object, stamp] = fields[..] else {
                continue;
            };
            let (Some(stamp), Entry::File { .. }) = (Stamp::load(stamp), &entry) else {
                continue;
            };
            let or_none = |name: &str| (name != "-").then(|| name.to_owned());
            let reading = Reading {
                entry,
                object: or_none(object),
                unix: None,
                stamp: Some(stamp),
                settled: true,
            };
            known.readings.insert(path, reading);
        }
        known
    }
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
    /// Whether the launch path is the top of a Git worktree.
    pub fn is_git_root(&self) -> bool {
        self.git_root(None).unwrap_or(false)
    }

    /// Whether this is the Git root, or `None` if the check ran out of time.
    pub fn git_root_until(&self, until: Instant) -> Option<bool> {
        self.git_root_with_budget(&Budget::until(Some(until)))
    }

    pub fn git_root_with_budget(&self, budget: &Budget) -> Option<bool> {
        self.git_root(Some(budget))
    }

    fn git_root(&self, budget: Option<&Budget>) -> Option<bool> {
        if !self.root.join(".git").exists() {
            return Some(false);
        }
        let root = (Git {
            root: &self.root,
            budget,
        })
        .is_worktree_root();
        budget
            .is_none_or(|budget| budget.stop().is_none())
            .then_some(root)
    }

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
        self.check_until(narrowed, known, None)
    }

    /// Like `check`, and gives up after `until`. It looks at the time between two files or
    /// directories, so one large file or a slow `git` can take it past the limit.
    pub fn check_until(
        &self,
        narrowed: Option<&[String]>,
        known: &mut Known,
        until: Option<Instant>,
    ) -> Result<Listing, ListError> {
        self.check_with_budget(narrowed, known, &Budget::until(until))
    }

    pub fn check_with_budget(
        &self,
        narrowed: Option<&[String]>,
        known: &mut Known,
        budget: &Budget,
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
            if let Some(listing) = self.check_once(&scope, known, budget)? {
                return Ok(listing);
            }
        }
        Err(ListError::Moving)
    }

    /// The bytes of a listed file, or `None` if they are not the ones with this digest any more.
    pub fn bytes(&self, path: &str, sha256: &Sha256) -> Option<Vec<u8>> {
        self.bytes_checked(path, sha256, None)
    }

    /// Gets the file with the listed digest, checking the deadline between reads.
    pub fn bytes_until(
        &self,
        path: &str,
        sha256: &Sha256,
        until: Option<Instant>,
    ) -> Option<Vec<u8>> {
        self.bytes_checked(path, sha256, Some(&Budget::until(until)))
    }

    pub fn bytes_with_budget(
        &self,
        path: &str,
        sha256: &Sha256,
        budget: &Budget,
    ) -> Option<Vec<u8>> {
        self.bytes_checked(path, sha256, Some(budget))
    }

    fn bytes_checked(
        &self,
        path: &str,
        sha256: &Sha256,
        budget: Option<&Budget>,
    ) -> Option<Vec<u8>> {
        if !self.grant.contains(path) {
            return None;
        }
        let bytes = read::bytes(&self.root.join(path), budget).ok()?;
        (read::sha256(&bytes) == *sha256).then_some(bytes)
    }

    /// `None` if Git's records changed during the pass, because they would not fit the files.
    fn check_once(
        &self,
        scope: &Scope,
        known: &mut Known,
        budget: &Budget,
    ) -> Result<Option<Listing>, ListError> {
        if budget.stop().is_some() {
            return Err(ListError::Stopped);
        }
        let git = Git {
            root: &self.root,
            budget: budget.may_stop().then_some(budget),
        };
        // Without this test Git would look for a repository in the directories above.
        let is_git = std::fs::symlink_metadata(self.root.join(".git")).is_ok();
        let facts = is_git.then(|| git.facts(scope, known.facts.as_ref()));
        if budget.stop().is_some() {
            return Err(ListError::Stopped);
        }
        let (facts, git_error) = match facts {
            Some(Ok(facts)) => (Some(facts), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let object_format = facts.as_ref().map(|facts| facts.head.object_format.clone());
        if object_format != known.object_format {
            // The names that Git gives to contents are other ones now.
            known.readings.clear();
        }
        let nothing = Tree::new();
        let tracked = facts.as_ref().map_or(&nothing, |facts| &facts.index.tree);
        let mut rules = self.outer_ignore_rules.clone();
        let ignore_case = facts
            .as_ref()
            .is_some_and(|facts| facts.settings.ignore_case);
        if let Some(facts) = facts.as_ref().filter(|_| self.grant.is_whole()) {
            let text = std::fs::read(&facts.head.exclude).unwrap_or_default();
            rules += "\n";
            rules += &String::from_utf8_lossy(&text);
        }
        let (root, grant) = (&self.root, &self.grant);
        let walk = walk::walk(root, grant, scope, tracked, &rules, ignore_case, budget);
        let format = object_format.as_deref();
        let (mut readings, files_read) = self.read(&walk.found, format, &known.readings, budget);
        if budget.stop().is_some() {
            return Err(ListError::Stopped);
        }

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
        if budget.stop().is_some() {
            return Err(ListError::Stopped);
        }
        listing.skipped.sort();
        listing.skipped.dedup();
        let entries = readings.iter();
        let entries = entries.map(|(path, reading)| (path.clone(), reading.entry.clone()));
        listing.entries = entries.collect();
        listing.digest = digest(&listing.entries);
        known.facts = facts;
        known.object_format = object_format;
        known.readings = readings;
        known.files_read = files_read;
        Ok(still_holds.then_some(listing))
    }

    /// Also returns how many files had to be opened for their bytes.
    fn read(
        &self,
        found: &[(String, Kind)],
        format: Option<&str>,
        known: &BTreeMap<String, Reading>,
        budget: &Budget,
    ) -> (BTreeMap<String, Reading>, usize) {
        let trusted = stamp::trusted_device(&self.root);
        let one = |(path, kind): &(String, Kind)| {
            let old = known.get(path).filter(|_| *kind == Kind::File);
            match old.filter(|old| self.still_holds(path, old, trusted)) {
                Some(old) => (path.clone(), old.clone(), false),
                None => {
                    let reading = self.read_one(path, *kind, format, budget);
                    (path.clone(), reading, *kind == Kind::File)
                }
            }
        };
        let parts = walk::in_parallel(found, 64, |part| {
            let in_time = part.iter().take_while(|_| budget.stop().is_none());
            Vec::from_iter(in_time.map(one))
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
        let stamp = old.stamp.as_ref().filter(|_| old.settled);
        stamp.is_some_and(|stamp| stamp.still_holds(&self.root.join(path), trusted))
    }

    fn read_one(&self, path: &str, kind: Kind, format: Option<&str>, budget: &Budget) -> Reading {
        let on_disk = self.root.join(path);
        let mut reading = Reading {
            entry: Entry::Unread,
            object: None,
            unix: None,
            stamp: None,
            settled: false,
        };
        match kind {
            Kind::File => {
                if let Some(contents) = read::contents(&on_disk, format, Some(budget)) {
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
                let commit = checked_out.then(|| {
                    Git {
                        root: &on_disk,
                        budget: budget.may_stop().then_some(budget),
                    }
                    .head_commit()
                });
                if let Ok(commit) = commit.unwrap_or(Ok(None)) {
                    reading.entry = Entry::Submodule { commit };
                }
            }
            Kind::Unlisted => {}
        }
        reading
    }
}
