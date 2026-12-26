//! Real files, indexed by the updater with the real parser and resolver, and asked through the
//! engine. The fixtures and their labels are the ones of the corpus, so that what a test expects
//! does not come from the engine (ZEXP-68).
#![allow(dead_code)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore::result::{Answer, Citation, Gap, QueryResult, Status, TextMatch};
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Scope, Worktree};

#[path = "../../../zexplore-index/src/scratch.rs"]
pub(super) mod scratch;

/// The bytes of files, by their path with `/`.
pub type Files = BTreeMap<String, Vec<u8>>;

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A repository with one commit, in a folder of its own.
pub struct Project {
    dir: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Project {
    pub fn new(name: &str, files: &Files) -> Project {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (process, number) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = scratch::dir().join(format!("zx-evidence-{process}-{number}-{name}"));
        let project = Project { dir };
        for (path, bytes) in files {
            project.write(path, bytes);
        }
        project.git(&["init", "-q"]);
        // Every byte has to stay as it was written, also on Windows.
        project.git(&["config", "core.autocrlf", "false"]);
        project.commit("first");
        project
    }

    pub fn root(&self) -> PathBuf {
        self.dir.join("files")
    }

    pub fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    pub fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root().join(path)).unwrap()
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(self.root())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // One date for every commit, so that the same files give the same commit in two folders
            // (EXP-FRESH-005). Without it they differ when a second passes between the two.
            .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "git {args:?}: {error}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    pub fn commit(&self, message: &str) {
        self.git(&["add", "--all", "--force", "."]);
        self.git(&["commit", "-q", "--no-verify", "-m", message]);
    }

    fn worktree(&self, grant: &Scope) -> Worktree {
        Worktree {
            root: self.root(),
            grant: grant.clone(),
            outer_ignore_rules: String::new(),
        }
    }

    fn updater(&self, grant: &Scope) -> Updater {
        // Each grant has an index of its own.
        let name = match grant.is_whole() {
            true => "index-of-all",
            false => "index-of-a-part",
        };
        Updater {
            worktree: self.worktree(grant),
            index: self.dir.join(name),
        }
    }

    pub fn update(&self, grant: &Scope) {
        self.updater(grant).update(Allowed::default()).unwrap();
    }

    /// What a caller with this grant gets. The index is the one of the last [`Project::update`].
    pub fn ask_under(&self, grant: &Scope, request: &Value) -> QueryResult {
        let updater = self.updater(grant);
        let engine = Engine {
            worktree: self.worktree(grant),
            index: updater.index.clone(),
            configuration: updater.configuration(),
        };
        let parsed = Request::parse(&request.to_string()).unwrap();
        let result = engine.answer("test".into(), parsed.accept(grant).unwrap());
        assert!(
            matches!(result.status, Status::Complete | Status::Partial),
            "{} {request}: {:?}",
            self.dir.display(),
            result.failure
        );
        result
    }

    pub fn ask(&self, request: &Value) -> QueryResult {
        self.ask_under(&Scope::whole(), request)
    }
}

pub fn definitions(name: &str) -> Value {
    json!({"version": 1, "operation": "definitions", "target": {"name": name}})
}

pub fn references(name: &str) -> Value {
    json!({"version": 1, "operation": "references", "target": {"name": name}})
}

pub fn search(text: &str) -> Value {
    json!({"version": 1, "operation": "search", "target": {"text": text}})
}

