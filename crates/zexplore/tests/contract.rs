//! The examples and rules in docs/architecture.md, checked against the types.
use serde_json::{Value, json};
use zexplore::request::{Part, Query, Refused, Request};
use zexplore::result::*;
use zexplore_index::snapshot::{ContentState, Sha256, Snapshot, WORKTREE_RULE};
use zexplore_index::worktree::Scope;
use zexplore_syntax::evidence::{Evidence, EvidenceClass, Producer};
use zexplore_syntax::facts::{Language, Lines, Position, SymbolKind};

const ARCHITECTURE: &str = include_str!("../../../docs/architecture.md");
const LABELS: &str = include_str!("../../../corpus/fixtures/rust-similar-names/labels.json");
const ID: &str = "3f0c8a52-6d1e-4b7a-9c55-0e2f7d9b1a64";

/// Every JSON object that starts with a version: the blocks, and the one inside a sentence.
fn documented_requests() -> Vec<Value> {
    ARCHITECTURE
        .match_indices("{")
        .filter_map(|(i, _)| {
            let mut values = serde_json::Deserializer::from_str(&ARCHITECTURE[i..]).into_iter();
            values.next()?.ok()
        })
        .filter(|v: &Value| v.get("version").is_some())
        .collect()
}

fn refused(request: Value) -> Refused {
    let request = request.to_string();
    let refusal = match Request::parse(&request) {
        Ok(parsed) => parsed.accept(&Scope::whole()).expect_err(&request),
        Err(refusal) => refusal,
    };
    refusal.refused
}

#[test]
fn exp_api_001_documented_requests_read_and_write_unchanged() {
    let examples = documented_requests();
    let has = |key: &str, value: &str| examples.iter().any(|e| e[key] == value);
    assert!(has("operation", "callers") && has("operation", "search"));
    assert!(examples.iter().any(|e| e.get("question").is_some()));
    for example in examples {
        let request = Request::parse(&example.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), example);
        let accepted = request.accept(&Scope::whole());
        match example.get("operation").and_then(Value::as_str) {
            Some("search") => assert_eq!(
                accepted.unwrap().query,
                Query::Search {
                    text: "TODO".into()
                }
            ),
            Some("definitions" | "references") => assert!(accepted.is_ok(), "{example}"),
            // Later milestones: well formed, not offered, and the correlation ID comes back.
            _ => {
                let refusal = accepted.unwrap_err();
                assert_eq!(refusal.refused, Refused::Unsupported(Part::Operation));
                let sent = example.get("correlation_id").and_then(Value::as_str);
                assert_eq!(refusal.correlation_id.as_deref(), sent);
            }
        }
    }
}

#[test]
fn exp_api_001_accepts_the_three_operations() {
    for operation in ["definitions", "references"] {
        let request = json!({"version": 1, "operation": operation, "scope": ["src"],
            "target": {"name": "parse_config", "path": "src/config.rs"}, "limits": {"results": 5}});
        let accepted = Request::parse(&request.to_string())
            .unwrap()
            .accept(&Scope::whole())
            .unwrap();
        let (name, path) = ("parse_config".into(), Some("src/config.rs".into()));
        let expected = match operation {
            "definitions" => Query::Definitions { name, path },
            _ => Query::References { name, path },
        };
        assert_eq!(accepted.query, expected);
        assert_eq!(accepted.scope, Some(vec!["src".into()]));
        assert_eq!(accepted.limits.results, Some(5));
    }
}

