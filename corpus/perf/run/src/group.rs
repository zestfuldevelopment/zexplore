//! The group of one answer: the first that fits of failed, wrong, cut short, partial, complete.
use crate::request::Operation;
use crate::scan::Place;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Failed,
    Wrong,
    Cut,
    Partial,
    Complete,
}

impl Group {
    /// Only these count with their time.
    pub fn is_timed(self) -> bool {
        matches!(self, Group::Partial | Group::Complete)
    }
}

/// What a later run is held against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub results: u64,
    pub unresolved: u64,
    pub parse_failures: u64,
}

pub fn seen(_answer: &Value) -> Seen {
    todo!()
}

/// The reason codes of an answer. A limit has its name after a colon.
pub fn codes(_answer: &Value) -> Vec<String> {
    todo!()
}

/// What one answer is judged against.
pub struct Against<'a> {
    pub operation: Operation,
    pub counted: bool,
    /// The places of an independent search, up to the request's limit. Only for `search`.
    pub places: Option<&'a [Place]>,
    /// The same request in the recorded reference run. `None` in the first published run.
    pub reference: Option<Seen>,
}

/// The group, and for a wrong answer why it is one.
pub fn group(_answer: &Value, _against: &Against) -> (Group, Option<String>) {
    todo!()
}