/// One fixture of the corpus, with the bytes that its manifest pins.
pub struct Fixture {
    pub name: String,
    pub files: Files,
    pub labels: Value,
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

fn json_at(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Every fixture. A file whose bytes are not the pinned ones stops the test.
pub fn fixtures() -> Vec<Fixture> {
    let mut names: Vec<String> = fs::read_dir(corpus())
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.file_type().unwrap().is_dir())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(names.len() >= 20, "fixtures are missing: {names:?}");
    names.into_iter().map(fixture).collect()
}

pub fn fixture(name: impl Into<String>) -> Fixture {
    let name = name.into();
    let dir = corpus().join(&name);
    let manifest = json_at(&dir.join("manifest.json"));
    let pinned = manifest["files"].as_array().unwrap();
    let files = pinned
        .iter()
        .map(|file| {
            let path = file["path"].as_str().unwrap().to_owned();
            let bytes = fs::read(dir.join("files").join(&path)).unwrap();
            assert_eq!(sha256(&bytes), file["sha256"], "{name}: {path}");
            (path, bytes)
        })
        .collect();
    let labels = json_at(&dir.join("labels.json"));
    Fixture {
        name,
        files,
        labels,
    }
}

impl Fixture {
    pub fn list(&self, key: &str) -> &[Value] {
        self.labels[key].as_array().map_or(&[], Vec::as_slice)
    }

    /// Every name of a labelled symbol.
    pub fn names(&self) -> BTreeSet<String> {
        let symbols = self.list("symbols").iter();
        symbols
            .map(|s| s["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Definitions, references and a text search for every labelled name, and the references of
    /// each labelled symbol alone.
    pub fn questions(&self) -> Vec<Value> {
        let mut all = vec![];
        for name in self.names() {
            all.extend([definitions(&name), references(&name), search(&name)]);
        }
        for symbol in self.list("symbols") {
            let mut one = references(symbol["name"].as_str().unwrap());
            one["target"]["path"] = symbol["file"].clone();
            if !all.contains(&one) {
                all.push(one);
            }
        }
        all
    }
}

/// The lines of a file, without their line breaks. A break at the end begins no other line.
pub fn logical_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let lines = bytes.split_inclusive(|&b| b == b'\n');
    lines
        .map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            line.strip_suffix(b"\r").unwrap_or(line)
        })
        .collect()
}

/// Every citation in a result, whether it belongs to the answer or to a reason why it is partial.
pub fn citations(result: &QueryResult) -> Vec<&Citation> {
    let mut all = vec![];
    match result.answer.as_ref().unwrap() {
        Answer::Definitions { symbols } => all.extend(symbols.iter().flat_map(|s| {
            std::iter::once(&s.citation).chain(s.declarations.iter().map(|d| &d.citation))
        })),
        Answer::References { subjects, sites } => {
            all.extend(subjects.iter().flat_map(|s| {
                std::iter::once(&s.citation).chain(s.declarations.iter().map(|d| &d.citation))
            }));
            all.extend(sites.iter().map(|s| &s.citation));
        }
        Answer::Callers {
            subjects, callers, ..
        }
        | Answer::Callees {
            subjects,
            callees: callers,
        } => {
            for symbol in subjects.iter().chain(callers.iter().map(|c| &c.symbol)) {
                all.push(&symbol.citation);
                all.extend(symbol.declarations.iter().map(|d| &d.citation));
            }
            all.extend(
                callers
                    .iter()
                    .flat_map(|c| &c.sites)
                    .map(|s| &s.site.citation),
            );
            if let Some(Answer::Callers { values, .. }) = &result.answer {
                all.extend(values.iter().map(|v| &v.citation));
            }
        }
        Answer::Search { matches } => all.extend(matches.iter().map(|m| &m.citation)),
    }
    all.extend(gap_sites(result).into_iter().map(|site| &site.citation));
    all
}

/// The places that the reasons of a partial answer cite.
pub fn gap_sites(result: &QueryResult) -> Vec<&TextMatch> {
    let reasons = &result.completeness.as_ref().unwrap().reasons;
    let sites = reasons.iter().flat_map(|gap| match gap {
        Gap::UnresolvedSites { sites, .. }
        | Gap::OutsideScope { sites, .. }
        | Gap::ComputedLoad { sites, .. }
        | Gap::ComputedMember { sites, .. } => sites.as_slice(),
        _ => &[],
    });
    sites.collect()
}
