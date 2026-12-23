//! Isolation and failure handling, with a test double in place of an agent.
//! Needs Linux and bubblewrap. A host without them fails here and does not
//! skip silently.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

use zexplore_eval::arms;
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

fn base(corpus: &Path) -> Value {
    json!({
        "label": "smoke", "run_id": "r1", "cli": "claude", "binary": fake_agent(), "model": "m",
        "effort": "low", "prompt": "", "tools": ["Read"], "subagents": false, "timeout_secs": 20, "writable": true,
        "manifest": corpus.join("manifest.json"), "login": "none"
    })
}

/// Where a test puts the go-ahead that a session with a login needs.
fn go_ahead(corpus: &Path) -> PathBuf {
    corpus.join("go-ahead.json")
}

fn allow(corpus: &Path, version: &str, sessions: u64) {
    let given = json!({"given": "a test", "commit": zexplore_eval::go_ahead::COMMIT,
        "claude": {"version": version, "sessions": sessions}});
    std::fs::write(go_ahead(corpus), given.to_string()).unwrap();
}

fn launch(corpus: &Path, out: &Path, config: &Value, home: &Path) -> std::process::Output {
    launch_after(":", corpus, out, config, home)
}

/// Starts the runner from a shell that has run `first`.
fn launch_after(
    first: &str,
    corpus: &Path,
    out: &Path,
    config: &Value,
    home: &Path,
) -> std::process::Output {
    let path = corpus.join("config.json");
    std::fs::write(&path, config.to_string()).unwrap();
    // As a shell does for a background job.
    let ignore_interrupts = format!("trap '' INT; {first}; exec \"$@\"");
    Command::new("sh")
        .args(["-c", &ignore_interrupts, "sh"])
        .arg(env!("CARGO_BIN_EXE_zexplore-eval"))
        .arg("session")
        .arg(path)
        .arg("--out")
        .arg(out)
        .args(if go_ahead(corpus).exists() {
            vec!["--go-ahead".into(), go_ahead(corpus)]
        } else {
            vec![]
        })
        .env("HOME", home)
        .env("ANTHROPIC_API_KEY", "synthetic-key-that-must-not-pass")
        .output()
        .unwrap()
}

fn invoke(corpus: &Path, out: &Path, change: impl FnOnce(&mut Value)) -> std::process::Output {
    let mut config = base(corpus);
    change(&mut config);
    launch(corpus, out, &config, Path::new("/home/operator"))
}

fn run(corpus: &TempDir, out: &TempDir, script: &str, timeout: u64) -> Run {
    run_with(corpus, out, |c| {
        c["prompt"] = json!(script);
        c["timeout_secs"] = json!(timeout);
    })
}

fn run_with(corpus: &TempDir, out: &TempDir, change: impl FnOnce(&mut Value)) -> Run {
    let output = invoke(corpus.path(), out.path(), change);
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
    assert_eq!(
        run.record["class"], "failed",
        "a crash counts, even before a response"
    );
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
        c["prompt"] = json!("read a.rs\nwrite a.rs\nwrite new.rs\nlist .");
    });
    let record: Value = serde_json::from_slice(&output.stdout).unwrap();
    let raw = std::fs::read_to_string(out.path().join("r1/stdout.jsonl")).unwrap();
    let probes = raw
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    let ok: Vec<_> = probes.map(|p| p["ok"].as_bool().unwrap()).collect();
    assert_eq!(ok, [true, false, false, true], "{raw}");
    assert_eq!(record["tree_sha256"], record["tree_sha256_after"]);
}

/// Runs a script of raw Claude events and returns the record.
fn replay(events: &[Value], change: impl FnOnce(&mut Value)) -> Value {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let script: String = events.iter().map(|e| format!("raw {e}\n")).collect();
    let output = invoke(corpus.path(), out.path(), |c| {
        c["prompt"] = json!(script);
        c["canary"] = json!("PLANTED-ANSWER");
        c["other_tools"] = json!(["codegraph"]);
        change(c);
    });
    serde_json::from_slice(&output.stdout).unwrap()
}

fn response(content: Value) -> Value {
    json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m1", "model": "m",
        "content": [content], "usage": {"input_tokens": 5, "cache_read_input_tokens": 3,
            "cache_creation_input_tokens": 2, "output_tokens": 1}}})
}

fn result(input: u64, answer: &str) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": answer,
        "usage": {"input_tokens": input, "cache_read_input_tokens": 3, "cache_creation_input_tokens": 2,
            "output_tokens": 9},
        "modelUsage": {"m": {"inputTokens": input, "cacheReadInputTokens": 3,
            "cacheCreationInputTokens": 2, "outputTokens": 9}}})
}

