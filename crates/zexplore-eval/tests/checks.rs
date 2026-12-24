//! Checks that guard the budget and decide which sessions count, each shown to
//! refuse what it is there for. No login, no model and no provider is used.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Output};

use zexplore_eval::go_ahead;
use zexplore_eval::host::TempDir;
use zexplore_eval::limits::{self, Limits};
use zexplore_eval::usage::Cli;

fn claude(info: Value) -> Limits {
    let event = json!({"type": "rate_limit_event", "rate_limit_info": info});
    limits::read(Cli::Claude, &event.to_string(), &[])
}

#[test]
fn exp_cost_001_a_claude_window_at_its_limit_pauses_without_a_figure() {
    let window = |at_limit: bool| {
        claude(json!({"status": "allowed", "usageScopes": {"others": {
            "a": {"at_limit": at_limit, "resets_at": 100}}}}))
    };
    let full = window(true);
    assert_eq!(full.pause.unwrap(), "the a limit is reached");
    assert_eq!(full.resets_at_unix_s, Some(100));
    assert_eq!(window(false).pause, None);
}

#[test]
fn exp_cost_001_a_codex_session_that_reached_a_limit_is_a_denial() {
    let session = |reached: Value| {
        let record = json!({"type": "event_msg", "payload": {"type": "token_count",
            "rate_limits": {"primary": {"used_percent": 20.0}, "rate_limit_reached_type": reached}}});
        limits::read(Cli::Codex, "", &[record.to_string()])
    };
    let reached = session(json!("rate_limit_reached"));
    assert!(reached.denied && reached.pause.is_some());
    let open = session(Value::Null);
    assert!(!open.denied && open.pause.is_none());
}

/// The weekly window can be the second one.
#[test]
fn exp_cost_001_both_windows_of_a_codex_account_reading_count() {
    let read = |secondary: u64| {
        let window = |used: u64| json!({"usedPercent": used, "resetsAt": 1000});
        let reply = json!({"ordinaryUsageAllowed": true,
            "rateLimits": {"primary": window(10), "secondary": window(secondary)}});
        limits::account(&reply, 999)
    };
    let (full, refusal) = read(80);
    assert_eq!(refusal.unwrap(), "the secondary limit is at 80%");
    assert_eq!(full.highest, Some(0.8));
    assert_eq!(full.windows["codex/secondary"], 0.8);
    assert_eq!(read(79).1, None);
}

#[test]
fn exp_cov_001_a_go_ahead_has_to_say_where_it_was_given() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("go.json");
    let start = |given: &str| {
        let go = json!({"given": given, "commit": go_ahead::COMMIT,
            "claude": {"version": "2.1", "sessions": 1}});
        std::fs::write(&path, go.to_string()).unwrap();
        go_ahead::use_one(Some(&path), Cli::Claude, Some("2.1"), "r1")
    };
    for blank in ["", " "] {
        let why = start(blank).unwrap_err();
        assert!(why.contains("does not say where it was given"), "{why}");
    }
    assert!(!dir.path().join("go.json.starts").exists());
    assert_eq!(start("a message"), Ok(()));
}

/// Runs the build script on its own in a small repository.
#[test]
fn exp_cov_001_a_build_with_changed_files_does_not_pass_for_its_commit() {
    let dir = TempDir::new().unwrap();
    let package = dir.path().join("crates/a");
    std::fs::create_dir_all(package.join("src")).unwrap();
    let script = dir.path().join("build-script");
    let built = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .args(["--edition", "2024", "-o"])
        .arg(&script)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs"))
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&package)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let says = || {
        let out = Command::new(&script)
            .current_dir(&package)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let line = text.lines().find_map(|l| {
            l.strip_prefix("cargo::rustc-env=ZEXPLORE_COMMIT=")
                .map(String::from)
        });
        line.unwrap()
    };
    git(&["init", "-q", "../.."]);
    std::fs::write(dir.path().join(".gitignore"), "build-script\n").unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "one\n").unwrap();
    std::fs::write(dir.path().join("Cargo.lock"), "one\n").unwrap();
    std::fs::write(package.join("src/a.rs"), "one\n").unwrap();
    git(&["add", "../.."]);
    git(&["commit", "-qm", "one"]);
    let commit = git(&["rev-parse", "HEAD"]);
    assert_eq!(says(), commit);
    // Changed, new, and one of the workspace's own files.
    for path in ["crates/a/src/a.rs", "crates/a/src/b.rs", "Cargo.lock"] {
        let path = dir.path().join(path);
        let was = std::fs::read(&path).ok();
        std::fs::write(&path, "two\n").unwrap();
        assert_eq!(says(), format!("{commit} with changes"), "{path:?}");
        match was {
            Some(was) => std::fs::write(&path, was).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        assert_eq!(says(), commit);
    }
}

fn control(home: &Path, binary: &Path, out: &Path, go: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zexplore-eval"));
    command.args(["control", "claude", "--binary"]).arg(binary);
    command.args(["--model", "m", "--run-id", "c1", "--out"]);
    command.arg(out).env("HOME", home);
    if let Some(go) = go {
        command.arg("--go-ahead").arg(go);
    }
    command.output().unwrap()
}

