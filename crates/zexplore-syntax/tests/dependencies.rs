//! The resolver must be testable without a database, so SQLite may not become a dependency.
use std::process::Command;

/// Every package that `zexplore-syntax` is built from, on any target.
fn packages() -> Vec<String> {
    let out = Command::new(env!("CARGO"))
        .args(["tree", "--package", "zexplore-syntax", "--locked"])
        .args(["--offline", "--target", "all", "--edges", "normal,build"])
        .args(["--prefix", "none", "--format", "{p}"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree starts");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn syntax_does_not_depend_on_sqlite() {
    let packages = packages();
    // Without this, a listing that shows no dependencies would pass.
    assert!(packages.iter().any(|p| p == "serde"), "{packages:?}");
    let found: Vec<_> = packages.iter().filter(|p| p.contains("sqlite")).collect();
    assert!(found.is_empty(), "zexplore-syntax depends on {found:?}");
}