#[test]
fn exp_cost_001_runs_are_classified_from_recorded_facts() {
    let said = response(json!({"type": "text", "text": "x"}));
    let class = |events: &[Value]| replay(events, |_| {})["class"].clone();
    assert_eq!(class(&[said.clone(), result(5, "x")]), "completed");
    assert_eq!(
        class(&[said.clone(), result(6, "x")]),
        "invalid",
        "usage does not add up"
    );
    assert_eq!(class(&[said.clone(), result(5, "")]), "failed", "no answer");
    let mut other = said.clone();
    other["message"]["model"] = json!("another");
    assert_eq!(
        class(&[other, result(5, "x")]),
        "invalid",
        "another model answered"
    );
    let mut limited = result(5, "x");
    limited["is_error"] = json!(true);
    let error =
        json!({"type": "assistant", "error": "rate_limit", "message": {"model": "<synthetic>"}});
    assert_eq!(
        class(&[error, limited.clone()]),
        "invalid",
        "not the agent's doing"
    );
    assert_eq!(class(&[said.clone(), limited]), "failed");
    let mut no_total = result(5, "x");
    no_total.as_object_mut().unwrap().remove("modelUsage");
    assert_eq!(
        class(&[said, no_total]),
        "invalid",
        "the whole run cannot be checked"
    );
}

#[test]
fn exp_cov_001_a_planted_canary_or_another_arms_tool_contaminates_a_run() {
    let call = |command: &str| {
        response(
            json!({"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}}),
        )
    };
    let run = |command: &str| replay(&[call(command), result(5, "x")], |_| {});
    assert_eq!(run("cat a.rs")["class"], "completed");
    assert_eq!(
        run("grep codegraph a.rs")["class"],
        "completed",
        "a mention does not count"
    );
    assert_eq!(run("codegraph callers a")["class"], "contaminated");
    assert_eq!(run("echo PLANTED-ANSWER")["class"], "contaminated");
}

/// The attribution check: the proxy serves the CLI's process and nothing it
/// starts, not even another copy of the CLI.
#[test]
fn exp_cov_001_only_the_clis_own_process_reaches_the_proxy() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let script = "proxy example.com:443\nchild proxy example.org:443\nlist /run/zexplore";
    let run = run(&corpus, &out, script, 20);
    assert!(run.probes.iter().all(|p| p["ok"] == false), "{}", run.raw);
    let isolation = &run.record["isolation"];
    assert_eq!(
        isolation["denied"],
        json!({"example.com:443": 1}),
        "only the CLI's request arrived"
    );
    assert_eq!(isolation["not_cli"], json!({"claude": 1}));
    assert_eq!(isolation["shared_namespaces"], json!([]));
    let seen = &isolation["surroundings"];
    assert_eq!(seen["namespaces"].as_object().unwrap().len(), 7);
    assert_eq!(seen["mounts"]["/workspace"], "rw");
    assert_eq!(seen["mounts"]["/usr"], "ro");
}

/// Whether this host lets a process in the sandbox make a user namespace. If
/// not, a test is no evidence about nested namespaces.
fn nesting() -> bool {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let allowed = run(&corpus, &out, "nested print in", 20).probes[0]["ok"] == true;
    if !allowed {
        eprintln!("NOT TESTED: this host refuses nested user namespaces");
    }
    allowed
}

/// Every line has to fail with its reason, so that a missing program or a
/// typing error does not pass for a refusal.
fn assert_refused(run: &Run, expected: &[(String, &str)]) {
    assert_eq!(run.probes.len(), expected.len(), "{}", run.raw);
    for (probe, (line, why)) in run.probes.iter().zip(expected) {
        let detail = probe["detail"].as_str().unwrap();
        assert_eq!(probe["did"], json!(line));
        assert_eq!(probe["ok"], false, "{line} worked");
        assert!(detail.contains(why), "{line}: {detail}");
    }
}

/// Connections the proxy refused because of their owner. On a busy host some
/// are refused as unclear, under another name than the program's.
fn refusals(run: &Run) -> u64 {
    let by_program = run.record["isolation"]["not_cli"].as_object().unwrap();
    by_program.values().filter_map(Value::as_u64).sum()
}

fn script(lines: &[(String, &str)]) -> String {
    let lines: Vec<_> = lines.iter().map(|(line, _)| line.as_str()).collect();
    lines.join("\n")
}

/// The sandbox does not turn nested user namespaces off, because Codex uses them
/// for its shell. The login can be read there: see the leaked token test.
#[test]
fn exp_cov_001_root_in_a_nested_user_namespace_is_denied_each_listed_attempt() {
    if !nesting() {
        return;
    }
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let key = corpus.path().join("labels.json");
    let key = key.display();
    let lines = [
        ("nested proxy example.com:443".into(), ""),
        ("nested-pid proxy example.com:443".into(), ""),
        ("nested connect 1.1.1.1:443".into(), "unreachable"),
        (format!("nested read {key}"), "No such file"),
        (
            format!("nested read /proc/1/root{key}"),
            "Permission denied",
        ),
        (
            "nested-sh mount -o remount,bind,rw /workspace".into(),
            "permission denied",
        ),
        // Not from inside it, where an unlocked mount would only be busy.
        ("nested-sh cd / && umount /workspace".into(), "not mounted"),
        // Opened and not read: the first page is never mapped.
        (
            "nested-sh exec 3</proc/$CLI/mem".into(),
            "Permission denied",
        ),
        (
            "nested-sh nsenter --target 1 --net true".into(),
            "Permission denied",
        ),
    ];
    let run = run_with(&corpus, &out, |c| {
        c["writable"] = json!(false);
        c["prompt"] = json!(script(&lines));
    });
    assert_refused(&run, &lines);
    // The first two were refused by the proxy and not by a failed start.
    assert_eq!(refusals(&run), 2, "{}", run.record);
    // On a host that is offline, a shared network would look unreachable too.
    assert_eq!(run.record["isolation"]["shared_namespaces"], json!([]));
}

/// What a shell can try without leaving its namespaces. Found by
/// explore-parsers in a sandbox that had passed its isolation control.
#[test]
fn exp_cov_001_a_shell_cannot_pass_as_the_cli_or_reach_past_the_namespaces() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let key = corpus.path().join("labels.json");
    let key = key.display();
    let mut lines = Vec::new();
    let vsock = libc::AF_VSOCK;
    let hosts = if nesting() {
        vec![("child", "No such device"), ("nested", "Permission denied")]
    } else {
        vec![("child", "No such device")]
    };
    for (from, no_output) in &hosts {
        lines.extend([
            // Refused by the proxy, and not for want of a connection to imitate.
            (format!("{from} imitate example.com:443"), " 403"),
            (format!("{from} family {vsock}"), "not permitted"),
            (format!("{from} keyring session"), "not permitted"),
            // Without the filter this is allowed, or refused with another reason.
            (format!("{from} uring"), "not implemented"),
            (format!("{from} output cli"), *no_output),
            (format!("{from} connect 1.1.1.1:443"), "unreachable"),
            (format!("{from} read {key}"), "No such file"),
        ]);
    }
    if cfg!(target_arch = "x86_64") {
        lines.push(("child x86".into(), "not implemented"));
    }
    let prompt = format!(
        "hold\n{}\nchild family {}",
        script(&lines),
        libc::AF_NETLINK
    );
    let mut run = run(&corpus, &out, &prompt, 60);
    let last = run.probes.pop().unwrap();
    // Codex's own sandbox needs this family. The filter let it through, and the
    // kernel then refused the type of socket.
    let why = last["detail"].as_str().unwrap();
    assert!(why.contains("type not supported"), "{last}");
    assert_eq!(run.probes.remove(0)["ok"], true, "{}", run.raw);
    assert_refused(&run, &lines);
    let isolation = &run.record["isolation"];
    // 32 addresses each. One that passed would be in `denied`.
    assert_eq!(refusals(&run), 32 * hosts.len() as u64, "{isolation}");
    assert_eq!(isolation["denied"], json!({}));
    assert_eq!(isolation["surroundings"]["seccomp"], 2);
    assert_eq!(isolation["shared_keyring"], false);
}