#[test]
fn exp_api_001_tells_unsupported_from_invalid() {
    let named = json!({"name": "a"});
    for (request, part) in [
        (json!({"version": 2, "new_field": 1}), Part::Version),
        (
            json!({"version": 1, "operation": "callers", "target": named, "depth": 1}),
            Part::Operation,
        ),
        (
            json!({"version": 1, "operation": "definitions", "target": named, "depth": 1}),
            Part::Depth,
        ),
        (
            json!({"version": 1, "operation": "search", "target": {"text": "a"}, "depth": 2}),
            Part::Depth,
        ),
        // A hard limit that cannot be applied must not be ignored.
        (
            json!({"version": 1, "operation": "search", "target": {"text": "a"},
                "limits": {"results": 5, "input_tokens": 1}}),
            Part::Limits,
        ),
        (
            json!({"version": 1, "operation": "references", "target": named, "limits": {"bytes_read": 0}}),
            Part::Limits,
        ),
        // An empty list too, because a caller must not believe that it was checked.
        (
            json!({"version": 1, "operation": "search", "target": {"text": "a"}, "destinations": []}),
            Part::Destinations,
        ),
        (
            json!({"version": 1, "operation": "search", "target": {"text": "a"},
                "destinations": ["a-provider"]}),
            Part::Destinations,
        ),
    ] {
        assert_eq!(
            refused(request.clone()),
            Refused::Unsupported(part),
            "{request}"
        );
    }
    for request in [
        json!([]),
        json!({"operation": "definitions", "target": named}),
        json!({"version": "1", "operation": "definitions", "target": named}),
        json!({"version": 1}),
        json!({"version": 1, "operation": "definitions", "question": "?", "target": named}),
        json!({"version": 1, "operation": "definitions"}),
        json!({"version": 1, "operation": "definitions", "target": {}}),
        json!({"version": 1, "operation": "definitions", "target": {"name": ""}}),
        json!({"version": 1, "operation": "references", "target": {"text": "a"}}),
        json!({"version": 1, "operation": "search", "target": named}),
        json!({"version": 1, "operation": "search", "target": {"text": ""}}),
        json!({"version": 1, "operation": "search", "target": {"text": "a\nb"}}),
        json!({"version": 1, "operation": "callers", "target": named, "depth": 0}),
        json!({"version": 1, "operation": "definitions", "target": named, "depth": -1}),
        json!({"version": 1, "operation": "definitions", "target": named, "depth": 1.5}),
        json!({"version": 1, "operation": "definitions", "target": named, "depth": "1"}),
        json!({"version": 1, "operation": "definitions", "target": named, "depth": null}),
        json!({"version": 1, "operation": "definitions", "target": named, "limits": {"results": null}}),
        json!({"version": 1, "operation": "definitions", "target": ["a"]}),
        json!({"version": 1, "operation": "definitions", "target": named, "limits": []}),
        json!({"version": 1, "operation": "definitions", "target": named, "limits": [12]}),
        json!({"version": 1, "operation": "definitions", "target": named, "limit": {}}),
        json!({"version": 1, "operation": "definitions", "target": named, "destinations": null}),
        json!({"version": 1, "operation": "definitions", "target": named, "destinations": "a"}),
        json!({"version": 1, "operation": "definitions", "target": named, "destinations": [1]}),
        json!({"version": 1, "operation": "definitions", "target": named, "scope": []}),
        json!({"version": 1, "operation": "definitions", "target": named, "limits": {"result": 1}}),
    ] {
        assert!(
            matches!(refused(request.clone()), Refused::Invalid(_)),
            "{request}"
        );
    }
}

