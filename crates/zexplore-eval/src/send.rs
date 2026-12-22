//! The one way to ask a model something without tools or files (EXP-COST-001).
//!
//! The screen and the graders go through it, so every token is counted against
//! the same approved limits. The scheduler implements [`Sender`]. A caller
//! never starts a session itself.

use crate::usage::Cli;

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Unique for each attempt. Letters, digits, '-', '_' and '.'.
    ///
    /// Sending a finished id again with the same request returns the stored
    /// reply and starts nothing. The same id with another request is refused.
    pub id: String,
    pub cli: Cli,
    pub model: String,
    pub effort: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// None if the session ran and the model gave no answer.
    pub answer: Option<String>,
    /// Input and output tokens of the whole session. None is unknown and is
    /// never read as zero: the next request stops until a figure is recorded.
    pub tokens: Option<u64>,
}

/// Why there is no reply. Stop working, and never score this as an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// An approved limit or an account usage limit applies.
    Limit(String),
    /// The session was invalid or contaminated. Its tokens are counted.
    Session(String),
    /// The request or the study is wrong. Nothing was started.
    Refused(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, why) = match self {
            Stop::Limit(why) => ("limit", why),
            Stop::Session(why) => ("session", why),
            Stop::Refused(why) => ("refused", why),
        };
        write!(f, "stopped ({kind}): {why}")
    }
}

pub trait Sender {
    fn send(&mut self, request: &Request) -> Result<Reply, Stop>;
}
