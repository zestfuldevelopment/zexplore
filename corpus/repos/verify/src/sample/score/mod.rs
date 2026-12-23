//! Scores the sealed labels of a language's two repositories against the engine's frozen output
//! (EXP-ACC-001, EXP-ACC-002, EXP-ACC-005). The rules are in `docs/evaluation/unseen-code.md`.
//!
//! Every figure is worked out in three readings, and the worst of them is the result. A fourth
//! one leaves out every unit on which the readers did not agree.
//!
//! `sample <folder> score <other folder>` prints the report as JSON. It names no file and no
//! symbol, except in the list of corrections. Some choices that the plan leaves open:
//!
//! - In B and C, `found` counts only a right target with evidence that the label allows. A right
//!   target as `inferred` or with too much evidence stands beside it. A unit with several
//!   references or definitions counts once, by the worst of them.
//! - A missed reference is `missed_disclosed` if the answer about the target's name lists the site
//!   as unresolved, and `missed_not_known` if that list is cut and lacks the site. The engine
//!   lists 20 places at most.
//! - `missed_claimed_complete` is a missed reference in B whose answer about the whole repository
//!   claimed to be complete. What such a miss does to the floor is in `proof.rs`.
//! - After a correction, a unit has one label for every reading, because the source was read again.

pub mod again;
pub mod files;
mod proof;
mod report;
pub mod stats;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::draw::Place;
use super::session::place;
use crate::Result;

/// The first three are those of the sealed file.
const READINGS: [&str; 4] = ["strict", "reader_1", "reader_2", "without_disputed"];
/// How many of them decide the result.
const DECIDE: usize = 3;
const STRICT: usize = 0;
const SECOND: usize = 2;
const WITHOUT: usize = 3;

const PAIRS: usize = 77;
const NAMES: usize = 50;
const LINES: usize = 20;
const SYMBOLS: usize = 10;
/// Complete claims that are a test, in each repository.
const TESTS: usize = 5;
/// Wrong or overclaimed references of a language.
const MOST_WRONG: usize = 3;

/// The texts of one repository, and what the scorer needs from its source.
pub struct Input<'a> {
    pub sealed: &'a Value,
    /// The files of the engine's output. None if the engine failed there.
    pub output: Option<Output<'a>>,
    /// Why it failed.
    pub failed: Option<String>,
    pub corrected: Corrected,
    /// Moves a place to the name behind an opening quote, `r#` or `#`.
    pub normal: &'a dyn Fn(&Place) -> Place,
    /// The name at a place.
    pub word: &'a dyn Fn(&Place) -> String,
}

pub struct Output<'a> {
    pub reported: &'a str,
    pub complete: &'a str,
    pub folders: &'a str,
    pub definitions: &'a str,
}

/// The labels that changed in the check after scoring, in the form of the sealed file.
#[derive(Default)]
pub struct Corrected {
    pub units: BTreeMap<usize, Value>,
    /// By the unit of the symbol, and by the number of the question.
    pub whole: BTreeMap<usize, Value>,
    pub folders: BTreeMap<usize, Value>,
}

impl Corrected {
    fn is_empty(&self) -> bool {
        self.units.is_empty() && self.whole.is_empty() && self.folders.is_empty()
    }
}

/// How well something that the source holds was found. A later one is worse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    Found,
    /// The right target, but only as `inferred`.
    Inferred,
    /// The right target with stronger evidence than the label allows.
    Overclaimed,
    /// Missing, and the answer names the site as unresolved.
    Disclosed,
    /// Missing. The answer's list of unresolved sites is cut, and the site is not on it.
    NotKnown,
    /// Missing without a word.
    Silent,
    /// Missing, and the answer claims to be complete.
    ClaimedComplete,
    /// The engine failed on the repository.
    Unanswered,
    /// Only one reader says that there is something to find.
    Disputed,
}

const FOUND: [(Outcome, &str); 9] = [
    (Outcome::Found, "found"),
    (Outcome::Inferred, "inferred"),
    (Outcome::Overclaimed, "overclaimed"),
    (Outcome::Disclosed, "missed_disclosed"),
    (Outcome::NotKnown, "missed_not_known"),
    (Outcome::Silent, "missed_silent"),
    (Outcome::ClaimedComplete, "missed_claimed_complete"),
    (Outcome::Unanswered, "unanswered"),
    (Outcome::Disputed, "disputed"),
];

