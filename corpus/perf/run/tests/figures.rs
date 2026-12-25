mod common;
use common::*;
use zexplore_perf::figures::{median, p95};
use zexplore_perf::report::{figures, result};
use zexplore_perf::request::Operation;

/// `timed` answers of 1, 2, 3 ms and so on, and the rest without a time.
fn times(count: usize, timed: usize) -> Vec<Option<f64>> {
    (1..=count)
        .map(|n| (n <= timed).then_some(n as f64))
        .collect()
}

#[test]
fn exp_perf_001_positions_are_those_of_protocol_4_8() {
    assert_eq!(median(&[Some(3.0), Some(1.0), Some(2.0)]), Some(2.0));
    assert_eq!(
        median(&[Some(4.0), Some(1.0), Some(2.0), Some(3.0)]),
        Some(2.5)
    );
    assert_eq!(median(&times(60, 60)), Some(30.5));
    assert_eq!(p95(&times(60, 60)), Some(57.0));
    assert_eq!(p95(&times(20, 20)), Some(19.0));
    assert_eq!(median(&[]), None);
    assert_eq!(p95(&[]), None);
}

#[test]
fn exp_perf_001_an_answer_without_a_time_is_slower_than_every_timed_one() {
    assert_eq!(median(&[None, Some(9.0), Some(1.0)]), Some(9.0));
}

#[test]
fn exp_perf_001_fifty_answers_need_26_timed_for_a_median_and_48_for_a_95th() {
    assert_eq!(median(&times(50, 25)), None);
    assert_eq!(median(&times(50, 26)), Some(25.5));
    assert_eq!(p95(&times(50, 47)), None);
    assert_eq!(p95(&times(50, 48)), Some(48.0));
}

/// Turning any timed answer into a failed one, or into one that skipped a large file, never
/// lowers the median.
#[test]
fn exp_perf_001_losing_an_answer_never_lowers_the_median() {
    let (requests, answers) = set(50);
    let slow = |m: Option<f64>| m.unwrap_or(f64::INFINITY);
    let before = slow(figures(&plain_rows(&requests, &answers)).median);
    let skipped = answer(Operation::Definitions, 1, vec![skipped_large_file()]);
    for worse in [failed(), skipped] {
        for request in &requests {
            let mut changed = answers.clone();
            changed.get_mut(&request.id).unwrap().answer = worse.clone();
            let after = slow(figures(&plain_rows(&requests, &changed)).median);
            assert!(after >= before, "{} made the median {after}", request.id);
        }
        let mut changed = answers.clone();
        let mut last = before;
        for request in &requests {
            changed.get_mut(&request.id).unwrap().answer = worse.clone();
            let after = slow(figures(&plain_rows(&requests, &changed)).median);
            assert!(after >= last);
            last = after;
        }
        assert_eq!(last, f64::INFINITY);
    }
}

#[test]
fn exp_perf_001_fewer_than_50_requests_give_no_result() {
    let (requests, answers) = set(49);
    assert_eq!(result(&plain_rows(&requests, &answers)), Err(49));
    let (requests, answers) = set(50);
    let figures = result(&plain_rows(&requests, &answers)).unwrap();
    assert_eq!((figures.count, figures.median), (50, Some(25.5)));
}
