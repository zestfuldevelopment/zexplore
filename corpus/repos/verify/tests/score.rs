//! The scorer of the sample on examples counted by hand (EXP-ACC-001, EXP-ACC-002, EXP-ACC-005).
//!
//! `a.py` defines `load` in line 1 and `loads` in line 2. Every site is in `b.py`, one to a line.
//! `load` is what the source means there, unless a test says otherwise.

mod sampling;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use sampling::{reported, Fixture};
use serde_json::{json, Value};
use zexplore_corpus::sample::draw::Place;
use zexplore_corpus::sample::score::again::choose;
use zexplore_corpus::sample::score::{read, score, Corrected, Input, Kind, Output};

const NOT_WORSE: &str = "not shown to be under 5%, which is not the same as shown to be worse";

fn at(path: &str, line: usize, column: usize) -> Value {
    json!({"path": path, "line": line, "column": column})
}

fn load() -> Value {
    at("a.py", 1, 5)
}

fn loads() -> Value {
    at("a.py", 2, 5)
}

fn site(line: usize) -> Value {
    at("b.py", line, 1)
}

fn reference(target: Value, requires: &str) -> Value {
    json!([{"role": "reference", "kind": "calls", "dispatch": false, "target": target, "also": [],
        "requires": requires}])
}

fn alias(target: Value) -> Value {
    json!([{"role": "alias", "target": target, "also": []}])
}

/// One repository, as `seal` and the engine write it.
struct Repo {
    sealed: Value,
    reported: String,
    complete: String,
    folders: String,
    definitions: String,
    failed: bool,
    corrected: Corrected,
}

impl Repo {
    /// 77 draws, all right and found. The units of the draws are 1 to 77.
    fn new(url: &str) -> Repo {
        let mut repo = Repo {
            sealed: json!({"url": url, "language": "python", "a": {"draws": []}, "b": [], "c": [],
                "d": [], "e": {"asked": 0, "can_be_a_test": 0, "several_symbols": 0,
                    "complete": 0, "left_out": 0, "answers": null, "agreement": null,
                    "not_labelled": "not shown: too few complete answers"},
                "units": {}, "agreement": {}, "generated_or_vendored": [], "binary": [],
                "not_utf8": [], "not_in_the_copy": {}}),
            reported: String::new(),
            complete: String::new(),
            folders: String::new(),
            definitions: String::new(),
            failed: false,
            corrected: Corrected::default(),
        };
        for reading in ["strict", "reader_1", "reader_2"] {
            repo.sealed["a"][reading] = json!({"undetermined": false});
        }
        for number in 1..=77 {
            repo.draw(
                number,
                load(),
                "syntactic",
                json!({"counts": true, "wrong": null}),
            );
            repo.unit(number, reference(load(), "syntax"));
        }
        repo
    }

    /// A draw of A at the unit with this number. A second one with it takes the place of the first.
    fn draw(&mut self, unit: usize, target: Value, evidence: &str, verdict: Value) {
        let draw = json!({"number": unit, "site": site(unit), "target": target,
            "evidence": evidence, "unit": unit, "strict": verdict, "reader_1": verdict,
            "reader_2": verdict});
        let draws = self.sealed["a"]["draws"].as_array_mut().unwrap();
        draws.retain(|draw| draw["unit"] != unit);
        draws.push(draw);
    }

    fn unit(&mut self, number: usize, roles: Value) {
        let mut unit = site(number);
        unit["disputed"] = Value::Null;
        unit["roles"] = roles;
        self.sealed["units"][format!("{number:06}")] = unit;
    }

    fn second_reader(&mut self, number: usize, roles: Value) {
        self.sealed["units"][format!("{number:06}")]["disputed"] = roles;
    }

    fn reports(&mut self, line: usize, target: Value, evidence: &str) {
        let line = json!({"site": site(line), "target": target, "module": false,
            "evidence": evidence});
        writeln!(self.reported, "{line}").unwrap();
    }

    fn b(&mut self, unit: usize, roles: Value) {
        self.unit(unit, roles);
        self.sealed["b"].as_array_mut().unwrap().push(json!(unit));
    }

    fn answers(&mut self, answer: Value) {
        let mut answer = answer;
        answer["operation"] = json!("references");
        writeln!(self.complete, "{answer}").unwrap();
    }

    /// A symbol of D with its uses, in the lines of `b.py`, and one complete answer that gives
    /// other lines.
    fn d(&mut self, number: usize, uses: &[usize], given: &[usize]) {
        let name = format!("name{number}");
        let labelled: Vec<Value> = uses.iter().map(|line| used(*line)).collect();
        self.sealed["d"]
            .as_array_mut()
            .unwrap()
            .push(json!({"unit": number, "symbol": load(),
            "name": name, "uses": labelled, "disputed": null}));
        let given: Vec<Value> = given.iter().map(|line| site(*line)).collect();
        for scope in ["whole", "copy"] {
            self.answers(
                json!({"name": name, "scope": scope, "complete": true, "reasons": [],
                "definition": load(), "uses": given}),
            );
        }
    }

    /// An answer of E.
    fn e(&mut self, uses: Value, given: &[usize]) {
        let given: Vec<Value> = given.iter().map(|line| site(*line)).collect();
        let e = &mut self.sealed["e"];
        if e["answers"].is_null() {
            e["answers"] = json!([]);
            e.as_object_mut().unwrap().remove("not_labelled");
        }
        e["answers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"folder": "src", "name": "load",
            "symbol": load(), "files": 3, "reported": given, "uses": uses}));
    }

    fn input(&self) -> Input<'_> {
        let output = Output {
            reported: &self.reported,
            complete: &self.complete,
            folders: &self.folders,
            definitions: &self.definitions,
        };
        Input {
            sealed: &self.sealed,
            output: (!self.failed).then_some(output),
            failed: self.failed.then(|| "it ran out of memory".to_string()),
            corrected: Corrected {
                units: self.corrected.units.clone(),
                whole: self.corrected.whole.clone(),
                folders: self.corrected.folders.clone(),
            },
            normal: &|place| place.clone(),
            word: &word,
        }
    }
}

fn used(line: usize) -> Value {
    let mut value = site(line);
    value["kind"] = json!("calls");
    value["via"] = Value::Null;
    value
}

fn word(place: &Place) -> String {
    ["load", "loads", "third"][place.line.clamp(1, 3) - 1].to_string()
}

fn pair() -> [Repo; 2] {
    [Repo::new("one"), Repo::new("two")]
}

fn run(repos: &[Repo; 2]) -> Value {
    score(repos.each_ref().map(Repo::input)).unwrap()
}

fn right() -> Value {
    json!({"counts": true, "wrong": null})
}

fn left_out() -> Value {
    json!({"counts": false, "wrong": null})
}

/// What one reading of B found in the first repository, without the zeros.
fn found(report: &Value, part: &str, reading: &str, which: &str) -> BTreeMap<String, u64> {
    let all = &report["result"][part]["readings"][reading]["repositories"][0][which];
    let all = all.as_object().unwrap().iter();
    let all = all.map(|(name, count)| (name.clone(), count.as_u64().unwrap()));
    all.filter(|(_, count)| *count > 0).collect()
}

fn headline(report: &Value) -> Vec<&str> {
    let all = report["headline"].as_array().unwrap().iter();
    all.map(|line| line.as_str().unwrap()).collect()
}

fn says(report: &Value, part: &str) -> bool {
    headline(report).iter().any(|line| line.contains(part))
}