/// How a draw of A is graded. A later one is worse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Drawn {
    Right,
    Overclaimed,
    Wrong,
}

/// What a draw of A comes to in one reading.
enum Graded {
    As(Drawn),
    /// It does not count.
    LeftOut,
    /// It counts only since a correction, and is wrong.
    Added,
}

/// The three kinds of answers that are read again after scoring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Unit,
    Whole,
    Folder,
}

const SCOPES: [&str; 2] = ["whole", "copy"];

struct Reference {
    /// The symbol and its other declarations.
    targets: Vec<Place>,
    syntax: bool,
}

struct Definition {
    place: Place,
    syntax: bool,
}

/// What one reader says about a unit.
struct Label {
    references: Vec<Reference>,
    definitions: Vec<Definition>,
    unmeasured: bool,
    /// What a new name in an import stands for. A report of it there is ignored.
    new_name: Vec<Place>,
}

struct Answer {
    complete: bool,
    /// The uses that a complete answer gave.
    uses: BTreeSet<Place>,
    reasons: Vec<String>,
    unresolved: BTreeSet<Place>,
    /// Whether the engine lists all of the unresolved sites.
    all_listed: bool,
}

/// One whole answer or one answer in a folder, with its labels.
struct Claim {
    number: usize,
    /// None if there is no measured symbol, so that the question has no right answer.
    own: Option<Vec<Use>>,
    /// The second reader's, if it is another one.
    other: Option<Option<Vec<Use>>>,
}

#[derive(Clone)]
struct Use {
    place: Place,
    /// The file through which it is linked, if the copy lacks that one.
    via: bool,
}

pub struct Repository {
    sealed: Value,
    failed: Option<String>,
    /// The evidence of each reported pair of site and target.
    pairs: BTreeMap<(Place, Place), String>,
    /// The evidence of each definition.
    definitions: BTreeMap<Place, String>,
    /// By scope and name.
    answers: BTreeMap<(String, String), Answer>,
    /// The uses of each complete answer in a folder, by its symbol.
    in_folders: BTreeMap<Place, BTreeSet<Place>>,
    /// The first label of each unit and the second one, if it is another.
    labels: BTreeMap<usize, (Label, Option<Label>)>,
    corrected: BTreeMap<usize, Label>,
    whole: Vec<Claim>,
    whole_corrected: BTreeMap<usize, Option<Vec<Use>>>,
    folders: Vec<Claim>,
    folders_corrected: BTreeMap<usize, Option<Vec<Use>>>,
    /// The name of each labelled target.
    names: BTreeMap<Place, String>,
    /// The corrections as given, for the list in the report.
    given: Corrected,
}

const BAD: &str = "sealed.json is not what `seal` writes";

fn array<'v>(value: &'v Value, key: &str) -> Result<&'v Vec<Value>> {
    value[key].as_array().ok_or_else(|| BAD.to_string())
}

fn at(value: &Value) -> Result<Place> {
    place(value).ok_or_else(|| BAD.to_string())
}

fn text<'v>(value: &'v Value, key: &str) -> Result<&'v str> {
    value[key].as_str().ok_or_else(|| BAD.to_string())
}

fn label(value: &Value) -> Result<Label> {
    let mut label = Label {
        references: Vec::new(),
        definitions: Vec::new(),
        unmeasured: false,
        new_name: Vec::new(),
    };
    for one in value.as_array().ok_or(BAD)? {
        let targets = || -> Result<Vec<Place>> {
            let also = array(one, "also")?.iter().map(at);
            std::iter::once(at(&one["target"])).chain(also).collect()
        };
        match one["role"].as_str() {
            Some("reference") => label.references.push(Reference {
                targets: targets()?,
                syntax: text(one, "requires")? == "syntax",
            }),
            Some("alias") => label.new_name.extend(targets()?),
            Some("unmeasured") => label.unmeasured = true,
            Some(_) => {}
            // A line of C lists its definitions.
            None => label.definitions.push(Definition {
                place: at(one)?,
                syntax: text(one, "requires")? == "syntax",
            }),
        }
    }
    Ok(label)
}

fn uses(value: &Value) -> Result<Option<Vec<Use>>> {
    if value.is_null() {
        return Ok(None);
    }
    let one = |value: &Value| {
        Ok(Use {
            place: at(value)?,
            via: !value["via"].is_null(),
        })
    };
    let all = value.as_array().ok_or(BAD)?.iter().map(one);
    all.collect::<Result<_>>().map(Some)
}

