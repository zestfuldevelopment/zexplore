//! Reading a request, and refusing one before any work starts (EXP-API-001, EXP-API-002).
//!
//! [`Request`] holds every documented field, so that a request for a later milestone is refused as
//! `unsupported` and not as `invalid`. [`Request::accept`] gives the engine a [`Query`].
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u64 = 1;

/// Reads an optional field that may be absent but not `null`. Otherwise a `null` limit or depth
/// would be ignored without a word.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// A request as sent. An unknown field is refused, because it may be a limit that the caller
/// relies on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub operation: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub target: Option<Target>,
    /// A free-text question, from ZE-M3.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub question: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub depth: Option<u64>,
    /// Paths that narrow the launch grant. Absent means the whole grant.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub scope: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub limits: Option<Limits>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub correlation_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub path: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub text: Option<String>,
}

macro_rules! limits {
    ($($name:ident),*) => {
        /// Every limit is hard. The engine must refuse one that it cannot apply.
        #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct Limits {
            $(#[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
            pub $name: Option<u64>,)*
        }
    };
}
limits!(
    results,
    bytes_read,
    wall_ms,
    input_tokens,
    output_tokens,
    result_tokens,
    reads,
    calls
);

/// The three operations of ZE-M1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    Definitions { name: String, path: Option<String> },
    References { name: String, path: Option<String> },
    Search { text: String },
}

/// A request that may start work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub query: Query,
    pub scope: Option<Vec<String>>,
    pub limits: Limits,
    pub correlation_id: Option<String>,
}

/// The part of a well-formed request that this version does not offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Operation,
    Target,
    Depth,
    Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Unsupported(Part),
    /// What is wrong, for people.
    Invalid(String),
}

/// Why no work started, with the correlation ID to echo if the caller sent a valid one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub refused: Refused,
    pub correlation_id: Option<String>,
}

fn invalid(what: &str) -> Refused {
    Refused::Invalid(what.into())
}

fn is_lowercase_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

impl Request {
    pub fn parse(json: &str) -> Result<Request, Refusal> {
        let refuse = |refused, correlation_id| Refusal {
            refused,
            correlation_id,
        };
        let value: Value = serde_json::from_str(json)
            .map_err(|e| refuse(Refused::Invalid(format!("not JSON: {e}")), None))?;
        // Look at the correlation ID first: every later refusal echoes it, and a malformed one
        // must not reach an error text.
        let correlation_id = match value.get("correlation_id") {
            None => None,
            Some(Value::String(id)) if is_lowercase_uuid(id) => Some(id.clone()),
            Some(_) => {
                let what = invalid("correlation_id is not a lowercase UUID");
                return Err(refuse(what, None));
            }
        };
        // Then the version, because a later one may have fields that this one does not know.
        let refused = match value.get("version").map(Value::as_u64) {
            Some(Some(VERSION)) => match serde_json::from_value(value) {
                Ok(request) => return Ok(request),
                Err(e) => Refused::Invalid(e.to_string()),
            },
            Some(Some(n)) if n > 0 => Refused::Unsupported(Part::Version),
            _ => invalid("version is missing or not a positive whole number"),
        };
        Err(refuse(refused, correlation_id))
    }

    /// Turns the request into work, or says why this version cannot.
    pub fn accept(self) -> Result<Accepted, Refusal> {
        match self.query() {
            Ok(query) => Ok(Accepted {
                query,
                scope: self.scope,
                limits: self.limits.unwrap_or_default(),
                correlation_id: self.correlation_id,
            }),
            Err(refused) => Err(Refusal {
                refused,
                correlation_id: self.correlation_id,
            }),
        }
    }

    fn query(&self) -> Result<Query, Refused> {
        if self.depth == Some(0) {
            return Err(invalid("depth 0 is not a depth"));
        }
        let operation = match (&self.operation, &self.question) {
            (Some(operation), None) => operation.as_str(),
            (None, Some(_)) => return Err(Refused::Unsupported(Part::Operation)),
            _ => return Err(invalid("give either an operation or a question")),
        };
        if !matches!(operation, "definitions" | "references" | "search") {
            return Err(Refused::Unsupported(Part::Operation));
        }
        let target = self
            .target
            .as_ref()
            .ok_or_else(|| invalid("target is missing"))?;
        let query = match (operation, target) {
            (
                "search",
                Target {
                    name: None,
                    path: None,
                    text: Some(text),
                },
            ) => {
                if text.is_empty() || text.contains(['\n', '\r']) {
                    return Err(invalid("target.text is empty or contains a line break"));
                }
                Query::Search { text: text.clone() }
            }
            ("search", _) => return Err(invalid("search takes target.text and nothing else")),
            (
                _,
                Target {
                    name: Some(name),
                    path,
                    text: None,
                },
            ) if !name.is_empty() => {
                let (name, path) = (name.clone(), path.clone());
                if operation == "definitions" {
                    Query::Definitions { name, path }
                } else {
                    Query::References { name, path }
                }
            }
            _ => {
                return Err(invalid(
                    "this operation takes target.name and an optional target.path",
                ));
            }
        };
        if self.depth.is_some() {
            return Err(Refused::Unsupported(Part::Depth));
        }
        Ok(query)
    }
}