#[test]
fn exp_acc_001_wrong_references_counted_by_hand() {
    let mut repos = pair();
    // The other of the two similar names, and evidence that is too strong.
    repos[0].draw(5, loads(), "syntactic", right());
    repos[0].draw(6, load(), "syntactic", right());
    repos[0].unit(6, reference(load(), "types"));
    // The right target with weak evidence is right.
    repos[1].draw(7, load(), "inferred", right());
    repos[1].unit(7, reference(load(), "types"));
    let report = run(&repos);
    let a = &report["result"]["a"];
    assert_eq!(a["result"], "met");
    let strict = &a["readings"]["strict"];
    let all = &strict["wrong_or_overclaimed"];
    assert_eq!(all["repositories"][0]["count"], 2);
    assert_eq!(all["repositories"][1]["count"], 0);
    // (2/77 + 0) / 2, and the interval of 2 in 154.
    assert_eq!(all["language"]["share"], 0.013);
    assert_eq!(all["language"]["kind"], "both together");
    let own = &strict["repositories"];
    assert_eq!(
        [&own[0]["wrong"], &own[0]["overclaimed"], &own[0]["right"]],
        [1, 1, 75]
    );
    // Two in 77 do not rule out 5%, and none does.
    assert_eq!(own[0]["says"], NOT_WORSE);
    assert_eq!(own[0]["under_with_95_percent"], "8.0%");
    assert_eq!(own[1]["says"], Value::Null);
    assert_eq!(own[1]["under_with_95_percent"], "3.9%");
    let classes = &strict["by_evidence"];
    assert_eq!(classes["syntactic"]["wrong"]["repositories"][0]["count"], 1);
    assert_eq!(
        classes["syntactic"]["overclaimed"]["repositories"][0]["count"],
        1
    );
    // The first repository has none, so there is no figure for the language.
    assert_eq!(classes["inferred"]["wrong"]["repositories"][1]["of"], 1);
    assert_eq!(
        classes["inferred"]["wrong"]["language"]["kind"],
        "undefined"
    );
    assert_eq!(report["result_after_corrections"], Value::Null);
}

#[test]
fn exp_acc_001_three_wrong_references_are_allowed_and_four_are_not() {
    let mut repos = pair();
    for unit in 1..=3 {
        repos[0].draw(unit, loads(), "syntactic", right());
    }
    assert_eq!(run(&repos)["result"]["a"]["result"], "met");
    // A place that does not exist has no unit.
    let mut wrong = json!({"number": 1, "site": site(99), "target": load(),
        "evidence": "syntactic", "unit": null});
    for reading in ["strict", "reader_1", "reader_2"] {
        wrong[reading] = json!({"counts": true, "wrong": "a place that does not exist"});
    }
    repos[1].sealed["a"]["draws"][0] = wrong;
    let report = run(&repos);
    assert_eq!(report["result"]["a"]["result"], "not met");
    let line = "Wrong or overclaimed references: not met, 4 of 154, at most 3 allowed.";
    assert!(headline(&report).contains(&line));
}

#[test]
fn exp_acc_001_too_few_draws_for_one_reader_are_undetermined() {
    let mut repos = pair();
    repos[1].sealed["a"]["reader_2"]["undetermined"] = json!(true);
    let report = run(&repos);
    let a = &report["result"]["a"];
    assert_eq!(a["readings"]["strict"]["result"], "met");
    assert_eq!(a["readings"]["reader_2"]["result"], "undetermined");
    assert_eq!(a["result"], "undetermined");
    assert!(says(
        &report,
        "references: undetermined, because a repository has fewer than 77"
    ));
}

#[test]
fn exp_acc_001_an_engine_that_fails_is_undetermined_and_misses_everything() {
    let mut repos = pair();
    repos[0].b(200, reference(load(), "syntax"));
    repos[0].sealed["a"]["draws"] = json!([]);
    repos[0].failed = true;
    let report = run(&repos);
    assert_eq!(report["result"]["a"]["result"], "undetermined");
    let expected = BTreeMap::from([("unanswered".to_string(), 1)]);
    assert_eq!(found(&report, "b", "strict", "all"), expected);
    assert!(says(
        &report,
        "The engine failed on repository 1: it ran out of memory"
    ));
}

#[test]
fn exp_acc_001_a_disagreement_never_improves_the_result() {
    let mut repos = pair();
    // Four sites where the readers name different ones of the two symbols. The engine agrees with
    // the first reader at each, so by that reader alone nothing is wrong.
    for unit in 1..=4 {
        repos[0].second_reader(unit, reference(loads(), "syntax"));
    }
    // And one where the second reader says that the target needs types.
    repos[1].second_reader(9, reference(load(), "types"));
    let report = run(&repos);
    let a = &report["result"]["a"];
    assert_eq!(a["readings"]["reader_1"]["result"], "met");
    assert_eq!(a["readings"]["reader_2"]["result"], "not met");
    assert_eq!(a["result"], "not met");
    let strict = &a["readings"]["strict"]["repositories"];
    assert_eq!([&strict[0]["wrong"], &strict[1]["overclaimed"]], [4, 1]);
    // Without them, beside the result and never as the result.
    let without = &a["readings"]["without_disputed"];
    assert_eq!(without["wrong_or_overclaimed"]["repositories"][0]["of"], 73);
    assert_eq!(
        without["wrong_or_overclaimed"]["repositories"][0]["count"],
        0
    );
    assert_eq!(without["result"], Value::Null);
    assert_eq!(report["readers_did_not_agree"][0]["units"], 4);
    // A correction does not bring one back there.
    repos[0]
        .corrected
        .units
        .insert(1, reference(load(), "syntax"));
    let report = run(&repos);
    let after = &report["result_after_corrections"]["a"]["readings"];
    let of = |reading: &str| {
        let own = &after[reading]["wrong_or_overclaimed"]["repositories"][0];
        [own["count"].clone(), own["of"].clone()]
    };
    assert_eq!(of("strict"), [3, 77]);
    assert_eq!(of("without_disputed"), [0, 73]);
}

#[test]
fn exp_acc_001_a_correction_never_removes_or_replaces_a_draw() {
    let mut repos = pair();
    // Left out at first: a new name for `load`, and one more like it.
    for unit in [101, 102] {
        repos[0].draw(unit, load(), "syntactic", left_out());
        repos[0].unit(unit, alias(load()));
    }
    // A draw that was right does not count any more, so it is wrong.
    repos[0].corrected.units.insert(1, alias(load()));
    // One that was left out counts, and is added as a wrong one although the engine is right.
    repos[0]
        .corrected
        .units
        .insert(101, reference(load(), "syntax"));
    let report = run(&repos);
    let before = &report["result"]["a"]["readings"]["strict"]["repositories"][0];
    let after = &report["result_after_corrections"]["a"]["readings"]["strict"];
    assert_eq!(
        [&before["right"], &before["wrong"], &before["left_out"]],
        [77, 0, 2]
    );
    let own = &after["repositories"][0];
    assert_eq!([&own["right"], &own["wrong"], &own["left_out"]], [76, 1, 1]);
    assert_eq!(own["added_by_corrections"], 1);
    // The 77 stay as they are, with both of them as wrong.
    let share = &after["wrong_or_overclaimed"]["repositories"][0];
    assert_eq!([&share["count"], &share["of"]], [2, 77]);
    // Now an unmeasured site: the target is a symbol, so this counts too.
    repos[0]
        .corrected
        .units
        .insert(102, json!([{"role": "unmeasured"}]));
    let report = run(&repos);
    let after = &report["result_after_corrections"]["a"]["readings"]["strict"];
    assert_eq!(after["repositories"][0]["added_by_corrections"], 2);
    // Each corrected label stands beside the sealed one.
    let listed = &report["corrections"][0];
    assert_eq!(listed.as_array().unwrap().len(), 3);
    assert_eq!(listed[0]["was"], reference(load(), "syntax"));
    assert_eq!(listed[0]["is"], alias(load()));
}

