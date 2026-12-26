//! The hand-written EXP-API-001 and EXP-API-002 cases, through the shipped binary.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use zexplore::result::QueryResult;

const CASES: &str = include_str!("data/cli-contract/requests.jsonl");
const EXPECTED: &str = include_str!("data/cli-contract/expected.json");

#[derive(Deserialize)]
struct Case {
    id: String,
    stdin: Option<String>,
    stdin_hex: Option<String>,
    pad_stdin_to_bytes: Option<usize>,
    argv: Option<Vec<String>>,
    scenario: Option<String>,
    client_input: Option<PathBuf>,
}

#[test]
fn exp_api_001_and_002_standalone_cli_contract() {
    let scratch = Scratch::new();
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    let mut ids = BTreeMap::new();
    let mut count = 0;
    for line in CASES.lines() {
        let case: Case = serde_json::from_str(line).unwrap();
        let id = case.id.as_str();
        count += 1;
        if let Some(input) = &case.client_input {
            check_client(input, &expected["client_results"][id]);
            continue;
        }
        let case_dir = scratch.0.join(id);
        let root = case_dir.join("worktree");
        let index = case_dir.join("index");
        let run = run_case(&case, &root, &index);
        let stderr = json_lines(&run.stderr, id);
        let usage_error = expected["cli_usage_errors"]
            .as_array()
            .unwrap()
            .contains(&json!(id));
        if usage_error {
            assert_eq!(run.status.code(), Some(2), "{id}: {stderr:?}");
            assert!(run.stdout.is_empty(), "{id}");
            assert_eq!(stderr.len(), 1, "{id}");
            assert_eq!(stderr[0]["event"], "diagnostic", "{id}");
            assert_eq!(stderr[0]["version"], 1, "{id}");
            let code = match id {
                "root-is-worktree-subdirectory" => "worktree_root",
                "index-dir-is-file" | "index-dir-inside-worktree" => "index_directory",
                _ => "usage",
            };
            assert_eq!(stderr[0]["code"], code, "{id}");
            if id == "missing-subcommand" {
                assert!(
                    stderr[0]["usage"]
                        .as_str()
                        .unwrap()
                        .starts_with("zexplore query")
                );
            }
            assert!(!root.join("inside-index").exists(), "{id}");
            assert!(!index.exists(), "{id}");
            continue;
        }
        let results = json_lines(&run.stdout, id);
        assert_eq!(results.len(), 1, "{id}");
        let result = &results[0];
        serde_json::from_value::<QueryResult>(result.clone())
            .unwrap_or_else(|err| panic!("{id}: {err}"));
        assert_eq!(result["version"], 1, "{id}");
        let request_id = result["request_id"].as_str().unwrap();
        assert!(!request_id.is_empty(), "{id}");
        let correlation = expected["correlations"]["echo"][id].as_str();
        let mut event = json!({"event": "start", "version": 1, "request_id": request_id});
        if let Some(correlation) = correlation {
            event["correlation_id"] = json!(correlation);
            assert_eq!(result["correlation_id"], correlation, "{id}");
            assert_ne!(request_id, correlation, "{id}");
        } else {
            assert!(result.get("correlation_id").is_none(), "{id}");
        }
        assert_eq!(stderr.len(), 2, "{id}: {stderr:?}");
        assert_eq!(stderr[0], event, "{id}");
        event["event"] = json!("terminal");
        event["status"] = result["status"].clone();
        assert_eq!(stderr[1], event, "{id}");
        assert!(ids.insert(case.id.clone(), request_id.to_owned()).is_none());
        if let Some(excluded) = expected["correlations"]["exclude_from_output"][id].as_array() {
            for value in excluded {
                let value = value.as_str().unwrap();
                assert!(
                    !std::str::from_utf8(&run.stdout).unwrap().contains(value),
                    "{id}"
                );
                assert!(
                    !std::str::from_utf8(&run.stderr).unwrap().contains(value),
                    "{id}"
                );
            }
        }

        if let Some(refusal) = expected["refusals"].get(id) {
            check_failure(result, "failed", refusal["code"].as_str().unwrap(), id);
            assert_eq!(result["failure"]["part"], refusal["part"], "{id}");
            assert_eq!(
                result["usage"],
                json!({"bytes_read": 0, "wall_ms": 0}),
                "{id}"
            );
            assert!(!index.exists(), "{id}");
            assert!(!case_dir.join("user-cache").exists(), "{id}");
            assert_eq!(run.status.code(), Some(1), "{id}");
        } else if let Some(failed) = expected["accepted_failures"].get(id) {
            check_failure(
                result,
                failed["status"].as_str().unwrap(),
                failed["code"].as_str().unwrap(),
                id,
            );
            assert!(result["usage"]["wall_ms"].is_u64(), "{id}");
            assert_eq!(run.status.code(), Some(1), "{id}");
        } else {
            let success = &expected["success"][id];
            let example = success["same_result_as"]
                .as_str()
                .map_or(success, |example| &expected["success"][example]);
            assert!(example.is_object(), "{id}: no expected answer");
            check_answer(result, example, id);
            assert_eq!(run.status.code(), Some(0), "{id}");
        }
    }

    for group in ["success", "refusals", "accepted_failures"] {
        for id in expected[group].as_object().unwrap().keys() {
            assert!(ids.contains_key(id), "missing case {id}");
        }
    }
    for pair in expected["correlations"]["distinct_request_ids"]
        .as_array()
        .unwrap()
    {
        assert_ne!(
            ids[pair[0].as_str().unwrap()],
            ids[pair[1].as_str().unwrap()]
        );
    }
    assert_eq!(
        count,
        ids.len()
            + expected["cli_usage_errors"].as_array().unwrap().len()
            + expected["client_results"].as_object().unwrap().len()
    );
}

