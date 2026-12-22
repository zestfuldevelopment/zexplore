//! Planted answers that test the graders (EXP-COV-001, protocol section 9.3).
//!
//! `corpus/planted/<stage>.answers.json` is what the grader reads and
//! `<stage>.marks.json` says which answers are right. They are not part of the
//! answer key, so the corpus lock leaves them out.

use super::{lines, read_json, text, Tree, CANARY_PREFIX};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const STAGES: [&str; 2] = ["screen", "pilot"];
/// The classes the screen and the pilot grade. Neither grades absent symbols.
const GRADED: [&str; 3] = ["cross_file", "ambiguous", "direct_lookup"];
const PER_STAGE: usize = 20;

/// What a planted answer needs to know about the question it answers.
struct Question {
    repository: String,
    class: String,
    set: String,
}

/// `path:start` or `path:start-end`, matched as protocol section 4.6 does.
fn citations(answer: &str) -> Vec<(String, usize, usize)> {
    let number = |s: &str| -> Option<(usize, usize)> {
        let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        Some((s[..digits].parse().ok()?, digits))
    };
    let mut found = Vec::new();
    for token in answer.split(|c: char| c.is_whitespace() || "`\"'(),;<>[]*".contains(c)) {
        let parts: Vec<&str> = token.split(':').collect();
        for pair in parts.windows(2) {
            let (path, rest) = (pair[0], pair[1]);
            if !path.chars().any(|c| c.is_ascii_alphabetic()) || path.starts_with("//") {
                continue;
            }
            let Some((start, used)) = number(rest) else {
                continue;
            };
            let end = rest[used..]
                .strip_prefix(['-', '–'])
                .and_then(number)
                .map_or(start, |(end, _)| end);
            let path = path.strip_prefix("./").unwrap_or(path);
            found.push((path.to_string(), start, end));
        }
    }
    found
}

fn check_stage(
    stage: &str,
    answers: &Value,
    marks: &Value,
    questions: &BTreeMap<String, Question>,
    trees: &BTreeMap<String, Tree>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut fail = |message: String| errors.push(format!("planted {stage}: {message}"));
    for (kind, document) in [("answers", answers), ("marks", marks)] {
        if document["schema_version"] != 1 || text(document, "stage") != stage {
            fail(format!("{kind}: wrong schema_version or stage"));
        }
    }
    let rows = |document: &Value, key: &str| document[key].as_array().cloned().unwrap_or_default();
    let (answers, marks) = (rows(answers, "answers"), rows(marks, "marks"));
    if answers.len() != PER_STAGE || marks.len() != PER_STAGE {
        fail(format!("needs {PER_STAGE} answers and {PER_STAGE} marks"));
    }
    let mut right = BTreeMap::new();
    for mark in &marks {
        let id = text(mark, "id");
        match mark["right"].as_bool() {
            Some(value) if right.insert(id.to_string(), value).is_none() => {}
            _ => fail(format!("mark {id:?} is repeated or not true or false")),
        }
        if text(mark, "reason").trim().is_empty() {
            fail(format!("mark {id:?} has no reason"));
        }
    }
    if right.values().filter(|r| **r).count() != PER_STAGE / 2 {
        fail("half the answers must be right".into());
    }
    let (mut ids, mut asked, mut covered) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for answer in &answers {
        let (id, name, body) = (
            text(answer, "id"),
            text(answer, "question"),
            text(answer, "answer"),
        );
        if !ids.insert(id) || !right.contains_key(id) {
            fail(format!("answer {id:?} is repeated or has no mark"));
        }
        if !asked.insert(name) {
            fail(format!("{name} is answered twice"));
        }
        let lower = body.to_lowercase();
        if body.trim().is_empty() || lower.contains("planted") || lower.contains("zxcanary") {
            fail(format!("{id}: the answer is empty or says what it is"));
        }
        let Some(question) = questions.get(name) else {
            fail(format!("{id}: unknown question {name:?}"));
            continue;
        };
        if !GRADED.contains(&question.class.as_str()) {
            fail(format!("{name}: {} is not graded here", question.class));
        }
        if stage == "screen" && question.set != "study" {
            fail(format!("{name}: the screen grades study questions only"));
        }
        if let Some(mark) = right.get(id) {
            covered.insert((question.class.clone(), *mark));
        }
        let cited = citations(body);
        if stage == "screen" && !cited.is_empty() {
            fail(format!("{id}: a closed-book answer cites lines"));
        }
        for (path, start, end) in cited {
            let file = trees
                .get(&question.repository)
                .and_then(|t| t.files.get(&path));
            if !file.is_some_and(|f| start >= 1 && start <= end && end <= lines(f).len()) {
                fail(format!("{id}: {path}:{start}-{end} does not resolve"));
            }
        }
    }
    for class in GRADED {
        for mark in [true, false] {
            if !covered.contains(&(class.to_string(), mark)) {
                let word = if mark { "right" } else { "wrong" };
                fail(format!("no {word} answer to a {class} question"));
            }
        }
    }
    errors
}

