//! The standalone check builds without `sandbox-tests`. This fails when a file has tests behind
//! that feature and `standalone.toml` does not name it (EXP-COV-001).
use std::{fs, path::Path};

#[test]
fn exp_cov_001_standalone_names_every_file_with_tests_that_it_leaves_out() {
    // In two parts, so that this file does not match itself.
    let gate = concat!("feature = \"sandbox", "-tests\"");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let declared = fs::read_to_string(root.join("standalone.toml")).unwrap();
    let (mut folders, mut gated) = (vec![root.join("crates")], Vec::new());
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let text = || String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") && text().contains(gate) {
                gated.push(path);
            } else if path.ends_with("Cargo.toml") {
                // A whole test file that the manifest holds back.
                for block in text().split("[[test]]").skip(1) {
                    let block = block.split("\n[").next().unwrap();
                    if block.contains("sandbox-tests") {
                        let name = block.split('"').nth(1).unwrap();
                        gated.push(path.with_file_name("tests").join(format!("{name}.rs")));
                    }
                }
            }
        }
    }
    assert!(!gated.is_empty(), "nothing found");
    for path in gated {
        let file = path.strip_prefix(&root).unwrap().to_str().unwrap();
        let file = file.replace('\\', "/");
        let named = declared.contains(&format!("file = \"{file}\""));
        assert!(named, "standalone.toml does not name {file}");
    }
}

/// The workspace tests of the standalone check run in two commands, so that each has its own time
/// limit (ZEXP-172). A package that one of them leaves out has a command of its own.
#[test]
fn exp_cov_001_standalone_tests_every_package_that_it_excludes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../standalone.toml");
    let declared = fs::read_to_string(path).unwrap();
    for rest in declared.split("\"--exclude\", \"").skip(1) {
        let name = rest.split('"').next().unwrap();
        let own = format!(
            "[\"cargo\", \"test\", \"--locked\", \"--no-default-features\", \"--package\", \"{name}\"],"
        );
        assert!(declared.contains(&own), "no command tests {name}");
    }
}
