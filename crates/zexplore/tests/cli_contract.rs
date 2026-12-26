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

#[path = "cli_contract/index.rs"]
mod index;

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
        let mut expected_events = vec![event.clone()];
        if let Some(code) = expected["limited_answers"][id]["diagnostic"].as_str() {
            expected_events.push(json!({"event": "diagnostic", "version": 1, "code": code}));
        }
        event["event"] = json!("terminal");
        event["status"] = result["status"].clone();
        expected_events.push(event);
        assert_eq!(stderr, expected_events, "{id}");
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
        } else if let Some(limited) = expected["limited_answers"].get(id) {
            check_limit(result, limited, id);
            assert_eq!(run.status.code(), Some(0), "{id}");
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

    for group in [
        "success",
        "refusals",
        "accepted_failures",
        "limited_answers",
    ] {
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

#[test]
fn exp_res_004_half_a_request_cannot_hold_stdin_open() {
    let scratch = Scratch::new();
    let mut child = Command::new(env!("CARGO_BIN_EXE_zexplore"))
        .args(["query", "--root", "missing", "--max-wall-ms", "150"])
        .current_dir(&scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(br#"{"version":1,"operation":"#).unwrap();

    let output = wait_for_cli(child);
    drop(stdin);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        json_lines(&output.stderr, "stdin timeout"),
        [json!({"event": "diagnostic", "version": 1, "code": "request_input_timeout"}),]
    );
}

#[test]
fn exp_res_004_input_closed_near_the_launch_deadline_reaches_preflight() {
    use std::time::{Duration, Instant};

    let scratch = Scratch::new();
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_zexplore"))
        .args(["query", "--root", "missing", "--max-wall-ms", "1500"])
        .current_dir(&scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(br#"{"version":999,"operation":"#).unwrap();
    std::thread::sleep(Duration::from_millis(1200).saturating_sub(started.elapsed()));
    stdin.write_all(br#""definitions"}"#).unwrap();
    drop(stdin);

    let output = wait_for_cli(child);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let results = json_lines(&output.stdout, "stdin closed");
    assert_eq!(results.len(), 1);
    check_failure(&results[0], "failed", "unsupported", "stdin closed");
    let events = json_lines(&output.stderr, "stdin closed");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "start");
    assert_eq!(events[1]["event"], "terminal");
}

#[cfg(unix)]
fn cli_with_slow_git(scratch: &Path, subcommand: &str) -> Command {
    use std::env;
    use std::os::unix::fs::PermissionsExt;

    let root = scratch.join("worktree");
    fs::create_dir_all(&root).unwrap();
    let path = env::var_os("PATH").unwrap();
    let git = env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    if !root.join(".git").exists() {
        assert!(
            Command::new(&git)
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    }

    let bin = scratch.join("bin");
    fs::create_dir(&bin).unwrap();
    let wrapper = bin.join("git");
    fs::write(
        &wrapper,
        br#"#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = "$ZEXPLORE_TEST_DELAY_GIT_ARG" ]; then
        : > "$ZEXPLORE_TEST_GIT_MARKER"
        exec sleep 10
    fi
done
exec "$ZEXPLORE_TEST_REAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    let path = env::join_paths(std::iter::once(bin).chain(env::split_paths(&path))).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_zexplore"));
    command
        .args([subcommand, "--index-dir"])
        .arg(scratch.join("index"))
        .current_dir(root)
        .env("PATH", path)
        .env("ZEXPLORE_TEST_REAL_GIT", git)
        .env("ZEXPLORE_TEST_DELAY_GIT_ARG", "ls-files")
        .env("ZEXPLORE_TEST_GIT_MARKER", scratch.join("git-started"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[cfg(unix)]
#[test]
fn exp_res_004_indicates_which_wall_deadline_stopped_the_query() {
    for (wall_ms, launch_limited, delayed_arg, first_index) in [
        (4000, true, "ls-files", true),
        (300, false, "ls-files", true),
        (300, false, "--show-prefix", false),
    ] {
        let input = json!({
            "version": 1,
            "operation": "definitions",
            "target": {"name": "load"},
            "limits": {"wall_ms": wall_ms},
        });
        let scratch = Scratch::new();
        let mut child = cli_with_slow_git(&scratch.0, "query")
            .args(["--max-wall-ms", "800"])
            .env("ZEXPLORE_TEST_DELAY_GIT_ARG", delayed_arg)
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &input).unwrap();
        let output = wait_for_cli(child);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let result = &json_lines(&output.stdout, "wall limit")[0];
        assert_eq!(result["status"], "partial");
        assert!(result.get("snapshot").is_none());
        assert!(
            result["completeness"]["reasons"]
                .as_array()
                .unwrap()
                .contains(&json!({"code":"limit_reached", "limit":"wall_ms"}),)
        );
        let events = json_lines(&output.stderr, "wall limit");
        assert_eq!(events[0]["event"], "start");
        assert_eq!(events.last().unwrap()["event"], "terminal");
        assert_eq!(
            result["completeness"]["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reason| reason["code"] == "index_not_built"),
            first_index,
        );
        assert_eq!(
            events
                .iter()
                .any(|event| event["code"] == "index_not_built"),
            first_index,
        );
        assert_eq!(
            events
                .iter()
                .any(|event| event["code"] == "launch_wall_limit"),
            launch_limited,
        );
    }
}

#[cfg(unix)]
#[test]
fn exp_res_004_interrupting_an_accepted_query_returns_one_cancelled_result() {
    use std::time::{Duration, Instant};

    for signal in ["-INT", "-TERM"] {
        let scratch = Scratch::new();
        let mut child = cli_with_slow_git(&scratch.0, "query")
            .args(["--max-wall-ms", "3500"])
            .spawn()
            .unwrap();
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &json!({
                "version": 1, "operation": "definitions", "target": {"name": "load"},
            }),
        )
        .unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while !scratch.0.join("git-started").exists() {
            assert!(
                Instant::now() < until,
                "Git never entered the fixture's wait"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let interrupted = Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        assert!(interrupted.success());
        let output = wait_for_cli(child);
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        let results = json_lines(&output.stdout, "interrupted query");
        assert_eq!(results.len(), 1);
        let result = &results[0];
        assert_eq!(result["status"], "cancelled");
        assert!(result.get("answer").is_none());
        assert!(result.get("snapshot").is_none());
        assert_eq!(result["usage"]["bytes_read"], 0);
        let events = json_lines(&output.stderr, "interrupted query");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["event"], "start");
        assert_eq!(events[1]["event"], "terminal");
        assert_eq!(events[1]["status"], "cancelled");
        assert_eq!(events[0]["request_id"], result["request_id"]);
        assert_eq!(events[1]["request_id"], result["request_id"]);
    }
}

#[test]
fn exp_res_004_byte_limit_counts_the_first_read_and_the_update() {
    let id = "shared-byte-limit";
    let bytes_read = include_bytes!("data/cli-contract/worktree/a.py").len()
        + include_bytes!("data/cli-contract/worktree/b.py").len()
        + 1;
    let scratch = Scratch::new();
    let root = scratch.0.join("worktree");
    let index = scratch.0.join("index");
    let case: Case = serde_json::from_value(json!({
        "id": id,
        "stdin": json!({
            "version": 1, "operation": "definitions", "target": {"name": "load"},
            "limits": {"bytes_read": bytes_read},
        }).to_string(),
    }))
    .unwrap();
    let output = run_case(&case, &root, &index);
    assert_eq!(output.status.code(), Some(0), "{id}: {output:?}");
    let result = json_lines(&output.stdout, id);
    check_limit(
        &result[0],
        &json!({
            "operation": "definitions", "limit": "bytes_read", "bytes_read": bytes_read,
        }),
        id,
    );
    let events = json_lines(&output.stderr, id);
    assert_eq!(events.len(), 3, "{id}: {events:?}");
    assert_eq!(events[0]["event"], "start", "{id}");
    assert_eq!(events[1]["code"], "index_not_built", "{id}");
    assert_eq!(events[2]["event"], "terminal", "{id}");
}

fn wait_for_cli(mut child: std::process::Child) -> Output {
    use std::time::{Duration, Instant};

    let started = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            return child.wait_with_output().unwrap();
        }
        if started.elapsed() >= Duration::from_secs(5) {
            child.kill().unwrap();
            let output = child.wait_with_output().unwrap();
            panic!("CLI did not exit: {output:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn prepare_worktree(root: &Path) {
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
}

fn run_case(case: &Case, root: &Path, index: &Path) -> Output {
    prepare_worktree(root);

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

fn check_limit(result: &Value, expected: &Value, id: &str) {
    assert_eq!(result["status"], "partial", "{id}");
    assert_eq!(result["answer"]["operation"], expected["operation"], "{id}");
    assert_eq!(result["completeness"]["empty"], "unknown", "{id}");
    assert_eq!(
        result["usage"]["bytes_read"], expected["bytes_read"],
        "{id}"
    );
    assert!(result.get("snapshot").is_none(), "{id}");
    assert!(
        result["completeness"]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!({"code": "limit_reached", "limit": expected["limit"]}),),
        "{id}"
    );
    if let Some(first_index_reason) = expected.get("first_index_reason") {
        assert!(
            result["completeness"]["reasons"]
                .as_array()
                .unwrap()
                .contains(first_index_reason),
            "{id}: expected {first_index_reason} in {result}"
        );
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
