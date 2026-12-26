//! EXP-ACC-005, EXP-ACC-006 and EXP-COV-003: the scorer for definitions and references.
//!
//! No engine runs here. The first test grades an example that was counted by hand. The others
//! build perfect answers from the labels of the real fixtures, change one thing, and check that
//! the score notices.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use zexplore_eval::digest;
use zexplore_eval::host::TempDir;
use zexplore_eval::score::{questions, score};

const CONFIRMED: &str = "compiler_confirmed";
const SYNTACTIC: &str = "syntactic";
const INFERRED: &str = "inferred";

// Answers in the form that zexplore returns.

type At<'a> = (&'a str, u64, u64);

fn evidence(class: &str) -> Value {
    json!({"class": class, "producer": {"name": "by hand", "version": "0"}})
}

fn symbol((path, line, column): At, kind: &str, class: &str) -> Value {
    json!({
        "qualified_name": "not read", "kind": kind, "language": "python",
        "name_at": {"line": line, "column": column},
        "citation": {"path": path, "lines": {"first": line, "last": line}},
        "evidence": evidence(class),
    })
}

fn site((path, line, column): At, kind: &str, to: usize, class: &str) -> Value {
    json!({
        "kind": kind, "from": "", "to": to, "at": {"line": line, "column": column},
        "citation": {"path": path, "lines": {"first": line, "last": line}},
        "evidence": evidence(class),
    })
}

fn unresolved(sites: &[At], total: u64) -> Value {
    let at = |(path, line, column): &At| {
        json!({"citation": {"path": path, "lines": {"first": line, "last": line}},
            "at": {"line": line, "column": column}})
    };
    let sites: Vec<_> = sites.iter().map(at).collect();
    json!({"code": "unresolved_sites", "sites": sites, "total": total})
}

/// A result without reasons is complete.
fn result(answer: Value, reasons: Vec<Value>) -> Value {
    let complete = reasons.is_empty();
    json!({
        "request_id": "r", "status": if complete { "complete" } else { "partial" },
        "answer": answer, "completeness": {"complete": complete, "reasons": reasons},
        "usage": {"bytes_read": null, "wall_ms": 1},
    })
}

fn definitions(symbols: Vec<Value>, reasons: Vec<Value>) -> Value {
    result(
        json!({"operation": "definitions", "symbols": symbols}),
        reasons,
    )
}

fn references(subjects: Vec<Value>, sites: Vec<Value>, reasons: Vec<Value>) -> Value {
    result(
        json!({"operation": "references", "subjects": subjects, "sites": sites}),
        reasons,
    )
}