#[test]
fn exp_acc_001_a_floor_met_only_because_of_corrections_says_so() {
    let mut repos = pair();
    for unit in 1..=4 {
        repos[0].draw(unit, loads(), "syntactic", right());
    }
    repos[0]
        .corrected
        .units
        .insert(4, reference(loads(), "syntax"));
    let report = run(&repos);
    assert_eq!(report["result"]["a"]["result"], "not met");
    assert_eq!(report["result_after_corrections"]["a"]["result"], "met");
    assert!(says(
        &report,
        "Met only because of corrections: wrong references."
    ));
    assert!(says(
        &report,
        "Before corrections: Wrong or overclaimed references: not met, 4"
    ));
    assert!(says(
        &report,
        "After corrections: Wrong or overclaimed references: met, 3"
    ));
}

#[test]
fn exp_acc_002_references_that_were_found_or_missed() {
    let mut repos = pair();
    let repo = &mut repos[0];
    // 201 is found, 202 only as a guess, 203 with too much evidence.
    repo.b(201, reference(load(), "syntax"));
    repo.reports(201, load(), "syntactic");
    repo.b(202, reference(load(), "types"));
    repo.reports(202, load(), "inferred");
    // The strongest evidence of a pair counts, whichever line comes first.
    repo.b(208, reference(load(), "syntax"));
    repo.reports(208, load(), "inferred");
    repo.reports(208, load(), "syntactic");
    repo.reports(208, load(), "inferred");
    repo.b(203, reference(load(), "types"));
    repo.reports(203, load(), "syntactic");
    // At 204 the engine names the other symbol. The answer about `load` lists the site, one
    // in 205 is not on its list, and the list is complete.
    repo.b(204, reference(load(), "syntax"));
    repo.reports(204, loads(), "syntactic");
    repo.b(205, reference(load(), "syntax"));
    repo.answers(json!({"name": "load", "scope": "whole", "complete": false,
        "reasons": ["dynamic_dispatch"], "unresolved": {"sites": [site(204)], "total": 1}}));
    // For `loads` more sites are unresolved than the engine lists.
    repo.b(206, reference(loads(), "syntax"));
    repo.answers(json!({"name": "loads", "scope": "whole", "complete": false,
        "reasons": ["dynamic_dispatch"], "unresolved": {"sites": [site(1)], "total": 40}}));
    // Another declaration of the symbol is right too.
    let mut overload = reference(load(), "syntax");
    overload[0]["also"] = json!([at("a.py", 9, 5)]);
    repo.b(207, overload);
    repo.reports(207, at("a.py", 9, 5), "syntactic");
    let expected = |all: &[(&str, u64)]| -> BTreeMap<String, u64> {
        all.iter().map(|(name, n)| (name.to_string(), *n)).collect()
    };
    let all = [
        ("found", 3),
        ("inferred", 1),
        ("overclaimed", 1),
        ("missed_disclosed", 1),
        ("missed_silent", 1),
        ("missed_not_known", 1),
    ];
    let report = run(&repos);
    assert_eq!(found(&report, "b", "strict", "all"), expected(&all));
    let syntax = [
        ("found", 3),
        ("missed_disclosed", 1),
        ("missed_silent", 1),
        ("missed_not_known", 1),
    ];
    assert_eq!(
        found(&report, "b", "strict", "need_only_syntax"),
        expected(&syntax)
    );
    let share = &report["result"]["b"]["readings"]["strict"]["found"];
    assert_eq!(
        [
            &share["repositories"][0]["count"],
            &share["repositories"][0]["of"]
        ],
        [3, 8]
    );

    // The same misses, but the engine calls its answer about `load` complete.
    repos[0].complete.clear();
    repos[0].answers(
        json!({"name": "load", "scope": "whole", "complete": true, "reasons": [],
        "definition": load(), "uses": []}),
    );
    let report = run(&repos);
    let found = found(&report, "b", "strict", "all");
    assert_eq!(found["missed_claimed_complete"], 2);
    // Both are missing from one answer.
    assert!(says(
        &report,
        "whole repository: not met. Complete answers about references that lack a use which \
         another sample labelled: 1."
    ));
    // It has no answer about `loads` at all.
    assert_eq!(found["missed_silent"], 1);
}

#[test]
fn exp_acc_002_a_reference_that_only_one_reader_sees_is_not_found() {
    let mut repos = pair();
    let repo = &mut repos[0];
    repo.b(201, reference(load(), "syntax"));
    repo.second_reader(201, json!([{"role": "local"}]));
    repo.reports(201, load(), "syntactic");
    repo.b(202, json!([{"role": "local"}]));
    repo.second_reader(202, reference(load(), "syntax"));
    repo.reports(202, load(), "syntactic");
    let report = run(&repos);
    let count = |reading: &str| found(&report, "b", reading, "all");
    assert_eq!(
        count("strict"),
        BTreeMap::from([("disputed".to_string(), 2)])
    );
    assert_eq!(
        count("reader_1"),
        BTreeMap::from([("found".to_string(), 1)])
    );
    assert_eq!(
        count("reader_2"),
        BTreeMap::from([("found".to_string(), 1)])
    );
    assert!(count("without_disputed").is_empty());
}

#[test]
fn exp_acc_002_a_unit_that_no_longer_qualifies_leaves_the_count() {
    let mut repos = pair();
    let repo = &mut repos[0];
    repo.b(201, reference(load(), "syntax"));
    repo.b(202, reference(load(), "syntax"));
    repo.corrected.units.insert(202, json!([{"role": "local"}]));
    let report = run(&repos);
    let of = |which: &str| report[which]["b"]["readings"]["strict"].clone();
    assert_eq!(of("result")["found"]["repositories"][0]["of"], 2);
    let after = of("result_after_corrections");
    assert_eq!(after["found"]["repositories"][0]["of"], 1);
    assert_eq!(after["repositories"][0]["taken_out_by_corrections"], 1);
}

#[test]
fn exp_acc_001_definitions_that_were_found_or_missed() {
    let mut repos = pair();
    let repo = &mut repos[0];
    let lines = [
        (301, vec![load()], "syntax"),
        (302, vec![loads()], "syntax"),
        (303, vec![at("a.py", 3, 5), at("a.py", 3, 9)], "syntax"),
        (304, vec![at("a.py", 4, 5)], "expansion"),
    ];
    for (unit, places, requires) in lines {
        let mut defines = Vec::new();
        for mut place in places {
            place["requires"] = json!(requires);
            defines.push(place);
        }
        repo.sealed["units"][format!("{unit:06}")] =
            json!({"path": "a.py", "line": 1, "column": 0, "disputed": null, "defines": defines});
        repo.sealed["c"].as_array_mut().unwrap().push(json!(unit));
    }
    // `loads` is missing, and one of two on a line is not enough.
    for (place, evidence) in [
        (load(), "syntactic"),
        (at("a.py", 3, 5), "syntactic"),
        (at("a.py", 4, 5), "inferred"),
    ] {
        let line =
            json!({"name": "x", "definition": place, "kind": "function", "evidence": evidence});
        writeln!(repo.definitions, "{line}").unwrap();
    }
    let report = run(&repos);
    let found = found(&report, "c", "strict", "all");
    let expected = [("found", 1), ("inferred", 1), ("missed_silent", 2)];
    assert_eq!(
        found,
        expected.map(|(name, n)| (name.to_string(), n)).into()
    );
    let own = &report["result"]["c"]["readings"]["strict"]["repositories"][0];
    assert_eq!(own["with_several"], 1);
    assert_eq!(own["need_only_syntax"]["inferred"], 0);
}

