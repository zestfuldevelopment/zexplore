//! Tells the program which commit it and the engine in it were built from, so that the lists it
//! writes can be tied to one engine (EXP-ACC-001).
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

/// Everything that decides what the engine answers.
const SOURCES: [&str; 6] = [
    ".",
    "../zexplore",
    "../zexplore-index",
    "../zexplore-syntax",
    "../../Cargo.toml",
    "../../Cargo.lock",
];

fn main() {
    for path in SOURCES {
        println!("cargo::rerun-if-changed={path}");
    }
    // Changes with every commit and every switch, also in a worktree.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo::rerun-if-changed={log}");
    }
    let status = ["status", "--porcelain", "--untracked-files=normal", "--"];
    let changes = git(&[&status[..], &SOURCES].concat());
    let commit = match (git(&["rev-parse", "HEAD"]), changes) {
        (Some(commit), Some(changes)) if changes.is_empty() => commit,
        (Some(commit), _) => format!("{commit} with changes"),
        (None, _) => "unknown".into(),
    };
    println!("cargo::rustc-env=ZEXPLORE_COMMIT={commit}");
}