fn text(lines: &[Value]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn graded(fixtures: &Path, lines: &[Value]) -> Value {
    serde_json::to_value(score(fixtures, &text(lines)).unwrap()).unwrap()
}

fn refused(fixtures: &Path, lines: &[Value]) -> String {
    match score(fixtures, &text(lines)) {
        Ok(_) => panic!("the results were graded"),
        Err(e) => e,
    }
}

// An example counted by hand, with two similarly named functions.

const LIB: &str = "def load(name):\n    return name\n\n\ndef load_all():\n    return load(\"a\")\n";
const APP: &str = "from lib import load, load_all as every\n\n\ndef run(step):\n    load(\"b\")\n    every()\n    step()\n";

fn write(path: &Path, value: &Value) -> String {
    let bytes = serde_json::to_vec_pretty(value).unwrap();
    std::fs::write(path, &bytes).unwrap();
    digest::sha256(&bytes)
}

fn example(labelling: &str) -> TempDir {
    let temp = TempDir::new().unwrap();
    let dir = temp.path().join("tiny");
    std::fs::create_dir_all(dir.join("files")).unwrap();
    std::fs::write(dir.join("files/lib.py"), LIB).unwrap();
    std::fs::write(dir.join("files/app.py"), APP).unwrap();
    let (app, lib) = (
        digest::sha256(APP.as_bytes()),
        digest::sha256(LIB.as_bytes()),
    );
    let tree = digest::sha256(format!("{app}  app.py\n{lib}  lib.py\n").as_bytes());
    let file = |path: &str, text: &str| {
        json!({"path": path, "bytes": text.len(), "sha256": digest::sha256(text.as_bytes()),
            "line_endings": "lf", "language": "python", "role": "source"})
    };
    let manifest = json!({
        "schema_version": 1, "id": "tiny", "description": "d", "requirements": ["EXP-ACC-005"],
        "languages": ["python"], "source": {"type": "embedded", "root": "files"},
        "file_count": 2, "tree_sha256": tree, "files": [file("app.py", APP), file("lib.py", LIB)],
        "excluded": [],
        "filesystem": {"requires_case_sensitive": false, "requires_unicode_preserving": false,
            "requires_symlinks": false, "longest_path_bytes": 6},
    });
    let symbol = |id: &str, name: &str, kind: &str, line: u32, column: u32, last: u32| {
        let file = id.split('#').next().unwrap();
        json!({"id": id, "name": name, "kind": kind, "language": "python", "file": file,
            "line": line, "column": column, "extent": [line, last], "container": null,
            "requires": "syntax"})
    };
    let edge = |id: &str, kind: &str, from: &str, at: At, text: &str, to: &str, requires: &str| {
        json!({"id": id, "kind": kind, "from": from,
            "site": {"file": at.0, "line": at.1, "column": at.2, "text": text},
            "resolution": "exact", "to": to, "requires": requires})
    };
    let (load, load_all, run) = ("lib.py#load", "lib.py#load_all", "app.py#run");
    let mut renamed = edge(
        "e3",
        "imports",
        "app.py#",
        ("app.py", 1, 23),
        "load_all",
        load_all,
        "syntax",
    );
    renamed["alias"] = json!("every");
    let edges = [
        edge(
            "e1",
            "calls",
            load_all,
            ("lib.py", 6, 12),
            "load",
            load,
            "syntax",
        ),
        edge(
            "e2",
            "imports",
            "app.py#",
            ("app.py", 1, 17),
            "load",
            load,
            "syntax",
        ),
        renamed,
        edge("e4", "calls", run, ("app.py", 5, 5), "load", load, "syntax"),
        // Syntax settles this one. It is labelled `types` here so that one fact may be missed.
        edge(
            "e5",
            "calls",
            run,
            ("app.py", 6, 5),
            "every",
            load_all,
            "types",
        ),
        json!({"id": "e6", "kind": "calls", "from": run,
            "site": {"file": "app.py", "line": 7, "column": 5, "text": "step"},
            "resolution": "unresolvable", "to": null, "requires": "runtime",
            "candidates": [load], "candidates_complete": true, "reason": "function_value"}),
    ];
    let edge_hits = |ids: &[&str]| ids.iter().map(|id| json!({"edge": id})).collect::<Vec<_>>();
    let labels = json!({
        "schema_version": 1, "corpus": "tiny", "tree_sha256": tree, "labelling": labelling,
        "derivation": {"method": "source_reading", "author": "test", "date": "2026-12-23"},
        "symbols": [
            symbol("app.py#", "app", "module", 1, 1, 7),
            symbol("lib.py#", "lib", "module", 1, 1, 6),
            symbol(load, "load", "function", 1, 5, 2),
            symbol(load_all, "load_all", "function", 5, 5, 6),
            symbol(run, "run", "function", 4, 5, 7),
        ],
        "edges": edges, "text_matches": [],
        "queries": [
            {"id": "define-load", "operation": "definitions", "name": "load",
                "expected": {"completeness": "complete", "results": [{"symbol": load}],
                    "blockers": []}},
            {"id": "references-load", "operation": "references", "subject": load,
                "expected": {"completeness": "partial", "results": edge_hits(&["e2", "e4", "e1"]),
                    "blockers": ["e6"]}},
            {"id": "references-load-all", "operation": "references", "subject": load_all,
                "expected": {"completeness": "complete", "results": edge_hits(&["e3", "e5"]),
                    "blockers": []}},
        ],
    });
    let manifest_sha256 = write(&dir.join("manifest.json"), &manifest);
    let labels_sha256 = write(&dir.join("labels.json"), &labels);
    let floors = json!({
        "schema_version": 1, "version": 7,
        "at_most": {"wrong": 0, "overclaimed": 0, "false_completeness": 0},
        "languages": {"python": {
            "definitions": {"labelled": 3, "required": 3, "may_be_missed": [],
                "modules_left_out": 2},
            "references": {"labelled": 5, "required": 4, "may_be_missed": ["tiny: e5"],
                "dispatch": 0},
            "queries": {"complete": 2, "partial": 1},
        }},
        "complete_answers": {"python": {"at_least": 1, "of": ["tiny: define-load"],
            "may_be_partial": {"tiny: references-load-all": "e5 needs types"}}},
        "fixtures": {"tiny": {
            "manifest_sha256": manifest_sha256, "labels_sha256": labels_sha256,
        }},
    });
    let sha256 = write(&temp.path().join("floors.json"), &floors);
    let recorded = format!("{sha256}  floors.json\n");
    std::fs::write(temp.path().join("floors.sha256"), recorded).unwrap();
    temp
}

/// Changes the labels and floors of the example, and records them again.
fn relabelled(change: impl Fn(&mut Value, &mut Value)) -> TempDir {
    let fixtures = example("exhaustive");
    let read = |path: &Path| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let path = fixtures.path().join("tiny/labels.json");
    let (mut labels, mut floors) = (read(&path), read(&fixtures.path().join("floors.json")));
    change(&mut labels, &mut floors);
    floors["fixtures"]["tiny"]["labels_sha256"] = json!(write(&path, &labels));
    let sha256 = write(&fixtures.path().join("floors.json"), &floors);
    let recorded = format!("{sha256}  floors.json\n");
    std::fs::write(fixtures.path().join("floors.sha256"), recorded).unwrap();
    fixtures
}

fn asked(operation: &str, target: Value, result: Value) -> Value {
    json!({"fixture": "tiny", "result": result,
        "request": {"version": 1, "operation": operation, "target": target}})
}

/// Eight answers with one fault of nearly every kind.
fn faulty() -> Vec<Value> {
    let load = || symbol(("lib.py", 1, 5), "function", SYNTACTIC);
    let load_all = |class| symbol(("lib.py", 5, 5), "function", class);
    let run = || symbol(("app.py", 4, 5), "function", SYNTACTIC);
    let stale = || json!({"code": "stale_files", "paths": [], "list_complete": true});
    let (e1, e2) = (("lib.py", 6, 12), ("app.py", 1, 17));
    let (e3, e3_alias) = (("app.py", 1, 23), ("app.py", 1, 35));
    let (e4, e5, e6) = (("app.py", 5, 5), ("app.py", 6, 5), ("app.py", 7, 5));
    vec![
        // The similar name is wrong here, although it is a definition. The claim to be complete
        // is right, because nothing is missing.
        asked(
            "definitions",
            json!({"name": "load"}),
            definitions(vec![load(), load_all(SYNTACTIC)], vec![]),
        ),
        // e1 is missing without a word, and e4 is disclosed. Wrong: the renamed import, and e6,
        // which has the subject only as a candidate.
        asked(
            "references",
            json!({"name": "load"}),
            references(
                vec![load()],
                vec![
                    site(e2, "imports", 0, SYNTACTIC),
                    site(e3_alias, "imports", 0, SYNTACTIC),
                    site(e6, "calls", 0, INFERRED),
                ],
                vec![unresolved(&[e4], 1)],
            ),
        ),
        asked(
            "definitions",
            json!({"name": "load_all"}),
            definitions(vec![load_all(INFERRED)], vec![stale()]),
        ),
        // e5 needs types, so `syntactic` is too strong. The alias token is ignored.
        asked(
            "references",
            json!({"name": "load_all"}),
            references(
                vec![load_all(INFERRED)],
                vec![
                    site(e3, "imports", 0, SYNTACTIC),
                    site(e3_alias, "imports", 0, SYNTACTIC),
                    site(e5, "calls", 0, SYNTACTIC),
                ],
                vec![stale()],
            ),
        ),
        asked(
            "definitions",
            json!({"name": "run"}),
            definitions(vec![run()], vec![]),
        ),
        asked(
            "references",
            json!({"name": "run"}),
            references(vec![run()], vec![], vec![]),
        ),
        asked(
            "references",
            json!({"name": "load", "path": "lib.py"}),
            references(
                vec![load()],
                vec![
                    site(e2, "imports", 0, SYNTACTIC),
                    site(e4, "calls", 0, SYNTACTIC),
                    site(e1, "calls", 0, SYNTACTIC),
                ],
                vec![unresolved(&[e6], 1)],
            ),
        ),
        // False completeness: e5 is missing.
        asked(
            "references",
            json!({"name": "load_all", "path": "lib.py"}),
            references(
                vec![load_all(INFERRED)],
                vec![site(e3, "imports", 0, SYNTACTIC)],
                vec![],
            ),
        ),
    ]
}

#[test]
fn exp_acc_005_the_score_matches_a_count_by_hand() {
    let fixtures = example("exhaustive");
    let report = graded(fixtures.path(), &faulty());
    let claims = |right: u32, overclaimed: u32, wrong: u32, precision: f64| json!({"right": right, "overclaimed": overclaimed, "wrong": wrong, "precision": precision});
    let python = &report["languages"]["python"];

    assert_eq!(
        python["definitions"],
        json!({
            "labelled": 3, "required": {"count": 2, "of": 3}, "recall": 0.667,
            "grades": {"found": 2, "inferred": 1},
            "claims": claims(3, 0, 1, 0.75),
            "claims_by_evidence": {
                "syntactic": claims(2, 0, 1, 0.667),
                "inferred": claims(1, 0, 0, 1.0),
            },
        })
    );
    assert_eq!(
        python["references"],
        json!({
            "labelled": 5, "required": {"count": 2, "of": 4}, "recall": 0.4,
            "grades": {"found": 2, "disclosed": 1, "silent": 1, "overclaimed": 1},
            "claims": claims(4, 1, 2, 0.571),
            "claims_by_evidence": {
                "syntactic": claims(4, 1, 1, 0.667),
                "inferred": claims(0, 0, 1, 0.0),
            },
        })
    );
    let kinds = &python["references_by_kind"];
    assert_eq!(kinds["calls"]["labelled"], 3);
    assert_eq!(kinds["calls"]["recall"], 0.0);
    assert_eq!(kinds["calls"]["claims"], claims(2, 1, 1, 0.5));
    assert_eq!(kinds["imports"]["labelled"], 2);
    assert_eq!(kinds["imports"]["recall"], 1.0);
    assert_eq!(kinds["imports"]["claims"], claims(2, 0, 1, 0.667));

    assert_eq!(
        report["not_found"],
        json!({"tiny: lib.py#load_all": "inferred", "tiny: e1": "silent", "tiny: e4": "disclosed",
            "tiny: e5": "overclaimed"})
    );
    assert_eq!(
        report["false_completeness"],
        json!(["tiny: references-load-all"])
    );
    assert_eq!(report["complete_claims"], json!({"count": 1, "of": 2}));
    assert_eq!(report["left_out"].as_array().unwrap().len(), 1);
    assert_eq!(report["floors_version"], 7);
    assert_eq!(report["passed"], false);
    assert_eq!(
        python["failures"],
        json!([
            "tiny: lib.py#load_all was not found",
            "tiny: e1 was not found",
            "tiny: e4 was not found",
            "wrong: 3, and at most 0 is allowed",
            "overclaimed: 1, and at most 0 is allowed",
            "false completeness: 1, and at most 0 is allowed",
        ])
    );
}

#[test]
fn exp_acc_005_a_selected_label_file_grades_only_what_it_lists() {
    let extra = |results: &mut Vec<Value>, at| {
        let sites = &mut results[1]["result"]["answer"]["sites"];
        *sites = json!([site(at, "calls", 0, SYNTACTIC)]);
    };
    for (labelling, at, wrong) in [
        ("exhaustive", ("app.py", 2, 1), true),
        ("selected", ("app.py", 2, 1), false),
        // A labelled place is graded either way.
        ("selected", ("app.py", 7, 5), true),
    ] {
        let fixtures = example(labelling);
        let mut results = faulty();
        extra(&mut results, at);
        let report = graded(fixtures.path(), &results);
        let place = json!(format!("{}:{}:{}", at.0, at.1, at.2));
        let has = |list: &str| {
            let list = report[list].as_array().unwrap();
            list.iter().any(|c| c["at"] == place)
        };
        assert_eq!((has("wrong"), has("left_out")), (wrong, !wrong), "{at:?}");
    }
}

/// "No uses" is complete only if the one symbol that was asked for was found.
#[test]
fn exp_cov_003_no_uses_of_a_symbol_that_was_not_found_is_not_complete() {
    let run = || symbol(("app.py", 4, 5), "function", SYNTACTIC);
    let load = || symbol(("lib.py", 1, 5), "function", SYNTACTIC);
    for (subjects, faults) in [
        (vec![run()], 0),
        (vec![], 1),
        (vec![load()], 1),
        (vec![run(), load()], 1),
    ] {
        let mut results = faulty();
        results[5]["result"] = references(subjects, vec![], vec![]);
        // `run` has no uses. The same answer to a labelled query is named by its label.
        let labelled = relabelled(|labels, floors| {
            let query = json!({"id": "references-run", "operation": "references",
                "subject": "app.py#run",
                "expected": {"completeness": "complete", "results": [], "blockers": []}});
            labels["queries"].as_array_mut().unwrap().push(query);
            floors["languages"]["python"]["queries"]["complete"] = json!(3);
            let floor = &mut floors["complete_answers"]["python"];
            floor["may_be_partial"]["tiny: references-run"] = json!("only for this test");
        });
        let report = graded(example("exhaustive").path(), &results);
        // One is in the answers already, for a labelled question.
        assert_eq!(list(&report, "false_completeness").len(), 1 + faults);

        let mut path = results[5].clone();
        path["request"]["target"]["path"] = json!("app.py");
        results.push(path);
        let report = graded(labelled.path(), &results);
        let named = json!("tiny: references-run");
        let counted = list(&report, "false_completeness").contains(&named);
        assert_eq!(counted, faults == 1);
        assert_eq!(report["complete_claims"]["count"], 2 - faults);
    }
}

/// Modules are left out, and so are their uses, even if a function has the same name.
#[test]
fn exp_acc_005_modules_and_their_uses_are_left_out() {
    let fixtures = relabelled(|labels, _| labels["symbols"][0]["name"] = json!("run"));
    let module = || symbol(("app.py", 1, 1), "module", SYNTACTIC);
    let run = || symbol(("app.py", 4, 5), "function", SYNTACTIC);
    let several = || vec![json!({"code": "several_symbols"})];
    let with = |site_at| {
        let mut results = faulty();
        results[4]["result"] = definitions(vec![run(), module()], vec![]);
        let sites = vec![site(site_at, "references", 1, SYNTACTIC)];
        results[5]["result"] = references(vec![run(), module()], sites, several());
        graded(fixtures.path(), &results)
    };
    // Nothing is labelled at the `lib` in `from lib import …`.
    let report = with(("app.py", 1, 6));
    let left_out: Vec<_> = list(&report, "left_out").iter().map(|c| &c["at"]).collect();
    assert_eq!(left_out, ["app.py:1:1", "app.py:1:35", "app.py:1:6"]);
    assert_eq!(list(&report, "wrong").len(), 3, "as without the module");
    // At a labelled site the module is a wrong target.
    let report = with(("app.py", 5, 5));
    let wrong = list(&report, "wrong").iter();
    let wrong: Vec<_> = wrong.filter(|c| c["at"] == "app.py:5:5").collect();
    assert_eq!(wrong[0]["says"], "another target is labelled here");
    // A module with another name is not what was asked for.
    let mut results = faulty();
    results[0]["result"] = definitions(vec![module()], several());
    let report = graded(fixtures.path(), &results);
    let says = |c: &Value| c["at"] == "app.py:1:1" && c["says"] != "";
    assert!(list(&report, "wrong").iter().any(says));
}

/// Two labelled queries can be one request. It is asked once and counts for both.
#[test]
fn exp_acc_005_queries_with_one_request_are_asked_once() {
    let fixtures = relabelled(|labels, floors| {
        let mut query = labels["queries"][2].clone();
        query["id"] = json!("references-load-all-again");
        labels["queries"].as_array_mut().unwrap().push(query);
        floors["languages"]["python"]["queries"]["complete"] = json!(3);
        let floor = &mut floors["complete_answers"]["python"];
        floor["may_be_partial"]["tiny: references-load-all-again"] = json!("only for this test");
    });
    assert_eq!(questions(fixtures.path()).unwrap().len(), 8);
    let report = graded(fixtures.path(), &faulty());
    assert_eq!(
        report["false_completeness"],
        json!([
            "tiny: references-load-all",
            "tiny: references-load-all-again"
        ])
    );
}

/// The limits are for all languages together.
#[test]
fn exp_acc_005_two_languages_do_not_each_use_up_a_limit() {
    let mut lines = perfect();
    for (fixture, name) in [(PYTHON, "parse_config_line"), (RUST, "parse_config_line")] {
        change_sites(&mut lines, fixture, name, |sites| {
            let mut wrong = sites[0].clone();
            wrong["at"]["line"] = json!(1);
            sites.push(wrong);
        });
    }
    let report = graded(&corpus(), &lines);
    assert_eq!(
        report["failures"],
        json!(["wrong: 2, and at most 0 is allowed"])
    );
}

// The real fixtures, with answers made from their labels.

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

fn labels(fixture: &str) -> Value {
    let path = corpus().join(fixture).join("labels.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn list<'a>(value: &'a Value, field: &str) -> &'a Vec<Value> {
    value[field].as_array().unwrap()
}

fn at(value: &Value) -> At<'_> {
    (
        value["file"].as_str().unwrap(),
        value["line"].as_u64().unwrap(),
        value["column"].as_u64().unwrap(),
    )
}

/// The weakest evidence that finds a fact without claiming too much.
fn enough(label: &Value) -> &'static str {
    match label["requires"].as_str().unwrap() {
        "syntax" => SYNTACTIC,
        _ => CONFIRMED,
    }
}

