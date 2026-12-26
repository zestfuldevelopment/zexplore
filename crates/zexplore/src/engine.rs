//! Answers a [`Query`] from one generation of the index and the files that are on disk now.
//!
//! An answer describes the bytes that were indexed. The engine first compares them with the files
//! in scope, leaves out everything in a file that changed, and names that file (EXP-FRESH-004).
//! It then reads every file that it cites, so each citation opens to the bytes it was made from
//! (EXP-EVD-001). It writes nothing, runs nothing and needs no network (EXP-PRIV-001).
//!
//! Results are limited to the scope of the request, and so is the subject of a references query: a
//! symbol defined outside the scope is not found.
//!
//! A text search reads the files on disk. The index keeps no text, and it says which bytes to
//! expect.
use crate::records::{Modules, Places, Subject, Wanted, may_name, module_name, without_record};
use crate::request::{Accepted, Limits, Query};
use crate::result::{
    Answer, Citation, Declaration, FailureCode, Gap, QueryResult, Reference, Symbol, TextMatch,
    UnsupportedFile, Usage,
};
use crate::text::{Encoding, Looked, Names, look_at, places};
use crate::unread::Paths;
use memchr::memmem::Finder;
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use zexplore_index::RULES;
use zexplore_index::budget::{Budget, Stopped};
use zexplore_index::data::{identifiers, is_listed};
use zexplore_index::snapshot::{ContentState, Sha256, Snapshot, WORKTREE_RULE};
use zexplore_index::store::{
    ComputedUse, DefinitionKey, First, Open, OpenError, OutsideImport, Problem, Reader,
    StoredDefinition, StoredEdge, StoredFile, StoredSite, View, is_looked_up,
};
use zexplore_index::update::{Checked, is_built_for};
use zexplore_index::worktree::{
    Entry, Known, ListError, Listing, Scope, Worktree, changes, digest,
};
use zexplore_syntax::edges::{EdgeKind, Reason};
use zexplore_syntax::evidence::{Evidence, EvidenceClass, Producer};
use zexplore_syntax::facts::{Gaps, Language, Lines, Position, SiteKind, SymbolKind};
use zexplore_syntax::lang::Grammar;
use zexplore_syntax::resolve;
use zexplore_syntax::written::Written;

#[path = "callers.rs"]
mod callers;

/// How many files or sites a reason lists. Its total counts all of them.
pub const LISTED: usize = 20;

pub struct Engine {
    pub worktree: Worktree,
    /// The directory that holds the index.
    pub index: PathBuf,
    pub configuration: Sha256,
    /// Lets a test ask an index of everything under a narrower grant. No other build has this.
    #[cfg(test)]
    pub(crate) forces_a_grant_on_a_wider_index: bool,
    /// Lets the corpus scorer exercise one identity even when a file
    /// defines several methods with the same name.
    #[cfg(test)]
    pub(crate) only_definition: Option<zexplore_syntax::edges::Target>,
}

#[cfg(test)]
thread_local! {
    /// Lets a test stop a callee query when it starts checking a class.
    static CHECKING_CLASS: Cell<bool> = const { Cell::new(false) };
    /// The files whose default exports were taken from the index, so that a test can count them.
    static READ_FOR_DEFAULT: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Why there is no answer.
enum Failed {
    Error(FailureCode, String),
    Stopped,
}

impl From<OpenError> for Failed {
    fn from(error: OpenError) -> Failed {
        match error {
            OpenError::Stopped => Failed::Stopped,
            error => Failed::Error(FailureCode::ReadError, error.to_string()),
        }
    }
}

/// Why one attempt at an answer ended early.
enum Stop {
    Failed(Failed),
    Budget,
    /// This file is not the one that was indexed any more.
    Changed(String),
}

impl<E: Into<Failed>> From<E> for Stop {
    fn from(error: E) -> Stop {
        Stop::Failed(error.into())
    }
}

type Answered = (Option<Snapshot>, Answer, Vec<Gap>);

/// Which files keep an answer from being complete depends on what was asked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    Definitions,
    References,
    Callers,
    Callees,
    /// Every text file, whatever its format.
    Text,
}

impl Need {
    fn of(query: &Query) -> Need {
        match query {
            Query::Definitions { .. } => Need::Definitions,
            Query::References { .. } => Need::References,
            Query::Callers { .. } => Need::Callers,
            Query::Callees { .. } => Need::Callees,
            Query::Search { .. } => Need::Text,
        }
    }
}

/// The longest time from the end of an update's check to the reading of the index for which that
/// check still serves the query. Anything slower is a wait or a stall, and the files are checked
/// again (EXP-FRESH-004).
pub(crate) const HAND_OVER: Duration = Duration::from_millis(250);

impl Engine {
    pub fn answer(&self, request_id: String, accepted: Accepted) -> QueryResult {
        let started = Instant::now();
        let budget = Budget::new(
            request_deadline(&accepted, started),
            accepted.limits.bytes_read,
            None,
        );
        self.answer_with_budget(request_id, accepted, started, &budget)
    }

    pub(crate) fn answer_with_budget(
        &self,
        request_id: String,
        accepted: Accepted,
        started: Instant,
        budget: &Budget,
    ) -> QueryResult {
        self.answer_after_update(request_id, accepted, started, budget, None)
    }

    /// The answer to a request whose index was just updated. `handed` is the check of that update.
    pub(crate) fn answer_after_update(
        &self,
        request_id: String,
        accepted: Accepted,
        started: Instant,
        budget: &Budget,
        handed: Option<Checked>,
    ) -> QueryResult {
        let id = accepted.correlation_id.clone();
        let answered = self.run_after_update(&accepted, budget, handed, || ());
        let usage = Usage {
            bytes_read: Some(budget.bytes_read()),
            wall_ms: Some(started.elapsed().as_millis() as u64),
        };
        match (answered, budget.recorded_stop()) {
            (Err(Failed::Error(code, text)), _) => {
                QueryResult::failed(request_id, id, code, text, usage)
            }
            (_, Some(Stopped::Cancelled)) => QueryResult::cancelled(request_id, id, usage),
            (Ok((snapshot, answer, gaps)), _) => {
                QueryResult::answered(request_id, id, snapshot, answer, gaps, usage)
            }
            (Err(Failed::Stopped), Some(reason)) => {
                stopped_before_answer(request_id, accepted, usage, budget_gaps(reason))
            }
            (Err(Failed::Stopped), None) => QueryResult::failed(
                request_id,
                id,
                FailureCode::InternalError,
                "the index read stopped".into(),
                usage,
            ),
        }
    }

    #[cfg(test)]
    fn run(
        &self,
        accepted: &Accepted,
        started: Instant,
        checked: impl FnOnce(),
    ) -> Result<Answered, Failed> {
        let budget = Budget::new(
            request_deadline(accepted, started),
            accepted.limits.bytes_read,
            None,
        );
        self.run_with_budget(accepted, &budget, checked)
    }

    /// `checked` runs after the files were compared with the index. A test changes one there.
    #[cfg(test)]
    fn run_with_budget(
        &self,
        accepted: &Accepted,
        budget: &Budget,
        checked: impl FnOnce(),
    ) -> Result<Answered, Failed> {
        self.run_after_update(accepted, budget, None, checked)
    }