#[test]
fn exp_acc_005_ten_true_complete_claims_are_shown_with_their_bound() {
    let mut repos = pair();
    for repo in &mut repos {
        for number in 1..=5 {
            repo.d(number, &[10, 11], &[10, 11]);
        }
        // Nothing uses it, so the claim cannot be false and is no test.
        repo.d(6, &[], &[]);
    }
    let report = run(&repos);
    let whole = &report["result"]["d"]["whole"];
    assert_eq!(whole["result"], "met");
    let own = &whole["readings"]["strict"]["repositories"][0];
    assert_eq!(
        [&own["asked"], &own["a_test"], &own["complete_but_no_test"]],
        [6, 5, 1]
    );
    let sentence = "10 complete claims about references were a test: none of 10 false, up to 26% \
                    possible. This covers only names with one definition in the repository.";
    assert!(says(&report, sentence), "{:?}", headline(&report));
    // One fewer in one of them is not shown.
    repos[1].sealed["d"].as_array_mut().unwrap().remove(0);
    let report = run(&repos);
    assert_eq!(report["result"]["d"]["whole"]["result"], "not shown");
    assert!(says(&report, "none of 9 false, up to 29% possible"));
}

#[test]
fn exp_acc_005_one_use_left_out_fails_the_floor() {
    let mut repos = pair();
    for repo in &mut repos {
        for number in 1..=5 {
            repo.d(number, &[10, 11], &[10, 11]);
        }
    }
    repos[1].d(6, &[10, 11, 12], &[10, 11, 13]);
    let report = run(&repos);
    let whole = &report["result"]["d"]["whole"];
    assert_eq!(whole["result"], "not met");
    let strict = &whole["readings"]["strict"];
    assert_eq!(strict["repositories"][1]["left_something_out"], 1);
    assert_eq!(strict["repositories"][1]["uses_without_a_label"], 1);
    let share = &strict["left_something_out_of_complete_claims"];
    assert_eq!(share["language"]["share"], 0.0833);
    assert_eq!(share["language"]["kind"], "average of the ends");
    assert!(says(
        &report,
        "1 of 11 complete claims about references left something out."
    ));
    assert!(says(
        &report,
        "The floor for false completeness is not met."
    ));
}

#[test]
fn exp_acc_005_a_complete_claim_has_to_hold_what_either_reader_lists() {
    let mut repos = pair();
    for repo in &mut repos {
        for number in 1..=5 {
            repo.d(number, &[10], &[10]);
        }
    }
    // The second reader finds no use of one, so it is no test.
    repos[0].sealed["d"][0]["disputed"] = json!([]);
    let report = run(&repos);
    let whole = &report["result"]["d"]["whole"];
    assert_eq!(whole["result"], "not shown");
    let strict = &whole["readings"]["strict"]["repositories"][0];
    assert_eq!([&strict["a_test"], &strict["complete_but_no_test"]], [4, 1]);
    assert_eq!(whole["readings"]["reader_1"]["result"], "met");
    // Here they find one more.
    repos[0].sealed["d"][0]["disputed"] = json!([used(10), used(12)]);
    let report = run(&repos);
    let whole = &report["result"]["d"]["whole"];
    assert_eq!(whole["result"], "not met");
    let strict = &whole["readings"]["strict"]["repositories"][0];
    assert_eq!(
        [
            &strict["left_something_out"],
            &strict["proven_false_by_another_sample"]
        ],
        [1, 0]
    );
    assert_eq!(whole["readings"]["reader_1"]["result"], "met");
    assert_eq!(
        whole["readings"]["without_disputed"]["repositories"][0]["asked"],
        4
    );
    // Read again after scoring, the first reader was right.
    repos[0].corrected.whole.insert(1, json!([used(10)]));
    let report = run(&repos);
    let after = &report["result_after_corrections"]["d"]["whole"];
    assert_eq!(after["result"], "met");
    let without = &after["readings"]["without_disputed"]["repositories"][0];
    assert_eq!(without["asked"], 4);
    assert!(says(
        &report,
        "Met only because of corrections: complete answers in whole repositories."
    ));
}

#[test]
fn exp_acc_005_a_copy_does_not_have_to_hold_what_it_lacks() {
    let mut repos = pair();
    for repo in &mut repos {
        repo.sealed["not_in_the_copy"] = json!({"page.html": "file", "x.bin": "file", "l": "link"});
        for number in 1..=5 {
            // Two of the uses are in a file that the copy lacks, and behind one.
            repo.d(number, &[10], &[10]);
            let uses = repo.sealed["d"][number - 1]["uses"].as_array_mut().unwrap();
            let mut page = used(1);
            page["path"] = json!("page.html");
            let mut via = used(20);
            via["via"] = json!("page.html");
            uses.extend([page, via]);
        }
        // In the whole repository the engine calls none of them complete.
        let text = std::mem::take(&mut repo.complete);
        for line in text.lines() {
            let mut answer: Value = serde_json::from_str(line).unwrap();
            if answer["scope"] == "whole" {
                answer["complete"] = json!(false);
                answer["reasons"] = json!(["unsupported_language"]);
            }
            writeln!(repo.complete, "{answer}").unwrap();
        }
    }
    let report = run(&repos);
    let d = &report["result"]["d"];
    assert_eq!(
        [&d["whole"]["result"], &d["copy"]["result"]],
        ["not shown", "met"]
    );
    let own = &d["whole"]["readings"]["strict"]["repositories"][0];
    assert_eq!(own["why_partial"], json!({"unsupported_language": 5}));
    assert_eq!(
        d["copy"]["readings"]["strict"]["uses_that_the_copy_cannot_link"],
        json!([5, 5])
    );
    assert!(says(&report, "in the whole repository: not shown. Not tested: no answer about references claimed to be complete."));
    assert!(says(
        &report,
        "in a copy with only the files zexplore can read: met."
    ));
    assert!(says(&report, "shown only where every file can be read."));
    assert!(says(
        &report,
        "A copy is an easier case than what a user has."
    ));
    let files = &report["files_left_out"][0]["not_in_the_copy"];
    assert_eq!(files, &json!({"file": 2, "link": 1}));
}

#[test]
fn exp_acc_005_answers_in_a_folder_have_a_result_of_their_own() {
    let mut repos = pair();
    for repo in &mut repos {
        for _ in 0..5 {
            repo.e(json!([used(10)]), &[10]);
        }
        repo.sealed["e"]["asked"] = json!(20);
        repo.sealed["e"]["complete"] = json!(8);
    }
    let report = run(&repos);
    let e = &report["result"]["e"];
    assert_eq!(e["result"], "met");
    assert_eq!(e["all_questions"][0]["share_complete"], 0.4);
    let own = &e["readings"]["strict"]["repositories"][0];
    assert_eq!([&own["a_test"], &own["used_outside_its_file"]], [5, 5]);
    assert!(says(
        &report,
        "in one folder and never in the repository: met. 10 complete claims"
    ));
    // The second reader says that no symbol is there, so this one is no test.
    repos[0].sealed["e"]["answers"][0]["disputed"] = Value::Null;
    let report = run(&repos);
    let e = &report["result"]["e"];
    assert_eq!(e["result"], "not shown");
    assert_eq!(
        e["readings"]["strict"]["repositories"][0]["without_a_measured_symbol"],
        1
    );
    // A false one fails the floor, though D has nothing to show.
    repos[1].e(json!([used(10), used(11)]), &[10]);
    let report = run(&repos);
    assert_eq!(report["result"]["e"]["result"], "not met");
    assert!(says(
        &report,
        "The floor for false completeness is not met."
    ));
    // Unless the label was wrong. The sixth answer has the number 6.
    repos[1].corrected.folders.insert(6, json!([used(10)]));
    let report = run(&repos);
    assert_eq!(
        report["result_after_corrections"]["e"]["result"],
        "not shown"
    );
}