/// Check both stages, if the corpus has planted answers at all.
pub(super) fn check(
    root: &Path,
    documents: &[(PathBuf, Value)],
    trees: &BTreeMap<String, Tree>,
) -> Vec<String> {
    let folder = root.join("corpus/planted");
    if !folder.exists() {
        return Vec::new();
    }
    let mut questions = BTreeMap::new();
    let mut canaries: BTreeSet<String> = BTreeSet::new();
    for (_, document) in documents {
        canaries.insert(text(document, "canary").to_string());
        for question in document["questions"].as_array().into_iter().flatten() {
            let value = Question {
                repository: text(document, "corpus").to_string(),
                class: text(question, "class").to_string(),
                set: text(question, "set").to_string(),
            };
            questions.insert(text(question, "id").to_string(), value);
        }
    }
    let mut errors = Vec::new();
    for stage in STAGES {
        let mut read = |kind: &str| {
            let name = format!("{stage}.{kind}.json");
            let document = read_json(&folder.join(&name));
            if let Ok(document) = &document {
                let canary = text(document, "canary");
                if !canary.starts_with(CANARY_PREFIX) || !canaries.insert(canary.to_string()) {
                    errors.push(format!("{name}: canary is missing or reused"));
                }
            }
            document
        };
        match (read("answers"), read("marks")) {
            (Ok(answers), Ok(marks)) => {
                errors.extend(check_stage(stage, &answers, &marks, &questions, trees));
            }
            (answers, marks) => errors.extend([answers.err(), marks.err()].into_iter().flatten()),
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Twenty questions about a file holding two similarly named symbols.
    fn fixture() -> (
        BTreeMap<String, Question>,
        BTreeMap<String, Tree>,
        Value,
        Value,
    ) {
        let source = b"def parse(s):\n    return s\n\ndef parse_config(s):\n    return s\n";
        let tree = Tree {
            files: BTreeMap::from([("lib.py".to_string(), source.to_vec())]),
            excluded: BTreeMap::new(),
        };
        let mut questions = BTreeMap::new();
        let (mut answers, mut marks) = (Vec::new(), Vec::new());
        for n in 0..PER_STAGE {
            let question = Question {
                repository: "demo".into(),
                class: GRADED[n % 3].into(),
                set: "study".into(),
            };
            questions.insert(format!("demo-{n}"), question);
            answers.push(
                json!({"id": format!("p{n}"), "question": format!("demo-{n}"),
                                "answer": "`parse`, not parse_config."}),
            );
            marks.push(json!({"id": format!("p{n}"), "right": n < 10, "reason": "checked"}));
        }
        (
            questions,
            BTreeMap::from([("demo".to_string(), tree)]),
            json!({"schema_version": 1, "stage": "pilot", "answers": answers}),
            json!({"schema_version": 1, "stage": "pilot", "marks": marks}),
        )
    }

    #[test]
    fn exp_cov_001_a_balanced_planted_set_passes() {
        let (questions, trees, answers, marks) = fixture();
        let errors = check_stage("pilot", &answers, &marks, &questions, &trees);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn exp_cov_001_a_broken_planted_set_is_rejected() {
        let (questions, trees, mut answers, mut marks) = fixture();
        answers["answers"][0]["question"] = json!("demo-1");
        answers["answers"][2]["answer"] = json!("see lib.py:4-99");
        answers["answers"][3]["answer"] = json!("This planted one.");
        marks["marks"][0]["right"] = json!(false);
        marks["marks"][1]["reason"] = json!("");
        let errors = check_stage("pilot", &answers, &marks, &questions, &trees).join("\n");
        for expected in [
            "demo-1 is answered twice",
            "lib.py:4-99 does not resolve",
            "says what it is",
            "half the answers must be right",
            "has no reason",
        ] {
            assert!(errors.contains(expected), "{expected}: {errors}");
        }
    }

    #[test]
    fn exp_cov_001_citations_are_found_as_the_protocol_matches_them() {
        let found = citations("(`./src/a.rs:3-5`), b.py:7. c::d at 10:30, `b.py` lines 4 to 5");
        assert_eq!(
            found,
            vec![("src/a.rs".into(), 3, 5), ("b.py".into(), 7, 7)]
        );
    }
}
