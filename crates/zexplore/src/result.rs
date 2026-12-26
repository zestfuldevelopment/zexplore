//! Results. The constructors keep the status, the reasons and an empty answer consistent, so
//! that an unknown answer cannot be reported as a verified "none" (EXP-COV-003).
//!
//! **Not a published contract yet.** The architecture names the parts of a result. The field names
//! and the codes in [`Gap`] are a proposal until the CLI and MCP return them in ZE-M2.
use crate::request::{Part, Refusal, Refused};
use serde::{Deserialize, Deserializer, Serialize};
use zexplore_index::snapshot::Snapshot;
pub use zexplore_syntax::edges::{EdgeKind, Target};
use zexplore_syntax::evidence::{Evidence, EvidenceClass};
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
    /// The other places that declare it, in source order: overload signatures, the other
    /// accessors of a property, and TypeScript declarations that merge. Those directly beside it
    /// are in `citation` too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declarations: Vec<Declaration>,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declaration {
    pub name_at: Position,
    pub citation: Citation,
}

/// One site that names the subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference<T = usize> {
    pub kind: EdgeKind,
    /// The qualified name of the function, method or module that contains the site. It is empty
    /// for the file's own module.
    pub from: String,
    /// Index into the subjects for references, or the target of a call.
    pub to: T,
    pub at: Position,
    pub citation: Citation,
    pub evidence: Evidence,
}

/// A declared call backed by syntax or compiler data is certain. A call
/// through a candidate, or a guess about the target, is only possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    Certain,
    Possible,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSite {
    pub site: Reference<Target>,
    /// The step from the caller to this target, independent of later steps.
    pub certainty: Certainty,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHit {
    pub symbol: Symbol,
    /// Shortest distance, including paths that need a candidate.
    pub depth: u64,
    /// Best path within the request, which can be longer than `depth`.
    pub certainty: Certainty,
    pub class: EvidenceClass,
    pub sites: Vec<CallSite>,
}

pub type Caller = CallHit;
pub type Callee = CallHit;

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
    Callers {
        subjects: Vec<Symbol>,
        callers: Vec<Caller>,
        /// Places that may pass on a value. These are not calls.
        values: Vec<Reference<Target>>,
    },
    Callees {
        subjects: Vec<Symbol>,
        callees: Vec<Callee>,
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
            Answer::Callers { callers, .. } => callers.is_empty(),
            Answer::Callees { callees, .. } => callees.is_empty(),
            Answer::Search { matches } => matches.is_empty(),
        }
    }
}

/// A file that zexplore cannot read as code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsupportedFile {
    pub path: String,
    /// Whether the name is there as a whole word. This can miss one that is written with an escape
    /// or put together at run time. `None` is not searched and is written as `null`.
    pub name_found_as_text: Option<bool>,
}

/// Something that may hide a result. An answer with any of these is partial.
///
/// A list holds the first entries only, and `total` counts all of them in the authorized scope.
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
        /// The exact number of stale paths in scope. Omitted when the count is unknown.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
    },
    /// There is an index under this caller's own name that this version must not touch and cannot
    /// read (EXP-RES-008). No file was compared with it. `version` is its format version, and is
    /// left out if the file is not an index of a known one.
    UnusableIndex {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u32>,
    },
    /// These files were not read, or not searched because of their size or encoding. A submodule is one path here,
    /// because none of its files are indexed. A requested path that is a link, or goes through
    /// one, is here as it was requested, without the link's target.
    /// `total` also counts files that the request leaves out, if a target can depend on them.
    SkippedFiles {
        paths: Vec<String>,
        total: u64,
    },
    /// These files are neither in a supported language nor on the list of data files. They have
    /// their own code, so that a caller sees at once when nothing else is missing.
    UnsupportedFiles {
        /// Those with the name come first.
        files: Vec<UnsupportedFile>,
        total: u64,
        /// How many of all of them contain the name as text, do not contain it, and were not
        /// searched. The list can end before the first file of a kind, so each kind has a number.
        with_name: u64,
        without_name: u64,
        not_searched: u64,
    },
    ParseErrors {
        paths: Vec<String>,
        total: u64,
    },
    /// Macros in these files were not expanded. One can define a name or use the subject without
    /// the index knowing it. Every Rust file counts.
    UnexpandedMacros {
        paths: Vec<String>,
        total: u64,
    },
    /// These files hold no code and contain the subject's name, so they may use it.
    NameInDataFile {
        paths: Vec<String>,
        total: u64,
    },
    /// These sites may reach the subject or define the name: no target was found, or the list of
    /// candidates is incomplete. Evaluated code and computed imports count too.
    UnresolvedSites {
        sites: Vec<TextMatch>,
        total: u64,
    },
    /// A module is loaded by a computed name, so any module of the language may be passed on
    /// there, and with it the subject. The list has the places in the requested files, and
    /// `total` counts those elsewhere too.
    ComputedLoad {
        sites: Vec<TextMatch>,
        total: u64,
    },
    /// A member is used by a computed name, as in `obj[key]`, so it may be the subject. The list
    /// has the places in the requested files, and `total` counts those elsewhere too.
    ComputedMember {
        sites: Vec<TextMatch>,
        total: u64,
    },
    /// A search could cross the requested scope boundary. Count distinct
    /// known sites and file-level gaps in the grant. A location may be
    /// unknown. Only calls inside the request can be cited.
    OutsideScope {
        sites: Vec<TextMatch>,
        total: u64,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteCode {
    /// Nothing in scope uses the symbol, and it may still run.
    NotProofOfUnused,
}

/// Something a reader has to know about a complete answer. It is not a gap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub code: NoteCode,
    /// For people. It claims only what the operation looked for.
    pub text: String,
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
    /// The only code of a denied result.
    NotPermitted,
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

/// The version of the result format. What may be added without a new one is in "Reading a result"
/// in docs/architecture.md.
pub const RESULT_VERSION: u32 = 1;

/// Nothing in a result of an unknown version may be interpreted.
fn known_version<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(from)?;
    if version == RESULT_VERSION {
        return Ok(version);
    }
    let text =
        format!("this is version {version} of the result, and only {RESULT_VERSION} is known");
    Err(serde::de::Error::custom(text))
}

