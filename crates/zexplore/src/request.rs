//! Reading a request, and refusing one before any work starts (EXP-API-001, EXP-API-002).
//!
//! [`Request::parse`] knows every documented field, so that a request for a later milestone is
//! refused as `unsupported` and not as `invalid`. [`Request::accept`] gives the engine a [`Query`].
use serde::de::{DeserializeOwned, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use zexplore_index::worktree::{Scope, ScopeError};

pub const VERSION: u64 = 1;

/// Reads an optional field that may be absent but not `null`. Otherwise a `null` limit or depth
/// would be ignored without a word.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Like [`present`], for a struct. Serde would also fill one from an array, by position.
fn object<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    let map = Map::deserialize(deserializer)?;
    T::deserialize(Value::Object(map))
        .map(Some)
        .map_err(D::Error::custom)
}

/// JSON with the path of every field that is repeated in its object. Serde keeps the last one,
/// which could drop a limit without a word.
struct Json {
    value: Value,
    repeated: Vec<String>,
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Json, D::Error> {
        struct Reader;
        fn leaf<E>(value: impl Into<Value>) -> Result<Json, E> {
            Ok(Json {
                value: value.into(),
                repeated: vec![],
            })
        }
        impl<'de> Visitor<'de> for Reader {
            type Value = Json;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<Json, E> {
                leaf(())
            }
            fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
                leaf(v)
            }
            fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
                leaf(v)
            }
            fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
                leaf(v)
            }
            fn visit_f64<E>(self, v: f64) -> Result<Json, E> {
                leaf(v)
            }
            fn visit_str<E>(self, v: &str) -> Result<Json, E> {
                leaf(v)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
                let (mut values, mut repeated) = (vec![], vec![]);
                while let Some(item) = seq.next_element::<Json>()? {
                    repeated.extend(item.repeated.iter().map(|path| format!("[].{path}")));
                    values.push(item.value);
                }
                Ok(Json {
                    value: values.into(),
                    repeated,
                })
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let (mut fields, mut repeated) = (Map::new(), vec![]);
                while let Some((key, item)) = map.next_entry::<String, Json>()? {
                    repeated.extend(item.repeated.iter().map(|path| format!("{key}.{path}")));
                    if fields.insert(key.clone(), item.value).is_some() {
                        repeated.push(key);
                    }
                }
                Ok(Json {
                    value: fields.into(),
                    repeated,
                })
            }
        }
        deserializer.deserialize_any(Reader)
    }
}

/// A request as sent, with its version and correlation ID checked. [`Request::parse`] is the only
/// way to make one, and nothing can change it afterwards. Pass it the text that the caller sent:
/// JSON that was already read into a [`Value`] has lost its repeated fields.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Request(Fields);

/// An unknown field is refused, because it may be a limit that the caller relies on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    version: u64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    operation: Option<String>,
    #[serde(
        default,
        deserialize_with = "object",
        skip_serializing_if = "Option::is_none"
    )]
    target: Option<Target>,
    /// A free-text question, from ZE-M3.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    question: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    depth: Option<u64>,
    /// Paths that narrow the launch grant. Absent means the whole grant.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    scope: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "object",
        skip_serializing_if = "Option::is_none"
    )]
    limits: Option<Limits>,
    /// Which providers may receive data, from ZE-M3.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    destinations: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    correlation_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    name: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    path: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    text: Option<String>,
}

macro_rules! limits {
    ($($name:ident),*) => {
        /// Every limit is hard, so [`Request::accept`] refuses one that this version cannot apply.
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

/// Operations understood by the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    Definitions {
        name: String,
        path: Option<String>,
    },
    References {
        name: String,
        path: Option<String>,
    },
    /// Typed engine query. Wire support follows separately.
    Callers {
        name: String,
        path: Option<String>,
        depth: std::num::NonZeroU64,
    },
    Callees {
        name: String,
        path: Option<String>,
        depth: std::num::NonZeroU64,
    },
    Search {
        text: String,
    },
}

