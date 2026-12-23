//! Asks the engine many questions, for the accuracy scorers (EXP-ACC-001, EXP-ACC-005,
//! EXP-COV-002). See the README for the commands and for what the lists leave out.
//!
//! No message may show a name, a path or an answer, because whoever runs this on a sealed
//! repository may not see them. So an error says which question it was by its number only.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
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

/// The commit of this program and of the engine in it.
pub const COMMIT: &str = env!("ZEXPLORE_COMMIT");
pub const BUILD: &str = if cfg!(debug_assertions) {
    "debug"
} else {
    "release"
};

/// Rust's own message for a crash can quote the text that the code was working on. This one gives
/// only the place in our code.
pub fn hide_crash_messages() {
    std::panic::set_hook(Box::new(|crash| {
        let at = crash
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()));
        eprintln!("zexplore-ask: crashed at {}", at.unwrap_or_default());
    }));
}

/// What proves later which engine wrote these files.
fn record(out: &Path, files: &[(&str, String)], counts: Value) -> Result<Value> {
    let mut digests = serde_json::Map::new();
    for (name, text) in files {
        digests.insert(name.to_string(), json!(sha256(text.as_bytes())));
    }
    let run = json!({"engine_commit": COMMIT, "build": BUILD, "sha256": digests,
        "counts": counts});
    let all = files.iter().map(|(name, text)| (*name, text.clone()));
    for (name, text) in all.chain([("run.json", format!("{run:#}\n"))]) {
        // Never replaces a list, not even one that appeared during the run.
        let file = std::fs::File::create_new(out.join(name));
        let written = file.and_then(|mut file| file.write_all(text.as_bytes()));
        written.map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(run)
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Before the work, which can take long.
fn not_there(out: &Path, files: &[&str]) -> Result<()> {
    match files.iter().find(|file| out.join(file).exists()) {
        Some(file) => Err(format!("{file} is there already, and is not replaced")),
        None => Ok(()),
    }
}

/// The files in a supported language, as they were when the index was made.
struct Sources(BTreeMap<String, (Grammar, Vec<u8>)>);

/// How many places the lists hold, and how many of them are nowhere in the source.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Places {
    written: usize,
    missing: usize,
}

impl Sources {
    /// Whether a character starts at this place.
    fn has(&self, place: &Value) -> bool {
        let number = |key: &str| place[key].as_u64().and_then(|n| usize::try_from(n).ok());
        let file = place["path"].as_str().and_then(|path| self.0.get(path));
        let (Some((_, source)), Some(line), Some(column)) =
            (file, number("line"), number("column"))
        else {
            return false;
        };
        let mut lines = source.split(|byte| *byte == b'\n');
        let line = line.checked_sub(1).and_then(|before| lines.nth(before));
        let line = line.map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let first = line.and_then(|line| line.get(column.checked_sub(1)?));
        first.is_some_and(|byte| byte & 0xc0 != 0x80)
    }

    /// Counts every place in one line of a list, however deep it is in there.
    fn count(&self, line: &Value, found: &mut Places) {
        // The engine names a whole file by its first place, even if the file is empty.
        let whole_file = line["module"] == json!(true);
        let values: Vec<(&str, &Value)> = match line {
            Value::Array(all) => all.iter().map(|value| ("", value)).collect(),
            Value::Object(all) => all.iter().map(|(key, value)| (&**key, value)).collect(),
            _ => return,
        };
        for (key, value) in values {
            let Some(path) = value.get("path") else {
                self.count(value, found);
                continue;
            };
            let file = path.as_str().is_some_and(|path| self.0.contains_key(path));
            let there = self.has(value) || whole_file && key == "target" && file;
            found.written += 1;
            found.missing += usize::from(!there);
        }
    }
}

/// One repository with an index that was made for this run.
pub struct Repository {
    engine: Engine,
    sources: Sources,
    /// Links and submodules. The engine never reads them, by design.
    links: BTreeSet<String>,
}

impl Repository {
    /// Indexes `root` in `index`, which must not exist yet.
    pub fn new(root: &Path, index: PathBuf) -> Result<Repository> {
        if index.exists() {
            return Err("the work folder is not empty".into());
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
        let updated = updater.update(Allowed::default());
        updated.map_err(|_| "the repository could not be indexed")?;
        let configuration = updater.configuration();
        let worktree = worktree();
        let listing = worktree.check(None, &mut Known::default());
        let listing = listing.map_err(|_| "the files could not be listed")?;
        let is_link = |entry: &Entry| matches!(entry, Entry::Link { .. } | Entry::Submodule { .. });
        let links = listing.entries.iter().filter(|(_, entry)| is_link(entry));
        // If a file changes after this, the engine says so in its next answer, and the run stops.
        let mut sources = BTreeMap::new();
        for (path, entry) in &listing.entries {
            if let (Entry::File { sha256 }, Some(grammar)) = (entry, Grammar::from_path(path)) {
                let bytes = worktree.bytes(path, sha256);
                let bytes = bytes.ok_or("a file changed during the run")?;
                sources.insert(path.clone(), (grammar, bytes));
            }
        }
        Ok(Repository {
            sources: Sources(sources),
            links: links.map(|(path, _)| path.clone()).collect(),
            engine: Engine {
                worktree,
                index,
                configuration,
            },
        })
    }

    /// Every file in a supported language with each name that it defines.
    pub fn names(&self) -> BTreeSet<(String, String)> {
        let files = self.sources.0.values();
        let files: Vec<_> = files.map(|(g, bytes)| (*g, &bytes[..])).collect();
        let mut names = BTreeSet::new();
        for (path, facts) in self.sources.0.keys().zip(extract_all(&files)) {
            let own = facts.definitions.into_iter().map(|d| d.name.text);
            names.extend(own.map(|name| (path.clone(), name)));
        }
        names
    }

    /// The engine's answer, or an error if it cannot stand in a list.
    pub fn ask(&self, request: &Value) -> Result<QueryResult> {
        let accepted = Request::parse(&request.to_string()).ok();
        let accepted = accepted.and_then(|r| r.accept(&self.engine.worktree.grant).ok());
        let accepted = accepted.ok_or("the engine refused it")?;
        let result = self.engine.answer("ask".into(), accepted);
        match unusable(&result, &self.links) {
            Some(why) => Err(why),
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
        let numbered = |(at, answer): (usize, Result<QueryResult>)| {
            answer.map_err(|why| format!("question {} of {}: {why}", at + 1, requests.len()))
        };
        all.into_iter().map(numbered).collect()
    }
}

/// Why an answer says nothing about the engine's accuracy. A partial answer usually does: what it
/// lacks counts as missed.
fn unusable(result: &QueryResult, links: &BTreeSet<String>) -> Option<String> {
    if !matches!(result.status, Status::Complete | Status::Partial) {
        let code = result.failure.as_ref().map(|failure| failure.code);
        return Some(format!("it failed with {code:?}"));
    }
    let Some(completeness) = &result.completeness else {
        return Some("the answer does not say whether it is complete".into());
    };
    let why = completeness.reasons.iter().find_map(|gap| match gap {
        Gap::LimitReached { .. } => Some("a limit was reached"),
        Gap::StaleFiles { .. } => Some("files changed since they were indexed"),
        // The list can be cut, but the number is that of all of them.
        Gap::SkippedFiles { paths, total }
            if *total > links.len() as u64 || !paths.iter().all(|path| links.contains(path)) =>
        {
            Some("a file was skipped that is no link and no submodule")
        }
        _ => None,
    });
    why.map(str::to_string)
}

fn place(path: &str, at: zexplore_syntax::facts::Position) -> Value {
    json!({"path": path, "line": at.line, "column": at.column})
}

/// What the engine says about the uses of names, asked in one repository.
#[derive(Default)]
struct Uses {
    /// Site and target of each use, as lines of `reported.jsonl`.
    reported: BTreeSet<String>,
    /// One line for each question, with what `complete` adds.
    lines: Vec<String>,
    complete: usize,
    /// Answers that name links or submodules, which the engine never follows.
    with_links: usize,
    /// In `lines`, and in `reported`, which is written for the whole repository only.
    places: Places,
    in_reported: Places,
}

impl Uses {
    fn counts(&self) -> Value {
        json!({"questions": self.lines.len(), "complete_answers": self.complete,
            "answers_with_links": self.with_links})
    }
}

/// Asks for the uses of each name. With a file, for those of the symbols that it defines, in its
/// folder.
fn uses(
    repository: &Repository,
    asked: &[(Option<&str>, &str)],
    line: impl Fn(Option<&str>, &str) -> Value,
) -> Result<Uses> {
    let request = |(file, name): &(Option<&str>, &str)| {
        let mut request =
            json!({"version": 1, "operation": "references", "target": {"name": name}});
        if let Some((file, folder)) = file.and_then(|file| Some((file, folder_of(file)?))) {
            request["target"]["path"] = json!(file);
            request["scope"] = json!([folder]);
        }
        request
    };
    let requests: Vec<Value> = asked.iter().map(request).collect();
    let mut uses = Uses::default();
    for ((file, name), result) in asked.iter().zip(repository.ask_all(&requests)?) {
        let Some(Answer::References { subjects, sites }) = &result.answer else {
            return Err("an answer is not about references".into());
        };
        let complete = result.status == Status::Complete;
        let mut line = line(*file, name);
        line["operation"] = json!("references");
        line["complete"] = json!(complete);
        if file.is_some() {
            line["symbols"] = json!(subjects.len());
        }
        let mut found = Vec::new();
        for site in sites {
            let target = subjects.get(site.to).ok_or("a use has no target")?;
            let at = target.name_at;
            let pair = json!({
                "site": place(&site.citation.path, site.at),
                "target": place(&target.citation.path, at),
                // The whole file, and not a namespace, which has a name.
                "module": target.kind == SymbolKind::Module && (at.line, at.column) == (1, 1),
                "evidence": site.evidence.class,
            });
            found.push(pair["site"].clone());
            if uses.reported.insert(pair.to_string()) {
                repository.sources.count(&pair, &mut uses.in_reported);
            }
        }
        if complete {
            // To grade the claim, one has to know what it was about and what it held.
            let [subject] = &subjects[..] else {
                return Err("a complete answer is about several symbols, or about none".into());
            };
            line["definition"] = place(&subject.citation.path, subject.name_at);
            line["uses"] = json!(found);
        }
        let gaps = result.completeness.iter().flat_map(|c| &c.reasons);
        let gaps: Vec<&Gap> = gaps.collect();
        line["reasons"] = gaps.iter().map(|gap| json!(gap)["code"].take()).collect();
        for gap in &gaps {
            // A missed use is disclosed only if the answer about its symbol names it here. The
            // engine lists the first ones only, so the number of all of them says what is unknown.
            if let Gap::UnresolvedSites { sites, total } = gap {
                let sites = sites.iter().map(|s| place(&s.citation.path, s.at));
                line["unresolved"] = json!({"sites": sites.collect::<Value>(), "total": total});
            }
        }
        repository.sources.count(&line, &mut uses.places);
        uses.lines.push(line.to_string());
        uses.complete += usize::from(complete);
        let skipped = |gap: &&Gap| matches!(gap, Gap::SkippedFiles { .. });
        uses.with_links += usize::from(gaps.iter().any(skipped));
    }
    Ok(uses)
}

/// Every definition that the engine gives for the names, as lines of `definitions.jsonl`.
fn definitions(
    repository: &Repository,
    names: &BTreeSet<&str>,
) -> Result<(BTreeSet<String>, Places)> {
    let request =
        |name: &&str| json!({"version": 1, "operation": "definitions", "target": {"name": name}});
    let requests: Vec<Value> = names.iter().map(request).collect();
    let (mut found, mut places) = (BTreeSet::new(), Places::default());
    for (name, result) in names.iter().zip(repository.ask_all(&requests)?) {
        let Some(Answer::Definitions { symbols }) = &result.answer else {
            return Err("an answer is not about definitions".into());
        };
        for symbol in symbols {
            let line = json!({"name": name, "definition": place(&symbol.citation.path, symbol.name_at),
                "kind": symbol.kind, "evidence": symbol.evidence.class});
            if found.insert(line.to_string()) {
                repository.sources.count(&line, &mut places);
            }
        }
    }
    Ok((found, places))
}

/// The folder that holds a file, or nothing for one at the top of the repository.
fn folder_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder)
}

fn text<'l>(lines: impl IntoIterator<Item = &'l String>) -> String {
    lines
        .into_iter()
        .flat_map(|line| [line.as_str(), "\n"])
        .collect()
}

