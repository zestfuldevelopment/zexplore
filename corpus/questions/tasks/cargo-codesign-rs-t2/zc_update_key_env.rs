//! Behaviour check: `cargo codesign update` takes the key variable name from sign.toml.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cargo_codesign::keygen::generate_keypair;
use cargo_codesign::update::verify_file;

const CONFIGURED: &str = "[update]\npublic-key = \"update.pub\"\n\n[update.env]\nsigning-key = \"ZC_SIGNING_KEY\"\n";

struct Project {
    dir: tempfile::TempDir,
    archive: PathBuf,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("app.tar.gz");
        std::fs::write(&archive, b"release bytes").expect("write archive");
        Self { dir, archive }
    }

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&path, content).expect("write file");
        path
    }

    fn run(&self, extra: &[&str], vars: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-codesign"));
        command
            .args(["codesign", "update", "--archive"])
            .arg(&self.archive)
            .args(extra)
            .current_dir(self.dir.path())
            .env_remove("ZC_SIGNING_KEY")
            .env_remove("ZC_OTHER_KEY")
            .env_remove("UPDATE_SIGNING_KEY");
        for (name, value) in vars {
            command.env(name, value);
        }
        command.output().expect("the binary runs")
    }

    fn signature(&self) -> PathBuf {
        self.dir.path().join("app.tar.gz.sig")
    }
}

fn assert_signed(project: &Project, output: &Output, public_key: &str) {
    assert!(
        output.status.success(),
        "expected success: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_verifies(&project.archive, &project.signature(), public_key);
}

fn assert_verifies(archive: &Path, signature: &Path, public_key: &str) {
    verify_file(archive, signature, public_key).expect("signature verifies with the expected key");
}

#[test]
fn the_configured_variable_is_used() {
    let (private, public) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", CONFIGURED);
    let output = project.run(&[], &[("ZC_SIGNING_KEY", &private)]);
    assert_signed(&project, &output, &public);
}

#[test]
fn the_configured_variable_wins_over_the_default_one() {
    let (private, public) = generate_keypair().expect("keypair");
    let (decoy, _) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", CONFIGURED);
    let output = project.run(
        &[],
        &[("ZC_SIGNING_KEY", &private), ("UPDATE_SIGNING_KEY", &decoy)],
    );
    assert_signed(&project, &output, &public);
}

#[test]
fn a_config_under_dot_cargo_is_found() {
    let (private, public) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write(".cargo/sign.toml", CONFIGURED);
    let output = project.run(&[], &[("ZC_SIGNING_KEY", &private)]);
    assert_signed(&project, &output, &public);
}

#[test]
fn an_explicit_config_path_is_used() {
    let (private, public) = generate_keypair().expect("keypair");
    let project = Project::new();
    let config = project.write("conf/release.toml", CONFIGURED);
    let output = project.run(
        &["--config", config.to_str().expect("utf-8")],
        &[("ZC_SIGNING_KEY", &private)],
    );
    assert_signed(&project, &output, &public);
}

#[test]
fn key_env_overrides_the_config() {
    let (private, public) = generate_keypair().expect("keypair");
    let (decoy, _) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", CONFIGURED);
    let output = project.run(
        &["--key-env", "ZC_OTHER_KEY"],
        &[("ZC_OTHER_KEY", &private), ("ZC_SIGNING_KEY", &decoy)],
    );
    assert_signed(&project, &output, &public);
}

#[test]
fn a_missing_configured_variable_is_named_and_nothing_is_signed() {
    let (decoy, _) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", CONFIGURED);
    let output = project.run(&[], &[("UPDATE_SIGNING_KEY", &decoy)]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("ZC_SIGNING_KEY"));
    assert!(!project.signature().exists());
}

#[test]
fn without_a_config_the_default_variable_is_used() {
    let (private, public) = generate_keypair().expect("keypair");
    let project = Project::new();
    let output = project.run(&[], &[("UPDATE_SIGNING_KEY", &private)]);
    assert_signed(&project, &output, &public);
}

#[test]
fn a_config_without_the_setting_falls_back_to_the_default() {
    let (private, public) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", "[update]\n[update.env]\n");
    let output = project.run(&[], &[("UPDATE_SIGNING_KEY", &private)]);
    assert_signed(&project, &output, &public);
}

#[test]
fn an_unreadable_explicit_config_exits_two_and_signs_nothing() {
    let (private, _) = generate_keypair().expect("keypair");
    let project = Project::new();
    let output = project.run(
        &["--config", "missing.toml"],
        &[("UPDATE_SIGNING_KEY", &private)],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(!project.signature().exists());
}

#[test]
fn an_unparsable_discovered_config_exits_two_and_signs_nothing() {
    let (private, _) = generate_keypair().expect("keypair");
    let project = Project::new();
    project.write("sign.toml", "this is = = not toml");
    let output = project.run(&[], &[("UPDATE_SIGNING_KEY", &private)]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!project.signature().exists());
}