#[test]
fn exp_acc_005_rust_has_a_sentence_and_no_result() {
    let mut repos = pair();
    for repo in &mut repos {
        repo.sealed["language"] = json!("rust");
        repo.sealed["d"] = Value::Null;
        repo.sealed["e"] = Value::Null;
    }
    let report = run(&repos);
    let line = "Complete answers about references: not tested, because the engine never gives one.";
    assert_eq!(headline(&report)[1..], [line]);
    assert_eq!(
        [&report["result"]["d"], &report["result"]["e"]],
        [line, line]
    );
}

#[test]
fn exp_acc_001_two_repositories_of_one_language_are_needed() {
    let mut repos = pair();
    repos[1].sealed["language"] = json!("rust");
    assert!(score(repos.each_ref().map(Repo::input)).is_err());
    let mut repos = pair();
    repos[1].sealed["url"] = json!("one");
    assert!(score(repos.each_ref().map(Repo::input)).is_err());
    // An error about the engine's files gives the line and nothing from it.
    let mut repos = pair();
    repos[0].reported = "{\"site\": \"secret.py\"}\n".into();
    let error = score(repos.each_ref().map(Repo::input)).unwrap_err();
    assert_eq!(error, "reported.jsonl: line 1: not a valid entry");
}

const SOURCE: &str = "def load(): pass\ndef loads(): load()\ndef main(): loads()\n";

/// A sealed repository with one reported reference, drawn 77 times. `load` is called in line 2,
/// and `loads` in line 3.
fn sealed(name: &str) -> Fixture {
    let f = Fixture::with(name, false, &[("main.py", SOURCE.as_bytes())]);
    seal(&f, ("main.py", 1, 5));
    f
}

/// Labels it. The engine gives this target for the call in line 2.
fn seal(f: &Fixture, target: (&str, usize, usize)) {
    seal_with(f, ("main.py", 2, 14), target);
}

fn seal_with(f: &Fixture, site: (&str, usize, usize), target: (&str, usize, usize)) {
    f.batches(json!([{"pairs": 385, "names": 99, "lines": 99}]));
    f.put("reported.jsonl", &reported(site, target, false));
    f.ok(&["units"]);
    let labels: BTreeMap<&str, &str> = [
        ("main.py:1", "defines load"),
        ("main.py:2", "defines loads"),
        ("main.py:3", "defines main"),
        ("main.py:1:5", "definition"),
        ("main.py:2:5", "definition"),
        ("main.py:3:5", "definition"),
        ("main.py:2:14", "calls main.py:1 syntax"),
        ("main.py:3:13", "calls main.py:2 loads syntax"),
    ]
    .into();
    let units = f.numbers("units-1").into_iter();
    let label = |place: &str| labels.get(place).copied().unwrap_or("none");
    let settled = units.map(|(place, number)| format!("{number} {}\n", label(&place)));
    f.put("settled.txt", &settled.collect::<String>());
    f.agree();
    assert!(f.ok(&["next"]).starts_with("Whole answers are needed"));
    let whole = f.numbers("whole").into_iter().map(|(place, number)| {
        let number = number.split(' ').next().unwrap();
        match place.as_str() {
            "main.py:1:5" => format!("{number} site main.py:2 calls\n{number} end\n"),
            "main.py:2:5" => format!("{number} site main.py:3 calls\n{number} end\n"),
            _ => format!("{number} end\n"),
        }
    });
    f.put("whole-first.txt", &whole.collect::<String>());
    f.finish();
}

