use super::*;
use zexplore_index::{
    store::{OpenError, Reader, Writer},
    update::Updater,
    worktree::{Scope, Worktree},
};

const EXPECTED: &str = include_str!("../data/cli-contract/index-expected.json");

struct Fixture {
    scratch: Scratch,
    root: PathBuf,
    index: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new();
        let root = scratch.0.join("worktree").join("code with spaces");
        let index = scratch.0.join("index");
        prepare_worktree(&root);
        Self {
            scratch,
            root,
            index,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zexplore"));
        command
            .arg("index")
            .arg("--root")
            .arg(&self.root)
            .arg("--index-dir")
            .arg(&self.index)
            .current_dir(&self.scratch.0);
        command
    }

    fn updater(&self) -> Updater {
        Updater {
            worktree: Worktree {
                root: self.root.canonicalize().unwrap(),
                grant: Scope::whole(),
                outer_ignore_rules: String::new(),
            },
            index: self.index.clone(),
        }
    }

    fn query(&self, request: Value) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_zexplore"))
            .arg("query")
            .arg("--index-dir")
            .arg(&self.index)
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &request).unwrap();
        wait_for_cli(child)
    }

    fn reader(&self) -> Result<Reader, OpenError> {
        Reader::open(&self.index, &self.updater().configuration())
    }

    fn edit(&self) {
        let source = self.root.join("a.py");
        let mut changed = fs::read(&source).unwrap();
        changed.extend_from_slice(b"\ndef new_name():\n    return 4\n");
        fs::write(source, changed).unwrap();
    }

    fn check_generation(&self, generation: u64, edited: bool) {
        let mut reader = self.reader().unwrap();
        let view = reader.view().unwrap();
        assert_eq!(view.number, generation);
        let labels: Vec<_> = view
            .definitions("load")
            .unwrap()
            .into_iter()
            .map(|symbol| (symbol.path, symbol.name.at.line, symbol.name.at.column))
            .collect();
        assert_eq!(labels, [("a.py".into(), 1, 5), ("b.py".into(), 1, 5)]);
        assert_eq!(view.definitions("loads").unwrap().len(), 1);
        assert_eq!(
            view.definitions("new_name").unwrap().len(),
            usize::from(edited)
        );
    }
}

fn check_index(result: Output, id: &str) -> String {
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    let expected = &expected[id];
    assert_eq!(
        result.status.code(),
        Some(expected["exit"].as_i64().unwrap() as i32),
        "{id}: {result:?}"
    );
    let [output]: [Value; 1] = json_lines(&result.stdout, id).try_into().unwrap();
    assert_eq!(output["version"], 1, "{id}");
    assert_eq!(output["operation"], "index", "{id}");
    assert!(output["usage"]["bytes_read"].is_u64(), "{id}");
    assert!(output["usage"]["wall_ms"].is_u64(), "{id}");
    let request_id = output["request_id"].as_str().unwrap();
    assert!(!request_id.is_empty(), "{id}");
    check_fields(&output, &expected["result"], id);
    for field in ["generation", "outcome", "reason", "files", "failure"] {
        assert_eq!(
            output.get(field).is_some(),
            expected["result"].get(field).is_some(),
            "{id}: {field}"
        );
    }
    if output["status"] == "complete" {
        assert!(output["snapshot"]["digest"].is_string(), "{id}");
        assert!(
            output["snapshot"]["configuration_digest"].is_string(),
            "{id}"
        );
        assert_eq!(
            output["snapshot"]["content_state"], "commit_plus_changes",
            "{id}"
        );
    } else {
        assert!(output.get("snapshot").is_none(), "{id}");
    }

    let mut events = vec![json!({"version": 1, "event": "start", "request_id": request_id})];
    if let Some(diagnostics) = expected["diagnostics"].as_array() {
        for code in diagnostics {
            events.push(json!({"version": 1, "event": "diagnostic", "code": code}));
        }
    }
    events.push(json!({"version": 1, "event": "terminal", "request_id": request_id, "status": output["status"]}));
    assert_eq!(json_lines(&result.stderr, id), events, "{id}");
    request_id.into()
}

