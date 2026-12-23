//! Tells the program which commit it was built from, so that a go-ahead for one
//! commit cannot be used with another (EXP-COV-001).

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

fn main() {
    println!("cargo::rerun-if-changed=src");
    // Compiled in as text.
    println!("cargo::rerun-if-changed=arms");
    println!("cargo::rerun-if-changed=prompts");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=Cargo.toml");
    // The workspace's own files choose the dependencies.
    println!("cargo::rerun-if-changed=../../Cargo.toml");
    println!("cargo::rerun-if-changed=../../Cargo.lock");
    // Changes with every commit and every switch, also in a worktree.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo::rerun-if-changed={log}");
    }
    let clean = git(&[
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--",
        ".",
        "../../Cargo.toml",
        "../../Cargo.lock",
    ]);
    let commit = match (git(&["rev-parse", "HEAD"]), clean) {
        (Some(commit), Some(changes)) if changes.is_empty() => commit,
        (Some(commit), _) => format!("{commit} with changes"),
        (None, _) => "unknown".into(),
    };
    println!("cargo::rustc-env=ZEXPLORE_COMMIT={commit}");
}