/// The evidence classes from weak to strong. Text of another kind is an error.
fn rank(evidence: &str) -> Option<usize> {
    let known = ["inferred", "syntactic", "compiler_confirmed"];
    known.iter().position(|known| *known == evidence)
}

fn stronger<K: Ord>(found: &mut BTreeMap<K, String>, key: K, evidence: &str) {
    let known = found.entry(key).or_insert_with(|| evidence.to_string());
    if rank(evidence) > rank(known) {
        *known = evidence.to_string();
    }
}

/// Each line of an engine file as JSON. An error gives the line only, as in the other commands.
fn lines<T>(name: &str, text: &str, read: impl Fn(&Value) -> Option<T>) -> Result<Vec<T>> {
    let one = |(at, line): (usize, &str)| {
        let value = serde_json::from_str(line).ok();
        let read = value.and_then(|value| read(&value));
        read.ok_or_else(|| format!("{name}: line {}: not a valid entry", at + 1))
    };
    text.lines().enumerate().map(one).collect()
}

fn normal_places(value: &Value, normal: &dyn Fn(&Place) -> Place) -> Option<BTreeSet<Place>> {
    let all = value.as_array()?.iter();
    all.map(|value| place(value).map(|place| normal(&place)))
        .collect()
}

/// The symbol and the uses of an answer in a folder, if it is complete.
fn in_folder(
    value: &Value,
    normal: &dyn Fn(&Place) -> Place,
) -> Option<Option<(Place, BTreeSet<Place>)>> {
    (value["operation"] == "references").then_some(())?;
    if !value["complete"].as_bool()? {
        return Some(None);
    }
    let symbol = normal(&place(&value["definition"])?);
    Some(Some((symbol, normal_places(&value["uses"], normal)?)))
}

fn answer(value: &Value, normal: &dyn Fn(&Place) -> Place) -> Option<((String, String), Answer)> {
    let word = |key: &str| Some(value[key].as_str()?.to_string());
    let places = |value: &Value| normal_places(value, normal);
    let complete = value["complete"].as_bool()?;
    let unresolved = &value["unresolved"];
    let (sites, all_listed) = if unresolved.is_null() {
        (BTreeSet::new(), true)
    } else {
        let listed = unresolved["sites"].as_array()?.len() as u64;
        let total = unresolved["total"].as_u64()?;
        (places(&unresolved["sites"])?, listed == total)
    };
    let reasons = value["reasons"].as_array()?.iter();
    let reasons = reasons.map(|reason| Some(reason.as_str()?.to_string()));
    let answer = Answer {
        complete,
        uses: if complete {
            places(&value["uses"])?
        } else {
            BTreeSet::new()
        },
        reasons: reasons.collect::<Option<_>>()?,
        unresolved: sites,
        all_listed,
    };
    (value["operation"] == "references").then_some(())?;
    Some(((word("scope")?, word("name")?), answer))
}

