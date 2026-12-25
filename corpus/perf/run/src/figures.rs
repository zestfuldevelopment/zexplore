//! Median and 95th percentile at the positions of protocol section 4.8.

/// With fewer requests that count, a repository has no result.
pub const FEWEST: usize = 50;

/// `None` is an answer without a time: failed, wrong or cut short. It counts as slower than every
/// timed answer, and a figure whose position falls on one is `None` too.
pub fn median(_times: &[Option<f64>]) -> Option<f64> {
    todo!()
}

pub fn p95(_times: &[Option<f64>]) -> Option<f64> {
    todo!()
}
