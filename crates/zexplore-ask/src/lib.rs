//! Asks the engine many questions, for the accuracy scorers (EXP-ACC-001, EXP-ACC-005,
//! EXP-COV-002). See the README for the commands and for what the lists leave out.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore::result::{Answer, Gap, QueryResult, Status};
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Entry, Known, Scope, Worktree};
use zexplore_syntax::facts::SymbolKind;
use zexplore_syntax::lang::{Grammar, extract_all};

pub type Result<T> = std::result::Result<T, String>;

const THREADS: usize = 4;

/// One repository with an index that was made for this run.
pub struct Repository {
    engine: Engine,
}

impl Repository {
    /// Indexes `root` in `index`, which must not exist yet.
    pub fn new(root: &Path, index: PathBuf) -> Result<Repository> {
        if index.exists() {
            return Err(format!("{}: is there already", index.display()));
        }
        let worktree = || Worktree {
            root: root.to_path_buf(),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        };
        let updater = Updater {
            worktree: worktree(),
            index: index.clone(),
        };
        let failed = |e| format!("{}: not indexed: {e:?}", root.display());
        updater.update(Allowed::default()).map_err(failed)?;
        let configuration = updater.configuration();
        let worktree = worktree();
        Ok(Repository {
            engine: Engine {
                worktree,
                index,
                configuration,
            },
        })
    }

    /// Every name that a file in a supported language defines.
    pub fn names(&self) -> Result<BTreeSet<String>> {
        let worktree = &self.engine.worktree;
        let listing = worktree.check(None, &mut Known::default());
        let listing = listing.map_err(|e| format!("the files could not be listed: {e:?}"))?;
        let mut files = Vec::new();
        for (path, entry) in &listing.entries {
            if let (Entry::File { sha256 }, Some(grammar)) = (entry, Grammar::from_path(path)) {
                let changed = || format!("{path}: changed during the run");
                files.push((grammar, worktree.bytes(path, sha256).ok_or_else(changed)?));
            }
        }
        let files: Vec<_> = files.iter().map(|(g, bytes)| (*g, &bytes[..])).collect();
        let definitions = extract_all(&files).into_iter().flat_map(|f| f.definitions);
        Ok(definitions.map(|d| d.name.text).collect())
    }

    /// The engine's answer, or an error if it cannot stand in a list.
    pub fn ask(&self, request: &Value) -> Result<QueryResult> {
        let refused = |r| format!("{request}: refused: {r:?}");
        let accepted = Request::parse(&request.to_string()).map_err(refused)?;
        let accepted = accepted.accept(&self.engine.worktree.grant);
        let accepted = accepted.map_err(refused)?;
        let result = self.engine.answer("ask".into(), accepted);
        match unusable(&result) {
            Some(why) => Err(format!("{request}: {why}")),
            None => Ok(result),
        }
    }

    /// The answers in the order of the requests. The first error ends the work.
    pub fn ask_all(&self, requests: &[Value]) -> Result<Vec<QueryResult>> {
        let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
        let work = || {
            let mut own = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(request) = requests.get(at) else {
                    break;
                };
                let answer = self.ask(request);
                if answer.is_err() {
                    stop.store(true, Ordering::Relaxed);
                }
                own.push((at, answer));
            }
            own
        };
        let mut all = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS).map(|_| scope.spawn(work)).collect();
            let joined = threads.into_iter().map(|t| t.join().expect("no panic"));
            joined.flatten().collect::<Vec<_>>()
        });
        all.sort_by_key(|(at, _)| *at);
        all.into_iter().map(|(_, answer)| answer).collect()
    }
}

/// Why an answer says nothing about the engine's accuracy. A partial answer usually does: what it
/// lacks counts as missed.
fn unusable(result: &QueryResult) -> Option<String> {
    if !matches!(result.status, Status::Complete | Status::Partial) {
        return Some(format!("{:?}: {:?}", result.status, result.failure));
    }
    let Some(completeness) = &result.completeness else {
        return Some("the answer does not say whether it is complete".into());
    };
    completeness.reasons.iter().find_map(|gap| match gap {
        Gap::LimitReached { limit } => Some(format!("the limit {limit} was reached")),
        Gap::StaleFiles { .. } => {
            Some("files changed since they were indexed, or their state is unknown".into())
        }
        _ => None,
    })
}