#[test]
fn exp_api_001_index_builds_checks_and_updates_a_queryable_generation() {
    let fixture = Fixture::new();
    let original_a = fs::read(fixture.root.join("a.py")).unwrap();
    let original_b = fs::read(fixture.root.join("b.py")).unwrap();
    // On ext4 the updater can publish newly settled stamps. Start with
    // settled files to check the no-op result independently of that refresh.
    #[cfg(target_os = "linux")]
    std::thread::sleep(std::time::Duration::from_millis(2100));

    let mut first = fixture
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep the pipe open until the child exits.
    let input = first.stdin.take().unwrap();
    let built = check_index(wait_for_cli(first), "first_build");
    drop(input);
    fixture.check_generation(1, false);
    assert_eq!(fs::read(fixture.root.join("a.py")).unwrap(), original_a);
    assert_eq!(fs::read(fixture.root.join("b.py")).unwrap(), original_b);
    assert!(!fixture.root.join(".git/index").exists());

    let unchanged = check_index(fixture.command().output().unwrap(), "unchanged");
    assert_ne!(unchanged, built);
    fixture.check_generation(1, false);

    let query = fixture
        .query(json!({"version": 1, "operation": "definitions", "target": {"name": "load"}}));
    assert_eq!(query.status.code(), Some(0), "{query:?}");
    assert_eq!(
        json_lines(&query.stdout, "query after index")[0]["answer"]["symbols"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fixture.check_generation(1, false);

    fixture.edit();
    check_index(fixture.command().output().unwrap(), "edited");
    fixture.check_generation(2, true);
}

#[test]
fn exp_res_004_index_byte_limit_preserves_a_finished_generation() {
    let fixture = Fixture::new();
    check_index(
        fixture
            .command()
            .args(["--max-bytes-read", "0"])
            .output()
            .unwrap(),
        "cold_byte_limit",
    );
    assert!(match fixture.reader() {
        Ok(mut reader) => matches!(reader.view(), Err(OpenError::NoIndex)),
        Err(error) => matches!(error, OpenError::NoIndex),
    });
    check_index(fixture.command().output().unwrap(), "first_build");
    fixture.edit();
    check_index(
        fixture
            .command()
            .args(["--max-bytes-read", "0"])
            .output()
            .unwrap(),
        "warm_byte_limit",
    );
    fixture.check_generation(1, false);

    let query = fixture.query(json!({
        "version": 1, "operation": "definitions", "target": {"name": "load"},
        "limits": {"bytes_read": 0},
    }));
    assert_eq!(query.status.code(), Some(0), "{query:?}");
    let result = &json_lines(&query.stdout, "warm query limit")[0];
    assert_eq!(result["status"], "partial");
    let reasons = result["completeness"]["reasons"].as_array().unwrap();
    assert!(reasons.contains(&json!({"code": "limit_reached", "limit": "bytes_read"})));
    assert!(
        !reasons
            .iter()
            .any(|reason| reason["code"] == "index_not_built")
    );
    assert!(
        !json_lines(&query.stderr, "warm query limit")
            .iter()
            .any(|event| event["code"] == "index_not_built")
    );
    fixture.check_generation(1, false);
}

#[test]
fn exp_api_001_index_rejects_query_flags_and_an_in_tree_index_directory() {
    let fixture = Fixture::new();
    let output = fixture
        .command()
        .args(["--max-results", "1"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    let events = json_lines(&output.stderr, "query-only flag");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["code"], "usage");
    assert!(!fixture.index.exists());

    let inside = fixture.root.join("cache");
    let output = Command::new(env!("CARGO_BIN_EXE_zexplore"))
        .arg("index")
        .arg("--index-dir")
        .arg(&inside)
        .current_dir(&fixture.root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert_eq!(
        json_lines(&output.stderr, "index in the worktree"),
        [json!({"version": 1, "event": "diagnostic", "code": "index_directory"})]
    );
    assert!(!inside.exists());
}

#[cfg(unix)]
#[test]
fn exp_res_004_index_reports_a_launch_wall_limit() {
    let scratch = Scratch::new();
    let child = cli_with_slow_git(&scratch.0, "index")
        .args(["--max-wall-ms", "800"])
        .spawn()
        .unwrap();
    check_index(wait_for_cli(child), "cold_wall_limit");
}

#[cfg(unix)]
#[test]
fn exp_res_004_interrupting_index_preserves_the_finished_generation() {
    use std::time::{Duration, Instant};

    let scratch = Scratch::new();
    let root = scratch.0.join("worktree");
    prepare_worktree(&root);
    let index = scratch.0.join("index");
    let fixture = Fixture {
        scratch,
        root,
        index,
    };
    check_index(fixture.command().output().unwrap(), "first_build");
    fixture.edit();

    let child = cli_with_slow_git(&fixture.scratch.0, "index")
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while !fixture.scratch.0.join("git-started").exists() {
        assert!(
            Instant::now() < until,
            "Git did not enter the fixture's wait"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let interrupted = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(interrupted.success());
    check_index(wait_for_cli(child), "interrupted");
    fixture.check_generation(1, false);
}

#[test]
fn exp_fresh_005_index_counts_skipped_files_and_parse_errors() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("broken.py"), b"def broken(\n").unwrap();
    fs::write(fixture.root.join("unsupported.sh"), b"echo test\n").unwrap();
    check_index(fixture.command().output().unwrap(), "warnings");
}

#[test]
fn exp_res_001_parallel_index_commands_agree_on_the_snapshot() {
    let fixture = Fixture::new();
    let start = || {
        fixture
            .command()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = start();
    let second = start();
    let first = wait_for_cli(first);
    let second = wait_for_cli(second);
    let first_result = &json_lines(&first.stdout, "parallel first index")[0];
    let second_result = &json_lines(&second.stdout, "parallel second index")[0];
    assert_eq!(first_result["snapshot"], second_result["snapshot"]);
    let first_built = first_result["generation"] == 1 && first_result["outcome"] == "updated";
    let (built, later, later_result) = if first_built {
        (first, second, second_result)
    } else {
        (second, first, first_result)
    };
    let later_case = if later_result["generation"] == 1 {
        "unchanged"
    } else {
        "bookkeeping_refresh"
    };
    let first_id = check_index(built, "first_build");
    let later_id = check_index(later, later_case);
    assert_ne!(first_id, later_id);
    fixture.check_generation(later_result["generation"].as_u64().unwrap(), false);
}

#[test]
fn exp_res_004_index_reports_a_stop_while_waiting_for_the_lock() {
    let fixture = Fixture::new();
    check_index(fixture.command().output().unwrap(), "first_build");
    let snapshot = fixture.reader().unwrap().view().unwrap().snapshot.clone();
    let mut writer = Writer::open(&fixture.index, &fixture.updater().configuration()).unwrap();
    let output = std::thread::scope(|scope| {
        let (ready, locked) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let holder = scope.spawn(move || {
            writer.publish::<OpenError>(&snapshot, None, |_| {
                ready.send(()).unwrap();
                let _ = wait.recv();
                Err(OpenError::Stopped)
            })
        });
        locked.recv().unwrap();
        let child = fixture
            .command()
            .args(["--max-wall-ms", "800"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = wait_for_cli(child);
        release.send(()).unwrap();
        assert!(matches!(holder.join().unwrap(), Err(OpenError::Stopped)));
        output
    });
    check_index(output, "locked");
    fixture.check_generation(1, false);
}

#[test]
fn exp_fresh_005_failed_index_update_reports_the_previous_generation() {
    let fixture = Fixture::new();
    check_index(fixture.command().output().unwrap(), "first_build");
    fixture.edit();
    fs::write(
        fixture.root.join(".git/index"),
        b"not a Git index
",
    )
    .unwrap();
    check_index(fixture.command().output().unwrap(), "failed_update");
    fixture.check_generation(1, false);
}
