//! Scores definitions and references on the labelled fixtures against the declared floors
//! (EXP-ACC-005, EXP-ACC-006, EXP-COV-003).
//!
//! The rules are the grading table in `docs/design/graph-semantics.md` and the ones written in
//! `corpus/fixtures/floors.json`. This reads recorded results and never runs an engine, so a
//! result that was changed by hand is graded like any other. Labels and floors are read when it
//! runs. They must never be built into this program, because an agent under test can read it.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::corpus::{self, Status};
use crate::labels::{
    Completeness, Edge, EdgeKind, Labelling, Labels, Operation, Query, Requires, Resolution,
    Symbol, SymbolKind,
};
use crate::{Result, digest};

pub const HELP: &str = "\
Accuracy on the labelled fixtures (offline, reads recorded results, any host):

  score questions <fixtures>
      Print every question to ask, one JSON object per line: fixture and request.
  score results <results.jsonl> --fixtures <fixtures>
      Grade the answers against <fixtures>/floors.json. Each line is a question
      with its answer added as \"result\", exactly as zexplore returned it.";

pub fn command(args: &[&str]) -> Result<u8> {
    match args {
        ["questions", fixtures] => {
            for question in questions(Path::new(fixtures))? {
                println!("{question}");
            }
            Ok(0)
        }
        ["results", results, "--fixtures", fixtures] => {
            let text = std::fs::read_to_string(results).map_err(|e| format!("{results}: {e}"))?;
            let report = score(Path::new(fixtures), &text)?;
            let printed = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            println!("{printed}");
            Ok(u8::from(!report.passed))
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    }
}

// What was declared.

#[derive(Debug, Deserialize)]
struct Floors {
    schema_version: u32,
    version: u32,
    at_most: AtMost,
    languages: BTreeMap<String, Floor>,
    complete_answers: BTreeMap<String, CompleteFloor>,
    fixtures: BTreeMap<String, Digests>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AtMost {
    wrong: usize,
    overclaimed: usize,
    false_completeness: usize,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Floor {
    definitions: DefinitionFloor,
    references: ReferenceFloor,
    queries: QueryCount,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinitionFloor {
    labelled: usize,
    required: usize,
    may_be_missed: BTreeSet<String>,
    modules_left_out: usize,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceFloor {
    labelled: usize,
    required: usize,
    may_be_missed: BTreeSet<String>,
    dispatch: usize,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryCount {
    complete: usize,
    partial: usize,
}

/// The other side of false completeness: an engine that never claims `complete` must fail too.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompleteFloor {
    at_least: usize,
    /// The labelled queries that the written rules let an engine without types call complete.
    of: BTreeSet<String>,
    /// The others that the labels allow to be complete, each with the reason why it need not be.
    may_be_partial: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Digests {
    manifest_sha256: String,
    labels_sha256: String,
}

/// Reads the floors and every fixture they name, and refuses any that is not the recorded one.
fn declared(dir: &Path) -> Result<(Floors, String, Vec<Fixture>)> {
    let path = dir.join("floors.json");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sha256 = digest::sha256(&bytes);
    let path = dir.join("floors.sha256");
    let recorded =
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if recorded.trim_end() != format!("{sha256}  floors.json") {
        return Err("floors.json is not the recorded one: floors.sha256 differs".into());
    }
    let floors: Floors = parse(&bytes, "floors.json")?;
    if floors.schema_version != 1 {
        return Err(format!(
            "floors.json: unsupported schema_version {}",
            floors.schema_version
        ));
    }
    let mut fixtures = Vec::new();
    let mut counted: BTreeMap<String, Floor> = BTreeMap::new();
    let mut complete: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, digests) in &floors.fixtures {
        let fixture = Fixture::read(dir, name, digests)?;
        fixture.count(counted.entry(fixture.language.clone()).or_default());
        let of_language = complete.entry(fixture.language.clone()).or_default();
        let may_be = |q: &&Query| is_scored(q) && q.expected.completeness == Completeness::Complete;
        let ids = fixture.labels.queries.iter().filter(may_be);
        of_language.extend(ids.map(|q| fixture.fact(&q.id)));
        fixtures.push(fixture);
    }
    if counted != floors.languages {
        return Err("the floors do not follow from the labels".into());
    }
    let listed = floors.complete_answers.iter().map(|(language, floor)| {
        let all = floor.of.iter().chain(floor.may_be_partial.keys());
        (language.clone(), all.cloned().collect())
    });
    let sound = |f: &CompleteFloor| {
        f.at_least <= f.of.len() && !f.of.iter().any(|id| f.may_be_partial.contains_key(id))
    };
    if listed.collect::<BTreeMap<_, _>>() != complete
        || !floors.complete_answers.values().all(sound)
    {
        return Err("the floor for complete answers does not list each of them once".into());
    }
    Ok((floors, sha256, fixtures))
}

fn parse<T: for<'de> Deserialize<'de>>(bytes: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| format!("{what}: {e}"))
}

/// Path, line and byte column.
type Place = (String, usize, usize);

struct Fixture {
    name: String,
    language: String,
    labels: Labels,
    /// The place of each alias token, with the index of its edge.
    aliases: BTreeMap<Place, usize>,
}

impl Fixture {
    fn read(dir: &Path, name: &str, digests: &Digests) -> Result<Fixture> {
        if !corpus::is_slug(name) {
            return Err(format!("floors.json: {name:?} is not a fixture"));
        }
        let dir = dir.join(name);
        let read = |file: &str, sha256: &str| {
            let bytes = std::fs::read(dir.join(file)).map_err(|e| format!("{name}/{file}: {e}"))?;
            if digest::sha256(&bytes) != sha256 {
                return Err(format!("{name}/{file} is not the one the floors are for"));
            }
            Ok(bytes)
        };
        read("manifest.json", &digests.manifest_sha256)?;
        let labels: Labels = parse(&read("labels.json", &digests.labels_sha256)?, name)?;
        let manifest_path = dir.join("manifest.json");
        let verified = corpus::verify(&manifest_path, None)?;
        if verified.status != Status::Pass {
            return Err(format!(
                "{name} does not verify: {}",
                verified.problems.join("; ")
            ));
        }
        let manifest = corpus::read_manifest(&manifest_path)?;
        let [language] = manifest.languages.as_slice() else {
            return Err(format!("{name}: floors need one language per fixture"));
        };
        let corpus::Source::Embedded { root } = &manifest.source else {
            return Err(format!(
                "{name}: only a fixture with its own files is scored"
            ));
        };
        let mut aliases = BTreeMap::new();
        for (index, edge) in labels.edges.iter().enumerate() {
            let Some(alias) = &edge.alias else { continue };
            let file = dir.join(root).join(&edge.site.file);
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let after = edge.site.column + edge.site.text.len();
            let row = bytes.split(|b| *b == b'\n').nth(edge.site.line - 1);
            let found = row.and_then(|row| row.get(after - 1..)).and_then(|rest| {
                rest.windows(alias.len())
                    .position(|w| w == alias.as_bytes())
            });
            let found = found.ok_or_else(|| format!("{name}: {} has no alias token", edge.id))?;
            aliases.insert(
                (edge.site.file.clone(), edge.site.line, after + found),
                index,
            );
        }
        Ok(Fixture {
            name: name.into(),
            language: language.clone(),
            labels,
            aliases,
        })
    }

    fn definitions(&self) -> impl Iterator<Item = &Symbol> {
        let symbols = self.labels.symbols.iter();
        symbols.filter(|s| s.kind != SymbolKind::Module)
    }

    /// Uses of modules are left out, also those of a namespace, which has a name.
    fn references(&self) -> impl Iterator<Item = &Edge> {
        let edges = self.labels.edges.iter().filter(|e| is_reference(e));
        edges.filter(|e| {
            let target = e.to.as_deref().and_then(|id| self.symbol(id));
            target.is_none_or(|s| s.kind != SymbolKind::Module)
        })
    }

    fn symbol(&self, id: &str) -> Option<&Symbol> {
        self.labels.symbols.iter().find(|s| s.id == id)
    }

    /// The symbol whose name is at a place. A declaration, such as an overload signature, counts.
    /// The file's own module has no name in the source, so it is never found.
    fn named_at(&self, place: &Place) -> Option<&Symbol> {
        self.labels.symbols.iter().find(|s| {
            let declared = s.declarations.iter().map(place_of);
            !s.is_file_module()
                && ((&s.file, s.line, s.column) == (&place.0, place.1, place.2)
                    || declared.into_iter().any(|p| p == *place))
        })
    }

    /// The symbol that a returned one is. A file's own module is known by its kind, because
    /// something else can be named at the same place.
    fn returned(&self, at: &Place, kind: &str) -> Option<&Symbol> {
        let is_file = |s: &&Symbol| s.is_file_module() && s.file == at.0;
        let file = || self.labels.symbols.iter().find(is_file);
        let whole_file = kind == "module" && (at.1, at.2) == (1, 1);
        whole_file
            .then(file)
            .flatten()
            .or_else(|| self.named_at(at))
    }

    /// Whether anything is labelled at a place.
    fn labelled_at(&self, place: &Place) -> bool {
        let sites = self.labels.edges.iter().map(|e| &e.site);
        let texts = self.labels.text_matches.iter().map(|m| &m.site);
        self.named_at(place).is_some()
            || self.aliases.contains_key(place)
            || sites.chain(texts).any(|s| place_of(s) == *place)
    }

    /// The name a label has in the floors.
    fn fact(&self, id: &str) -> String {
        format!("{}: {id}", self.name)
    }

    /// Adds what the floors count, by the rule in floors.json.
    fn count(&self, floor: &mut Floor) {
        let symbols = self.labels.symbols.len();
        floor.definitions.modules_left_out += symbols - self.definitions().count();
        for s in self.definitions() {
            floor.definitions.labelled += 1;
            if s.requires == Requires::Syntax {
                floor.definitions.required += 1;
            } else {
                floor.definitions.may_be_missed.insert(self.fact(&s.id));
            }
        }
        for e in self.references() {
            floor.references.labelled += 1;
            floor.references.dispatch += usize::from(e.resolution == Resolution::Dispatch);
            if e.requires == Requires::Syntax {
                floor.references.required += 1;
            } else {
                floor.references.may_be_missed.insert(self.fact(&e.id));
            }
        }
        for q in self.labels.queries.iter().filter(|q| is_scored(q)) {
            match q.expected.completeness {
                Completeness::Complete => floor.queries.complete += 1,
                Completeness::Partial => floor.queries.partial += 1,
            }
        }
    }

    /// Every labelled name in both operations, then the labelled queries that ask something else.
    fn questions(&self) -> Vec<Question> {
        let names: BTreeSet<_> = self.definitions().map(|s| s.name.as_str()).collect();
        let mut asked = Vec::new();
        for name in names {
            for operation in [Operation::Definitions, Operation::References] {
                asked.push(Question {
                    operation,
                    name: name.into(),
                    path: None,
                    labels: vec![],
                });
            }
        }
        for q in self.labels.queries.iter().filter(|q| is_scored(q)) {
            // A labelled references query is about one symbol. The path keeps out others of
            // that name in other files.
            let subject = q.subject.as_deref().and_then(|id| self.symbol(id));
            let name = q.name.as_ref().or(subject.map(|s| &s.name));
            let question = Question {
                operation: q.operation,
                name: name.cloned().unwrap_or_default(),
                path: subject.map(|s| s.file.clone()),
                labels: vec![q.id.clone()],
            };
            let same = asked.iter_mut().find(|a| a.request() == question.request());
            match same {
                Some(same) => same.labels.extend(question.labels),
                None => asked.push(question),
            }
        }
        asked
    }

    /// Whether the labels allow a complete answer.
    fn may_be_complete(&self, question: &Question) -> bool {
        let query = |name, subject| Query {
            id: String::new(),
            operation: question.operation,
            name,
            subject,
            file: None,
            destination: None,
            depth: None,
            expected: crate::labels::Answer {
                completeness: Completeness::Partial,
                results: vec![],
                blockers: vec![],
                reasons: vec![],
            },
            note: None,
        };
        let complete = |q: Query| {
            let answer = self.labels.answer(&q);
            answer.is_some_and(|a| a.completeness == Completeness::Complete)
        };
        match question.operation {
            Operation::Definitions => complete(query(Some(question.name.clone()), None)),
            _ => {
                let subjects: Vec<_> = self.definitions().filter(|s| question.names(s)).collect();
                // Several subjects are several answers, so nothing can be complete for all of them.
                subjects.len() == 1 && complete(query(None, Some(subjects[0].id.clone())))
            }
        }
    }
}

fn place_of(site: &crate::labels::Site) -> Place {
    (site.file.clone(), site.line, site.column)
}

/// What a references query returns.
fn is_reference(edge: &Edge) -> bool {
    edge.kind != EdgeKind::Overrides && edge.to.is_some()
}

fn is_scored(query: &Query) -> bool {
    matches!(
        query.operation,
        Operation::Definitions | Operation::References
    )
}

struct Question {
    operation: Operation,
    name: String,
    path: Option<String>,
    /// The labelled queries that this asks. Two about symbols that share a name and a file are
    /// one request.
    labels: Vec<String>,
}

impl Question {
    fn request(&self) -> Value {
        let mut target = json!({ "name": self.name });
        if let Some(path) = &self.path {
            target["path"] = json!(path);
        }
        json!({ "version": 1, "operation": self.operation, "target": target })
    }

    /// Whether a symbol is what the question names.
    fn names(&self, symbol: &Symbol) -> bool {
        symbol.name == self.name && self.path.as_ref().is_none_or(|p| *p == symbol.file)
    }
}

/// The questions to ask, in the order they are graded.
pub fn questions(fixtures: &Path) -> Result<Vec<Value>> {
    let (_, _, fixtures) = declared(fixtures)?;
    let of = |f: &Fixture| {
        let asked = f.questions().into_iter();
        let line = |q: Question| json!({ "fixture": f.name, "request": q.request() });
        asked.map(line).collect::<Vec<_>>()
    };
    Ok(fixtures.iter().flat_map(of).collect())
}

// What zexplore returned. A field that is not read here is ignored.

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    fixture: String,
    request: Value,
    result: Returned,
}

#[derive(Debug, Deserialize)]
struct Returned {
    status: Outcome,
    answer: Option<Answer>,
    completeness: Option<Claimed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Complete,
    Partial,
    Cancelled,
    Denied,
    Failed,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Answer {
    Definitions {
        symbols: Vec<Defined>,
    },
    References {
        subjects: Vec<Defined>,
        sites: Vec<Used>,
    },
}

#[derive(Debug, Deserialize)]
struct Defined {
    kind: String,
    name_at: Position,
    citation: Citation,
    evidence: Evidence,
}

#[derive(Debug, Deserialize)]
struct Used {
    kind: String,
    to: usize,
    at: Position,
    citation: Citation,
    evidence: Evidence,
}

#[derive(Debug, Deserialize)]
struct Position {
    line: usize,
    column: usize,
}

#[derive(Debug, Deserialize)]
struct Citation {
    path: String,
}

#[derive(Debug, Deserialize)]
struct Evidence {
    class: Class,
}

/// `unresolved` is no class for a result, so a result that has it is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Class {
    CompilerConfirmed,
    Syntactic,
    Inferred,
}

#[derive(Debug, Deserialize)]
struct Claimed {
    complete: bool,
    reasons: Vec<Value>,
}

impl Returned {
    /// The answer with its claim, or `None` if there is none. An answer that contradicts itself
    /// is refused, because grading either half of it would hide the other.
    fn answer(&self, question: &Question) -> Result<Option<(&Answer, &Claimed)>> {
        if !matches!(self.status, Outcome::Complete | Outcome::Partial) {
            return match self.answer {
                Some(_) => Err("a result without success has an answer".into()),
                None => Ok(None),
            };
        }
        let (Some(answer), Some(claimed)) = (&self.answer, &self.completeness) else {
            return Err("the answer or its completeness is missing".into());
        };
        let complete = self.status == Outcome::Complete;
        if claimed.complete != complete || claimed.reasons.is_empty() != complete {
            return Err("status, completeness and reasons contradict each other".into());
        }
        let operation = match answer {
            Answer::Definitions { .. } => Operation::Definitions,
            Answer::References { subjects, sites } => {
                if sites.iter().any(|s| s.to >= subjects.len()) {
                    return Err("a site names a subject that is not in the answer".into());
                }
                Operation::References
            }
        };
        if operation != question.operation {
            return Err("the answer is for another operation".into());
        }
        Ok(Some((answer, claimed)))
    }
}

fn place(citation: &Citation, at: &Position) -> Place {
    (citation.path.clone(), at.line, at.column)
}

// The grades.

/// How one labelled fact came out, from best to worst. If several questions should return it,
/// the worst one counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Grade {
    Found,
    /// The right target, but only as `inferred`.
    Inferred,
    /// Missing, and the answer names the site as unresolved.
    Disclosed,
    /// Missing. The answer says only that something in this file may be missing.
    FileNamed,
    /// Missing. A list in the answer is cut short or has a code this does not know, so it may
    /// have been disclosed.
    NotKnown,
    /// Missing without a word.
    Silent,
    /// The question has no answer.
    Unanswered,
    /// The right target with stronger evidence than the label allows.
    Overclaimed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Fact {
    Definition,
    Reference,
}

/// One thing that zexplore said. Saying it in two answers counts once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Claim {
    fixture: String,
    fact: Fact,
    at: String,
    kind: String,
    evidence: Class,
    /// Where the name of the reported target is. Absent for a definition.
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    /// The label it matches, or what is wrong.
    says: String,
}

fn shown(place: &Place) -> String {
    format!("{}:{}:{}", place.0, place.1, place.2)
}

/// Whether evidence is no stronger than the label allows, or `None` for `inferred`.
fn allowed(requires: Requires, class: Class) -> Option<bool> {
    match class {
        Class::Inferred => None,
        Class::CompilerConfirmed => Some(true),
        Class::Syntactic => Some(requires == Requires::Syntax),
    }
}

fn graded(requires: Requires, class: Class) -> Grade {
    match allowed(requires, class) {
        None => Grade::Inferred,
        Some(true) => Grade::Found,
        Some(false) => Grade::Overclaimed,
    }
}

/// What an answer says about a fact that it leaves out.
fn missing(claimed: &Claimed, place: &Place) -> Grade {
    let mut worst = Grade::Silent;
    for gap in &claimed.reasons {
        let entries = |field: &str| gap[field].as_array().map_or(&[][..], Vec::as_slice);
        let cut = |listed: usize| {
            gap["total"].as_u64().is_some_and(|t| t > listed as u64)
                || gap["list_complete"] == json!(false)
        };
        let grade = match gap["code"].as_str().unwrap_or_default() {
            "unresolved_sites" => {
                let sites = entries("sites");
                let here = |s: &Value| {
                    s["citation"]["path"] == json!(place.0)
                        && s["at"]["line"] == json!(place.1)
                        && s["at"]["column"] == json!(place.2)
                };
                match sites.iter().any(here) {
                    true => Grade::Disclosed,
                    false if cut(sites.len()) => Grade::NotKnown,
                    false => Grade::Silent,
                }
            }
            "stale_files" | "skipped_files" | "unsupported_files" | "parse_errors"
            | "unexpanded_macros" | "name_in_data_file" => {
                let paths = entries("paths").iter();
                let files = entries("files").iter().map(|f| &f["path"]);
                let named: Vec<_> = paths.chain(files).collect();
                match named.iter().any(|p| **p == json!(place.0)) {
                    true => Grade::FileNamed,
                    false if cut(named.len()) => Grade::NotKnown,
                    false => Grade::Silent,
                }
            }
            // These say nothing about a site.
            // The places of the last two are loads and reads by a computed name, and the sites
            // that they make count are listed as unresolved.
            "subject_not_found" | "several_symbols" | "computed_load" | "computed_member" => {
                Grade::Silent
            }
            _ => Grade::NotKnown,
        };
        worst = worst.min(grade);
    }
    worst
}

/// Everything found out about one fixture.
#[derive(Default)]
struct Graded {
    /// By operation and label ID.
    facts: BTreeMap<(Fact, String), Grade>,
    right: BTreeSet<Claim>,
    other_kind: BTreeSet<Claim>,
    overclaimed: BTreeSet<Claim>,
    wrong: BTreeSet<Claim>,
    /// Alias tokens, modules and their uses, and places a selected label file does not cover.
    left_out: BTreeSet<Claim>,
    /// The labelled queries that were rightly answered `complete`.
    complete_claims: BTreeSet<(Fact, String)>,
    false_completeness: Vec<String>,
    unanswered: Vec<String>,
}

impl Graded {
    fn note(&mut self, fact: Fact, id: &str, grade: Grade) {
        let kept = self.facts.entry((fact, id.into())).or_insert(grade);
        *kept = (*kept).max(grade);
    }

    fn claim(&mut self, verdict: Verdict, claim: Claim, label_kind: Option<String>) {
        if label_kind.is_some_and(|kind| kind != claim.kind) {
            self.other_kind.insert(claim.clone());
        }
        match verdict {
            Verdict::Right(Grade::Overclaimed) => self.overclaimed.insert(claim),
            Verdict::Right(_) => self.right.insert(claim),
            Verdict::Wrong => self.wrong.insert(claim),
            Verdict::LeftOut => self.left_out.insert(claim),
        };
    }
}

#[derive(Clone, Copy)]
enum Verdict {
    Right(Grade),
    Wrong,
    LeftOut,
}

/// The name that a labelled kind has in JSON.
fn kind_of(kind: impl Serialize) -> String {
    let value = serde_json::to_value(kind).unwrap_or_default();
    value.as_str().unwrap_or_default().into()
}

impl Fixture {
    fn grade(
        &self,
        question: &Question,
        returned: Option<&Returned>,
        to: &mut Graded,
    ) -> Result<()> {
        let answer = match returned {
            Some(returned) => returned.answer(question)?,
            None => None,
        };
        let (fact, expected): (_, Vec<(&str, Place)>) = match question.operation {
            Operation::Definitions => {
                let named = self.definitions().filter(|s| question.names(s));
                let at = |s: &Symbol| (s.file.clone(), s.line, s.column);
                (Fact::Definition, named.map(|s| (&*s.id, at(s))).collect())
            }
            _ => {
                let to_subject = |e: &&Edge| {
                    let target = e.to.as_deref().and_then(|id| self.symbol(id));
                    target.is_some_and(|s| question.names(s))
                };
                let edges = self.references().filter(to_subject);
                let sites = edges.map(|e| (&*e.id, place_of(&e.site)));
                (Fact::Reference, sites.collect())
            }
        };
        let shown_question = format!("{}: {}", self.name, question.request());
        let Some((answer, claimed)) = answer else {
            for (id, _) in expected {
                to.note(fact, id, Grade::Unanswered);
            }
            to.unanswered.push(shown_question);
            return Ok(());
        };

        let mut reported: BTreeMap<String, Grade> = BTreeMap::new();
        let mut report = |id: &str, grade: Grade| {
            // One answer can give a fact twice, for example at an overload signature too. The
            // best one finds it, but an overclaim is never hidden.
            let kept = reported.entry(id.into()).or_insert(grade);
            *kept = match (*kept, grade) {
                (Grade::Overclaimed, _) | (_, Grade::Overclaimed) => Grade::Overclaimed,
                (a, b) => a.min(b),
            };
        };
        let mut subject_found = true;
        match answer {
            Answer::Definitions { symbols } => {
                for symbol in symbols {
                    let (verdict, label) = self.definition(question, symbol, to);
                    if let (Verdict::Right(grade), Some(label)) = (verdict, label) {
                        report(&label.id, grade);
                    }
                }
            }
            Answer::References { subjects, sites } => {
                let mut targets = Vec::new();
                for subject in subjects {
                    targets.push(self.definition(question, subject, to).1);
                }
                // Without uses there is nothing else to miss. "No uses" of a symbol that was not
                // found, or of several, is no complete answer.
                let is_subject = |t: &Symbol| t.kind != SymbolKind::Module && question.names(t);
                subject_found = matches!(targets[..], [Some(t)] if is_subject(t));
                for site in sites {
                    let target = (targets[site.to], &subjects[site.to]);
                    for (id, grade) in self.reference(question, site, target, to) {
                        report(&id, grade);
                    }
                }
            }
        }

        let mut results_missing = !subject_found;
        for (id, place) in expected {
            let grade = reported.get(id).copied().unwrap_or_else(|| {
                results_missing = true;
                missing(claimed, &place)
            });
            to.note(fact, id, grade);
        }
        if claimed.complete {
            let labels = &question.labels;
            if !results_missing && self.may_be_complete(question) {
                let labels = labels.iter().map(|label| (fact, self.fact(label)));
                to.complete_claims.extend(labels);
            } else if labels.is_empty() {
                to.false_completeness.push(shown_question);
            } else {
                let labels = labels.iter().map(|label| self.fact(label));
                to.false_completeness.extend(labels);
            }
        }
        Ok(())
    }

    /// Grades a returned symbol, and says which one it is. A module is found but left out.
    fn definition(
        &self,
        question: &Question,
        symbol: &Defined,
        to: &mut Graded,
    ) -> (Verdict, Option<&Symbol>) {
        let at = place(&symbol.citation, &symbol.name_at);
        let label = self.returned(&at, &symbol.kind);
        let mut claim = Claim {
            fixture: self.name.clone(),
            fact: Fact::Definition,
            at: shown(&at),
            kind: symbol.kind.clone(),
            evidence: symbol.evidence.class,
            target: None,
            says: String::new(),
        };
        let (verdict, says) = match label {
            Some(label) if !question.names(label) => (
                Verdict::Wrong,
                format!("not what was asked for: {}", question.request()["target"]),
            ),
            Some(label) if label.kind == SymbolKind::Module => (Verdict::LeftOut, label.id.clone()),
            Some(label) => {
                let grade = graded(label.requires, symbol.evidence.class);
                (Verdict::Right(grade), label.id.clone())
            }
            None if self.labels.labelling == Labelling::Selected && !self.labelled_at(&at) => {
                (Verdict::LeftOut, "nothing is labelled here".into())
            }
            None => (Verdict::Wrong, "no definition is labelled here".into()),
        };
        claim.says = says;
        let kind = label.map(|label| kind_of(label.kind));
        let kind = kind.filter(|_| matches!(verdict, Verdict::Right(_)));
        to.claim(verdict, claim, kind);
        (verdict, label)
    }

    /// Grades a returned site, and gives the labelled edges that it reports.
    fn reference(
        &self,
        question: &Question,
        site: &Used,
        (target, subject): (Option<&Symbol>, &Defined),
        to: &mut Graded,
    ) -> Vec<(String, Grade)> {
        let at = place(&site.citation, &site.at);
        let mut claim = Claim {
            fixture: self.name.clone(),
            fact: Fact::Reference,
            at: shown(&at),
            kind: site.kind.clone(),
            evidence: site.evidence.class,
            target: Some(shown(&place(&subject.citation, &subject.name_at))),
            says: String::new(),
        };
        let here: Vec<_> = self
            .labels
            .edges
            .iter()
            .filter(|e| place_of(&e.site) == at)
            .collect();
        let hits: Vec<&Edge> = here
            .iter()
            .copied()
            .filter(|e| is_reference(e) && target.is_some() && e.to == target.map(|t| t.id.clone()))
            .collect();
        // Two labels can share a site and a target. Then the kind says which one is meant.
        let same_kind: Vec<_> = hits
            .iter()
            .copied()
            .filter(|e| kind_of(e.kind) == site.kind)
            .collect();
        let hits = if same_kind.is_empty() {
            hits
        } else {
            same_kind
        };
        let asked = target.is_none_or(|t| question.names(t));

        if asked && !hits.is_empty() {
            let mut reported = Vec::new();
            for edge in hits {
                let grade = graded(edge.requires, site.evidence.class);
                let claim = Claim {
                    says: edge.id.clone(),
                    ..claim.clone()
                };
                to.claim(Verdict::Right(grade), claim, Some(kind_of(edge.kind)));
                reported.push((edge.id.clone(), grade));
            }
            return reported;
        }
        let alias = self
            .aliases
            .get(&at)
            .map(|index| &self.labels.edges[*index]);
        let is_alias =
            alias.is_some_and(|e| target.is_some() && e.to == target.map(|t| t.id.clone()));
        let covered = self.labels.labelling == Labelling::Exhaustive || self.labelled_at(&at);
        let is_candidate = |e: &&Edge| {
            let id = target.map(|t| t.id.as_str());
            e.candidates().iter().any(|c| Some(c.as_str()) == id)
        };
        let (verdict, says) = if !asked {
            let asked = &question.request()["target"];
            (Verdict::Wrong, format!("not what was asked for: {asked}"))
        } else if is_alias {
            (Verdict::LeftOut, "alias token".into())
        } else if target.is_some_and(|t| t.kind == SymbolKind::Module) && !self.labelled_at(&at) {
            (Verdict::LeftOut, "uses of modules are not labelled".into())
        } else if !covered {
            (Verdict::LeftOut, "nothing is labelled here".into())
        } else if here.iter().any(is_candidate) {
            (Verdict::Wrong, "the target is only a candidate here".into())
        } else if here
            .iter()
            .any(|e| e.resolution == Resolution::Unresolvable)
        {
            (
                Verdict::Wrong,
                "the source does not settle this site".into(),
            )
        } else if here.iter().any(|e| is_reference(e)) || alias.is_some() {
            (Verdict::Wrong, "another target is labelled here".into())
        } else {
            (Verdict::Wrong, "no reference is labelled here".into())
        };
        claim.says = says;
        to.claim(verdict, claim, None);
        vec![]
    }
}

// The report.

#[derive(Debug, Serialize)]
pub struct Report {
    pub passed: bool,
    /// Limits that all languages together exceed.
    failures: Vec<String>,
    floors_version: u32,
    floors_sha256: String,
    results_sha256: String,
    /// Correct `complete` answers to the labelled queries, out of those the labels allow.
    complete_claims: Share,
    languages: BTreeMap<String, Language>,
    /// Every label that was not found, with how it was missed.
    not_found: BTreeMap<String, Grade>,
    wrong: BTreeSet<Claim>,
    overclaimed: BTreeSet<Claim>,
    /// By label, or by request where no label asks the question.
    false_completeness: Vec<String>,
    /// The right symbol or target, with another kind than the label. It has no floor.
    other_kind: BTreeSet<Claim>,
    /// Claims that are neither right nor wrong: alias tokens, modules and their uses, and places
    /// that a selected label file does not cover.
    left_out: BTreeSet<Claim>,
    unanswered: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize)]
struct Share {
    count: usize,
    of: usize,
}

#[derive(Debug, Default, Serialize)]
struct Language {
    passed: bool,
    failures: Vec<String>,
    definitions: Score,
    references: Score,
    /// Labels by their own kind, claims by the kind that was reported.
    references_by_kind: BTreeMap<String, Score>,
    complete_claims: CompleteClaims,
    false_completeness: usize,
}

/// Correct `complete` answers. The two operations stand apart, so that a loss in one is seen.
#[derive(Debug, Default, Serialize)]
struct CompleteClaims {
    definitions: Share,
    references: Share,
    /// How many of those that the floor lists, and how many it asks for.
    listed: Share,
    at_least: usize,
    /// The listed ones that were not rightly answered `complete`.
    not_complete: Vec<String>,
}

impl CompleteClaims {
    fn of(&mut self, fact: Fact) -> &mut Share {
        match fact {
            Fact::Definition => &mut self.definitions,
            Fact::Reference => &mut self.references,
        }
    }
}

#[derive(Debug, Default, Serialize)]
struct Score {
    labelled: usize,
    /// What the floor asks for, and how much of that was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<Share>,
    /// Every label once.
    grades: BTreeMap<Grade, usize>,
    claims: Claims,
    claims_by_evidence: BTreeMap<Class, Claims>,
    /// Found out of labelled, for display. `null` if nothing is labelled.
    recall: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
struct Claims {
    right: usize,
    overclaimed: usize,
    wrong: usize,
    /// Right out of all, for display. An overclaimed one is not right. `null` if there are none.
    precision: Option<f64>,
}

fn rate(count: usize, of: usize) -> Option<f64> {
    (of > 0).then(|| (count as f64 / of as f64 * 1000.0).round() / 1000.0)
}

impl Score {
    fn label(&mut self, grade: Grade) {
        self.labelled += 1;
        *self.grades.entry(grade).or_default() += 1;
        let found = self.grades.get(&Grade::Found).copied().unwrap_or_default();
        self.recall = rate(found, self.labelled);
    }

    fn claim(&mut self, class: Class, count: impl Fn(&mut Claims)) {
        let of_class = self.claims_by_evidence.entry(class).or_default();
        for claims in [&mut self.claims, of_class] {
            count(claims);
            let all = claims.right + claims.overclaimed + claims.wrong;
            claims.precision = rate(claims.right, all);
        }
    }
}

impl Language {
    fn add_claims(&mut self, claims: &BTreeSet<Claim>, count: impl Fn(&mut Claims) + Copy) {
        for claim in claims {
            match claim.fact {
                Fact::Definition => self.definitions.claim(claim.evidence, count),
                Fact::Reference => {
                    self.references.claim(claim.evidence, count);
                    let of_kind = self.references_by_kind.entry(claim.kind.clone());
                    of_kind.or_default().claim(claim.evidence, count);
                }
            }
        }
    }
}

/// Grades recorded results. An error means that nothing was decided.
pub fn score(fixtures: &Path, results: &str) -> Result<Report> {
    let (floors, floors_sha256, fixtures) = declared(fixtures)?;
    let mut returned: BTreeMap<(String, String), Returned> = BTreeMap::new();
    for (index, line) in results.lines().enumerate() {
        let what = format!("results, line {}", index + 1);
        let line: Line = parse(line.as_bytes(), &what)?;
        let key = (line.fixture, line.request.to_string());
        if returned.insert(key, line.result).is_some() {
            return Err(format!("{what}: this question was answered before"));
        }
    }

    let mut report = Report {
        passed: false,
        failures: vec![],
        floors_version: floors.version,
        floors_sha256,
        results_sha256: digest::sha256(results.as_bytes()),
        complete_claims: Share::default(),
        languages: BTreeMap::new(),
        not_found: BTreeMap::new(),
        wrong: BTreeSet::new(),
        overclaimed: BTreeSet::new(),
        false_completeness: vec![],
        other_kind: BTreeSet::new(),
        left_out: BTreeSet::new(),
        unanswered: vec![],
    };
    for fixture in &fixtures {
        let mut graded = Graded::default();
        for question in fixture.questions() {
            let key = (fixture.name.clone(), question.request().to_string());
            let result = returned.remove(&key);
            fixture
                .grade(&question, result.as_ref(), &mut graded)
                .map_err(|e| format!("{}: {}: {e}", key.0, key.1))?;
        }
        report.add(fixture, graded, &floors);
    }
    if let Some(((fixture, request), _)) = returned.first_key_value() {
        return Err(format!("{fixture}: {request} is not one of the questions"));
    }
    report.decide(&floors);
    Ok(report)
}

impl Report {
    fn add(&mut self, fixture: &Fixture, graded: Graded, floors: &Floors) {
        let floor = &floors.languages[&fixture.language];
        let language = self.languages.entry(fixture.language.clone()).or_default();
        let sides = [
            (
                &mut language.definitions,
                floor.definitions.required,
                &floor.definitions.may_be_missed,
                Fact::Definition,
            ),
            (
                &mut language.references,
                floor.references.required,
                &floor.references.may_be_missed,
                Fact::Reference,
            ),
        ];
        for (score, required, may_be_missed, side) in sides {
            let share = score.required.get_or_insert(Share {
                count: 0,
                of: required,
            });
            let (mut count, mut missed) = (0, vec![]);
            let of_side = graded.facts.iter().filter(|((fact, _), _)| *fact == side);
            for ((_, id), grade) in of_side.clone() {
                let id = fixture.fact(id);
                if *grade != Grade::Found {
                    self.not_found.insert(id.clone(), *grade);
                }
                if !may_be_missed.contains(&id) {
                    match grade {
                        Grade::Found => count += 1,
                        _ => missed.push(format!("{id} was not found")),
                    }
                }
            }
            share.count += count;
            for (_, grade) in of_side {
                score.label(*grade);
            }
            language.failures.extend(missed);
        }
        for edge in fixture.references() {
            let of_kind = language.references_by_kind.entry(kind_of(edge.kind));
            let grade = graded.facts[&(Fact::Reference, edge.id.clone())];
            of_kind.or_default().label(grade);
        }
        language.add_claims(&graded.right, |c| c.right += 1);
        language.add_claims(&graded.overclaimed, |c| c.overclaimed += 1);
        language.add_claims(&graded.wrong, |c| c.wrong += 1);
        language.false_completeness += graded.false_completeness.len();
        let complete = &mut language.complete_claims;
        for query in fixture.labels.queries.iter().filter(|q| is_scored(q)) {
            if query.expected.completeness != Completeness::Complete {
                continue;
            }
            let fact = match query.operation {
                Operation::Definitions => Fact::Definition,
                _ => Fact::Reference,
            };
            let claim = (fact, fixture.fact(&query.id));
            let count = usize::from(graded.complete_claims.contains(&claim));
            let mut shares = vec![(&mut self.complete_claims, count)];
            if floors.complete_answers[&fixture.language]
                .of
                .contains(&claim.1)
            {
                if count == 0 {
                    complete.not_complete.push(claim.1);
                }
                shares.push((&mut complete.listed, count));
            }
            for (share, count) in shares {
                share.count += count;
                share.of += 1;
            }
            let of_fact = complete.of(fact);
            of_fact.count += count;
            of_fact.of += 1;
        }
        self.wrong.extend(graded.wrong);
        self.overclaimed.extend(graded.overclaimed);
        self.other_kind.extend(graded.other_kind);
        self.left_out.extend(graded.left_out);
        self.false_completeness.extend(graded.false_completeness);
        self.unanswered.extend(graded.unanswered);
    }

    fn decide(&mut self, floors: &Floors) {
        let mut totals: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for (name, language) in &mut self.languages {
            let both = |count: fn(&Claims) -> usize| {
                count(&language.definitions.claims) + count(&language.references.claims)
            };
            for (what, count, most) in [
                ("wrong", both(|c| c.wrong), floors.at_most.wrong),
                (
                    "overclaimed",
                    both(|c| c.overclaimed),
                    floors.at_most.overclaimed,
                ),
                (
                    "false completeness",
                    language.false_completeness,
                    floors.at_most.false_completeness,
                ),
            ] {
                language.failures.extend(exceeded(what, count, most));
                totals.entry(what).or_insert((0, most)).0 += count;
            }
            let complete = &mut language.complete_claims;
            complete.at_least = floors.complete_answers[name].at_least;
            if complete.listed.count < complete.at_least {
                language.failures.push(format!(
                    "complete answers: {} of the {} listed, and at least {} are needed",
                    complete.listed.count, complete.listed.of, complete.at_least
                ));
            }
            language.passed = language.failures.is_empty();
        }
        // The limits are for the whole corpus, so two languages cannot each use them up.
        let all = totals.into_iter();
        self.failures = all
            .filter_map(|(what, (count, most))| exceeded(what, count, most))
            .collect();
        self.passed = self.failures.is_empty() && self.languages.values().all(|l| l.passed);
    }
}

fn exceeded(what: &str, count: usize, most: usize) -> Option<String> {
    (count > most).then(|| format!("{what}: {count}, and at most {most} is allowed"))
}