fn place(path: &str, at: zexplore_syntax::facts::Position) -> Value {
    json!({"path": path, "line": at.line, "column": at.column})
}

/// What the engine says in one repository about the uses of `names`.
#[derive(Default)]
pub struct Uses {
    /// Site and target of each use, as lines of `reported.jsonl`.
    pub reported: BTreeSet<String>,
    /// One line of `complete.jsonl` for each name.
    pub complete: Vec<String>,
    pub complete_answers: usize,
    /// Answers that name files the engine skips, such as links.
    pub with_skipped_files: usize,
}

pub fn uses(repository: &Repository, scope: &str, names: &BTreeSet<String>) -> Result<Uses> {
    let request =
        |name: &String| json!({"version": 1, "operation": "references", "target": {"name": name}});
    let requests: Vec<Value> = names.iter().map(request).collect();
    let mut uses = Uses::default();
    for (name, result) in names.iter().zip(repository.ask_all(&requests)?) {
        let Some(Answer::References { subjects, sites }) = &result.answer else {
            return Err(format!("{name}: not an answer about references"));
        };
        let complete = result.status == Status::Complete;
        let mut line = json!({"name": name, "operation": "references", "scope": scope,
            "complete": complete});
        let mut found = Vec::new();
        for site in sites {
            let target = subjects.get(site.to).ok_or("a use without its target")?;
            let (line, column) = (target.name_at.line, target.name_at.column);
            let pair = json!({
                "site": place(&site.citation.path, site.at),
                "target": place(&target.citation.path, target.name_at),
                // The whole file, and not a namespace, which has a name.
                "module": target.kind == SymbolKind::Module && (line, column) == (1, 1),
                "evidence": site.evidence.class,
            });
            uses.reported.insert(pair.to_string());
            found.push(pair["site"].clone());
        }
        if complete {
            // To grade it, one has to know what it held.
            line["uses"] = json!(found);
        }
        uses.complete.push(line.to_string());
        uses.complete_answers += usize::from(complete);
        let reasons = result.completeness.iter().flat_map(|c| &c.reasons);
        let skipped = |gap: &Gap| matches!(gap, Gap::SkippedFiles { .. });
        uses.with_skipped_files += usize::from(reasons.into_iter().any(skipped));
    }
    Ok(uses)
}

/// Writes `reported.jsonl` and `complete.jsonl`. Returns only numbers, because whoever runs this
/// may not see what the engine said.
pub fn sample(repository: &Path, copy: &Path, work: &Path, out: &Path) -> Result<Value> {
    let files = ["reported.jsonl", "complete.jsonl"];
    if let Some(file) = files.iter().find(|file| out.join(file).exists()) {
        return Err(format!("{file} is there already, and is not replaced"));
    }
    let whole = Repository::new(repository, work.join("index-whole"))?;
    let names = whole.names()?;
    let whole = uses(&whole, "whole", &names)?;
    let copy = Repository::new(copy, work.join("index-copy"))?;
    if copy.names()? != names {
        return Err("the copy defines other names than the repository".into());
    }
    let copy = uses(&copy, "copy", &names)?;

    let text = |lines: &mut dyn Iterator<Item = &String>| -> String {
        lines.flat_map(|line| [line.as_str(), "\n"]).collect()
    };
    let write = |file: &str, text: String| {
        std::fs::write(out.join(file), text).map_err(|e| format!("{file}: {e}"))
    };
    write(files[0], text(&mut whole.reported.iter()))?;
    let complete = &mut whole.complete.iter().chain(&copy.complete);
    write(files[1], text(complete))?;
    let counts = |uses: &Uses| {
        json!({"complete_answers": uses.complete_answers,
            "answers_with_skipped_files": uses.with_skipped_files})
    };
    Ok(json!({"names": names.len(), "whole": counts(&whole), "copy": counts(&copy)}))
}

