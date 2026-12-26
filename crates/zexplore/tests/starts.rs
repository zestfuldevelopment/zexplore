//! How often `zexplore query` starts Git (ZEXP-192). A script in front of `git` notes each start,
//! so that the count is that of the command and no time is measured.
#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "../../zexplore-index/src/scratch.rs"]
mod scratch;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn said(command: &mut Command) -> String {
    let out = command.output().unwrap();
    assert!(out.status.success(), "{command:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

impl Project {
    fn new() -> Project {
        let dir = scratch::dir().join(format!("zx-starts-{}", std::process::id()));
        let project = Project(dir);
        fs::create_dir_all(project.0.join("files/src")).unwrap();
        fs::create_dir_all(project.0.join("bin")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/fixtures/rust-similar-names/files");
        for file in [
            "Cargo.toml",
            "src/config.rs",
            "src/generated.rs",
            "src/legacy.rs",
        ] {
            fs::copy(fixture.join(file), project.root().join(file)).unwrap();
        }
        for file in ["src/lib.rs", "src/loader.rs", "src/source.rs"] {
            fs::copy(fixture.join(file), project.root().join(file)).unwrap();
        }
        project.git(&["init", "-q"]);
        project.commit();
        let git = said(Command::new("sh").args(["-c", "command -v git"]));
        let script = project.0.join("bin/git");
        let starts = project.starts();
        let text = format!(
            "#!/bin/sh\necho . >> '{}'\nexec '{git}' \"$@\"\n",
            starts.display()
        );
        fs::write(&script, text).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        project
    }

    fn root(&self) -> PathBuf {
        self.0.join("files")
    }

    fn starts(&self) -> PathBuf {
        self.0.join("starts")
    }

    fn git(&self, args: &[&str]) {
        said(
            Command::new("git")
                .current_dir(self.root())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(args),
        );
    }

    fn commit(&self) {
        self.git(&["add", "--all", "."]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "c"]);
    }

    /// The Git starts of one question.
    fn ask(&self, request: &str) -> usize {
        let _ = fs::remove_file(self.starts());
        let path = std::env::var("PATH").unwrap();
        let path = format!("{}:{path}", self.0.join("bin").display());
        let mut child = Command::new(env!("CARGO_BIN_EXE_zexplore"))
            .args(["query", "--root"])
            .arg(self.root())
            .arg("--index-dir")
            .arg(self.0.join("index"))
            .env("PATH", path)
            // No settings of the person who runs the tests.
            .env("HOME", &self.0)
            .env("XDG_CONFIG_HOME", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(request.as_bytes()).unwrap();
        drop(input);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let answer = String::from_utf8_lossy(&out.stdout);
        assert!(answer.contains("\"snapshot\""), "{answer}");
        fs::read_to_string(self.starts()).unwrap().lines().count()
    }

    /// Asks until the question costs `expected` starts, at most ten times, and returns the last
    /// count. A machine that stalls between the update and the query makes the command check
    /// again, which is right and costs five more.
    fn settles_at(&self, request: &str, expected: usize) -> usize {
        let mut starts = 0;
        for _ in 0..10 {
            starts = self.ask(request);
            if starts == expected {
                break;
            }
        }
        starts
    }
}

#[test]
fn exp_perf_001_an_unchanged_checkout_is_checked_once() {
    let project = Project::new();
    let uses = r#"{"version":1,"operation":"references",
        "target":{"name":"parse_config","path":"src/config.rs"}}"#;
    let narrowed = r#"{"version":1,"operation":"references","scope":["src/loader.rs"],
        "target":{"name":"parse_config","path":"src/config.rs"}}"#;
    let defined = r#"{"version":1,"operation":"definitions","scope":["src/config.rs"],
        "target":{"name":"parse_config"}}"#;
    // The first question builds the index.
    project.ask(uses);
    // One start to see that this is a checkout, and five for one check.
    assert_eq!(project.settles_at(uses, 6), 6);
    // A narrowed scope is checked on its own: 16 starts before ZEXP-192, and for a target path
    // outside it 21, because that path is checked too.
    let named = r#"{"version":1,"operation":"references","scope":["src/loader.rs"],
        "target":{"name":"parse_config"}}"#;
    assert_eq!(project.settles_at(named, 11), 11);
    assert_eq!(project.settles_at(narrowed, 16), 16);
    assert_eq!(project.settles_at(defined, 11), 11);
    // New Git facts are written, so the files are checked again.
    project.commit();
    assert_eq!(project.ask(uses), 11);
    assert_eq!(project.settles_at(uses, 6), 6);
    // So they are after an edit, which also asks for the file's attributes.
    let loader = project.root().join("src/loader.rs");
    let text = fs::read_to_string(&loader).unwrap() + "// edited\n";
    fs::write(&loader, text).unwrap();
    assert_eq!(project.ask(uses), 13);
}
