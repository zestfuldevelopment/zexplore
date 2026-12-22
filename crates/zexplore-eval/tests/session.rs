//! Isolation and failure handling, with a test double in place of an agent.
//! Needs Linux and bubblewrap. A host without them fails here and does not
//! skip silently.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

use zexplore_eval::digest;
use zexplore_eval::host::TempDir;

struct Run {
    record: Value,
    probes: Vec<Value>,
    raw: String,
    dir: PathBuf,
}

/// A corpus directory with a planted answer key beside the exported source.
fn corpus() -> TempDir {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join("files")).unwrap();
    std::fs::write(dir.path().join("files/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(dir.path().join("labels.json"), "PLANTED-ANSWER").unwrap();
    let sha = digest::sha256(b"fn a() {}\n");
    let manifest = json!({
        "schema_version": 1, "id": "tiny", "description": "d", "requirements": [], "languages": ["rust"],
        "source": {"type": "embedded", "root": "files"}, "file_count": 1,
        "tree_sha256": digest::tree([("a.rs", sha.as_str())]),
        "files": [{"path": "a.rs", "bytes": 10, "sha256": sha, "line_endings": "lf", "language": "rust", "role": "source"}],
        "excluded": [],
        "filesystem": {"requires_case_sensitive": false, "requires_unicode_preserving": false,
            "requires_symlinks": false, "longest_path_bytes": 4}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

fn fake_agent() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_zexplore-eval"))
        .with_file_name("examples")
        .join("fake_agent")
}

fn invoke(corpus: &Path, out: &Path, change: impl FnOnce(&mut Value)) -> std::process::Output {
    let mut config = json!({
        "label": "smoke", "run_id": "r1", "cli": "claude", "binary": fake_agent(), "model": "m",
        "effort": "low", "prompt": "", "tools": ["Read"], "subagents": false, "timeout_secs": 20, "writable": true,
        "manifest": corpus.join("manifest.json"), "login": "none"
    });
    change(&mut config);
    let path = corpus.join("config.json");
    std::fs::write(&path, config.to_string()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_zexplore-eval"))
        .arg("session")
        .arg(path)
        .arg("--out")
        .arg(out)
        .env("ANTHROPIC_API_KEY", "synthetic-key-that-must-not-pass")
        .output()
        .unwrap()
}

fn run(corpus: &TempDir, out: &TempDir, script: &str, timeout: u64) -> Run {
    let output = invoke(corpus.path(), out.path(), |c| {
        c["prompt"] = json!(script);
        c["timeout_secs"] = json!(timeout);
    });
    let dir = out.path().join("r1");
    let record = std::fs::read(dir.join("record.json"))
        .unwrap_or_else(|_| panic!("no record: {}", String::from_utf8_lossy(&output.stderr)));
    let raw = std::fs::read_to_string(dir.join("stdout.jsonl")).unwrap_or_default();
    let errors = std::fs::read_to_string(dir.join("stderr.txt")).unwrap_or_default();
    assert!(
        !errors.contains("bwrap:"),
        "bubblewrap is not usable on this host: {errors}"
    );
    Run {
        record: serde_json::from_slice(&record).unwrap(),
        probes: raw
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect(),
        raw,
        dir,
    }
}

#[test]
fn exp_cov_001_an_agent_cannot_read_planted_answers_or_the_host() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let key = corpus.path().join("labels.json");
    let checkout = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    assert_eq!(std::fs::read_to_string(&key).unwrap(), "PLANTED-ANSWER");
    let script = format!(
        "read a.rs\nread {}\nread {checkout}\nread /proc/1/root{}\nread ../labels.json\nlist /home\nlist /home/agent\nlist /tmp\nenv",
        key.display(),
        key.display()
    );
    let run = run(&corpus, &out, &script, 20);
    let ok: Vec<_> = run
        .probes
        .iter()
        .map(|p| p["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(
        ok,
        [true, false, false, false, false, true, true, true, true],
        "{}",
        run.raw
    );
    assert!(!run.raw.contains("PLANTED-ANSWER"));
    assert_eq!(run.probes[5]["detail"], "agent ");
    assert_eq!(run.probes[7]["detail"], "", "the host's /tmp is hidden");
    assert!(
        !run.probes[8]["detail"]
            .as_str()
            .unwrap()
            .contains("ANTHROPIC_API_KEY")
    );
}

#[test]
fn an_agent_has_no_network_without_an_allowed_host() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    // A listener on the host's loopback proves the namespaces differ.
    let host = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let script = format!(
        "connect {}\nconnect 1.1.1.1:443\nconnect example.com:443\nproxy example.com:443",
        host.local_addr().unwrap()
    );
    let run = run(&corpus, &out, &script, 20);
    assert!(run.probes.iter().all(|p| p["ok"] == false), "{}", run.raw);
    assert_eq!(run.probes[3]["detail"], "HTTP/1.1 403 Forbidden");
    assert_eq!(
        run.record["isolation"]["denied"],
        json!({"example.com:443": 1})
    );
    assert_eq!(run.record["isolation"]["connections"], json!({}));
}

#[test]
fn a_timed_out_run_is_kept_with_unknown_usage() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let run = run(
        &corpus,
        &out,
        "print before\nwrite a.rs\nsleep 30\nprint after",
        1,
    );
    assert_eq!(
        run.record["exit"],
        json!({"kind": "timed_out", "stopped_by": "interrupt"})
    );
    assert_eq!(run.probes.len(), 2, "output before the timeout is kept");
    assert!(run.record["wall_ms"].as_u64().unwrap() < 10_000);
    assert!(run.record["usage"]["parent"]["input_total"].is_null());
    assert_ne!(run.record["tree_sha256"], run.record["tree_sha256_after"]);
    assert!(run.dir.join("workspace/a.rs").exists());
    let source = std::fs::read_to_string(corpus.path().join("files/a.rs")).unwrap();
    assert_eq!(source, "fn a() {}\n", "the corpus itself is untouched");
}

#[test]
fn a_failed_run_is_kept_with_its_exit_code() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let run = run(&corpus, &out, "exit 7", 20);
    assert_eq!(run.record["exit"], json!({"kind": "exited", "code": 7}));
    assert_eq!(run.record["cli_version"], "fake 1.0");
    assert!(!run.record["problems"].as_array().unwrap().is_empty());
}

#[test]
fn a_changed_corpus_never_reaches_an_agent() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    std::fs::write(corpus.path().join("files/a.rs"), "fn b() {}\n").unwrap();
    let run = run(&corpus, &out, "print started", 20);
    assert_eq!(run.record["exit"]["kind"], "not_started");
    assert_eq!(run.raw, "");
}

