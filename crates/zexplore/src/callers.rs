//! EXP-ACC-003. Follow calls in either direction in one view. A symbol's shortest
//! distance and the best evidence within the requested depth can differ.
use super::*;
use crate::result::{CallHit, CallSite, Certainty, Target};
use std::collections::{VecDeque, btree_map::Entry};
use zexplore_index::store::StoredCall;

#[path = "callees.rs"]
mod callees;

fn identity(d: &StoredDefinition) -> Target {
    Target {
        path: d.path.clone(),
        qualified_name: d.qualified_name.clone(),
    }
}

struct Step {
    next: Target,
    certainty: Certainty,
    class: EvidenceClass,
}

#[derive(Default)]
struct Walk {
    hits: BTreeMap<Target, CallHit>,
    values: Vec<Reference<Target>>,
    open: Vec<TextMatch>,
    // Byte ranges of lines containing an @, collected once per expanded file.
    decorator_lines: BTreeMap<String, BTreeMap<u32, std::ops::Range<usize>>>,
    constructor_writes: BTreeMap<Language, bool>,
    gaps: Vec<Gap>,
    /// Count each call once even when several candidates cross the boundary.
    outside: BTreeSet<(String, Position)>,
    outside_files: BTreeSet<String>,
    unknown_outside: bool,
    left: usize,
    truncated: bool,
}

impl Walk {
    fn mark_open(&mut self, path: &str, at: Position) {
        self.open.push(TextMatch {
            at,
            citation: line(path.to_owned(), at),
        });
    }

    fn add_gaps(&mut self, gaps: impl IntoIterator<Item = Gap>) {
        for gap in gaps {
            if !self.gaps.contains(&gap) {
                self.gaps.push(gap);
            }
        }
    }

    /// A new result costs one symbol and its first site. A later site
    /// costs one, even on a longer path to the same symbol.
    /// Both the site and any new symbol are checked before the hit is kept.
    fn record(
        &mut self,
        work: &mut Work<'_>,
        symbol_id: Target,
        to: Target,
        call: StoredCall,
        distance: u64,
        via: (Certainty, EvidenceClass),
    ) -> Result<Option<Step>, Stop> {
        let site = call.site;
        let class = site.class;
        let certainty = if call.declared && class <= EvidenceClass::Syntactic {
            Certainty::Certain
        } else {
            Certainty::Possible
        };
        let cost = 1 + usize::from(!self.hits.contains_key(&symbol_id));
        if cost > self.left {
            self.truncated = true;
            return Ok(None);
        }
        let site = reference(to, site)?;
        work.open(&site.citation)?;
        let path = (via.0.max(certainty), via.1.max(class));
        let hit = match self.hits.entry(symbol_id.clone()) {
            Entry::Occupied(o) => o.into_mut(),
            Entry::Vacant(v) => {
                let symbol = symbol(definition(work, &symbol_id)?)?;
                work.open_symbol(&symbol)?;
                v.insert(CallHit {
                    symbol,
                    depth: distance,
                    certainty: path.0,
                    class: path.1,
                    sites: vec![],
                })
            }
        };
        self.left -= cost;
        debug_assert!(hit.depth <= distance);
        (hit.certainty, hit.class) = path.min((hit.certainty, hit.class));
        hit.sites.push(CallSite { site, certainty });
        Ok(Some(Step {
            next: symbol_id,
            certainty,
            class,
        }))
    }

