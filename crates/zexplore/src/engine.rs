//! Answers a [`Query`] from one generation of the index and the files that are on disk now.
//!
//! An answer describes the bytes that were indexed. The engine first compares them with the files
//! in scope, leaves out everything in a file that changed, and names that file (EXP-FRESH-004).
//! It then reads every file that it cites, so each citation opens to the bytes it was made from
//! (EXP-EVD-001). It writes nothing, runs nothing and needs no network (EXP-PRIV-001).
//!
//! Results are limited to the scope of the request, and so is the subject of a references query: a
//! symbol defined outside the scope is not found.
use crate::request::{Accepted, Limits, Part, Query, Refusal, Refused};
use crate::result::{
    Answer, Citation, FailureCode, Gap, QueryResult, Reference, Symbol, TextMatch, UnsupportedFile,
    Usage,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;
use zexplore_index::data::identifiers;
use zexplore_index::snapshot::{ContentState, Sha256, Snapshot, WORKTREE_RULE};
use zexplore_index::store::{
    First, Open, OpenError, Problem, Reader, StoredDefinition, StoredFile, StoredSite, View,
};
use zexplore_index::worktree::{
    Entry, Known, ListError, Listing, Scope, Worktree, changes, digest,
};
use zexplore_syntax::edges::{EdgeKind, Reason};
use zexplore_syntax::evidence::{Evidence, EvidenceClass};
use zexplore_syntax::facts::{Gaps, Language, Lines};
use zexplore_syntax::lang::Grammar;

/// How many files or sites a reason lists. Its total counts all of them.
pub const LISTED: usize = 20;

pub struct Engine {
    pub worktree: Worktree,
    /// The directory that holds the index.
    pub index: PathBuf,
    pub configuration: Sha256,
}

/// Why there is no answer.
struct Failed(FailureCode, String);

impl From<OpenError> for Failed {
    fn from(error: OpenError) -> Failed {
        Failed(FailureCode::ReadError, error.to_string())
    }
}

/// Why one attempt at an answer ended early.
enum Stop {
    Failed(Failed),
    /// This file is not the one that was indexed any more.
    Changed(String),
}

impl<E: Into<Failed>> From<E> for Stop {
    fn from(error: E) -> Stop {
        Stop::Failed(error.into())
    }
}

type Answered = (Option<Snapshot>, Answer, Vec<Gap>);

impl Engine {
    pub fn answer(&self, request_id: String, accepted: Accepted) -> QueryResult {
        let started = Instant::now();
        let id = accepted.correlation_id.clone();
        if let Query::Search { .. } = accepted.query {
            let refusal = Refusal {
                refused: Refused::Unsupported(Part::Operation),
                correlation_id: id,
            };
            return QueryResult::refused(request_id, refusal);
        }
        let answered = self.run(&accepted, started, || ());
        let usage = Usage {
            // The change check does not say how much it read.
            bytes_read: None,
            wall_ms: Some(started.elapsed().as_millis() as u64),
        };
        match answered {
            Ok((snapshot, answer, gaps)) => {
                QueryResult::answered(request_id, id, snapshot, answer, gaps, usage)
            }
            Err(Failed(code, text)) => QueryResult::failed(request_id, id, code, text, usage),
        }
    }

    /// `checked` runs after the files were compared with the index. A test changes one there.
    fn run(
        &self,
        accepted: &Accepted,
        started: Instant,
        checked: impl FnOnce(),
    ) -> Result<Answered, Failed> {
        let (name, path, references) = match &accepted.query {
            Query::Definitions { name, path } => (name, path, false),
            Query::References { name, path } => (name, path, true),
            Query::Search { .. } => unreachable!("refused before"),
        };
        let bad_scope = |_| {
            Failed(
                FailureCode::InternalError,
                "the scope was not checked".into(),
            )
        };
        let grant = &self.worktree.grant;
        let scope = match &accepted.scope {
            Some(paths) => grant.narrow(paths).map_err(bad_scope)?,
            None => grant.clone(),
        };
        let defined_in = path.as_ref().map(|path| Scope::paths(&[path]));
        let defined_in = defined_in.transpose().map_err(bad_scope)?;

        let mut reader = match Reader::open(&self.index, &self.configuration) {
            // Nothing can be compared with the files, so no list of changed ones is complete.
            Err(OpenError::NoIndex | OpenError::Unusable { .. } | OpenError::Locked) => {
                let gap = Gap::StaleFiles {
                    paths: vec![],
                    list_complete: false,
                };
                return Ok((None, empty(references), vec![gap]));
            }
            reader => reader?,
        };
        let view = reader.view()?;
        let files = view.files()?;
        let context = view.check_context()?.unwrap_or_default();
        // What was indexed in a scope, and what is there now.
        let compare = |scope: &Scope, narrowed| {
            let files = files.iter().filter(|file| scope.contains(&file.path));
            let entry = |file: &StoredFile| (file.path.clone(), file.entry.clone());
            let indexed: BTreeMap<String, Entry> = files.clone().map(entry).collect();
            let record = |f: &StoredFile| (f.path.clone(), f.entry.clone(), f.check_record.clone());
            let mut known = Known::restore(scope.clone(), &context, files.map(record));
            let listing = self.worktree.check(narrowed, &mut known);
            let listing = listing.map_err(|e| match e {
                ListError::Scope(e) => bad_scope(e),
                ListError::Moving => {
                    let text = "the repository kept changing, try again";
                    Failed(FailureCode::ReadError, text.into())
                }
                // Only a check with a time limit stops, and this one has none.
                ListError::Stopped => {
                    let text = "the time to compare the files with the index was up";
                    Failed(FailureCode::ReadError, text.into())
                }
            })?;
            Ok::<_, Failed>((indexed, listing))
        };
        let narrowed = accepted.scope.as_deref();
        // The target of a use can depend on any file in the grant, such as one that passes the
        // name on. A definition comes from its own file.
        let mut elsewhere = Elsewhere::default();
        if references && narrowed.is_some() {
            let (indexed, listing) = compare(grant, None)?;
            let outside = |path: &str| grant.contains(path) && !scope.contains(path);
            let changed = changes(&indexed, &listing.entries);
            let mut skipped = not_indexed(&listing);
            // What the index says about a file that changed is about another one.
            let current = |path: &str| outside(path) && !changed.contains_key(path);
            for (path, problem) in view.problem_files(u32::MAX, current)?.rows {
                if let Problem::Unread = problem {
                    skipped.insert(path);
                }
            }
            skipped.retain(|path| outside(path));
            elsewhere.skipped = skipped;
            let unread = |path: &String| listing.entries.get(path) == Some(&Entry::Unread);
            elsewhere.changed = listing.git_error.is_some()
                || changed.keys().any(|path| outside(path) && !unread(path));
        }
        let (indexed, listing) = compare(&scope, narrowed)?;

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
                is_file_or_directory(&compare(&at, Some(only))?.1, path)
            };
            if !is_there {
                missing.insert(path.clone());
            }
        }
        let mut work = Work {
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
            limits: &accepted.limits,
            started,
        };
        // Each round that ends early has to add one changed file, so this ends.
        loop {
            match work.answer(name, references) {
                Ok((answer, mut gaps)) => {
                    let snapshot = work.snapshot();
                    // Some causes have no path here, such as a recorded submodule that has no
                    // directory. Nothing is complete if it is not known which files there are.
                    if gaps.is_empty() && snapshot.content_state == ContentState::Unknown {
                        gaps.push(Gap::StaleFiles {
                            paths: vec![],
                            list_complete: false,
                        });
                    }
                    return Ok((Some(snapshot), answer, gaps));
                }
                Err(Stop::Failed(failed)) => return Err(failed),
                Err(Stop::Changed(path)) => {
                    let text = format!("{path} was cited after it changed");
                    if !work.changed.insert(path) {
                        return Err(Failed(FailureCode::InternalError, text));
                    }
                }
            }
        }
    }
}