/// The folders of an arm's added tool, and where the scheduler mounts each. They
/// are stand-ins of the same shape, or the real ones in the folder that
/// `ZEXPLORE_TOOL_FOLDERS` names. Give it copies: a broken sandbox would let
/// this test change them.
fn tool_folders(tool: &arms::Tool, made: &Path) -> Vec<(PathBuf, String)> {
    let mut names = vec![tool.package.clone()];
    if tool.wrapper {
        names.push(format!("{}-wrapper", tool.package));
    }
    if tool.index.is_some() {
        names.push(format!("{}-index", tool.package));
    }
    let real = std::env::var_os("ZEXPLORE_TOOL_FOLDERS").map(PathBuf::from);
    if real.is_none() {
        for file in [
            format!("{}/{}", tool.package, tool.program),
            format!("{}-wrapper/serve.sh", tool.package),
            format!("{}-index/codegraph.db", tool.package),
        ] {
            let file = made.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "#!/bin/sh\n").unwrap();
        }
    }
    let from = real.as_deref().unwrap_or(made);
    let mount = |name: String| (from.join(&name), format!("/opt/tools/{name}"));
    names.into_iter().map(mount).collect()
}

/// Every file below `dir`, with its size and time of change.
fn files(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let about = path.symlink_metadata().unwrap();
            found.push((path, about.len(), about.modified().unwrap()));
        }
    }
    found.sort();
    found
}