    /// The grant can have gaps even without a stored incoming edge. Keep
    /// the places we know for the count, never for a citation.
    fn grant_gaps(
        &mut self,
        whole: &mut Work<'_>,
        scope: &Scope,
        subject: &StoredDefinition,
        local: &[Gap],
    ) -> Result<(), Stop> {
        let gaps = match whole.coverage(
            &subject.name.text,
            std::slice::from_ref(subject),
            Need::References,
        ) {
            Ok(gaps) => gaps,
            Err(Stop::Changed(path)) if !scope.contains(&path) => {
                whole.changed.insert(path.clone());
                self.outside_files.insert(path);
                return Ok(());
            }
            Err(err) => return Err(err),
        };
        whole.check_budget()?;
        // Even a gap without a location must prevent false completeness.
        self.unknown_outside |= local.is_empty()
            && (!gaps.is_empty()
                || whole.moved.get()
                || whole.listing.content_state == ContentState::Unknown);
        for gap in &gaps {
            match gap {
                Gap::UnresolvedSites { sites, .. }
                | Gap::ComputedLoad { sites, .. }
                | Gap::ComputedMember { sites, .. }
                | Gap::OutsideScope { sites, .. } => {
                    for site in sites {
                        let path = &site.citation.path;
                        if !scope.contains(path) {
                            self.outside.insert((path.clone(), site.at));
                        }
                    }
                }
                Gap::StaleFiles { paths, .. }
                | Gap::SkippedFiles { paths, .. }
                | Gap::ParseErrors { paths, .. }
                | Gap::UnexpandedMacros { paths, .. }
                | Gap::NameInDataFile { paths, .. } => {
                    self.outside_files
                        .extend(paths.iter().filter(|p| !scope.contains(p)).cloned());
                }
                Gap::UnsupportedFiles { files, .. } => {
                    self.outside_files.extend(
                        files
                            .iter()
                            .filter(|f| !scope.contains(&f.path))
                            .map(|f| f.path.clone()),
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn may_replace_constructor(
        &mut self,
        work: &Work<'_>,
        subject: &StoredDefinition,
    ) -> Result<bool, Stop> {
        work.check_budget()?;
        // A write can come from outside the question, via an alias or a
        // subclass. Look once per language across the grant. Both directions
        // cite only the in-scope definition or value use.
        let language = grammar(&subject.path)?.language();
        let writes = match self.constructor_writes.entry(language) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => *e.insert(work.view.writes_constructor(|path| {
                work.engine.worktree.grant.contains(path)
                    && Grammar::from_path(path).is_some_and(|g| g.language() == language)
            })?),
        };
        work.check_budget()?;
        Ok(writes)
    }

    /// Check each incoming edge once, even if a better path later
    /// needs to follow it again. The breadth-first walk knows the first
    /// distance when it admits an edge, even when this expansion stops.
    fn incoming(
        &mut self,
        work: &mut Work<'_>,
        id: &Target,
        distance: u64,
        depth: u64,
        via: (Certainty, EvidenceClass),
    ) -> Result<Vec<Step>, Stop> {
        let follow = distance < depth;
        let subject = definition(work, id)?;
        // A call made by the language need not mention the method at all.
        let name = &subject.name.text;
        if subject.kind == SymbolKind::Method
            && match grammar(&subject.path)?.language() {
                Language::Python => {
                    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
                }
                Language::TypeScript => name == "constructor",
                Language::Rust => false,
            }
        {
            self.mark_open(&subject.path, subject.name.at);
        }
        let local = work.coverage(
            &subject.name.text,
            std::slice::from_ref(&subject),
            Need::References,
        )?;
        if follow && let Some(whole) = work.whole.as_mut() {
            self.grant_gaps(whole, &work.scope, &subject, &local)?;
        }
        work.check_budget()?;
        self.add_gaps(local);
        // At the last step we only promise the callers in scope. Earlier,
        // an omitted caller could lead back into scope. Elsewhere contains
        // only unchanged files in the grant outside the requested scope.
        let current = |path: &str| {
            work.is_current(path) || (follow && work.elsewhere.indexed.contains_key(path))
        };
        let calls = work.view.incoming_calls(subject.key, current)?;
        let mut steps = vec![];
        let mut open = vec![];
        for call in calls {
            work.check_budget()?;
            if !work.scope.contains(&call.site.path) {
                self.outside.insert((call.site.path, call.site.name.at));
                continue;
            }
            let caller = Target {
                path: call.site.path.clone(),
                qualified_name: call.site.from.clone().unwrap_or_default(),
            };
            if call.open || call.site.class >= EvidenceClass::Inferred {
                open.push(call.site.clone());
            }
            let Some(step) = self.record(work, caller, id.clone(), call, distance, via)? else {
                break;
            };
            steps.push(step);
        }
        // A candidate reached under another name may be absent from a
        // lookup by spelling.
        self.add_gaps(unresolved(open, vec![], None, LISTED));
        for site in work.view.references(subject.key)? {
            work.check_budget()?;
            if site.kind != EdgeKind::References {
                continue;
            }
            let local = work.is_current(&site.path);
            if !local && !work.elsewhere.indexed.contains_key(&site.path) {
                continue;
            }
            // A stored function can become an implicit caller's target even
            // at the last step, where normal cross-scope calls need no gap.
            let hook = matches!(subject.kind, SymbolKind::Function | SymbolKind::Method)
                && self.may_replace_constructor(work, &subject)?;
            if (!local && !follow && !hook) || work.indexed_type_only(&site)? {
                continue;
            }
            if local {
                if hook {
                    self.mark_open(&site.path, site.name.at);
                }
                self.values.push(reference(id.clone(), site)?);
            } else {
                if hook {
                    self.mark_open(&subject.path, subject.name.at);
                }
                if follow {
                    self.outside.insert((site.path, site.name.at));
                }
            }
        }
        work.check_budget()?;
        Ok(steps)
    }

    fn traverse(
        &mut self,
        work: &mut Work<'_>,
        start: Target,
        depth: u64,
        need: Need,
    ) -> Result<(), Stop> {
        let mut graph = BTreeMap::new();
        let best = (Certainty::Certain, EvidenceClass::CompilerConfirmed);
        let mut queue = VecDeque::from([(start, 0, best)]);
        // For each certainty, revisit only for a stronger class. A cycle
        // back to the root still counts as a hit, but cannot improve it.
        let mut expanded = BTreeMap::new();
        while let Some((id, distance, (certainty, class))) = queue.pop_front() {
            work.check_budget()?;
            if self.truncated {
                break;
            }
            let key = (id.clone(), certainty);
            if expanded.get(&key).is_some_and(|&seen| seen <= class) {
                continue;
            }
            expanded.insert(key, class);
            let steps = match graph.entry(id.clone()) {
                Entry::Occupied(o) => o.into_mut(),
                Entry::Vacant(v) => v.insert(match need {
                    Need::Callers => {
                        self.incoming(work, &id, distance + 1, depth, (certainty, class))?
                    }
                    Need::Callees => self.outgoing(work, &id, distance + 1, (certainty, class))?,
                    _ => unreachable!(),
                }),
            };
            for step in steps.iter() {
                work.check_budget()?;
                let path = (certainty.max(step.certainty), class.max(step.class));
                let hit = self.hits.get_mut(&step.next).unwrap();
                debug_assert!(hit.depth <= distance + 1);
                (hit.certainty, hit.class) = path.min((hit.certainty, hit.class));
                if distance + 1 < depth {
                    queue.push_back((step.next.clone(), distance + 1, path));
                }
            }
        }
        Ok(())
    }
}

fn definition(work: &Work<'_>, id: &Target) -> Result<StoredDefinition, Stop> {
    work.view
        .definition(&id.path, &id.qualified_name)?
        .ok_or_else(|| {
            Failed::Error(
                FailureCode::InternalError,
                "missing definition for a call".into(),
            )
            .into()
        })
}

impl Work<'_> {
    pub(super) fn calls(
        &mut self,
        need: Need,
        name: &str,
        depth: u64,
    ) -> Result<(Answer, Vec<Gap>), Stop> {
        let mut subjects = vec![];
        let mut walk = Walk {
            left: self.most_results(),
            ..Default::default()
        };
        let traversed = (|| {
            let mut found = self.subjects(name)?;
            if need == Need::Callees {
                walk.add_gaps(self.file_gaps(
                    need,
                    &BTreeSet::from([name.to_owned()]),
                    BTreeSet::new(),
                )?);
            }
            let start = match &found[..] {
                [subject] => Some(identity(subject)),
                _ => {
                    if need == Need::Callers {
                        walk.add_gaps(self.coverage(name, &found, Need::References)?);
                    } else if found.len() > 1 {
                        walk.add_gaps([Gap::SeveralSymbols]);
                    }
                    None
                }
            };
            if found.len() > walk.left {
                walk.truncated = true;
                found.truncate(walk.left);
            }
            walk.left -= found.len();
            for definition in found {
                let subject = symbol(definition)?;
                self.open_symbol(&subject)?;
                subjects.push(subject);
            }
            if let Some(start) = start {
                walk.traverse(self, start, depth, need)?;
            }
            Ok(())
        })();
        let mut hits: Vec<_> = walk.hits.into_values().collect();
        hits.sort_by(|a, b| {
            (a.depth, &a.symbol.citation.path, a.symbol.name_at).cmp(&(
                b.depth,
                &b.symbol.citation.path,
                b.symbol.name_at,
            ))
        });
        for hit in &mut hits {
            hit.sites.sort_by(|a, b| {
                (&a.site.citation.path, a.site.at, &a.site.to).cmp(&(
                    &b.site.citation.path,
                    b.site.at,
                    &b.site.to,
                ))
            });
        }
        walk.values
            .sort_by(|a, b| (&a.citation.path, a.at, &a.to).cmp(&(&b.citation.path, b.at, &b.to)));
        let mut gaps = walk.gaps;
        walk.open
            .sort_by(|a, b| (&a.citation.path, a.at).cmp(&(&b.citation.path, b.at)));
        gaps.extend(unresolved([], walk.open, None, LISTED));
        if walk.unknown_outside || !walk.outside.is_empty() || !walk.outside_files.is_empty() {
            let (sites, known) = self.shown(walk.outside.into_iter().collect());
            let total = known + walk.outside_files.len() as u64;
            gaps.push(Gap::OutsideScope { sites, total });
        }
        if walk.truncated || walk.values.len() > walk.left {
            gaps.push(limit("results"));
            walk.values.truncate(walk.left);
        }
        let (mut values, mut checked_gaps) = (vec![], vec![]);
        let checked = traversed.and_then(|()| {
            for value in walk.values {
                self.open(&value.citation)?;
                values.push(value);
            }
            self.check_gaps(gaps, &mut checked_gaps)
        });
        self.finish_answer(checked, &mut checked_gaps)?;
        let answer = match need {
            Need::Callers => Answer::Callers {
                subjects,
                callers: hits,
                values,
            },
            Need::Callees => Answer::Callees {
                subjects,
                callees: hits,
            },
            _ => unreachable!(),
        };
        Ok((answer, checked_gaps))
    }
}
