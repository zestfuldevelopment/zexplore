//! Median and 95th percentile at the positions of protocol section 4.8.

/// With fewer requests that count, a repository has no result.
pub const FEWEST: usize = 50;

/// Those without a time come last.
fn sorted(times: &[Option<f64>]) -> Vec<Option<f64>> {
    let mut times = times.to_vec();
    let key = |t: &Option<f64>| t.unwrap_or(f64::INFINITY);
    times.sort_by(|a, b| key(a).total_cmp(&key(b)));
    times
}

/// `None` is an answer without a time: failed, wrong or cut short. It counts as slower than every
/// timed answer, and a figure whose position falls on one is `None` too.
pub fn median(times: &[Option<f64>]) -> Option<f64> {
    let times = sorted(times);
    let n = times.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => times[n / 2],
        _ => Some((times[n / 2 - 1]? + times[n / 2]?) / 2.0),
    }
}

pub fn p95(times: &[Option<f64>]) -> Option<f64> {
    let times = sorted(times);
    // The position is the 95th part of 100 of the count, rounded up, from 1.
    let position = (times.len() * 95).div_ceil(100);
    times.get(position.checked_sub(1)?).copied().flatten()
}