    /// Like `run_with_budget`. `handed` is the check of an update that has just run, and serves for
    /// the whole grant in place of one made here.
    fn run_after_update(
        &self,
        accepted: &Accepted,
        budget: &Budget,
        handed: Option<Checked>,
        checked: impl FnOnce(),
    ) -> Result<Answered, Failed> {
        let is_own = is_built_for(&self.configuration, &self.worktree);
        #[cfg(test)]
        let is_own = is_own || self.forces_a_grant_on_a_wider_index;
        if !is_own {
            let text = "the index was not built for what this caller may read";
            return Err(Failed::Error(FailureCode::InternalError, text.into()));
        }
        let need = Need::of(&accepted.query);
        let path = match &accepted.query {
            Query::Definitions { path, .. }
            | Query::References { path, .. }
            | Query::Callers { path, .. }
            | Query::Callees { path, .. } => path.as_ref(),
            Query::Search { .. } => None,
        };
        let bad_scope = |_| {
            Failed::Error(
                FailureCode::InternalError,
                "the scope was not checked".into(),
            )
        };
        let grant = &self.worktree.grant;
        let scope = match &accepted.scope {
            Some(paths) => grant.narrow(paths).map_err(bad_scope)?,
            None => grant.clone(),
        };
        let defined_in = path.map(|path| Scope::paths(&[path]));
        let defined_in = defined_in.transpose().map_err(bad_scope)?;

        // Nothing can be compared with the files, so no list of changed ones is complete.
        let not_compared = || Gap::StaleFiles {
            paths: vec![],
            list_complete: false,
            total: None,
        };
        // A check that stops has no list of what is there, so nothing can be said about it.
        let stopped = || {
            let mut gaps = vec![not_compared()];
            gaps.extend(limit_for(budget));
            Ok((None, empty(need), gaps))
        };
        let without_index = || Ok((None, empty(need), vec![not_compared()]));
        let mut reader = match Reader::open_with_budget(&self.index, &self.configuration, budget) {
            Err(OpenError::NoIndex | OpenError::Locked) => {
                if budget.stop().is_some() {
                    return stopped();
                }
                return without_index();
            }
            Err(OpenError::Unusable { version }) => {
                return Ok((None, empty(need), vec![Gap::UnusableIndex { version }]));
            }
            reader => reader?,
        };
        let view = match reader.view() {
            // The first build has begun and published nothing yet.
            Err(OpenError::NoIndex) => return without_index(),
            view => view?,
        };
        let files = view.files()?;
        let context = view.check_context()?.unwrap_or_default();
        // The update's listing is of one generation and one moment. Another writer may have
        // published since, or something slow may have come between.
        let mut handed = handed.filter(|seen| {
            seen.generation == view.number
                && seen.snapshot == view.snapshot
                && seen.at.elapsed() <= HAND_OVER
        });
        // What was indexed in a scope, and what is there now, or `None` if the time was up.
        // `seen` lists the whole grant, so it goes to a pass over the whole grant or to none.
        let compare = |scope: &Scope, narrowed, seen: Option<Checked>| {
            let files = files.iter().filter(|file| scope.contains(&file.path));
            let entry = |file: &StoredFile| (file.path.clone(), file.entry.clone());
            let indexed: BTreeMap<String, Entry> = files.clone().map(entry).collect();
            if let Some(seen) = seen {
                return Ok(Some((indexed, seen.listing)));
            }
            let record = |f: &StoredFile| (f.path.clone(), f.entry.clone(), f.check_record.clone());
            let mut known = Known::restore(scope.clone(), &context, files.map(record));
            match self
                .worktree
                .check_with_budget(narrowed, &mut known, budget)
            {
                Ok(listing) => Ok(Some((indexed, listing))),
                Err(ListError::Stopped) => Ok(None),
                Err(ListError::Scope(e)) => Err(bad_scope(e)),
                Err(ListError::Moving) => {
                    let text = "the repository kept changing, try again";
                    Err(Failed::Error(FailureCode::ReadError, text.into()))
                }
            }
        };
        let narrowed = accepted.scope.as_deref();
        // The target of a use can depend on any file in the grant, such as one that passes the
        // name on. A definition comes from its own file.
        let mut elsewhere = Elsewhere::default();
        let mut whole = None;
        if matches!(need, Need::References | Need::Callers | Need::Callees) && narrowed.is_some() {
            let Some((indexed, listing)) = compare(grant, None, handed.take())? else {
                return stopped();
            };
            let outside = |path: &str| grant.contains(path) && !scope.contains(path);
            let changed = changes(&indexed, &listing.entries);
            let mut skipped = not_indexed(&listing);
            // What the index says about a file that changed is about another one.
            let current = |path: &str| outside(path) && !changed.contains_key(path);
            for (path, problem) in view.problem_files(u32::MAX, current)?.rows {
                match problem {
                    Problem::Unread => _ = skipped.insert(path),
                    Problem::Unsupported => _ = elsewhere.unsupported.insert(path),
                    _ => {}
                }
            }
            skipped.retain(|path| outside(path));
            elsewhere.skipped = skipped;
            let unread = |path: &String| listing.entries.get(path) == Some(&Entry::Unread);
            elsewhere.changed = listing.git_error.is_some()
                || changed.keys().any(|path| outside(path) && !unread(path));
            // A caller across the boundary can lead back into scope. Reuse
            // the comparison above, including its skipped and changed files.
            if matches!(&accepted.query, Query::Callers { depth, .. } if depth.get() > 1) {
                whole = Some((indexed.clone(), listing));
            }
            elsewhere.indexed = indexed.into_iter().filter(|e| current(&e.0)).collect();
        }
        let seen = handed.take().filter(|_| narrowed.is_none());
        let Some((indexed, listing)) = compare(&scope, narrowed, seen)? else {
            return stopped();
        };

        checked();
        let requested = narrowed.into_iter().flatten().chain(path);
        let mut missing = BTreeSet::new();
        for path in requested {
            let is_there = if scope.contains(path) {
                is_file_or_directory(&listing, path)
            } else {
                // The path of the target. It does not have to lie in the requested scope.
                let only = std::slice::from_ref(path);
                let at = grant.narrow(only).map_err(bad_scope)?;
                let Some((_, there)) = compare(&at, Some(only), None)? else {
                    return stopped();
                };
                is_file_or_directory(&there, path)
            };
            if !is_there {
                missing.insert(path.clone());
            }
        }
        let prepare = |scope, defined_in, indexed, listing: Listing, elsewhere, missing| Work {
            whole: None,
            listed: LISTED,
            engine: self,
            view: &view,
            changed: changes(&indexed, &listing.entries).into_keys().collect(),
            missing,
            scope,
            defined_in,
            indexed,
            listing,
            elsewhere,
            read: BTreeMap::new(),
            default_exports: BTreeMap::new(),
            caller_types: (need == Need::Callers).then(BTreeMap::new),
            modules: OnceCell::new(),
            outside: OnceCell::new(),
            offering: BTreeMap::new(),
            moved: Cell::new(false),
            limits: &accepted.limits,
            budget,
        };
        let mut work = prepare(scope, defined_in, indexed, listing, elsewhere, missing);
        if let Some((all, listing)) = whole {
            let mut coverage = prepare(
                grant.clone(),
                None,
                all,
                listing,
                Elsewhere::default(),
                BTreeSet::new(),
            );
            // Only the final, scoped answer has a display limit. An earlier
            // cut could hide the first gap outside the requested files.
            coverage.listed = usize::MAX;
            work.whole = Some(Box::new(coverage));
        }
        // Each early round marks a changed file or records a stop.
        loop {
            let answered = match &accepted.query {
                // The files were compared, so what was found to have changed is still named.
                _ if budget.stop().is_some() => {
                    let gaps = work.stale().into_iter().chain(limit_for(budget));
                    Ok((empty(need), gaps.collect()))
                }
                Query::Definitions { name, .. } | Query::References { name, .. } => {
                    work.answer(name, need)
                }
                Query::Callers { name, depth, .. } | Query::Callees { name, depth, .. } => {
                    work.calls(need, name, depth.get())
                }
                Query::Search { text } => work.search(text),
            };
            match answered {
                Ok((answer, mut gaps)) => {
                    // A file was found changed after the comparison, so others may have changed
                    // too, and nothing compares them again. This comes last, because a change can
                    // be found after the list of changed files was made.
                    if work.moved.get() {
                        let listed = gaps.iter_mut().find_map(|gap| match gap {
                            Gap::StaleFiles {
                                list_complete,
                                total,
                                ..
                            } => Some((list_complete, total)),
                            _ => None,
                        });
                        match listed {
                            Some((list_complete, total)) => {
                                *list_complete = false;
                                *total = None;
                            }
                            None => gaps.insert(0, not_compared()),
                        }
                    }
                    let snapshot = work.snapshot();
                    // Some causes have no path here, such as a recorded submodule that has no
                    // directory. Nothing is complete if it is not known which files there are.
                    if gaps.is_empty() && snapshot.content_state == ContentState::Unknown {
                        gaps.push(not_compared());
                    }
                    return Ok((Some(snapshot), answer, gaps));
                }
                Err(Stop::Failed(failed)) => return Err(failed),
                Err(Stop::Budget) => continue,
                Err(Stop::Changed(path)) => {
                    work.moved.set(true);
                    if let Some(whole) = &mut work.whole {
                        whole.changed.insert(path.clone());
                    }
                    let text = format!("{path} was cited after it changed");
                    if !work.changed.insert(path) {
                        return Err(Failed::Error(FailureCode::InternalError, text));
                    }
                }
            }
        }
    }
}

fn request_deadline(accepted: &Accepted, started: Instant) -> Option<Instant> {
    accepted
        .limits
        .wall_ms
        .and_then(|ms| started.checked_add(Duration::from_millis(ms)))
}

fn limit_for(budget: &Budget) -> Option<Gap> {
    budget.stop().and_then(Stopped::limit).map(limit)
}

pub(crate) fn budget_gaps(reason: Stopped) -> Vec<Gap> {
    let mut gaps = vec![Gap::StaleFiles {
        paths: vec![],
        list_complete: false,
        total: None,
    }];
    gaps.extend(reason.limit().map(limit));
    gaps
}

fn empty(need: Need) -> Answer {
    match need {
        Need::Definitions => Answer::Definitions { symbols: vec![] },
        Need::References => Answer::References {
            subjects: vec![],
            sites: vec![],
        },
        Need::Callers => Answer::Callers {
            subjects: vec![],
            callers: vec![],
            values: vec![],
        },
        Need::Callees => Answer::Callees {
            subjects: vec![],
            callees: vec![],
        },
        Need::Text => Answer::Search { matches: vec![] },
    }
}

/// The request stopped during preparation, before any current evidence could be read.
pub(crate) fn stopped_before_answer(
    request_id: String,
    accepted: Accepted,
    usage: Usage,
    reasons: Vec<Gap>,
) -> QueryResult {
    let answer = empty(Need::of(&accepted.query));
    QueryResult::answered(
        request_id,
        accepted.correlation_id,
        None,
        answer,
        reasons,
        usage,
    )
}

/// What is known about the files in the grant that the request leaves out. Because of them a use in
/// a requested file may have another target than the index says.
#[derive(Default)]
struct Elsewhere {
    changed: bool,
    /// What was indexed there and is still the same.
    indexed: BTreeMap<String, Entry>,
    /// Those of them that no parser here reads.
    unsupported: BTreeSet<String>,
    /// Those that are not in the index.
    skipped: BTreeSet<String>,
}

/// What is in the listing and has no content in any index. Of two names that collide, the one that
/// Git records is not on disk.
fn not_indexed(listing: &Listing) -> BTreeSet<String> {
    let skipped = listing.skipped.iter().map(|s| &s.path);
    let collided = listing.collisions.iter().map(|c| &c.recorded);
    let entries = listing.entries.iter();
    let without_content = entries.filter(|(_, entry)| !matches!(entry, Entry::File { .. }));
    let paths = skipped.chain(collided);
    paths.chain(without_content.map(|e| e.0)).cloned().collect()
}

/// Whether the path is a file, or a directory with something in it.
fn is_file_or_directory(listing: &Listing, path: &str) -> bool {
    let below = |entry: &String| {
        let rest = entry.strip_prefix(path);
        rest.is_some_and(|rest| rest.starts_with('/'))
    };
    match listing.entries.get(path) {
        Some(entry) => matches!(entry, Entry::File { .. }),
        None => {
            let mut after = listing.entries.range(path.to_owned()..);
            after.any(|(entry, _)| below(entry))
        }
    }
}

