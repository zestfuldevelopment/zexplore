//! Blind grading with fake graders (EXP-COV-001). No request leaves here.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use zexplore_eval::digest::sha256;
use zexplore_eval::grading::Folder;
use zexplore_eval::grading::batch::{self, Entry};
use zexplore_eval::grading::cite::Snapshot;
use zexplore_eval::grading::report::Review;
use zexplore_eval::grading::run::Progress;
use zexplore_eval::grading::stage::{
    self, Class, Frozen, Inputs, Marks, Origin, PlantedAnswers, Question, Recorded, Set, Table,
};
use zexplore_eval::host::TempDir;
use zexplore_eval::send::{Reply, Request, Sender, Stop};
use zexplore_eval::session::Label;

const ARMS: [(&str, &str); 4] = [
    ("CC-0", "claude-opus-5-6"),
    ("CC-L", "claude-opus-5-6"),
    ("CC-G", "claude-opus-5-6"),
    ("CX-0", "gpt-6.3-astra"),
];
const CANARY: &str = "zxcanary-made-up";

fn questions() -> BTreeMap<String, Question> {
    let make = |id: String| {
        let question = json!({
            "id": id, "class": "cross_file", "corpus": "demo", "prompt": format!("What does part {id} do?"),
            "expected": {"decidable": true, "answer": "It stops.", "undecidable_reason": null,
                "required_facts": ["It stops", "It says so"], "wrong_claims": ["It never stops"]}
        });
        (id, serde_json::from_value(question).unwrap())
    };
    let real = (0..4).map(|n| format!("demo-{n}"));
    real.chain((0..20).map(|n| format!("extra-{n}")))
        .map(make)
        .collect()
}

/// 4 questions, 4 arms, 2 runs each. The word GOOD or BAD tells the fake
/// graders what to say. Every third answer has two citations.
fn recorded() -> Vec<Recorded> {
    let mut runs = Vec::new();
    for n in 0..32 {
        let (arm, model) = ARMS[n % 4];
        let word = if n % 5 == 0 { "BAD" } else { "GOOD" };
        let cites = if n % 3 == 0 {
            "It stops at a.rs:3. It logs at a.rs:20-22."
        } else {
            ""
        };
        runs.push(Recorded {
            run_id: format!("pilot-run-{n:02}"),
            question_id: format!("demo-{}", n / 8),
            arm: arm.into(),
            model: model.into(),
            class: Class::Completed,
            record: PathBuf::new(),
            answer: Some(format!(
                "Answer {word}. I used codegraph_explore in {arm} with {model}. {cites}"
            )),
        });
    }
    runs
}

fn planted() -> (PlantedAnswers, Marks) {
    let word = |n| if n < 10 { "GOOD" } else { "BAD" };
    let answers: Vec<_> = (0..20)
        .map(|n| json!({"id": format!("p{n:02}"), "question": format!("extra-{n}"), "answer": format!("Answer {}.", word(n))}))
        .collect();
    let marks: Vec<_> = (0..20)
        .map(|n| json!({"id": format!("p{n:02}"), "right": n < 10, "reason": "made up"}))
        .collect();
    let file = |key: &str, list| json!({"schema_version": 1, "stage": "pilot", "canary": CANARY, key: list});
    (
        serde_json::from_value(file("answers", answers)).unwrap(),
        serde_json::from_value(file("marks", marks)).unwrap(),
    )
}

fn frozen() -> Frozen {
    Frozen {
        label: Label::Pilot,
        protocol_commit: "c0".into(),
        corpus_sha256: "00".into(),
        selection_sha256: Some("5e".into()),
    }
}

/// The parts of the runner's record that grading reads, and one it does not.
fn record(run: &Recorded, frozen: &Frozen) -> Value {
    json!({
        "schema_version": 1, "label": frozen.label, "run_id": run.run_id,
        "requested": {"model": run.model, "effort": "high"},
        "class": format!("{:?}", run.class).to_lowercase().replace("timedout", "timed_out"),
        "answer_sha256": run.answer.as_ref().map(|a| sha256(a.as_bytes())),
        "protocol_commit": frozen.protocol_commit, "corpus_sha256": frozen.corpus_sha256,
        "selection_sha256": frozen.selection_sha256,
    })
}

fn try_table(answers: &[Recorded], planted: &(PlantedAnswers, Marks)) -> Result<Table, String> {
    table_from(answers, planted, |_| {})
}