/// A request that may start work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub query: Query,
    pub scope: Option<Vec<String>>,
    /// `results`, `bytes_read` and `wall_ms` can be set.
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
    Limits,
    Destinations,
    Version,
    /// A path outside the grant. Only a denied result has it.
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Unsupported(Part),
    /// What is wrong, for people.
    Invalid(String),
    /// The launcher did not allow this part.
    NotPermitted(Part),
}

/// Why no work started, with the correlation ID to echo if the caller sent a valid one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub refused: Refused,
    pub correlation_id: Option<String>,
}

const PATHS: &str = "a path is not a plain path relative to the repository, or scope is empty";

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
        let Json { value, repeated } = serde_json::from_str(json)
            .map_err(|e| refuse(Refused::Invalid(format!("not JSON: {e}")), None))?;
        let twice = |field: &str| repeated.iter().any(|path| path == field);
        // Look at the correlation ID first: every later refusal echoes it, and a malformed one
        // must not reach an error text. Of two IDs, neither is known to be the right one.
        if twice("correlation_id") {
            return Err(refuse(invalid("correlation_id is repeated"), None));
        }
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
            _ if twice("version") => invalid("version is repeated"),
            Some(Some(VERSION)) => match (repeated.first(), serde_json::from_value(value)) {
                (Some(path), _) => Refused::Invalid(format!("{path} is repeated")),
                (None, Ok(fields)) => return Ok(Request(fields)),
                (None, Err(e)) => Refused::Invalid(e.to_string()),
            },
            Some(Some(n)) if n > 0 => Refused::Unsupported(Part::Version),
            _ => invalid("version is missing or not a positive whole number"),
        };
        Err(refuse(refused, correlation_id))
    }

    /// Turns the request into work, or says why this version cannot or this caller may not.
    ///
    /// It compares the text of each path with the grant and looks nothing up, so a refusal does
    /// not tell whether the path exists (EXP-ISO-001).
    pub fn accept(self, grant: &Scope) -> Result<Accepted, Refusal> {
        let fields = self.0;
        match fields.query(grant) {
            Ok(query) => Ok(Accepted {
                query,
                scope: fields.scope,
                limits: fields.limits.unwrap_or_default(),
                correlation_id: fields.correlation_id,
            }),
            Err(refused) => Err(Refusal {
                refused,
                correlation_id: fields.correlation_id,
            }),
        }
    }
}

impl Fields {
    fn query(&self, grant: &Scope) -> Result<Query, Refused> {
        let outside_grant = self.outside(grant)?;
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
        let limits = self.limits.clone().unwrap_or_default();
        let applied = Limits {
            results: limits.results,
            bytes_read: limits.bytes_read,
            wall_ms: limits.wall_ms,
            ..Limits::default()
        };
        if limits != applied {
            return Err(Refused::Unsupported(Part::Limits));
        }
        // Even an empty list: a caller must not believe that it was checked.
        if self.destinations.is_some() {
            return Err(Refused::Unsupported(Part::Destinations));
        }
        if outside_grant {
            return Err(Refused::NotPermitted(Part::Path));
        }
        Ok(query)
    }

    /// Whether a path is outside the grant. A path that is not a plain relative one is invalid.
    fn outside(&self, grant: &Scope) -> Result<bool, Refused> {
        let defined_in = self.target.as_ref().and_then(|target| target.path.as_ref());
        let defined_in = defined_in.map(std::slice::from_ref);
        let mut outside = false;
        // Every path is checked, so that a malformed one is found behind one outside the grant.
        for paths in [self.scope.as_deref(), defined_in].into_iter().flatten() {
            Scope::paths(paths).map_err(|_| invalid(PATHS))?;
            outside |= matches!(grant.narrow(paths), Err(ScopeError::Denied(_)));
        }
        Ok(outside)
    }
}