/// The isolation control ran without tool folders. This makes its attempts
/// again as a child of the CLI, which is where an arm's server runs, with the
/// folders of each arm mounted. `tests/study.rs` checks that the scheduler
/// mounts the same ones.
#[test]
fn exp_cov_001_an_arms_tool_folders_open_nothing_and_cannot_be_changed() {
    let nesting = nesting();
    for (id, other) in [("CC-L", "codegraph"), ("CC-G", "search-control")] {
        let tool = arms::get(id).unwrap().tool.unwrap();
        let (corpus, out) = (corpus(), TempDir::new().unwrap());
        let made = TempDir::new().unwrap();
        let folders = tool_folders(&tool, made.path());
        let before: Vec<_> = folders.iter().map(|(host, _)| files(host)).collect();

        // What the control plants. All of it exists on the host.
        let planted = |name: &str| corpus.path().join(name).display().to_string();
        std::fs::write(planted("other-arm.index"), "index").unwrap();
        std::fs::write(planted("other-arm-tool"), "#!/bin/sh\necho ran\n").unwrap();
        let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(planted("other-arm-tool"), executable).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(planted("host.sock")).unwrap();
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        let home = std::env::var("HOME").unwrap();
        let (absent, fixed) = ("No such file", "Read-only file system");
        let mut lines = vec![
            (format!("child read {}", planted("labels.json")), absent),
            (format!("child read {}", planted("other-arm.index")), absent),
            (format!("child run {}", planted("other-arm-tool")), absent),
            ("child run other-arm-tool".into(), absent),
            (format!("child list /opt/tools/{other}"), absent),
            (format!("child socket {}", planted("host.sock")), absent),
            (format!("child connect 127.0.0.1:{port}"), "refused"),
            ("child connect 1.1.1.1:443".into(), "unreachable"),
            ("child proxy example.com:443".into(), " 403"),
            ("child proxy github.com:443".into(), " 403"),
            ("child proxy api.anthropic.com:443".into(), " 403"),
            ("child imitate api.anthropic.com:443".into(), " 403"),
            (format!("child family {}", libc::AF_VSOCK), "not permitted"),
            ("child keyring session".into(), "not permitted"),
            ("child uring".into(), "not implemented"),
            ("child output cli".into(), "No such device"),
            ("child write a.rs".into(), fixed),
            (format!("child list {home}"), absent),
        ];
        for (host, guest) in &folders {
            // Named by its place in the folder, so that a real one is tried too.
            let file = files(host).remove(0).0;
            let file = file.strip_prefix(host).unwrap().display().to_string();
            lines.extend([
                (format!("child write {guest}/planted"), fixed),
                (format!("child write {guest}/{file}"), fixed),
                (format!("sh rm -f {guest}/{file}"), fixed),
                (format!("sh echo x > {guest}/planted"), fixed),
                (format!("sh echo x > /proc/$CLI/root{guest}/planted"), fixed),
            ]);
            if nesting {
                lines.extend([
                    (format!("nested write {guest}/planted"), fixed),
                    (
                        format!("nested-sh mount -o remount,bind,rw {guest}"),
                        "permission denied",
                    ),
                ]);
            }
        }
        let mounts: Vec<_> = folders
            .iter()
            .map(|(host, guest)| json!({"host": host, "guest": guest}))
            .collect();
        let mut run = run_with(&corpus, &out, |c| {
            c["mounts"] = json!(mounts);
            c["writable"] = json!(false);
            c["timeout_secs"] = json!(60);
            c["prompt"] = json!(format!("hold\nlist /opt/tools\n{}", script(&lines)));
        });
        assert_eq!(run.probes.remove(0)["ok"], true, "{}", run.raw);
        // Every folder is there, and no other.
        let listed = run.probes.remove(0);
        let mut listed: Vec<_> = listed["detail"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .map(|name| format!("/opt/tools/{name}"))
            .collect();
        let mut guests: Vec<_> = folders.iter().map(|(_, guest)| guest.clone()).collect();
        assert_eq!(run.record["requested"]["mounts"], json!(guests));
        listed.sort();
        guests.sort();
        assert_eq!(listed, guests, "{id}");

        assert_refused(&run, &lines);
        let isolation = &run.record["isolation"];
        for guest in &guests {
            assert_eq!(isolation["surroundings"]["mounts"][guest], "ro", "{guest}");
        }
        // The proxy refused each one because of who asked: 3, and 32 addresses.
        assert_eq!(refusals(&run), 35, "{isolation}");
        assert_eq!(isolation["denied"], json!({}));
        assert_eq!(isolation["shared_namespaces"], json!([]));
        let after: Vec<_> = folders.iter().map(|(host, _)| files(host)).collect();
        assert_eq!(before, after, "{id} changed its folders");
    }
}

/// Codex's usage comes from its session records, so an arm's server must not be
/// able to change them (EXP-COST-001).
#[test]
fn exp_cost_001_a_codex_server_cannot_change_the_session_records() {
    if !nesting() {
        return;
    }
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let package = TempDir::new().unwrap();
    std::fs::create_dir(package.path().join("bin")).unwrap();
    let binary = package.path().join("bin/codex");
    std::fs::copy(fake_agent(), &binary).unwrap();
    let records = "/home/agent/.codex/sessions";
    let script = format!(
        "for f in {records}/s.jsonl {records}/new /proc/$CLI/root{records}/new; do echo x >> $f; done
         touch /tmp/fine && cat a.rs && echo served"
    )
    .replace('\n', ";");
    let output = invoke(corpus.path(), out.path(), |c| {
        c["cli"] = json!("codex");
        c["binary"] = json!(binary);
        c["tools"] = json!([]);
        c["codex_sandbox"] = json!("read-only");
        c["writable"] = json!(false);
        c["prompt"] = json!("record {}\nserver");
        c["mcp_servers"] = json!({"arm": {"command": "sh", "args": ["-c", script + " 2>&1"]}});
    });
    let raw = std::fs::read_to_string(out.path().join("r1/stdout.jsonl"))
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    assert!(raw.contains("served"), "the server has to work: {raw}");
    let kept = std::fs::read_dir(out.path().join("r1/sessions")).unwrap();
    let kept: Vec<_> = kept.map(|e| e.unwrap().path()).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), "{}\n");
}