/// `edit` changes the first run's record after it was written.
fn table_from(
    answers: &[Recorded],
    planted: &(PlantedAnswers, Marks),
    edit: impl Fn(&mut Value),
) -> Result<Table, String> {
    let (dir, frozen) = (TempDir::new().unwrap(), frozen());
    let mut answers = answers.to_vec();
    for (n, run) in answers.iter_mut().enumerate() {
        let mut record = record(run, &frozen);
        if n == 0 {
            edit(&mut record);
        }
        run.record = dir.path().join(format!("{n}.json"));
        std::fs::write(&run.record, record.to_string()).unwrap();
    }
    let inputs = Inputs {
        stage: "pilot",
        frozen: &frozen,
        answers: &answers,
        planted: &planted.0,
        marks: &planted.1,
        questions: &questions(),
        hide: &[],
    };
    let lines: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let files = || BTreeMap::from([("a.rs".to_string(), lines.clone().into_bytes())]);
    stage::freeze(&inputs, |_| Ok(Snapshot(files())))
}

fn table() -> Table {
    try_table(&recorded(), &planted()).unwrap()
}

/// Item IDs and bodies, as a grader could read them from the prompt.
fn items(prompt: &str) -> Vec<(String, String)> {
    let blocks = prompt.split("<<<item ").skip(1);
    blocks
        .map(|b| {
            let (id, rest) = b.split_once(">>>").unwrap();
            let end = format!("<<<end {id}>>>");
            (id.to_string(), rest.split_once(&end).unwrap().0.to_string())
        })
        .collect()
}

fn honest(id: &str, body: &str) -> Value {
    if body.contains("Claim:") {
        return json!({"id": id, "verdict": "supports"});
    }
    let good = body.contains("GOOD");
    json!({"id": id, "facts": {"F1": true, "F2": good}, "wrong": {"W1": false}})
}

fn opposite(id: &str, body: &str) -> Value {
    let good = body.contains("GOOD");
    json!({"id": id, "facts": {"F1": true, "F2": !good}, "wrong": {"W1": false}})
}

/// A fake grader. `answer` gives the verdicts for one item, normally one.
struct Fake<F> {
    answer: F,
    seen: Vec<Request>,
    stop_after: usize,
}

impl<F: FnMut(&Request, &str, &str) -> Vec<Value>> Fake<F> {
    fn new(answer: F) -> Self {
        Self {
            answer,
            seen: Vec::new(),
            stop_after: usize::MAX,
        }
    }
}

impl<F: FnMut(&Request, &str, &str) -> Vec<Value>> Sender for Fake<F> {
    fn send(&mut self, request: &Request) -> Result<Reply, Stop> {
        if self.seen.len() >= self.stop_after {
            return Err(Stop::Limit("the test's limit".into()));
        }
        self.seen.push(request.clone());
        let verdicts: Vec<_> = items(&request.prompt)
            .iter()
            .flat_map(|(id, body)| (self.answer)(request, id, body))
            .collect();
        Ok(Reply {
            answer: Some(json!({ "verdicts": verdicts }).to_string()),
            tokens: Some(100),
        })
    }
}

fn is_planted(table: &Table, id: &str) -> bool {
    table.item(id).unwrap().set == Set::Planted
}

fn submission(
    table: &Table,
    dir: &Path,
    kind: &str,
    change: impl Fn(&str, Value) -> Value,
) -> String {
    let mut verdicts = Vec::new();
    for entry in std::fs::read_dir(dir.join("sheets").join(kind))
        .into_iter()
        .flatten()
    {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for word in [
            "CC-",
            "CX-",
            "claude",
            "gpt",
            "pilot-run",
            "codegraph",
            CANARY,
        ] {
            assert!(!text.contains(word), "a reviewer's page shows {word}");
        }
        let (id, body) = items(&text).pop().unwrap();
        assert!(!is_planted(table, &id));
        verdicts.push(change(&id, honest(&id, &body)));
    }
    json!({"reviewer": "someone else", "verdicts": verdicts}).to_string()
}