fn number_of(f: &Fixture, sheet: &str, place: &str) -> String {
    f.numbers(sheet)[place]
        .split(' ')
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn exp_acc_001_from_the_sealed_labels_to_the_report() {
    let f = sealed("score");
    let place = |line: usize, column: usize| at("main.py", line, column);
    let answer = |name: &str, definition: Value, uses: Value| {
        let mut line = json!({"name": name, "scope": "whole", "operation": "references",
            "complete": true, "reasons": [], "definition": definition, "uses": uses});
        let whole = line.to_string();
        line["scope"] = json!("copy");
        format!("{whole}\n{line}\n")
    };
    // The answer about `loads` leaves out its only use, and `main` is found nowhere.
    let complete = [
        answer("load", place(1, 5), json!([place(2, 14)])),
        answer("loads", place(2, 5), json!([])),
        answer("main", place(3, 5), json!([])),
    ];
    let definition = |line: usize| {
        let place = place(line, 5);
        json!({"name": "x", "definition": place, "kind": "function", "evidence": "syntactic"})
    };
    f.engine(
        &complete.concat(),
        &format!("{}\n{}\n", definition(1), definition(2)),
    );
    let twin = f.twin();
    let twin = twin.to_str().unwrap();
    let score = || -> Value { serde_json::from_str(&f.ok(&["score", twin])).unwrap() };
    let report = score();
    let a = &report["result"]["a"]["readings"]["strict"]["repositories"][1];
    assert_eq!([&a["right"], &a["wrong"]], [77, 0]);
    let b = found(&report, "b", "strict", "all");
    let expected = [("found", 1), ("missed_claimed_complete", 1)];
    assert_eq!(b, expected.map(|(name, n)| (name.to_string(), n)).into());
    let c = found(&report, "c", "strict", "all");
    let expected = [("found", 2), ("missed_silent", 1)];
    assert_eq!(c, expected.map(|(name, n)| (name.to_string(), n)).into());
    let d = &report["result"]["d"]["whole"]["readings"]["strict"]["repositories"][0];
    assert_eq!(
        [&d["asked"], &d["a_test"], &d["left_something_out"]],
        [3, 2, 1]
    );
    assert_eq!(report["sources"][0]["engine_commit"], "0123abcd");
    assert_eq!(report["result"]["d"]["whole"]["result"], "not met");

    // The check after scoring reads two sources again.
    let site = number_of(&f, "units-1", "main.py:2:14");
    f.put(
        "corrected.txt",
        &format!("{site} load calls main.py:1 types\n"),
    );
    let unit = number_of(&f, "whole", "main.py:2:5");
    f.put("whole-corrected.txt", &format!("{unit} end\n"));
    let report = score();
    let after = &report["result_after_corrections"];
    let a = &after["a"]["readings"]["strict"]["repositories"];
    assert_eq!([&a[0]["overclaimed"], &a[1]["overclaimed"]], [77, 0]);
    let d = &after["d"]["whole"]["readings"]["strict"]["repositories"];
    assert_eq!(
        [&d[0]["left_something_out"], &d[1]["left_something_out"]],
        [0, 1]
    );
    assert_eq!(report["corrections"][0].as_array().unwrap().len(), 2);
    // A label for something that was never asked.
    f.put("whole-corrected.txt", "99 end\n");
    let refused = f.run(&["score", twin]).unwrap_err();
    assert_eq!(
        refused,
        "repository 1: whole-corrected.txt:\n  unit 99: not a valid entry"
    );
}

#[test]
fn exp_acc_001_only_the_output_that_the_labels_came_from_is_scored() {
    let f = sealed("score-files");
    f.engine("", "");
    let twin = f.twin();
    let twin_folder = twin.clone();
    let twin = twin.to_str().unwrap();
    f.ok(&["score", twin]);
    // One byte more in a file that the engine wrote.
    f.put("complete.jsonl", "\n");
    let refused = f.run(&["score", twin]).unwrap_err();
    let expected = "repository 1: complete.jsonl is not the file that run.json names";
    assert_eq!(refused, expected);
    f.engine("", "");
    // Another engine for the second repository.
    let run = f.get("run.json").replace("0123abcd", "ffff");
    std::fs::write(twin_folder.join("run.json"), run).unwrap();
    let refused = f.run(&["score", twin]).unwrap_err();
    assert_eq!(
        refused,
        "the two repositories were read by different engines"
    );
    // The labels of another draw.
    let mut draw = f.json("draw.json");
    draw["seed"] = json!("11");
    f.put("draw.json", &draw.to_string());
    let refused = f.run(&["score", twin]).unwrap_err();
    assert_eq!(refused, "repository 1: sealed.json belongs to another draw");
    draw["seed"] = json!("00ff");
    f.put("draw.json", &draw.to_string());
    // If the engine failed, there is no output to compare.
    std::fs::remove_file(f.folder().join("run.json")).unwrap();
    f.put("failed.txt", "it ran out of memory\n");
    let report: Value = serde_json::from_str(&f.ok(&["score", twin])).unwrap();
    assert_eq!(report["result"]["a"]["result"], "undetermined");
    assert_eq!(report["sources"][0]["failed"], "it ran out of memory");
}

/// How many wrong and how many right answers of each kind are read again in each repository.
fn chosen(repos: &[Repo; 2], all: bool) -> [BTreeMap<(Kind, bool), usize>; 2] {
    let both = read(repos.each_ref().map(Repo::input)).unwrap();
    choose(&both, all).unwrap().answers.map(|answers| {
        let mut count = BTreeMap::new();
        for answer in answers {
            *count.entry((answer.part, answer.bad)).or_default() += 1;
        }
        count
    })
}

fn sum(both: &[BTreeMap<(Kind, bool), usize>; 2], bad: bool) -> usize {
    let own = both.iter().flatten().filter(|((_, b), _)| *b == bad);
    own.map(|(_, count)| count).sum()
}

#[test]
fn exp_acc_001_bad_answers_and_as_many_right_ones_are_read_again() {
    let mut repos = pair();
    let both = chosen(&repos, false);
    assert_eq!([sum(&both, true), sum(&both, false)], [0, 20]);
    // From both repositories, though the draw decides how many.
    assert!(both.iter().all(|own| own[&(Kind::Unit, false)] > 2));

    // Wrong by one of the readers alone, too much evidence, and one that is drawn twice.
    repos[0].second_reader(1, reference(loads(), "syntax"));
    repos[0].unit(2, reference(load(), "types"));
    repos[0].draw(3, loads(), "syntactic", right());
    let twice = repos[0].sealed["a"]["draws"][76].clone();
    let draws = repos[0].sealed["a"]["draws"].as_array_mut().unwrap();
    draws.push(twice);
    // One that does not count has no grade.
    repos[0].draw(150, load(), "syntactic", left_out());
    repos[0].unit(150, alias(load()));
    // Complete answers: one leaves something out in the copy alone, one in a folder.
    repos[1].d(1, &[10], &[10]);
    repos[1].complete = repos[1].complete.replacen("\"line\":10", "\"line\":11", 2);
    let first = repos[1]
        .complete
        .lines()
        .next()
        .unwrap()
        .replace(":11", ":10");
    let second = repos[1].complete.lines().nth(1).unwrap().to_string();
    repos[1].complete = format!("{first}\n{second}\n");
    repos[1].e(json!([used(10), used(11)]), &[10]);
    repos[1].e(json!([used(10)]), &[10]);
    let both = chosen(&repos, false);
    assert_eq!(both[0][&(Kind::Unit, true)], 3);
    assert_eq!(both[1].get(&(Kind::Unit, true)), None);
    assert_eq!(both[1][&(Kind::Whole, true)], 1);
    assert_eq!(both[1][&(Kind::Folder, true)], 1);
    assert_eq!(sum(&both, false), 20);

    // More bad ones ask for more right ones.
    for unit in 4..=30 {
        repos[0].draw(unit, loads(), "syntactic", right());
    }
    let both = chosen(&repos, false);
    assert_eq!([sum(&both, true), sum(&both, false)], [32, 32]);
    // And if a label behind a right one was wrong, all of A.
    let both = chosen(&repos, true);
    assert_eq!(
        both[0][&(Kind::Unit, true)] + both[0][&(Kind::Unit, false)],
        77
    );
    assert_eq!(both[1][&(Kind::Unit, false)], 77);
}

#[test]
fn exp_acc_001_a_wrong_label_behind_a_right_answer_is_in_the_headline() {
    let mut repos = pair();
    for unit in 1..=77 {
        repos[1]
            .corrected
            .units
            .insert(unit, reference(load(), "syntax"));
    }
    let report = run(&repos);
    let again = &report["read_again"];
    assert_eq!(
        [
            &again["wrong_or_overclaimed"],
            &again["right"],
            &again["right_asked_for"]
        ],
        [0, 20, 20]
    );
    assert!(again["wrong_labels_behind_right_answers"].as_u64().unwrap() > 0);
    assert!(says(&report, "so all of A is read again in this language."));
    assert!(!says(&run(&pair()), "all of A is read again"));
    // A wrong label behind a wrong answer is no reason for that.
    let mut repos = pair();
    repos[0].draw(1, loads(), "syntactic", right());
    repos[0]
        .corrected
        .units
        .insert(1, reference(loads(), "syntax"));
    let report = run(&repos);
    assert_eq!(report["read_again"]["wrong_labels_behind_bad_answers"], 1);
    assert!(!says(&report, "all of A is read again"));
}

#[test]
fn exp_acc_001_the_sheets_do_not_say_which_target_is_whose() {
    let f = Fixture::with("again", false, &[("main.py", SOURCE.as_bytes())]);
    seal(&f, ("main.py", 2, 5));
    let place = |line: usize, column: usize| at("main.py", line, column);
    let answer = json!({"name": "load", "scope": "whole", "operation": "references",
        "complete": true, "reasons": [], "definition": place(1, 5), "uses": [place(3, 13)]});
    f.engine(&format!("{answer}\n"), "");
    let twin = f.twin();
    let said = f.ok(&["again", twin.to_str().unwrap()]);
    // One site and one whole answer in each. The answer about them stays out of the message.
    assert!(said.starts_with("4 answers are read again"), "{said}");
    let site = number_of(&f, "units-1", "main.py:2:14");
    let sheet = f.get("sheets/again.txt");
    let entry: Vec<&str> = sheet.lines().collect();
    assert_eq!(entry[0], format!("{site} main.py:2:14 load"));
    assert_eq!(entry[1], "    def loads(): >>load<<()");
    let mut targets = [entry[2], entry[5]];
    targets.sort_unstable();
    let expected = ["  the target is main.py:1:5", "  the target is main.py:2:5"];
    assert_eq!(targets, expected);
    assert_eq!([entry[4], entry[7]], ["  or", "  it needs syntax"]);
    // The label has one site and the engine another one.
    let sheet = f.get("sheets/again-whole.txt");
    let unit = number_of(&f, "whole", "main.py:1:5");
    let expected = format!(
        "{unit} main.py:1:5\n    def >>load<<(): pass\n  in some lists only:\n  main.py:2:14\n    \
         def loads(): >>load<<()\n  main.py:3:13\n    def main(): >>loads<<()\n"
    );
    assert_eq!(sheet, expected);
    assert_eq!(f.get("sheets/again-folder.txt"), "");
    let other = std::fs::read_to_string(twin.join("sheets/again-whole.txt")).unwrap();
    assert_eq!(other, expected);
    assert!(f.run(&["again", twin.to_str().unwrap(), "some"]).is_err());
}

#[test]
fn exp_acc_001_what_one_result_alone_finds_wrong_is_read_again() {
    // Right by the second reader, wrong by the first one and so in the strict result.
    let mut repos = pair();
    repos[0].unit(1, reference(loads(), "syntax"));
    repos[0].second_reader(1, reference(load(), "syntax"));
    // This one is wrong by the second reader only.
    repos[0].second_reader(2, reference(loads(), "syntax"));
    let bad = |repos: &[Repo; 2], kind: Kind| {
        let both = chosen(repos, false);
        both.map(|own| own.get(&(kind, true)).copied().unwrap_or_default())
    };
    // And this draw is among the first 77 of the second reader only.
    repos[0].draw(150, loads(), "syntactic", right());
    repos[0].unit(150, reference(load(), "syntax"));
    let draws = repos[0].sealed["a"]["draws"].as_array_mut().unwrap();
    let last = draws.last_mut().unwrap();
    last["strict"] = Value::Null;
    last["reader_1"] = Value::Null;
    assert_eq!(bad(&repos, Kind::Unit), [3, 0]);
    // The answer about the copy lacks a use, and the one about the repository has it.
    repos[1].d(301, &[10, 11], &[10, 11]);
    let (whole, copy) = repos[1].complete.split_once('\n').unwrap();
    let copy = copy.replace("\"line\":11", "\"line\":12");
    repos[1].complete = format!("{whole}\n{copy}");
    assert_eq!(bad(&repos, Kind::Whole), [0, 1]);
    // Right ones are also taken from the copy, where more answers are complete.
    let mut repos = pair();
    for repo in &mut repos {
        repo.sealed["a"]["draws"] = json!([]);
        repo.d(301, &[10], &[10]);
        repo.complete = repo
            .complete
            .lines()
            .skip(1)
            .map(|l| format!("{l}\n"))
            .collect();
    }
    let both = chosen(&repos, false);
    assert!(both.iter().all(|own| own[&(Kind::Whole, false)] == 1));
}

#[test]
fn exp_acc_005_the_worst_reading_is_the_one_in_the_headline() {
    // By the first reader one answer is false, and by the second reader two others are. The
    // sentence is that of the strict result, with all three.
    let mut repos = tested();
    let local = || json!([{"role": "local"}]);
    let targets = [(201, load()), (202, loads()), (203, at("a.py", 3, 5))];
    for (at, (unit, target)) in targets.into_iter().enumerate() {
        let name = ["load", "loads", "third"][at];
        repos[0].answers(
            json!({"name": name, "scope": "whole", "complete": true, "reasons": [],
            "definition": target, "uses": (1..=77).map(site).collect::<Vec<_>>()}),
        );
        let own = reference(target, "syntax");
        let (one, two) = if at == 0 {
            (own, local())
        } else {
            (local(), own)
        };
        repos[0].b(unit, one);
        repos[0].second_reader(unit, two);
    }
    let report = run(&repos);
    assert!(says(
        &report,
        "whole repository: not met. Complete answers about references that lack \
        a use which another sample labelled: 3."
    ));
    let by_one = |reading: &str| {
        report["result"]["d"]["whole"]["readings"][reading]["repositories"][0]
            ["proven_false_by_another_sample"]
            .clone()
    };
    assert_eq!([by_one("reader_1"), by_one("reader_2")], [1, 2]);
}

/// Five complete claims of D in each repository that are a test and hold every use.
fn tested() -> [Repo; 2] {
    let mut repos = pair();
    for repo in &mut repos {
        for number in 301..=305 {
            repo.d(number, &[10], &[10]);
        }
    }
    repos
}

/// The engine's answer about `load`, which it calls complete, with these uses.
fn about_load(repo: &mut Repo, scope: &str, uses: impl Iterator<Item = usize>) {
    let uses: Vec<Value> = uses.map(site).collect();
    repo.answers(
        json!({"name": "load", "scope": scope, "complete": true, "reasons": [],
        "definition": load(), "uses": uses}),
    );
}

fn result<'r>(report: &'r Value, scope: &str) -> &'r str {
    report["result"]["d"][scope]["result"].as_str().unwrap()
}

