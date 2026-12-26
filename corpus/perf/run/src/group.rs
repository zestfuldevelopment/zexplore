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

pub fn seen(answer: &Value) -> Seen {
    let total = |code: &str| {
        let found = reasons(answer).iter().filter(|r| r["code"] == code);
        found.filter_map(|r| r["total"].as_u64()).sum()
    };
    Seen {
        results: entries(answer).len() as u64,
        unresolved: total("unresolved_sites"),
        parse_failures: total("parse_errors"),
    }
}

/// The reason codes of an answer. A limit has its name after a colon.
pub fn codes(answer: &Value) -> Vec<String> {
    reasons(answer)
        .iter()
        .map(|r| {
            let code = r["code"].as_str().unwrap_or("?");
            match r["limit"].as_str() {
                Some(limit) if code == "limit_reached" => format!("{code}:{limit}"),
                _ => code.into(),
            }
        })
        .collect()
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
pub fn group(answer: &Value, against: &Against) -> (Group, Option<String>) {
    let status = answer["status"].as_str();
    if !matches!(status, Some("complete" | "partial")) {
        return (Group::Failed, None);
    }
    let codes = codes(answer);
    if let Some(why) = wrong(answer, &codes, against) {
        return (Group::Wrong, Some(why));
    }
    let group = if codes.iter().any(|code| is_cut(code)) {
        Group::Cut
    } else if status == Some("partial") || !codes.is_empty() {
        Group::Partial
    } else {
        Group::Complete
    };
    (group, None)
}

fn reasons(answer: &Value) -> &[Value] {
    let reasons = answer["completeness"]["reasons"].as_array();
    reasons.map_or(&[], Vec::as_slice)
}

/// The symbols, sites or matches.
fn entries(answer: &Value) -> &[Value] {
    let found = ["symbols", "sites", "matches"];
    let found = found.iter().find_map(|f| answer["answer"][*f].as_array());
    found.map_or(&[], Vec::as_slice)
}

/// A time or byte limit, a lock, a stale index or a skipped file. The `results` limit is part of
/// the request, so reaching it only makes the answer partial. `skipped_files` does not say why a
/// file was skipped, so each of them counts.
fn is_cut(code: &str) -> bool {
    match code.strip_prefix("limit_reached:") {
        Some(limit) => limit != "results",
        None => matches!(code, "stale_files" | "unusable_index" | "skipped_files"),
    }
}

fn wrong(answer: &Value, codes: &[String], against: &Against) -> Option<String> {
    let now = seen(answer);
    if against.operation == Operation::Search {
        let Some(expected) = against.places else {
            return Some("there is no independent search to compare with".into());
        };
        let place = |m: &Value| {
            let path = m["citation"]["path"].as_str()?.to_string();
            Some((path, m["at"]["line"].as_u64()?, m["at"]["column"].as_u64()?))
        };
        let found: Vec<_> = entries(answer).iter().map(place).collect();
        if !found
            .iter()
            .map(Option::as_ref)
            .eq(expected.iter().map(Some))
        {
            let (found, expected) = (found.len(), expected.len());
            return Some(format!(
                "search differs: {found} places, the independent search has {expected}"
            ));
        }
    } else if against.counted && codes.iter().any(|c| c == "subject_not_found") {
        return Some("subject_not_found".into());
    } else if against.counted && against.operation == Operation::Definitions && now.results == 0 {
        return Some(format!("no definition: {}", codes.join(",")));
    }
    let was = against.reference?;
    let lost = [
        (now.results < was.results, "fewer results"),
        (
            now.unresolved > was.unresolved,
            "more unresolved references",
        ),
        (
            now.parse_failures > was.parse_failures,
            "more parse failures",
        ),
    ];
    let lost: Vec<&str> = lost.iter().filter(|l| l.0).map(|l| l.1).collect();
    (!lost.is_empty()).then(|| format!("{} than in the reference run", lost.join(", ")))
}