#[test]
fn exp_cov_001_batches_equal_those_computed_with_numpy() {
    let golden = |count: usize, answers: usize, pairs: usize, limit| {
        let owned: Vec<_> = (0..count)
            .map(|i| {
                let (answer, id) = (i / pairs, sha256(i.to_string().as_bytes()));
                (
                    id[..16].to_string(),
                    format!("q{}", answer / answers),
                    format!("a{answer}"),
                )
            })
            .collect();
        let entries = owned.iter().map(|(id, question, answer)| Entry {
            id,
            question,
            answer,
        });
        let text = |entries: Vec<_>| -> String {
            let both = (0..2).flat_map(|g| batch::plan(entries.clone(), limit, g));
            both.map(|b| b.join(" ") + "\n").collect()
        };
        let backwards = text(entries.clone().rev().collect());
        assert_eq!(text(entries.collect()), backwards, "arrival order matters");
        sha256(backwards.as_bytes())
    };
    // Printed by tests/fixtures/numpy/vectors.py.
    assert_eq!(
        golden(168, 2, 1, 10),
        "893073491345047f91998c2089affaba0b7fc9429b664baab9f4b02ca6d379c3"
    );
    assert_eq!(
        golden(32, 8, 1, 4),
        "f8468c1783e22c54989f4887900defec8c7b7abb78d510189f3ae808ae298e5a"
    );
    assert_eq!(
        golden(224, 8, 7, 10),
        "c2b9b91f7a335dee8f69bf06f0073cc47b36f61a6db399da11e8d8d5383c9762"
    );
}

#[test]
fn exp_cov_001_no_request_shows_an_arm_or_two_answers_to_one_question() {
    let (dir, table) = (TempDir::new().unwrap(), table());
    let folder = Folder::create(dir.path(), &table).unwrap();
    let mut fake = Fake::new(|_, id, body| vec![honest(id, body)]);
    let Progress::Done(done) = folder.run(&mut fake).unwrap() else {
        panic!("not done")
    };
    assert_eq!(done.scores, [20, 20]);
    let mut graded: BTreeMap<(String, String), usize> = BTreeMap::new();
    for request in &fake.seen {
        assert_eq!(request.effort, "medium");
        let ids: Vec<_> = items(&request.prompt)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let found: Vec<_> = ids.iter().map(|id| table.item(id).unwrap()).collect();
        let set = found[0].set;
        assert!(
            found.iter().all(|i| i.set == set),
            "two sets in one request"
        );
        assert!(ids.len() <= if set == Set::Support { 10 } else { 4 });
        let mut answers = BTreeMap::new();
        for item in &found {
            let first = answers.entry(&item.question).or_insert(&item.answer);
            assert_eq!(*first, &item.answer, "two answers to one question");
            *graded
                .entry((request.model.clone(), item.id.clone()))
                .or_default() += 1;
        }
        let mut secrets = vec![
            "CC-",
            "CX-",
            "claude",
            "gpt",
            "pilot-run",
            "codegraph",
            CANARY,
        ];
        secrets.extend(
            ["planted", "demo-", "extra-"]
                .iter()
                .filter(|_| set == Set::Support),
        );
        secrets.push("planted");
        secrets.extend(table.answers.iter().map(|a| &*a.id));
        for secret in secrets {
            assert!(!request.prompt.contains(secret), "a request shows {secret}");
        }
        assert!(!request.id.contains("planted"));
    }
    assert_eq!(graded.len(), 2 * table.items.len());
    assert!(graded.values().all(|n| *n == 1));
    let removed = table
        .answers
        .iter()
        .flat_map(|a| &a.hidden)
        .filter(|m| m.removed);
    assert_eq!(removed.count(), 32 * 3);
}

#[test]
fn exp_cov_001_planted_answers_pass_at_18_and_not_at_17() {
    for (wrong, accepted) in [(2, true), (3, false)] {
        for grader in ["claude-opus-5-6", "gpt-6.3-astra"] {
            let (dir, table) = (TempDir::new().unwrap(), table());
            let folder = Folder::create(dir.path(), &table).unwrap();
            let mut left = wrong;
            let mut fake = Fake::new(|r, id, body| {
                if r.model == grader && is_planted(&table, id) && left > 0 {
                    left -= 1;
                    return vec![opposite(id, body)];
                }
                vec![honest(id, body)]
            });
            match folder.run(&mut fake).unwrap() {
                Progress::Done(done) => {
                    assert!(accepted);
                    assert_eq!(done.scores.iter().sum::<usize>(), 38);
                }
                Progress::Refused(scores) => {
                    assert!(!accepted);
                    assert_eq!(scores.iter().sum::<usize>(), 37);
                    let ids = fake.seen.iter().flat_map(|r| items(&r.prompt));
                    assert!(
                        ids.into_iter().all(|(id, _)| is_planted(&table, &id)),
                        "a real answer was sent"
                    );
                    assert!(folder.report().unwrap_err().contains("refused"));
                }
                Progress::Stopped(why) => panic!("{why}"),
            }
        }
    }
}