/// Answers every question as the labels do. Only the labelled queries claim to be complete.
fn perfect() -> Vec<Value> {
    let mut lines = questions(&corpus()).unwrap();
    for line in &mut lines {
        let labels = labels(line["fixture"].as_str().unwrap());
        let target = &line["request"]["target"];
        let subjects: Vec<_> = list(&labels, "symbols")
            .iter()
            .filter(|s| s["kind"] != "module" && s["name"] == target["name"])
            .filter(|s| target["path"].is_null() || s["file"] == target["path"])
            .collect();
        let symbols = subjects
            .iter()
            .map(|s| symbol(at(s), s["kind"].as_str().unwrap(), enough(s)))
            .collect();
        let operation = line["request"]["operation"].as_str().unwrap();
        let labelled = list(&labels, "queries").iter().find(|q| {
            q["operation"] == operation
                && match operation {
                    "definitions" => q["name"] == target["name"],
                    _ => !target["path"].is_null() && q["subject"] == subjects[0]["id"],
                }
        });
        let complete = labelled.is_some_and(|q| q["expected"]["completeness"] == "complete");
        let reasons = match complete {
            true => vec![],
            false => vec![unresolved(&[], 0)],
        };
        let result = if operation == "definitions" {
            definitions(symbols, reasons)
        } else {
            let mut sites = vec![];
            for edge in list(&labels, "edges") {
                let to = subjects.iter().position(|s| s["id"] == edge["to"]);
                if let (Some(to), true) = (to, edge["kind"] != "overrides") {
                    let kind = edge["kind"].as_str().unwrap();
                    sites.push(site(at(&edge["site"]), kind, to, enough(edge)));
                }
            }
            references(symbols, sites, reasons)
        };
        line["result"] = result;
    }
    lines
}