/// The number of lines, by the rule of `FileFacts::lines`: a line break at the end does not begin
/// another line, and an empty file has one.
fn lines_in(bytes: &[u8]) -> u32 {
    let lines = bytes.split_inclusive(|&b| b == b'\n').count();
    u32::try_from(lines.max(1)).unwrap_or(u32::MAX)
}

/// What can hand a symbol on.
#[derive(Clone)]
struct Offering {
    files: BTreeSet<String>,
    /// What these modules are called where another file imports or exports them.
    names: BTreeSet<String>,
    /// The places in the requested files that pass one of these modules on.
    passed_on: BTreeSet<(String, Position)>,
}

struct Work<'a> {
    /// Coverage for intermediate callers has its own scope-dependent caches.
    /// It shares the index view and deadline, never its citations.
    whole: Option<Box<Work<'a>>>,
    listed: usize,
    engine: &'a Engine,
    view: &'a View<'a>,
    scope: Scope,
    /// The paths in the request that lead to no file.
    missing: BTreeSet<String>,
    defined_in: Option<Scope>,
    /// What was indexed in scope.
    indexed: BTreeMap<String, Entry>,
    /// What is there now.
    listing: Listing,
    elsewhere: Elsewhere,
    /// Paths that differ between the two, or that differed when a citation was opened.
    changed: BTreeSet<String>,
    /// The bytes of the files that were opened.
    read: BTreeMap<String, Vec<u8>>,
    /// Where each file that was looked at makes its default export. A common name has hundreds of
    /// definitions, often many in one file, and each file is parsed once for all of them.
    default_exports: BTreeMap<String, Vec<Range<Position>>>,
    /// Only callers may exclude proven type annotations from value uses.
    /// Cache the proof once per file, across the entire traversal.
    caller_types: Option<BTreeMap<String, BTreeSet<Position>>>,
    /// The files as modules, in the language of the symbol.
    modules: OnceCell<Modules>,
    /// What [`Work::outside_imports`] found, once it was needed.
    outside: OnceCell<Vec<OutsideImport>>,
    /// What [`Work::modules_that_offer`] found, for a symbol and the file that offers it as well.
    offering: BTreeMap<(DefinitionKey, Option<String>), (Offering, bool)>,
    /// Whether a file was found changed after the files were compared with the index.
    moved: Cell<bool>,
    limits: &'a Limits,
    budget: &'a Budget,
}

/// What a search of the text found.
#[derive(Default)]
struct Unrecorded {
    /// The places, sorted, each once.
    places: Vec<(String, Position)>,
    /// The files that were too large to search.
    skipped: BTreeSet<String>,
}