#[test]
fn exp_cov_001_bad_verdicts_are_retried_twice_and_then_go_to_a_reviewer() {
    type Bad = fn(&str, &str) -> Vec<Value>;
    let kinds: [(&str, Bad); 4] = [
        ("missing", |_, _| vec![]),
        ("malformed", |id, _| {
            vec![json!({"id": id, "facts": {"F1": true}, "wrong": {}})]
        }),
        ("twice", |id, body| vec![honest(id, body), honest(id, body)]),
        ("extra", |_, body| vec![honest("ffffffffffffffff", body)]),
    ];
    for (kind, bad) in kinds {
        for (failures, reviews) in [(2, 0), (3, 1)] {
            let (dir, table) = (TempDir::new().unwrap(), table());
            let folder = Folder::create(dir.path(), &table).unwrap();
            let target = table.items(Set::Quality).next().unwrap().id.clone();
            let mut tries = 0;
            let mut fake = Fake::new(|r, id, body| {
                if r.model == "gpt-6.3-astra" && id == target {
                    tries += 1;
                    if tries <= failures {
                        return bad(id, body);
                    }
                }
                vec![honest(id, body)]
            });
            let Progress::Done(done) = folder.run(&mut fake).unwrap() else {
                panic!("not done")
            };
            drop(fake);
            assert_eq!(tries, 3, "{kind}");
            assert_eq!(done.quality[1].failed.len(), reviews, "{kind}");
            assert_eq!(
                done.quality[1].extra,
                if kind == "extra" { failures } else { 0 }
            );
            assert_eq!(folder.sheets().unwrap()[0], reviews, "{kind}");
        }
    }
}

#[test]
fn exp_cov_001_a_planted_answer_without_a_verdict_counts_against_the_grader() {
    let (dir, table) = (TempDir::new().unwrap(), table());
    let folder = Folder::create(dir.path(), &table).unwrap();
    let lost: BTreeSet<_> = table
        .items(Set::Planted)
        .take(3)
        .map(|i| i.id.clone())
        .collect();
    let mut fake = Fake::new(|r, id, body| {
        let skip = r.model == "claude-opus-5-6" && lost.contains(id);
        if skip { vec![] } else { vec![honest(id, body)] }
    });
    let progress = folder.run(&mut fake).unwrap();
    assert!(
        matches!(progress, Progress::Refused([17, 20])),
        "{progress:?}"
    );
}

#[test]
fn exp_cov_001_a_stopped_stage_goes_on_without_sending_twice() {
    let (one, two, table) = (TempDir::new().unwrap(), TempDir::new().unwrap(), table());
    let whole = Folder::create(one.path(), &table).unwrap();
    let mut all = Fake::new(|_, id, body| vec![honest(id, body)]);
    whole.run(&mut all).unwrap();

    let parts = Folder::create(two.path(), &table).unwrap();
    let mut sent = Vec::new();
    loop {
        let mut fake = Fake::new(|_, id, body| vec![honest(id, body)]);
        fake.stop_after = 7;
        let progress = parts.run(&mut fake).unwrap();
        sent.append(&mut fake.seen);
        match progress {
            Progress::Stopped(why) => assert!(why.contains("the test's limit")),
            Progress::Done(_) => break,
            Progress::Refused(_) => panic!("refused"),
        }
    }
    assert_eq!(
        sent, all.seen,
        "the same requests in the same order, once each"
    );
}