/// The answer to one question about a fixture.
fn answer<'a>(
    lines: &'a mut [Value],
    fixture: &str,
    operation: &str,
    target: Value,
) -> &'a mut Value {
    let request = json!({"version": 1, "operation": operation, "target": target});
    let line = lines
        .iter_mut()
        .find(|l| l["fixture"] == fixture && l["request"] == request);
    &mut line.unwrap()["result"]
}

/// Changes the sites in every references answer for a name.
fn change_sites(lines: &mut [Value], fixture: &str, name: &str, change: impl Fn(&mut Vec<Value>)) {
    let mut changed = 0;
    for line in lines {
        let request = &line["request"];
        if line["fixture"] == fixture
            && request["operation"] == "references"
            && request["target"]["name"] == name
        {
            change(line["result"]["answer"]["sites"].as_array_mut().unwrap());
            changed += 1;
        }
    }
    assert!(changed > 0, "{fixture} has no question about {name}");
}

fn is_at(site: &Value, (path, line, column): At) -> bool {
    site["citation"]["path"] == path && site["at"] == json!({"line": line, "column": column})
}

fn failures(report: &Value) -> Vec<String> {
    let languages = report["languages"].as_object().unwrap().values();
    let all = languages.flat_map(|l| list(l, "failures"));
    all.map(|f| f.as_str().unwrap().to_string()).collect()
}