impl Work<'_> {
    fn subjects(&self, name: &str) -> Result<Vec<StoredDefinition>, Stop> {
        #[cfg(test)]
        if let Some(id) = &self.engine.only_definition {
            assert!(self.is_current(&id.path));
            return Ok(self
                .view
                .definition(&id.path, &id.qualified_name)?
                .into_iter()
                .collect());
        }
        let mut definitions = self.view.definitions(name)?;
        definitions.retain(|d| {
            self.is_current(&d.path) && self.defined_in.as_ref().is_none_or(|p| p.contains(&d.path))
        });
        Ok(definitions)
    }

    /// Both references and each backwards step must account for the same
    /// spellings, open sites, unrecorded uses and files.
    fn coverage(
        &mut self,
        name: &str,
        definitions: &[StoredDefinition],
        need: Need,
    ) -> Result<Vec<Gap>, Stop> {
        let references = need == Need::References;
        let mut names = BTreeSet::from([name.to_owned()]);
        if references {
            for definition in definitions {
                // An import outside the requested scope counts too, and one outside the grant does not.
                let in_grant = |path: &str| self.engine.worktree.grant.contains(path);
                names.extend(self.view.names(definition.key, in_grant)?);
            }
        }
        let mut is_default = false;
        if references && !definitions.is_empty() {
            is_default = self.is_default_export(definitions, &names)?;
        }
        // The text is searched whatever else is open, as the answer names every reason.
        let mut unrecorded = Unrecorded::default();
        if references && let [subject] = definitions {
            let mut all = names.clone();
            if is_default {
                all.insert("default".into());
            }
            unrecorded = self.unrecorded(subject, &all)?;
        }
        let mut gaps = self.file_gaps(need, &names, unrecorded.skipped)?;
        if references {
            if definitions.len() > 1 {
                gaps.push(Gap::SeveralSymbols);
            }
            if !definitions.is_empty() {
                let places = &unrecorded.places;
                gaps.extend(self.uses_that_are_not_known(
                    definitions,
                    &names,
                    is_default,
                    places,
                )?);
            }
        } else {
            let evaluated = self.open_sites(Open::ForAnySubject, u32::MAX)?.rows;
            let evaluated = evaluated.into_iter();
            let evaluated = evaluated.filter(|s| s.reason == Some(Reason::EvaluatedCode));
            gaps.extend(unresolved(evaluated, vec![], None, self.listed));
        }

        Ok(gaps)
    }

    fn answer(&mut self, name: &str, need: Need) -> Result<(Answer, Vec<Gap>), Stop> {
        let references = need == Need::References;
        let mut definitions = self.subjects(name)?;
        let mut gaps = self.coverage(name, &definitions, need)?;
        let mut sites = vec![];
        if references {
            for (subject, definition) in definitions.iter().enumerate() {
                let found = self.view.references(definition.key)?.into_iter();
                let current = found.filter(|site| self.is_current(&site.path));
                sites.extend(current.map(|site| (subject, site)));
            }
            sites.sort_by(|(a, x), (b, y)| {
                let place = |s: &StoredSite| (s.path.clone(), s.name.at, s.kind);
                (place(x), a).cmp(&(place(y), b))
            });
        }
        let most = self.most_results();
        if definitions.len() + sites.len() > most {
            gaps.push(limit("results"));
            definitions.truncate(most);
            sites.truncate(most - definitions.len());
        }
        let symbols: Vec<Symbol> = definitions
            .into_iter()
            .map(symbol)
            .collect::<Result<_, _>>()?;
        let sites: Vec<Reference> = sites
            .into_iter()
            .map(|(to, site)| reference(to, site))
            .collect::<Result<_, _>>()?;

        self.check_citations(&symbols, sites.iter().map(|s| &s.citation), &mut gaps)?;
        let answer = if references {
            Answer::References {
                subjects: symbols,
                sites,
            }
        } else {
            Answer::Definitions { symbols }
        };
        Ok((answer, gaps))
    }

    /// Check the bytes for every symbol, site and partial-answer reason
    /// against the same view. A stale citation restarts the whole query.
    fn check_citations<'a>(
        &mut self,
        symbols: impl IntoIterator<Item = &'a Symbol>,
        sites: impl IntoIterator<Item = &'a Citation>,
        gaps: &mut Vec<Gap>,
    ) -> Result<(), Stop> {
        for symbol in symbols {
            self.open(&symbol.citation)?;
            for other in &symbol.declarations {
                self.open(&other.citation)?;
            }
        }
        for citation in sites {
            self.open(citation)?;
        }
        for gap in gaps.iter() {
            if let Gap::UnresolvedSites { sites, .. }
            | Gap::OutsideScope { sites, .. }
            | Gap::ComputedLoad { sites, .. }
            | Gap::ComputedMember { sites, .. } = gap
            {
                for site in sites {
                    self.open(&site.citation)?;
                }
            }
        }
        gaps.extend(limit_for(self.budget));
        Ok(())
    }

    /// Finds text as it is written, whatever the format of the file.
    fn search(&mut self, text: &str) -> Result<(Answer, Vec<Gap>), Stop> {
        let most = self.most_results();
        // One more than the limit shows that there are more.
        let (finder, enough) = (Finder::new(text), most.saturating_add(1));
        let find = |path: &str, bytes: &[u8]| {
            let encoding = Encoding::of(bytes, Grammar::from_path(path).is_some());
            // Binary files are not text, so the answer leaves them out without a reason.
            let is_missed = encoding != Encoding::Binary && !encoding.can_find(text);
            let found = match encoding {
                Encoding::Binary | Encoding::Wide => vec![],
                Encoding::Utf8 | Encoding::Other => places(bytes, &finder, enough),
            };
            (found, is_missed)
        };
        let (mut matches, mut not_searched) = (vec![], BTreeSet::new());
        let files: Vec<String> = self.indexed.keys().cloned().collect();
        for (path, looked) in self.look_at(files, find) {
            match looked {
                Looked::At((found, is_missed)) => {
                    if is_missed {
                        not_searched.insert(path.clone());
                    }
                    let left = enough - matches.len();
                    matches.extend(found.into_iter().take(left).map(|at| TextMatch {
                        citation: line(path.clone(), at),
                        at,
                    }));
                }
                Looked::TooLarge => _ = not_searched.insert(path),
                Looked::Changed => _ = self.changed.insert(path),
                Looked::Late => {}
            }
        }
        let mut gaps = self.file_gaps(Need::Text, &BTreeSet::new(), not_searched)?;
        if matches.len() > most {
            matches.truncate(most);
            gaps.push(limit("results"));
        }
        gaps.extend(limit_for(self.budget));
        Ok((Answer::Search { matches }, gaps))
    }

    /// Looks at the bytes of those of these files that still are what was indexed.
    fn look_at<T: Send>(
        &self,
        paths: Vec<String>,
        look: impl Fn(&str, &[u8]) -> T + Sync,
    ) -> Vec<(String, Looked<T>)> {
        let digest = |path: String| match self.indexed.get(&path) {
            Some(Entry::File { sha256 }) if self.is_current(&path) => Some((path, sha256)),
            _ => None,
        };
        let files: Vec<_> = paths.into_iter().filter_map(digest).collect();
        let looked = look_at(&self.engine.worktree, &files, self.budget, look);
        self.note_changes(&looked);
        let paths = files.into_iter().map(|(path, _)| path);
        paths.zip(looked).collect()
    }

    fn note_changes<T>(&self, looked: &[Looked<T>]) {
        if looked
            .iter()
            .any(|looked| matches!(looked, Looked::Changed))
        {
            self.moved.set(true);
        }
    }

    fn most_results(&self) -> usize {
        let most = self.limits.results.unwrap_or(u64::MAX);
        usize::try_from(most).unwrap_or(usize::MAX)
    }

    /// Whether the index still says what is at a path that the caller may ask about.
    fn is_current(&self, path: &str) -> bool {
        self.scope.contains(path) && !self.changed.contains(path)
    }

    fn check_budget(&self) -> Result<(), Stop> {
        self.budget.stop().map_or(Ok(()), |_| Err(Stop::Budget))
    }

    fn bytes(&mut self, path: &str) -> Result<&[u8], Stop> {
        if !self.read.contains_key(path) {
            let changed = || Stop::Changed(path.into());
            let Some(Entry::File { sha256 }) = self.indexed.get(path) else {
                return Err(changed());
            };
            let bytes = self
                .engine
                .worktree
                .bytes_with_budget(path, sha256, self.budget);
            self.check_budget()?;
            self.read.insert(path.into(), bytes.ok_or_else(changed)?);
        }
        Ok(&self.read[path])
    }

    /// Checks that the lines exist in the bytes that were indexed.
    fn open(&mut self, citation: &Citation) -> Result<(), Stop> {
        let bytes = self.bytes(&citation.path)?;
        // Only its own module is in an empty file, and no answer cites a file's module yet.
        let lines = if bytes.is_empty() { 0 } else { lines_in(bytes) };
        let Lines { first, last } = citation.lines;
        if first == 0 || first > last || last > lines {
            let text = format!("the index cites line {last} of {}", citation.path);
            return Err(Failed::Error(FailureCode::InternalError, text).into());
        }
        Ok(())
    }

    /// The files that keep an answer from being complete. Those that are not in a supported
    /// language are searched for `names`. The caller adds what it did not search to `skipped`.
    fn file_gaps(
        &mut self,
        need: Need,
        names: &BTreeSet<String>,
        mut skipped: BTreeSet<String>,
    ) -> Result<Vec<Gap>, Stop> {
        let (mut badly_parsed, mut unsupported) = (vec![], vec![]);
        let current = |path: &str| self.is_current(path);
        for (path, problem) in self.view.problem_files(u32::MAX, current)?.rows {
            match problem {
                Problem::Unread => _ = skipped.insert(path),
                // A text search needs no parser.
                _ if need == Need::Text => {}
                Problem::Unsupported => unsupported.push(path),
                // A data file defines nothing.
                Problem::UndecodedData if need == Need::References => badly_parsed.push(path),
                Problem::UndecodedData => {}
                Problem::Gaps(Gaps {
                    parse_errors: 0,
                    depth_cutoffs: 0,
                    ..
                }) => {}
                Problem::Gaps(_) => badly_parsed.push(path),
            }
        }
        // This can find that more files changed, so it comes before the list of those.
        let unsupported = self.with_name(unsupported, names);

        skipped.extend(not_indexed(&self.listing));
        skipped.retain(|path| self.scope.contains(path));
        skipped.extend(self.missing.iter().cloned());
        let is_rust = |path: &str| {
            let grammar = Grammar::from_path(path);
            grammar.is_some_and(|grammar| grammar.language() == Language::Rust)
        };
        let files = self.indexed.iter();
        let files = files.filter(|(path, entry)| {
            matches!(entry, Entry::File { .. }) && self.is_current(path) && is_rust(path)
        });
        let files = files.filter(|_| need != Need::Text);
        let macros = files.map(|(path, _)| path.clone()).collect();

        let mut gaps: Vec<Gap> = self.stale().into_iter().collect();
        // Those that the request leaves out are counted and not named.
        let unnamed = self.elsewhere.skipped.difference(&skipped).count() as u64;
        let (paths, total) = first(skipped.into_iter().collect(), self.listed);
        let total = total + unnamed;
        if total > 0 {
            gaps.push(Gap::SkippedFiles { paths, total });
        }
        gaps.extend(unsupported);
        let mut add = |paths: Vec<String>, gap: fn(Vec<String>, u64) -> Gap| {
            if !paths.is_empty() {
                let (paths, total) = first(paths, self.listed);
                gaps.push(gap(paths, total));
            }
        };
        add(badly_parsed, |paths, total| Gap::ParseErrors {
            paths,
            total,
        });
        add(macros, |paths, total| Gap::UnexpandedMacros {
            paths,
            total,
        });
        Ok(gaps)
    }

    /// The files that are not what was indexed, or `None` if none is known or suspected.
    fn stale(&self) -> Option<Gap> {
        let entries = &self.listing.entries;
        let unread = |path: &&String| entries.get(*path) == Some(&Entry::Unread);
        let stale = self.changed.iter().filter(|path| !unread(path));
        // Without Git, a file that is tracked and also ignored is not on the new list.
        let all_listed = self.listing.git_error.is_none();
        let (paths, total) = first(stale.cloned().collect(), self.listed);
        let could_list_all = all_listed && !self.elsewhere.changed;
        (total > 0 || !could_list_all).then(|| {
            // Unread paths go under skipped_files, and their bytes were not compared.
            let count_known = could_list_all
                && self.listing.content_state != ContentState::Unknown
                && self.listing.skipped.is_empty()
                && total == self.changed.len() as u64;
            Gap::StaleFiles {
                list_complete: could_list_all && paths.len() as u64 == total,
                paths,
                total: count_known.then_some(total),
            }
        })
    }

    /// Searches unsupported files for the names as text. This is a hint for the reader. It can miss
    /// a use, so the answer stays partial whatever it finds.
    fn with_name(&mut self, unsupported: Vec<String>, names: &BTreeSet<String>) -> Option<Gap> {
        let names = Names::new(names);
        let mut files = vec![];
        for (path, looked) in self.look_at(unsupported, |_, bytes| names.are_in(bytes)) {
            let name_found_as_text = match looked {
                Looked::At(found) => found,
                Looked::TooLarge | Looked::Late => None,
                Looked::Changed => {
                    self.changed.insert(path);
                    continue;
                }
            };
            files.push(UnsupportedFile {
                path,
                name_found_as_text,
            });
        }
        let count = |found| {
            let files = files.iter().filter(|file| file.name_found_as_text == found);
            files.count() as u64
        };
        let (with_name, without_name) = (count(Some(true)), count(Some(false)));
        let not_searched = count(None);
        files.sort_by_key(|file| file.name_found_as_text != Some(true));
        let (files, total) = first(files, self.listed);
        (total > 0).then_some(Gap::UnsupportedFiles {
            files,
            total,
            with_name,
            without_name,
            not_searched,
        })
    }

    /// What may use one of the subjects without the index knowing it.
    fn uses_that_are_not_known(
        &mut self,
        subjects: &[StoredDefinition],
        names: &BTreeSet<String>,
        is_default: bool,
        places: &[(String, Position)],
    ) -> Result<Vec<Gap>, Stop> {
        // The languages in which a module hands a subject on.
        let (mut escapes, mut held, mut members) = (false, Vec::new(), Vec::new());
        for subject in subjects {
            if self.is_member(subject)? {
                let name = &subject.name.text;
                let unsigned = name.trim_matches(['"', '\'', '-']);
                let is_number = unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
                    || matches!(unsigned, "NaN" | "Infinity")
                    // An escape can stand for a digit or a letter of these.
                    || unsigned.contains('\\');
                members.push(Member {
                    language: grammar(&subject.path)?.language(),
                    is_number,
                    can_be_called: !self.cannot_be_called(subject)?,
                });
            }
            // No call reaches it, whatever is passed on.
            if self.cannot_be_called(subject)? {
                continue;
            }
            let around = self.modules_around(subject)?;
            if !around.is_empty() {
                held.push(grammar(&subject.path)?.language());
                escapes |= !self.reads_of_the_globals(subject)?.is_empty();
            }
            // With several subjects, the text search has not accounted for each written place.
            let unsure = subjects.len() > 1 || !places.is_empty();
            escapes |= self.escapes(subject, unsure)? || self.modules_that_offer(subject, None)?.1;
        }
        // A module that is loaded by a computed name may be any of them.
        let computed = self.computed_loads(&held)?;
        let used_as_values = match escapes || !computed.is_empty() {
            true => self.values_read_by_a_computed_name(subjects)?,
            false => Vec::new(),
        };
        // And what is read from an object by a computed name may be any member. Inside the scope it
        // is a use. A value from outside can only get to an open site.
        let mut read = self.computed_members(&members)?;
        read.extend(used_as_values);
        read.sort();
        read.dedup();
        let is_read_here = read.iter().any(|(path, _)| self.scope.contains(path));
        let is_called = !read.is_empty() && members.iter().any(|m| m.can_be_called);
        let (mut in_data, mut open) = (BTreeSet::new(), vec![]);
        for name in names {
            // A name is stored as the identifiers in it, and a file has to have all of them.
            let mut files: Option<BTreeSet<String>> = None;
            for part in identifiers(name) {
                let with_part = self.view.data_files(&part)?.into_iter().collect();
                files = Some(match files {
                    None => with_part,
                    Some(files) => files.intersection(&with_part).cloned().collect(),
                });
            }
            in_data.extend(files.unwrap_or_default());
            open.extend(self.open_sites(Open::Named(name), u32::MAX)?.rows);
        }
        if is_default {
            open.extend(self.open_sites(Open::Named("default"), u32::MAX)?.rows);
        }
        open.sort_by(|a, b| (&a.path, a.name.at).cmp(&(&b.path, b.name.at)));
        let mut any = self.open_sites(Open::ForAnySubject, u32::MAX)?.rows;
        // A call by a computed name that shows all it can run is open to those only. That is
        // said for functions directly in a module, and each such call stays open to the rest.
        let mut listed = BTreeMap::new();
        for subject in subjects {
            let is_top = subject.kind == SymbolKind::Function
                && !subject.qualified_name.contains(['.', ':']);
            let among = Open::Among(is_top.then_some(subject.key));
            for site in self.open_sites(among, u32::MAX)?.rows {
                listed.insert((site.path.clone(), site.name.at), site);
            }
        }
        any.extend(listed.into_values());
        any.sort_by(|a, b| (&a.path, a.name.at).cmp(&(&b.path, b.name.at)));
        open.extend(any);
        let mut total = None;
        if escapes || !computed.is_empty() || is_called {
            // This list has the others in it and can be very long. So many rows are enough to
            // fill the list even if all of the others come first.
            let enough = u32::try_from(open.len().saturating_add(self.listed)).unwrap_or(u32::MAX);
            let all = self.open_sites(Open::All, enough)?;
            total = Some(all.total);
            open.extend(all.rows);
        }

        let mut gaps = vec![];
        let in_data: Vec<String> = in_data.into_iter().filter(|p| self.is_current(p)).collect();
        if !in_data.is_empty() {
            let (paths, total) = first(in_data, self.listed);
            gaps.push(Gap::NameInDataFile { paths, total });
        }
        // The loads are a reason only if there is an open site that they make count.
        if total.is_some_and(|total| total > 0) {
            gaps.extend(self.computed_load(computed));
        }
        if is_read_here || total.is_some_and(|total| total > 0) {
            let (sites, total) = self.shown(read);
            gaps.extend((total > 0).then_some(Gap::ComputedMember { sites, total }));
        }
        // A place without a record is counted once, also where an open site stands there. Without
        // a total the list is whole, and the same place is left out of it below.
        let mut more = vec![];
        let mut edges: Option<(&str, Vec<StoredEdge>)> = None;
        for (path, at) in places {
            if total.is_some() {
                if edges.as_ref().is_none_or(|(of, _)| of != path) {
                    edges = Some((path, self.view.edges(path)?));
                }
                let edges = edges.iter().flat_map(|(_, edges)| edges);
                if edges.into_iter().any(|edge| edge.open && edge.at == *at) {
                    continue;
                }
            }
            more.push(TextMatch {
                citation: line(path.clone(), *at),
                at: *at,
            });
        }
        let total = total.map(|total| total + more.len() as u64);
        gaps.extend(unresolved(open, more, total, self.listed));
        Ok(gaps)
    }

    /// Whether one of the subjects is what `import x from` brings from some file. Then an import
    /// can give it any name without writing one that it has.
    fn is_default_export(
        &mut self,
        subjects: &[StoredDefinition],
        names: &BTreeSet<String>,
    ) -> Result<bool, Stop> {
        if names.contains("default") {
            return Ok(true);
        }
        for subject in subjects {
            // Any file can export it, also one outside the requested scope.
            let mut places =
                BTreeMap::from([(subject.path.clone(), BTreeSet::from([subject.name.at]))]);
            for site in self.view.references(subject.key)? {
                places.entry(site.path).or_default().insert(site.name.at);
            }
            places.retain(|path, _| self.engine.worktree.grant.contains(path));
            for (path, places) in places {
                let grammar = grammar(&path)?;
                if grammar.language() != Language::TypeScript {
                    continue;
                }
                if !self.default_exports.contains_key(&path) {
                    // The file is read, so that a change in it is seen.
                    match self.elsewhere.indexed.get(&path) {
                        Some(Entry::File { sha256 }) => {
                            let outside =
                                self.engine
                                    .worktree
                                    .bytes_with_budget(&path, sha256, self.budget);
                            if self.budget.stop().is_some() {
                                return Err(Stop::Budget);
                            }
                            // One that changed meanwhile may export it now.
                            if outside.is_none() {
                                self.moved.set(true);
                                return Ok(true);
                            }
                        }
                        // A changed file outside keeps the answer from being complete anyway.
                        _ if !self.scope.contains(&path) => return Ok(true),
                        _ => _ = self.bytes(&path)?,
                    }
                    let found = self.view.default_export_places(&path)?;
                    #[cfg(test)]
                    READ_FOR_DEFAULT.with_borrow_mut(|read| read.push(path.clone()));
                    self.default_exports.insert(path.clone(), found);
                }
                let mut exported = self.default_exports[&path].iter().cloned();
                if exported.any(|place| places.range(place).next().is_some()) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The namespaces that the symbol lies in, each with its names. What lies in a class or an
    /// object is reached through that.
    fn namespaces(
        &mut self,
        of: &StoredDefinition,
    ) -> Result<Vec<(StoredDefinition, BTreeSet<String>)>, Stop> {
        let grant = &self.engine.worktree.grant;
        let mut found = vec![];
        for (end, _) in of.qualified_name.match_indices('.') {
            let around = self.view.definition(&of.path, &of.qualified_name[..end])?;
            let Some(around) = around.filter(|d| d.kind == SymbolKind::Module) else {
                return Ok(vec![]);
            };
            let names = self.view.names(around.key, |path| grant.contains(path))?;
            let mut names = BTreeSet::from_iter(names);
            names.insert(around.name.text.clone());
            found.push((around, names));
        }
        for (around, names) in &mut found {
            if self.is_default_export(std::slice::from_ref(around), names)? {
                names.insert("default".into());
            }
        }
        Ok(found)
    }

    /// The places that may use the subject or what holds it, and that have no record.
    fn unrecorded(
        &mut self,
        subject: &StoredDefinition,
        names: &BTreeSet<String>,
    ) -> Result<Unrecorded, Stop> {
        let mut found = self.places_without_record(subject, names)?;
        // What holds the symbol gives it under each name that it has itself.
        for (around, names) in self.namespaces(subject)? {
            let more = self.places_without_record(&around, &names)?;
            found.places.extend(more.places);
            found.skipped.extend(more.skipped);
        }
        // Nothing is shown in a file that changed: it has its own reason.
        found.places.retain(|(path, _)| self.is_current(path));
        found.places.sort();
        found.places.dedup();
        Ok(found)
    }

    /// The places that write the subject's name and are neither in the answer nor known to be
    /// something else. The index can say nothing about a form that its resolver does not know, so
    /// this starts from the text.
    fn places_without_record(
        &mut self,
        subject: &StoredDefinition,
        names: &BTreeSet<String>,
    ) -> Result<Unrecorded, Stop> {
        let about = Subject::new(self.view, subject)?;
        let wanted = Wanted::new(names);
        let (mut offering, is_passed_on) = self.modules_that_offer(subject, None)?;
        // An error ends the question below.
        let has_failed = Cell::new(false);
        let is_sure = || {
            let has_unsure = self.has_unsure_import(&subject.path);
            has_failed.set(has_failed.get() || has_unsure.is_err());
            has_unsure.is_ok_and(|has_unsure| !has_unsure)
        };
        let code = self
            .indexed
            .keys()
            .filter(|p| Grammar::from_path(p).is_some());
        let rows = self.view.written(wanted.names())?;
        let look = |path: &str, bytes: &[u8]| {
            let written = wanted.at(Grammar::from_path(path)?, bytes, rows.get(path)?);
            (!written.is_empty()).then_some(written)
        };
        let (mut missing, mut skipped) = (vec![], vec![]);
        // If the search does not see the definition, it does not see the other places either.
        let mut sees_definition = false;
        for (path, looked) in self.look_at(code.cloned().collect(), look) {
            let written = match looked {
                Looked::At(Some(written)) => written,
                Looked::At(None) => continue,
                // The caller names the limit.
                Looked::Late => return Ok(Unrecorded::default()),
                Looked::TooLarge => {
                    skipped.push(path);
                    continue;
                }
                Looked::Changed => return Err(Stop::Changed(path)),
            };
            // The caller names the limit.
            let Some(places) = self.with_facts(&path, written)? else {
                return Ok(Unrecorded::default());
            };
            sees_definition |=
                path == subject.path && places.written.iter().any(|w| w.at == subject.name.at);
            let without = without_record(&places, &self.view.edges(&path)?, &about, &is_sure);
            missing.extend(without.into_iter().map(|at| (path.clone(), at)));
        }
        // Used as a value, the subject can have any name in a file that the resolver takes for one
        // from elsewhere. If not, it is reached there only through a module that offers it.
        // Whether one that is not requested may give it another name. The answer does not name it.
        let escapes = is_passed_on || self.escapes(subject, !missing.is_empty())?;
        let mut is_outside = false;
        let is_unsure = self.has_unsure_import(&subject.path)?;
        if is_unsure && escapes {
            for import in self.unsure_imports(&subject.path)? {
                match self.scope.contains(&import.path) {
                    true => missing.push((import.path.clone(), import.at)),
                    false => is_outside = true,
                }
            }
        } else if is_unsure {
            let (files, passed_on) = self.follow_unsure(subject, offering)?;
            offering = files;
            if let Some(import) = passed_on {
                match self.scope.contains(&import.path) {
                    true => missing.push((import.path, import.at)),
                    false => is_outside = true,
                }
            }
        }
        // Each of these takes the subject without its name, and the answer lists none of them.
        if !self.cannot_be_called(subject)? {
            missing.extend(offering.passed_on.iter().cloned());
            if !self.modules_around(subject)?.is_empty() {
                let language = grammar(&subject.path)?.language();
                let mut places = self.computed_loads(&[language])?;
                places.extend(self.reads_of_the_globals(subject)?);
                missing.extend(places.into_iter().filter(|(path, _)| self.is_current(path)));
            }
        }
        if !sees_definition && !skipped.contains(&subject.path) {
            missing.push((subject.path.clone(), subject.name.at));
        }
        // The definition stands for the file outside that the answer does not name.
        let definition = (subject.path.clone(), subject.name.at);
        if !missing.contains(&definition)
            && (is_outside
                || self.may_be_renamed_outside(&about, names, &subject.path, &offering)?)
        {
            missing.push(definition);
        }
        Ok(Unrecorded {
            places: missing,
            skipped: skipped.into_iter().collect(),
        })
    }

    /// The written places of a file with its facts, which say what the parser saw there. `None`
    /// once the request has to stop.
    fn with_facts(&self, path: &str, written: Vec<Written>) -> Result<Option<Places>, Stop> {
        if self.budget.stop().is_some() {
            return Ok(None);
        }
        let facts = self.view.file_facts(path)?;
        Ok(Some(Places { written, facts }))
    }

    /// Whether a file in the grant that the request leaves out may give the subject another name,
    /// in a form that its resolver does not know or in a language that has none. The requested files
    /// can then use that name, and nothing in them says so. The answer does not name such a place.
    fn may_be_renamed_outside(
        &self,
        about: &Subject,
        names: &BTreeSet<String>,
        path_of: &str,
        offering: &Offering,
    ) -> Result<bool, Stop> {
        let wanted = Wanted::new(names);
        // If this fails, no such record is a proof.
        let is_sure = &|| {
            self.has_unsure_import(path_of)
                .is_ok_and(|has_unsure| !has_unsure)
        };
        let unsupported = &self.elsewhere.unsupported;
        // A file that no parser here reads can also pass a whole module on.
        let modules = Paths::new(grammar(path_of)?.language(), &offering.files);
        // It can take the module by the name that another file gives it.
        let is_named =
            |bytes: &[u8]| !offering.names.is_empty() && may_name(&offering.names, bytes);
        let files = self.elsewhere.indexed.iter();
        let files: Vec<_> = files
            .filter(|(path, _)| Grammar::from_path(path).is_some() || unsupported.contains(*path))
            .filter_map(|(path, entry)| match entry {
                Entry::File { sha256 } => Some((path.clone(), sha256)),
                _ => None,
            })
            .collect();
        let rows = self.view.written(wanted.names())?;
        let looked = look_at(&self.engine.worktree, &files, self.budget, |path, bytes| {
            match Grammar::from_path(path) {
                Some(grammar) => {
                    let written = wanted.at(grammar, bytes, rows.get(path)?);
                    (!written.is_empty()).then_some(Ok(written))
                }
                None => {
                    let may_be = may_name(names, bytes)
                        || is_named(bytes)
                        || modules.may_be_passed_on(bytes);
                    may_be.then_some(Err(()))
                }
            }
        });
        self.note_changes(&looked);
        for ((path, _), looked) in files.iter().zip(looked) {
            let written = match looked {
                Looked::At(Some(Ok(written))) => written,
                Looked::At(None) => continue,
                // The caller names the limit.
                Looked::Late => return Ok(false),
                Looked::At(Some(Err(()))) | Looked::TooLarge | Looked::Changed => return Ok(true),
            };
            // The caller names the limit.
            let Some(places) = self.with_facts(path, written)? else {
                return Ok(false);
            };
            let calls = places.facts.sites.iter();
            let calls: BTreeSet<_> = calls
                .filter(|site| site.kind == SiteKind::Call)
                .map(|site| site.name.at)
                .collect();
            // A direct call gives it no name.
            let without = without_record(&places, &self.view.edges(path)?, about, is_sure);
            if without.iter().any(|at| !calls.contains(at)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The files that offer the subject, if each import that may be a file here is one, and the first
    /// place where such an import is used as a whole.
    fn follow_unsure(
        &mut self,
        subject: &StoredDefinition,
        mut offering: Offering,
    ) -> Result<(Offering, Option<OutsideImport>), Stop> {
        let language = grammar(&subject.path)?.language();
        loop {
            let modules = Modules::new(language, offering.files.iter().map(String::as_str));
            let mut more = BTreeSet::new();
            // If the file is found and the name in it is not, the import counts once the file is
            // known to offer the module.
            let mut unsure = self.outside_imports(&subject.path)?.to_vec();
            unsure.retain(|import| modules.may_have(&import.module));
            for import in &unsure {
                if import.is_passed_on {
                    return Ok((offering, Some(import.clone())));
                }
                if import.is_offered && !offering.files.contains(&import.path) {
                    more.insert(import.path.clone());
                }
                // Another file may use it as a whole.
                if import.is_offered && self.modules_that_offer(subject, Some(&import.path))?.1 {
                    return Ok((offering, Some(import.clone())));
                }
            }
            if more.is_empty() {
                let mut names = offering.names.clone();
                if language == Language::Python {
                    // In Python it is also an attribute of the file that imports it. No record says
                    // what the member of a file is, if the resolver does not know what it stands for
                    // there. It can be a package that has one of the other modules as its member.
                    let written = unsure.iter().filter_map(|import| import.name.as_deref());
                    let written = written.flat_map(|name| name.split('.')).map(str::to_owned);
                    offering.names.extend(written);
                    names.clone_from(&offering.names);
                    names.extend(offering.files.iter().map(|path| module_name(path)));
                } else if !names.is_empty()
                    && let Some(again) = unsure.iter().find(|import| import.is_offered)
                {
                    // A file that offers a module under a name is offered again, and no record says
                    // what others do with that name.
                    return Ok((offering, Some(again.clone())));
                }
                // One that is not offered again can still be read: `run(m.inner)`.
                let mut is_used = false;
                for name in names {
                    let files = self.view.whole_name(&name)?;
                    is_used |= files.iter().any(|path| self.is_indexed(path, language));
                }
                let first = unsure.into_iter().next();
                return Ok((offering, first.filter(|_| is_used)));
            }
            for path in more {
                let found = self.modules_that_offer(subject, Some(&path))?.0;
                offering.files.extend(found.files);
                offering.names.extend(found.names);
                offering.passed_on.extend(found.passed_on);
                offering.files.insert(path);
            }
        }
    }

    fn modules_here(&self, language: Language) -> &Modules {
        self.modules.get_or_init(|| {
            let all = self.indexed.keys().chain(self.elsewhere.indexed.keys());
            let files = all.filter(|path| !is_listed(path));
            Modules::new(language, files.map(String::as_str))
        })
    }

    /// The imports and loads without a target that may be a file here, in the language of `of` and
    /// in the files that the caller may read. They come from the index, as the target of each other
    /// import does.
    fn outside_imports(&self, of: &str) -> Result<&[OutsideImport], Stop> {
        if let Some(found) = self.outside.get() {
            return Ok(found);
        }
        let language = grammar(of)?.language();
        let modules = self.modules_here(language);
        let mut found = self.view.outside_imports()?;
        found.retain(|import| {
            self.is_indexed(&import.path, language)
                && !is_looked_up(&import.module)
                && modules.may_have(&import.module)
                // The resolver knows the package, although it has no file.
                && import.folder.as_ref().is_none_or(|folder| {
                    modules.may_have_another(&import.module, folder)
                })
        });
        Ok(self.outside.get_or_init(|| found))
    }

    /// Those of them whose file the resolver did not find.
    fn unsure_imports(&self, of: &str) -> Result<impl Iterator<Item = &OutsideImport>, Stop> {
        let modules = self.modules_here(grammar(of)?.language());
        let imports = self.outside_imports(of)?.iter();
        Ok(imports.filter(|import| !modules.has_found(&import.module)))
    }

    /// Whether the caller may read the file, it is in the language, and the index knows what is in
    /// it now. A changed file is a reason of its own.
    fn is_indexed(&self, path: &str, language: Language) -> bool {
        let is_current = match self.scope.contains(path) {
            true => self.is_current(path),
            false => self.elsewhere.indexed.contains_key(path),
        };
        is_current && Grammar::from_path(path).is_some_and(|g| g.language() == language)
    }

    /// Whether any file has such an import.
    fn has_unsure_import(&self, of: &str) -> Result<bool, Stop> {
        Ok(self.unsure_imports(of)?.next().is_some())
    }

    fn computed_load(&self, loads: Vec<(String, Position)>) -> Option<Gap> {
        let (sites, total) = self.shown(loads);
        (total > 0).then_some(Gap::ComputedLoad { sites, total })
    }

    /// The places in the requested files, and the number of all.
    fn shown(&self, places: Vec<(String, Position)>) -> (Vec<TextMatch>, u64) {
        let total = places.len() as u64;
        let shown = places.into_iter().filter(|(path, _)| self.is_current(path));
        let shown = shown.map(|(path, at)| TextMatch {
            citation: line(path, at),
            at,
        });
        (first(shown.collect(), self.listed).0, total)
    }

    /// Open sites in the files that the caller may ask about, and their number there.
    fn open_sites(&self, which: Open, limit: u32) -> Result<First<StoredSite>, Stop> {
        let current = |path: &str| self.is_current(path);
        Ok(self.view.open_sites(which, limit, current)?)
    }

    /// Whether no call can reach the symbol, however it is passed on: a TypeScript interface, type
    /// alias or enum member.
    ///
    /// Such a name can also stand for something that runs, as with `interface Turn` beside
    /// `class Turn`. Then this is false, also where the rules call them two symbols.
    fn cannot_be_called(&self, subject: &StoredDefinition) -> Result<bool, Stop> {
        use SymbolKind::{EnumMember, Interface, TypeAlias};
        let never_runs = |kind| matches!(kind, EnumMember | Interface | TypeAlias);
        let language = Grammar::from_path(&subject.path).map(Grammar::language);
        if language != Some(Language::TypeScript) || !never_runs(subject.kind) {
            return Ok(false);
        }
        let place = without_numbers(&subject.qualified_name);
        let named = self.view.definitions(&subject.name.text)?;
        let mut here = named.iter().filter(|other| {
            other.path == subject.path && without_numbers(&other.qualified_name) == place
        });
        Ok(here.all(|other| never_runs(other.kind)))
    }

    /// Whether the symbol is used as a value, so that a call under any name may reach it.
    ///
    /// A use outside the requested scope counts too. It can bring the symbol to a call inside.
    fn escapes(&mut self, subject: &StoredDefinition, unsure: bool) -> Result<bool, Stop> {
        for site in self.view.references(subject.key)? {
            if self.engine.worktree.grant.contains(&site.path)
                && !matches!(
                    site.kind,
                    EdgeKind::Calls | EdgeKind::Imports | EdgeKind::ReExports
                )
                && !self.type_only(&site)?
            {
                return Ok(true);
            }
        }
        Ok(!self.held_by_an_import(subject.key)?.is_empty()
            || self.is_decorated(subject, unsure)?)
    }

    fn type_only(&mut self, site: &StoredSite) -> Result<bool, Stop> {
        if !matches!(site.kind, EdgeKind::References | EdgeKind::Implements)
            || !self.is_current(&site.path)
        {
            return Ok(false);
        }
        self.indexed_type_only(site)
    }

    /// The caller has checked that the file is current within the grant.
    fn indexed_type_only(&mut self, site: &StoredSite) -> Result<bool, Stop> {
        let Some(types) = &mut self.caller_types else {
            return Ok(false);
        };
        if !types.contains_key(&site.path) {
            types.insert(site.path.clone(), self.view.type_only_sites(&site.path)?);
        }
        Ok(types[&site.path].contains(&site.name.at))
    }

    /// The imports that bind the symbol where the binding can be had without its name being
    /// written, as in a class body.
    fn held_by_an_import(&self, key: DefinitionKey) -> Result<Vec<(String, Position)>, Stop> {
        let grant = &self.engine.worktree.grant;
        let mut places = self.view.held_by_an_import(key)?;
        places.retain(|(path, _)| grant.contains(path));
        Ok(places)
    }

    /// Where the symbol of a script can be taken from the global object by a computed name, or
    /// with the whole object.
    fn reads_of_the_globals(
        &self,
        subject: &StoredDefinition,
    ) -> Result<Vec<(String, Position)>, Stop> {
        if !self.view.is_script(&subject.path)? {
            return Ok(Vec::new());
        }
        let grant = &self.engine.worktree.grant;
        let mut places = self.view.globals_reads()?;
        places.retain(|(path, _)| grant.contains(path));
        Ok(places)
    }

    /// The module of the symbol's file and the namespaces around it, as path and name. It is
    /// empty if no module hands the symbol on: a Rust module is no value, and what stands in a
    /// class or an object is reached through that and not through a module.
    fn modules_around(&self, subject: &StoredDefinition) -> Result<Vec<(String, String)>, Stop> {
        let language = grammar(&subject.path)?.language();
        if language == Language::Rust || subject.qualified_name.is_empty() {
            return Ok(Vec::new());
        }
        let mut modules = vec![(subject.path.clone(), String::new())];
        for (end, _) in subject.qualified_name.match_indices('.') {
            let around = &subject.qualified_name[..end];
            let around = self.view.definition(&subject.path, around)?;
            let Some(around) = around.filter(|d| d.kind == SymbolKind::Module) else {
                return Ok(Vec::new());
            };
            modules.push((around.path, around.qualified_name));
        }
        Ok(modules)
    }

    /// The files whose modules can hand the symbol on, and whether one of these modules is used
    /// other than as `module.name`, an import or a re-export. Each symbol that it offers is then
    /// used as a value (ZEXP-107, EXP-COV-002), and the files are not all of them. The modules are
    /// those around the symbol, that of the file `also`, and those that import or export it or one
    /// of them again. A use outside the requested scope counts too.
    fn modules_that_offer(
        &mut self,
        subject: &StoredDefinition,
        also: Option<&str>,
    ) -> Result<(Offering, bool), Stop> {
        let asked = (subject.key, also.map(str::to_owned));
        if let Some(found) = self.offering.get(&asked) {
            return Ok(found.clone());
        }
        let around = self.modules_around(subject)?;
        if around.is_empty() {
            let files = BTreeSet::from([subject.path.clone()]);
            let names = BTreeSet::new();
            let passed_on = BTreeSet::new();
            return Ok((
                Offering {
                    files,
                    names,
                    passed_on,
                },
                false,
            ));
        }
        let grant = &self.engine.worktree.grant;
        // In Python an imported name is one of the module's own.
        let python = grammar(&subject.path)?.language() == Language::Python;
        // Each module with the names under which it has the subject, or what leads to it. None: any.
        let mut given = None;
        if !python && around.len() == 1 {
            let names = self.view.names(subject.key, |path| path == subject.path)?;
            given = Some(BTreeSet::from_iter(names));
        }
        let around = around.into_iter();
        let mut modules: Vec<_> = around
            .map(|(path, name)| (path, name, given.clone()))
            .collect();
        modules.extend(also.map(|path| (path.to_owned(), String::new(), None)));
        let offering = |key| -> Result<_, Stop> {
            let paths = self.view.offered_by(key, python)?.into_iter();
            Ok(paths.filter(|(path, ..)| grant.contains(path)))
        };
        let named = |name: Option<String>| name.map(|name| BTreeSet::from([name]));
        let direct = offering(subject.key)?;
        // The path of an `export *` is no name under which it has the subject.
        modules.extend(
            direct.map(|(path, name, is_star)| {
                (path, String::new(), named(name.filter(|_| !is_star)))
            }),
        );
        let mut names = BTreeSet::new();
        let mut seen: BTreeMap<(String, String), Option<BTreeSet<String>>> = BTreeMap::new();
        let mut is_passed_on = false;
        let mut places = BTreeSet::new();
        // One that is passed on answers the second question only. The callers need all the files.
        while let Some((path, name, mut given)) = modules.pop() {
            let key = (path.clone(), name.clone());
            if let Some(before) = seen.get(&key) {
                given = match (before, given) {
                    (None, _) => continue,
                    (Some(before), Some(now)) if now.is_subset(before) => continue,
                    (Some(before), now) => now.map(|now| now.union(before).cloned().collect()),
                };
            }
            seen.insert(key, given.clone());
            // A Python package has its modules as attributes.
            if python && name.is_empty() {
                let folders = path.match_indices('/').map(|(end, _)| &path[..end]);
                for folder in folders.chain([""]) {
                    let package = match folder {
                        "" => "__init__.py".to_owned(),
                        folder => format!("{folder}/__init__.py"),
                    };
                    if package != path && grant.contains(&package) {
                        modules.push((package, String::new(), None));
                    }
                    // Without that file no edge leads to the package.
                    if seen
                        .insert((folder.to_owned(), String::new()), None)
                        .is_none()
                    {
                        let uses = self.view.folder_uses(folder)?.into_iter();
                        for used in uses.filter(|used| grant.contains(&used.path)) {
                            is_passed_on |= used.is_passed_on;
                            if used.is_passed_on && self.is_current(&used.path) {
                                places.insert((used.path.clone(), used.at));
                            }
                            if let Some(name) = used.name {
                                names.insert(name);
                                modules.push((used.path, String::new(), None));
                            }
                        }
                    }
                }
            }
            let Some(module) = self.view.definition(&path, &name)? else {
                continue;
            };
            let sites = self.view.passed_on(module.key)?.into_iter();
            let mut found: Vec<_> = sites.map(|site| (site.path, site.name.at)).collect();
            found.retain(|(path, _)| grant.contains(path));
            found.extend(self.held_by_an_import(module.key)?);
            is_passed_on |= !found.is_empty();
            places.extend(found.into_iter().filter(|(path, _)| self.is_current(path)));
            // A namespace of a TypeScript script is a name in every other file, and no edge
            // leads there from where it is written without a link.
            if !python && !name.is_empty() {
                let last = name.rsplit('.').next().unwrap_or_default();
                // Other scripts may add to it, and what passes theirs on passes this one.
                let same = self.view.definitions(last)?.into_iter();
                let same =
                    same.filter(|d| d.kind == SymbolKind::Module && d.qualified_name == name);
                let same = same.filter(|d| grant.contains(&d.path));
                modules.extend(same.map(|d| (d.path, d.qualified_name, None)));
                let elsewhere = |other: &str| other != path && grant.contains(other);
                let open = self.view.open_sites(Open::Named(last), 1, elsewhere)?;
                is_passed_on |= !open.rows.is_empty();
            }
            let by: Vec<_> = offering(module.key)?.collect();
            for (path, name, is_star) in by {
                names.extend(name.clone());
                let given = match (name.filter(|_| !is_star), &given) {
                    (Some(name), _) => named(Some(name)),
                    // `export *` brings what the file doesn't export itself by the same name.
                    (None, Some(given)) => {
                        let mut left = given.clone();
                        for name in given {
                            if self.view.hides(&path, name)? {
                                left.remove(name);
                            }
                        }
                        if left.is_empty() {
                            continue;
                        }
                        Some(left)
                    }
                    (None, None) => None,
                };
                modules.push((path, String::new(), given));
            }
        }
        // `const { inner: kept } = require("./outer")` keeps the module `inner`. What a load gives is
        // not followed, so the place is open and has only the name. Python's rule for a load counts
        // each member that is kept.
        if !python {
            for name in &names {
                if is_passed_on {
                    break;
                }
                let kept = self.view.kept_by_name(name)?;
                is_passed_on = kept.iter().any(|path| grant.contains(path));
            }
        }
        let files = seen.into_keys().map(|(path, _)| path).collect();
        let passed_on = places;
        let offering = Offering {
            files,
            names,
            passed_on,
        };
        let found = (offering, is_passed_on);
        self.offering.insert(asked, found.clone());
        Ok(found)
    }

    /// The places that load a module of one of these languages by a computed path. Any module of
    /// the language may be reached through one, so it counts as a written path of each does.
    fn computed_loads(&self, languages: &[Language]) -> Result<Vec<(String, Position)>, Stop> {
        if languages.is_empty() {
            return Ok(Vec::new());
        }
        let grant = &self.engine.worktree.grant;
        let mut loads = self.view.computed_loads()?;
        loads.retain(|(path, _)| {
            let language = Grammar::from_path(path).map(|g| g.language());
            // What the index says about a file that changed is about another one.
            let is_current = match self.scope.contains(path) {
                true => !self.changed.contains(path),
                false => self.elsewhere.indexed.contains_key(path),
            };
            grant.contains(path) && is_current && language.is_some_and(|l| languages.contains(&l))
        });
        Ok(loads)
    }

    /// Whether the symbol is a member of a class or an object. A module's own have rules of their
    /// own, and what stands in a function is no member of it.
    fn is_member(&self, subject: &StoredDefinition) -> Result<bool, Stop> {
        let Some((around, _)) = subject.qualified_name.rsplit_once('.') else {
            return Ok(false);
        };
        use SymbolKind::{Function, Method, Module};
        let around = self.view.definition(&subject.path, around)?;
        Ok(around.is_none_or(|around| !matches!(around.kind, Function | Method | Module)))
    }

    /// The places that use a member by a computed name and can reach one of these languages: any
    /// in the requested scope, and those outside it that keep the value. A value
    /// from outside is only a use if it is called. A key that gives a number can only mean a member
    /// with a number as its name.
    fn computed_members(&self, members: &[Member]) -> Result<Vec<(String, Position)>, Stop> {
        if members.is_empty() {
            return Ok(Vec::new());
        }
        let grant = &self.engine.worktree.grant;
        let places = self.view.computed_members()?.into_iter();
        let counts = |place: &ComputedUse| {
            let language = Grammar::from_path(&place.path).map(|g| g.language());
            // What the index says about a file that changed is about another one.
            let is_current = match self.scope.contains(&place.path) {
                true => self.is_current(&place.path),
                false => place.is_kept && self.elsewhere.indexed.contains_key(&place.path),
            };
            // The search for the name sees a constant that the caller may read.
            let is_known = place.is_number
                || (place.constant.as_ref()).is_some_and(|path| grant.contains(path));
            let is_inside = self.scope.contains(&place.path);
            let is_meant = |member: &Member| {
                Some(member.language) == language
                    && (member.is_number || !is_known)
                    && (member.can_be_called || is_inside)
            };
            !place.is_item && is_current && members.iter().any(is_meant)
        };
        Ok(places.filter(counts).map(|p| (p.path, p.at)).collect())
    }

    /// The places in the requested scope that take a value out of an object by a computed name and
    /// keep it, in the language of a subject. One that is used as a value may be in any object, and
    /// what gets the value may call it in code that is not here: `sorted(all, key=o[key])`.
    fn values_read_by_a_computed_name(
        &self,
        subjects: &[StoredDefinition],
    ) -> Result<Vec<(String, Position)>, Stop> {
        let language = |path: &str| Grammar::from_path(path).map(Grammar::language);
        let mut languages = Vec::new();
        for subject in subjects {
            if !self.cannot_be_called(subject)? {
                languages.extend(language(&subject.path));
            }
        }
        let grant = &self.engine.worktree.grant;
        let mut places = self.view.computed_members()?;
        places.retain(|place| {
            let is_known = place.is_number
                || (place.constant.as_ref()).is_some_and(|path| grant.contains(path));
            place.is_kept
                && !is_known
                && self.is_current(&place.path)
                && language(&place.path).is_some_and(|l| languages.contains(&l))
        });
        Ok(places.into_iter().map(|p| (p.path, p.at)).collect())
    }

    /// Whether a decorator or an attribute may have received the symbol.
    fn is_decorated(&mut self, subject: &StoredDefinition, unsure: bool) -> Result<bool, Stop> {
        let mut lines = Vec::new();
        for (number, line) in decorator_lines(subject, self.bytes(&subject.path)?) {
            let name = line.trim_ascii().strip_prefix(b"@").and_then(|rest| {
                rest.split(|&byte| byte == b'#')
                    .next()
                    .map(<[u8]>::trim_ascii)
            });
            if !matches!(name, Some(b"staticmethod" | b"classmethod")) {
                return Ok(true);
            }
            lines.push(number);
        }
        if lines.is_empty() {
            return Ok(false);
        }
        // An unaccounted-for place can still keep the method, as in a named getattr read.
        if unsure
            || subject.kind != SymbolKind::Method
            || Grammar::from_path(&subject.path) != Some(Grammar::Python)
            || !self.changed.is_empty()
            || self.moved.get()
            || self.elsewhere.changed
            || !self.elsewhere.skipped.is_empty()
            || self.listing.content_state == ContentState::Unknown
        {
            return Ok(true);
        }
        let proved = self.view.builtin_method_wrappers(&subject.path)?;
        if !lines.iter().all(|line| proved.contains(line)) {
            return Ok(true);
        }
        // Decorating a containing class may hand its methods on with it.
        let mut name = subject.qualified_name.as_str();
        while let Some((container, _)) = name.rsplit_once('.') {
            let Some(outer) = self.view.definition(&subject.path, container)? else {
                return Ok(true);
            };
            if outer.kind == SymbolKind::Class
                && decorator_lines(&outer, self.bytes(&subject.path)?)
                    .next()
                    .is_some()
            {
                return Ok(true);
            }
            name = container;
        }
        Ok(false)
    }

    /// The bytes that were indexed, for the files in scope only (EXP-ISO-001).
    fn snapshot(&self) -> Snapshot {
        let is_whole = self.engine.worktree.grant.is_whole();
        let same = self.changed.is_empty();
        let (now, then) = (&self.listing, &self.view.snapshot);
        Snapshot {
            rule: WORKTREE_RULE.into(),
            digest: digest(&self.indexed),
            configuration_digest: then.configuration_digest.clone(),
            // These compare the files on disk with the commit, and not the indexed ones.
            uncommitted_changes: now.uncommitted_changes.filter(|_| same),
            content_state: if same {
                now.content_state
            } else {
                ContentState::Unknown
            },
            base: if same { &now.base } else { &then.base }
                .clone()
                .filter(|_| is_whole),
        }
    }
}

/// Looks for a decorator or attribute in the header of each declaration. A sign in a comment
/// counts as well, so an unfamiliar header keeps the answer open.
fn decorator_lines<'a>(
    subject: &'a StoredDefinition,
    bytes: &'a [u8],
) -> impl Iterator<Item = (u32, &'a [u8])> {
    let others = subject.declarations.iter();
    let others = others.map(|d| d.extent.first..=d.at.line);
    let places: Vec<_> = std::iter::once(subject.extent.first..=subject.name.at.line)
        .chain(others)
        .collect();
    let has_sign = |line: &[u8]| line.contains(&b'@') || line.windows(2).any(|two| two == b"#[");
    (1..)
        .zip(bytes.split(|&byte| byte == b'\n'))
        .filter(move |(number, line)| {
            has_sign(line) && places.iter().any(|place| place.contains(number))
        })
}

/// What decides which computed reads can mean a member of a class or an object.
struct Member {
    language: Language,
    /// Whether its name is a number.
    is_number: bool,
    can_be_called: bool,
}

/// The name without the `~2` that tells symbols of one name apart.
fn without_numbers(qualified_name: &str) -> String {
    let mut parts = qualified_name.split('~');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |name, part| {
        name + part.trim_start_matches(|c: char| c.is_ascii_digit())
    })
}

/// The sites in the order given, each place once. `total` is their number if not all are given.
/// The open sites and, after them, the `places` that the index has no record of. `total` counts
/// both where the list of sites is not whole.
fn unresolved(
    sites: impl IntoIterator<Item = StoredSite>,
    places: Vec<TextMatch>,
    total: Option<u64>,
    listed: usize,
) -> Option<Gap> {
    let mut seen = BTreeSet::new();
    let sites = sites.into_iter().map(|site| TextMatch {
        at: site.name.at,
        citation: line_of(site),
    });
    let all = sites.chain(places);
    let (sites, given) = first(
        all.filter(|site| seen.insert(site.clone())).collect(),
        listed,
    );
    let total = total.unwrap_or(given);
    (total > 0).then_some(Gap::UnresolvedSites { sites, total })
}

fn limit(name: &str) -> Gap {
    Gap::LimitReached { limit: name.into() }
}

/// The first entries of a list and the length of all of it.
fn first<T>(mut all: Vec<T>, listed: usize) -> (Vec<T>, u64) {
    let total = all.len() as u64;
    all.truncate(listed);
    (all, total)
}

fn line_of(site: StoredSite) -> Citation {
    line(site.path, site.name.at)
}

fn line(path: String, at: Position) -> Citation {
    Citation {
        path,
        lines: Lines {
            first: at.line,
            last: at.line,
        },
    }
}

/// The parser that a file's facts come from.
fn grammar(path: &str) -> Result<Grammar, Failed> {
    let text = || format!("the index has code from {path}, which this version cannot read");
    Grammar::from_path(path).ok_or_else(|| Failed::Error(FailureCode::InternalError, text()))
}

/// Our own code decides too what counts as a definition and what a use refers to. So the version
/// names the rules, which can differ between two builds with the same numbers (EXP-ACC-006). The
/// start of the digest is enough to tell them apart, and the caller pays for every digit.
fn with_rules(mut producer: Producer) -> Producer {
    producer.version += &format!(" rules {}", &RULES[..12]);
    producer
}

fn symbol(definition: StoredDefinition) -> Result<Symbol, Failed> {
    let grammar = grammar(&definition.path)?;
    let declaration = |d: zexplore_syntax::facts::Declaration| Declaration {
        name_at: d.at,
        citation: Citation {
            path: definition.path.clone(),
            lines: d.extent,
        },
    };
    let declarations = definition.declarations.into_iter().map(declaration);
    Ok(Symbol {
        declarations: declarations.collect(),
        qualified_name: definition.qualified_name,
        kind: definition.kind,
        language: grammar.language(),
        name_at: definition.name.at,
        citation: Citation {
            path: definition.path,
            lines: definition.extent,
        },
        evidence: Evidence {
            class: EvidenceClass::Syntactic,
            producer: with_rules(grammar.producer()),
        },
    })
}

fn reference<T>(to: T, site: StoredSite) -> Result<Reference<T>, Failed> {
    let resolver = resolve::producer(grammar(&site.path)?.language(), &site.path);
    Ok(Reference {
        kind: site.kind,
        from: site.from.clone().unwrap_or_default(),
        to,
        at: site.name.at,
        evidence: Evidence {
            class: site.class,
            producer: with_rules(resolver),
        },
        citation: line_of(site),
    })
}

#[cfg(test)]
#[path = "engine_tests.rs"]
pub(crate) mod tests;
