//! EXP-ACC-004. Check the three answers against the hand-labelled graph.
//! Test discovery, escapes and the bodies a construction runs are source
//! facts in the labels. This reader never asks a resolver to supply them.
use super::{
    Certainty, EdgeKind, Hit, Labels, MatchReason, Operation, Query, Resolution, Source, Symbol,
    SymbolKind,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Walk<'a> {
    pub results: Vec<Hit>,
    pub expanded: BTreeSet<&'a str>,
    pub recognition: bool,
    pub runs_unnamed: bool,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Proof {
    Fixture,
    Import,
    Candidate,
    Use,
    Calls,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Key<'a> {
    File(&'a str),
    Symbol(&'a str),
}

#[derive(Default)]
struct Results<'a>(BTreeMap<Key<'a>, (u32, Proof)>);

impl<'a> Results<'a> {
    // A shorter route can be weaker than another route within the limit.
    fn record(&mut self, key: Key<'a>, depth: u32, proof: Proof) {
        let best = self.0.entry(key).or_insert((depth, proof));
        best.0 = best.0.min(depth);
        best.1 = best.1.max(proof);
    }

    fn hits(self, labels: &Labels, tests: bool) -> Vec<Hit> {
        let mut rows: Vec<_> = self.0.into_iter().collect();
        rows.sort_by_key(|(key, (depth, _))| {
            let pos = match key {
                Key::File(file) => (*file, 0, 0, ""),
                Key::Symbol(id) => labels.position(id),
            };
            (*depth, pos)
        });
        rows.into_iter()
            .map(|(key, (depth, proof))| {
                let mut hit = Hit {
                    depth: Some(depth),
                    ..Hit::default()
                };
                match key {
                    Key::File(file) => hit.file = Some(file.into()),
                    Key::Symbol(id) => hit.symbol = Some(id.into()),
                }
                if tests && proof != Proof::Calls {
                    hit.suggestion = Some(
                        match proof {
                            Proof::Fixture => "fixture",
                            Proof::Import => "import",
                            Proof::Candidate => "candidate",
                            Proof::Use => "non_call",
                            Proof::Calls => unreachable!(),
                        }
                        .into(),
                    );
                } else {
                    hit.certainty = Some(if proof == Proof::Candidate {
                        Certainty::Possible
                    } else {
                        Certainty::Certain
                    });
                }
                hit
            })
            .collect()
    }
}

fn test_file(s: &Symbol) -> bool {
    let name = s.file.rsplit('/').next().unwrap();
    s.test_entry
        || name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py"))
}

impl Labels {
    pub(super) fn check_relationship_facts(&self, source: &Source, problems: &mut Vec<String>) {
        let find = |id: &str| self.symbols.iter().find(|s| s.id == id);
        for edge in &self.edges {
            for body in &edge.runs {
                if edge.kind != EdgeKind::Calls
                    || edge.resolution != Resolution::Exact
                    || edge.to.as_deref().and_then(find).map(|s| s.kind) != Some(SymbolKind::Class)
                    || find(body).map(|s| s.kind) != Some(SymbolKind::Method)
                {
                    problems.push(format!("{}: invalid construction", edge.id));
                }
            }
        }
        for test in &self.symbols {
            for p in &test.parameters {
                let matches = |s: &Symbol| {
                    let visible = s.file == test.file
                        || std::path::Path::new(&test.file)
                            .ancestors()
                            .skip(1)
                            .any(|dir| dir.join("conftest.py") == std::path::Path::new(&s.file));
                    visible && s.escapes && s.name == p.site.text
                };
                if !test.test_entry
                    || test.language != "python"
                    || p.site.file != test.file
                    || !(test.line..=test.extent.1).contains(&p.site.line)
                    || !source.holds(&p.site)
                    || !find(&p.fixture).is_some_and(matches)
                    || !self
                        .text_matches
                        .iter()
                        .any(|m| m.site == p.site && m.reason == MatchReason::LocalBinding)
                {
                    problems.push(format!("{}: invalid fixture parameter", test.id));
                }
            }
        }
    }

    // Expand containment only for the start. Even a file question
    // continues over individual symbols from here on.
    fn roots(&self, q: &Query) -> Option<BTreeSet<&str>> {
        let mut roots: BTreeSet<_> = self
            .symbols
            .iter()
            .filter(|s| q.file.as_ref() == Some(&s.file) || q.subject.as_ref() == Some(&s.id))
            .map(|s| s.id.as_str())
            .collect();
        if roots.is_empty() {
            return None;
        }
        loop {
            let n = roots.len();
            for s in &self.symbols {
                if s.container.as_deref().is_some_and(|id| roots.contains(id)) {
                    roots.insert(&s.id);
                }
            }
            if roots.len() == n {
                break;
            }
        }
        Some(roots)
    }

    pub(super) fn relationship(&self, q: &Query) -> Option<Walk<'_>> {
        let tests = q.operation == Operation::Tests;
        let reverse = q.operation != Operation::Dependencies;
        let limit = q.depth.unwrap_or(if tests { u32::MAX } else { 1 });
        if limit == 0 || q.file.is_some() == q.subject.is_some() {
            return None;
        }
        let symbols: BTreeMap<_, _> = self.symbols.iter().map(|s| (s.id.as_str(), s)).collect();
        let files: BTreeSet<_> = self
            .symbols
            .iter()
            .filter(|s| test_file(s))
            .map(|s| s.file.as_str())
            .collect();
        let roots = self.roots(q)?;
        let cost = |a: &Symbol, b: &Symbol| u32::from(q.file.is_none() || a.file != b.file);
        let mut found = Results::default();
        let mut entries = Results::default();
        let mut imports = Results::default();
        let mut pending: Vec<_> = roots.iter().map(|&id| (id, 0, Proof::Calls)).collect();
        let mut visited = BTreeMap::new();
        // Include direct-only results and names at the depth limit.
        let mut seen = roots.clone();
        let mut reached = Vec::new();
        if tests {
            reached.extend_from_slice(&pending);
        }
        while let Some((id, depth, proof)) = pending.pop() {
            // A local call can still reach a test at the last file crossing.
            if depth == limit && !(tests && q.file.is_some()) {
                continue;
            }
            if visited.get(&(id, proof)).is_some_and(|&d| d <= depth) {
                continue;
            }
            visited.insert((id, proof), depth);
            for e in &self.edges {
                let direct_only = matches!(
                    e.kind,
                    EdgeKind::Imports | EdgeKind::ReExports | EdgeKind::Overrides
                );
                // A class and its initializer are parallel destinations of
                // the call, each at its own distance from the caller's file.
                for target in e.to.iter().chain(&e.runs).chain(e.candidates()) {
                    let next = if reverse {
                        if target != id {
                            continue;
                        }
                        e.from.as_str()
                    } else {
                        if e.from != id {
                            continue;
                        }
                        target.as_str()
                    };
                    let s = symbols[next];
                    let d = depth + cost(symbols[id], s);
                    if d > limit {
                        continue;
                    }
                    // Look for test imports throughout the walk. Only an
                    // import from a root also contributes to impact.
                    let suggestion =
                        tests && e.kind == EdgeKind::Imports && files.contains(s.file.as_str());
                    if suggestion {
                        imports.record(Key::File(&s.file), d, Proof::Import);
                    }
                    if direct_only && !roots.contains(id) {
                        continue;
                    }
                    seen.insert(next);
                    let via = proof.min(
                        if e.to.as_ref() != Some(target) && !e.runs.contains(target) {
                            Proof::Candidate
                        } else if e.kind == EdgeKind::Calls {
                            Proof::Calls
                        } else {
                            Proof::Use
                        },
                    );
                    if let Some(file) = &q.file {
                        if *file != s.file {
                            found.record(Key::File(&s.file), d, via);
                        }
                    } else {
                        found.record(Key::Symbol(next), d, via);
                    }
                    if tests && !suggestion {
                        reached.push((next, d, via));
                    }
                    if !direct_only {
                        pending.push((next, d, via));
                    }
                }
            }
        }

        let mut recognition = false;
        if tests {
            for (id, d, proof) in reached {
                let s = symbols[id];
                if s.test_entry {
                    let key = if s.is_file_module() {
                        Key::File(&s.file)
                    } else {
                        Key::Symbol(id)
                    };
                    entries.record(key, d, proof);
                }
                for test in &self.symbols {
                    if test.parameters.iter().any(|p| p.fixture == id) {
                        let depth = d.saturating_add(cost(s, test));
                        if depth <= limit {
                            entries.record(Key::Symbol(&test.id), depth, Proof::Fixture);
                        }
                    }
                }
            }
            // An import suggests a file only in the absence of a path to a test there.
            let covered: BTreeSet<_> = entries
                .0
                .keys()
                .map(|key| match key {
                    Key::File(file) => *file,
                    Key::Symbol(id) => symbols[id].file.as_str(),
                })
                .collect();
            for (key, (d, proof)) in imports.0 {
                if let Key::File(file) = key
                    && !covered.contains(file)
                {
                    entries.record(key, d, proof);
                }
            }
            recognition = !found.0.is_empty()
                || !entries.0.is_empty()
                || roots
                    .iter()
                    .any(|id| files.contains(symbols[id].file.as_str()));
            found = entries;
        }
        let runs_unnamed = reverse
            && seen.iter().any(|id| {
                let s = symbols[id];
                if s.kind != SymbolKind::Method || s.accessor {
                    return false;
                }
                match s.language.as_str() {
                    "python" => {
                        s.name.len() > 4
                            && s.name.starts_with("__")
                            && s.name.ends_with("__")
                            && !self.edges.iter().any(|e| e.runs.contains(&s.id))
                    }
                    "typescript" => matches!(
                        s.name.as_str(),
                        "toString"
                            | "toLocaleString"
                            | "valueOf"
                            | "toJSON"
                            | "then"
                            | "next"
                            | "return"
                            | "throw"
                    ),
                    _ => false,
                }
            });
        Some(Walk {
            runs_unnamed,
            results: found.hits(self, tests),
            expanded: visited.keys().map(|(id, _)| *id).collect(),
            recognition,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-ACC-004. Compare both directions at every depth. A shortest route or
    /// shortest nonempty cycle takes at most the number of symbols.
    #[test]
    fn exp_acc_004_impact_reverses_dependencies_for_every_leaf() {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
        let mut differences = BTreeSet::new();
        for entry in std::fs::read_dir(fixtures).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.is_dir() {
                continue;
            }
            let labels: Labels =
                serde_json::from_slice(&std::fs::read(dir.join("labels.json")).unwrap()).unwrap();
            let containers: BTreeSet<_> = labels
                .symbols
                .iter()
                .filter_map(|s| s.container.as_deref())
                .collect();
            let pairs = |op: Operation| {
                let mut pairs = BTreeSet::new();
                for s in &labels.symbols {
                    if containers.contains(s.id.as_str()) {
                        continue;
                    }
                    let mut q: Query = serde_json::from_value(serde_json::json!({
                        "id": "reverse", "operation": op, "subject": s.id,
                        "expected": {"completeness": "complete", "results": [], "blockers": []}
                    }))
                    .unwrap();
                    for limit in 1..=labels.symbols.len() as u32 {
                        q.depth = Some(limit);
                        for hit in labels.answer(&q).unwrap().results {
                            let other = hit.symbol.unwrap();
                            if containers.contains(other.as_str()) {
                                continue;
                            }
                            let (a, b) = if op == Operation::Dependencies {
                                (s.id.clone(), other)
                            } else {
                                (other, s.id.clone())
                            };
                            pairs.insert((
                                labels.corpus.clone(),
                                limit,
                                a,
                                b,
                                hit.depth.unwrap(),
                                hit.certainty.unwrap(),
                            ));
                        }
                    }
                }
                pairs
            };
            let forward = pairs(Operation::Dependencies);
            let backward = pairs(Operation::Impact);
            differences.extend(forward.symmetric_difference(&backward).cloned());
        }
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[test]
    fn exp_cov_003_a_known_caller_does_not_rule_out_implicit_calls() {
        let mut labels: Labels = serde_json::from_str(include_str!(
            "../../../../corpus/fixtures/typescript-impact/labels.json"
        ))
        .unwrap();
        let q = labels
            .queries
            .iter()
            .find(|q| q.id == "tests-template")
            .unwrap();
        // Give the method a written call from the spec as well.
        let call = labels
            .edges
            .iter_mut()
            .find(|e| e.to.as_deref() == Some("shape.ts#Shape") && e.kind == EdgeKind::Calls)
            .unwrap();
        call.to.clone_from(&q.subject);
        let index = labels
            .symbols
            .iter()
            .position(|s| Some(&s.id) == q.subject.as_ref())
            .unwrap();
        for name in [
            "toString",
            "toLocaleString",
            "valueOf",
            "toJSON",
            "then",
            "next",
            "return",
            "throw",
        ] {
            labels.symbols[index].name = name.into();
            let answer = labels.answer(q).unwrap();
            assert_eq!(answer.results.len(), 1);
            assert_eq!(
                answer.reasons,
                ["runs_unnamed", "test_recognition"],
                "{name}"
            );
        }
        // Reading the same spelling as a property has a written site.
        labels.symbols[index].accessor = true;
        assert_eq!(labels.answer(q).unwrap().reasons, ["test_recognition"]);
    }

    fn python() -> Labels {
        serde_json::from_str(include_str!(
            "../../../../corpus/fixtures/python-impact/labels.json"
        ))
        .unwrap()
    }

    #[test]
    fn exp_acc_004_check_what_the_source_supports() {
        let mut labels = python();
        for q in &mut labels.queries {
            match q.id.as_str() {
                "dependencies-unrelated" => q.expected.results.push(Hit {
                    file: Some("core.py".into()),
                    depth: Some(2),
                    certainty: Some(Certainty::Certain),
                    ..Hit::default()
                }),
                "tests-unrecognised" => {
                    q.expected.completeness = super::super::Completeness::Complete;
                    q.expected.reasons.clear();
                }
                "tests-conftest" => {
                    let hit = &mut q.expected.results[0];
                    hit.suggestion = None;
                    hit.certainty = Some(Certainty::Certain);
                }
                _ => {}
            }
        }
        let mut errors = Vec::new();
        labels.check_queries(&mut errors);
        assert_eq!(errors.len(), 3, "{errors:?}");
    }

    #[test]
    fn exp_acc_004_construction_matters_in_both_directions_and_for_tests() {
        let mut labels = python();
        for e in &mut labels.edges {
            e.runs.clear();
        }
        let mut errors = Vec::new();
        labels.check_queries(&mut errors);
        for id in [
            "dependencies-construction",
            "impact-construction",
            "tests-construction",
        ] {
            assert!(errors.iter().any(|e| e.starts_with(id)), "{errors:?}");
        }
    }
}