const PYTHON: &str = "python-similar-names";
const RUST: &str = "rust-similar-names";
const TYPESCRIPT: &str = "typescript-similar-names";

#[test]
fn exp_acc_005_answers_made_from_the_labels_pass() {
    let report = graded(&corpus(), &perfect());
    assert_eq!(failures(&report), Vec::<String>::new());
    assert_eq!(report["passed"], true);
    assert_eq!(report["not_found"], json!({}));
    assert_eq!(report["wrong"], json!([]));
    assert_eq!(report["other_kind"], json!([]));
    assert_eq!(report["complete_claims"], json!({"count": 65, "of": 65}));
    for (language, definitions, references) in [
        ("python", 118, 95),
        ("rust", 55, 76),
        ("typescript", 92, 111),
    ] {
        let of = &report["languages"][language];
        assert_eq!(of["definitions"]["grades"], json!({"found": definitions}));
        assert_eq!(of["references"]["grades"], json!({"found": references}));
        assert_eq!(of["references"]["recall"], 1.0);
        assert_eq!(of["references"]["claims"]["precision"], 1.0);
    }
}

/// What the accepted design can settle is enough. What it cannot may be missing.
#[test]
fn exp_acc_005_only_the_listed_facts_may_be_missed() {
    let without = |also: Option<At>| {
        let mut lines = perfect();
        // An engine that cannot settle a site keeps it open, and says that its answer is partial.
        let partial = definitions(vec![], vec![unresolved(&[], 0)]);
        for line in &mut lines {
            for part in ["symbols", "sites"] {
                if let Some(found) = line["result"]["answer"][part].as_array_mut() {
                    let before = found.len();
                    found.retain(|f| f["evidence"]["class"] == SYNTACTIC);
                    let open = found.len() < before;
                    found.retain(|f| also.is_none_or(|at| f["at"].is_null() || !is_at(f, at)));
                    for part in ["status", "completeness"].into_iter().filter(|_| open) {
                        line["result"][part] = partial[part].clone();
                    }
                }
            }
        }
        graded(&corpus(), &lines)
    };
    let report = without(None);
    assert_eq!(report["passed"], true, "{:?}", failures(&report));
    assert_eq!(report["not_found"].as_object().unwrap().len(), 15);

    // One `syntax` fact less fails, and only that is reported. With every `types` fact found it
    // fails the same way, so one does not make up for the other.
    let labels = labels(PYTHON);
    let e6 = list(&labels, "edges").iter().find(|e| e["id"] == "e6");
    let e6 = at(&e6.unwrap()["site"]);
    let expected = vec![format!("{PYTHON}: e6 was not found")];
    let report = without(Some(e6));
    assert_eq!(failures(&report)[..1], expected);
    let mut lines = perfect();
    let result = answer(
        &mut lines,
        PYTHON,
        "references",
        json!({"name": "parse_config_line"}),
    );
    let sites = result["answer"]["sites"].as_array_mut().unwrap();
    sites.retain(|s| !is_at(s, e6));
    let report = graded(&corpus(), &lines);
    assert_eq!(failures(&report), expected);
    assert_eq!(report["passed"], false);
}

/// EXP-ACC-006: matching by name alone and calling it `syntactic` must fail.
#[test]
fn exp_acc_006_a_name_only_match_fails() {
    for (fixture, name) in [
        (PYTHON, "parse_config"),
        (RUST, "parse_config"),
        (TYPESCRIPT, "parseConfig"),
    ] {
        let mut lines = perfect();
        // Each site of the name goes to every symbol that has the name.
        change_sites(&mut lines, fixture, name, |sites| {
            for mut site in sites.clone() {
                site["to"] = json!(1 - site["to"].as_u64().unwrap());
                sites.push(site);
            }
        });
        let report = graded(&corpus(), &lines);
        assert_eq!(report["passed"], false);
        assert!(
            list(&report, "wrong")
                .iter()
                .any(|c| c["says"] == "another target is labelled here"),
            "{fixture}: {}",
            report["wrong"]
        );
    }
}

/// Uses of a similar name do not belong in the answer, even with the right target for each.
#[test]
fn exp_acc_005_uses_of_a_similar_name_are_wrong() {
    let mut lines = perfect();
    let other = json!({"name": "parse_config_line"});
    let other = answer(&mut lines, PYTHON, "references", other)["answer"].clone();
    let asked = json!({"name": "parse_config"});
    let answer = &mut answer(&mut lines, PYTHON, "references", asked)["answer"];
    let subjects = answer["subjects"].as_array_mut().unwrap();
    let to = subjects.len();
    subjects.extend(list(&other, "subjects").clone());
    let sites = answer["sites"].as_array_mut().unwrap();
    for mut site in list(&other, "sites").clone() {
        site["to"] = json!(to);
        sites.push(site);
    }
    let report = graded(&corpus(), &lines);
    let facts: Vec<_> = list(&report, "wrong").iter().map(|c| &c["fact"]).collect();
    assert_eq!(facts, ["definition", "reference"], "{}", report["wrong"]);
    assert_eq!(report["passed"], false);
}

