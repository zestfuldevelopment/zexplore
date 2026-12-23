//! A synthetic repository and its sealed folder, for the tests of the sample.
#![allow(dead_code)] // Each test program uses a part of it.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(["-c", "core.hooksPath=no-hooks"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Outside the worktree, where the tool insists that these files are.
pub struct Fixture {
    pub base: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

pub fn reported(site: (&str, usize, usize), target: (&str, usize, usize), module: bool) -> String {
    let place = |(path, line, column)| json!({"path": path, "line": line, "column": column});
    let line = json!({"site": place(site), "target": place(target), "module": module,
                      "evidence": "syntactic"});
    format!("{line}\n")
}

impl Fixture {
    /// A Python repository with these files.
    pub fn with(name: &str, trial: bool, files: &[(&str, &[u8])]) -> Fixture {
        Fixture::build(name, trial, files, None)
    }

    /// The same with one symbolic link, a path and what it points to.
    pub fn linked(name: &str, files: &[(&str, &[u8])], link: &str, to: &str) -> Fixture {
        Fixture::build(name, false, files, Some((link, to)))
    }

    fn build(
        name: &str,
        trial: bool,
        files: &[(&str, &[u8])],
        link: Option<(&str, &str)>,
    ) -> Fixture {
        let unique = format!("zexplore-sample-{name}-{}", std::process::id());
        let base = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&base);
        let source = base.join("source");
        fs::create_dir_all(&source).unwrap();
        for (path, bytes) in files {
            let path = source.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        git(&source, &["init", "-q"]);
        git(&source, &["add", "-A", "-f"]);
        if let Some((path, to)) = link {
            // Without a real link, which not every system can make.
            let target = base.join("target");
            fs::write(&target, to).unwrap();
            let blob = git(&source, &["hash-object", "-w", target.to_str().unwrap()]);
            let entry = format!("120000,{blob},{path}");
            git(&source, &["update-index", "--add", "--cacheinfo", &entry]);
        }
        git(&source, &["commit", "-qm", "fixture"]);
        // A fixed URL makes every draw the same on each run. Nothing is fetched,
        // because the cache already holds the commit.
        let url = "https://example.invalid/demo";
        let id = &zexplore_corpus::hex(url.as_bytes())[..16];
        fs::create_dir_all(base.join("cache")).unwrap();
        let cached = format!("cache/sample-{id}.git");
        git(&base, &["clone", "-q", "--bare", "source", &cached]);
        let fixture = Fixture { base };
        let commit = git(&source, &["rev-parse", "HEAD"]);
        let draw = json!({"seed": "00ff", "url": url, "commit": commit,
            "language": "python", "trial": trial,
            "batches": [{"pairs": 385, "names": 10, "lines": 3}]});
        fixture.put("draw.json", &draw.to_string());
        fixture.put("folders.jsonl", "");
        fixture
    }

    pub fn batches(&self, batches: Value) {
        let mut draw = self.json("draw.json");
        draw["batches"] = batches;
        self.put("draw.json", &draw.to_string());
    }

    pub fn language(&self, language: &str) {
        let mut draw = self.json("draw.json");
        draw["language"] = json!(language);
        self.put("draw.json", &draw.to_string());
    }

    /// The entries of the units on a sheet.
    fn own(&self, sheet: &str, text: &str) -> String {
        let units: Vec<String> = self.numbers(sheet).into_values().collect();
        // A name follows the number of some units.
        let first = |text: &str| text.split(' ').next().map(str::to_string);
        let unit = |line: &&str| units.iter().any(|u| first(line) == first(u));
        let lines = text.lines().filter(unit);
        lines.map(|line| format!("{line}\n")).collect()
    }

    /// Both labellers agree on everything that is settled, in a sample with one batch.
    pub fn agree(&self) {
        let settled = self.get("settled.txt");
        self.put("first.txt", &settled);
        self.put("second.txt", &self.own("second-1", &settled));
    }

    /// Seals after both labellers agreed on everything that is settled.
    pub fn finish(&self) {
        self.agree();
        let whole = self.folder().join("whole-first.txt");
        let whole = fs::read_to_string(whole).unwrap_or_default();
        self.ok(&["next"]);
        self.put("whole-first.txt", &whole);
        self.put("whole-settled.txt", &whole);
        self.put("whole-second.txt", &self.own("whole-second", &whole));
        self.ok(&["seal"]);
    }

    /// What the engine says about its output, and the two files that only the scorer reads.
    pub fn engine(&self, complete: &str, definitions: &str) {
        self.put("complete.jsonl", complete);
        self.put("definitions.jsonl", definitions);
        let mut digests = json!({});
        for name in ["reported", "complete", "folders", "definitions"] {
            let name = format!("{name}.jsonl");
            digests[&name] = json!(zexplore_corpus::hex(self.get(&name).as_bytes()));
        }
        let run = json!({"engine_commit": "0123abcd", "build": "debug", "sha256": digests});
        self.put("run.json", &run.to_string());
    }

    /// A second sealed folder, the same except for the address of its repository.
    pub fn twin(&self) -> PathBuf {
        let folder = self.base.join("twin");
        fs::create_dir_all(&folder).unwrap();
        for entry in fs::read_dir(self.folder()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                fs::copy(&path, folder.join(path.file_name().unwrap())).unwrap();
            }
        }
        let url = "https://example.invalid/twin";
        for name in ["draw.json", "sealed.json"] {
            let mut value = self.json(name);
            value["url"] = json!(url);
            fs::write(folder.join(name), value.to_string()).unwrap();
        }
        let id = &zexplore_corpus::hex(url.as_bytes())[..16];
        let cached = format!("cache/sample-{id}.git");
        git(&self.base, &["clone", "-q", "--bare", "source", &cached]);
        folder
    }

    pub fn folder(&self) -> PathBuf {
        self.base.join("sealed")
    }

    pub fn put(&self, name: &str, text: &str) {
        fs::create_dir_all(self.folder()).unwrap();
        fs::write(self.folder().join(name), text).unwrap();
    }

    pub fn get(&self, name: &str) -> String {
        fs::read_to_string(self.folder().join(name)).unwrap()
    }

    pub fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.get(name)).unwrap()
    }

    pub fn run(&self, command: &[&str]) -> Result<String, String> {
        let cache = self.base.join("cache");
        zexplore_corpus::sample::commands::run(&cache, &self.folder(), command)
    }

    pub fn ok(&self, command: &[&str]) -> String {
        self.run(command).unwrap()
    }

    /// The number of each place on a sheet. If the sheet gives the name there, it follows the
    /// number, as at the start of an entry.
    pub fn numbers(&self, sheet: &str) -> BTreeMap<String, String> {
        let text = self.get(&format!("sheets/{sheet}.txt"));
        let heads = text.lines().filter(|line| !line.starts_with(' '));
        heads
            .map(|line| line.split_once(' ').unwrap())
            .map(|(number, place)| {
                let place = place.trim_end_matches(" (whole line)");
                let end = place.rfind(':').unwrap();
                match place[end..].split_once(' ') {
                    None => (place.to_string(), number.to_string()),
                    Some((last, name)) => {
                        let place = format!("{}{last}", &place[..end]);
                        (place, format!("{number} {name}"))
                    }
                }
            })
            .collect()
    }
}