#[test]
fn exp_acc_005_a_use_that_b_labelled_proves_a_complete_answer_false() {
    let mut repos = tested();
    repos[0].b(201, reference(load(), "syntax"));
    repos[0].reports(201, load(), "syntactic");
    about_load(&mut repos[0], "whole", (1..=77).chain([201]));
    let report = run(&repos);
    assert_eq!(
        [result(&report, "whole"), result(&report, "copy")],
        ["met"; 2]
    );
    // A clean answer that D did not ask about is no test.
    let own = |report: &Value| {
        report["result"]["d"]["whole"]["readings"]["strict"]["repositories"][0].clone()
    };
    assert_eq!([&own(&report)["complete"], &own(&report)["a_test"]], [5, 5]);

    // Now it lacks the use, although the engine reported it in another answer.
    repos[0].complete = repos[0]
        .complete
        .lines()
        .take(10)
        .map(|l| format!("{l}\n"))
        .collect();
    about_load(&mut repos[0], "whole", 1..=77);
    let report = run(&repos);
    assert_eq!(
        [result(&report, "whole"), result(&report, "copy")],
        ["not met", "met"]
    );
    let found = own(&report);
    assert_eq!(
        [
            &found["a_test"],
            &found["left_something_out"],
            &found["proven_false_by_another_sample"]
        ],
        [5, 0, 1]
    );
    assert!(says(
        &report,
        "The floor for false completeness is not met."
    ));
    // The label is read again, and a correction can take the proof away.
    assert_eq!(chosen(&repos, false)[0][&(Kind::Unit, true)], 1);
    repos[0]
        .corrected
        .units
        .insert(201, reference(loads(), "syntax"));
    let report = run(&repos);
    assert_eq!(result(&report, "whole"), "not met");
    assert_eq!(
        report["result_after_corrections"]["d"]["whole"]["result"],
        "met"
    );
    assert!(says(
        &report,
        "Met only because of corrections: complete answers in whole"
    ));
}

#[test]
fn exp_acc_005_one_reader_is_enough_to_prove_an_answer_false() {
    for first in [true, false] {
        let mut repos = tested();
        let local = json!([{"role": "local"}]);
        let (one, two) = (reference(load(), "syntax"), local);
        let (one, two) = if first { (one, two) } else { (two, one) };
        repos[1].b(201, one);
        repos[1].second_reader(201, two);
        about_load(&mut repos[1], "whole", 1..=77);
        let report = run(&repos);
        assert_eq!(result(&report, "whole"), "not met");
        let readings = &report["result"]["d"]["whole"]["readings"];
        let of = |reading: &str| {
            readings[reading]["repositories"][1]["proven_false_by_another_sample"].clone()
        };
        let alone = [u64::from(first), u64::from(!first)];
        assert_eq!(of("strict"), 1);
        assert_eq!([of("reader_1"), of("reader_2")], alone);
        assert_eq!(of("without_disputed"), 0);
    }
}

#[test]
fn exp_acc_005_the_copy_is_undetermined_if_the_use_may_be_linked_elsewhere() {
    let mut repos = tested();
    repos[0].b(201, reference(load(), "syntax"));
    about_load(&mut repos[0], "copy", 1..=77);
    // Nothing is left out of the copy, so the use is there.
    assert_eq!(result(&run(&repos), "copy"), "not met");
    // The label does not say whether the use goes through this file.
    repos[0].sealed["not_in_the_copy"] = json!({"view.vue": "file"});
    let report = run(&repos);
    assert_eq!(
        [result(&report, "whole"), result(&report, "copy")],
        ["met", "undetermined"]
    );
    assert!(says(
        &report,
        "through a file that is not there: 1. That does not meet the floor."
    ));
    // The site itself, or the symbol, is not in the copy.
    for file in ["b.py", "a.py"] {
        let mut repos = tested();
        for repo in &mut repos {
            repo.sealed["d"] = json!([]);
        }
        repos[0].b(201, reference(load(), "syntax"));
        about_load(&mut repos[0], "copy", 1..=77);
        repos[0].sealed["not_in_the_copy"] = json!({file: "not UTF-8"});
        assert_eq!(result(&run(&repos), "copy"), "not shown");
    }
    // A whole answer says how each use is linked, so a proof there is certain. Here E labels a use
    // of `load`, and the answer that lacks it is that of another symbol with this name.
    let mut repos = tested();
    repos[0].sealed["not_in_the_copy"] = json!({"view.vue": "file"});
    repos[0].e(json!([used(400)]), &[400]);
    about_load(&mut repos[0], "copy", 1..=77);
    assert_eq!(result(&run(&repos), "copy"), "not met");
    // What a whole answer proves is not also listed as open.
    repos[0].b(401, reference(load(), "syntax"));
    let report = run(&repos);
    let copy = &report["result"]["d"]["copy"]["readings"]["strict"];
    assert_eq!(copy["perhaps_false_by_another_sample"], json!([0, 0]));
    repos[0].unit(401, json!([{"role": "local"}]));
    let mut linked = used(400);
    linked["via"] = json!("view.vue");
    repos[0].sealed["e"]["answers"][0]["uses"] = json!([linked]);
    assert_eq!(result(&run(&repos), "copy"), "met");
}

