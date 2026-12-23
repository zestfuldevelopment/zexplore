//! EXP-ACC-005: the declared accuracy floors follow from the labels.
//!
//! This scores nothing. It fails when a label, a fixture or the floors change
//! without a new recorded version of `corpus/fixtures/floors.json`.

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

use zexplore_eval::digest;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn list<'a>(value: &'a Value, field: &str) -> &'a Vec<Value> {
    value[field].as_array().unwrap()
}

/// Every fixture's manifest and labels, by name.
fn labelled() -> Vec<(String, Value, Value)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(fixtures()).unwrap() {
        let dir = entry.unwrap().path();
        if dir.is_dir() {
            let name = dir.file_name().unwrap().to_str().unwrap().to_string();
            let manifest = read(&dir.join("manifest.json"));
            found.push((name, manifest, read(&dir.join("labels.json"))));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Counts `facts` (each an id and what it requires) the way the floors do.
fn counts<'a>(name: &str, facts: impl Iterator<Item = &'a Value>, into: &mut Value) {
    for fact in facts {
        add(&mut into["labelled"], 1);
        if fact["requires"] == "syntax" {
            add(&mut into["required"], 1);
        } else {
            let id = format!("{name}: {}", fact["id"].as_str().unwrap());
            into["may_be_missed"]
                .as_array_mut()
                .unwrap()
                .push(json!(id));
        }
    }
}

fn add(count: &mut Value, n: usize) {
    *count = json!(count.as_u64().unwrap() + n as u64);
}

/// The floors by language, counted again from the labels.
fn derived(labelled: &[(String, Value, Value)]) -> Value {
    let mut languages = Map::new();
    for (name, manifest, labels) in labelled {
        let [language] = list(manifest, "languages").as_slice() else {
            panic!("{name}: floors need one language per fixture");
        };
        let floor = languages
            .entry(language.as_str().unwrap())
            .or_insert_with(|| {
                json!({
                    "definitions": {"labelled": 0, "required": 0, "may_be_missed": [], "modules_left_out": 0},
                    "references": {"labelled": 0, "required": 0, "may_be_missed": [], "dispatch": 0},
                    "queries": {"complete": 0, "partial": 0},
                })
            });
        let (modules, definitions): (Vec<_>, Vec<_>) = list(labels, "symbols")
            .iter()
            .partition(|s| s["kind"] == "module");
        add(&mut floor["definitions"]["modules_left_out"], modules.len());
        counts(name, definitions.into_iter(), &mut floor["definitions"]);

        let modules: Vec<_> = modules.iter().map(|m| &m["id"]).collect();
        let references: Vec<_> = list(labels, "edges")
            .iter()
            .filter(|e| e["kind"] != "overrides" && e["to"].is_string())
            .filter(|e| !modules.contains(&&e["to"]))
            .collect();
        let dispatch = references.iter().filter(|e| e["resolution"] == "dispatch");
        add(&mut floor["references"]["dispatch"], dispatch.count());
        counts(name, references.into_iter(), &mut floor["references"]);

        for query in list(labels, "queries") {
            if query["operation"] == "definitions" || query["operation"] == "references" {
                let completeness = query["expected"]["completeness"].as_str().unwrap();
                add(&mut floor["queries"][completeness], 1);
            }
        }
    }
    Value::Object(languages)
}

#[test]
fn exp_acc_005_the_floors_follow_from_the_labels() {
    let floors = read(&fixtures().join("floors.json"));
    let labelled = labelled();
    assert_eq!(floors["languages"], derived(&labelled));

    let digests: Map<_, _> = labelled
        .iter()
        .map(|(name, ..)| {
            let of = |file| digest::sha256_file(&fixtures().join(name).join(file)).unwrap();
            let digests = json!({
                "manifest_sha256": of("manifest.json"),
                "labels_sha256": of("labels.json"),
            });
            (name.clone(), digests)
        })
        .collect();
    assert_eq!(floors["fixtures"], Value::Object(digests));
}

#[test]
fn exp_acc_005_the_floors_are_the_recorded_ones() {
    let recorded = std::fs::read_to_string(fixtures().join("floors.sha256")).unwrap();
    let actual = digest::sha256_file(&fixtures().join("floors.json")).unwrap();
    assert_eq!(recorded, format!("{actual}  floors.json\n"));
    let floors = read(&fixtures().join("floors.json"));
    let none = json!({"wrong": 0, "overclaimed": 0, "false_completeness": 0});
    assert_eq!(floors["at_most"], none);
}

/// A label that is relaxed to excuse a miss changes the floors.
#[test]
fn exp_acc_005_a_relaxed_label_is_noticed() {
    let floors = read(&fixtures().join("floors.json"));
    let mut labelled = labelled();
    let (_, _, labels) = labelled
        .iter_mut()
        .find(|(name, ..)| name == "rust-similar-names")
        .unwrap();
    let edge = labels["edges"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["requires"] == "syntax" && e["kind"] == "calls" && e["to"].is_string())
        .unwrap();
    edge["requires"] = json!("types");
    assert_ne!(floors["languages"], derived(&labelled));
}
