//! Brings an index up to date with the files on disk: ZEXP-64.
//!
//! An update parses the files that changed and takes the facts of all others from the index
//! (EXP-PERF-002). It then resolves everything again, because an edit in one file can change what a
//! name in another one means, and publishes what differs as one generation (EXP-FRESH-001). Only
//! files in the grant are listed, read and resolved (EXP-ISO-001).
use crate::budget::{Budget, Stopped};
use crate::data;
use crate::snapshot::{Sha256, Snapshot, WORKTREE_RULE};
use crate::store::{
    ACCESS_DIGITS, Content, FileCounts, OpenError, StoredFile, Update, View, Writer,
};
use crate::worktree::{Change, Entry, Known, ListError, Listing, Worktree, changes};
use crate::worktree::{in_parallel, sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use zexplore_syntax::facts::{FileFacts, Language};
use zexplore_syntax::lang::{Grammar, extract_filed_while};
use zexplore_syntax::resolve::{Project, resolve_while};
use zexplore_syntax::written::Filed;

/// How often an update starts again because files or the index changed meanwhile.
const ATTEMPTS: usize = 3;
/// How many files are held in memory at a time, for each thread.
const BATCH: usize = 64;

/// The one index that belongs to a worktree and a grant.
pub struct Updater {
    pub worktree: Worktree,
    /// The directory that holds the index. It is made if it is missing.
    pub index: PathBuf,
}

/// What an update may take on, for a caller that waits for an answer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Allowed {
    /// How many files may have changed.
    pub files: Option<usize>,
    /// The deadline for the comparison and update.
    pub check_until: Option<Instant>,
    /// A Git worktree query needs a readable Git index before publishing an update.
    pub require_git_facts: bool,
}

/// What an update did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updated {
    /// The generation that now describes the files.
    pub generation: u64,
    pub files_parsed: usize,
    /// How many files had their references resolved again, which needs no parsing.
    pub files_resolved: usize,
    /// How many of those got other edges than before.
    pub files_with_new_edges: usize,
    /// Coverage for the explicit index command, from the reported generation.
    pub details: Option<IndexDetails>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDetails {
    pub snapshot: Snapshot,
    pub files: FileCounts,
    pub published: bool,
}

/// The check of an update that wrote nothing, for a query that answers from that generation at once
/// (EXP-FRESH-004). The files, the commit and what is uncommitted are those of the moment `at`.
#[derive(Debug)]
pub struct Checked {
    /// Of every file in the grant.
    pub listing: Listing,
    /// The generation that the listing was compared with, and its snapshot.
    pub generation: u64,
    pub snapshot: Snapshot,
    /// When the check ended.
    pub at: Instant,
}

#[derive(Debug)]
pub enum UpdateError {
    Index(OpenError),
    List(ListError),
    GitFacts,
    /// The request stopped. It did not publish a generation.
    Stopped {
        reason: Stopped,
        had_index: Option<bool>,
        waiting_for_lock: bool,
    },
    /// More files changed than the caller allows. These are all of them, and nothing was published.
    TooMany(BTreeMap<String, Change>),
    /// Files or the index kept changing.
    Moving,
}

impl From<OpenError> for UpdateError {
    fn from(error: OpenError) -> UpdateError {
        UpdateError::Index(error)
    }
}

/// What reading a file gave.
enum Read {
    Code(Box<FileFacts>, Filed),
    Data(data::DataNames),
    Unsupported,
    /// A link, a submodule or a file that could not be read.
    Unread,
}

impl Read {
    fn content(&self) -> Content<'_> {
        match self {
            Read::Code(facts, _) => Content::Code(facts),
            Read::Data(data) => Content::Data {
                names: &data.names,
                decoded: data.decoded,
            },
            Read::Unsupported => Content::Unsupported,
            Read::Unread => Content::Unread,
        }
    }
}

/// The generation that an update starts from.
#[derive(Default)]
struct Before {
    number: u64,
    snapshot: Option<Snapshot>,
    context: Option<String>,
    files: Vec<StoredFile>,
}

impl Before {
    fn of(view: Option<&View>) -> Result<Before, OpenError> {
        let Some(view) = view else {
            return Ok(Before::default());
        };
        Ok(Before {
            number: view.number,
            snapshot: Some(view.snapshot.clone()),
            context: view.check_context()?,
            files: view.files()?,
        })
    }
}