/// EXP-ACC-006: a site that cannot be resolved is not a reference to its candidate.
#[test]
fn exp_acc_006_a_candidate_is_not_a_reference_in_any_class() {
    for (fixture, name) in [
        (PYTHON, "parse_yaml"),
        (RUST, "parse_config_line"),
        (TYPESCRIPT, "parseConfig"),
    ] {
        let labels = labels(fixture);
        let is_named = |id: &Value| {
            let symbol = list(&labels, "symbols").iter().find(|s| s["id"] == *id);
            symbol.unwrap()["name"] == name
        };
        let open: Vec<_> = list(&labels, "edges")
            .iter()
            .filter(|e| {
                e["resolution"] == "unresolvable" && list(e, "candidates").iter().any(is_named)
            })
            .collect();
        assert!(!open.is_empty());
        for edge in open {
            for class in [CONFIRMED, SYNTACTIC, INFERRED] {
                let mut lines = perfect();
                change_sites(&mut lines, fixture, name, |sites| {
                    sites.push(site(at(&edge["site"]), "calls", 0, class));
                });
                let report = graded(&corpus(), &lines);
                let wrong = list(&report, "wrong");
                assert_eq!(wrong.len(), 1, "{fixture} {}", edge["id"]);
                assert_eq!(wrong[0]["says"], "the target is only a candidate here");
                assert_eq!(failures(&report).len(), 1);
            }
        }
    }
}

#[test]
fn exp_acc_006_evidence_can_be_too_strong_or_too_weak() {
    let with_class = |from: &str, to: &str| {
        let mut lines = perfect();
        for line in &mut lines {
            for part in ["symbols", "sites"] {
                let found = line["result"]["answer"][part].as_array_mut();
                for fact in found.into_iter().flatten() {
                    if fact["evidence"]["class"] == from {
                        fact["evidence"]["class"] = json!(to);
                    }
                }
            }
        }
        graded(&corpus(), &lines)
    };
    // The 15 facts that need types or expansion.
    let report = with_class(CONFIRMED, SYNTACTIC);
    assert_eq!(list(&report, "overclaimed").len(), 15);
    assert_eq!(report["wrong"], json!([]));
    assert_eq!(failures(&report).len(), 3, "one for each language");

    // `inferred` finds no required fact, and is not wrong.
    let report = with_class(SYNTACTIC, INFERRED);
    assert_eq!(report["wrong"], json!([]));
    assert_eq!(failures(&report).len(), 118 + 92 + 54 + 70 + 92 + 106);
}

#[test]
fn exp_cov_003_false_completeness_is_counted_alone() {
    let parts = ["status", "completeness"];
    let claim_complete = |result: &mut Value| {
        let complete = definitions(vec![], vec![]);
        for part in parts {
            result[part] = complete[part].clone();
        }
    };
    // The labels allow only a partial answer here, and every result is there.
    let mut lines = perfect();
    let subject = json!({"name": "parse_config_line", "path": "src/config.rs"});
    claim_complete(answer(&mut lines, RUST, "references", subject));
    let report = graded(&corpus(), &lines);
    let expected = json!([format!("{RUST}: references-line-parser")]);
    assert_eq!(report["false_completeness"], expected);
    assert_eq!(
        failures(&report),
        ["false completeness: 1, and at most 0 is allowed"]
    );

    // Complete is allowed here, and the only result is missing.
    let mut lines = perfect();
    let subject = json!({"name": "parse_config_line", "path": "app/config.py"});
    let result = answer(&mut lines, PYTHON, "references", subject);
    result["answer"]["sites"] = json!([]);
    let report = graded(&corpus(), &lines);
    let expected = json!([format!("{PYTHON}: references-line-parser")]);
    assert_eq!(report["false_completeness"], expected);
    assert_eq!(report["complete_claims"], json!({"count": 64, "of": 65}));

    // The same fault in a question that no label asks fails as well.
    let mut lines = perfect();
    let subject = json!({"name": "parse_config_line"});
    claim_complete(answer(&mut lines, RUST, "references", subject));
    let report = graded(&corpus(), &lines);
    assert_eq!(list(&report, "false_completeness").len(), 1);
    assert_eq!(
        failures(&report),
        ["false completeness: 1, and at most 0 is allowed"]
    );
}