fn empty(references: bool) -> Answer {
    if references {
        Answer::References {
            subjects: vec![],
            sites: vec![],
        }
    } else {
        Answer::Definitions { symbols: vec![] }
    }
}

/// What is known about the files in the grant that the request leaves out. Because of them a use in
/// a requested file may have another target than the index says.
#[derive(Default)]
struct Elsewhere {
    changed: bool,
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

struct Work<'a> {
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
    limits: &'a Limits,
    started: Instant,
}

impl Work<'_> {
    fn answer(&mut self, name: &str, references: bool) -> Result<(Answer, Vec<Gap>), Stop> {
        if self.is_late() {
            return Ok((empty(references), vec![limit("wall_ms")]));
        }
        let mut definitions = self.view.definitions(name)?;
        definitions.retain(|d| {
            self.is_current(&d.path) && self.defined_in.as_ref().is_none_or(|p| p.contains(&d.path))
        });
        let mut gaps = self.file_gaps(references)?;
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
            if definitions.len() > 1 {
                gaps.push(Gap::SeveralSymbols);
            }
            if !definitions.is_empty() {
                gaps.extend(self.uses_that_are_not_known(&definitions)?);
            }
        } else {
            let evaluated = self.open_sites(Open::ForAnySubject, u32::MAX)?.rows;
            let evaluated = evaluated.into_iter();
            let evaluated = evaluated.filter(|s| s.reason == Some(Reason::EvaluatedCode));
            gaps.extend(unresolved(evaluated, None));
        }

        let most = self.limits.results.unwrap_or(u64::MAX);
        let most = usize::try_from(most).unwrap_or(usize::MAX);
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

        let open = gaps.iter().flat_map(|gap| match gap {
            Gap::UnresolvedSites { sites, .. } => sites.as_slice(),
            _ => &[],
        });
        let cited: Vec<Citation> = (symbols.iter().map(|s| &s.citation))
            .chain(sites.iter().map(|s| &s.citation))
            .chain(open.map(|s| &s.citation))
            .cloned()
            .collect();
        for citation in &cited {
            self.open(citation)?;
        }
        if self.is_late() {
            gaps.push(limit("wall_ms"));
        }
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

    /// The limit is looked at between steps, so a step that is running is not cut short.
    fn is_late(&self) -> bool {
        let limit = self.limits.wall_ms;
        limit.is_some_and(|ms| self.started.elapsed().as_millis() >= u128::from(ms))
    }

    /// Whether the index still says what is at a path that the caller may ask about.
    fn is_current(&self, path: &str) -> bool {
        self.scope.contains(path) && !self.changed.contains(path)
    }

    fn bytes(&mut self, path: &str) -> Result<&[u8], Stop> {
        if !self.read.contains_key(path) {
            let changed = || Stop::Changed(path.into());
            let Some(Entry::File { sha256 }) = self.indexed.get(path) else {
                return Err(changed());
            };
            let bytes = self.engine.worktree.bytes(path, sha256);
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
            return Err(Failed(FailureCode::InternalError, text).into());
        }
        Ok(())
    }

    /// The files that keep an answer from being complete, whatever its subject is.
    fn file_gaps(&self, references: bool) -> Result<Vec<Gap>, Stop> {
        let entries = &self.listing.entries;
        let unread = |path: &String| entries.get(path) == Some(&Entry::Unread);
        let stale: Vec<String> = self
            .changed
            .iter()
            .filter(|p| !unread(p))
            .cloned()
            .collect();
        // Without Git, a file that is tracked and also ignored is not on the new list.
        let all_listed = self.listing.git_error.is_none();

        let mut skipped = not_indexed(&self.listing);
        skipped.retain(|path| self.scope.contains(path));
        skipped.extend(self.missing.iter().cloned());
        let (mut badly_parsed, mut unsupported) = (vec![], vec![]);
        let current = |path: &str| self.is_current(path);
        for (path, problem) in self.view.problem_files(u32::MAX, current)?.rows {
            match problem {
                Problem::Unread => _ = skipped.insert(path),
                Problem::Unsupported => unsupported.push(path),
                // A data file defines nothing.
                Problem::UndecodedData if references => badly_parsed.push(path),
                Problem::UndecodedData => {}
                Problem::Gaps(Gaps {
                    parse_errors: 0,
                    depth_cutoffs: 0,
                    ..
                }) => {}
                Problem::Gaps(_) => badly_parsed.push(path),
            }
        }
        let is_rust = |path: &str| {
            let grammar = Grammar::from_path(path);
            grammar.is_some_and(|grammar| grammar.language() == Language::Rust)
        };
        let files = self.indexed.iter();
        let files = files.filter(|(path, entry)| {
            matches!(entry, Entry::File { .. }) && self.is_current(path) && is_rust(path)
        });
        let macros = files.map(|(path, _)| path.clone()).collect();

        let mut gaps = vec![];
        if !stale.is_empty() || !all_listed || self.elsewhere.changed {
            let (paths, total) = first(stale);
            gaps.push(Gap::StaleFiles {
                list_complete: all_listed && !self.elsewhere.changed && paths.len() as u64 == total,
                paths,
            });
        }
        // Those that the request leaves out are counted and not named.
        let unnamed = self.elsewhere.skipped.difference(&skipped).count() as u64;
        let (paths, total) = first(skipped.into_iter().collect());
        let total = total + unnamed;
        if total > 0 {
            gaps.push(Gap::SkippedFiles { paths, total });
        }
        let mut add = |paths: Vec<String>, gap: fn(Vec<String>, u64) -> Gap| {
            if !paths.is_empty() {
                let (paths, total) = first(paths);
                gaps.push(gap(paths, total));
            }
        };
        add(unsupported, |paths, total| Gap::UnsupportedFiles {
            files: paths
                .into_iter()
                .map(|path| UnsupportedFile {
                    path,
                    name_found_as_text: None,
                })
                .collect(),
            total,
            with_name: 0,
            without_name: 0,
            not_searched: total,
        });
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

    /// What may use one of the subjects without the index knowing it.
    fn uses_that_are_not_known(&mut self, subjects: &[StoredDefinition]) -> Result<Vec<Gap>, Stop> {
        let (mut names, mut escapes) = (BTreeSet::new(), false);
        for subject in subjects {
            // An import outside the requested scope counts too, and one outside the grant does not.
            let in_grant = |path: &str| self.engine.worktree.grant.contains(path);
            names.extend(self.view.names(subject.key, in_grant)?);
            escapes |= self.escapes(subject)?;
        }
        let (mut in_data, mut open) = (BTreeSet::new(), vec![]);
        for name in &names {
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
        open.sort_by(|a, b| (&a.path, a.name.at).cmp(&(&b.path, b.name.at)));
        open.extend(self.open_sites(Open::ForAnySubject, u32::MAX)?.rows);
        let mut total = None;
        if escapes {
            // This list has the others in it and can be very long. So many rows are enough to
            // fill the list even if all of the others come first.
            let enough = u32::try_from(open.len() + LISTED).unwrap_or(u32::MAX);
            let all = self.open_sites(Open::All, enough)?;
            total = Some(all.total);
            open.extend(all.rows);
        }

        let mut gaps = vec![];
        let in_data: Vec<String> = in_data.into_iter().filter(|p| self.is_current(p)).collect();
        if !in_data.is_empty() {
            let (paths, total) = first(in_data);
            gaps.push(Gap::NameInDataFile { paths, total });
        }
        gaps.extend(unresolved(open, total));
        Ok(gaps)
    }

    /// Open sites in the files that the caller may ask about, and their number there.
    fn open_sites(&self, which: Open, limit: u32) -> Result<First<StoredSite>, Stop> {
        let current = |path: &str| self.is_current(path);
        Ok(self.view.open_sites(which, limit, current)?)
    }

    /// Whether the symbol is used as a value, so that a call under any name may reach it.
    ///
    /// A use outside the requested scope counts too. It can bring the symbol to a call inside.
    fn escapes(&mut self, subject: &StoredDefinition) -> Result<bool, Stop> {
        use EdgeKind::{Calls, Imports, ReExports};
        let grant = &self.engine.worktree.grant;
        let uses = self.view.references(subject.key)?;
        let as_value = |s: &StoredSite| {
            grant.contains(&s.path) && !matches!(s.kind, Calls | Imports | ReExports)
        };
        Ok(uses.iter().any(as_value) || self.is_decorated(subject)?)
    }

    /// Whether a decorator or an attribute may have received the symbol. The index does not record
    /// it, so this looks for its sign between the start of the definition and the name. It also
    /// takes a sign in a comment there for one, which is cautious.
    fn is_decorated(&mut self, subject: &StoredDefinition) -> Result<bool, Stop> {
        let (first, last) = (subject.extent.first as usize, subject.name.at.line as usize);
        let mut lines = self.bytes(&subject.path)?.split(|&b| b == b'\n');
        let before = lines.by_ref().skip(first.saturating_sub(1));
        let mut before = before.take((last + 1).saturating_sub(first));
        Ok(before.any(|line| line.contains(&b'@') || line.windows(2).any(|two| two == b"#[")))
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

/// The sites in the order given, each place once. `total` is their number if not all are given.
fn unresolved(sites: impl IntoIterator<Item = StoredSite>, total: Option<u64>) -> Option<Gap> {
    let mut seen = BTreeSet::new();
    let places = sites.into_iter().map(|site| TextMatch {
        at: site.name.at,
        citation: line_of(site),
    });
    let (sites, given) = first(places.filter(|site| seen.insert(site.clone())).collect());
    let total = total.unwrap_or(given);
    (total > 0).then_some(Gap::UnresolvedSites { sites, total })
}

fn limit(name: &str) -> Gap {
    Gap::LimitReached { limit: name.into() }
}

/// The first entries of a list and the length of all of it.
fn first<T>(mut all: Vec<T>) -> (Vec<T>, u64) {
    let total = all.len() as u64;
    all.truncate(LISTED);
    (all, total)
}

fn line_of(site: StoredSite) -> Citation {
    let line = site.name.at.line;
    Citation {
        path: site.path,
        lines: Lines {
            first: line,
            last: line,
        },
    }
}

/// The parser that a file's facts come from.
fn grammar(path: &str) -> Result<Grammar, Failed> {
    let text = || format!("the index has code from {path}, which this version cannot read");
    Grammar::from_path(path).ok_or_else(|| Failed(FailureCode::InternalError, text()))
}

fn symbol(definition: StoredDefinition) -> Result<Symbol, Failed> {
    let grammar = grammar(&definition.path)?;
    Ok(Symbol {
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
            producer: grammar.producer(),
        },
    })
}

fn reference(to: usize, site: StoredSite) -> Result<Reference, Failed> {
    Ok(Reference {
        kind: site.kind,
        from: site.from.clone().unwrap_or_default(),
        to,
        at: site.name.at,
        evidence: Evidence {
            class: site.class,
            producer: grammar(&site.path)?.producer(),
        },
        citation: line_of(site),
    })
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
