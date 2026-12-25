//! The rows and the text of the report for one repository.
use crate::group::{Group, Seen};
use crate::request::Request;
use crate::scan::Place;
use serde_json::Value;
use std::collections::BTreeMap;

/// One timed answer.
#[derive(Clone, Debug)]
pub struct Timed {
    pub ms: f64,
    pub answer: Value,
}

/// Reads the lines `id <tab> ms <tab> answer`.
pub fn answers(_tsv: &str) -> Result<BTreeMap<String, Timed>, String> {
    todo!()
}

#[derive(Clone, Debug)]
pub struct Row {
    pub request: Request,
    pub ms: Option<f64>,
    pub group: Group,
    pub why_wrong: Option<String>,
    pub codes: Vec<String>,
    pub seen: Seen,
    /// Counted by the list and not left out.
    pub counted: bool,
}

/// One row for every timed request of the list. A request without an answer has failed.
pub fn rows(
    _requests: &[Request],
    _answers: &BTreeMap<String, Timed>,
    _searched: &BTreeMap<String, Vec<Place>>,
    _left_out: &BTreeMap<String, String>,
    _reference: Option<&BTreeMap<String, Timed>>,
) -> Result<Vec<Row>, String> {
    todo!()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    pub count: usize,
    pub median: Option<f64>,
    pub p95: Option<f64>,
    /// The slowest answer as it was measured, whatever its group.
    pub max: Option<f64>,
}

pub fn figures<'a>(_rows: impl IntoIterator<Item = &'a Row>) -> Figures {
    todo!()
}

/// The figures of the whole list, or the number that count if it is too small.
pub fn result(_rows: &[Row]) -> Result<Figures, usize> {
    todo!()
}

/// What differs between the answers of two runs of one repository, whatever the timing.
pub fn differences(
    _one: &BTreeMap<String, Timed>,
    _other: &BTreeMap<String, Timed>,
) -> Vec<String> {
    todo!()
}

/// The section of one repository, in Markdown.
pub fn section(
    _repository: &str,
    _rows: &[Row],
    _left_out: &BTreeMap<String, String>,
    _lines: &BTreeMap<String, Vec<crate::leftout::Hit>>,
) -> String {
    todo!()
}

/// The operations whose own median is over 100 ms while that of the whole list is not.
pub fn slow_operations(_rows: &[Row]) -> Vec<(&'static str, f64)> {
    todo!()
}