impl Repository {
    fn new(input: Input) -> Result<Repository> {
        let normal = input.normal;
        let (mut pairs, mut definitions) = (BTreeMap::new(), BTreeMap::new());
        let (mut answers, mut in_folders) = (BTreeMap::new(), BTreeMap::new());
        if let Some(output) = &input.output {
            let known = |value: &Value| {
                let evidence = value["evidence"].as_str()?;
                rank(evidence).map(|_| evidence.to_string())
            };
            let pair = |v: &Value| Some((place(&v["site"])?, place(&v["target"])?, known(v)?));
            for (site, target, evidence) in lines("reported.jsonl", output.reported, pair)? {
                stronger(&mut pairs, (normal(&site), normal(&target)), &evidence);
            }
            let definition = |v: &Value| Some((place(&v["definition"])?, known(v)?));
            for (at, evidence) in lines("definitions.jsonl", output.definitions, definition)? {
                stronger(&mut definitions, normal(&at), &evidence);
            }
            let all = lines("complete.jsonl", output.complete, |v| answer(v, normal))?;
            answers.extend(all);
            let all = lines("folders.jsonl", output.folders, |v| in_folder(v, normal))?;
            in_folders.extend(all.into_iter().flatten());
        }
        let sealed = input.sealed;
        let mut labels = BTreeMap::new();
        for (number, unit) in sealed["units"].as_object().ok_or(BAD)? {
            let own = unit.get("roles").or(unit.get("defines")).ok_or(BAD)?;
            let other = Some(&unit["disputed"]).filter(|other| !other.is_null());
            let number: usize = number.parse().map_err(|_| BAD)?;
            labels.insert(number, (label(own)?, other.map(label).transpose()?));
        }
        let claim = |value: &Value, number: usize, other: Option<&Value>| {
            Ok::<_, String>(Claim {
                number,
                own: uses(&value["uses"])?,
                other: other.map(uses).transpose()?,
            })
        };
        let (mut whole, mut folders) = (Vec::new(), Vec::new());
        for value in sealed["d"].as_array().into_iter().flatten() {
            let number = value["unit"].as_u64().ok_or(BAD)? as usize;
            let other = Some(&value["disputed"]).filter(|other| !other.is_null());
            whole.push(claim(value, number, other)?);
        }
        // Here the second reader can say that there is no symbol, which is null.
        for (at, value) in sealed["e"]["answers"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            folders.push(claim(value, at + 1, value.get("disputed"))?);
        }
        let new = |all: &BTreeMap<usize, Value>| -> Result<BTreeMap<usize, _>> {
            all.iter()
                .map(|(n, value)| Ok((*n, uses(value)?)))
                .collect()
        };
        let corrected = input.corrected.units.iter();
        let corrected = corrected.map(|(n, value)| Ok((*n, label(value)?)));
        let corrected: BTreeMap<usize, Label> = corrected.collect::<Result<_>>()?;
        let every = labels
            .values()
            .flat_map(|(own, other)| [Some(own), other.as_ref()]);
        let every = every.flatten().chain(corrected.values());
        let targets = every
            .flat_map(|label| &label.references)
            .map(|r| &r.targets[0]);
        Ok(Repository {
            names: targets.map(|at| (at.clone(), (input.word)(at))).collect(),
            whole_corrected: new(&input.corrected.whole)?,
            folders_corrected: new(&input.corrected.folders)?,
            corrected,
            in_folders,
            sealed: sealed.clone(),
            failed: input.failed,
            pairs,
            definitions,
            answers,
            labels,
            whole,
            folders,
            given: input.corrected,
        })
    }

    /// The labels of a unit that a reading goes by. After a correction there is one only, because
    /// the source was read again.
    fn by(&self, unit: usize, reading: usize, corrected: bool) -> Result<Vec<&Label>> {
        let (own, other) = self.labels.get(&unit).ok_or(BAD)?;
        let left_out = reading == WITHOUT && other.is_some();
        if let Some(label) = self.corrected.get(&unit).filter(|_| corrected && !left_out) {
            return Ok(vec![label]);
        }
        Ok(of(own, other.as_ref(), reading))
    }

    fn draws(&self, reading: usize, corrected: bool) -> Result<Draws> {
        // The first reader's verdicts stand where the readers agree.
        let key = READINGS[if reading == WITHOUT { 1 } else { reading }];
        let mut found = Draws {
            undetermined: self.failed.is_some()
                || self.sealed["a"][key]["undetermined"].as_bool().ok_or(BAD)?,
            ..Draws::default()
        };
        for draw in array(&self.sealed["a"], "draws")? {
            let grade = match self.grade(draw, reading, corrected)? {
                None => continue,
                Some(Graded::LeftOut) => {
                    found.left_out += 1;
                    continue;
                }
                Some(Graded::Added) => {
                    found.added += 1;
                    continue;
                }
                Some(Graded::As(grade)) => grade,
            };
            let evidence = text(draw, "evidence")?.to_string();
            *found.by_evidence.entry(evidence).or_default().at(grade) += 1;
            *found.all.at(grade) += 1;
        }
        Ok(found)
    }

