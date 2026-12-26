//! Ground-truth labels: structure, positions and expected answers (EXP-COV-001).
//!
//! The rules are those of `docs/design/graph-semantics.md` and its reference
//! checker, `corpus/schema/check.py`. Expected answers are recomputed from the
//! labelled edges, so an answer that the labels do not support is rejected.

mod relationships;

use serde::{Deserialize, Deserializer, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::corpus::is_slug;
use crate::digest;

/// Accepts null but, unlike a plain `Option`, not a missing field.
pub(crate) fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(d)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    schema_version: u32,
    corpus: String,
    tree_sha256: String,
    pub(crate) labelling: Labelling,
    derivation: Derivation,
    #[serde(default)]
    other_blockers: Vec<OtherBlocker>,
    pub symbols: Vec<Symbol>,
    pub edges: Vec<Edge>,
    pub(crate) text_matches: Vec<TextMatch>,
    pub queries: Vec<Query>,
}

/// What makes answers partial and is no edge.
#[derive(Debug, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case", deny_unknown_fields)]
enum OtherBlocker {
    // These block every answer.
    ParseErrors { file: String },
    UnsupportedFile { file: String },
    // These block the answers about who uses a symbol of that name.
    NameInDataFile { site: Site },
    NameInString { site: Site },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Labelling {
    Exhaustive,
    Selected,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code, reason = "some fields are checked for shape only")]
