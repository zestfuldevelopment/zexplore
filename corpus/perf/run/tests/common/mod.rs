//! Made-up requests and answers.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::collections::BTreeMap;
use zexplore_perf::report::{Row, Timed, rows};
use zexplore_perf::request::{Operation, Request};

pub fn request(id: &str, operation: Operation) -> Request {
    let (name, target) = match operation {
        Operation::Definitions => ("definitions", json!({"name": "thing"})),
        Operation::References => ("references", json!({"name": "thing", "path": "a.rs"})),
        Operation::Search => ("search", json!({"text": "thing"})),
    };
    Request {
        id: id.into(),
        operation,
        stratum: format!("{name}-random"),
        counted: true,
        body: json!({"version": 1, "operation": name, "target": target,
                     "limits": {"results": 200, "wall_ms": 5000}}),
    }
}

/// An answer with `results` entries and these reasons.
pub fn answer(operation: Operation, results: usize, reasons: Vec<Value>) -> Value {
    let status = if reasons.is_empty() {
        "complete"
    } else {
        "partial"
    };
    let entries =
        vec![json!({"at": {"line": 1, "column": 1}, "citation": {"path": "a.rs"}}); results];
    let answer = match operation {
        Operation::Definitions => json!({"operation": "definitions", "symbols": entries}),
        Operation::References => {
            json!({"operation": "references", "subjects": [{}], "sites": entries})
        }
        Operation::Search => json!({"operation": "search", "matches": entries}),
    };
    json!({"version": 1, "status": status, "answer": answer,
           "completeness": {"complete": reasons.is_empty(), "reasons": reasons}})
}

pub fn reason(code: &str) -> Value {
    json!({"code": code})
}

pub fn skipped_large_file() -> Value {
    json!({"code": "skipped_files", "paths": ["large.rs"], "total": 1})
}

pub fn parse_errors(total: u64) -> Value {
    json!({"code": "parse_errors", "paths": ["a.rs"], "total": total})
}

pub fn failed() -> Value {
    json!({"version": 1, "status": "failed", "failure": {"code": "internal_error", "text": "x"}})
}

/// `definitions` requests `q01`, `q02` and so on, each with one found symbol.
pub fn set(count: usize) -> (Vec<Request>, BTreeMap<String, Timed>) {
    let requests: Vec<Request> = (1..=count)
        .map(|n| request(&format!("q{n:02}"), Operation::Definitions))
        .collect();
    let answers = requests
        .iter()
        .enumerate()
        .map(|(n, r)| {
            let timed = Timed {
                ms: (n + 1) as f64,
                answer: answer(r.operation, 1, vec![]),
            };
            (r.id.clone(), timed)
        })
        .collect();
    (requests, answers)
}

pub fn plain_rows(requests: &[Request], answers: &BTreeMap<String, Timed>) -> Vec<Row> {
    rows(requests, answers, &BTreeMap::new(), &BTreeMap::new(), None).unwrap()
}