/// A file that could say where modules are. It is read when the resolver asks for it, and holds
/// `None` if its bytes are not the listed ones any more.
struct Settings<'a> {
    sha256: &'a Sha256,
    bytes: OnceLock<Option<Vec<u8>>>,
}

/// The files as the resolver asks for them.
struct Files<'a> {
    worktree: &'a Worktree,
    facts: BTreeMap<String, &'a FileFacts>,
    budget: &'a Budget,
    settings: BTreeMap<&'a str, Settings<'a>>,
}

impl Project for Files<'_> {
    fn paths(&self) -> Vec<String> {
        self.facts.keys().cloned().collect()
    }
    fn facts(&self, path: &str) -> Option<&FileFacts> {
        self.facts.get(path).copied()
    }
    fn config(&self, path: &str) -> Option<&[u8]> {
        let Settings { sha256, bytes } = self.settings.get(path)?;
        let read = || self.worktree.bytes_with_budget(path, sha256, self.budget);
        bytes.get_or_init(read).as_deref()
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether the resolver may ask for this file. A `tsconfig.json` can extend any JSON file.
fn may_be_settings(path: &str) -> bool {
    path.ends_with(".json") || file_name(path) == "Cargo.toml"
}

/// Whether the file belongs to the configuration even if nothing asked for it.
fn is_configuration(path: &str) -> bool {
    let names = [".gitignore", "tsconfig.json", "package.json", "Cargo.toml"];
    names.contains(&file_name(path))
}

/// Reads and parses files. `None` if one of them is not the listed one any more.
fn read(
    worktree: &Worktree,
    files: &[(&String, &Entry)],
    budget: &Budget,
) -> Result<Option<BTreeMap<String, Read>>, Stopped> {
    let mut found = BTreeMap::new();
    let mut code = Vec::new();
    for (path, entry) in files {
        if let Some(reason) = budget.stop() {
            return Err(reason);
        }
        let Entry::File { sha256 } = entry else {
            found.insert(path.to_string(), Read::Unread);
            continue;
        };
        let grammar = Grammar::from_path(path);
        if grammar.is_none() && !data::is_listed(path) {
            found.insert(path.to_string(), Read::Unsupported);
            continue;
        }
        let Some(bytes) = worktree.bytes_with_budget(path, sha256, budget) else {
            return budget.stop().map_or(Ok(None), Err);
        };
        match grammar {
            Some(grammar) => code.push((path, grammar, bytes)),
            None => {
                let read = data::names(path, &bytes).map_or(Read::Unsupported, Read::Data);
                found.insert(path.to_string(), read);
            }
        }
    }
    let sources: Vec<_> = code.iter().map(|(_, g, bytes)| (*g, &bytes[..])).collect();
    let facts = extract_filed_while(&sources, &|| budget.stop().is_none())
        .ok_or_else(|| budget.recorded_stop().expect("a stop ended extraction"))?;
    let facts = facts.into_iter();
    let facts = facts.map(|(facts, filed)| Read::Code(Box::new(facts), filed));
    found.extend(
        code.into_iter()
            .map(|(path, ..)| path.to_string())
            .zip(facts),
    );
    Ok(Some(found))
}

/// The digits that stand for what decides which files are read: the grant and the launcher's ignore
/// rules.
fn access(worktree: &Worktree) -> String {
    let mut access = match worktree.grant.starts() {
        None => "whole repository\n".to_owned(),
        Some(paths) => paths.iter().map(|path| format!("path {path}\n")).collect(),
    };
    // Last, because it can hold any text.
    access += &format!("ignore\n{}", worktree.outer_ignore_rules);
    sha256(access.as_bytes()).as_str()[..ACCESS_DIGITS].to_owned()
}

/// Whether the index with this configuration was built for exactly what this caller may read. The
/// resolver has used every file in an index, so one for a wider grant shows that others exist, even
/// if each result is compared with the grant (EXP-ISO-001).
pub fn is_built_for(configuration: &Sha256, worktree: &Worktree) -> bool {
    configuration.as_str().starts_with(&access(worktree))
}

impl Updater {
    /// Names the index: all that makes one useless as a whole. Contents of files are not in it,
    /// because an edit is an ordinary update of the same index (EXP-FRESH-002).
    ///
    /// The first digits stand for what decides which files are read, and the others for the code
    /// that reads them.
    pub fn configuration(&self) -> Sha256 {
        let mut rest = format!("rules {}\n", crate::RULES);
        for grammar in [Grammar::Rust, Grammar::TypeScript, Grammar::Python] {
            let parser = grammar.producer();
            rest += &format!("parser {} {}\n", parser.name, parser.version);
        }
        let rest = sha256(rest.as_bytes());
        let digits = access(&self.worktree) + &rest.as_str()[ACCESS_DIGITS..];
        Sha256::try_from(digits).expect("two halves of a digest")
    }

    /// Makes the index describe the files as they are now, or changes nothing.
    pub fn update(&self, allowed: Allowed) -> Result<Updated, UpdateError> {
        self.update_after(allowed, || ())
    }

    /// Updates with the same request budget that the reader will use.
    pub fn update_with_budget(
        &self,
        allowed: Allowed,
        budget: &Budget,
    ) -> Result<Updated, UpdateError> {
        self.update_checked(allowed, budget, false, || (), &mut None)
    }

    /// Build the whole supplied worktree and report the exact generation and coverage.
    pub fn build_with_budget(&self, budget: &Budget) -> Result<Updated, UpdateError> {
        let allowed = Allowed {
            require_git_facts: true,
            ..Allowed::default()
        };
        std::fs::create_dir_all(&self.index).map_err(OpenError::Io)?;
        // Serialize explicit builders before either one can initialize the same
        // new database. Queries still take the existing store locks.
        let path = self
            .index
            .join(format!("build-{}.lock", self.configuration().as_str()));
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(OpenError::Io)?;
        let stop = |reason, waiting_for_lock| UpdateError::Stopped {
            reason,
            had_index: None,
            waiting_for_lock,
        };
        let pause = || std::thread::sleep(budget.remaining(Duration::from_millis(5)));
        let mut waited = false;
        loop {
            if let Some(reason) = budget.stop() {
                return Err(stop(reason, waited));
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    waited = true;
                    pause();
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(OpenError::Io(error).into()),
            }
        }
        loop {
            match self.update_checked(allowed, budget, true, || (), &mut None) {
                Err(UpdateError::Index(OpenError::Locked)) => {
                    if let Some(reason) = budget.stop() {
                        return Err(stop(reason, true));
                    }
                    pause();
                }
                result => return result,
            }
        }
    }

    /// Like `update_with_budget`. If nothing had to be written, it also returns what its check
    /// saw, so that the query need not check the files a second time.
    pub fn update_for_query(
        &self,
        allowed: Allowed,
        budget: &Budget,
    ) -> Result<(Updated, Option<Checked>), UpdateError> {
        let mut seen = None;
        let updated = self.update_checked(allowed, budget, false, || (), &mut seen)?;
        Ok((updated, seen))
    }

    /// `checked` runs each time the files were compared with the index. A test changes them there.
    fn update_after(
        &self,
        allowed: Allowed,
        checked: impl FnMut(),
    ) -> Result<Updated, UpdateError> {
        let budget = Budget::until(allowed.check_until);
        self.update_checked(allowed, &budget, false, checked, &mut None)
    }

    fn update_checked(
        &self,
        allowed: Allowed,
        budget: &Budget,
        report: bool,
        mut checked: impl FnMut(),
        seen: &mut Option<Checked>,
    ) -> Result<Updated, UpdateError> {
        std::fs::create_dir_all(&self.index).map_err(OpenError::Io)?;
        let configuration = self.configuration();
        let writer = if report {
            Writer::open_for_index(&self.index, &configuration, budget)
        } else {
            Writer::open_with_budget(&self.index, &configuration, budget)
        };
        let mut writer = match writer {
            Ok(writer) => writer,
            Err(error @ (OpenError::Stopped | OpenError::Locked)) if budget.stop().is_some() => {
                return Err(UpdateError::Stopped {
                    reason: budget
                        .recorded_stop()
                        .expect("the request stopped opening the index"),
                    had_index: None,
                    waiting_for_lock: matches!(error, OpenError::Locked),
                });
            }
            Err(error) => return Err(error.into()),
        };
        for _ in 0..ATTEMPTS {
            let updated =
                self.update_once(&mut writer, allowed, budget, report, &mut checked, seen)?;
            if let Some(updated) = updated {
                return Ok(updated);
            }
        }
        Err(UpdateError::Moving)
    }

    /// `None` if a file or the index changed meanwhile.
    fn update_once(
        &self,
        writer: &mut Writer,
        allowed: Allowed,
        budget: &Budget,
        report: bool,
        checked: &mut impl FnMut(),
        seen: &mut Option<Checked>,
    ) -> Result<Option<Updated>, UpdateError> {
        let view = writer.view()?;
        let before = Before::of(view.as_ref())?;
        let entry = |f: &StoredFile| (f.path.clone(), f.entry.clone());
        let old: BTreeMap<String, Entry> = before.files.iter().map(entry).collect();
        let records = before.files.iter();
        let records = records.map(|f| (f.path.clone(), f.entry.clone(), f.check_record.clone()));
        let context = before.context.as_deref().unwrap_or_default();
        let mut known = Known::restore(self.worktree.grant.clone(), context, records);
        let stopped = |reason| UpdateError::Stopped {
            reason,
            had_index: Some(before.number > 0),
            waiting_for_lock: false,
        };
        let checkpoint = || budget.stop().map_or(Ok(()), |reason| Err(stopped(reason)));
        let listing = match self.worktree.check_with_budget(None, &mut known, budget) {
            Ok(listing) => listing,
            Err(ListError::Stopped) => {
                return Err(stopped(
                    budget.recorded_stop().expect("the worktree check stopped"),
                ));
            }
            Err(error) => return Err(UpdateError::List(error)),
        };
        let at = Instant::now();
        if allowed.require_git_facts && listing.git_error.is_some() {
            return Err(UpdateError::GitFacts);
        }
        checked();
        checkpoint()?;

        let mut changed = changes(&old, &listing.entries);
        // A file that still cannot be read is not news.
        changed.retain(|path, _| old.get(path) != listing.entries.get(path));
        if allowed.files.is_some_and(|most| changed.len() > most) {
            return Err(UpdateError::TooMany(changed));
        }
        let same_files = before.number > 0 && changed.is_empty();

        let entries = listing.entries.iter();
        let to_read: Vec<_> = entries.filter(|(p, _)| changed.contains_key(*p)).collect();
        let parts = in_parallel(&to_read, 16, |part| {
            let batches = part
                .chunks(BATCH)
                .map(|batch| read(&self.worktree, batch, budget));
            batches.collect::<Result<Option<Vec<_>>, _>>()
        });
        let mut new = BTreeMap::new();
        for part in parts {
            let Some(part) = part.map_err(stopped)? else {
                return Ok(None);
            };
            new.extend(part.into_iter().flatten());
        }
        checkpoint()?;

        // Without a changed file every edge is the one that is stored.
        let stored = match view.as_ref().filter(|_| !same_files) {
            Some(view) => view.facts()?,
            None => vec![],
        };
        let previous_counts = if report && same_files {
            view.as_ref().map(View::file_counts).transpose()?
        } else {
            None
        };
        drop(view);
        let unchanged = stored
            .iter()
            .filter(|(path, _)| !changed.contains_key(path));
        let mut facts: BTreeMap<_, _> = unchanged.map(|(path, f)| (path.clone(), f)).collect();
        facts.extend(new.iter().filter_map(|(path, read)| match read {
            Read::Code(facts, _) => Some((path.clone(), &**facts)),
            _ => None,
        }));
        let settings = listing
            .entries
            .iter()
            .filter_map(|(path, entry)| match entry {
                Entry::File { sha256 } if may_be_settings(path) => {
                    let bytes = OnceLock::new();
                    Some((path.as_str(), Settings { sha256, bytes }))
                }
                _ => None,
            });
        let files = Files {
            worktree: &self.worktree,
            budget,
            settings: settings.collect(),
            facts,
        };
        let resolved = if same_files {
            BTreeMap::new()
        } else {
            resolve_while(&files, &|| budget.stop().is_none())
                .ok_or_else(|| stopped(budget.recorded_stop().expect("a stop ended resolution")))?
        };
        checkpoint()?;
        let asked = files.settings.iter();
        let asked = asked.filter_map(|(path, file)| Some((*path, file.bytes.get()?)));
        let asked: BTreeMap<&str, &Option<Vec<u8>>> = asked.collect();
        if asked.values().any(|bytes| bytes.is_none()) {
            return Ok(None);
        }

        let configuration_digest = match before.snapshot.as_ref().filter(|_| same_files) {
            Some(snapshot) => snapshot.configuration_digest.clone(),
            None => {
                let asked = asked.keys().copied().collect();
                self.configuration_with(&listing, &asked)
            }
        };
        let snapshot = Snapshot {
            rule: WORKTREE_RULE.into(),
            digest: listing.digest.clone(),
            configuration_digest,
            uncommitted_changes: listing.uncommitted_changes,
            content_state: listing.content_state,
            base: listing.base.clone(),
        };
        let mut updated = Updated {
            generation: before.number,
            files_parsed: new.values().filter(|r| matches!(r, Read::Code(..))).count(),
            files_resolved: resolved.len(),
            files_with_new_edges: 0,
            details: None,
        };
        let context = known.context();
        let records = known.records();
        let records: BTreeMap<&str, String> = records.map(|(path, _, r)| (path, r)).collect();
        // Files that were read again and had the same bytes need no reading the next time.
        let kept = before
            .files
            .iter()
            .filter(|f| !changed.contains_key(&f.path));
        let read_again: Vec<&str> = kept
            .filter(|f| records[f.path.as_str()] != f.check_record)
            .map(|f| f.path.as_str())
            .collect();
        let same = same_files && read_again.is_empty() && context == before.context;
        checkpoint()?;
        let details = |mut files: FileCounts, published| {
            files.skipped += listing
                .skipped
                .iter()
                .filter(|skipped| !listing.entries.contains_key(&skipped.path))
                .map(|skipped| &skipped.path)
                .collect::<BTreeSet<_>>()
                .len() as u64;
            IndexDetails {
                snapshot: snapshot.clone(),
                files,
                published,
            }
        };
        if same && before.snapshot.as_ref() == Some(&snapshot) {
            updated.details = previous_counts.map(|counts| details(counts, false));
            // Nothing is written from here on, so no wait lies between the check and the query.
            drop(files);
            *seen = Some(Checked {
                listing,
                generation: before.number,
                snapshot,
                at,
            });
            return Ok(Some(updated));
        }

        let change = |update: &Update| {
            if update.replaces() != before.number {
                return Err(UpdateError::Moving);
            }
            for (path, _) in changed.iter().filter(|(_, c)| **c == Change::Deleted) {
                checkpoint()?;
                update.remove_file(path)?;
            }
            for (path, read) in &new {
                checkpoint()?;
                let file = StoredFile {
                    path: path.clone(),
                    entry: listing.entries[path].clone(),
                    check_record: records[path.as_str()].clone(),
                };
                update.put_file(&file, read.content())?;
                if let Read::Code(_, filed) = read {
                    update.put_written(&file.path, filed)?;
                }
            }
            for path in &read_again {
                checkpoint()?;
                update.put_check_record(path, &records[path])?;
            }
            for (path, resolved) in &resolved {
                checkpoint()?;
                let facts = files.facts[path];
                let is_new = update.put_edges(path, facts, &resolved.edges)?;
                let has_new_folders = update.put_folders(path, &resolved.folders)?;
                if facts.language == Language::Python {
                    update.put_builtin_method_wrappers(path, &resolved.builtin_method_wrappers)?;
                }
                updated.files_with_new_edges += usize::from(is_new || has_new_folders);
            }
            if report {
                updated.details = Some(details(update.file_counts()?, true));
            }
            Ok(())
        };
        match writer.publish_checked(&snapshot, context.as_deref(), change, checkpoint) {
            Ok(generation) => updated.generation = generation,
            Err(UpdateError::Moving) => return Ok(None),
            Err(UpdateError::Index(error @ (OpenError::Stopped | OpenError::Locked)))
                if budget.stop().is_some() =>
            {
                return Err(UpdateError::Stopped {
                    reason: budget
                        .recorded_stop()
                        .expect("the request stopped publication"),
                    had_index: Some(before.number > 0),
                    waiting_for_lock: matches!(error, OpenError::Locked),
                });
            }
            Err(error) => return Err(error),
        }
        Ok(Some(updated))
    }

    /// The configuration digest of an answer: the one that names the index, and every file in the
    /// grant that decides which files count or where modules are. An ignore file that is itself
    /// ignored is not listed and so is not here. What it does shows in the listing.
    fn configuration_with(&self, listing: &Listing, asked: &BTreeSet<&str>) -> Sha256 {
        let mut text = format!("{}\n", self.configuration().as_str());
        for (path, entry) in &listing.entries {
            if let Entry::File { sha256 } = entry
                && (is_configuration(path) || asked.contains(path.as_str()))
            {
                text += &format!("{}  {path}\n", sha256.as_str());
            }
        }
        sha256(text.as_bytes())
    }
}

#[cfg(test)]
mod tests;
