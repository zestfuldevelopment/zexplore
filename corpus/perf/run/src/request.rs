//! The requests of one repository in the frozen list.
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Definitions,
    References,
    Search,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub id: String,
    pub operation: Operation,
    pub stratum: String,
    /// Whether the frozen list counts it. A name that is in no file does not.
    pub counted: bool,
    /// The request as it is sent.
    pub body: Value,
}

pub struct Repository {
    pub id: String,
    pub warmup: Vec<Request>,
    pub timed: Vec<Request>,
}

/// Reads `queries.json`.
pub fn read(_list: &str) -> Result<Vec<Repository>, String> {
    todo!()
}
