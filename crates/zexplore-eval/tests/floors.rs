//! EXP-ACC-005: the declared accuracy floors follow from the labels.
//!
//! This scores nothing. It fails when a label, a fixture or the floors change
//! without a new recorded version of `corpus/fixtures/floors.json`.

use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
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

/// EXP-ACC-003, EXP-ACC-005. Count sites once across the whole graph. Count
/// distinct results per query, including those reached only through candidates.
/// The corpus reader checks the answers themselves against the labelled edges.
#[test]
fn exp_acc_005_call_floors_cover_every_fixture() {
    let floors = read(&fixtures().join("floors.json"));
    assert_eq!(floors["version"], 12);
    let labelled = labelled();
    for operation in ["callers", "callees"] {
        check_call_floors(&floors, &labelled, operation);
    }
}

fn check_call_floors(floors: &Value, labelled: &[(String, Value, Value)], operation: &str) {
    let languages = floors[operation]["languages"].as_object().unwrap();
    assert!(
        languages
            .keys()
            .eq(floors["languages"].as_object().unwrap().keys())
    );
    for (language, floor) in languages {
        let mut sites = json!({
            "labelled": 0, "required": 0, "may_be_missed": [],
            "dispatch": 0, "unresolvable": 0
        });
        let mut queries = json!({"complete": 0, "partial": 0, "certain": 0, "possible": 0});
        let mut complete = Vec::new();
        for (name, manifest, labels) in labelled {
            if manifest["languages"][0] != *language {
                continue;
            }
            let calls = list(labels, "edges")
                .iter()
                .filter(|e| e["kind"] == "calls");
            for edge in calls {
                match edge["resolution"].as_str().unwrap() {
                    "external" => continue,
                    "unresolvable" => {
                        add(&mut sites["unresolvable"], 1);
                        continue;
                    }
                    "dispatch" => add(&mut sites["dispatch"], 1),
                    "exact" => {}
                    other => panic!("{name}: unexpected resolution {other}"),
                }
                counts(name, std::iter::once(edge), &mut sites);
            }
            let questions: Vec<_> = list(labels, "queries")
                .iter()
                .filter(|q| q["operation"] == operation)
                .collect();
            assert!(questions.iter().any(|q| q["depth"] == 1), "{name}");
            if name.ends_with("-similar-names") {
                let current = format!("{operation}-current");
                let subject = &questions.iter().find(|q| q["id"] == current).unwrap()["subject"];
                let depths: BTreeSet<_> = questions
                    .iter()
                    .filter(|q| q["subject"] == *subject)
                    .map(|q| q["depth"].as_u64().unwrap())
                    .collect();
                assert!(depths.is_superset(&[1, 2, 3].into()), "{name}");
            }
            for query in questions {
                let expected = &query["expected"];
                let status = expected["completeness"].as_str().unwrap();
                add(&mut queries[status], 1);
                if status == "complete" {
                    complete.push(format!("{name}: {}", query["id"].as_str().unwrap()));
                }
                for hit in list(expected, "results") {
                    add(&mut queries[hit["certainty"].as_str().unwrap()], 1);
                }
            }
        }
        assert_eq!(floor["sites"], sites, "{language}");
        assert_eq!(floor["queries"], queries, "{language}");
        check_complete_answers(language, floor, complete);
    }
}

fn check_complete_answers(language: &str, floor: &Value, mut complete: Vec<String>) {
    // EXP-COV-003. Each complete label belongs to exactly one list. Keep
    // duplicates visible, including an exception also counted as required.
    let coverage = &floor["complete_answers"];
    let of = list(coverage, "of");
    let mut listed: Vec<_> = of.iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    for (id, reason) in coverage["may_be_partial"].as_object().unwrap() {
        assert!(!reason.as_str().unwrap().trim().is_empty(), "{id}");
        listed.push(id.clone());
    }
    listed.sort();
    complete.sort();
    assert_eq!(listed, complete, "{language}");
    assert_eq!(
        coverage["at_least"],
        (of.len() * 9).div_ceil(10),
        "{language}"
    );
}

