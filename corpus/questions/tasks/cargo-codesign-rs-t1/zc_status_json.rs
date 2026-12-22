//! Behaviour check for `cargo codesign status --json`.

use std::path::Path;
use std::process::{Command, Output};

const UPDATE_ONLY: &str = "[update]\npublic-key = \"update.pub\"\n\n[update.env]\nsigning-key = \"ZC_SIGNING_KEY\"\n";

const LINUX_AND_UPDATE: &str = "[linux]\nmethod = \"cosign\"\n\n[linux.env]\nkey = \"ZC_LINUX_KEY\"\n\n[update]\npublic-key = \"update.pub\"\n\n[update.env]\nsigning-key = \"ZC_SIGNING_KEY\"\n";

fn run(dir: &Path, extra: &[&str], vars: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-codesign"));
    command
        .arg("codesign")
        .arg("status")
        .args(extra)
        .current_dir(dir)
        .env_remove("ZC_SIGNING_KEY")
        .env_remove("ZC_LINUX_KEY");
    for (name, value) in vars {
        command.env(name, value);
    }
    command.output().expect("the binary runs")
}

fn project(config: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("sign.toml"), config).expect("write sign.toml");
    dir
}

fn json(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8 stdout");
    serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is not a single JSON document ({e}): {stdout:?}"))
}

fn names(report: &serde_json::Value) -> Vec<String> {
    report["checks"]
        .as_array()
        .expect("checks is an array")
        .iter()
        .map(|c| c["name"].as_str().expect("name is a string").to_string())
        .collect()
}

#[test]
fn all_checks_passing_gives_passed_true_and_exit_zero() {
    let dir = project(UPDATE_ONLY);
    let output = run(dir.path(), &["--json"], &[("ZC_SIGNING_KEY", "secret-value-1")]);
    assert_eq!(output.status.code(), Some(0));
    let report = json(&output);
    assert_eq!(report["passed"], serde_json::Value::Bool(true));
    assert_eq!(names(&report), ["env:ZC_SIGNING_KEY"]);
    assert_eq!(report["checks"][0]["passed"], serde_json::Value::Bool(true));
    assert!(report["checks"][0]["detail"].is_string());
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("secret-value-1"),
        "the report must not contain the variable's value"
    );
}

#[test]
fn a_failing_check_gives_passed_false_and_exit_four() {
    let dir = project(LINUX_AND_UPDATE);
    let output = run(dir.path(), &["--json"], &[("ZC_LINUX_KEY", "x")]);
    assert_eq!(output.status.code(), Some(4));
    let report = json(&output);
    assert_eq!(report["passed"], serde_json::Value::Bool(false));
    assert_eq!(names(&report), ["env:ZC_LINUX_KEY", "env:ZC_SIGNING_KEY"]);
    assert_eq!(report["checks"][0]["passed"], serde_json::Value::Bool(true));
    assert_eq!(report["checks"][1]["passed"], serde_json::Value::Bool(false));
    assert!(report["checks"][1]["detail"]
        .as_str()
        .expect("detail is a string")
        .contains("ZC_SIGNING_KEY"));
}

#[test]
fn json_works_with_an_explicit_config_path() {
    let dir = project(UPDATE_ONLY);
    let other = dir.path().join("elsewhere.toml");
    std::fs::rename(dir.path().join("sign.toml"), &other).expect("rename");
    let output = run(
        dir.path(),
        &["--config", other.to_str().expect("utf-8 path"), "--json"],
        &[],
    );
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(json(&output)["passed"], serde_json::Value::Bool(false));
}

#[test]
fn a_config_error_exits_two_with_empty_stdout() {
    let dir = tempfile::tempdir().expect("temp dir");
    let output = run(dir.path(), &["--json"], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn without_json_the_report_stays_on_stderr() {
    let dir = project(UPDATE_ONLY);
    let output = run(dir.path(), &[], &[("ZC_SIGNING_KEY", "x")]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("env:ZC_SIGNING_KEY"));
    assert!(stderr.contains("All checks passed."));
}