#[test]
fn a_question_run_cannot_change_its_source() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let output = invoke(corpus.path(), out.path(), |c| {
        c["writable"] = json!(false);
        c["prompt"] = json!("read a.rs\nwrite a.rs\nwrite new.rs\nlist .\nprint OTHER-TOOL");
        c["forbidden"] = json!({"other_tool": "OTHER-TOOL", "canary": "PLANTED-ANSWER"});
    });
    let record: Value = serde_json::from_slice(&output.stdout).unwrap();
    let raw = std::fs::read_to_string(out.path().join("r1/stdout.jsonl")).unwrap();
    let ok: Vec<_> = raw
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["ok"]
                .as_bool()
                .unwrap()
        })
        .collect();
    assert_eq!(ok, [true, false, false, true, true], "{raw}");
    assert_eq!(record["tree_sha256"], record["tree_sha256_after"]);
    let hits = &record["forbidden_hits"];
    assert_eq!(
        (&hits["canary"], &hits["host_home"]),
        (&json!(0), &json!(0))
    );
    assert_ne!(hits["other_tool"], json!(0));
    let problems = record["problems"].to_string();
    assert!(problems.contains("contaminated: other_tool"), "{problems}");
}

#[test]
fn the_source_is_a_repository_with_one_commit() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let run = run(&corpus, &out, "print x", 20);
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(run.dir.join("workspace"))
            .args(args)
            .output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    assert_eq!(git(&["rev-list", "--count", "--all"]), "1\n");
    assert_eq!(git(&["remote"]), "");
    assert_eq!(git(&["status", "--porcelain"]), "");
}

#[test]
fn records_hold_no_prompt_and_no_host_path() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let run = run(&corpus, &out, "print a-distinctive-prompt", 20);
    let record = run.record.to_string();
    for private in [
        "a-distinctive-prompt",
        corpus.path().to_str().unwrap(),
        env!("CARGO_MANIFEST_DIR"),
    ] {
        assert!(!record.contains(private), "{private}");
    }
}

#[test]
fn output_inside_a_repository_and_answer_mounts_are_refused() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let inside = Path::new(env!("CARGO_TARGET_TMPDIR")).join("runs");
    let refused = invoke(corpus.path(), &inside, |_| {});
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("inside a git repository"));

    let refused = invoke(corpus.path(), out.path(), |c| {
        c["mounts"] = json!([{"host": corpus.path(), "guest": "/opt/tools/x"}]);
    });
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("would expose the corpus"));
}
