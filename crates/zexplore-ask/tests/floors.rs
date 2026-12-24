//! The engine's answers on the labelled fixtures, against the floors in
//! `corpus/fixtures/floors.json`.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// What the engine does not reach yet, and the ticket that changes that: labels that it does not
/// find, and answers that it should call `complete`. The engine changes and not the label or the
/// floor, so this list only gets shorter. It is empty before the engine is frozen for the accuracy
/// sample. A wrong reference or a false `complete` never goes on it.
const KNOWN_FAILURES: [(&str, &str); 6] = [
    ("python-bindings-and-mentions: e5", "ZEXP-109"),
    ("typescript-access-forms: e12", "ZEXP-102"),
    ("typescript-members: references-member", "ZEXP-116"),
    (
        "typescript-similar-names: references-line-parser",
        "ZEXP-116",
    ),
    ("typescript-star-exports: references-legacy", "ZEXP-116"),
    ("typescript-star-exports: references-unused", "ZEXP-116"),
];

/// Answers that should be `complete` and are not, while enough others are to meet the floor. One
/// that becomes `complete` is taken off here too. The floor limits how many can be here.
const LET_THROUGH: [&str; 1] = [
    // `getattr(legacy, f"parse_{kind}")` keeps it open, though `legacy` does not hold the function.
    "python-similar-names: references-line-parser",
];

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(path: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn strings(list: &Value) -> impl Iterator<Item = String> + '_ {
    let list = list.as_array().unwrap().iter();
    list.map(|text| text.as_str().unwrap().to_string())
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

#[test]
fn exp_acc_005_no_fixture_no_query_and_no_floor_is_left_out() {
    let fixtures = fixtures();
    let floors = read(fixtures.join("floors.json"));
    let folders = fs::read_dir(&fixtures).unwrap().map(|entry| entry.unwrap());
    let folders = folders.filter(|entry| entry.file_type().unwrap().is_dir());
    let folders: BTreeSet<String> = folders
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    let floored = floors["fixtures"].as_object().unwrap();
    assert_eq!(folders, floored.keys().cloned().collect());

    // Both questions about each name that is not a module's, and each labelled one.
    let mut expected = BTreeSet::new();
    for fixture in &folders {
        let labels = read(fixtures.join(fixture).join("labels.json"));
        let symbols = labels["symbols"].as_array().unwrap();
        let mut add = |operation: &Value, name: &Value, path: &Value| {
            expected.insert([&json!(fixture), operation, name, path].map(Value::to_string));
        };
        for symbol in symbols.iter().filter(|s| s["kind"] != "module") {
            for operation in ["definitions", "references"] {
                add(&json!(operation), &symbol["name"], &Value::Null);
            }
        }
        for query in labels["queries"].as_array().unwrap() {
            let operation = &query["operation"];
            // The other operations have no floors yet.
            if operation != "definitions" && operation != "references" {
                continue;
            }
            match symbols.iter().find(|s| s["id"] == query["subject"]) {
                Some(subject) => add(operation, &subject["name"], &subject["file"]),
                None => add(operation, &query["name"], &Value::Null),
            }
        }
    }
    let questions = zexplore_eval::score::questions(&fixtures).unwrap();
    let asked = questions.iter().map(|question| {
        let (request, target) = (&question["request"], &question["request"]["target"]);
        let parts = [&request["operation"], &target["name"], &target["path"]];
        let [operation, name, path] = parts.map(Value::to_string);
        [question["fixture"].to_string(), operation, name, path]
    });
    assert_eq!(asked.collect::<BTreeSet<_>>(), expected);
    assert_eq!(questions.len(), expected.len());

    for (language, floor) in floors["complete_answers"].as_object().unwrap() {
        let nine_in_ten = (strings(&floor["of"]).count() * 9).div_ceil(10);
        assert_eq!(floor["at_least"], nine_in_ten, "{language}");
    }
    assert_eq!(
        floors["at_most"],
        json!({"wrong": 0, "overclaimed": 0, "false_completeness": 0})
    );
}

#[test]
fn exp_acc_005_the_engine_meets_the_floors_on_the_fixtures() {
    let fixtures = fixtures();
    let floors = read(fixtures.join("floors.json"));
    let questions = zexplore_eval::score::questions(&fixtures).unwrap();
    let folder = std::env::temp_dir().join(format!("zx-ask-floors-{}", std::process::id()));
    let folder = Folder(folder);
    let [work, out] = ["work", "out"].map(|name| folder.0.join(name));
    // An earlier process with this number may have left one.
    let _ = fs::remove_dir_all(&folder.0);
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&out).unwrap();
    let text: String = questions.iter().map(|q| format!("{q}\n")).collect();
    zexplore_ask::answers(&text, &fixtures, &work, &out).unwrap();
    let results = fs::read_to_string(out.join("results.jsonl")).unwrap();
    let report = zexplore_eval::score::score(&fixtures, &results).unwrap();
    let report = serde_json::to_value(report).unwrap();

    for never in ["wrong", "overclaimed", "false_completeness", "unanswered"] {
        assert_eq!(report[never], json!([]), "{never}");
    }
    let languages = report["languages"].as_object().unwrap();
    let declared = floors["languages"].as_object().unwrap();
    assert!(languages.keys().eq(declared.keys()));
    let mut may_be_missed = BTreeSet::new();
    let mut failed = BTreeSet::new();
    for (language, floor) in declared {
        may_be_missed.extend(strings(&floor["definitions"]["may_be_missed"]));
        may_be_missed.extend(strings(&floor["references"]["may_be_missed"]));
        let complete = &languages[language]["complete_claims"];
        println!("{language}: complete {}", complete["listed"]);
        failed.extend(strings(&complete["not_complete"]));
    }
    let not_found = report["not_found"].as_object().unwrap().keys().cloned();
    failed.extend(not_found.filter(|id| !may_be_missed.contains(id)));

    // Only an answer that the floor lists can be let through, and never a missed label.
    let known: BTreeMap<&str, &str> = KNOWN_FAILURES.into();
    let let_through: BTreeSet<&str> = LET_THROUGH.into();
    let both = known.keys().chain(&let_through).collect::<BTreeSet<_>>();
    assert_eq!(both.len(), KNOWN_FAILURES.len() + LET_THROUGH.len());
    let complete_answers = floors["complete_answers"].as_object().unwrap();
    let listed = complete_answers.values().flat_map(|f| strings(&f["of"]));
    let listed: BTreeSet<String> = listed.collect();
    for id in &let_through {
        assert!(listed.contains(*id), "{id} can't be let through");
    }
    for id in &failed {
        assert!(
            known.contains_key(id.as_str()) || let_through.contains(id.as_str()),
            "{id} fails now: {report:#}"
        );
    }
    for id in both {
        assert!(
            failed.contains(*id),
            "{id} is right now, so take it off the list"
        );
    }
    // With the known failures repaired, every floor is met.
    for (language, floor) in complete_answers {
        let listed = strings(&floor["of"]);
        let left = listed.filter(|id| !let_through.contains(id.as_str()));
        let enough = floor["at_least"].as_u64().unwrap() as usize;
        assert!(left.count() >= enough, "{language}: too many let through");
    }
    let failing = known.iter().map(|(id, ticket)| {
        assert!(ticket.starts_with("ZEXP-"), "{id} needs a ticket");
        let fixture = id.split(": ").next().unwrap();
        let manifest = read(fixtures.join(fixture).join("manifest.json"));
        strings(&manifest["languages"]).next().unwrap()
    });
    let failing: BTreeSet<String> = failing.collect();
    for (language, scored) in languages {
        if !failing.contains(language) {
            assert_eq!(scored["passed"], true, "{language}: {report:#}");
        }
    }
}
