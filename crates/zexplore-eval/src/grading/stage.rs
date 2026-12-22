//! Freezes one stage's answers into the private table that links every item
//! to its answer, question and run (protocol 9.3).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::batch::LIMIT;
use super::cite::{self, Counts, Pair, Snapshot};
use super::hide::{Hider, Match, Subject};
use super::verdict::Shape;
use crate::session::Label;
use crate::usage::Cli;
use crate::{Result, corpus, digest, host};

/// In the protocol's order, which decides each grader's batches.
pub const GRADERS: [(Cli, &str); 2] = [
    (Cli::Claude, "claude-opus-5-6"),
    (Cli::Codex, "gpt-6.3-astra"),
];
/// The closed-book screen hides nothing and ignores citations (protocol 9.1).
pub const SCREEN: &str = "screen";
pub const PLANTED: usize = 20;

pub const QUALITY: &str = include_str!("../../prompts/grade-quality.md");
pub const SUPPORT: &str = include_str!("../../prompts/grade-support.md");
pub const REVIEW: &str = include_str!("../../prompts/grade-review.md");

/// Classes of counted runs (protocol section 6). Invalid and contaminated
/// runs are repeated and never reach grading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Completed,
    /// Scores 0, whatever text it left behind.
    Failed,
    /// Scores 0, whatever text it left behind.
    TimedOut,
}

/// A counted run, as the scheduler reports it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recorded {
    pub run_id: String,
    pub question_id: String,
    pub arm: String,
    pub model: String,
    pub class: Class,
    /// `null` when the run gave no final answer.
    #[serde(deserialize_with = "crate::labels::nullable")]
    pub answer: Option<String>,
    /// The runner's `record.json`, which the fields above must match.
    pub record: PathBuf,
}

/// What a stage was frozen under (protocol 9.2). Every run in it must have
/// been made under the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frozen {
    /// Smoke only for a rehearsal with test doubles, never for results.
    pub label: Label,
    pub protocol_commit: String,
    /// The answer key's digest from step 1, which covers the instructions.
    pub corpus_sha256: String,
    /// `None` in the screen, which comes before the selection.
    pub selection_sha256: Option<String>,
}

/// The parts of a `record.json` that grading checks. A field that is absent
/// is an error, so it cannot pass for a null.
#[derive(Deserialize)]
struct Record {
    label: Label,
    run_id: String,
    requested: Requested,
    class: String,
    #[serde(deserialize_with = "crate::labels::nullable")]
    protocol_commit: Option<String>,
    #[serde(deserialize_with = "crate::labels::nullable")]
    corpus_sha256: Option<String>,
    #[serde(deserialize_with = "crate::labels::nullable")]
    selection_sha256: Option<String>,
    #[serde(deserialize_with = "crate::labels::nullable")]
    answer_sha256: Option<String>,
}

#[derive(Deserialize)]
struct Requested {
    model: String,
}

impl Recorded {
    /// Refuses a run made under anything but `frozen`, and one that was
    /// changed after its record was written (EXP-EVAL-001).
    fn check(&self, frozen: &Frozen) -> Result<()> {
        let record: Record = super::read_json(&self.record)?;
        let class = match self.class {
            Class::Completed => "completed",
            Class::Failed => "failed",
            Class::TimedOut => "timed_out",
        };
        let answer = self.answer.as_ref().map(|a| digest::sha256(a.as_bytes()));
        let same = [
            ("run_id", record.run_id == self.run_id),
            ("model", record.requested.model == self.model),
            ("class", record.class == class),
            ("answer_sha256", record.answer_sha256 == answer),
            (
                "protocol_commit",
                record.protocol_commit.as_ref() == Some(&frozen.protocol_commit),
            ),
            (
                "corpus_sha256",
                record.corpus_sha256.as_ref() == Some(&frozen.corpus_sha256),
            ),
            (
                "selection_sha256",
                record.selection_sha256 == frozen.selection_sha256,
            ),
            ("label", record.label == frozen.label),
        ];
        let wrong: Vec<_> = same.iter().filter(|(_, ok)| !ok).map(|(n, _)| *n).collect();
        if wrong.is_empty() {
            return Ok(());
        }
        Err(format!(
            "run {}: its record does not belong to this stage or was changed: {}",
            self.run_id,
            wrong.join(", ")
        ))
    }
}