#[test]
fn exp_cov_001_reviews_and_the_check_lead_to_grades() {
    let (dir, table) = (TempDir::new().unwrap(), table());
    let folder = Folder::create(dir.path(), &table).unwrap();
    let odd: BTreeSet<_> = table
        .items(Set::Quality)
        .take(3)
        .map(|i| i.id.clone())
        .collect();
    let claim = table.items(Set::Support).next().unwrap().id.clone();
    let mut fake = Fake::new(|r, id, body| {
        if r.model == "gpt-6.3-astra" && odd.contains(id) {
            return vec![opposite(id, body)];
        }
        if r.model == "gpt-6.3-astra" && id == claim {
            return vec![json!({"id": id, "verdict": "does not"})];
        }
        vec![honest(id, body)]
    });
    assert!(matches!(folder.run(&mut fake).unwrap(), Progress::Done(_)));
    let requests = fake.seen.len() as u64;
    let [third, check] = folder.sheets().unwrap();
    assert_eq!(third, 4);
    // 29 agreed answers over 4 arms, rounded up for each arm.
    assert_eq!(check, 4);
    assert!(folder.report().unwrap_err().contains("8 items still need"));

    let good = submission(&table, dir.path(), "third", |_, v| v);
    let wrong_kind = folder.decide(Review::Check, &good).unwrap_err();
    assert!(wrong_kind.contains("nothing was recorded"), "{wrong_kind}");
    let broken = submission(&table, dir.path(), "third", |_, mut v| {
        v["note"] = json!("x");
        v
    });
    assert!(folder.decide(Review::Third, &broken).is_err());
    assert_eq!(folder.decide(Review::Third, &good).unwrap(), 4);
    assert!(
        folder
            .decide(Review::Third, &good)
            .unwrap_err()
            .contains("already decided")
    );
    let checks = submission(&table, dir.path(), "check", |_, v| v);
    assert_eq!(folder.decide(Review::Check, &checks).unwrap(), 4);

    let report = folder.report().unwrap();
    assert_eq!(
        (report.quality.both_decided, report.quality.agreed),
        (32, 29)
    );
    assert_eq!(
        (
            report.check.checked,
            report.check.wrong,
            report.check.regrade
        ),
        (4, 0, false)
    );
    let tokens = report
        .graders
        .iter()
        .map(|g| g.tokens.unwrap())
        .sum::<u64>();
    assert_eq!(tokens, requests * 100);
    assert_eq!(report.runs.len(), 32);
    for (n, run) in report.runs.iter().enumerate() {
        assert_eq!(run.run_id, format!("pilot-run-{n:02}"));
        assert_eq!((run.success, &*run.arm), (n % 5 != 0, ARMS[n % 4].0));
    }
    let cc0 = &report.arms["CC-0"];
    assert_eq!(
        (
            cc0.runs,
            cc0.citations,
            cc0.valid_citations,
            cc0.without_citation
        ),
        (8, 6, 6, 5)
    );
    assert_eq!(report.arms.values().map(|a| a.supports).sum::<usize>(), 22);
    let published = serde_json::to_string(&report).unwrap();
    assert!(!published.contains("Answer ") && !published.contains("It stops"));
}

#[test]
fn exp_cov_001_more_than_five_percent_wrong_means_regrading() {
    let (dir, table) = (TempDir::new().unwrap(), table());
    let folder = Folder::create(dir.path(), &table).unwrap();
    folder
        .run(&mut Fake::new(|_, id, body| vec![honest(id, body)]))
        .unwrap();
    assert_eq!(folder.sheets().unwrap(), [0, 4]);
    let first = std::cell::Cell::new(true);
    let checks = submission(&table, dir.path(), "check", |id, v| {
        let body = if v["facts"]["F2"] == true {
            "GOOD"
        } else {
            "BAD"
        };
        if first.replace(false) {
            opposite(id, body)
        } else {
            v
        }
    });
    folder.decide(Review::Check, &checks).unwrap();
    let report = folder.report().unwrap();
    assert_eq!((report.check.wrong, report.check.regrade), (1, true));
    assert!(report.runs.is_empty() && report.arms.is_empty());
}

#[test]
fn exp_cov_001_a_run_without_an_answer_scores_zero_and_is_not_sent() {
    let mut runs = recorded();
    runs[1].answer = None;
    runs[2].answer = Some("  \n".into());
    let (dir, table) = (
        TempDir::new().unwrap(),
        try_table(&runs, &planted()).unwrap(),
    );
    assert_eq!(table.items(Set::Quality).count(), 30);
    let folder = Folder::create(dir.path(), &table).unwrap();
    folder
        .run(&mut Fake::new(|_, id, body| vec![honest(id, body)]))
        .unwrap();
    folder.sheets().unwrap();
    let checks = submission(&table, dir.path(), "check", |_, v| v);
    folder.decide(Review::Check, &checks).unwrap();
    let report = folder.report().unwrap();
    assert_eq!(report.runs.len(), 32);
    assert!(!report.runs[1].success && !report.runs[2].success);
    assert_eq!(report.arms["CC-L"].without_answer, 1);
}

