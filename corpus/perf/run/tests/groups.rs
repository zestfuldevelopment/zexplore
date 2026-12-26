mod common;
use common::*;
use serde_json::json;
use zexplore_perf::group::{Against, Group, Seen, codes, group, seen};
use zexplore_perf::request::Operation::{self, Definitions, References, Search};

fn against(operation: Operation) -> Against<'static> {
    Against {
        operation,
        counted: true,
        places: None,
        reference: None,
    }
}

fn of(answer: &serde_json::Value, operation: Operation) -> Group {
    group(answer, &against(operation)).0
}

#[test]
fn exp_perf_001_an_answer_goes_in_the_first_group_that_fits() {
    assert_eq!(of(&failed(), Definitions), Group::Failed);
    for status in ["denied", "cancelled"] {
        assert_eq!(of(&json!({"status": status}), Definitions), Group::Failed);
    }
    assert_eq!(
        of(&answer(Definitions, 1, vec![]), Definitions),
        Group::Complete
    );
    let partial = [
        reason("several_symbols"),
        reason("unresolved_sites"),
        reason("parse_errors"),
        reason("unexpanded_macros"),
        reason("name_in_data_file"),
        reason("unsupported_files"),
        json!({"code": "limit_reached", "limit": "results"}),
    ];
    for why in partial {
        assert_eq!(
            of(&answer(References, 1, vec![why]), References),
            Group::Partial
        );
    }
    let cut = [
        reason("stale_files"),
        reason("unusable_index"),
        skipped_large_file(),
        json!({"code": "limit_reached", "limit": "wall_ms"}),
        json!({"code": "limit_reached", "limit": "bytes"}),
    ];
    for why in cut {
        let answer = answer(
            References,
            1,
            vec![reason("unexpanded_macros"), why.clone()],
        );
        assert_eq!(of(&answer, References), Group::Cut, "{why}");
    }
}

#[test]
fn exp_perf_001_a_wrong_answer_that_is_also_partial_is_wrong() {
    let missed = answer(References, 0, vec![reason("subject_not_found")]);
    let (group, why) = group(&missed, &against(References));
    assert_eq!(group, Group::Wrong);
    assert!(why.unwrap().contains("subject_not_found"));
}

#[test]
fn exp_perf_001_missing_a_symbol_is_wrong_only_where_the_request_counts() {
    let none = answer(Definitions, 0, vec![]);
    assert_eq!(of(&none, Definitions), Group::Wrong);
    let absent = Against {
        counted: false,
        ..against(Definitions)
    };
    assert_eq!(group(&none, &absent).0, Group::Complete);
    // A symbol without any use is an answer.
    assert_eq!(
        of(&answer(References, 0, vec![]), References),
        Group::Complete
    );
}

#[test]
fn exp_perf_001_a_search_that_differs_from_an_independent_one_is_wrong() {
    let found = answer(Search, 2, vec![]);
    let two = vec![("a.rs".to_string(), 1, 1), ("a.rs".to_string(), 1, 1)];
    let same = Against {
        places: Some(&two),
        ..against(Search)
    };
    assert_eq!(group(&found, &same).0, Group::Complete);
    let three = vec![two[0].clone(), two[0].clone(), ("b.rs".to_string(), 1, 1)];
    let more = Against {
        places: Some(&three),
        ..against(Search)
    };
    assert_eq!(group(&found, &more).0, Group::Wrong);
    let elsewhere = vec![two[0].clone(), ("a.rs".to_string(), 2, 1)];
    let other = Against {
        places: Some(&elsewhere),
        ..against(Search)
    };
    assert_eq!(group(&found, &other).0, Group::Wrong);
    // Without a search to hold it against, it cannot pass.
    assert_eq!(group(&found, &against(Search)).0, Group::Wrong);
}

#[test]
fn exp_perf_001_a_second_run_that_loses_something_is_wrong() {
    let was = Seen {
        results: 2,
        unresolved: 3,
        parse_failures: 1,
    };
    let held = Against {
        reference: Some(was),
        ..against(References)
    };
    let now = |results, unresolved: u64, failures| {
        let why = vec![
            json!({"code": "unresolved_sites", "sites": [], "total": unresolved}),
            parse_errors(failures),
        ];
        group(&answer(References, results, why), &held).0
    };
    assert_eq!(now(2, 3, 1), Group::Partial);
    assert_eq!(now(3, 2, 0), Group::Partial);
    assert_eq!(now(1, 3, 1), Group::Wrong);
    assert_eq!(now(2, 4, 1), Group::Wrong);
    assert_eq!(now(2, 3, 2), Group::Wrong);
}

#[test]
fn exp_perf_001_counts_and_reasons_are_read_from_the_answer() {
    let why = vec![
        json!({"code": "limit_reached", "limit": "results"}),
        json!({"code": "unresolved_sites", "sites": [], "total": 7}),
        parse_errors(2),
    ];
    let answer = answer(Search, 4, why);
    assert_eq!(
        seen(&answer),
        Seen {
            results: 4,
            unresolved: 7,
            parse_failures: 2
        }
    );
    assert_eq!(
        codes(&answer),
        ["limit_reached:results", "unresolved_sites", "parse_errors"]
    );
}