struct Derivation {
    method: Method,
    author: String,
    date: String,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    SourceReading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SymbolKind {
    Module,
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    TypeAlias,
    Constant,
    Variable,
    Field,
    EnumMember,
    Macro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Requires {
    Syntax,
    Types,
    Expansion,
    Runtime,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code, reason = "some fields are checked for shape only")]
pub struct Symbol {
    pub id: String,
    pub(crate) name: String,
    pub(crate) kind: SymbolKind,
    language: String,
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    extent: (usize, usize),
    #[serde(deserialize_with = "nullable")]
    container: Option<String>,
    pub(crate) requires: Requires,
    #[serde(default)]
    pub(crate) declarations: Vec<Site>,
    #[serde(default)]
    test_entry: bool,
    #[serde(default)]
    accessor: bool,
    #[serde(default)]
    escapes: bool,
    #[serde(default)]
    parameters: Vec<Parameter>,
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameter {
    fixture: String,
    site: Site,
}

impl Symbol {
    /// A file's own module has no name in the source. A named module, such as a TypeScript
    /// namespace, has one and is checked like any other symbol.
    pub(crate) fn is_file_module(&self) -> bool {
        self.kind == SymbolKind::Module && self.id.strip_suffix('#') == Some(self.file.as_str())
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Site {
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EdgeKind {
    Calls,
    References,
    Imports,
    ReExports,
    Implements,
    Overrides,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Resolution {
    Exact,
    Dispatch,
    External,
    Unresolvable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    FunctionValue,
    ComputedName,
    UntypedReceiver,
    RuntimeImport,
    EvaluatedCode,
    SeveralDefinitions,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub(crate) id: String,
    pub(crate) kind: EdgeKind,
    from: String,
    pub(crate) site: Site,
    pub(crate) resolution: Resolution,
    #[serde(deserialize_with = "nullable")]
    pub(crate) to: Option<String>,
    pub(crate) requires: Requires,
    #[serde(default)]
    runs: Vec<String>,
    candidates: Option<Vec<String>>,
    candidates_complete: Option<bool>,
    external: Option<String>,
    pub(crate) alias: Option<String>,
    reason: Option<Reason>,
    #[allow(dead_code, reason = "free text")]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextMatch {
    pub(crate) site: Site,
    reason: MatchReason,
    #[allow(dead_code, reason = "free text")]
    note: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MatchReason {
    Comment,
    String,
    LocalBinding,
    UnlabelledSymbol,
    MacroParameter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Operation {
    Definitions,
    References,
    Callers,
    Callees,
    Path,
    Dependencies,
    Impact,
    Tests,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub(crate) id: String,
    pub(crate) operation: Operation,
    pub(crate) name: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) file: Option<String>,
    pub(crate) destination: Option<String>,
    pub(crate) depth: Option<u32>,
    pub(crate) expected: Answer,
    #[allow(dead_code, reason = "free text")]
    pub(crate) note: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Answer {
    pub(crate) completeness: Completeness,
    pub(crate) results: Vec<Hit>,
    pub(crate) blockers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Completeness {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Certainty {
    Possible,
    Certain,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hit {
    #[serde(skip_serializing_if = "Option::is_none")]
    symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    certainty: Option<Certainty>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
}

impl Edge {
    pub(crate) fn candidates(&self) -> &[String] {
        self.candidates.as_deref().unwrap_or_default()
    }

    /// Fields that must or must not accompany each resolution.
    fn well_formed(&self) -> bool {
        let listed = self.candidates.is_some() && self.candidates_complete.is_some();
        let unlisted = self.candidates.is_none() && self.candidates_complete.is_none();
        let shape = match self.resolution {
            Resolution::Exact => self.to.is_some() && unlisted && self.external.is_none(),
            Resolution::Dispatch => self.to.is_some() && listed && self.external.is_none(),
            Resolution::External => self.to.is_none() && unlisted && self.external.is_some(),
            Resolution::Unresolvable => self.to.is_none() && listed && self.external.is_none(),
        };
        let open = self.resolution == Resolution::Unresolvable;
        shape && self.reason.is_some() == open && (self.requires == Requires::Runtime) == open
    }

    /// Whether this occurrence can reach something the labels do not list,
    /// or cannot be resolved from source at all.
    fn uncertain(&self) -> bool {
        self.resolution == Resolution::Unresolvable || self.candidates_complete == Some(false)
    }

    fn reaches(&self, symbol: &str) -> Option<Certainty> {
        if self.to.as_deref() == Some(symbol) {
            Some(Certainty::Certain)
        } else {
            let possible = self.candidates().iter().any(|c| c == symbol);
            possible.then_some(Certainty::Possible)
        }
    }

    fn number(&self) -> u64 {
        self.id[1..].parse().unwrap_or(u64::MAX)
    }
}

/// What the labels are checked against.
pub struct Source<'a> {
    pub id: &'a str,
    pub tree_sha256: &'a str,
    pub files: BTreeMap<&'a str, &'a [u8]>,
    /// Files with a language, where every labelled name must be accounted for.
    pub parsed: Vec<&'a str>,
}

impl Source<'_> {
    /// Bytes from a 1-based line and byte column to the end of that line.
    fn at(&self, file: &str, line: usize, column: usize) -> Option<&[u8]> {
        self.files
            .get(file)?
            .split(|b| *b == b'\n')
            .nth(line.checked_sub(1)?)?
            .get(column.checked_sub(1)?..)
    }

    fn holds(&self, site: &Site) -> bool {
        let found = self.at(&site.file, site.line, site.column);
        !site.text.is_empty() && found.is_some_and(|b| b.starts_with(site.text.as_bytes()))
    }
}

type Place<'a> = (&'a str, usize, usize);

impl Labels {
    pub fn check(&self, source: &Source) -> Vec<String> {
        let mut problems = Vec::new();
        if self.schema_version != 1 {
            problems.push(format!(
                "labels: unsupported schema_version {}",
                self.schema_version
            ));
        }
        if self.corpus != source.id {
            problems.push(format!("labels are for {}, not {}", self.corpus, source.id));
        }
        if self.tree_sha256 != source.tree_sha256 {
            problems.push("labels are stale: tree_sha256 differs from the manifest".into());
        }
        let date: Vec<_> = self.derivation.date.split('-').map(str::len).collect();
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        if self.derivation.author.is_empty() || date != [4, 2, 2] || !digits(&self.derivation.date)
        {
            problems.push("labels: derivation needs an author and a date".into());
        }
        let (names, accounted) = self.check_facts(source, &mut problems);
        self.check_relationship_facts(source, &mut problems);
        // The rules below assume that every identity above resolves.
        if problems.is_empty() {
            if self.labelling == Labelling::Exhaustive {
                find_unlabelled(source, &names, &accounted, &mut problems);
            }
            self.check_queries(&mut problems);
        }
        problems
    }

    /// Returns every labelled name with its symbols, and every place a label covers.
    fn check_facts<'a>(
        &'a self,
        source: &Source,
        problems: &mut Vec<String>,
    ) -> (BTreeMap<&'a str, BTreeSet<&'a str>>, BTreeSet<Place<'a>>) {
        let ids: BTreeSet<_> = self.symbols.iter().map(|s| s.id.as_str()).collect();
        if ids.len() != self.symbols.len() {
            problems.push("duplicate symbol id".into());
        }
        let edge_ids: BTreeSet<_> = self.edges.iter().map(|e| e.id.as_str()).collect();
        if edge_ids.len() != self.edges.len() {
            problems.push("duplicate edge id".into());
        }
        let mut names: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut accounted = BTreeSet::new();
        let misplaced = |who: &str, s: &Site| {
            format!(
                "{who}: {:?} is not at {}:{}:{}",
                s.text, s.file, s.line, s.column
            )
        };

        for s in &self.symbols {
            if !s
                .id
                .strip_prefix(s.file.as_str())
                .is_some_and(|r| r.starts_with('#'))
            {
                problems.push(format!("{}: id does not start with its file", s.id));
            }
            if s.container
                .as_ref()
                .is_some_and(|c| !ids.contains(c.as_str()))
            {
                problems.push(format!("{}: its container is not labelled", s.id));
            }
            let bytes = source
                .files
                .get(s.file.as_str())
                .copied()
                .unwrap_or_default();
            let lines = bytes.split_inclusive(|b| *b == b'\n').count();
            let (first, last) = s.extent;
            if !(first >= 1 && first <= s.line && s.line <= last && last <= lines) {
                problems.push(format!(
                    "{}: extent misses the name or leaves the file",
                    s.id
                ));
            }
            if s.is_file_module() {
                continue;
            }
            names.entry(&s.name).or_default().insert(&s.id);
            let own = Site {
                file: s.file.clone(),
                line: s.line,
                column: s.column,
                text: s.name.clone(),
            };
            if !source.holds(&own) {
                problems.push(misplaced(&s.id, &own));
            }
            accounted.insert((s.file.as_str(), s.line, s.column));
            for d in &s.declarations {
                if !source.holds(d) {
                    problems.push(misplaced(&s.id, d));
                }
                accounted.insert((d.file.as_str(), d.line, d.column));
            }
        }
        for e in &self.edges {
            if let (Some(alias), Some(to)) = (&e.alias, &e.to) {
                names.entry(alias).or_default().insert(to);
            }
        }
        for e in &self.edges {
            let digits = e.id.strip_prefix('e').unwrap_or("");
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                problems.push(format!("{:?} is not an edge id", e.id));
                continue;
            }
            if !e.well_formed() {
                problems.push(format!("{}: fields do not fit its resolution", e.id));
            }
            for symbol in [&e.from].into_iter().chain(&e.to).chain(e.candidates()) {
                if !ids.contains(symbol.as_str()) {
                    problems.push(format!("{}: {symbol} is not labelled", e.id));
                }
            }
            if !source.holds(&e.site) {
                problems.push(misplaced(&e.id, &e.site));
            }
            accounted.insert((&e.site.file, e.site.line, e.site.column));
            let named = names.get(e.site.text.as_str());
            if e.to
                .as_ref()
                .is_some_and(|to| !named.is_some_and(|n| n.contains(to.as_str())))
            {
                problems.push(format!(
                    "{}: {:?} is not a name of its target",
                    e.id, e.site.text
                ));
            }
            if let Some(alias) = &e.alias {
                let after = e.site.column + e.site.text.len();
                let rest = source
                    .at(&e.site.file, e.site.line, after)
                    .unwrap_or_default();
                match rest
                    .windows(alias.len().max(1))
                    .position(|w| w == alias.as_bytes())
                {
                    Some(i) => {
                        accounted.insert((&e.site.file, e.site.line, after + i));
                    }
                    None => problems.push(format!("{}: alias is not on the line", e.id)),
                }
            }
        }
        for blocker in &self.other_blockers {
            let (path, is_source, site) = match blocker {
                OtherBlocker::ParseErrors { file } => (file, true, None),
                OtherBlocker::UnsupportedFile { file } => (file, false, None),
                OtherBlocker::NameInDataFile { site } => (&site.file, false, Some(site)),
                OtherBlocker::NameInString { site } => (&site.file, true, Some(site)),
            };
            if !source.files.contains_key(path.as_str())
                || source.parsed.contains(&path.as_str()) != is_source
            {
                problems.push(format!("other blocker: its reason does not fit {path}"));
            }
            let Some(site) = site else { continue };
            if !source.holds(site) {
                problems.push(misplaced("other blocker", site));
            }
            if !names.contains_key(site.text.as_str()) {
                problems.push(format!(
                    "other blocker: {:?} is not a labelled name",
                    site.text
                ));
            }
            let as_string = |m: &TextMatch| {
                m.reason == MatchReason::String
                    && (&m.site.file, m.site.line, m.site.column)
                        == (&site.file, site.line, site.column)
            };
            if is_source && !self.text_matches.iter().any(as_string) {
                problems
                    .push(misplaced("other blocker", site).replace("is not at", "is no string at"));
            }
        }
        for m in &self.text_matches {
            if !source.holds(&m.site) {
                problems.push(misplaced("text match", &m.site));
            }
            if !accounted.insert((&m.site.file, m.site.line, m.site.column)) {
                problems.push(
                    misplaced("text match", &m.site).replace("is not at", "is already labelled at"),
                );
            }
        }
        (names, accounted)
    }

    fn check_queries(&self, problems: &mut Vec<String>) {
        let mut seen = BTreeSet::new();
        for q in &self.queries {
            if !is_slug(&q.id) {
                problems.push(format!("{:?} is not a query id", q.id));
            }
            if !seen.insert(&q.id) {
                problems.push(format!("{}: duplicate query id", q.id));
            }
            let Some(answer) = self.answer(q) else {
                problems.push(format!("{}: arguments do not fit the operation", q.id));
                continue;
            };
            if answer != q.expected {
                let answer = serde_json::to_string(&answer).unwrap_or_default();
                problems.push(format!("{}: the edges give {answer}", q.id));
            }
        }
    }

    fn position(&self, id: &str) -> (&str, usize, usize, &str) {
        let s = self.symbols.iter().find(|s| s.id == id).expect("checked");
        (&s.file, s.line, s.column, &s.id)
    }

    /// The answer the labelled facts support, or None for a malformed query.
    pub(crate) fn answer(&self, q: &Query) -> Option<Answer> {
        let uncertain: Vec<_> = self.edges.iter().filter(|e| e.uncertain()).collect();
        // Uncertain edges that might also point at one of `targets`.
        let hiding = |targets: &BTreeSet<&str>| -> Vec<&Edge> {
            let may = |e: &&&Edge| {
                e.candidates_complete == Some(false)
                    || e.resolution == Resolution::Unresolvable
                        && e.candidates().iter().any(|c| targets.contains(c.as_str()))
            };
            uncertain.iter().filter(may).copied().collect()
        };
        let known = |id: &str| self.symbols.iter().any(|s| s.id == id);
        // The symbols whose users the answer lists.
        let mut asked: BTreeSet<&str> = BTreeSet::new();

        if q.destination.is_some() != (q.operation == Operation::Path) {
            return None;
        }
        let mut reasons = Vec::new();
        let mut recognition = false;
        let relationship = matches!(
            q.operation,
            Operation::Dependencies | Operation::Impact | Operation::Tests
        );
        if !relationship && q.file.is_some() {
            return None;
        }
        let (results, mut blockers) = match (q.operation, &q.name, &q.subject, q.depth) {
            (_, None, _, _) if relationship => {
                let walk = self.relationship(q)?;
                recognition = walk.recognition;
                let blockers = if q.operation == Operation::Dependencies {
                    uncertain
                        .into_iter()
                        .filter(|e| walk.expanded.contains(e.from.as_str()))
                        .collect()
                } else {
                    asked = walk.expanded;
                    if self
                        .symbols
                        .iter()
                        .any(|s| s.escapes && asked.contains(s.id.as_str()))
                    {
                        reasons.push("escaped".into());
                    }
                    if walk.runs_unnamed {
                        reasons.push("runs_unnamed".into());
                    }
                    hiding(&asked)
                };
                (walk.results, blockers)
            }
            (Operation::Definitions, Some(name), None, None) => {
                let named = self.symbols.iter();
                let mut ids: Vec<_> = named
                    .filter(|s| s.name == *name && !s.is_file_module())
                    .map(|s| s.id.as_str())
                    .collect();
                ids.sort_by_key(|id| self.position(id));
                let hit = |id: &str| Hit {
                    symbol: Some(id.into()),
                    ..Hit::default()
                };
                let evaluated = |e: &&&Edge| e.reason == Some(Reason::EvaluatedCode);
                let blockers = uncertain.iter().filter(evaluated).copied().collect();
                (ids.into_iter().map(hit).collect(), blockers)
            }
            (Operation::References, None, Some(subject), None) if known(subject) => {
                let mut hits: Vec<_> = self
                    .edges
                    .iter()
                    .filter(|e| e.kind != EdgeKind::Overrides && e.to.as_ref() == Some(subject))
                    .collect();
                hits.sort_by_key(|e| (&e.site.file, e.site.line, e.site.column, e.number()));
                let hit = |e: &Edge| Hit {
                    edge: Some(e.id.clone()),
                    ..Hit::default()
                };
                asked.insert(subject);
                (hits.into_iter().map(hit).collect(), hiding(&asked))
            }
            (Operation::Path, None, Some(subject), None) if known(subject) => {
                let destination = q.destination.as_deref().filter(|id| known(id))?;
                let steps = self.path_steps(subject, destination);
                // Only calls expanded before the last step could change the
                // choice. For an empty answer check the whole reachable set.
                let limit = if steps.is_empty() {
                    self.symbols.len()
                } else {
                    steps.len()
                };
                let expanded = self.distances(subject, limit as u32 - 1, false, false);
                let blockers = uncertain
                    .into_iter()
                    .filter(|e| e.from == *subject || expanded.contains_key(e.from.as_str()))
                    .collect();
                (steps, blockers)
            }
            (Operation::Callers | Operation::Callees, None, Some(subject), Some(depth))
                if known(subject) && depth > 0 =>
            {
                let callers = q.operation == Operation::Callers;
                let all = self.distances(subject, depth, callers, false);
                let certain = self.distances(subject, depth, callers, true);
                let mut order: Vec<_> = all.iter().map(|(id, d)| (*d, *id)).collect();
                order.sort_by_key(|(d, id)| (*d, self.position(id)));
                let hit = |(d, id): (u32, &str)| Hit {
                    symbol: Some(id.into()),
                    depth: Some(d),
                    certainty: Some(if certain.contains_key(id) {
                        Certainty::Certain
                    } else {
                        Certainty::Possible
                    }),
                    ..Hit::default()
                };
                let inner = all.iter().filter(|(_, d)| **d < depth).map(|(id, _)| *id);
                let expanded: BTreeSet<_> = inner.chain([subject.as_str()]).collect();
                let blockers = if callers {
                    asked = expanded;
                    hiding(&asked)
                } else {
                    let inside = |e: &&&Edge| expanded.contains(e.from.as_str());
                    uncertain.iter().filter(inside).copied().collect()
                };
                (order.into_iter().map(hit).collect(), blockers)
            }
            _ => return None,
        };
        blockers.sort_by_key(|e| e.number());
        let covered = blockers.is_empty() && reasons.is_empty() && !self.blocked_otherwise(&asked);
        if q.operation == Operation::Tests && (!covered || recognition) {
            reasons.push("test_recognition".into());
        }
        Some(Answer {
            reasons,
            completeness: match covered && !recognition {
                true => Completeness::Complete,
                false => Completeness::Partial,
            },
            results,
            blockers: blockers.into_iter().map(|e| e.id.clone()).collect(),
        })
    }

    /// Whether something that is no edge keeps an answer partial. `asked` holds the symbols whose
    /// users the answer lists.
    fn blocked_otherwise(&self, asked: &BTreeSet<&str>) -> bool {
        let named = |text: &str| {
            let own = |s: &Symbol| s.name == text && asked.contains(s.id.as_str());
            let renamed = |e: &Edge| {
                e.alias.as_deref() == Some(text)
                    && e.to.as_deref().is_some_and(|to| asked.contains(to))
            };
            self.symbols.iter().any(own) || self.edges.iter().any(renamed)
        };
        self.other_blockers.iter().any(|b| match b {
            OtherBlocker::ParseErrors { .. } | OtherBlocker::UnsupportedFile { .. } => true,
            OtherBlocker::NameInDataFile { site } | OtherBlocker::NameInString { site } => {
                named(&site.text)
            }
        })
    }

    /// EXP-ACC-007. Walk backwards from the destination to find the
    /// shortest length. Prefer a certain route at that length, then the
    /// first symbol in source order at every step. Repeated sites for one
    /// step use the first citation in source order.
    fn path_steps(&self, start: &str, end: &str) -> Vec<Hit> {
        let all = self.distances(end, self.symbols.len() as u32, true, false);
        let Some(&length) = all.get(start) else {
            return Vec::new();
        };
        let certain = self.distances(end, length, true, true);
        let only_certain = certain.get(start) == Some(&length);
        let remaining = if only_certain { certain } else { all };
        let mut steps = Vec::new();
        let mut from = start;
        for depth in 1..=length {
            let calls = self
                .edges
                .iter()
                .filter(|e| e.kind == EdgeKind::Calls && e.from == from);
            let choices = calls.flat_map(|e| {
                e.to.iter()
                    .chain(e.candidates())
                    .map(move |id| (e, id.as_str()))
            });
            let (edge, to) = choices
                .filter(|(e, id)| {
                    let reaches = if depth == length {
                        *id == end
                    } else {
                        remaining.get(id) == Some(&(length - depth))
                    };
                    reaches && (!only_certain || e.reaches(id) == Some(Certainty::Certain))
                })
                .min_by_key(|(e, id)| {
                    (
                        self.position(id),
                        &e.site.file,
                        e.site.line,
                        e.site.column,
                        e.number(),
                    )
                })
                .expect("a shortest path has a next step");
            steps.push(Hit {
                edge: Some(edge.id.clone()),
                symbol: Some(to.to_owned()),
                depth: Some(depth),
                certainty: edge.reaches(to),
                ..Hit::default()
            });
            from = to;
        }
        steps
    }

    /// Shortest call distance to each reachable symbol. The start counts only
    /// when a cycle leads back to it.
    fn distances(
        &self,
        start: &str,
        depth: u32,
        callers: bool,
        certain: bool,
    ) -> BTreeMap<&str, u32> {
        let least = if certain {
            Certainty::Certain
        } else {
            Certainty::Possible
        };
        let calls: Vec<_> = self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Calls)
            .collect();
        let mut found: BTreeMap<&str, u32> = BTreeMap::new();
        let mut frontier: BTreeSet<&str> = [self.position(start).3].into();
        for distance in 1..=depth {
            let mut next = BTreeSet::new();
            for symbol in frontier {
                for e in &calls {
                    if callers {
                        next.extend(
                            e.reaches(symbol)
                                .filter(|c| *c >= least)
                                .map(|_| e.from.as_str()),
                        );
                    } else if e.from == symbol {
                        let targets = e.to.iter().chain(e.candidates()).map(String::as_str);
                        next.extend(targets.filter(|t| e.reaches(t) >= Some(least)));
                    }
                }
            }
            next.retain(|s| !found.contains_key(s));
            found.extend(next.iter().map(|s| (*s, distance)));
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        found
    }

    /// Digest of one line per labelled fact in file order, so that reordering
    /// an expected answer changes it.
    pub fn digest(&self) -> String {
        let mut out = String::new();
        let mut line = |parts: &[&str]| {
            out.push_str(&parts.join("\t"));
            out.push('\n');
        };
        let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
        let num = |v: Option<u32>| v.map_or_else(|| "-".into(), |n| n.to_string());
        for blocker in &self.other_blockers {
            let (why, at) = match blocker {
                OtherBlocker::ParseErrors { file } => ("parse_errors", file.clone()),
                OtherBlocker::UnsupportedFile { file } => ("unsupported_file", file.clone()),
                OtherBlocker::NameInDataFile { site } => ("name_in_data_file", place(site)),
                OtherBlocker::NameInString { site } => ("name_in_string", place(site)),
            };
            line(&["blocker", why, &at]);
        }
        for s in &self.symbols {
            let pos = format!("{}:{}:{}", s.file, s.line, s.column);
            line(&["symbol", &s.id, &word(&s.kind), &pos]);
            if s.test_entry {
                line(&["entry", &s.id]);
            }
            if s.accessor {
                line(&["accessor", &s.id]);
            }
            if s.escapes {
                line(&["escapes", &s.id]);
            }
            for p in &s.parameters {
                line(&["parameter", &s.id, &p.fixture, &place(&p.site)]);
            }
        }
        for e in &self.edges {
            let pos = format!("{}:{}:{}", e.site.file, e.site.line, e.site.column);
            line(&[
                "edge",
                &e.id,
                &word(&e.kind),
                &e.from,
                &pos,
                &word(&e.resolution),
                &opt(&e.to),
                &e.candidates().join(","),
            ]);
            for body in &e.runs {
                line(&["runs", &e.id, body]);
            }
        }
        for q in &self.queries {
            line(&[
                "query",
                &q.id,
                &word(&q.operation),
                &opt(&q.name),
                &opt(&q.subject),
                &num(q.depth),
                &word(&q.expected.completeness),
                &q.expected.blockers.join(","),
            ]);
            if let Some(file) = &q.file {
                line(&["file", file]);
            }
            for reason in &q.expected.reasons {
                line(&["reason", reason]);
            }
            if let Some(destination) = &q.destination {
                line(&["destination", destination]);
            }
            for h in &q.expected.results {
                if let Some(file) = &h.file {
                    line(&["file", file]);
                }
                if let Some(why) = &h.suggestion {
                    line(&["suggestion", why]);
                }
                let certainty = h.certainty.map_or_else(|| "-".into(), |c| word(&c));
                line(&[
                    "result",
                    &opt(&h.symbol),
                    &opt(&h.edge),
                    &num(h.depth),
                    &certainty,
                ]);
            }
        }
        digest::sha256(out.as_bytes())
    }
}

fn place(site: &Site) -> String {
    format!("{}:{}:{}", site.file, site.line, site.column)
}

/// The name a unit variant has in JSON.
fn word(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// Reports each whole-word use of a labelled name that no label covers.
fn find_unlabelled(
    source: &Source,
    names: &BTreeMap<&str, BTreeSet<&str>>,
    accounted: &BTreeSet<Place>,
    problems: &mut Vec<String>,
) {
    let part = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    // Longest first, so a name never hides a longer one at the same place.
    let mut names: Vec<_> = names.keys().map(|n| n.as_bytes()).collect();
    names.sort_by_key(|n| Reverse(n.len()));
    for file in &source.parsed {
        let bytes = source.files.get(file).copied().unwrap_or_default();
        for (index, row) in bytes.split(|b| *b == b'\n').enumerate() {
            let mut i = 0;
            while i < row.len() {
                let whole = |n: &&&[u8]| row[i..].starts_with(n) && !part(row.get(i + n.len()));
                let found = if i > 0 && part(row.get(i - 1)) {
                    None
                } else {
                    names.iter().find(whole)
                };
                let Some(name) = found else {
                    i += 1;
                    continue;
                };
                if !accounted.contains(&(*file, index + 1, i + 1)) {
                    let name = String::from_utf8_lossy(name);
                    problems.push(format!(
                        "unlabelled {name} at {file}:{}:{}",
                        index + 1,
                        i + 1
                    ));
                }
                i += name.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_acc_007_diamond_uses_certainty_before_result_order() {
        let mut labels: Labels = serde_json::from_str(include_str!(
            "../../../corpus/fixtures/python-similar-names/labels.json"
        ))
        .unwrap();
        labels.queries.retain(|q| q.id == "path-diamond");
        let q = &labels.queries[0];
        let mut answer = labels.answer(q).unwrap();
        assert_eq!(answer, q.expected);
        // The later route via reload is real, but loses the tie.
        answer.results[0].edge = Some("e16".into());
        answer.results[0].symbol = Some("app/loader.py#reload".into());
        answer.results[1].edge = Some("e14".into());
        labels.queries[0].expected = answer;
        let mut errors = Vec::new();
        labels.check_queries(&mut errors);
        assert_eq!(errors.len(), 1);
        // Now make load's second step possible. Even though its first
        // step sorts first, the all-certain route via reload must win.
        let e = labels.edges.iter_mut().find(|e| e.id == "e13").unwrap();
        e.resolution = Resolution::Unresolvable;
        e.candidates = Some(vec![e.to.take().unwrap()]);
        e.candidates_complete = Some(true);
        e.reason = Some(Reason::FunctionValue);
        e.requires = Requires::Runtime;
        let expected = &mut labels.queries[0].expected;
        expected.completeness = Completeness::Partial;
        expected.blockers.push("e13".into());
        errors.clear();
        labels.check_queries(&mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        labels.queries[0].expected.results.pop();
        labels.check_queries(&mut errors);
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn exp_plat_001_positions_count_bytes_and_keep_cr() {
        let text = "é x\r\nsecond\n".as_bytes();
        let source = Source {
            id: "t",
            tree_sha256: "",
            files: [("f", text)].into(),
            parsed: vec![],
        };
        assert_eq!(source.at("f", 1, 4), Some(&b"x\r"[..]));
        assert_eq!(source.at("f", 2, 1), Some(&b"second"[..]));
        assert_eq!(source.at("f", 4, 1), None);
        assert_eq!(source.at("f", 0, 1), None);
        assert_eq!(source.at("g", 1, 1), None);
    }
}