/// Serde would keep the last one, so the first request would have run without its limit.
#[test]
fn exp_api_001_a_repeated_field_is_refused() {
    let id = format!(r#""correlation_id":"{ID}""#);
    let start = r#""version":1,"operation":"definitions""#;
    for (request, refused, echoed) in [
        (
            format!(
                r#"{{{start},{id},"target":{{"name":"f"}},"limits":{{"results":1}},"limits":{{}}}}"#
            ),
            Refused::Invalid("limits is repeated".into()),
            Some(ID),
        ),
        (
            format!(
                r#"{{{start},"target":{{"name":"f"}},"limits":{{"results":1,"results":9}},{id}}}"#
            ),
            Refused::Invalid("limits.results is repeated".into()),
            Some(ID),
        ),
        (
            format!(r#"{{{start},"target":{{"name":"f","na\u006de":"g"}}}}"#),
            Refused::Invalid("target.name is repeated".into()),
            None,
        ),
        (
            format!(
                r#"{{"version":2,"version":1,"operation":"definitions","target":{{"name":"f"}},{id}}}"#
            ),
            Refused::Invalid("version is repeated".into()),
            Some(ID),
        ),
        // Neither ID is known to be the right one, and a malformed one must not be repeated.
        (
            format!(r#"{{{start},"target":{{"name":"f"}},"correlation_id":"SECRET-VALUE",{id}}}"#),
            Refused::Invalid("correlation_id is repeated".into()),
            None,
        ),
        // A later version may read this differently, so only its version counts here.
        (
            format!(r#"{{"version":2,"new":{{"a":1,"a":2}},{id}}}"#),
            Refused::Unsupported(Part::Version),
            Some(ID),
        ),
    ] {
        let refusal = Request::parse(&request).expect_err(&request);
        assert_eq!(refusal.refused, refused, "{request}");
        assert_eq!(refusal.correlation_id.as_deref(), echoed, "{request}");
    }
}

#[test]
fn exp_api_002_a_malformed_correlation_id_is_not_repeated() {
    for bad in [
        "SECRET-VALUE",
        &ID.to_uppercase(),
        &ID.replace('-', ""),
        &format!("{ID} "),
    ] {
        let request = json!({"version": 1, "operation": "search", "target": {"text": "a"},
            "correlation_id": bad});
        let refusal = Request::parse(&request.to_string()).unwrap_err();
        let result = QueryResult::refused("r1".into(), refusal);
        let json = serde_json::to_value(&result).unwrap();
        assert!(!json.to_string().contains(bad), "{json}");
        assert!(json.get("correlation_id").is_none(), "{json}");
        assert_eq!(json["failure"]["code"], "invalid");
        assert_eq!(json["usage"], json!({"bytes_read": 0, "wall_ms": 0}));
    }
}

#[test]
fn exp_api_002_a_refused_request_echoes_a_valid_correlation_id() {
    for request in [
        json!({"version": 9, "correlation_id": ID}),
        json!({"version": 1, "depth": "x", "correlation_id": ID}),
        json!({"version": 1, "correlation_id": ID}),
    ] {
        let refusal = match Request::parse(&request.to_string()) {
            Ok(parsed) => parsed.accept(&Scope::whole()).unwrap_err(),
            Err(refusal) => refusal,
        };
        assert_eq!(refusal.correlation_id.as_deref(), Some(ID), "{request}");
    }
}

/// The grant is `src`. The first path exists in the fixture and the second one does not, and the
/// answers must not tell them apart.
#[test]
fn exp_iso_001_a_path_outside_the_grant_is_denied_before_any_work() {
    let grant = Scope::paths(&["src"]).unwrap();
    let answer = |fields: Value| {
        let mut request = json!({"version": 1, "operation": "references",
            "target": {"name": "parse_config"}, "correlation_id": ID});
        for (key, value) in fields.as_object().unwrap() {
            request[key] = value.clone();
        }
        let parsed = Request::parse(&request.to_string()).unwrap();
        let refusal = parsed.accept(&grant).expect_err(&request.to_string());
        serde_json::to_value(QueryResult::refused("r1".into(), refusal)).unwrap()
    };
    for path in ["Cargo.toml", "no/such/file", "srcs", "SRC"] {
        let expected = json!({"version": 1, "request_id": "r1", "correlation_id": ID, "status": "denied",
            "failure": {"code": "not_permitted", "part": "path",
                "text": "this is outside what the launcher allowed"},
            "usage": {"bytes_read": 0, "wall_ms": 0}});
        for fields in [
            json!({"scope": [path]}),
            json!({"scope": ["src/config.rs", path]}),
            json!({"target": {"name": "parse_config", "path": path}}),
            json!({"scope": ["src"], "target": {"name": "parse_config", "path": path}}),
        ] {
            assert_eq!(answer(fields.clone()), expected, "{fields}");
        }
    }
    // Refused and not resolved, also beside a path that is denied.
    for path in [
        "src/../Cargo.toml",
        "/etc/passwd",
        "",
        ".",
        "src/.git/config",
    ] {
        for fields in [
            json!({"scope": [path]}),
            json!({"scope": ["Cargo.toml", path]}),
            json!({"scope": ["Cargo.toml"], "target": {"name": "f", "path": path}}),
        ] {
            let result = answer(fields.clone());
            assert_eq!(result["status"], "failed", "{fields}");
            assert_eq!(result["failure"]["code"], "invalid", "{fields}");
        }
    }
    let inside = json!({"version": 1, "operation": "definitions", "scope": ["src/config.rs"],
        "target": {"name": "parse_config", "path": "src/config.rs"}});
    let parsed = Request::parse(&inside.to_string()).unwrap();
    assert!(parsed.accept(&grant).is_ok());
}

fn snapshot() -> Snapshot {
    let digest = |c: &str| Sha256::try_from(c.repeat(64)).unwrap();
    Snapshot {
        rule: WORKTREE_RULE.into(),
        digest: digest("a"),
        configuration_digest: digest("b"),
        uncommitted_changes: Some(false),
        content_state: ContentState::ExactCommit,
        base: None,
    }
}

fn answered(answer: Answer, reasons: Vec<Gap>) -> QueryResult {
    let usage = Usage {
        bytes_read: None,
        wall_ms: Some(1),
    };
    QueryResult::answered("r1".into(), None, snapshot(), answer, reasons, usage)
}

/// The labelled fixture has two functions called `parse_config`, one in `src/config.rs` and one in
/// `src/legacy.rs`. A definitions query for the name returns both, and each stays identifiable.
#[test]
fn exp_acc_001_two_symbols_with_one_name_stay_apart() {
    let labels: Value = serde_json::from_str(LABELS).unwrap();
    let number = |v: &Value| u32::try_from(v.as_u64().unwrap()).unwrap();
    let symbols: Vec<Symbol> = labels["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["name"] == "parse_config")
        .map(|s| Symbol {
            qualified_name: "parse_config".into(),
            kind: serde_json::from_value::<SymbolKind>(s["kind"].clone()).unwrap(),
            language: serde_json::from_value::<Language>(s["language"].clone()).unwrap(),
            name_at: Position {
                line: number(&s["line"]),
                column: number(&s["column"]),
            },
            citation: Citation {
                path: s["file"].as_str().unwrap().into(),
                lines: Lines {
                    first: number(&s["extent"][0]),
                    last: number(&s["extent"][1]),
                },
            },
            declarations: vec![],
            evidence: Evidence {
                class: EvidenceClass::Syntactic,
                producer: Producer {
                    name: "labels".into(),
                    version: "1".into(),
                },
            },
        })
        .collect();
    let paths: Vec<_> = symbols.iter().map(|s| s.citation.path.as_str()).collect();
    assert_eq!(paths, ["src/config.rs", "src/legacy.rs"]);

    let result = answered(Answer::Definitions { symbols }, vec![]);
    assert_eq!(result.status, Status::Complete);
    let json = serde_json::to_value(&result).unwrap();
    // EXP-ACC-006: every returned definition has one class, a producer and a version.
    for symbol in json["answer"]["symbols"].as_array().unwrap() {
        assert_eq!(symbol["evidence"]["class"], "syntactic");
        assert!(symbol["evidence"]["producer"]["version"].is_string());
    }
    assert!(json["usage"]["bytes_read"].is_null(), "unknown is not zero");
    assert_eq!(serde_json::from_value::<QueryResult>(json).unwrap(), result);
}

/// A misspelled name must not read as "nobody uses this".
#[test]
fn exp_cov_003_references_are_complete_only_for_one_subject() {
    let subject = |line| Symbol {
        qualified_name: "parse_config".into(),
        kind: SymbolKind::Function,
        language: Language::Rust,
        name_at: Position { line, column: 8 },
        citation: Citation {
            path: "src/config.rs".into(),
            lines: Lines {
                first: line,
                last: line,
            },
        },
        declarations: vec![],
        evidence: Evidence {
            class: EvidenceClass::Syntactic,
            producer: Producer {
                name: "test".into(),
                version: "1".into(),
            },
        },
    };
    for (subjects, given, reasons, empty) in [
        (vec![], vec![], vec![Gap::SubjectNotFound], Empty::Unknown),
        (vec![subject(1)], vec![], vec![], Empty::Verified),
        (
            vec![subject(1), subject(9)],
            vec![],
            vec![Gap::SeveralSymbols],
            Empty::Unknown,
        ),
        (
            vec![subject(1), subject(9)],
            vec![Gap::SeveralSymbols],
            vec![Gap::SeveralSymbols],
            Empty::Unknown,
        ),
    ] {
        let sites = vec![];
        let result = answered(Answer::References { subjects, sites }, given);
        let completeness = result.completeness.clone().unwrap();
        assert_eq!(completeness.complete, reasons.is_empty());
        assert_eq!(completeness.reasons, reasons);
        assert_eq!(completeness.empty, Some(empty));
        // Even a verified "none" does not show that the symbol is unused.
        let codes: Vec<_> = result.notes.iter().map(|note| note.code).collect();
        let expected: &[NoteCode] = match empty {
            Empty::Verified => &[NoteCode::NotProofOfUnused],
            Empty::Unknown => &[],
        };
        assert_eq!(codes, expected);
    }
    // The note is about uses. No definition and no text match say nothing about them.
    for answer in [
        Answer::Definitions { symbols: vec![] },
        Answer::Search { matches: vec![] },
    ] {
        assert!(answered(answer, vec![]).notes.is_empty());
    }
}

/// A caller sees at once when files in other languages are all that is missing, and what a text
/// search found in them.
#[test]
fn exp_cov_003_unsupported_files_have_their_own_reason() {
    let file = |path: &str, name_found_as_text| UnsupportedFile {
        path: path.into(),
        name_found_as_text,
    };
    let gap = Gap::UnsupportedFiles {
        files: vec![file("run.sh", Some(true)), file("big.sql", None)],
        total: 7,
        with_name: 1,
        without_name: 5,
        not_searched: 1,
    };
    let result = answered(Answer::Search { matches: vec![] }, vec![gap]);
    assert_eq!(result.status, Status::Partial);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(
        json["completeness"],
        json!({"complete": false, "empty": "unknown", "reasons": [{
            "code": "unsupported_files", "total": 7, "with_name": 1, "without_name": 5, "not_searched": 1,
            "files": [{"path": "run.sh", "name_found_as_text": true},
                {"path": "big.sql", "name_found_as_text": null}]}]})
    );
    assert_eq!(serde_json::from_value::<QueryResult>(json).unwrap(), result);
}

#[test]
fn exp_cov_003_an_empty_answer_is_verified_only_without_gaps() {
    let none = || Answer::Search { matches: vec![] };
    let completeness = |reasons| answered(none(), reasons).completeness.unwrap();
    assert_eq!(completeness(vec![]).empty, Some(Empty::Verified));
    let stale = Gap::StaleFiles {
        paths: vec!["src/a.rs".into()],
        list_complete: false,
        total: None,
    };
    let result = answered(none(), vec![stale]);
    assert_eq!(result.status, Status::Partial);
    let completeness = result.completeness.as_ref().unwrap();
    assert_eq!(completeness.empty, Some(Empty::Unknown));
    assert_eq!(
        serde_json::to_value(&completeness.reasons).unwrap(),
        json!([{"code": "stale_files", "paths": ["src/a.rs"], "list_complete": false}])
    );
    // EXP-FRESH-004, ZEXP-175. Version 1 results can carry the count or omit it.
    let old = serde_json::to_value(&result).unwrap();
    assert_eq!(
        serde_json::from_value::<QueryResult>(old.clone()).unwrap(),
        result
    );
    let mut new = old;
    new["completeness"]["reasons"][0]["list_complete"] = json!(true);
    new["completeness"]["reasons"][0]["total"] = json!(1);
    let parsed = serde_json::from_value::<QueryResult>(new.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), new);
}

/// EXP-COV-003: a result that this version does not know, or that says something twice, is not read
/// as complete.
#[test]
fn exp_cov_003_a_result_that_is_not_understood_is_refused() {
    let none = Answer::Definitions { symbols: vec![] };
    let text = serde_json::to_string(&answered(none, vec![])).unwrap();
    let read = |text: &str| serde_json::from_str::<QueryResult>(text).map_err(|e| e.to_string());
    assert!(read(&text).is_ok());
    let version = r#""version":1,"#;
    for (new, says) in [
        (r#""version":2,"#, "version 2"),
        (r#""version":0,"#, "version 0"),
        ("", "missing field `version`"),
        (r#""version":1,"version":1,"#, "duplicate field `version`"),
        (
            r#""version":1,"status":"partial","#,
            "duplicate field `status`",
        ),
    ] {
        assert_eq!(text.matches(version).count(), 1);
        let error = read(&text.replace(version, new)).unwrap_err();
        assert!(error.contains(says), "{new}: {error}");
    }
}

/// The labels name the kinds and languages that the engine will be graded on.
#[test]
fn label_kinds_and_edges_have_types() {
    let labels: Value = serde_json::from_str(LABELS).unwrap();
    for symbol in labels["symbols"].as_array().unwrap() {
        serde_json::from_value::<SymbolKind>(symbol["kind"].clone()).unwrap();
        serde_json::from_value::<Language>(symbol["language"].clone()).unwrap();
    }
    for edge in labels["edges"].as_array().unwrap() {
        serde_json::from_value::<EdgeKind>(edge["kind"].clone()).unwrap();
    }
}