#[test]
fn exp_acc_005_a_labelled_use_proves_an_answer_in_a_folder_false() {
    let symbol = at("src/a.py", 1, 5);
    let folder = |uses: &[Value], complete: bool| {
        let mut line = json!({"file": "src/a.py", "name": "load", "operation": "references",
            "symbols": 1, "complete": complete});
        if complete {
            line["definition"] = symbol.clone();
            line["uses"] = json!(uses);
        }
        format!("{line}\n")
    };
    let with = |path: &str, folders: &str| {
        let mut repos = pair();
        repos[0].b(201, reference(symbol.clone(), "syntax"));
        repos[0].sealed["units"]["000201"]["path"] = json!(path);
        repos[0].folders = folders.to_string();
        let report = run(&repos);
        report["result"]["e"]["result"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let used = at("src/deep/b.py", 201, 1);
    assert_eq!(with("src/deep/b.py", &folder(&[], true)), "not met");
    assert_eq!(with("src/deep/b.py", &folder(&[used], true)), "not shown");
    assert_eq!(with("src/deep/b.py", &folder(&[], false)), "not shown");
    // Not in that folder.
    assert_eq!(with("srcs/b.py", &folder(&[], true)), "not shown");
    assert_eq!(with("b.py", &folder(&[], true)), "not shown");
}

#[test]
fn exp_acc_005_an_answer_that_two_samples_prove_false_counts_once() {
    let mut repos = tested();
    // D asks about `load` too, and its label and that of B show different uses.
    repos[0].d(306, &[10, 11], &[10]);
    repos[0].complete = repos[0].complete.replace("name306", "load");
    repos[0].sealed["d"][5]["name"] = json!("load");
    for unit in 1..=77 {
        repos[0].unit(unit, json!([{"role": "local"}]));
    }
    repos[0].b(201, reference(load(), "syntax"));
    let report = run(&repos);
    let own = &report["result"]["d"]["whole"]["readings"]["strict"]["repositories"][0];
    assert_eq!(
        [
            &own["left_something_out"],
            &own["proven_false_by_another_sample"]
        ],
        [1, 0]
    );
    // By the label of B alone it is still false.
    repos[0].sealed["d"][5]["uses"] = json!([used(10)]);
    let report = run(&repos);
    let own = &report["result"]["d"]["whole"]["readings"]["strict"]["repositories"][0];
    assert_eq!(
        [
            &own["left_something_out"],
            &own["proven_false_by_another_sample"]
        ],
        [0, 1]
    );
    assert_eq!(result(&report, "whole"), "not met");
}

#[test]
fn exp_acc_005_a_false_complete_answer_in_rust_is_no_untested_language() {
    let mut repos = pair();
    for repo in &mut repos {
        repo.sealed["language"] = json!("rust");
    }
    assert!(says(
        &run(&repos),
        "not tested, because the engine never gives one"
    ));
    about_load(&mut repos[1], "whole", 1..=76);
    let report = run(&repos);
    assert!(says(
        &report,
        "not met. The engine gave complete answers, and at least 1 of them"
    ));
    assert!(!says(&report, "not tested"));
}

#[test]
fn exp_acc_005_the_sheet_of_a_use_that_proves_an_answer_false_does_not_say_who_missed_it() {
    let f = Fixture::with("proof", false, &[("main.py", SOURCE.as_bytes())]);
    seal(&f, ("main.py", 1, 5));
    let answer = json!({"name": "loads", "scope": "whole", "operation": "references",
        "complete": true, "reasons": [], "definition": at("main.py", 2, 5), "uses": []});
    f.engine(&format!("{answer}\n"), "");
    f.ok(&["again", f.twin().to_str().unwrap()]);
    let site = number_of(&f, "units-1", "main.py:3:13");
    let sheet = f.get("sheets/again.txt");
    let start = sheet.find(&format!("{site} main.py:3:13 loads\n")).unwrap();
    let mut lines: Vec<&str> = sheet[start..].lines().skip(2).take(4).collect();
    lines.sort_unstable();
    let expected = [
        "    def >>loads<<(): load()",
        "  no target",
        "  or",
        "  the target is main.py:2:5",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn exp_acc_005_a_place_that_does_not_exist_is_on_the_sheet_and_stops_nothing() {
    // After the end of the line, after the end of the file, in no file, inside a character, and
    // a whole line, which the engine never means.
    let places = [
        ("main.py", 2, 90),
        ("main.py", 9, 5),
        ("gone.py", 1, 5),
        ("main.py", 4, 4),
        ("main.py", 1, 0),
    ];
    let source = format!("{SOURCE}# \u{e9}\n");
    for (number, (path, line, column)) in places.into_iter().enumerate() {
        let f = Fixture::with(
            &format!("nowhere-{number}"),
            false,
            &[("main.py", source.as_bytes())],
        );
        seal(&f, (path, line, column));
        // The complete answer has the same place among its uses.
        let answer = json!({"name": "load", "scope": "whole", "operation": "references",
            "complete": true, "reasons": [], "definition": at("main.py", 1, 5),
            "uses": [at("main.py", 2, 14), at(path, line, column)]});
        f.engine(&format!("{answer}\n"), "");
        let twin = f.twin();
        f.ok(&["again", twin.to_str().unwrap(), "all"]);
        let shown =
            format!("{path}:{line}:{column}\n    (this place does not exist in the source)\n");
        let sheet = f.get("sheets/again.txt");
        assert!(
            sheet.contains(&format!("  the target is {shown}")),
            "{sheet}"
        );
        let sheet = f.get("sheets/again-whole.txt");
        assert!(
            sheet.contains(&format!("  in some lists only:\n  {shown}")),
            "{sheet}"
        );
        let report: Value =
            serde_json::from_str(&f.ok(&["score", twin.to_str().unwrap()])).unwrap();
        let a = &report["result"]["a"];
        assert_eq!(
            a["says"],
            "Wrong or overclaimed references: not met, 154 of 154, at most 3 allowed."
        );
        let text = report["result"].to_string();
        assert!(text.contains("\"uses_without_a_label\":1"), "{text}");
    }
}

#[test]
fn exp_acc_001_a_site_without_a_column_is_not_the_unit_of_a_line() {
    let f = Fixture::with("no-column", false, &[("main.py", SOURCE.as_bytes())]);
    seal_with(&f, ("main.py", 2, 0), ("main.py", 1, 5));
    let sealed = f.json("sealed.json");
    let draws = sealed["a"]["draws"].as_array().unwrap();
    assert_eq!(draws.len(), 77);
    for draw in draws {
        assert_eq!(draw["unit"], Value::Null);
        assert_eq!(draw["strict"]["wrong"], "a place that does not exist");
    }
}