    /// The grade of one draw of A, or nothing if it is not among those of this reading.
    fn grade(&self, draw: &Value, reading: usize, corrected: bool) -> Result<Option<Graded>> {
        // The first reader's verdicts stand where the readers agree.
        let verdict = &draw[READINGS[if reading == WITHOUT { 1 } else { reading }]];
        if verdict.is_null() {
            // This reading had all its draws before.
            return Ok(None);
        }
        let counts = verdict["counts"].as_bool().ok_or(BAD)?;
        let evidence = text(draw, "evidence")?;
        let target = at(&draw["target"])?;
        let unit = draw["unit"].as_u64().map(|unit| unit as usize);
        let labels = match unit {
            Some(unit) => self.by(unit, reading, corrected)?,
            None => Vec::new(),
        };
        if labels.is_empty() && unit.is_some() {
            return Ok(None);
        }
        let new = unit.filter(|unit| corrected && self.corrected.contains_key(unit));
        if let Some(unit) = new {
            // It was left out because it is a new name for the target. So the target is a
            // symbol, and pointing an unmeasured site to it is wrong.
            let was = &self.labels[&unit];
            let was = of(&was.0, was.1.as_ref(), reading);
            let hidden = labels[0].unmeasured && was.iter().any(|l| !l.unmeasured);
            let now = labels[0].counts(&target) || !counts && hidden;
            return Ok(Some(match (counts, now) {
                (false, false) => Graded::LeftOut,
                (true, true) => Graded::As(labels[0].drawn(&target, evidence)),
                // What counts never changes in the engine's favour.
                (true, false) => Graded::As(Drawn::Wrong),
                (false, true) => Graded::Added,
            }));
        }
        if !counts {
            return Ok(Some(Graded::LeftOut));
        }
        if !verdict["wrong"].is_null() {
            return Ok(Some(Graded::As(Drawn::Wrong)));
        }
        let grades = labels.iter().map(|label| label.drawn(&target, evidence));
        Ok(Some(Graded::As(grades.max().ok_or(BAD)?)))
    }

    /// Whether the scope of an answer in D holds a use.
    fn there(&self, scope: &str, u: &Use) -> bool {
        let lacks = self.sealed["not_in_the_copy"].as_object();
        scope == "whole" || !u.via && !lacks.is_some_and(|l| l.contains_key(&u.place.path))
    }

    /// How a reference in the source was found.
    fn reference(&self, site: &Place, reference: &Reference) -> Outcome {
        let evidence = reference.targets.iter();
        let evidence = evidence.filter_map(|to| self.pairs.get(&(site.clone(), to.clone())));
        if let Some(evidence) = evidence.max_by_key(|evidence| rank(evidence)) {
            return allowed(evidence, reference.syntax);
        }
        if self.failed.is_some() {
            return Outcome::Unanswered;
        }
        let name = self.names[&reference.targets[0]].clone();
        match self.answers.get(&("whole".to_string(), name)) {
            Some(answer) if answer.complete => Outcome::ClaimedComplete,
            Some(answer) if answer.unresolved.contains(site) => Outcome::Disclosed,
            Some(answer) if !answer.all_listed => Outcome::NotKnown,
            // The engine does not even know the name.
            _ => Outcome::Silent,
        }
    }

    fn definition(&self, definition: &Definition) -> Outcome {
        match self.definitions.get(&definition.place) {
            Some(evidence) => allowed(evidence, definition.syntax),
            None if self.failed.is_some() => Outcome::Unanswered,
            None => Outcome::Silent,
        }
    }

    /// B if `key` is `b`, and C if it is `c`.
    fn search(&self, key: &str, reading: usize, corrected: bool) -> Result<Search> {
        let mut found = Search::default();
        for unit in array(&self.sealed, key)? {
            let unit = unit.as_u64().ok_or(BAD)? as usize;
            let site = at(&self.sealed["units"][format!("{unit:06}")])?;
            let graded = |label: &Label| -> Vec<(Outcome, bool)> {
                if key == "b" {
                    let all = label.references.iter();
                    return all.map(|r| (self.reference(&site, r), r.syntax)).collect();
                }
                let all = label.definitions.iter();
                all.map(|d| (self.definition(d), d.syntax)).collect()
            };
            let before = self.by(unit, reading, false)?;
            let qualifies = |labels: &[&Label]| labels.iter().any(|l| !graded(l).is_empty());
            if !qualifies(&before) {
                continue;
            }
            let labels = self.by(unit, reading, corrected)?;
            if !qualifies(&labels) {
                // It leaves the count and is not replaced.
                found.left += 1;
                continue;
            }
            let (mut worst, mut syntax, mut most) = (Outcome::Found, false, 0);
            for label in labels {
                let all = graded(label);
                let own = all.iter().map(|(found, _)| *found).max();
                worst = worst.max(own.unwrap_or(Outcome::Disputed));
                syntax |= !all.is_empty() && all.iter().all(|(_, syntax)| *syntax);
                most = most.max(all.len());
            }
            found.several += usize::from(most > 1);
            *found.all.entry(worst).or_default() += 1;
            if syntax {
                *found.syntax.entry(worst).or_default() += 1;
            }
        }
        Ok(found)
    }