/// Found in the review of PR 16. Nothing here is passed as a name to hide.
#[test]
fn exp_cov_001_self_descriptions_reach_neither_graders_nor_reviewers() {
    let mut runs = recorded();
    let lines = [
        "I used the literal-search control search_literal at a.rs:3 (pilot-run-01).",
        "Using Claude Opus 5.6 I used `Grep` in pilot-run-02. Elapsed: 12s. Total tokens: 4000. See a.rs:4.",
        "CodeGraph (CC-G) found a.rs:5 in 14 seconds with GPT-6.3 Astra.",
    ];
    for (n, run) in runs.iter_mut().enumerate() {
        run.answer = Some(format!("Answer GOOD. {}", lines[n % 3]));
    }
    let (dir, table) = (
        TempDir::new().unwrap(),
        try_table(&runs, &planted()).unwrap(),
    );
    let folder = Folder::create(dir.path(), &table).unwrap();
    // The graders disagree on every real item, so each one gets a page.
    let mut fake = Fake::new(|r, id, body| {
        let mut verdict = honest(id, body);
        if r.model == "gpt-6.3-astra" && !is_planted(&table, id) {
            if body.contains("Claim:") {
                verdict["verdict"] = json!("does not");
            } else {
                verdict["facts"]["F1"] = json!(false);
            }
        }
        vec![verdict]
    });
    folder.run(&mut fake).unwrap();
    let mut texts: Vec<_> = fake.seen.iter().map(|r| r.prompt.clone()).collect();
    assert_eq!(folder.sheets().unwrap(), [64, 0]);
    for entry in std::fs::read_dir(dir.path().join("sheets/third")).unwrap() {
        texts.push(std::fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    let clues = [
        "literal",
        "grep",
        "claude",
        "opus",
        "gpt",
        "astra",
        "codegraph",
        "cc-",
        "pilot-run",
        "elapsed",
        "12s",
        "4000",
    ];
    for text in &texts {
        for (_, body) in items(text) {
            let body = body.to_lowercase();
            let clue = clues.iter().find(|c| body.contains(**c));
            assert_eq!(clue, None, "{body}");
        }
    }
    let whole = "Answer GOOD. I used the [removed] [removed] at a.rs:3 ([removed]).";
    assert!(texts.iter().any(|t| t.contains(whole)));
}

#[test]
fn exp_eval_001_a_record_from_another_stage_or_changed_later_is_refused() {
    let refused =
        |edit: &dyn Fn(&mut Value)| table_from(&recorded(), &planted(), edit).unwrap_err();
    for key in ["protocol_commit", "corpus_sha256", "selection_sha256"] {
        for other in [json!("ff"), json!(""), Value::Null] {
            let why = refused(&|r| r[key] = other.clone());
            assert!(
                why.contains("pilot-run-00") && why.ends_with(&format!(": {key}")),
                "{why}"
            );
        }
    }
    for (key, other) in [
        ("run_id", json!("pilot-run-01")),
        ("class", json!("failed")),
        ("class", json!("contaminated")),
        ("answer_sha256", json!(sha256(b"another answer"))),
        ("answer_sha256", Value::Null),
        ("label", json!("smoke")),
        ("label", json!("measured")),
    ] {
        let why = refused(&|r| r[key] = other.clone());
        assert!(why.ends_with(&format!(": {key}")), "{why}");
    }
    let why = refused(&|r| r["requested"]["model"] = json!("another"));
    assert!(why.ends_with(": model"), "{why}");
    // An absent field is not a null.
    let fields = [
        "label",
        "run_id",
        "requested",
        "class",
        "protocol_commit",
        "corpus_sha256",
        "selection_sha256",
        "answer_sha256",
    ];
    for key in fields {
        let why = refused(&|r| {
            r.as_object_mut().unwrap().remove(key);
        });
        assert!(why.contains(&format!("missing field `{key}`")), "{why}");
    }
    // Every counted class and a run without an answer pass with their own record.
    let mut runs = recorded();
    (runs[0].class, runs[0].answer) = (Class::Failed, None);
    runs[1].class = Class::TimedOut;
    assert_eq!(try_table(&runs, &planted()).unwrap().frozen, frozen());
}

#[test]
fn exp_cov_001_only_completed_runs_are_graded() {
    let mut runs = recorded();
    // Both would be graded as right if their text counted.
    runs[1].class = Class::TimedOut;
    runs[3].class = Class::Failed;
    let (dir, table) = (
        TempDir::new().unwrap(),
        try_table(&runs, &planted()).unwrap(),
    );
    let folder = Folder::create(dir.path(), &table).unwrap();
    let mut fake = Fake::new(|_, id, body| vec![honest(id, body)]);
    folder.run(&mut fake).unwrap();
    folder.sheets().unwrap();
    let checks = submission(&table, dir.path(), "check", |_, v| v);
    folder.decide(Review::Check, &checks).unwrap();
    let report = folder.report().unwrap();
    assert_eq!((report.runs.len(), report.quality.items), (32, 30));
    assert!(!report.runs[1].success && !report.runs[3].success);
    // A repeated run is not a counted one.
    let invalid = json!({"run_id": "run-1", "question_id": "q", "arm": "CC-0", "model": "m",
        "class": "invalid", "answer": null, "record": "r.json"});
    assert!(serde_json::from_value::<Recorded>(invalid).is_err());
}

#[test]
fn exp_cov_001_ids_are_unique_opaque_and_new_each_time() {
    let (a, b) = (table(), table());
    let ids = |t: &Table| -> Vec<String> {
        let answers = t.answers.iter().map(|a| a.id.clone());
        answers
            .chain(t.items.iter().map(|i| i.id.clone()))
            .collect()
    };
    let all: BTreeSet<_> = ids(&a).into_iter().chain(ids(&b)).collect();
    assert_eq!(all.len(), ids(&a).len() * 2);
    let hex = |id: &String| id.len() == 16 && id.bytes().all(|b| b"0123456789abcdef".contains(&b));
    assert!(all.iter().all(hex));
}

#[test]
fn exp_cov_001_planted_answers_must_be_20_and_half_right() {
    let (answers, marks) = planted();
    let refused = |change: &dyn Fn(&mut PlantedAnswers, &mut Marks)| {
        let (mut answers, mut marks) = (answers.clone(), marks.clone());
        change(&mut answers, &mut marks);
        try_table(&recorded(), &(answers, marks)).is_err()
    };
    assert!(!refused(&|_, _| ()));
    assert!(refused(&|a, _| drop(a.answers.pop())));
    assert!(refused(&|_, m| m.marks[0].right = false));
    assert!(refused(&|_, m| m.marks[0].id = "p19".into()));
    assert!(refused(&|a, _| a.answers[0].question = "extra-1".into()));
    assert!(refused(&|a, _| a.stage = "screen".into()));
    // Found in the review of PR 16: one ID used twice, in both files.
    assert!(refused(&|a, m| {
        a.answers[19].id = "p00".into();
        m.marks[19].id = "p00".into();
        m.marks[19].right = true;
    }));
    assert!(refused(&|a, _| a.answers[19].id = "p00".into()));
}

#[test]
fn a_frozen_table_is_not_replaced_and_saved_batches_must_match_it() {
    let (dir, table) = (TempDir::new().unwrap(), table());
    let folder = Folder::create(dir.path(), &table).unwrap();
    assert!(Folder::create(dir.path(), &table).is_err());
    folder
        .run(&mut Fake::new(|_, id, body| vec![honest(id, body)]))
        .unwrap();
    let batches = std::fs::read_dir(dir.path().join("private/batches")).unwrap();
    let path = batches.map(|e| e.unwrap().path()).min().unwrap();
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    saved["items"].as_array_mut().unwrap().reverse();
    std::fs::write(&path, saved.to_string()).unwrap();
    assert!(
        folder
            .report()
            .unwrap_err()
            .contains("does not match the frozen table")
    );
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("not-created");
    assert!(
        Folder::create(&checkout, &table)
            .unwrap_err()
            .contains("inside a git repository")
    );
    std::fs::remove_dir(&checkout).unwrap();
}

/// The real question files, through the command line. The screen needs no
/// clones and ignores citations.
#[test]
fn exp_cov_001_the_screen_is_prepared_from_the_real_corpus() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let questions = stage::read_questions(&corpus.join("questions")).unwrap();
    let asked: Vec<_> = questions.values().filter(|q| q.class != "absent").collect();
    let dir = TempDir::new().unwrap();
    let save = |name: &str, value: Value| {
        std::fs::write(dir.path().join(name), value.to_string()).unwrap();
    };
    let runs: Vec<_> =
        asked
            .iter()
            .flat_map(|q| {
                ["claude-opus-5-6", "gpt-6.3-astra"].map(|m| json!({
            "run_id": format!("{}-{m}", q.id), "question_id": q.id, "arm": "", "model": m, "class": "completed",
            "record": format!("{}-{m}.json", q.id), "answer": format!("I am {m}. {} See a.rs:1.", q.expected.answer)
        }))
            })
            .collect();
    save("answers.json", json!(runs));
    // A rehearsal with test doubles, as the scheduler labels it.
    let stage = Frozen {
        label: Label::Smoke,
        protocol_commit: "c".repeat(40),
        corpus_sha256: "0".repeat(64),
        selection_sha256: None,
    };
    let read: Vec<Recorded> = serde_json::from_value(json!(runs)).unwrap();
    for run in &read {
        save(run.record.to_str().unwrap(), record(run, &stage));
    }
    let list = |f: &dyn Fn(usize) -> Value| (0..20).map(f).collect::<Vec<_>>();
    save(
        "screen.answers.json",
        json!({"schema_version": 1, "stage": "screen", "canary": CANARY,
        "answers": list(&|n| json!({"id": format!("p{n}"), "question": asked[n].id, "answer": "x"}))}),
    );
    save(
        "screen.marks.json",
        json!({"schema_version": 1, "stage": "screen", "canary": CANARY,
        "marks": list(&|n| json!({"id": format!("p{n}"), "right": n % 2 == 0, "reason": "x"}))}),
    );
    let grade = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_zexplore-eval"))
            .arg("grade")
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text)
    };
    let (here, out) = (dir.path().to_str().unwrap(), dir.path().join("stage"));
    let (answers, out) = (
        format!("{here}/answers.json"),
        out.to_str().unwrap().to_string(),
    );
    let (corpus, key) = (corpus.to_str().unwrap().to_string(), "0".repeat(64));
    let prepare_as = |label: &str, out: &str, more: &[&str]| {
        let args = [
            "prepare",
            "screen",
            "--answers",
            &answers,
            "--planted",
            here,
            "--corpus",
            &corpus,
            "--clones",
            here,
            "--label",
            label,
            "--protocol",
            &stage.protocol_commit,
            "--key",
            &key,
            "--out",
            out,
        ];
        grade(&[&args[..], more].concat())
    };
    let prepare = |out: &str, more: &[&str]| prepare_as("smoke", out, more);
    // Smoke runs never pass as a real stage.
    let (code, text) = prepare_as("pilot", &format!("{here}/other"), &[]);
    assert!(code == Some(2) && text.contains(": label"), "{text}");
    assert_eq!(prepare_as("real", &format!("{here}/other"), &[]).0, Some(2));
    // The screen has no selection, neither in the command nor in a record.
    let other = format!("{here}/other");
    let (code, text) = prepare(&other, &["--selection", &key]);
    assert_eq!(code, Some(2), "{text}");
    let mut selected = record(&read[0], &stage);
    selected["selection_sha256"] = json!(key);
    save(read[0].record.to_str().unwrap(), selected);
    let (code, text) = prepare(&other, &[]);
    assert!(
        code == Some(2) && text.contains(": selection_sha256"),
        "{text}"
    );
    save(read[0].record.to_str().unwrap(), record(&read[0], &stage));
    let (code, text) = prepare(&out, &[]);
    assert_eq!(code, Some(0), "{text}");
    let table = std::fs::read(Path::new(&out).join("private/table.json")).unwrap();
    let table: Table = serde_json::from_slice(&table).unwrap();
    assert_eq!(table.frozen, stage);
    assert_eq!(
        (table.limit, table.items(Set::Quality).count()),
        (10, runs.len())
    );
    assert_eq!(table.items(Set::Support).count(), 0);
    let shown = |a: &stage::Answer| {
        matches!(a.origin, Origin::Planted { .. })
            || a.text
                .as_deref()
                .is_some_and(|t| t.starts_with("I am ") && !t.contains("[removed]"))
    };
    assert!(table.answers.iter().all(shown), "the screen hides nothing");
    let undecidable = table
        .questions
        .values()
        .find(|q| !q.expected.decidable)
        .unwrap();
    assert!(
        undecidable
            .wrong_claims()
            .last()
            .unwrap()
            .contains("only possible outcome")
    );
    let (code, text) = grade(&["status", &out]);
    assert_eq!(code, Some(0));
    assert!(text.contains("have not been sent"), "{text}");
    assert_eq!(grade(&["report", &out]).0, Some(2));
}
