//! EXP-PERF-001, EXP-PERF-002 (ZEXP-163): an update parses each changed code file once, for its
//! facts and its written places alike. The count of parser calls is the process's own, so this
//! file has one test and no other.
use std::fs;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Scope, Worktree};
use zexplore_syntax::lang::parses;

#[path = "../src/scratch.rs"]
mod scratch;

#[test]
fn exp_perf_002_an_update_parses_each_changed_file_once() {
    let dir = scratch::dir().join(format!("zx-parses-{}", std::process::id()));
    let files = dir.join("files");
    fs::create_dir_all(&files).unwrap();
    let write = |path: &str, text: &str| fs::write(files.join(path), text).unwrap();
    write("config.py", "def parse(text):\n    return text\n");
    write("main.py", "from config import parse\n\nparse(\"parse\")\n");
    write("main.ts", "export default function parse() {}\nparse();\n");
    write("lib.rs", "pub fn parse() {}\n");
    write("notes.md", "parse\n");
    let updater = Updater {
        worktree: Worktree {
            root: files.clone(),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        },
        index: dir.join("index"),
    };
    let parsed_by_an_update = || {
        let before = parses();
        updater.update(Allowed::default()).unwrap();
        parses() - before
    };
    assert_eq!(parsed_by_an_update(), 4);
    assert_eq!(parsed_by_an_update(), 0);
    write("main.ts", "export default function parse() {}\n");
    assert_eq!(parsed_by_an_update(), 1);
    fs::remove_dir_all(&dir).unwrap();
}