/// An engine that never claims `complete` claims nothing false, and fails all the same.
#[test]
fn exp_cov_003_too_few_complete_answers_fail() {
    // Everything is right, but only these labelled queries are answered `complete`.
    let claiming = |claims: &dyn Fn(&str) -> bool| {
        let mut lines = perfect();
        let partial = definitions(vec![], vec![unresolved(&[], 0)]);
        for line in &mut lines {
            let fixture = line["fixture"].as_str().unwrap().to_string();
            let labels = labels(&fixture);
            let target = &line["request"]["target"];
            let asks = |q: &&Value| {
                let id = |s: &&Value| s["id"] == q["subject"];
                let subject = list(&labels, "symbols").iter().find(id);
                q["operation"] == line["request"]["operation"]
                    && match subject {
                        Some(s) => s["name"] == target["name"] && s["file"] == target["path"],
                        None => q["name"] == target["name"],
                    }
            };
            let query = list(&labels, "queries").iter().find(asks);
            let kept =
                query.is_some_and(|q| claims(&format!("{fixture}: {}", q["id"].as_str().unwrap())));
            for part in ["status", "completeness"].into_iter().filter(|_| !kept) {
                line["result"][part] = partial[part].clone();
            }
        }
        graded(&corpus(), &lines)
    };
    let floors: Value =
        serde_json::from_slice(&std::fs::read(corpus().join("floors.json")).unwrap()).unwrap();
    let floors = &floors["complete_answers"];
    let listed: Vec<&str> = ["python", "typescript"]
        .iter()
        .flat_map(|language| list(&floors[language], "of"))
        .map(|id| id.as_str().unwrap())
        .collect();

    let report = claiming(&|_| false);
    assert_eq!(report["complete_claims"], json!({"count": 0, "of": 65}));
    let too_few = "complete answers: 0 of the 16 listed, and at least 15 are needed";
    assert_eq!(failures(&report), [too_few, too_few]);
    // Without compiler data no Rust answer is complete, so nothing is asked for there.
    assert_eq!(report["languages"]["rust"]["passed"], true);

    // The listed ones are enough, and one of them may be missing in each language.
    let report = claiming(&|id| listed.contains(&id));
    assert_eq!(report["passed"], true, "{:?}", failures(&report));
    let python = "python-members: define-area";
    let typescript = [
        "typescript-members: references-member",
        "typescript-members: define-area",
    ];
    let report = claiming(&|id| listed.contains(&id) && ![python, typescript[0]].contains(&id));
    assert_eq!(report["passed"], true, "{:?}", failures(&report));
    let of = |language: &str| report["languages"][language]["complete_claims"].clone();
    assert_eq!(
        of("python"),
        json!({"definitions": {"count": 7, "of": 8},
        "references": {"count": 8, "of": 13}, "listed": {"count": 15, "of": 16},
        "at_least": 15, "not_complete": [python]})
    );
    assert_eq!(
        of("typescript"),
        json!({"definitions": {"count": 10, "of": 10},
        "references": {"count": 5, "of": 22}, "listed": {"count": 15, "of": 16},
        "at_least": 15, "not_complete": [typescript[0]]})
    );

    // Complete answers that are not on the list do not make up for two that are.
    let report = claiming(&|id| !typescript.contains(&id));
    let failed = "complete answers: 14 of the 16 listed, and at least 15 are needed";
    assert_eq!(failures(&report), [failed]);
    assert_eq!(report["passed"], false);

    // A false claim is not counted as one.
    let mut lines = perfect();
    for (operation, target) in [
        (
            "references",
            json!({"name": "Left", "path": "src/shapes.ts"}),
        ),
        ("definitions", json!({"name": "area"})),
    ] {
        let answer = answer(&mut lines, "typescript-members", operation, target);
        for part in ["symbols", "sites"] {
            if answer["answer"][part].is_array() {
                answer["answer"][part] = json!([]);
            }
        }
    }
    let report = graded(&corpus(), &lines);
    assert!(failures(&report).contains(&failed.to_string()));
}

/// Every answer that may be complete is either asked for or left out with a reason.
#[test]
fn exp_cov_003_the_floor_for_complete_answers_lists_each_once() {
    let of = json!(["tiny: define-load", "tiny: references-load-all"]);
    for (what, change) in [
        (
            "missing",
            json!({"at_least": 1, "of": ["tiny: define-load"], "may_be_partial": {}}),
        ),
        (
            "twice",
            json!({"at_least": 1, "of": of,
            "may_be_partial": {"tiny: references-load-all": "r"}}),
        ),
        (
            "too many",
            json!({"at_least": 3, "of": of, "may_be_partial": {}}),
        ),
        (
            "unknown",
            json!({"at_least": 1, "of": of, "may_be_partial": {"tiny: other": "r"}}),
        ),
    ] {
        let fixtures =
            relabelled(|_, floors| floors["complete_answers"]["python"] = change.clone());
        let message = refused(fixtures.path(), &faulty());
        assert!(message.contains("complete answers"), "{what}: {message}");
    }
}

#[test]
fn exp_acc_005_an_alias_token_never_stands_in_for_the_site() {
    // `pub use legacy::parse_config as parse_legacy_config;`, the example in graph-semantics.md.
    let (real, alias) = (("src/lib.rs", 10, 17), ("src/lib.rs", 10, 33));
    let labels = labels(RUST);
    let named: Vec<_> = list(&labels, "symbols")
        .iter()
        .filter(|s| s["name"] == "parse_config")
        .map(|s| s["file"].as_str().unwrap())
        .collect();
    let to = |file: &str| named.iter().position(|f| *f == file).unwrap();
    let (legacy, config) = (to("src/legacy.rs"), to("src/config.rs"));
    let with = |keep: bool, target: Option<usize>| {
        let mut lines = perfect();
        change_sites(&mut lines, RUST, "parse_config", |sites| {
            sites.retain(|s| keep || !is_at(s, real));
            sites.extend(target.map(|to| site(alias, "re_exports", to, SYNTACTIC)));
        });
        graded(&corpus(), &lines)
    };
    let both = with(true, Some(legacy));
    assert_eq!(both["passed"], true);
    assert_eq!(list(&both, "left_out").len(), 1);
    let only_alias = with(false, Some(legacy));
    assert_eq!(
        failures(&only_alias),
        [format!("{RUST}: e10 was not found")]
    );
    let other = with(true, Some(config));
    assert_eq!(list(&other, "wrong").len(), 1);
}

/// Overloads are one symbol, and a match on any of their signatures counts.
#[test]
fn exp_acc_005_an_overload_signature_finds_its_symbol() {
    let mut lines = perfect();
    let result = answer(
        &mut lines,
        TYPESCRIPT,
        "definitions",
        json!({"name": "parseConfig"}),
    );
    let symbols = result["answer"]["symbols"].as_array_mut().unwrap();
    for symbol in symbols {
        if symbol["citation"]["path"] == "src/config.ts" {
            symbol["name_at"]["line"] = json!(1);
        }
    }
    let report = graded(&corpus(), &lines);
    assert_eq!(report["passed"], true, "{:?}", failures(&report));
}