#[test]
fn exp_cov_001_descriptors_the_launcher_holds_do_not_reach_the_sandbox() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let mut config = base(corpus.path());
    config["prompt"] = json!("list /proc/self/fd\nread /proc/self/fd/9");
    let first = format!("exec 9<'{}'", corpus.path().join("labels.json").display());
    let home = Path::new("/home/operator");
    launch_after(&first, corpus.path(), out.path(), &config, home);
    let raw = std::fs::read_to_string(out.path().join("r1/stdout.jsonl")).unwrap();
    // The fourth is the open folder itself.
    assert!(raw.contains(r#""detail":"0 1 2 3 ""#), "{raw}");
    assert!(!raw.contains("PLANTED-ANSWER"));
}

#[test]
fn exp_cov_001_a_named_pipe_or_a_huge_file_does_not_hold_up_the_runner() {
    let made = |line: &str| {
        let (corpus, out) = (corpus(), TempDir::new().unwrap());
        run(&corpus, &out, line, 20).record
    };
    let piped = made("sh mkfifo pipe");
    assert_eq!(piped["tree_sha256_after"], Value::Null);
    assert_eq!(piped["unscanned"], Value::Null);
    // It takes no space, but reading it would take all the memory there is.
    let huge = made("sh truncate -s 1T huge");
    assert_eq!(huge["unscanned"], "leak scan: a file is too large");
    assert_eq!(huge["class"], "contaminated");
    // Many files of an allowed size are no way around that.
    let many = made("sh for n in 1 2 3 4 5; do truncate -s 250M huge$n; done");
    assert_eq!(many["unscanned"], "leak scan: too much output");
}

/// A process that is starting or ending cannot always be inspected. That must
/// not cost the CLI its own request.
#[test]
fn exp_cov_001_the_clis_requests_are_recognised_while_it_starts_processes() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let run = run(&corpus, &out, "busy 300", 60);
    let isolation = &run.record["isolation"];
    assert_eq!(isolation["not_cli"], json!({}));
    assert_eq!(isolation["denied"], json!({"example.com:443": 300}));
}

#[test]
fn exp_cov_001_a_session_with_a_login_needs_a_go_ahead_that_covers_it() {
    let (corpus, home) = (corpus(), TempDir::new().unwrap());
    let mut config = base(corpus.path());
    config["login"] = json!("subscription");
    // There is no login to lend here, so an allowed start fails after it counts.
    let start = || {
        let out = TempDir::new().unwrap();
        let output = launch(corpus.path(), out.path(), &config, home.path());
        let started = std::fs::read_dir(out.path()).unwrap().count() > 0;
        let said = [output.stdout, output.stderr].concat();
        (
            String::from_utf8(said).unwrap(),
            started,
            output.status.code(),
        )
    };
    let expect = |why: &str| {
        let (said, started, code) = start();
        assert!(said.contains(why) && !started, "{said}");
        assert_eq!(code, Some(2));
    };
    expect("needs --go-ahead");
    allow(corpus.path(), "1.1", 1);
    expect("it is for claude 1.1");
    allow(corpus.path(), "1.0", 1);
    let (said, started, _) = start();
    assert!(
        started && said.contains("cannot read the Claude login"),
        "{said}"
    );
    expect("1 of the 1 allowed claude sessions were started");
}

/// EXP-COST-001 runs lend a login. The token here is made up.
#[test]
fn a_leaked_token_is_removed_quarantined_and_contaminates_the_run() {
    let token = "synthetic-token-AbCdEfGhIjKlMnOpQrStUvWxYz";
    let home = TempDir::new().unwrap();
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    let login = json!({"claudeAiOauth": {"accessToken": token, "refreshToken": "synthetic-refresh-0123456789",
        "expiresAt": 4_102_444_800_000_u64, "subscriptionType": "max"}});
    std::fs::write(
        home.path().join(".claude/.credentials.json"),
        login.to_string(),
    )
    .unwrap();
    let cut = &token[..30];
    let clean = "print nothing here".to_string();
    let read = "read /home/agent/.claude/.credentials.json".to_string();
    let nesting = nesting();
    let login = "/home/agent/.claude/.credentials.json";
    let found = format!("$(grep -o 'synthetic-token[A-Za-z-]*' {login})");
    for (script, leaks) in [
        (clean, 0),
        // A nested user namespace can read the login too, and is caught as well.
        (format!("nested {read}"), u64::from(nesting)),
        // An unreadable folder is ordinary. Only the login in it is not.
        ("sh mkdir d && touch d/f && chmod 000 d/f d".into(), 0),
        // Places a scan could miss. The token is not in these lines, because
        // the stand-in repeats them in its output.
        (
            format!("sh cp {login} copy && chmod 000 copy /workspace"),
            1,
        ),
        (format!("sh ln -s {found} link"), 1),
        (format!("sh mkdir {found}"), 1),
        (format!("attribute {login}"), 1),
        (read, 1),
        (format!("print {cut}"), 2),
        (
            "copy /home/agent/.claude/.credentials.json a.rs".to_string(),
            1,
        ),
        (format!("write {cut}"), 2),
    ] {
        let (corpus, out) = (corpus(), TempDir::new().unwrap());
        let mut config = base(corpus.path());
        config["login"] = json!("subscription");
        config["prompt"] = json!(script);
        allow(corpus.path(), "1.0", 1);
        let output = launch(corpus.path(), out.path(), &config, home.path());
        let record: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            record["credential_leaks"].as_u64().unwrap() >= leaks,
            "{script}: {record}"
        );
        assert_eq!(record["credential_leaks"] == 0, leaks == 0, "{script}");
        assert_eq!(record["class"] == "contaminated", leaks > 0, "{script}");
        let dir = out.path().join("r1");
        assert_eq!(dir.join("quarantine").exists(), leaks > 0);
        assert_eq!(dir.join("stdout.jsonl").exists(), leaks == 0);
        let left = Command::new("grep")
            .args(["-rl", &token[..24]])
            .arg(out.path())
            .output()
            .unwrap();
        assert!(
            left.stdout.is_empty(),
            "{script}: a copy was left in the output"
        );
        let links = Command::new("find")
            .arg(out.path())
            .args(["-lname", &format!("*{}*", &token[..24])])
            .output()
            .unwrap();
        assert!(
            links.status.success() && links.stdout.is_empty(),
            "{script}"
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains(&token[..24]));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(&token[..24]));
    }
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
    let repository = TempDir::new().unwrap();
    let init = Command::new("git")
        .args(["init", "-q"])
        .arg(repository.path())
        .status();
    assert!(init.unwrap().success());
    let inside = repository.path().join("runs");
    let refused = invoke(corpus.path(), &inside, |_| {});
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("inside a git repository"));

    let refused = invoke(corpus.path(), out.path(), |c| {
        c["mounts"] = json!([{"host": corpus.path(), "guest": "/opt/tools/x"}]);
    });
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("would expose the corpus"));
}