    /// D in the whole repository or in the copy.
    fn whole(&self, scope: &str, reading: usize, corrected: bool) -> Result<Claims> {
        let there = |u: &Use| self.there(scope, u);
        let mut found = Claims::default();
        for (claim, value) in self
            .whole
            .iter()
            .zip(self.sealed["d"].as_array().into_iter().flatten())
        {
            let labels = claim.by(reading, corrected, &self.whole_corrected);
            if labels.is_empty() {
                continue;
            }
            found.asked += 1;
            let name = text(value, "name")?.to_string();
            match self.answers.get(&(scope.to_string(), name.clone())) {
                Some(answer) if answer.complete => {
                    if found.add(&labels, &answer.uses, there) {
                        found.false_ones.insert(name);
                    }
                }
                Some(answer) => {
                    for reason in &answer.reasons {
                        *found.reasons.entry(reason.clone()).or_default() += 1;
                    }
                }
                // The engine does not know the name, or gave no answer at all.
                None => *found.reasons.entry("no_answer".into()).or_default() += 1,
            }
            if scope == "copy" {
                let via = labels[0]
                    .iter()
                    .flat_map(|uses| uses.iter())
                    .filter(|u| u.via);
                found.via += via.count();
            }
        }
        let proven = self.proven(reading, corrected)?;
        if scope == "whole" {
            found.prove(&proven.whole, &BTreeSet::new());
        } else {
            found.prove(&proven.copy, &proven.open);
        }
        Ok(found)
    }

    fn folder(&self, reading: usize, corrected: bool) -> Result<Claims> {
        let mut found = Claims::default();
        let answers = self.sealed["e"]["answers"].as_array().into_iter().flatten();
        for (claim, value) in self.folders.iter().zip(answers) {
            let labels = claim.by(reading, corrected, &self.folders_corrected);
            let Some(first) = labels.first() else {
                continue;
            };
            found.asked += 1;
            let reported = array(value, "reported")?.iter().map(at);
            let symbol = at(&value["symbol"])?;
            if found.add(&labels, &reported.collect::<Result<_>>()?, |_| true) {
                found.false_ones.insert(proof::key(&symbol));
            }
            let own = symbol.path;
            let elsewhere = |uses: &Vec<Use>| uses.iter().any(|u| u.place.path != own);
            found.outside += usize::from(first.as_ref().is_some_and(elsewhere));
            found.files.push(value["files"].as_u64().ok_or(BAD)?);
            found.no_symbol += usize::from(labels.iter().any(|label| label.is_none()));
        }
        found.prove(&self.proven(reading, corrected)?.folders, &BTreeSet::new());
        Ok(found)
    }
}

/// What a reading goes by, of the first reader's decision and the second one's.
fn of<'l, T>(own: &'l T, other: Option<&'l T>, reading: usize) -> Vec<&'l T> {
    match (reading, other) {
        (STRICT, Some(other)) => vec![own, other],
        (SECOND, Some(other)) => vec![other],
        (WITHOUT, Some(_)) => Vec::new(),
        _ => vec![own],
    }
}

/// The right target, with this evidence.
fn allowed(evidence: &str, syntax: bool) -> Outcome {
    match evidence {
        "inferred" => Outcome::Inferred,
        "syntactic" if !syntax => Outcome::Overclaimed,
        _ => Outcome::Found,
    }
}

impl Label {
    /// Whether a draw of A with this target counts. It is only asked after a correction.
    fn counts(&self, target: &Place) -> bool {
        let unmeasured = self.unmeasured && self.references.is_empty();
        !unmeasured && !self.new_name.contains(target)
    }

    fn drawn(&self, target: &Place, evidence: &str) -> Drawn {
        let right = self
            .references
            .iter()
            .filter(|r| r.targets.contains(target));
        let grades = right.map(|r| match allowed(evidence, r.syntax) {
            Outcome::Overclaimed => Drawn::Overclaimed,
            _ => Drawn::Right,
        });
        grades.max().unwrap_or(Drawn::Wrong)
    }
}