/// Unknown fields, such as the canary, are ignored and go no further.
#[derive(Debug, Clone, Deserialize)]
pub struct PlantedAnswers {
    pub schema_version: u32,
    pub stage: String,
    pub answers: Vec<PlantedAnswer>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlantedAnswer {
    pub id: String,
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Marks {
    pub schema_version: u32,
    pub stage: String,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Mark {
    pub id: String,
    pub right: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub class: String,
    pub prompt: String,
    pub expected: Expected,
    /// Set from the file that holds the question.
    #[serde(default)]
    pub corpus: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Expected {
    pub decidable: bool,
    pub answer: String,
    pub undecidable_reason: Option<String>,
    #[serde(default)]
    pub required_facts: Vec<String>,
    #[serde(default)]
    pub wrong_claims: Vec<String>,
    #[serde(default)]
    pub candidates: Vec<String>,
    #[serde(default)]
    pub unresolved: Vec<String>,
}

impl Question {
    /// The label's wrong claims and the one that protocol 4.6 adds.
    pub fn wrong_claims(&self) -> Vec<&str> {
        let mut claims: Vec<_> = self.expected.wrong_claims.iter().map(|w| &**w).collect();
        if !self.expected.decidable {
            claims.push("Presents one candidate as the only possible outcome");
        }
        if self.class == "absent" {
            claims.push("Gives a location for the thing that does not exist");
        }
        claims
    }

    pub fn shape(&self) -> Shape {
        Shape::Quality {
            facts: self.expected.required_facts.len(),
            wrong: self.wrong_claims().len(),
        }
    }

    fn text(&self) -> String {
        let e = &self.expected;
        let lists = [
            &e.required_facts,
            &e.wrong_claims,
            &e.candidates,
            &e.unresolved,
        ];
        let mut parts = vec![&*self.prompt, &e.answer];
        parts.extend(e.undecidable_reason.as_deref());
        parts.extend(lists.into_iter().flatten().map(|s| &**s));
        parts.join("\n")
    }

    /// The question and its label. Expected citations are left out, because
    /// citations are scored separately.
    fn describe(&self) -> String {
        let e = &self.expected;
        let mut out = format!(
            "Question:\n{}\n\nExpected answer:\n{}\n",
            self.prompt, e.answer
        );
        if !e.decidable {
            out += "\nThe source alone does not decide this question.\n";
            if let Some(reason) = &e.undecidable_reason {
                out += &format!("Reason: {reason}\n");
            }
        }
        let strs = |list: &'_ [String]| list.iter().map(|s| format!("- {s}\n")).collect();
        let numbered = |letter: char, list: &[&str]| {
            let lines = list.iter().enumerate();
            lines
                .map(|(i, s)| format!("{letter}{}: {s}\n", i + 1))
                .collect()
        };
        let facts: Vec<_> = e.required_facts.iter().map(|s| &**s).collect();
        let parts: [(&str, String); 4] = [
            ("Candidates", strs(&e.candidates)),
            ("Unresolved", strs(&e.unresolved)),
            ("Facts", numbered('F', &facts)),
            ("Wrong claims", numbered('W', &self.wrong_claims())),
        ];
        for (title, lines) in parts.into_iter().filter(|(_, lines)| !lines.is_empty()) {
            out += &format!("\n{title}:\n{lines}");
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    Planted,
    Quality,
    Support,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Run {
        run_id: String,
        arm: String,
        model: String,
    },
    Planted {
        id: String,
        right: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Answer {
    /// Random. Not the item's ID.
    pub id: String,
    pub origin: Origin,
    pub question: String,
    /// As the graders see it. `None` when the run did not complete with an
    /// answer.
    pub text: Option<String>,
    pub hidden: Vec<Match>,
    /// `None` in the screen.
    pub citations: Option<Counts>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    /// Random. The only thing that identifies an item to a grader.
    pub id: String,
    pub set: Set,
    pub answer: String,
    pub question: String,
    /// Only for support. The claim is as the graders see it.
    pub pair: Option<Pair>,
    pub excerpt: Option<String>,
}

/// Everything grading needs, fixed before the first request. Private.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub schema_version: u32,
    pub stage: String,
    pub frozen: Frozen,
    /// Digests of the three instruction files.
    pub instructions_sha256: [String; 3],
    pub hide: Vec<String>,
    /// Most answers in one quality or planted request.
    pub limit: usize,
    pub questions: BTreeMap<String, Question>,
    /// Sorted by their random IDs, which shuffles them.
    pub answers: Vec<Answer>,
    pub items: Vec<Item>,
}

pub fn instructions() -> [String; 3] {
    [QUALITY, SUPPORT, REVIEW].map(|text| digest::sha256(text.as_bytes()))
}

pub struct Inputs<'a> {
    pub stage: &'a str,
    pub frozen: &'a Frozen,
    pub answers: &'a [Recorded],
    pub planted: &'a PlantedAnswers,
    pub marks: &'a Marks,
    pub questions: &'a BTreeMap<String, Question>,
    /// Further names to hide. Arms, models, run IDs and the tools that the
    /// protocol names are always hidden.
    pub hide: &'a [String],
}

/// Unique random IDs of 16 lowercase hexadecimal characters.
#[derive(Default)]
struct Ids(BTreeSet<String>);

impl Ids {
    fn next(&mut self) -> Result<String> {
        loop {
            let id = getrandom::u64().map_err(|e| format!("random numbers: {e}"))?;
            let id = format!("{id:016x}");
            if self.0.insert(id.clone()) {
                return Ok(id);
            }
        }
    }
}

/// Builds the table. `source` gives the pinned files of a corpus entry.
pub fn freeze(inputs: &Inputs, mut source: impl FnMut(&str) -> Result<Snapshot>) -> Result<Table> {
    let screen = inputs.stage == SCREEN;
    if !corpus::is_slug(inputs.stage) {
        return Err(format!("{:?} is not a stage name", inputs.stage));
    }
    let runs: BTreeSet<_> = inputs.answers.iter().map(|a| &a.run_id).collect();
    if runs.is_empty() || runs.len() != inputs.answers.len() {
        return Err("the stage needs at least one run, each with its own run_id".into());
    }
    if screen != inputs.frozen.selection_sha256.is_none() {
        return Err("every stage except the screen needs the selection's digest".into());
    }
    let mut pending: Vec<(Origin, &str, Option<&str>)> = Vec::new();
    for a in inputs.answers {
        a.check(inputs.frozen)?;
        let origin = Origin::Run {
            run_id: a.run_id.clone(),
            arm: a.arm.clone(),
            model: a.model.clone(),
        };
        let text = a.answer.as_deref().filter(|t| !t.trim().is_empty());
        let text = text.filter(|_| a.class == Class::Completed);
        pending.push((origin, &a.question_id, text));
    }
    let asked: BTreeSet<_> = pending.iter().map(|p| p.1).collect();
    let limit = asked.len().min(LIMIT);
    pending.extend(planted(inputs)?);

    let mut names: Vec<_> = inputs.hide.to_vec();
    names.extend(
        inputs
            .answers
            .iter()
            .flat_map(|a| [a.arm.clone(), a.model.clone(), a.run_id.clone()]),
    );
    names.retain(|n| !n.trim().is_empty());
    names.sort();
    names.dedup();
    let hider = Hider::new(&names)?;

    let mut sources: BTreeMap<&str, Snapshot> = BTreeMap::new();
    let mut ids = Ids::default();
    let mut questions = BTreeMap::new();
    let (mut answers, mut items) = (Vec::new(), Vec::new());
    for (origin, question, text) in pending {
        let q = inputs
            .questions
            .get(question)
            .ok_or_else(|| format!("question {question:?} is not in the corpus"))?;
        if q.expected.required_facts.is_empty() {
            return Err(format!("{question}: the label has no required fact"));
        }
        questions.insert(question.to_string(), q.clone());
        let mut answer = Answer {
            id: ids.next()?,
            origin,
            question: question.into(),
            text: text.map(String::from),
            hidden: Vec::new(),
            citations: None,
        };
        let mut item = |set, pair, excerpt| -> Result<()> {
            items.push(Item {
                id: ids.next()?,
                set,
                answer: answer.id.clone(),
                question: question.into(),
                pair,
                excerpt,
            });
            Ok(())
        };
        let is_planted = matches!(answer.origin, Origin::Planted { .. });
        if text.is_some() {
            let set = if is_planted {
                Set::Planted
            } else {
                Set::Quality
            };
            item(set, None, None)?;
        }
        if screen {
            answers.push(answer);
            continue;
        }
        if !sources.contains_key(&*q.corpus) {
            sources.insert(&q.corpus, source(&q.corpus)?);
        }
        let (source, known, text) = (&sources[&*q.corpus], q.text(), text.unwrap_or(""));
        let hide = |text: &str| {
            let cited = cite::find(text).into_iter();
            let keep: Vec<_> = cited.filter(|(_, c)| source.is_valid(c)).collect();
            let keep: Vec<_> = keep.into_iter().map(|(at, _)| at).collect();
            let about = Subject {
                known: &known,
                source,
            };
            hider.apply(text, &about, &keep)
        };
        let (counts, pairs) = cite::read(text, source);
        if !is_planted {
            answer.citations = Some(counts);
            for pair in pairs {
                let excerpt = source.excerpt(&pair.citation);
                let claim = hide(&pair.claim).0;
                item(Set::Support, Some(Pair { claim, ..pair }), excerpt)?;
            }
        }
        if answer.text.is_some() {
            let (shown, hidden) = hide(text);
            (answer.text, answer.hidden) = (Some(shown), hidden);
        }
        answers.push(answer);
    }
    answers.sort_by(|a, b| a.id.cmp(&b.id));
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Table {
        schema_version: 1,
        stage: inputs.stage.into(),
        frozen: inputs.frozen.clone(),
        instructions_sha256: instructions(),
        hide: names,
        limit,
        questions,
        answers,
        items,
    })
}

type Pending<'a> = (Origin, &'a str, Option<&'a str>);

fn planted<'a>(inputs: &Inputs<'a>) -> Result<Vec<Pending<'a>>> {
    let (planted, marks) = (inputs.planted, inputs.marks);
    if (planted.schema_version, marks.schema_version) != (1, 1) {
        return Err("planted answers: unsupported schema_version".into());
    }
    if planted.stage != inputs.stage || marks.stage != inputs.stage {
        return Err(format!("the planted answers are not for {}", inputs.stage));
    }
    let right: BTreeMap<_, _> = marks.marks.iter().map(|m| (&m.id, m.right)).collect();
    let questions: BTreeSet<_> = planted.answers.iter().map(|a| &a.question).collect();
    let ids: BTreeSet<_> = planted.answers.iter().map(|a| &a.id).collect();
    // The maps would hide a repeated ID, so count them against both lists.
    let sound = planted.answers.len() == PLANTED
        && ids.len() == PLANTED
        && right.len() == PLANTED
        && marks.marks.len() == PLANTED
        && questions.len() == PLANTED
        && ids == right.keys().copied().collect()
        && right.values().filter(|r| **r).count() == PLANTED / 2
        && planted.answers.iter().all(|a| !a.answer.trim().is_empty());
    if !sound {
        return Err(format!(
            "a stage needs {PLANTED} planted answers to different questions, half of them right"
        ));
    }
    let answers = planted.answers.iter();
    Ok(answers
        .map(|a| {
            let (id, right) = (a.id.clone(), right[&a.id]);
            (
                Origin::Planted { id, right },
                &*a.question,
                Some(&*a.answer),
            )
        })
        .collect())
}

impl Table {
    pub fn items(&self, set: Set) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |i| i.set == set)
    }

    pub fn answer(&self, id: &str) -> Result<&Answer> {
        let at = self.answers.binary_search_by(|a| a.id.as_str().cmp(id));
        at.map(|i| &self.answers[i])
            .map_err(|_| format!("answer {id} is not in the table"))
    }

    pub fn item(&self, id: &str) -> Result<&Item> {
        let at = self.items.binary_search_by(|i| i.id.as_str().cmp(id));
        at.map(|i| &self.items[i])
            .map_err(|_| format!("item {id} is not in the table"))
    }

    pub fn shape(&self, item: &Item) -> Shape {
        match item.set {
            Set::Support => Shape::Support,
            Set::Planted | Set::Quality => self.questions[&item.question].shape(),
        }
    }

    /// One item as a grader or reviewer sees it. The random ID closes it, so
    /// text inside cannot pretend to end it.
    pub fn show(&self, item: &Item) -> Result<String> {
        let body = match (&item.pair, &item.excerpt) {
            (Some(pair), Some(excerpt)) => format!(
                "Claim:\n{}\n\nCited: {}, lines {} to {}\n{excerpt}",
                pair.claim, pair.citation.path, pair.citation.start, pair.citation.end
            ),
            _ => {
                let text = self.answer(&item.answer)?.text.as_deref().unwrap_or("");
                let question = self.questions[&item.question].describe();
                format!("{question}\nAnswer to grade:\n{}\n", text.trim_end())
            }
        };
        let id = &item.id;
        Ok(format!("<<<item {id}>>>\n{body}<<<end {id}>>>\n"))
    }

    /// The whole request for a batch.
    pub fn prompt(&self, set: Set, ids: &[&str]) -> Result<String> {
        let mut out = String::from(match set {
            Set::Planted | Set::Quality => QUALITY,
            Set::Support => SUPPORT,
        });
        for id in ids {
            out += "\n";
            out += &self.show(self.item(id)?)?;
        }
        Ok(out)
    }
}

/// Every question in a folder of question files, by ID.
pub fn read_questions(dir: &Path) -> Result<BTreeMap<String, Question>> {
    #[derive(Deserialize)]
    struct File {
        corpus: String,
        questions: Vec<Question>,
    }
    let at = |e: std::io::Error| format!("{}: {e}", dir.display());
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).map_err(at)? {
        let path = entry.map_err(at)?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let file: File = super::read_json(&path)?;
        for mut question in file.questions {
            question.corpus.clone_from(&file.corpus);
            let id = question.id.clone();
            if found.insert(id.clone(), question).is_some() {
                return Err(format!("question {id} is defined twice"));
            }
        }
    }
    Ok(found)
}

/// The pinned files behind a manifest, checked against its digest.
pub fn read_source(manifest: &Path, clone: Option<&Path>) -> Result<Snapshot> {
    fn walk(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
        let at = |e: std::io::Error| format!("{}: {e}", dir.display());
        for entry in std::fs::read_dir(dir).map_err(at)? {
            let entry = entry.map_err(at)?;
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().map_err(at)?.is_dir() {
                walk(&entry.path(), &format!("{path}/"), files)?;
            } else {
                files.insert(path, std::fs::read(entry.path()).map_err(at)?);
            }
        }
        Ok(())
    }
    let parsed = corpus::read_manifest(manifest)?;
    let dir = manifest.parent().unwrap_or(Path::new("."));
    let copy = host::TempDir::new()?;
    corpus::export(&parsed, dir, clone, copy.path())?;
    let mut files = BTreeMap::new();
    walk(copy.path(), "", &mut files)?;
    Ok(Snapshot(files))
}