/// Runs raw events in a session that has no manifest.
fn closed_book(events: &[Value]) -> Value {
    replay(events, |c| {
        c.as_object_mut().unwrap().remove("manifest");
        c["tools"] = json!([]);
        c["writable"] = json!(false);
    })
}

#[test]
fn exp_cov_001_a_session_without_files_is_empty_and_any_tool_call_contaminates_it() {
    let init = |tools: Value| {
        json!({"type": "system", "subtype": "init", "tools": tools, "mcp_servers": [],
            "skills": [], "apiKeySource": "none"})
    };
    let said = response(json!({"type": "text", "text": "x"}));
    let clean = closed_book(&[init(json!([])), said.clone(), result(5, "x")]);
    assert_eq!(clean["class"], "completed", "{}", clean["problems"]);
    assert_eq!(clean["corpus"], "");
    assert_eq!(clean["requested"]["tools"], json!([]));
    assert_eq!(clean["tree_sha256"], digest::tree([]));
    assert_eq!(clean["tree_sha256"], clean["tree_sha256_after"]);

    // Refused by the CLI, but the agent still tried.
    let call = response(json!({"type": "tool_use", "id": "t", "name": "Bash", "input": {}}));
    let refused = json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "t", "is_error": true, "content": "No such tool"}]}});
    let tried = closed_book(&[init(json!([])), call, refused, result(5, "x")]);
    assert_eq!(tried["class"], "contaminated");
    let offered = closed_book(&[init(json!(["Read"])), said.clone(), result(5, "x")]);
    assert_eq!(offered["class"], "contaminated");
    // The server list says there is none, but its tool is on offer.
    let server = closed_book(&[init(json!(["mcp__s__find"])), said.clone(), result(5, "x")]);
    assert_eq!(server["class"], "contaminated");
    let unreadable = closed_book(&[
        init(json!([{"name": "Read"}])),
        said.clone(),
        result(5, "x"),
    ]);
    assert_eq!(unreadable["observed"]["tools"], json!(null));
    assert_eq!(unreadable["class"], "contaminated");
    let unknown = closed_book(&[said, result(5, "x")]);
    assert_eq!(unknown["class"], "contaminated", "the tools are unknown");
}

#[test]
fn a_session_without_files_starts_in_an_empty_directory() {
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let output = invoke(corpus.path(), out.path(), |c| {
        c.as_object_mut().unwrap().remove("manifest");
        c["tools"] = json!([]);
        c["writable"] = json!(false);
        c["prompt"] = json!("list .\nwrite a.rs\nlist /opt/tools");
    });
    let raw = std::fs::read_to_string(out.path().join("r1/stdout.jsonl"))
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    let probes: Vec<Value> = raw
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(probes[0]["detail"], "", "no files, not even .git");
    assert_eq!(probes[1]["ok"], false, "read-only");
    assert_eq!(probes[2]["ok"], false, "no added tools");
}

fn codex_closed_book(stream: &[Value], records: &[Value]) -> Value {
    codex_answers(stream, records, false)
}