impl Claim {
    fn by<'c>(
        &'c self,
        reading: usize,
        corrected: bool,
        new: &'c BTreeMap<usize, Option<Vec<Use>>>,
    ) -> Vec<&'c Option<Vec<Use>>> {
        let left_out = reading == WITHOUT && self.other.is_some();
        match new.get(&self.number).filter(|_| corrected && !left_out) {
            Some(label) => vec![label],
            None => of(&self.own, self.other.as_ref(), reading),
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Grades {
    right: usize,
    overclaimed: usize,
    wrong: usize,
}

impl Grades {
    fn at(&mut self, grade: Drawn) -> &mut usize {
        match grade {
            Drawn::Right => &mut self.right,
            Drawn::Overclaimed => &mut self.overclaimed,
            Drawn::Wrong => &mut self.wrong,
        }
    }

    fn sum(&self) -> usize {
        self.right + self.overclaimed + self.wrong
    }
}

#[derive(Default)]
struct Draws {
    all: Grades,
    by_evidence: BTreeMap<String, Grades>,
    /// Draws that count only since a correction. They are wrong, and are not among the others.
    added: usize,
    left_out: usize,
    undetermined: bool,
}

#[derive(Default)]
struct Search {
    all: BTreeMap<Outcome, usize>,
    /// Those that need only syntax.
    syntax: BTreeMap<Outcome, usize>,
    /// Units with more than one thing to find.
    several: usize,
    /// Units that a correction took out.
    left: usize,
}

#[derive(Default)]
struct Claims {
    asked: usize,
    complete: usize,
    /// Complete claims that could have left something out, by the labels.
    tests: usize,
    /// Complete claims that did.
    incomplete: usize,
    /// Which ones, as `proof.rs` names them.
    false_ones: BTreeSet<String>,
    /// Complete answers that only the labels of another sample prove false.
    elsewhere: usize,
    /// In the copy: those that may lack a use because of a file that is not in it.
    open: usize,
    /// Uses in complete answers that no label holds.
    not_labelled: usize,
    reasons: BTreeMap<String, usize>,
    /// D: uses that the copy cannot link.
    via: usize,
    /// E: symbols with a use outside their own file, the size of each folder, and questions
    /// without a measured symbol.
    outside: usize,
    files: Vec<u64>,
    no_symbol: usize,
}

impl Draws {
    fn bad(&self) -> usize {
        self.all.wrong + self.all.overclaimed + self.added
    }
}

impl Claims {
    /// Grades an answer that claims to be complete, and says whether it left something out.
    fn add(
        &mut self,
        labels: &[&Option<Vec<Use>>],
        reported: &BTreeSet<Place>,
        there: impl Fn(&Use) -> bool,
    ) -> bool {
        self.complete += 1;
        let expected = |label: &&Option<Vec<Use>>| -> BTreeSet<Place> {
            let uses = label.iter().flatten().filter(|u| there(u));
            uses.map(|u| u.place.clone()).collect()
        };
        let expected: Vec<BTreeSet<Place>> = labels.iter().map(expected).collect();
        // A test only if every reader lists something.
        self.tests += usize::from(expected.iter().all(|uses| !uses.is_empty()));
        // Every use that any reader lists has to be there.
        let bad = expected.iter().any(|uses| !uses.is_subset(reported));
        self.incomplete += usize::from(bad);
        let labelled = |site: &&Place| {
            let mut all = labels.iter().filter_map(|label| label.as_ref()).flatten();
            all.any(|u| u.place == **site)
        };
        self.not_labelled += reported.iter().filter(|site| !labelled(site)).count();
        bad
    }

    /// Adds what the labels of all samples prove.
    fn prove(&mut self, proven: &BTreeSet<String>, open: &BTreeSet<String>) {
        self.elsewhere = proven.difference(&self.false_ones).count();
        self.open = open.difference(&self.false_ones).count();
    }
}

/// The report about a language, from its two repositories.
pub fn score(inputs: [Input; 2]) -> Result<Value> {
    report::report(&read(inputs)?)
}

/// Both repositories, from their labels and the engine's files.
pub fn read(inputs: [Input; 2]) -> Result<[Repository; 2]> {
    let [one, two] = inputs;
    let both = [Repository::new(one)?, Repository::new(two)?];
    let same = |key: &str| both[0].sealed[key] == both[1].sealed[key];
    if !same("language") || same("url") {
        return Err("these are not two repositories of one language".into());
    }
    Ok(both)
}

fn counted(all: &BTreeMap<Outcome, usize>) -> Value {
    let named = FOUND.iter().map(|(found, name)| {
        let count = all.get(found).copied().unwrap_or_default();
        (name.to_string(), json!(count))
    });
    Value::Object(named.collect())
}