/// Adds the engine's answer to each question about a fixture.
pub fn answers(questions: &str, fixtures: &Path, work: &Path) -> Result<String> {
    let mut lines = Vec::new();
    let mut asked: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, line) in questions.lines().enumerate() {
        let bad = || format!("line {}: not a question", at + 1);
        let line: Value = serde_json::from_str(line).map_err(|_| bad())?;
        let fixture = line["fixture"].as_str().ok_or_else(bad)?;
        // It becomes a path.
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        if fixture.is_empty() || !fixture.chars().all(plain) || !line["request"].is_object() {
            return Err(bad());
        }
        asked.entry(fixture.to_string()).or_default().push(at);
        lines.push(line);
    }
    for (fixture, numbers) in asked {
        let root = work.join(&fixture);
        copy_tree(&fixtures.join(&fixture).join("files"), &root)?;
        commit(&root)?;
        let repository = Repository::new(&root, work.join(format!("{fixture}-index")))?;
        let requests: Vec<Value> = numbers
            .iter()
            .map(|at| lines[*at]["request"].clone())
            .collect();
        for (at, result) in numbers.iter().zip(repository.ask_all(&requests)?) {
            lines[*at]["result"] = serde_json::to_value(result).map_err(|e| e.to_string())?;
        }
    }
    Ok(lines.iter().map(|line| format!("{line}\n")).collect())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let failed = |e: std::io::Error| format!("{}: {e}", from.display());
    std::fs::create_dir(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let to = to.join(entry.file_name());
        let kind = entry.file_type().map_err(failed)?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to).map_err(failed)?;
        } else {
            return Err(format!("{}: not a plain file", entry.path().display()));
        }
    }
    Ok(())
}

/// Without a commit the engine calls no answer complete.
fn commit(root: &Path) -> Result<()> {
    let git = |args: &[&str]| {
        let settings = [
            "user.name=zexplore-ask",
            "user.email=ask@example.invalid",
            "core.autocrlf=false",
            "commit.gpgSign=false",
        ];
        let settings = settings.iter().flat_map(|setting| ["-c", setting]);
        let run = Command::new("git").arg("-C").arg(root).args(settings);
        let run = run.args(args).output().map_err(|e| format!("git: {e}"))?;
        if run.status.success() {
            return Ok(());
        }
        Err(format!("git: {}", String::from_utf8_lossy(&run.stderr)))
    };
    git(&["init", "-q"])?;
    git(&["add", "--all", "--force", "."])?;
    git(&["commit", "-q", "--no-verify", "-m", "fixture"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use zexplore::result::{FailureCode, Usage};

    fn answered(gaps: Vec<Gap>) -> QueryResult {
        let answer = Answer::Definitions { symbols: vec![] };
        let usage = Usage {
            bytes_read: None,
            wall_ms: None,
        };
        QueryResult::answered("a".into(), None, None, answer, gaps, usage)
    }

    /// A list that stops early must not look like one without more uses.
    #[test]
    fn exp_cov_002_an_answer_with_a_hidden_gap_ends_the_run() {
        let paths = vec!["a.py".to_string()];
        let stale = Gap::StaleFiles {
            paths: paths.clone(),
            list_complete: true,
        };
        let limit = Gap::LimitReached {
            limit: "results".into(),
        };
        let skipped = Gap::SkippedFiles { paths, total: 1 };
        assert!(unusable(&answered(vec![skipped.clone(), stale])).is_some());
        assert!(unusable(&answered(vec![skipped.clone(), limit])).is_some());
        let usage = answered(vec![]).usage;
        let failed =
            QueryResult::failed("a".into(), None, FailureCode::ReadError, "t".into(), usage);
        assert!(unusable(&failed).unwrap().contains("ReadError"));
        // A link or a submodule is always skipped.
        assert_eq!(unusable(&answered(vec![skipped])), None);
        assert_eq!(unusable(&answered(vec![])), None);
    }
}