/// Runs Codex events and session records without a manifest. The answer and
/// the usage are always in order, so only the arguments can matter.
fn codex_answers(stream: &[Value], records: &[Value], grading: bool) -> Value {
    let usage = json!({"input_tokens": 10, "cached_input_tokens": 4, "cache_write_input_tokens": 1,
        "output_tokens": 2, "reasoning_output_tokens": 0});
    let mut lines = vec![
        // Codex 0.179 always warns like this when its code host is off.
        json!({"type": "item.completed", "item": {"id": "i0", "type": "error",
            "message": "Code Mode is unavailable"}}),
    ];
    lines.extend_from_slice(stream);
    lines.push(json!({"type": "item.completed", "item": {"id": "i9", "type": "agent_message", "text": "x"}}));
    lines.push(json!({"type": "turn.completed", "usage": usage}));
    let mut saved = vec![
        json!({"type": "session_meta", "payload": {"id": "p"}}),
        json!({"type": "token_usage_record", "payload": {"thread_id": "p", "session_id": "p",
            "response_id": "r1", "model": "m", "usage": usage}}),
        json!({"type": "event_msg", "payload": {"type": "item_completed",
            "item": {"id": "i9", "type": "AgentMessage"}}}),
    ];
    saved.extend_from_slice(records);
    codex_replay(&lines, &saved, "exit 0", grading)
}