/// Writes the four lists of a repository, and `run.json` about them.
/// Returns what is in `run.json`, which holds only numbers and digests.
pub fn sample(repository: &Path, copy: &Path, work: &Path, out: &Path) -> Result<Value> {
    not_there(
        out,
        &[
            "reported.jsonl",
            "complete.jsonl",
            "folders.jsonl",
            "definitions.jsonl",
            "run.json",
        ],
    )?;
    let whole = Repository::new(repository, work.join("index-whole"))?;
    let defined = whole.names();
    let names: BTreeSet<&str> = defined.iter().map(|(_, name)| &**name).collect();
    let everywhere: Vec<_> = names.iter().map(|name| (None, *name)).collect();
    let scope = |scope: &'static str| move |_: Option<&str>, name: &str| json!({"name": name, "scope": scope});
    let in_whole = uses(&whole, &everywhere, scope("whole"))?;
    let (found, places) = definitions(&whole, &names)?;
    // A file at the top has no folder of its own to ask about.
    let folders = defined.iter().filter(|(file, _)| folder_of(file).is_some());
    let folders: Vec<_> = folders.map(|(f, name)| (Some(&**f), &**name)).collect();
    let in_folders = uses(
        &whole,
        &folders,
        |file, name| json!({"file": file, "name": name}),
    )?;

    let copy = Repository::new(copy, work.join("index-copy"))?;
    if copy.names() != defined {
        return Err("the copy defines other names than the repository".into());
    }
    let in_copy = uses(&copy, &everywhere, scope("copy"))?;
    let files = [
        ("reported.jsonl", text(&in_whole.reported)),
        (
            "complete.jsonl",
            text(in_whole.lines.iter().chain(&in_copy.lines)),
        ),
        ("folders.jsonl", text(&in_folders.lines)),
        ("definitions.jsonl", text(&found)),
    ];
    let all = [
        in_whole.in_reported,
        in_whole.places,
        places,
        in_folders.places,
        in_copy.places,
    ];
    let counts = json!({"reported": in_whole.reported.len(), "definitions": found.len(), "whole": in_whole.counts(),
        "copy": in_copy.counts(), "folders": in_folders.counts(),
        "places": all.iter().map(|p| p.written).sum::<usize>(),
        "places_that_do_not_exist": all.iter().map(|p| p.missing).sum::<usize>()});
    record(out, &files, counts)
}