/// EXP-ACC-007, EXP-COV-003. A possible route can include certain steps.
/// Count verified absence separately from an unanswered question.
#[test]
fn exp_acc_007_path_floors_count_whole_routes_and_individual_steps() {
    let floors = read(&fixtures().join("floors.json"));
    let labelled = labelled();
    let languages = floors["path"]["languages"].as_object().unwrap();
    assert!(
        languages
            .keys()
            .eq(floors["languages"].as_object().unwrap().keys())
    );
    for (language, floor) in languages {
        let mut queries = json!({"complete":0,"partial":0,"certain":0,"possible":0,"verified_empty":0,"unknown":0});
        let mut steps = json!({"certain":0,"possible":0});
        let mut complete = Vec::new();
        for (name, manifest, labels) in &labelled {
            if manifest["languages"][0] != *language {
                continue;
            }
            for query in list(labels, "queries")
                .iter()
                .filter(|q| q["operation"] == "path")
            {
                let expected = &query["expected"];
                let status = expected["completeness"].as_str().unwrap();
                add(&mut queries[status], 1);
                if status == "complete" {
                    complete.push(format!("{name}: {}", query["id"].as_str().unwrap()));
                }
                let hits = list(expected, "results");
                for step in hits {
                    add(&mut steps[step["certainty"].as_str().unwrap()], 1);
                }
                let route = match hits.as_slice() {
                    [] if status == "complete" => "verified_empty",
                    [] => "unknown",
                    _ if hits.iter().any(|s| s["certainty"] == "possible") => "possible",
                    _ => "certain",
                };
                add(&mut queries[route], 1);
            }
        }
        assert_eq!(floor["queries"], queries, "{language}");
        assert_eq!(floor["steps"], steps, "{language}");
        check_complete_answers(language, floor, complete);
    }
}

/// EXP-ACC-003. Every call site has a direct question about its owner, including
/// external and open calls. Reverse a callers result at the same requested limit,
/// since a longer path can change certainty. The blockers can differ by direction.
#[test]
fn exp_acc_003_every_labelled_caller_has_the_reverse_question() {
    for (name, _, labels) in labelled() {
        let queries = list(&labels, "queries");
        let mut callees = std::collections::BTreeMap::new();
        for q in queries.iter().filter(|q| q["operation"] == "callees") {
            let key = (q["subject"].as_str().unwrap(), q["depth"].as_u64().unwrap());
            assert!(callees.insert(key, q).is_none(), "{name} duplicate {key:?}");
        }
        for edge in list(&labels, "edges")
            .iter()
            .filter(|e| e["kind"] == "calls")
        {
            let owner = edge["from"].as_str().unwrap();
            assert!(callees.contains_key(&(owner, 1)), "{name} {owner}");
        }
        for q in queries.iter().filter(|q| q["operation"] == "callers") {
            let limit = q["depth"].as_u64().unwrap();
            for hit in list(&q["expected"], "results") {
                let caller = hit["symbol"].as_str().unwrap();
                let reverse = callees
                    .get(&(caller, limit))
                    .unwrap_or_else(|| panic!("{name} needs callees of {caller} at depth {limit}"));
                let mut expected = hit.clone();
                expected["symbol"] = q["subject"].clone();
                assert!(
                    list(&reverse["expected"], "results").contains(&expected),
                    "{name} {caller} at depth {limit} should reach {expected}"
                );
            }
        }
    }
}

/// EXP-ACC-004, EXP-COV-003. A suggestion has a reason instead of call
/// certainty. Keep unknown and verified empty answers separate.
#[test]
fn exp_acc_004_floors_count_every_relationship_and_suggestion() {
    let floors = read(&fixtures().join("floors.json"));
    let labelled = labelled();
    for operation in ["dependencies", "impact", "tests"] {
        let languages = floors[operation]["languages"].as_object().unwrap();
        assert!(
            languages
                .keys()
                .eq(floors["languages"].as_object().unwrap().keys())
        );
        for (language, floor) in languages {
            let mut counts = json!({"complete":0, "partial":0, "certain":0, "possible":0,
                "suggestions":0, "unknown":0, "verified_empty":0});
            let mut complete = Vec::new();
            for (name, manifest, labels) in &labelled {
                if manifest["languages"][0] != *language {
                    continue;
                }
                for query in list(labels, "queries")
                    .iter()
                    .filter(|q| q["operation"] == operation)
                {
                    let answer = &query["expected"];
                    let status = answer["completeness"].as_str().unwrap();
                    add(&mut counts[status], 1);
                    if status == "complete" {
                        complete.push(format!("{name}: {}", query["id"].as_str().unwrap()));
                    }
                    let hits = list(answer, "results");
                    if hits.is_empty() {
                        let field = if status == "complete" {
                            "verified_empty"
                        } else {
                            "unknown"
                        };
                        add(&mut counts[field], 1);
                    }
                    for hit in hits {
                        if hit["suggestion"].is_string() {
                            assert_eq!(operation, "tests");
                            assert!(hit["certainty"].is_null());
                            add(&mut counts["suggestions"], 1);
                        } else {
                            add(&mut counts[hit["certainty"].as_str().unwrap()], 1);
                        }
                    }
                }
            }
            assert_eq!(floor["queries"], counts, "{operation} {language}");
            check_complete_answers(language, floor, complete);
        }
    }
}