/// Reading one refuses every status, code and class that this version does not know. A program
/// that has to go on then needs a more tolerant reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryResult {
    #[serde(deserialize_with = "known_version")]
    pub version: u32,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    pub usage: Usage,
}

impl QueryResult {
    /// An answer from one snapshot, or from none if there is no usable index or the check of the
    /// files stopped at its limit. It is complete only if nothing may be missing. References and call queries need exactly one subject. This adds
    /// that gap itself. If a file changed, a limit ended the work or the index could not be used,
    /// no subject in the answer does not mean that no symbol has the name.
    pub fn answered(
        request_id: String,
        correlation_id: Option<String>,
        snapshot: impl Into<Option<Snapshot>>,
        answer: Answer,
        mut reasons: Vec<Gap>,
        usage: Usage,
    ) -> QueryResult {
        if let Answer::References { subjects, .. }
        | Answer::Callers { subjects, .. }
        | Answer::Callees { subjects, .. } = &answer
        {
            let unsure = |gap: &Gap| {
                matches!(
                    gap,
                    Gap::StaleFiles { .. } | Gap::UnusableIndex { .. } | Gap::LimitReached { .. }
                )
            };
            let gap = match subjects.len() {
                0 if reasons.iter().any(unsure) => None,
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
        let mut notes = vec![];
        let uses = match &answer {
            Answer::References { .. } => Some("references"),
            Answer::Callers { .. } => Some("callers"),
            _ => None,
        };
        if complete
            && answer.is_empty()
            && let Some(what) = uses
        {
            notes.push(Note {
                code: NoteCode::NotProofOfUnused,
                text: format!("No {what} were found in scope. The symbol may still run."),
            });
        }
        let completeness = Completeness {
            complete,
            reasons,
            empty: answer.is_empty().then_some(empty),
        };
        QueryResult {
            version: RESULT_VERSION,
            request_id,
            correlation_id,
            status,
            failure: None,
            snapshot: snapshot.into(),
            answer: Some(answer),
            completeness: Some(completeness),
            notes,
            usage,
        }
    }

    /// Something went wrong after the request was accepted.
    pub fn failed(
        request_id: String,
        correlation_id: Option<String>,
        code: FailureCode,
        text: String,
        usage: Usage,
    ) -> QueryResult {
        QueryResult {
            version: RESULT_VERSION,
            request_id,
            correlation_id,
            status: Status::Failed,
            failure: Some(Failure {
                code,
                part: None,
                text,
            }),
            snapshot: None,
            answer: None,
            completeness: None,
            notes: vec![],
            usage,
        }
    }

    pub(crate) fn cancelled(
        request_id: String,
        correlation_id: Option<String>,
        usage: Usage,
    ) -> Self {
        Self {
            version: RESULT_VERSION,
            request_id,
            correlation_id,
            status: Status::Cancelled,
            failure: None,
            snapshot: None,
            answer: None,
            completeness: None,
            notes: vec![],
            usage,
        }
    }

    /// A request that was refused before any work, so its usage is zero and not unknown.
    pub fn refused(request_id: String, refusal: Refusal) -> QueryResult {
        let status = match refusal.refused {
            Refused::NotPermitted(_) => Status::Denied,
            Refused::Unsupported(_) | Refused::Invalid(_) => Status::Failed,
        };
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
            Refused::NotPermitted(part) => Failure {
                code: FailureCode::NotPermitted,
                part: Some(part),
                text: "this is outside what the launcher allowed".into(),
            },
        };
        QueryResult {
            version: RESULT_VERSION,
            request_id,
            correlation_id: refusal.correlation_id,
            status,
            failure: Some(failure),
            snapshot: None,
            answer: None,
            completeness: None,
            notes: vec![],
            usage: Usage {
                bytes_read: Some(0),
                wall_ms: Some(0),
            },
        }
    }
}