/// Writes `results.jsonl`, which is each question about a fixture with the engine's answer.
pub fn answers(questions: &str, fixtures: &Path, work: &Path, out: &Path) -> Result<Value> {
    not_there(out, &["results.jsonl", "run.json"])?;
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
        // Fixtures are public, so the name helps to find the fault.
        let answers = repository.ask_all(&requests);
        let answers = answers.map_err(|why| format!("{fixture}: {why}"))?;
        for (at, result) in numbers.iter().zip(answers) {
            lines[*at]["result"] = serde_json::to_value(result).map_err(|e| e.to_string())?;
        }
    }
    let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
    let counts = json!({"questions": lines.len()});
    record(out, &[("results.jsonl", text(&lines))], counts)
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
        let mut run = Command::new("git");
        run.arg("-C").arg(root).args(settings).args(args);
        let run = run.output().map_err(|e| format!("git: {e}"))?;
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

    #[test]
    fn exp_acc_001_a_place_that_is_not_in_the_source_is_counted() {
        let source = "# \u{e9}\r\nload()\n".as_bytes().to_vec();
        let files = [("a.py", source), ("empty.py", Vec::new())];
        let files = files.map(|(path, bytes)| (path.to_string(), (Grammar::Python, bytes)));
        let sources = Sources(files.into());
        let at = |path: &str, line: u64, column: u64| json!({"path": path, "line": line, "column": column});
        let missing = |line: Value| {
            let mut found = Places::default();
            sources.count(&line, &mut found);
            (found.written, found.missing)
        };
        for there in [
            at("a.py", 1, 1),
            at("a.py", 1, 3),
            at("a.py", 2, 1),
            at("a.py", 2, 6),
        ] {
            assert_eq!(missing(json!({"site": there})), (1, 0), "{there}");
        }
        let nowhere = [
            at("gone.py", 1, 1),
            at("a.py", 0, 1),
            at("a.py", 2, 0),
            // Inside the letter, at the end of a line with CR and LF, and after the end of a line.
            at("a.py", 1, 4),
            at("a.py", 1, 5),
            at("a.py", 2, 7),
            // After the last line, and in an empty file.
            at("a.py", 3, 1),
            at("a.py", 9, 1),
            at("empty.py", 1, 1),
            json!({"path": "a.py"}),
        ];
        for place in nowhere {
            assert_eq!(missing(json!({"site": place})), (1, 1), "{place}");
        }

        // A whole file is there even if it is empty, but only as a target.
        let pair =
            |site: Value, target: Value| json!({"site": site, "target": target, "module": true});
        assert_eq!(
            missing(pair(at("a.py", 2, 1), at("empty.py", 1, 1))),
            (2, 0)
        );
        assert_eq!(
            missing(pair(at("empty.py", 1, 1), at("gone.py", 1, 1))),
            (2, 2)
        );

        // Every place in a line counts.
        let (good, bad) = (at("a.py", 2, 1), at("a.py", 7, 1));
        let line = json!({"name": "load", "definition": bad, "uses": [good, bad],
            "unresolved": {"sites": [bad, good], "total": 2}});
        assert_eq!(missing(line), (5, 3));
    }

    /// A list that stops early must not look like one without more uses.
    #[test]
    fn exp_cov_002_an_answer_with_a_hidden_gap_ends_the_run() {
        let links = BTreeSet::from(["link.py".to_string(), "vendor".to_string()]);
        let why = |gaps: Vec<Gap>| unusable(&answered(gaps), &links);
        let skipped = |path: &str, total: u64| Gap::SkippedFiles {
            paths: vec![path.to_string()],
            total,
        };
        let stale = Gap::StaleFiles {
            paths: vec![],
            list_complete: false,
        };
        let limit = Gap::LimitReached {
            limit: "results".into(),
        };
        // The engine never follows a link or a submodule, so its answer is what it always is.
        assert_eq!(why(vec![]), None);
        assert_eq!(why(vec![skipped("link.py", 2)]), None);
        assert!(why(vec![skipped("link.py", 1), stale]).is_some());
        assert!(why(vec![skipped("link.py", 1), limit]).is_some());
        // Another file, on the list or only in the number of all.
        assert!(why(vec![skipped("large.py", 1)]).is_some());
        assert!(why(vec![skipped("link.py", 3)]).is_some());

        let usage = answered(vec![]).usage;
        let (code, text) = (FailureCode::ReadError, "secret.py".to_string());
        let failed = QueryResult::failed("a".into(), None, code, text, usage);
        let why = unusable(&failed, &links).unwrap();
        assert!(
            why.contains("ReadError") && !why.contains("secret"),
            "{why}"
        );
    }
}