#[test]
fn exp_cov_003_a_miss_says_whether_it_was_disclosed() {
    let labels = labels(PYTHON);
    let e6 = list(&labels, "edges").iter().find(|e| e["id"] == "e6");
    let e6 = at(&e6.unwrap()["site"]);
    let elsewhere = ("app/source.py", 1, 1);
    let paths =
        |code: &str, path: &str, total: u64| json!({"code": code, "paths": [path], "total": total});
    for (reason, grade) in [
        (unresolved(&[e6], 9), "disclosed"),
        (unresolved(&[elsewhere], 1), "silent"),
        // The list is cut short, so this site may be on the rest of it.
        (unresolved(&[elsewhere], 21), "not_known"),
        (paths("parse_errors", e6.0, 1), "file_named"),
        (paths("parse_errors", elsewhere.0, 1), "silent"),
        (paths("parse_errors", elsewhere.0, 2), "not_known"),
        (
            json!({"code": "stale_files", "paths": [], "list_complete": false}),
            "not_known",
        ),
        (
            json!({"code": "stale_files", "paths": [e6.0], "list_complete": true, "total": 1}),
            "file_named",
        ),
        (
            json!({"code": "unsupported_files", "total": 1,
                "files": [{"path": e6.0, "name_found_as_text": null}]}),
            "file_named",
        ),
        (json!({"code": "several_symbols"}), "silent"),
        (
            json!({"code": "limit_reached", "limit": "results"}),
            "not_known",
        ),
        (json!({"code": "added later"}), "not_known"),
    ] {
        let mut lines = perfect();
        for target in [
            json!({"name": "parse_config_line"}),
            json!({"name": "parse_config_line", "path": "app/config.py"}),
        ] {
            let result = answer(&mut lines, PYTHON, "references", target);
            let subjects = list(&result["answer"], "subjects").clone();
            *result = references(subjects, vec![], vec![reason.clone()]);
        }
        let report = graded(&corpus(), &lines);
        let missed = &report["not_found"][format!("{PYTHON}: e6")];
        assert_eq!(missed, grade, "{reason}");
        assert_eq!(report["passed"], false);
    }
}

/// A question without an answer is a miss. It is never left out of the count.
#[test]
fn exp_acc_005_an_unanswered_question_is_a_miss() {
    let request = json!({"name": "parse_config"});
    let mut failed = perfect();
    *answer(&mut failed, RUST, "definitions", request.clone()) = json!({
        "request_id": "r", "status": "failed", "failure": {"code": "read_error", "text": "t"},
        "usage": {"bytes_read": null, "wall_ms": null}});
    let mut absent = perfect();
    absent.retain(|l| {
        l["fixture"] != RUST
            || l["request"]["operation"] != "definitions"
            || l["request"]["target"] != request
    });
    for lines in [failed, absent] {
        let report = graded(&corpus(), &lines);
        assert_eq!(list(&report, "unanswered").len(), 1);
        assert_eq!(failures(&report).len(), 2);
        assert_eq!(report["languages"]["rust"]["definitions"]["labelled"], 55);
        assert_eq!(report["complete_claims"]["count"], 64);
    }
    let report = graded(&corpus(), &[]);
    assert_eq!(report["languages"]["rust"]["definitions"]["recall"], 0.0);
    let claims = &report["languages"]["rust"]["definitions"]["claims"];
    assert_eq!(claims["precision"], Value::Null, "nothing was claimed");
}

#[test]
fn exp_acc_005_another_kind_is_shown_and_not_wrong() {
    let mut lines = perfect();
    change_sites(&mut lines, PYTHON, "parse_config_line", |sites| {
        for site in sites {
            site["kind"] = json!("references");
        }
    });
    let report = graded(&corpus(), &lines);
    assert_eq!(report["passed"], true);
    assert_eq!(list(&report, "other_kind").len(), 1);
}

#[test]
fn exp_acc_005_results_that_cannot_be_graded_are_refused() {
    let request = json!({"name": "parse_config"});
    let change = |change: &dyn Fn(&mut Value)| {
        let mut lines = perfect();
        change(answer(&mut lines, RUST, "references", request.clone()));
        refused(&corpus(), &lines)
    };
    for (expected, message) in [
        (
            "contradict",
            change(&|r| r["completeness"]["complete"] = json!(true)),
        ),
        (
            "contradict",
            change(&|r| r["completeness"]["reasons"] = json!([])),
        ),
        ("missing", change(&|r| r["completeness"] = json!(null))),
        ("has an answer", change(&|r| r["status"] = json!("failed"))),
        (
            "another operation",
            change(&|r| r["answer"] = json!({"operation": "definitions", "symbols": []})),
        ),
        (
            "not in the answer",
            change(&|r| r["answer"]["sites"][0]["to"] = json!(2)),
        ),
        (
            "unknown variant",
            change(&|r| r["answer"]["sites"][0]["evidence"]["class"] = json!("unresolved")),
        ),
    ] {
        assert!(message.contains(expected), "{message}");
    }

    let mut twice = perfect();
    twice.push(twice[0].clone());
    assert!(refused(&corpus(), &twice).contains("answered before"));
    let mut narrowed = perfect();
    narrowed[0]["request"]["limits"] = json!({"results": 1});
    assert!(refused(&corpus(), &narrowed).contains("not one of the questions"));
}

/// Changed labels need new floors before anything is scored.
#[test]
fn exp_acc_005_only_the_recorded_labels_and_floors_are_used() {
    let change = |file: &str, from: &str, to: &str| {
        let fixtures = example("exhaustive");
        let path = fixtures.path().join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        refused(fixtures.path(), &faulty())
    };
    let labels = change("tiny/labels.json", "\"syntax\"", "\"types\"");
    assert!(
        labels.contains("not the one the floors are for"),
        "{labels}"
    );
    let source = change("tiny/files/lib.py", "return", "yield ");
    assert!(source.contains("does not verify"), "{source}");
    let floors = change("floors.json", "\"required\": 4", "\"required\": 3");
    assert!(floors.contains("not the recorded one"), "{floors}");

    // Floors that were recorded, but do not follow from the labels.
    let fixtures = example("exhaustive");
    let path = fixtures.path().join("floors.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replacen("\"required\": 4", "\"required\": 3", 1);
    std::fs::write(&path, &text).unwrap();
    let recorded = format!("{}  floors.json\n", digest::sha256(text.as_bytes()));
    std::fs::write(fixtures.path().join("floors.sha256"), recorded).unwrap();
    assert!(refused(fixtures.path(), &faulty()).contains("do not follow from the labels"));
}
