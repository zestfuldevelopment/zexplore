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
pub fn read(list: &str) -> Result<Vec<Repository>, String> {
    let list: Value = serde_json::from_str(list).map_err(|e| e.to_string())?;
    let repositories = list["repositories"]
        .as_array()
        .ok_or("the list has no repositories")?;
    repositories
        .iter()
        .map(|r| {
            Ok(Repository {
                id: string(r, "id")?,
                warmup: requests(&r["warmup"], false)?,
                timed: requests(&r["timed"], true)?,
            })
        })
        .collect()
}

fn string(of: &Value, field: &str) -> Result<String, String> {
    let found = of[field].as_str();
    found.map(Into::into).ok_or(format!("no {field} in {of}"))
}

/// A timed request says whether it counts and in which stratum it is. A warm-up request has no
/// figures, so it has neither.
fn requests(of: &Value, timed: bool) -> Result<Vec<Request>, String> {
    let requests = of.as_array().ok_or("a repository has no requests")?;
    requests
        .iter()
        .map(|q| {
            let body = q["request"].clone();
            let operation = match body["operation"].as_str() {
                Some("definitions") => Operation::Definitions,
                Some("references") => Operation::References,
                Some("search") => Operation::Search,
                _ => return Err(format!("no known operation in {q}")),
            };
            let (stratum, counted) = if timed {
                let counted = q["counted"].as_bool().ok_or(format!("no counted in {q}"))?;
                (string(q, "stratum")?, counted)
            } else {
                (String::new(), false)
            };
            let id = string(q, "id")?;
            Ok(Request {
                id,
                operation,
                stratum,
                counted,
                body,
            })
        })
        .collect()
}
