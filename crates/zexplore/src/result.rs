//! Results. The constructors keep the status, the reasons and an empty answer consistent, so
//! that an unknown answer cannot be reported as a verified "none" (EXP-COV-003).
//!
//! **Not a published contract yet.** The architecture names the parts of a result. The field names
//! and the codes in [`Gap`] are a proposal until the CLI and MCP return them in ZE-M2.
use crate::request::{Part, Refusal, Refused};
use serde::{Deserialize, Serialize};
use zexplore_index::snapshot::Snapshot;
use zexplore_syntax::evidence::Evidence;
use zexplore_syntax::facts::{Language, Lines, Position, SymbolKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Complete,
    Partial,
    Cancelled,
    Denied,
    Failed,
}

/// Lines of one file in the snapshot. The path is relative to the repository and uses `/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Citation {
    pub path: String,
    pub lines: Lines,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub language: Language,
    /// Where its name is. Two symbols can share a name, but not this position.
    pub name_at: Position,
    pub citation: Citation,
    pub evidence: Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Calls,
    References,
    Imports,
    ReExports,
    Implements,
}

/// One site that names the subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub kind: EdgeKind,
    /// The qualified name of the function, method or module that contains the site.
    pub from: String,
    /// Index into [`Answer::References::subjects`].
    pub to: usize,
    pub at: Position,
    pub citation: Citation,
    pub evidence: Evidence,
}

/// A text match. It claims nothing about what the text means, so it has no evidence class.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TextMatch {
    pub citation: Citation,
    pub at: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Answer {
    Definitions {
        symbols: Vec<Symbol>,
    },
    References {
        /// Every symbol the name may mean.
        subjects: Vec<Symbol>,
        sites: Vec<Reference>,
    },
    Search {
        matches: Vec<TextMatch>,
    },
}

impl Answer {
    fn is_empty(&self) -> bool {
        match self {
            Answer::Definitions { symbols } => symbols.is_empty(),
            Answer::References { sites, .. } => sites.is_empty(),
            Answer::Search { matches } => matches.is_empty(),
        }
    }
}

/// Something that may hide a result. An answer with any of these is partial.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Gap {
    /// No symbol has the name, so nothing was searched for. It may be misspelled.
    SubjectNotFound,
    /// The name means several symbols, and all of them are in the answer. A definitions answer
    /// does not have this gap: listing them is its purpose.
    SeveralSymbols,
    /// These files changed since they were indexed. `list_complete` is false if there may be more.
    StaleFiles {
        paths: Vec<String>,
        list_complete: bool,
    },
    /// These files were not read, for example because of their size or language. A submodule is
    /// one path here, because none of its files are indexed.
    SkippedFiles {
        paths: Vec<String>,
    },
    ParseErrors {
        paths: Vec<String>,
    },
    /// These sites may reach the subject or define the name: no target was found, or the list of
    /// candidates is incomplete. Evaluated code, computed imports and unexpanded macros count too.
    UnresolvedSites {
        sites: Vec<TextMatch>,
    },
    /// A limit of the request or the launch ended the work.
    LimitReached {
        limit: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Empty {
    Verified,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Completeness {
    pub complete: bool,
    pub reasons: Vec<Gap>,
    /// Present only when the answer is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<Empty>,
}

/// `None` is unknown and is written as `null`, never as zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub bytes_read: Option<u64>,
    pub wall_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    Unsupported,
    Invalid,
    ReadError,
    ProviderError,
    InternalError,
}

/// Clients act on the code. The text is for people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub code: FailureCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryResult {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completeness: Option<Completeness>,
    pub usage: Usage,
}

impl QueryResult {
    /// An answer from one snapshot. It is complete only if nothing may be missing. References are
    /// complete only for exactly one subject, and this adds that gap itself.
    pub fn answered(
        request_id: String,
        correlation_id: Option<String>,
        snapshot: Snapshot,
        answer: Answer,
        mut reasons: Vec<Gap>,
        usage: Usage,
    ) -> QueryResult {
        if let Answer::References { subjects, .. } = &answer {
            let gap = match subjects.len() {
                0 => Some(Gap::SubjectNotFound),
                1 => None,
                _ => Some(Gap::SeveralSymbols),
            };
            reasons.extend(gap.filter(|gap| !reasons.contains(gap)));
        }
        let complete = reasons.is_empty();
        let (status, empty) = if complete {
            (Status::Complete, Empty::Verified)
        } else {
            (Status::Partial, Empty::Unknown)
        };
        let completeness = Completeness {
            complete,
            reasons,
            empty: answer.is_empty().then_some(empty),
        };
        QueryResult {
            request_id,
            correlation_id,
            status,
            failure: None,
            snapshot: Some(snapshot),
            answer: Some(answer),
            completeness: Some(completeness),
            usage,
        }
    }

    /// A request that was refused before any work, so its usage is zero and not unknown.
    pub fn refused(request_id: String, refusal: Refusal) -> QueryResult {
        let failure = match refusal.refused {
            Refused::Unsupported(part) => Failure {
                code: FailureCode::Unsupported,
                part: Some(part),
                text: "this version does not offer it".into(),
            },
            Refused::Invalid(text) => Failure {
                code: FailureCode::Invalid,
                part: None,
                text,
            },
        };
        QueryResult {
            request_id,
            correlation_id: refusal.correlation_id,
            status: Status::Failed,
            failure: Some(failure),
            snapshot: None,
            answer: None,
            completeness: None,
            usage: Usage {
                bytes_read: Some(0),
                wall_ms: Some(0),
            },
        }
    }
}