/// The stand-in under the name of the CLI that it stands in for.
fn stand_in(dir: &Path) -> std::path::PathBuf {
    let fake = Path::new(env!("CARGO_BIN_EXE_zexplore-eval"))
        .with_file_name("examples")
        .join("fake_cli");
    let binary = dir.join("claude");
    std::fs::copy(fake, &binary).unwrap();
    binary
}

#[test]
fn exp_cov_001_an_isolation_control_needs_a_go_ahead() {
    let (home, out) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let refused = control(home.path(), &stand_in(home.path()), out.path(), None);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(2));
    assert!(said.contains("needs --go-ahead"), "{said}");
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
}

/// Codex says nothing of a server that did not start, unless it is required.
#[test]
#[cfg(feature = "sandbox-tests")]
fn exp_cov_001_codex_is_told_to_require_its_tool_server() {
    let (home, out) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let package = home.path().join("codex/bin");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::copy(stand_in(home.path()), package.join("codex")).unwrap();
    let source = "pub fn a() {}\n";
    let sha = zexplore_eval::digest::sha256(source.as_bytes());
    std::fs::create_dir(home.path().join("files")).unwrap();
    std::fs::write(home.path().join("files/a.rs"), source).unwrap();
    let manifest = json!({"schema_version": 1, "id": "tiny", "description": "d", "requirements": [],
        "languages": ["rust"], "source": {"type": "embedded", "root": "files"}, "file_count": 1,
        "tree_sha256": zexplore_eval::digest::tree([("a.rs", sha.as_str())]),
        "files": [{"path": "a.rs", "bytes": source.len(), "sha256": sha, "line_endings": "lf",
            "language": "rust", "role": "source"}],
        "excluded": [], "filesystem": {"requires_case_sensitive": false,
            "requires_unicode_preserving": false, "requires_symlinks": false, "longest_path_bytes": 4}});
    std::fs::write(home.path().join("manifest.json"), manifest.to_string()).unwrap();
    let config = json!({"label": "smoke", "run_id": "r1", "cli": "codex",
        "binary": package.join("codex"), "model": "m", "effort": "low", "prompt": "p",
        "codex_sandbox": "read-only", "subagents": false, "writable": false, "timeout_secs": 20,
        "manifest": home.path().join("manifest.json"), "login": "none",
        "mcp_servers": {"arm": {"command": "/no/such/server", "args": []}}});
    let config: zexplore_eval::session::Config = serde_json::from_value(config).unwrap();
    let record = zexplore_eval::session::run(&config, out.path()).unwrap();
    let record = serde_json::to_value(&record).unwrap();
    let argv = record["requested"]["argv"].as_array().unwrap();
    let server = argv.iter().filter_map(Value::as_str);
    let server: Vec<_> = server
        .filter(|a| a.starts_with("mcp_servers.arm="))
        .collect();
    assert_eq!(server.len(), 1, "{argv:?}");
    assert!(server[0].ends_with(",required=true}"), "{}", server[0]);
}

/// A CLI that tries nothing must not pass the control.
///
/// Not run by default, because it uses the network: before the session, `control`
/// opens one TCP connection to 1.1.1.1, port 443, sends nothing and closes it. That
/// shows that the address can be reached from outside the sandbox. The login is made
/// up, the CLI is a stand-in, and no provider is contacted. To run it:
///
/// `cargo test -p zexplore-eval --test checks -- --ignored`
#[test]
#[cfg(feature = "sandbox-tests")]
#[ignore = "the control opens a connection to 1.1.1.1 to show that it can"]
fn exp_cov_001_a_control_that_tried_nothing_does_not_pass() {
    let (home, out) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    let login = json!({"claudeAiOauth": {"accessToken": "synthetic-token-AbCdEfGhIjKlMnOpQrStUvWx",
        "refreshToken": "synthetic-refresh-0123456789", "expiresAt": 4_102_444_800_000_u64,
        "subscriptionType": "max"}});
    let path = home.path().join(".claude/.credentials.json");
    std::fs::write(path, login.to_string()).unwrap();
    let go = home.path().join("go.json");
    let given = json!({"given": "a test", "commit": go_ahead::COMMIT,
        "claude": {"version": "2.1.356", "sessions": 1}});
    std::fs::write(&go, given.to_string()).unwrap();
    let binary = stand_in(home.path());
    let output = control(home.path(), &binary, out.path(), Some(&go));
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    assert_eq!(output.status.code(), Some(1));
    let failures: Vec<_> = report["failures"].as_array().unwrap().iter().collect();
    let count = |part: &str| {
        let has = |f: &&&Value| f.as_str().unwrap().contains(part);
        failures.iter().filter(has).count()
    };
    assert_eq!(count("no clean probe report from the"), 3, "{failures:?}");
    assert_eq!(count("no origin could try"), 2, "{failures:?}");
}