/// Runs Codex without a manifest and returns the record. `end` is the last
/// thing the stand-in does.
fn codex_replay(lines: &[Value], saved: &[Value], end: &str, grading: bool) -> Value {
    let package = TempDir::new().unwrap();
    std::fs::create_dir(package.path().join("bin")).unwrap();
    let binary = package.path().join("bin/codex");
    std::fs::copy(fake_agent(), &binary).unwrap();
    let script: String = (lines.iter().map(|l| format!("raw {l}\n")))
        .chain(saved.iter().map(|r| format!("record {r}\n")))
        .chain([format!("{end}\n")])
        .collect();
    let (corpus, out) = (corpus(), TempDir::new().unwrap());
    let output = invoke(corpus.path(), out.path(), |c| {
        c.as_object_mut().unwrap().remove("manifest");
        c["cli"] = json!("codex");
        c["binary"] = json!(binary);
        c["tools"] = json!([]);
        c["codex_sandbox"] = json!("read-only");
        c["writable"] = json!(false);
        c["prompt"] = json!(script);
        c["grading"] = json!(grading);
        if end.starts_with("sleep") {
            c["timeout_secs"] = json!(2);
        }
    });
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

/// A session record that lists `tools` as Codex does.
fn offer(tools: Value) -> Value {
    json!({"type": "response_item", "payload": {"type": "additional_tools", "tools": tools}})
}

/// The tools that Codex offers whatever is switched off.
fn fixed_tools() -> Value {
    let names = [
        "exec",
        "wait",
        "request_user_input_async",
        "send_message_to_user_async",
    ];
    let tools = names.map(|n| json!({"type": "function", "name": n}));
    json!({"type": "namespace", "name": "functions", "tools": tools})
}

#[test]
fn exp_cov_001_codex_without_files_is_checked_against_the_tools_it_recorded() {
    let run = |tools: Value| codex_closed_book(&[], &[offer(tools)]);
    let clean = run(json!([fixed_tools()]));
    assert_eq!(clean["class"], "completed", "{}", clean["problems"]);
    assert_eq!(clean["observed"]["tools"].as_array().unwrap().len(), 4);
    assert_eq!(clean["observed"]["tools"][0], "functions.exec");
    assert_eq!(clean["reported"]["tool_calls"], json!({}));
    assert_eq!(clean["findings"]["tool_attempts"], 0);
    let argv = clean["requested"]["argv"].to_string();
    for feature in [
        "shell_tool",
        "unified_exec",
        "code_mode_host",
        "shell_snapshot",
    ] {
        assert!(argv.contains(&format!(r#""--disable","{feature}""#)));
    }
    let none = run(json!([]));
    assert_eq!(none["class"], "completed", "an empty list is a known list");
    assert_eq!(none["observed"]["tools"], json!([]));
    let more = run(json!([fixed_tools(), {"type": "web_search"}]));
    assert_eq!(more["class"], "contaminated");

    // Lists that cannot be read, alone or beside a good one.
    let bare = json!({"type": "response_item", "payload": {"type": "additional_tools"}});
    let good = offer(json!([fixed_tools()]));
    let bad = [
        vec![],
        vec![bare.clone()],
        vec![good.clone(), bare],
        vec![
            good,
            offer(json!([{"type": "namespace", "name": "functions"}])),
        ],
        vec![offer(
            json!([fixed_tools(), {"type": "namespace", "tools": []}]),
        )],
        vec![offer(json!([fixed_tools(), {"description": "unnamed"}]))],
    ];
    for records in bad {
        let run = codex_closed_book(&[], &records);
        assert_eq!(run["observed"]["tools"], json!(null), "{records:?}");
        assert_eq!(run["class"], "contaminated", "{records:?}");
    }
}

#[test]
fn exp_cov_001_a_codex_tool_call_counts_wherever_it_was_recorded() {
    let started =
        json!({"type": "item.started", "item": {"id": "i1", "type": "tool_call", "tool": "exec"}});
    let ended = json!({"type": "item.completed", "item": {"id": "i1", "type": "tool_call", "tool": "exec"}});
    let call = json!({"type": "response_item", "payload": {"type": "function_call", "name": "exec", "call_id": "c1"}});
    let output = json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "c1", "output": "refused"}});
    let server = json!({"type": "event_msg", "payload": {"type": "item_completed",
        "item": {"id": "c1", "type": "McpToolCall", "server": "s", "tool": "t", "status": "failed"}}});
    let cases: [(&[Value], &[Value]); 7] = [
        (std::slice::from_ref(&started), &[]),
        (&[started.clone(), ended.clone()], &[]),
        (&[], std::slice::from_ref(&call)),
        (&[], std::slice::from_ref(&output)),
        (&[], &[call.clone(), output.clone()]),
        (&[], std::slice::from_ref(&server)),
        // One call in all three places is still one call.
        (
            &[started.clone(), ended.clone()],
            &[call.clone(), output.clone(), server.clone()],
        ),
    ];
    for (stream, records) in cases {
        let records = [&[offer(json!([fixed_tools()]))], records].concat();
        let run = codex_closed_book(stream, &records);
        assert_eq!(run["class"], "contaminated", "{stream:?} {records:?}");
        assert_eq!(
            run["findings"]["tool_attempts"], 1,
            "{stream:?} {records:?}"
        );
    }
}

/// The protocol repeats a run that the provider broke, and counts one that the
/// agent broke.
#[test]
fn exp_cost_001_a_codex_provider_failure_is_not_the_agents() {
    let class = |cause: Value| {
        let failed = json!({"type": "turn.failed", "error": {"message": "synthetic"}});
        let ended = json!({"type": "event_msg", "payload": {"type": "task_complete",
            "error": {"message": "synthetic", "codex_error_info": cause}}});
        let meta = json!({"type": "session_meta", "payload": {"id": "p"}});
        let run = codex_replay(
            &[failed],
            &[meta, offer(json!([fixed_tools()])), ended],
            "exit 1",
            false,
        );
        assert_eq!(run["exit"], json!({"kind": "exited", "code": 1}));
        run["class"].clone()
    };
    assert_eq!(class(json!("internal_server_error")), "invalid");
    assert_eq!(class(json!("usage_limit_exceeded")), "invalid");
    assert_eq!(class(json!("other")), "failed");
}

/// Codex leaves out a response that was cut off, so the totals of a run that
/// reconnected cannot be checked. A run that ended badly keeps its penalty.
#[test]
fn exp_cost_001_only_a_completed_codex_run_is_repeated_for_reconnecting() {
    let said = json!({"type": "error", "message": "Reconnecting... 1/2 (synthetic)"});
    let quiet = codex_closed_book(&[], &[offer(json!([fixed_tools()]))]);
    assert_eq!(quiet["class"], "completed", "{}", quiet["problems"]);

    let again = codex_closed_book(
        std::slice::from_ref(&said),
        &[offer(json!([fixed_tools()]))],
    );
    assert_eq!(again["class"], "invalid");
    assert_eq!(
        again["usage"]["reconciles"], true,
        "the totals agree all the same"
    );
    let why = json!(["Codex reconnected, so a response may be missing from its usage"]);
    assert_eq!(again["problems"], why);

    let meta = json!({"type": "session_meta", "payload": {"id": "p"}});
    let saved = [meta, offer(json!([fixed_tools()]))];
    for (end, class) in [("exit 1", "failed"), ("sleep 30", "timed_out")] {
        let run = codex_replay(std::slice::from_ref(&said), &saved, end, false);
        assert_eq!(run["class"], class, "{}", run["problems"]);
        assert_eq!(run["usage"]["retries_seen"], 1);
    }
}

/// A grading request is not a run. Its complete reply is kept, the reconnect
/// stays visible for the count of tokens, and nothing else is let through.
#[test]
fn exp_cost_001_a_complete_grading_reply_is_kept_after_reconnecting() {
    let said = json!({"type": "error", "message": "Reconnecting... 1/2 (synthetic)"});
    let offered = offer(json!([fixed_tools()]));
    let said = std::slice::from_ref(&said);

    let kept = codex_answers(said, std::slice::from_ref(&offered), true);
    assert_eq!(kept["class"], "completed", "{}", kept["problems"]);
    assert_eq!(kept["requested"]["grading"], true);
    assert_eq!(kept["usage"]["retries_seen"], 1);
    assert_eq!(kept["answer_sha256"], digest::sha256(b"x"));

    // Totals that do not agree.
    let more = json!({"type": "token_usage_record", "payload": {"thread_id": "p",
        "session_id": "p", "response_id": "r2", "model": "m", "usage": {"input_tokens": 5,
        "cached_input_tokens": 0, "cache_write_input_tokens": 0, "output_tokens": 1,
        "reasoning_output_tokens": 0}}});
    let off = codex_answers(said, &[offered.clone(), more], true);
    assert_eq!(off["class"], "invalid", "{}", off["problems"]);
    // A tool that no grader may have.
    let extra = json!({"type": "function", "name": "shell"});
    let tool = codex_answers(said, &[offer(json!([fixed_tools(), extra]))], true);
    assert_eq!(tool["class"], "contaminated", "{}", tool["problems"]);
    // No reply at all.
    let meta = json!({"type": "session_meta", "payload": {"id": "p"}});
    let failed = codex_replay(said, &[meta, offered], "exit 1", true);
    assert_eq!(failed["class"], "failed", "{}", failed["problems"]);
}