#[cfg(unix)]
#[test]
fn exp_api_001_cli_resolves_root_and_index_symlinks() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new();
    let root = scratch.0.join("worktree");
    let index = scratch.0.join("index");
    symlink(&root, scratch.0.join("linked-worktree")).unwrap();
    let mut case: Case = serde_json::from_value(json!({
        "id": "root-and-index-symlinks",
        "stdin": r#"{"version":1,"operation":"definitions","target":{"name":"load"}}"#,
        "argv": ["query", "--root", "$SCRATCH/linked-worktree", "--index-dir", "$SCRATCH/index"],
    }))
    .unwrap();
    let accepted = run_case(&case, &root, &index);
    assert_eq!(accepted.status.code(), Some(0), "{accepted:?}");
    let result = json_lines(&accepted.stdout, &case.id);
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    check_answer(
        &result[0],
        &expected["success"]["definitions-exact-name"],
        &case.id,
    );
    assert!(index.is_dir());

    case.argv.as_mut().unwrap()[4] = "$SCRATCH/linked-worktree/inside-index".into();
    let rejected = run_case(&case, &root, &index);
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(rejected.stdout.is_empty());
    assert_eq!(
        json_lines(&rejected.stderr, &case.id),
        [json!({"event": "diagnostic", "version": 1, "code": "index_directory"}),]
    );
    assert!(!root.join("inside-index").exists());
}

