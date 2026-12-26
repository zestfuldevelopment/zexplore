mod common;
use common::*;
use serde_json::json;
use std::collections::BTreeMap;
use zexplore_perf::group::Group;
use zexplore_perf::leftout::{Hit, Kind};
use zexplore_perf::report::*;
use zexplore_perf::request::Operation::{Definitions, References, Search};

fn named(ids: &[&str]) -> BTreeMap<String, String> {
    ids.iter()
        .map(|id| (id.to_string(), "no symbol: `mod x;`".to_string()))
        .collect()
}

#[test]
fn exp_perf_001_a_left_out_or_absent_request_does_not_count() {
    let (mut requests, answers) = set(52);
    requests[0].counted = false;
    let rows = rows(
        &requests,
        &answers,
        &BTreeMap::new(),
        &named(&["q02"]),
        None,
    )
    .unwrap();
    assert_eq!(rows.len(), 52);
    assert_eq!(result(&rows).unwrap().count, 50);
    assert_eq!(result(&rows).unwrap().median, Some(27.5));
}

#[test]
fn exp_perf_001_leaving_out_cannot_take_a_list_below_50() {
    let (requests, answers) = set(50);
    let rows = rows(
        &requests,
        &answers,
        &BTreeMap::new(),
        &named(&["q01"]),
        None,
    )
    .unwrap();
    assert_eq!(result(&rows), Err(49));
}

#[test]
fn exp_perf_001_a_request_without_an_answer_has_failed() {
    let (requests, mut answers) = set(50);
    answers.remove("q07");
    let rows = plain_rows(&requests, &answers);
    assert_eq!((rows[6].group, rows[6].ms), (Group::Failed, None));
    assert_eq!(rows.len(), 50);
}

#[test]
fn exp_perf_001_an_answer_to_no_request_is_refused() {
    let (requests, mut answers) = set(50);
    answers.insert("q99".into(), answers["q01"].clone());
    assert!(
        rows(
            &requests,
            &answers,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None
        )
        .is_err()
    );
    let line = "q01\t1.50\t{\"status\":\"complete\"}\n";
    assert_eq!(zexplore_perf::report::answers(line).unwrap()["q01"].ms, 1.5);
    assert!(zexplore_perf::report::answers(&line.repeat(2)).is_err());
    assert!(zexplore_perf::report::answers("q01\t1.50\n").is_err());
}

#[test]
fn exp_perf_001_a_second_run_is_held_against_the_reference() {
    let (requests, reference) = set(50);
    let mut now = reference.clone();
    now.get_mut("q03").unwrap().answer = answer(Definitions, 1, vec![parse_errors(1)]);
    let rows = rows(
        &requests,
        &now,
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&reference),
    )
    .unwrap();
    assert_eq!(rows[2].group, Group::Wrong);
    assert_eq!(rows.iter().filter(|r| r.group == Group::Wrong).count(), 1);
}

#[test]
fn exp_perf_001_a_difference_between_hosts_is_found_whatever_the_timing() {
    let (_, one) = set(3);
    let mut other = one.clone();
    other.get_mut("q01").unwrap().ms = 900.0;
    other.get_mut("q01").unwrap().answer["usage"] = json!({"wall_ms": 900});
    other.get_mut("q01").unwrap().answer["request_id"] = json!("u");
    assert!(differences(&one, &other).is_empty());
    other.get_mut("q02").unwrap().answer = answer(Definitions, 2, vec![]);
    other.remove("q03");
    let found = differences(&one, &other);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("q02: answer"));
    assert!(found[1].starts_with("q03: "));
}

#[test]
fn exp_perf_001_the_section_names_what_the_reference_asks_for() {
    let (mut requests, mut answers) = set(52);
    requests.push(request("s1", Search));
    requests.push(request("r1", References));
    requests[51].counted = false;
    requests[51].stratum = "definitions-absent".into();
    answers.insert(
        "r1".into(),
        Timed {
            ms: 400.0,
            answer: answer(References, 1, vec![parse_errors(3)]),
        },
    );
    let found = vec![("a.rs".to_string(), 1, 1)];
    answers.insert(
        "s1".into(),
        Timed {
            ms: 2.0,
            answer: answer(Search, 1, vec![]),
        },
    );
    let searched = BTreeMap::from([("s1".to_string(), found)]);
    let left = named(&["q01"]);
    let lines = BTreeMap::from([(
        "q01".to_string(),
        vec![Hit {
            kind: Kind::ModWithoutBody,
            path: "lib.rs".into(),
            line: 4,
            text: "mod x;".into(),
        }],
    )]);
    let rows = rows(&requests, &answers, &searched, &left, None).unwrap();
    let text = section("made-up", &rows, &left, &lines);
    for wanted in [
        "## made-up",
        "median",
        "95th",
        "| references |",
        "| definitions |",
        "| search |",
        "with a folder",
        "without a folder",
        "q01",
        "lib.rs:4",
        "mod x;",
        "q52",
        "parse failures",
        "unresolved references",
        "partial",
    ] {
        assert!(text.contains(wanted), "no {wanted:?} in\n{text}");
    }
    assert_eq!(slow_operations(&rows), [("references", 400.0)]);
}

#[test]
fn exp_perf_001_a_list_too_small_has_no_figures_in_its_section() {
    let (requests, answers) = set(49);
    let rows = plain_rows(&requests, &answers);
    let text = section("made-up", &rows, &BTreeMap::new(), &BTreeMap::new());
    assert!(text.contains("No result: 49 requests count"), "{text}");
    assert!(!text.contains("| definitions |"), "{text}");
}