fn run_case(case: &Case, root: &Path, index: &Path) -> Output {
    fs::create_dir_all(root).unwrap();
    for (path, bytes) in [
        (
            "a.py",
            include_bytes!("data/cli-contract/worktree/a.py").as_slice(),
        ),
        (
            "b.py",
            include_bytes!("data/cli-contract/worktree/b.py").as_slice(),
        ),
    ] {
        fs::write(root.join(path), bytes).unwrap();
    }
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(init.status.success(), "git init failed: {init:?}");

    let scratch = root.parent().unwrap();
    match case.scenario.as_deref() {
        Some("worktree-has-child-directory") => fs::create_dir(root.join("child")).unwrap(),
        Some("index-dir-is-file") => {
            fs::write(scratch.join("index-file"), b"ordinary file").unwrap()
        }
        Some("corrupt-git-index") => {
            fs::write(root.join(".git/index"), b"not a Git index\n").unwrap()
        }
        None => {}
        Some(other) => panic!("unknown scenario: {other}"),
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_zexplore"));
    command.current_dir(root);
    if let Some(args) = &case.argv {
        for arg in args {
            if let Some(path) = arg.strip_prefix("$SCRATCH/") {
                command.arg(scratch.join(path));
            } else {
                command.arg(arg);
            }
        }
    } else {
        command.args(["query", "--index-dir"]).arg(index);
    }
    let cache = scratch.join("user-cache");
    let mut child = command
        .env("XDG_CACHE_HOME", &cache)
        .env("LOCALAPPDATA", &cache)
        .env("HOME", &cache)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = case
        .stdin
        .as_deref()
        .unwrap_or_default()
        .as_bytes()
        .to_vec();
    if let Some(hex) = &case.stdin_hex {
        assert_eq!(hex.len() % 2, 0);
        input.extend(
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()),
        );
    }
    if let Some(padded) = case.pad_stdin_to_bytes {
        assert!(padded >= input.len());
        input.resize(padded, b' ');
    }
    if let Err(error) = child.stdin.take().unwrap().write_all(&input) {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{}", case.id);
    }
    child.wait_with_output().unwrap()
}

fn json_lines(bytes: &[u8], id: &str) -> Vec<Value> {
    assert!(bytes.ends_with(b"\n"), "{id}: missing final newline");
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap_or_else(|err| panic!("{id}: {err}: {line}"))
        })
        .collect()
}

fn check_failure(result: &Value, status: &str, code: &str, id: &str) {
    assert_eq!(result["status"], status, "{id}");
    assert_eq!(result["failure"]["code"], code, "{id}");
    for field in ["answer", "completeness", "snapshot"] {
        assert!(result.get(field).is_none(), "{id}: unexpected {field}");
    }
}

fn check_answer(result: &Value, expected: &Value, id: &str) {
    assert_eq!(result["status"], expected["status"], "{id}");
    assert!(result.get("failure").is_none(), "{id}");
    assert!(result["snapshot"].is_object(), "{id}");
    for (key, value) in expected.as_object().unwrap() {
        match key.as_str() {
            "status" => {}
            "completeness" => check_fields(&result["completeness"], value, id),
            _ => check_fields(&result["answer"][key], value, id),
        }
    }
}

fn check_fields(actual: &Value, expected: &Value, id: &str) {
    match expected {
        Value::Object(fields) => {
            assert!(actual.is_object(), "{id}: {actual} vs {expected}");
            for (key, value) in fields {
                match key.as_str() {
                    "evidence_class" => assert_eq!(&actual["evidence"]["class"], value, "{id}"),
                    "reason_codes" => {
                        let codes: Vec<_> = actual["reasons"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|reason| &reason["code"])
                            .collect();
                        assert_eq!(json!(codes), *value, "{id}");
                    }
                    _ => check_fields(&actual[key], value, id),
                }
            }
        }
        Value::Array(items) => {
            let actual_items = actual
                .as_array()
                .unwrap_or_else(|| panic!("{id}: {actual} vs {expected}"));
            assert_eq!(
                actual_items.len(),
                items.len(),
                "{id}: {actual} vs {expected}"
            );
            for (item, expected) in actual_items.iter().zip(items) {
                check_fields(item, expected, id);
            }
        }
        _ => assert_eq!(actual, expected, "{id}"),
    }
}

fn check_client(path: &Path, expected: &Value) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = fs::read(root.join(path)).unwrap();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(serde_json::from_slice::<QueryResult>(&bytes).is_err());
    assert_eq!(result["version"], 1);
    assert!(result["failure"]["code"].is_string());
    let outcome = match result["status"].as_str() {
        Some("failed") => "ordinary_failure",
        _ => panic!("expected a result with a failure status"),
    };
    assert_eq!(expected["outcome"], outcome);
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let mut id = [0; 8];
        getrandom::fill(&mut id).unwrap();
        let path =
            std::env::temp_dir().join(format!("zexplore-cli-{:016x}", u64::from_ne_bytes(id)));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
