//! The index is built from real files with the real parser. The edges come from the labels of the
//! fixtures or are written here, because the resolver is not part of this crate.
use super::*;
use crate::request::Request;
use crate::result::{Empty, NoteCode, Status};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use zexplore_index::data;
use zexplore_index::store::{Content, FORMAT, StoredFile, Writer};
use zexplore_index::update::{Allowed, UpdateError, Updated, Updater};
use zexplore_syntax::edges::{Edge, Outcome, Target};
use zexplore_syntax::facts::{FileFacts, Position, Token};
use zexplore_syntax::lang::{extract, extract_filed_while};

#[path = "callers_tests.rs"]
mod callers;
#[path = "closed_tests.rs"]
mod closed;
#[path = "held_outside_tests.rs"]
mod held_outside;
#[path = "left_out_tests.rs"]
mod left_out;
#[path = "members_tests.rs"]
mod members;
#[path = "../../zexplore-index/src/store/no_write.rs"]
mod no_write;
#[path = "passed_on_tests.rs"]
mod passed_on;
#[path = "passed_on_forms_tests.rs"]
mod passed_on_forms;
#[path = "records_tests.rs"]
mod records;
#[path = "rows_tests.rs"]
mod rows;
#[path = "../../zexplore-index/src/scratch.rs"]
pub(crate) mod scratch;
#[path = "search_tests.rs"]
mod search;
#[path = "type_places_tests.rs"]
mod type_places;
#[path = "typed_receivers_tests.rs"]
mod typed_receivers;
#[path = "types_tests.rs"]
mod types;
#[path = "ways_tests.rs"]
mod ways;

struct Project {
    dir: PathBuf,
    engine: Engine,
    /// Indexes the last file and the last edge first.
    reversed: bool,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// An edge in the form of the fixtures' labels.
fn edge(kind: &str, from: &str, at: (&str, u32, u32, &str), rest: Value) -> Value {
    let (file, line, column, text) = at;
    let mut edge = json!({"kind": kind, "from": from,
        "site": {"file": file, "line": line, "column": column, "text": text}});
    let rest = rest.as_object().unwrap().clone();
    edge.as_object_mut().unwrap().extend(rest);
    edge
}
fn exact(to: &str) -> Value {
    json!({"resolution": "exact", "to": to})
}
fn unknown(reason: &str) -> Value {
    json!({"resolution": "unresolvable", "reason": reason, "candidates": [],
        "candidates_complete": false})
}

impl Project {
    fn empty(name: &str) -> Project {
        Project::empty_in(&scratch::dir(), name)
    }
    fn empty_in(base: &Path, name: &str) -> Project {
        // Tests run at the same time, and two may choose the same name.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (process, number) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = base.join(format!("zx-engine-{process}-{number}-{name}"));
        fs::create_dir_all(dir.join("files")).unwrap();
        fs::create_dir(dir.join("index")).unwrap();
        let worktree = || Worktree {
            root: dir.join("files"),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        };
        let index = dir.join("index");
        let updater = Updater {
            worktree: worktree(),
            index: index.clone(),
        };
        let engine = Engine {
            worktree: worktree(),
            index,
            configuration: updater.configuration(),
            forces_a_grant_on_a_wider_index: false,
            only_definition: None,
        };
        Project {
            dir,
            engine,
            reversed: false,
        }
    }
    fn new(name: &str, files: &[(&str, &str)], edges: &[Value]) -> Project {
        let project = Project::empty(name);
        for (path, text) in files {
            project.write(path, text);
        }
        project.index(edges);
        project
    }
    /// Leaves the index as it is. The product never does this: each grant has an index of its own.
    fn force_a_grant_on_a_wider_index(&mut self, grant: Scope) {
        self.engine.worktree.grant = grant;
        self.engine.forces_a_grant_on_a_wider_index = true;
    }
    fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.engine.worktree.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(&self.engine.worktree.root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "git {args:?}: {error}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    /// Indexes with the updater and resolver of the product, not with edges written by hand. Only
    /// for a grant on the whole repository.
    fn update(&self) -> Updated {
        let updater = Updater {
            worktree: Worktree {
                root: self.engine.worktree.root.clone(),
                grant: Scope::whole(),
                outer_ignore_rules: String::new(),
            },
            index: self.engine.index.clone(),
        };
        updater.update(Default::default()).unwrap()
    }

    fn index(&self, edges: &[Value]) {
        self.index_as(edges, |_, _| ());
    }
    /// `alter` can make the index say something about a file that is not so.
    fn index_as(&self, edges: &[Value], alter: impl Fn(&str, &mut FileFacts)) {
        let mut known = Known::default();
        let worktree = &self.engine.worktree;
        let listing = worktree.check(None, &mut known).unwrap();
        let bytes = |path: &str, sha256| worktree.bytes(path, sha256).unwrap();
        let mut facts: BTreeMap<&str, FileFacts> = BTreeMap::new();
        // The written places are those of the parser, whatever `alter` does to the facts.
        let mut written = BTreeMap::new();
        for (path, entry) in &listing.entries {
            if let (Entry::File { sha256 }, Some(g)) = (entry, Grammar::from_path(path)) {
                let bytes = bytes(path, sha256);
                let filed = extract_filed_while(&[(g, &bytes)], &|| true).unwrap();
                let (mut of_file, filed) = filed.into_iter().next().unwrap();
                written.insert(path.as_str(), filed);
                alter(path, &mut of_file);
                facts.insert(path, of_file);
            }
        }
        let snapshot = Snapshot {
            rule: WORKTREE_RULE.into(),
            digest: listing.digest.clone(),
            // Not the one that chose the index file: files such as `.gitignore` count here too.
            configuration_digest: Sha256::try_from("d".repeat(64)).unwrap(),
            uncommitted_changes: listing.uncommitted_changes,
            content_state: listing.content_state,
            base: None,
        };
        let mut writer = Writer::open(&self.engine.index, &self.engine.configuration).unwrap();
        let publish = |update: &zexplore_index::store::Update| {
            let mut records: Vec<_> = known.records().collect();
            let mut code: Vec<_> = facts.iter().collect();
            if self.reversed {
                records.reverse();
                code.reverse();
            }
            for (path, entry, check_record) in records {
                let file = StoredFile {
                    path: path.into(),
                    entry: entry.clone(),
                    check_record,
                };
                let names = match entry {
                    Entry::File { sha256 } => data::names(path, &bytes(path, sha256)),
                    _ => None,
                };
                let content = match (entry, facts.get(path), &names) {
                    // As an updater may do with a file that is too large.
                    _ if path.starts_with("huge") => Content::Unread,
                    (Entry::File { .. }, Some(facts), _) => Content::Code(facts),
                    (Entry::File { .. }, None, Some(data)) => Content::Data {
                        names: &data.names,
                        decoded: data.decoded,
                    },
                    (Entry::File { .. }, None, None) => Content::Unsupported,
                    _ => Content::Unread,
                };
                let is_code = matches!(content, Content::Code(_));
                update.put_file(&file, content)?;
                if is_code {
                    update.put_written(path, &written[path])?;
                }
            }
            for (path, facts) in code {
                let here = edges.iter().filter(|e| e["site"]["file"] == **path);
                let mut here: Vec<Edge> = here.map(|e| from_label(e, facts)).collect();
                if self.reversed {
                    here.reverse();
                }
                update.put_edges(path, facts, &here)?;
            }
            Ok::<_, OpenError>(())
        };
        writer
            .publish(&snapshot, known.context().as_deref(), publish)
            .unwrap();
    }

    fn accepted(&self, request: Value) -> Accepted {
        let mut whole = json!({"version": 1});
        let fields = request.as_object().unwrap().clone();
        whole.as_object_mut().unwrap().extend(fields);
        let request = Request::parse(&whole.to_string()).unwrap();
        request.accept(&self.engine.worktree.grant).unwrap()
    }
    fn ask(&self, request: Value) -> QueryResult {
        let result = self.engine.answer("r1".into(), self.accepted(request));
        self.check_citations(&result);
        // Nothing can be complete if it is not known which files there are (EXP-COV-003).
        let state = result.snapshot.as_ref().map(|s| s.content_state);
        let is_complete = result.status == Status::Complete;
        assert!(!is_complete || state != Some(ContentState::Unknown));
        result
    }
    /// EXP-EVD-001: every cited name is where the answer says, in the bytes that are on disk.
    fn check_citations(&self, result: &QueryResult) {
        let line = |path: &str, line: u32| {
            let text = fs::read_to_string(self.engine.worktree.root.join(path)).unwrap();
            // The end of a last line does not begin another one.
            let mut lines = text.split_inclusive('\n');
            lines.nth(line as usize - 1).unwrap().to_owned()
        };
        let symbols = match &result.answer {
            Some(Answer::Definitions { symbols }) => symbols,
            Some(Answer::References { subjects, sites }) => {
                for site in sites {
                    assert_eq!(site.citation.lines.first, site.at.line);
                    line(&site.citation.path, site.at.line);
                }
                subjects
            }
            _ => return,
        };
        for symbol in symbols {
            let name = symbol.qualified_name.rsplit('.').next().unwrap();
            let name = name.split('~').next().unwrap();
            let text = line(&symbol.citation.path, symbol.name_at.line);
            assert!(text[symbol.name_at.column as usize - 1..].starts_with(name));
            line(&symbol.citation.path, symbol.citation.lines.last);
            for more in &symbol.declarations {
                let text = line(&more.citation.path, more.name_at.line);
                assert!(text[more.name_at.column as usize - 1..].starts_with(name));
                line(&more.citation.path, more.citation.lines.last);
            }
        }
    }
}

fn number(value: &Value) -> u32 {
    value.as_u64().unwrap() as u32
}
fn target(id: &Value) -> Target {
    let (path, qualified_name) = id.as_str().unwrap().split_once('#').unwrap();
    Target {
        path: path.into(),
        qualified_name: qualified_name.into(),
    }
}
fn from_label(label: &Value, facts: &FileFacts) -> Edge {
    let candidates = || {
        let all = label["candidates"].as_array();
        all.into_iter().flatten().map(target).collect()
    };
    let complete = label["candidates_complete"] == true;
    let to = || target(&label["to"]);
    let outcome = match label["resolution"].as_str().unwrap() {
        "exact" => Outcome::Exact { to: to() },
        "dispatch" => Outcome::Dispatch {
            to: to(),
            candidates: candidates(),
            complete,
        },
        "unresolvable" => Outcome::Unresolved {
            reason: serde_json::from_value(label["reason"].clone()).unwrap(),
            candidates: candidates(),
            complete,
        },
        "external" => Outcome::External,
        other => panic!("{other}"),
    };
    let at = Position {
        line: number(&label["site"]["line"]),
        column: number(&label["site"]["column"]),
    };
    let from = target(&label["from"]).qualified_name;
    let mut definitions = facts.definitions.iter();
    let from_id = definitions.position(|d| d.qualified_name == from);
    assert_eq!(from_id.is_none(), from.is_empty(), "{label}");
    Edge {
        kind: serde_json::from_value(label["kind"].clone()).unwrap(),
        name: Token {
            text: label["site"]["text"].as_str().unwrap().into(),
            at,
        },
        alias: label["alias"].as_str().map(|text| Token {
            text: text.into(),
            at,
        }),
        from: from_id,
        class: match outcome {
            Outcome::Unresolved { .. } => EvidenceClass::Unresolved,
            _ if label["evidence"] == "inferred" => EvidenceClass::Inferred,
            _ => EvidenceClass::Syntactic,
        },
        outcome,
        whole: false,
        only_offered: false,
    }
}

fn definitions(name: &str) -> Value {
    json!({"operation": "definitions", "target": {"name": name}})
}
fn references(name: &str) -> Value {
    json!({"operation": "references", "target": {"name": name}})
}
fn search(text: &str) -> Value {
    json!({"operation": "search", "target": {"text": text}})
}
fn with(mut request: Value, field: &str, value: Value) -> Value {
    request[field] = value;
    request
}
fn subjects(result: &QueryResult) -> Vec<String> {
    let symbols = match result.answer.as_ref().unwrap() {
        Answer::Definitions { symbols } => symbols,
        Answer::References { subjects, .. }
        | Answer::Callers { subjects, .. }
        | Answer::Callees { subjects, .. } => subjects,
        Answer::Search { .. } => unreachable!(),
    };
    let id = |s: &Symbol| format!("{}#{}", s.citation.path, s.qualified_name);
    symbols.iter().map(id).collect()
}
/// `kind path:line:column`, for every site.
fn sites(result: &QueryResult) -> Vec<String> {
    let Some(Answer::References { sites, .. }) = &result.answer else {
        panic!("not references")
    };
    let show = |s: &Reference| {
        let kind = serde_json::to_value(s.kind).unwrap();
        let (kind, at) = (kind.as_str().unwrap(), s.at);
        format!("{kind} {}:{}:{}", s.citation.path, at.line, at.column)
    };
    sites.iter().map(show).collect()
}
fn gaps(result: &QueryResult) -> &[Gap] {
    &result.completeness.as_ref().unwrap().reasons
}
/// The codes of the reasons.
fn codes(result: &QueryResult) -> Vec<String> {
    let code = |gap| {
        serde_json::to_value(gap).unwrap()["code"]
            .as_str()
            .unwrap()
            .into()
    };
    gaps(result).iter().map(code).collect()
}
/// `path:line:column` for each unresolved site that is listed, and how many there are.
fn unresolved(result: &QueryResult) -> (Vec<String>, u64) {
    let found = gaps(result).iter().find_map(|gap| match gap {
        Gap::UnresolvedSites { sites, total } => Some((sites, *total)),
        _ => None,
    });
    let Some((sites, total)) = found else {
        return (vec![], 0);
    };
    let show = |s: &TextMatch| format!("{}:{}:{}", s.citation.path, s.at.line, s.at.column);
    (sites.iter().map(show).collect(), total)
}

fn copy(from: &Path, to: &Path, crlf: bool) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let (path, name) = entry.map(|e| (e.path(), e.file_name())).unwrap();
        if path.is_dir() {
            copy(&path, &to.join(name), crlf);
        } else {
            let mut text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
            if crlf {
                text = text.replace('\n', "\r\n");
            }
            fs::write(to.join(name), text).unwrap();
        }
    }
}

/// EXP-ACC-001, EXP-ACC-002, EXP-ACC-003, EXP-PLAT-003: for every symbol of every fixture the
/// answer has exactly the labelled sites, with either line ending. A labelled query is never
/// called complete if its label says partial.
#[test]
fn exp_acc_001_answers_agree_with_the_labels_of_the_fixtures() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let (mut graded, mut cautious) = (0, vec![]);
    for (fixture, crlf) in [
        ("python-similar-names", false),
        ("python-similar-names", true),
        ("python-renamed-value", false),
        ("python-unknown-empty", false),
        ("typescript-similar-names", false),
        ("rust-similar-names", false),
    ] {
        let labels = fs::read(corpus.join(fixture).join("labels.json")).unwrap();
        let labels: Value = serde_json::from_slice(&labels).unwrap();
        let project = Project::empty(&format!("{fixture}-{crlf}"));
        let root = &project.engine.worktree.root;
        copy(&corpus.join(fixture).join("files"), root, crlf);
        // What only exists after a macro was expanded is not in the index.
        let all = labels["edges"].as_array().unwrap();
        let edges = all.iter().filter(|e| e["requires"] != "expansion");
        let edges: Vec<Value> = edges.cloned().collect();
        project.index(&edges);

        let ask = |id: &str| {
            let to = target(&json!(id));
            let name = to.qualified_name.rsplit('.').next().unwrap().to_owned();
            let target = json!({"name": name, "path": to.path});
            project.ask(json!({"operation": "references", "target": target}))
        };
        let mut checked = 0;
        for symbol in labels["symbols"].as_array().unwrap() {
            let id = symbol["id"].as_str().unwrap();
            if id.ends_with('#') || symbol["requires"] == "expansion" {
                continue;
            }
            let result = ask(id);
            let found = subjects(&result);
            let to = found.iter().position(|s| s == id);
            let to = to.unwrap_or_else(|| panic!("{fixture}: no {id} in {found:?}"));
            let Some(Answer::References { sites: all, .. }) = &result.answer else {
                unreachable!()
            };
            let of_this = all.iter().filter(|s| s.to == to);
            let found: BTreeSet<_> = of_this
                .map(|s| {
                    let kind = serde_json::to_value(s.kind).unwrap();
                    let kind = kind.as_str().unwrap().to_owned();
                    (kind, s.citation.path.clone(), s.at, s.from.clone())
                })
                .collect();
            let labelled = edges
                .iter()
                .filter(|e| e["to"] == id && e["kind"] != "overrides");
            let expected: BTreeSet<_> = labelled
                .map(|e| {
                    let site = &e["site"];
                    let at = Position {
                        line: number(&site["line"]),
                        column: number(&site["column"]),
                    };
                    let kind = e["kind"].as_str().unwrap().to_owned();
                    let path = site["file"].as_str().unwrap().to_owned();
                    (kind, path, at, target(&e["from"]).qualified_name)
                })
                .collect();
            assert_eq!(found, expected, "{fixture}: {id}");
            checked += 1;
        }
        assert!(checked >= 3, "{fixture}: {checked}");

        for query in labels["queries"].as_array().unwrap() {
            let result = match query["operation"].as_str().unwrap() {
                "definitions" => project.ask(definitions(query["name"].as_str().unwrap())),
                "references" => ask(query["subject"].as_str().unwrap()),
                _ => continue,
            };
            let expected = &query["expected"];
            if query["operation"] == "definitions" {
                let all = expected["results"].as_array().unwrap().iter();
                let all: Vec<_> = all.map(|r| r["symbol"].as_str().unwrap()).collect();
                assert_eq!(subjects(&result), all, "{fixture}: {query}");
            }
            let complete = result.status == Status::Complete;
            assert!(
                !complete || expected["completeness"] == "complete",
                "{query}"
            );
            let agrees = complete == (expected["completeness"] == "complete");
            if !agrees {
                let id = query["id"].as_str().unwrap();
                cautious.push(format!("{fixture} {id} {}", codes(&result).join(" ")));
            }
            graded += 1;
        }
    }
    // The labels allow more here. Someone who reads `getattr(legacy, ...)` or `handlers[name]` sees
    // that it cannot reach this symbol, and the engine does not. Nor does it expand macros.
    let expected = [
        "python-similar-names references-line-parser unresolved_sites",
        "python-similar-names references-line-parser unresolved_sites",
        "typescript-similar-names references-line-parser unresolved_sites",
        "rust-similar-names define-parse-config unexpanded_macros",
        "rust-similar-names define-absent unexpanded_macros",
    ];
    assert_eq!(cautious, expected);
    assert!(graded >= 12, "{graded}");
}

const CONFIG: &str = "def parse_config(text):\n    return text\n";
const LEGACY: &str = "# old\ndef parse_config(text):\n    return [text]\n";
const MAIN: &str =
    "from config import parse_config\n\ndef run(text):\n    return parse_config(text)\n";

fn two_parsers(name: &str) -> Project {
    let files = [
        ("config.py", CONFIG),
        ("legacy.py", LEGACY),
        ("main.py", MAIN),
    ];
    Project::new(name, &files, &uses())
}
fn uses() -> [Value; 2] {
    let to = || exact("config.py#parse_config");
    [
        edge(
            "imports",
            "main.py#",
            ("main.py", 1, 20, "parse_config"),
            to(),
        ),
        edge(
            "calls",
            "main.py#run",
            ("main.py", 4, 12, "parse_config"),
            to(),
        ),
    ]
}
fn in_file(name: &str, path: &str) -> Value {
    with(
        references(name),
        "target",
        json!({"name": name, "path": path}),
    )
}

#[test]
fn exp_cov_003_an_answer_says_what_it_does_not_know() {
    let project = two_parsers("complete");
    let both = project.ask(references("parse_config"));
    assert_eq!(codes(&both), ["several_symbols"]);
    assert_eq!(sites(&both), ["imports main.py:1:20", "calls main.py:4:12"]);
    let one = project.ask(in_file("parse_config", "config.py"));
    assert_eq!((one.status, sites(&one).len()), (Status::Complete, 2));
    let none = project.ask(in_file("parse_config", "legacy.py"));
    assert_eq!(
        none.completeness.as_ref().unwrap().empty,
        Some(Empty::Verified)
    );
    assert_eq!(none.notes[0].code, NoteCode::NotProofOfUnused);
    let absent = project.ask(references("parse_confg"));
    assert_eq!(codes(&absent), ["subject_not_found"]);
    assert_eq!(
        project.ask(definitions("parse_confg")).status,
        Status::Complete
    );
}

/// EXP-FRESH-001, EXP-FRESH-004: nothing comes from a file that changed, and the answer names it.
#[test]
fn exp_fresh_004_a_changed_file_is_named_and_not_cited() {
    let project = two_parsers("stale");
    let before = project.ask(definitions("parse_config"));
    assert_eq!(
        subjects(&before),
        ["config.py#parse_config", "legacy.py#parse_config"]
    );
    project.write("legacy.py", "def parse_all(text):\n    return text\n");
    project.write("new.py", CONFIG);
    let after = project.ask(definitions("parse_config"));
    assert_eq!(subjects(&after), ["config.py#parse_config"]);
    let stale = |paths: &[&str]| Gap::StaleFiles {
        paths: paths.iter().map(|p| p.to_string()).collect(),
        list_complete: true,
        total: Some(paths.len() as u64),
    };
    assert_eq!(gaps(&after), [stale(&["legacy.py", "new.py"])]);
    // It still names the bytes that were indexed, and says nothing about the commit.
    let (before, after) = (before.snapshot.unwrap(), after.snapshot.unwrap());
    assert_eq!(before.digest, after.digest);
    assert_eq!(after.content_state, ContentState::Unknown);

    fs::remove_file(project.engine.worktree.root.join("main.py")).unwrap();
    let result = project.ask(in_file("parse_config", "config.py"));
    assert!(sites(&result).is_empty());
    assert_eq!(result.completeness.unwrap().empty, Some(Empty::Unknown));
    // The symbol was there when the file was indexed, so its name is not called misspelled.
    let gone = project.ask(in_file("parse_config", "legacy.py"));
    assert_eq!(gaps(&gone), [stale(&["legacy.py", "main.py", "new.py"])]);
}

/// EXP-FRESH-004, EXP-EVD-001: the same for a file that changes after the comparison.
#[test]
fn exp_fresh_004_a_file_that_changes_during_the_query_is_not_cited() {
    let project = two_parsers("race");
    let request = project.accepted(in_file("parse_config", "config.py"));
    let edit = || project.write("main.py", "\n\n\n");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (_, answer, gaps) = answered.ok().unwrap();
    let Answer::References { subjects, sites } = answer else {
        unreachable!()
    };
    assert_eq!((subjects.len(), sites.len()), (1, 0));
    let stale = Gap::StaleFiles {
        paths: vec!["main.py".into()],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps, [stale]);
}

/// EXP-FRESH-004: a file that is found to have changed after the comparison leaves the list of
/// changed files incomplete, because the others are not compared again. Here it is found where it is
/// cited, where a text search reads it, and where it is searched for a name.
#[test]
fn exp_fresh_004_a_change_found_during_the_query_leaves_the_list_incomplete() {
    for (question, changed) in [
        (definitions("parse_config"), "legacy.py"),
        (search("parse_config"), "main.py"),
        (in_file("parse_config", "config.py"), "main.py"),
    ] {
        let project = two_parsers("late");
        let request = project.accepted(question.clone());
        let edit = || project.write(changed, "\n");
        let answered = project.engine.run(&request, Instant::now(), edit);
        let (_, _, gaps) = answered.ok().unwrap();
        let stale = Gap::StaleFiles {
            paths: vec![changed.into()],
            list_complete: false,
            total: None,
        };
        assert!(gaps.contains(&stale), "{question}: {gaps:?}");
    }
}

/// EXP-FRESH-004, EXP-ISO-001: the same for a file that the request leaves out. It is read to see
/// whether it exports the subject by default, or, with one symbol of the name, whether it may give
/// the subject another one. It is not named, and the answer is not complete.
#[test]
fn exp_fresh_004_a_change_found_outside_the_requested_scope_is_counted() {
    let load = "export function load() {}\n";
    let by_default = "import { load } from \"../app/a\";\nexport default load;\n";
    let other = "export const x = 1;\n";
    let cases: [&[(&str, &str)]; 2] = [
        // With two symbols of the name, nothing but the question of the default export reads it.
        &[
            ("app/a.ts", load),
            ("app/b.ts", load),
            ("lib/d.ts", by_default),
        ],
        &[("app/a.ts", load), ("lib/d.ts", other)],
    ];
    for (n, files) in cases.into_iter().enumerate() {
        let project = records::resolved(&format!("late-outside-{n}"), files);
        let question = with(references("load"), "scope", json!(["app"]));
        let before = project.ask(question.clone());
        assert!(!codes(&before).contains(&"stale_files".into()), "{n}");
        let request = project.accepted(question);
        let edit = || project.write("lib/d.ts", "export {};\n");
        let answered = project.engine.run(&request, Instant::now(), edit);
        let (_, _, gaps) = answered.ok().unwrap();
        let stale = Gap::StaleFiles {
            paths: vec![],
            list_complete: false,
            total: None,
        };
        assert!(gaps.contains(&stale), "{n}: {gaps:?}");
        assert!(!format!("{gaps:?}").contains("lib"), "{n}: {gaps:?}");
    }
}

/// EXP-FRESH-004, EXP-COV-002: a file passes the subject's module on, by a path that the resolver
/// does not know, and changes after the comparison. Its new text says nothing about the module. The
/// answer names the file or stays incomplete. `load` is the subject, and `loads` has a similar name.
#[test]
fn exp_fresh_004_a_file_that_passes_a_module_on_and_changes_during_the_query_counts() {
    let first = (
        "app/first.ts",
        "export function load() {}\nexport const all = [load];\n",
    );
    let elsewhere = "import { load } from \"other\";\nload();\nfunction loads() {}\n";
    let passes =
        "import * as m from \"@/first\";\nfor (const f of Object.values(m)) (f as any)();\n";
    let outside = || json!({"resolution": "external"});
    for (n, bridge) in ["app/bridge.ts", "lib/bridge.ts"].into_iter().enumerate() {
        let files = [first, ("app/a.ts", elsewhere), (bridge, passes)];
        let edges = [
            edge(
                "imports",
                "app/a.ts#",
                ("app/a.ts", 1, 10, "load"),
                outside(),
            ),
            edge("calls", "app/a.ts#", ("app/a.ts", 2, 1, "load"), outside()),
        ];
        let project = Project::new(&format!("race-of-a-module-{n}"), &files, &edges);
        let question = with(in_file("load", "app/first.ts"), "scope", json!(["app"]));
        let before = project.ask(question.clone());
        assert_eq!(before.status, Status::Partial, "{bridge}");
        let request = project.accepted(question);
        let edit = || project.write(bridge, "export {};\n");
        let answered = project.engine.run(&request, Instant::now(), edit);
        let (_, _, gaps) = answered.ok().expect("an answer, and no internal error");
        if bridge.starts_with("app") {
            let stale = Gap::StaleFiles {
                paths: vec![bridge.into()],
                list_complete: false,
                total: None,
            };
            assert!(gaps.contains(&stale), "{gaps:?}");
        } else {
            assert!(
                !gaps.is_empty() && !format!("{gaps:?}").contains("lib"),
                "{gaps:?}"
            );
        }
    }
}

/// EXP-ISO-001: whatever a hidden file holds, the whole answer is the same as without that file.
/// The edges are written here, so this does not show that a resolver gives the visible files the
/// same edges in both cases.
#[test]
fn exp_iso_001_an_answer_tells_nothing_from_outside_the_grant() {
    const HIDDEN: &str = "from src.config import parse_config\nparse_config(1)\neval(x)\n";
    let to = || exact("src/config.py#parse_config");
    let main = |line, column| ("src/main.py", line, column, "parse_config");
    let visible = [
        edge("imports", "src/main.py#", main(1, 20), to()),
        edge("calls", "src/main.py#run", main(4, 12), to()),
    ];
    let shown = [
        ("src/config.py", CONFIG),
        ("src/main.py", MAIN),
        (
            "src/tree.py",
            "class Base:\n    def visit(self):\n        pass\n",
        ),
        // Each of these words is a name that only a hidden file gives the symbol.
        ("src/notes.md", "load it first, then store it\n"),
        ("src/calls.py", "load(1)\nstore(2)\nother(3)\n"),
    ];
    let open = [(1, "load"), (2, "store"), (3, "other")].map(|(line, name)| {
        let at = ("src/calls.py", line, 1, name);
        edge("calls", "src/calls.py#", at, unknown("not_found"))
    });
    let visible = [&visible[..], &open[..]].concat();

    let in_hidden = |kind: &str, line, column, name, rest| {
        let at = ("secret/use.py", line, column, name);
        edge(kind, "secret/use.py#", at, rest)
    };
    let hidden_use = |kind: &str| in_hidden(kind, 1, 24, "parse_config", to());
    let renamed = |kind: &str, name: &str| with(hidden_use(kind), "alias", json!(name));
    let child =
        "from src.tree import Base\n\nclass Child(Base):\n    def visit(self):\n        pass\n";
    let overrides = edge(
        "overrides",
        "secret/child.py#Child.visit",
        ("secret/child.py", 4, 9, "visit"),
        exact("src/tree.py#Base.visit"),
    );
    let of_eval = in_hidden("calls", 3, 1, "eval", unknown("evaluated_code"));
    let of_name = in_hidden("calls", 2, 1, "parse_config", unknown("not_found"));
    type Case<'a> = (&'a str, (&'a str, &'a str), Vec<Value>);
    let hidden: [Case; 14] = [
        ("import", ("use.py", HIDDEN), vec![hidden_use("imports")]),
        (
            "renamed import",
            ("use.py", HIDDEN),
            vec![renamed("imports", "load")],
        ),
        (
            "renamed re-export",
            ("use.py", HIDDEN),
            vec![renamed("re_exports", "store")],
        ),
        (
            "use as a value",
            ("use.py", HIDDEN),
            vec![hidden_use("references")],
        ),
        ("second definition", ("config.py", CONFIG), vec![]),
        ("override", ("child.py", child), vec![overrides]),
        ("evaluated code", ("use.py", HIDDEN), vec![of_eval]),
        ("unresolved call", ("use.py", HIDDEN), vec![of_name]),
        ("parse error", ("broken.py", "def parse_config(\n"), vec![]),
        ("unsupported file", ("run.sh", "parse_config\n"), vec![]),
        (
            "data file",
            ("names.toml", "name = 'parse_config'\n"),
            vec![],
        ),
        ("undecoded data file", ("bad.toml", "name = '\\\n"), vec![]),
        ("macros", ("lib.rs", "make!(parse_config);\n"), vec![]),
        (
            "other definition",
            ("other.py", "def absent():\n    pass\n"),
            vec![],
        ),
    ];
    let requests = [
        definitions("parse_config"),
        definitions("absent"),
        definitions("visit"),
        references("parse_config"),
        references("absent"),
        references("visit"),
        // The hidden file is in the index, and the request does not narrow the scope.
        in_file("parse_config", "src/config.py"),
        with(
            references("parse_config"),
            "scope",
            json!(["src/config.py"]),
        ),
        with(references("parse_config"), "limits", json!({"results": 1})),
        search("parse_config"),
        // Only hidden files have this text.
        search("eval"),
    ];
    let answers = |project: &mut Project| {
        project.force_a_grant_on_a_wider_index(Scope::paths(&["src"]).unwrap());
        requests.clone().map(|request| {
            let mut result = project.ask(request);
            result.usage.wall_ms = None;
            serde_json::to_string(&result).unwrap()
        })
    };
    // An unsupported file with one of the hidden names keeps every answer but a search partial.
    let script = [("src/run.sh", "load\nstore\n")];
    let write_project = |name: &str, files: &[(&str, &str)]| {
        let project = Project::empty(name);
        for (path, text) in files {
            project.write(path, text);
        }
        project
    };
    for (round, shown) in [shown.to_vec(), [&shown[..], &script].concat()]
        .into_iter()
        .enumerate()
    {
        let mut baseline = write_project("iso", &shown);
        let with_hidden: Vec<_> = hidden
            .iter()
            .enumerate()
            .map(|(i, (what, (name, text), edges))| {
                let path = format!("secret/{name}");
                let files = [&shown[..], &[(&path[..], *text)]].concat();
                (what, write_project(&format!("iso-{i}"), &files), edges)
            })
            .collect();
        scratch::wait_for_file_stamps();
        baseline.index(&visible);
        let expected = answers(&mut baseline);
        for i in [0, 6, 9, 10] {
            let complete = expected[i].contains("\"status\":\"complete\"");
            assert_eq!(complete, round == 0 || i > 8, "{}", expected[i]);
        }
        for (what, mut project, edges) in with_hidden {
            let edges = [&visible[..], &edges[..]].concat();
            project.index(&edges);
            let found = answers(&mut project);
            for (found, expected) in found.iter().zip(&expected) {
                assert_eq!(found, expected, "{what}");
            }
        }
    }
}

/// The resolver has used the hidden file, so what is left after the comparison with the grant still
/// says that it exists. This is why the engine refuses such an index.
#[test]
fn exp_iso_001_an_index_for_a_wider_grant_is_refused() {
    let call = "import { load } from \"../secret/a\";\nload();\n";
    let load = "export function load() {}\n";
    let (call, own) = (("src/app.ts", call), ("src/b.ts", load));
    let hidden = ("secret/a.ts", load);
    let mut project = records::resolved("wider", &[call, hidden, own]);
    let grant = Scope::paths(&["src"]).unwrap();
    let questions = [definitions("load"), references("load"), search("load")];

    project.engine.worktree.grant = grant.clone();
    for question in questions {
        let result = serde_json::to_value(project.ask(question)).unwrap();
        assert_eq!(result["status"], "failed", "{result}");
        assert_eq!(result["failure"]["code"], "internal_error", "{result}");
        let text = result.to_string();
        let digest = &project.engine.configuration.as_str()[..12];
        for part in ["secret", "src", digest] {
            assert!(!text.contains(part), "{part}: {text}");
        }
    }

    project.force_a_grant_on_a_wider_index(grant.clone());
    let from_wider = project.ask(references("load"));
    let updater = Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant,
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    updater.update(Default::default()).unwrap();
    project.engine.configuration = updater.configuration();
    project.engine.forces_a_grant_on_a_wider_index = false;
    let from_own = project.ask(references("load"));
    assert_ne!(unresolved(&from_wider), unresolved(&from_own));
}

/// ZEXP-175, EXP-FRESH-004 and EXP-ISO-001. The caller can see `load` in `src`,
/// and has no grant for the similarly named `load_all` in `hidden`.
#[test]
fn exp_fresh_004_exp_iso_001_stale_total_only_counts_paths_in_the_grant() {
    let mut project = Project::empty("stale-total-grant");
    project.write("src/config.py", "def load(): pass\n");
    project.write("hidden/config.py", "def load_all(): pass\n");
    let grant = Scope::paths(&["src"]).unwrap();
    project.engine.worktree.grant = grant.clone();
    let updater = Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant,
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    updater.update(Allowed::default()).unwrap();
    project.engine.configuration = updater.configuration();

    let ask = || {
        let mut result = project.ask(references("load"));
        result.usage.wall_ms = None;
        result
    };
    let before = ask();
    assert_eq!(before.status, Status::Complete);
    project.write("hidden/config.py", "def load_all(): return 1\n");
    project.write("hidden/new.py", "def load(): pass\n");
    assert_eq!(ask(), before);

    project.write("src/config.py", "def load(): return 2\n");
    let stale = ask();
    assert_eq!(
        gaps(&stale),
        [Gap::StaleFiles {
            paths: vec!["src/config.py".into()],
            list_complete: true,
            total: Some(1),
        }]
    );
    assert!(!serde_json::to_string(&stale).unwrap().contains("hidden"));
}

#[test]
fn exp_iso_001_a_narrowed_scope_limits_results_and_reasons() {
    let project = two_parsers("scope");
    project.write("tools/run.sh", "parse_config\n");
    project.index(&uses());
    let all = project.ask(definitions("run"));
    assert_eq!(codes(&all), ["unsupported_files"]);
    let some = with(definitions("run"), "scope", json!(["main.py"]));
    assert_eq!(project.ask(some).status, Status::Complete);
    // The symbol has to be in scope as well.
    let elsewhere = with(references("parse_config"), "scope", json!(["main.py"]));
    let elsewhere = project.ask(elsewhere);
    assert_eq!(codes(&elsewhere), ["subject_not_found"]);
}

/// EXP-FRESH-004: a target can depend on a file that the request leaves out, such as one that
/// passes a name on or a `tsconfig.json`. If that file changed, a use may be wrong or missing.
#[test]
fn exp_fresh_004_a_change_outside_the_requested_scope_can_move_a_reference() {
    let main =
        "from between import parse_config\n\ndef run(text):\n    return parse_config(text)\n";
    let files = [
        ("config.py", CONFIG),
        ("legacy.py", LEGACY),
        ("between.py", "from config import parse_config\n"),
        ("main.py", main),
    ];
    let uses_of = |path: &str| {
        let to = || exact(&format!("{path}#parse_config"));
        let import = |file, column| {
            let at = (file, 1, column, "parse_config");
            edge("imports", &format!("{file}#"), at, to())
        };
        let call = ("main.py", 4, 12, "parse_config");
        [
            import("between.py", 20),
            import("main.py", 21),
            edge("calls", "main.py#run", call, to()),
        ]
    };
    let project = Project::new("moved", &files, &uses_of("config.py"));
    let some = |request| {
        with(
            request,
            "scope",
            json!(["config.py", "legacy.py", "main.py"]),
        )
    };
    let of = |path| project.ask(some(in_file("parse_config", path)));
    assert_eq!(of("config.py").status, Status::Complete);
    assert_eq!(of("legacy.py").status, Status::Complete);

    // Now `main.py` calls the other one, and none of the requested files changed.
    project.write("between.py", "from legacy import parse_config\n");
    let elsewhere = [Gap::StaleFiles {
        paths: vec![],
        list_complete: false,
        total: None,
    }];
    for path in ["config.py", "legacy.py"] {
        let result = of(path);
        assert_eq!(gaps(&result), elsewhere, "{path}");
        assert!(!serde_json::to_string(&result).unwrap().contains("between"));
    }
    // A definition comes from its own file only.
    let defined = project.ask(some(definitions("parse_config")));
    assert_eq!(defined.status, Status::Complete);
    // The digest is the one of the generation (EXP-FRESH-002).
    let of_generation = defined.snapshot.unwrap().configuration_digest;
    assert_eq!(of_generation, Sha256::try_from("d".repeat(64)).unwrap());
    // What nobody asked about stays complete once it is indexed again.
    project.index(&uses_of("legacy.py"));
    assert_eq!(of("legacy.py").status, Status::Complete);
    assert_eq!(sites(&of("legacy.py")).len(), 2);
}

/// EXP-COV-002: a path that leads nowhere, or through a link, is not a verified "none".
#[test]
fn exp_cov_002_a_requested_path_that_was_not_read_is_named() {
    let project = two_parsers("paths");
    project.write("real/deep/a.py", CONFIG);
    let mut paths = vec!["typo", "config.pyc"];
    if cfg!(unix) {
        #[cfg(unix)]
        std::os::unix::fs::symlink("real", project.engine.worktree.root.join("link")).unwrap();
        paths.extend(["link", "link/deep", "link/deep/a.py"]);
    }
    project.index(&uses());
    for path in paths {
        for request in [
            with(definitions("absent"), "scope", json!(["main.py", path])),
            with(
                definitions("x"),
                "target",
                json!({"name": "absent", "path": path}),
            ),
        ] {
            let result = project.ask(request);
            let skipped = gaps(&result).iter().find_map(|gap| match gap {
                Gap::SkippedFiles { paths, .. } => Some(paths),
                _ => None,
            });
            assert!(skipped.unwrap().contains(&path.to_string()), "{path}");
            assert!(
                !serde_json::to_string(&result).unwrap().contains("real"),
                "{path}"
            );
        }
    }
}

/// The paths in `skipped_files`, and their number.
fn skipped(result: &QueryResult) -> (Vec<&str>, u64) {
    let found = gaps(result).iter().find_map(|gap| match gap {
        Gap::SkippedFiles { paths, total } => {
            Some((paths.iter().map(String::as_str).collect(), *total))
        }
        _ => None,
    });
    found.unwrap_or_default()
}

/// EXP-EVD-001: a cited line exists in the file. A line break at the end does not begin a line.
#[test]
fn exp_evd_001_a_line_after_the_end_is_never_cited() {
    let two = "def f(x):\n    return x\n";
    for (text, last, fine) in [
        (two, 2, true),
        (two, 3, false),
        (two.trim_end(), 2, true),
        (two.trim_end(), 3, false),
        ("", 1, false),
    ] {
        let project = Project::empty("end");
        project.write("a.py", text);
        project.index_as(&[], |_, facts| {
            *facts = extract(Grammar::Python, two.as_bytes());
            facts.definitions[0].extent.last = last;
        });
        let result = project.ask(definitions("f"));
        let expected = if fine {
            Status::Complete
        } else {
            Status::Failed
        };
        assert_eq!(result.status, expected, "{last} of {text:?}");
    }
}

/// EXP-EVD-001: the parser and the engine count lines by one rule. An empty file has one line, for
/// its own module, and nothing else can be cited there.
#[test]
fn exp_evd_001_an_empty_file_can_be_imported() {
    for text in ["", "x", "x\n", "x\ny", "\n", "\n\n", "x\r\ny\r\n"] {
        let counted = extract(Grammar::Python, text.as_bytes()).lines;
        assert_eq!(lines_in(text.as_bytes()), counted, "{text:?}");
    }
    let main = "import pkg\nfrom pkg.config import parse_config\nparse_config(pkg)\n";
    let files = [
        ("pkg/__init__.py", ""),
        ("pkg/config.py", CONFIG),
        ("main.py", main),
    ];
    let config = || exact("pkg/config.py#parse_config");
    let edges = [
        edge(
            "imports",
            "main.py#",
            ("main.py", 1, 8, "pkg"),
            exact("pkg/__init__.py#"),
        ),
        edge(
            "imports",
            "main.py#",
            ("main.py", 2, 24, "parse_config"),
            config(),
        ),
        edge(
            "calls",
            "main.py#",
            ("main.py", 3, 1, "parse_config"),
            config(),
        ),
    ];
    let project = Project::new("empty-file", &files, &edges);
    let result = project.ask(references("parse_config"));
    assert_eq!(result.status, Status::Complete);
    assert_eq!(
        sites(&result),
        ["imports main.py:2:24", "calls main.py:3:1"]
    );
    for name in ["pkg", "__init__"] {
        let result = project.ask(definitions(name));
        assert_eq!(
            (result.status, subjects(&result).len()),
            (Status::Complete, 0)
        );
    }
}

/// EXP-COV-003, EXP-FRESH-004, EXP-FRESH-005: an unknown inventory rules out a complete
/// answer and an exact stale total, even when the answer names a known changed file.
#[test]
fn exp_cov_003_no_answer_is_complete_if_the_content_state_is_unknown() {
    let commit = "1".repeat(40);
    let submodule = |project: &Project| {
        let record = format!("160000,{commit},vendor/lib");
        project.git(&["update-index", "--add", "--cacheinfo", &record]);
        project.git(&["commit", "-q", "-m", "x"]);
    };
    type Change<'a> = &'a dyn Fn(&Project);
    let cases: [(&str, Change); 5] = [
        ("nothing", &|_| ()),
        ("a submodule without its directory", &submodule),
        ("a submodule that is not checked out", &|project| {
            submodule(project);
            fs::create_dir_all(project.engine.worktree.root.join("vendor/lib")).unwrap();
        }),
        ("a submodule that was taken out of the index", &|project| {
            submodule(project);
            project.git(&["update-index", "--force-remove", "vendor/lib"]);
        }),
        ("another repository", &|project| {
            project.write("vendor/lib/a.py", "");
            let inner = project.engine.worktree.root.join("vendor/lib");
            project.git(&["init", "-q", inner.to_str().unwrap()]);
        }),
    ];
    for (n, (what, change)) in cases.into_iter().enumerate() {
        let project = two_parsers(&format!("state-{n}"));
        project.git(&["init", "-q"]);
        project.git(&["add", "-A"]);
        project.git(&["commit", "-q", "-m", "x"]);
        change(&project);
        project.index(&uses());
        for request in [
            definitions("absent"),
            in_file("parse_config", "config.py"),
            json!({"operation": "search", "target": {"text": "absent"}}),
        ] {
            let result = project.ask(request);
            let state = result.snapshot.unwrap().content_state;
            let is_known = state != ContentState::Unknown;
            assert_eq!(is_known, n == 0, "{what}");
            assert_eq!(result.status == Status::Complete, is_known, "{what}");
        }
        if n != 0 {
            project.write("changed.py", CONFIG);
            let result = project.ask(definitions("parse_config"));
            let stale = gaps(&result).iter().find_map(|gap| match gap {
                Gap::StaleFiles { paths, total, .. } => Some((paths, *total)),
                _ => None,
            });
            let (paths, total) = stale.expect("a known changed path");
            assert!(paths.iter().any(|path| path == "changed.py"), "{what}");
            assert_eq!(total, None, "{what}");
        }
    }
}

/// EXP-PLAT-002, EXP-COV-003: Git records two spellings of a name, and one of them is on disk.
#[test]
fn exp_plat_002_a_collision_is_named_and_nothing_is_complete() {
    let project = two_parsers("collision");
    assert_eq!(project.ask(definitions("absent")).status, Status::Complete);
    project.git(&["init", "-q"]);
    let blob = project.git(&["hash-object", "-w", "config.py"]);
    for name in ["Config.py", "config.py"] {
        let record = format!("100644,{blob},{name}");
        project.git(&["update-index", "--add", "--cacheinfo", &record]);
    }
    project.index(&uses());
    for request in [definitions("absent"), references("parse_config")] {
        assert_eq!(skipped(&project.ask(request)), (vec!["Config.py"], 1));
    }
    // An import can mean the other spelling, also if the request leaves both out.
    let narrow = |request| with(request, "scope", json!(["legacy.py", "main.py"]));
    assert_eq!(
        skipped(&project.ask(narrow(references("parse_config")))),
        (vec![], 1)
    );
    assert_eq!(
        project.ask(narrow(definitions("absent"))).status,
        Status::Complete
    );
}

/// The second name that Windows keeps for a folder with a long one, such as `RUNNER~1`.
#[cfg(windows)]
fn short_name(folder: &Path) -> PathBuf {
    use std::os::windows::process::CommandExt;
    // `cmd` reads its line in its own way, so it is given as it stands.
    let out = std::process::Command::new("cmd")
        .raw_arg(r#"/D /C for %I in ("%ZX_FOLDER%") do @echo %~sI"#)
        .env("ZX_FOLDER", folder)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{error}");
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
}

/// EXP-PLAT-002: a project that is opened by its short name is the same project: the same files, the
/// same digest and the same answer.
#[cfg(windows)]
#[test]
fn exp_plat_002_a_short_name_opens_the_same_project() {
    // The drive of the test folders may keep no short names. The temp folder of the user is on the
    // system drive, which does. With neither, nothing is tried here, and that is a failure.
    let user = std::env::var_os("LOCALAPPDATA").map(|dir| Path::new(&dir).join("Temp"));
    let bases = [Some(std::env::temp_dir()), user];
    let found = bases.into_iter().flatten().find_map(|base| {
        let project = Project::empty_in(&base, "a folder with a long name");
        // The temp folder can be written with a short name already.
        let full = fs::canonicalize(&project.engine.worktree.root).unwrap();
        let full = full.to_str().unwrap();
        let long = PathBuf::from(full.strip_prefix(r"\\?\").unwrap_or(full));
        let short = short_name(&long);
        (short != long).then_some((project, long, short))
    });
    let (mut project, long, short) = found.expect("a drive that keeps short names");
    println!("long {} short {}", long.display(), short.display());
    assert!(short.to_str().unwrap().contains('~'), "{}", short.display());

    project.engine.worktree.root = long;
    project.write("app/util.py", "def load():\n    pass\n");
    let uses = "from util import load\n\ndef go():\n    load()\n";
    project.write("app/main.py", uses);
    project.git(&["init", "-q"]);
    // As the files are written, whatever the system's Git is set to.
    project.git(&["config", "core.autocrlf", "false"]);
    project.git(&["add", "-A"]);
    project.git(&["commit", "-q", "-m", "x"]);
    let update = |project: &Project| {
        let worktree = Worktree {
            root: project.engine.worktree.root.clone(),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        };
        let index = project.engine.index.clone();
        let updater = Updater { worktree, index };
        let updated = updater.update(Default::default()).unwrap();
        (updated, updater.configuration())
    };
    let seen = |project: &Project| {
        let listing = project.engine.worktree.list(None).unwrap();
        assert!(listing.git_error.is_none(), "{:?}", listing.git_error);
        let digest = zexplore_index::worktree::digest(&listing.entries);
        let mut answer = serde_json::to_value(project.ask(references("load"))).unwrap();
        // How long it took is not part of the answer.
        answer.as_object_mut().unwrap().remove("usage");
        (listing.entries, listing.content_state, digest, answer)
    };
    let (first, configuration) = update(&project);
    project.engine.configuration = configuration.clone();
    let by_long = seen(&project);
    // Something to compare: the files are those of a commit, and the use is found.
    assert_eq!(by_long.1, ContentState::ExactCommit);
    assert_eq!(by_long.3["status"], "complete", "{}", by_long.3);
    assert!(
        by_long.3.to_string().contains("app/main.py"),
        "{}",
        by_long.3
    );

    project.engine.worktree.root = short;
    assert_eq!(seen(&project), by_long);
    // The index of the long name serves the short one, and nothing in it is out of date.
    let (second, same) = update(&project);
    assert_eq!(same, configuration);
    assert_eq!(second.generation, first.generation);
    assert_eq!((second.files_parsed, second.files_resolved), (0, 0));
}

/// EXP-COV-002: the path of the target can lie outside the requested scope. It is there.
#[test]
fn exp_cov_002_a_file_outside_the_requested_scope_is_not_called_skipped() {
    let project = two_parsers("elsewhere");
    for (path, there) in [("config.py", true), ("typo.py", false)] {
        for operation in ["definitions", "references"] {
            let result = project.ask(json!({"operation": operation, "scope": ["main.py"],
                "target": {"name": "parse_config", "path": path}}));
            assert_eq!(subjects(&result), [""; 0]);
            let expected = if there { (vec![], 0) } else { (vec![path], 1) };
            assert_eq!(skipped(&result), expected, "{operation} {path}");
        }
    }
}

/// The files in docs/samples/results, by name. `edit` makes one by changing a single place in the
/// text of another.
fn samples() -> Vec<(&'static str, String)> {
    let number = |n: u32| format!("00000000-0000-4000-8000-{n:012}");
    let text = |n, mut result: QueryResult| {
        result.request_id = number(n);
        // Both counters depend on the run, including whether freshness reused a file stamp.
        let made_up = u64::from(result.answer.is_some());
        result.usage.wall_ms = result.usage.wall_ms.map(|_| made_up);
        if result.answer.is_some() {
            assert!(result.usage.bytes_read.is_some());
            result.usage.bytes_read = Some(1024);
        }
        let text = serde_json::to_string_pretty(&result).unwrap() + "\n";
        // The real ones change with nearly every change of the code.
        text.replace(&RULES[..12], "0123456789ab")
    };
    let small = two_parsers("sample-complete");
    let asked = with(
        in_file("parse_config", "config.py"),
        "correlation_id",
        json!(number(100)),
    );
    let complete = text(1, small.ask(asked));

    let parser = "pub fn parse_config(text: &str) -> usize {\n    text.len()\n}\n";
    let lib = "pub mod config;\npub mod legacy;\n\nuse config::parse_config;\n\n\
        pub fn load(text: &str) -> usize {\n    parse_config(text)\n}\n";
    let files = [
        ("src/config.rs", parser),
        ("src/legacy.rs", parser),
        ("src/lib.rs", lib),
    ];
    let to_config = |kind, from, line, column| {
        let at = ("src/lib.rs", line, column, "parse_config");
        edge(kind, from, at, exact("src/config.rs#parse_config"))
    };
    let edges = [
        to_config("imports", "src/lib.rs#", 4, 13),
        to_config("calls", "src/lib.rs#load", 7, 5),
    ];
    let rust = Project::new("sample-partial", &files, &edges);
    let partial = text(2, rust.ask(in_file("parse_config", "src/config.rs")));

    let refused = |n, request: Value| {
        let grant = Scope::paths(&["src"]).unwrap();
        let refusal = Request::parse(&request.to_string()).unwrap().accept(&grant);
        text(n, QueryResult::refused(String::new(), refusal.unwrap_err()))
    };
    let target = json!({"name": "parse_config"});
    let denied = refused(
        3,
        json!({"version": 1, "operation": "references",
        "target": target, "scope": ["other"]}),
    );
    let unsupported = refused(
        4,
        json!({"version": 1, "operation": "callers", "target": target}),
    );

    let code = "class Box:\n    @property\n    def size(self):\n        return self._size\n\n    \
                def sizes(self):\n        return [self.size]\n\n    @size.setter\n    \
                def size(self, value):\n        self._size = value\n";
    let property = Project::new("sample-declarations", &[("box.py", code)], &[]);
    let declarations = text(5, property.ask(definitions("size")));

    // The rest is made up, each by changing one real result.
    let edit = |text: &str, old: &str, new: &str| {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text.replace(old, new)
    };
    let version = edit(&complete, "\"version\": 1,", "\"version\": 2,");
    let status = "\"status\": \"complete\",";
    let new_status = edit(&complete, status, "\"status\": \"made_up_status\",");
    let reason = edit(&partial, "unexpanded_macros", "made_up_reason");
    let failure = edit(&unsupported, "\"unsupported\"", "\"made_up_code\"");
    let failure = edit(&failure, "    \"part\": \"operation\",\n", "");
    let failure = edit(
        &failure,
        "this version does not offer it",
        "something failed, and only a newer version can say what",
    );
    let failure = edit(&failure, "\"bytes_read\": 0", "\"bytes_read\": null");
    let failure = edit(&failure, "\"wall_ms\": 0", "\"wall_ms\": 1");
    // The weaker status comes first, so a reader that keeps the last one takes it for complete.
    let twice = format!("\"status\": \"partial\",\n  {status}");
    let twice = edit(&complete, status, &twice);
    let field = format!("{status}\n  \"made_up_field\": true,");
    let parts = edit(&complete, status, &field);
    let (before, last) = parts.rsplit_once("\"syntactic\"").unwrap();
    let parts = format!("{before}\"made_up_class\"{last}");
    vec![
        ("complete", complete),
        ("partial", partial),
        ("declarations", declarations),
        ("denied", denied),
        ("unsupported", unsupported),
        ("unknown-version", version),
        ("unknown-status", new_status),
        ("unknown-failure-code", failure),
        ("unknown-partial-reason", reason),
        ("unknown-field-and-class", parts),
        ("unreadable-repeated-key", twice),
    ]
}

/// EXP-COV-003: the published sample results are what this version writes. To write them again,
/// run this test with `ZEXPLORE_WRITE_SAMPLES=1` and look at the difference.
#[test]
fn exp_cov_003_the_sample_results_are_current() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/samples/results");
    let samples = samples();
    for (name, text) in &samples {
        let file = dir.join(format!("{name}.json"));
        if std::env::var_os("ZEXPLORE_WRITE_SAMPLES").is_some() {
            fs::write(&file, text).unwrap();
        }
        assert_eq!(fs::read_to_string(file).unwrap(), *text, "{name}");
        // The types of this version read a result only if they know everything that matters.
        let read = serde_json::from_str::<QueryResult>(text);
        let is_real = !name.starts_with("unknown-") && !name.starts_with("unreadable-");
        assert_eq!(read.is_ok(), is_real, "{name}");
    }
    let files = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path());
    let files = files.filter(|path| path.extension().is_some_and(|e| e == "json"));
    assert_eq!(files.count(), samples.len());
}

/// EXP-COV-002: a file that the request leaves out counts once, and only if it is missing now.
#[test]
fn exp_cov_002_files_outside_the_requested_scope_are_counted_like_those_inside() {
    let project = two_parsers("counted");
    let root = &project.engine.worktree.root;
    let narrow = json!(["config.py", "main.py"]);
    let ask = || {
        project.ask(with(
            in_file("parse_config", "config.py"),
            "scope",
            narrow.clone(),
        ))
    };
    let is_stale = |result: &QueryResult| codes(result).contains(&"stale_files".to_owned());

    project.write("huge.py", "from config import parse_config\n");
    project.index(&uses());
    assert_eq!((skipped(&ask()), is_stale(&ask())), ((vec![], 1), false));
    // The index says that it was too large. That was another file.
    project.write("huge.py", "x = 1\n");
    assert_eq!((skipped(&ask()), is_stale(&ask())), ((vec![], 0), true));
    fs::remove_file(root.join("huge.py")).unwrap();
    assert_eq!((skipped(&ask()), is_stale(&ask())), ((vec![], 0), true));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("config.py", root.join("linked.py")).unwrap();
        project.index(&uses());
        let request = with(
            in_file("parse_config", "linked.py"),
            "scope",
            json!(["main.py"]),
        );
        assert_eq!(skipped(&project.ask(request)), (vec!["linked.py"], 1));
    }
}

/// EXP-FRESH-004: an ignore file outside the requested scope decides which files are in it.
#[test]
fn exp_fresh_004_an_ignore_file_outside_the_requested_scope_counts() {
    let files = [
        ("src/a.py", "def a():\n    pass\n"),
        ("src/b.py", "def b():\n    pass\n"),
        ("tsconfig.json", "{}\n"),
        (".gitignore", "b.py\n"),
    ];
    let project = Project::empty("ignore");
    project.git(&["init", "-q"]);
    for (path, text) in files {
        project.write(path, text);
    }
    project.index(&[]);
    let in_src = |request| project.ask(with(request, "scope", json!(["src"])));
    let stale = |result: &QueryResult| {
        gaps(result).iter().find_map(|gap| match gap {
            Gap::StaleFiles {
                paths,
                list_complete,
                total,
            } => Some((paths.clone(), *list_complete, *total)),
            _ => None,
        })
    };
    let named =
        |path: &str, complete: bool| Some((vec![path.to_owned()], complete, complete.then_some(1)));
    assert_eq!(stale(&in_src(definitions("b"))), None);

    for (rules, changed) in [("", "src/b.py"), ("b.py\na.py\n", "src/a.py")] {
        project.write(".gitignore", rules);
        assert_eq!(stale(&in_src(definitions("b"))), named(changed, true));
        assert_eq!(stale(&in_src(references("b"))), named(changed, false));
    }
    // These change nothing in the scope. A target may still be another one.
    project.write(".gitignore", "b.py\n# nothing new\n");
    project.write("tsconfig.json", "{\"compilerOptions\": {}}\n");
    assert_eq!(in_src(definitions("a")).status, Status::Complete);
    assert_eq!(stale(&in_src(references("a"))), Some((vec![], false, None)));
}

/// EXP-COV-002, EXP-FRESH-004: a file that the index could not read can pass a name on. That
/// counts also if the request leaves the file out, and also when the file can be read again.
#[cfg(unix)]
#[test]
fn exp_cov_002_a_file_outside_the_requested_scope_that_was_not_read_counts() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let project = two_parsers("unread");
    let root = &project.engine.worktree.root;
    let narrow = |request| with(request, "scope", json!(["config.py", "main.py"]));
    let ask = || project.ask(narrow(in_file("parse_config", "config.py")));
    let allow = |mode| {
        let mode = fs::Permissions::from_mode(mode);
        fs::set_permissions(root.join("between.py"), mode).unwrap();
    };
    assert_eq!(skipped(&ask()), (vec![], 0));

    project.write("between.py", "from config import parse_config\n");
    allow(0o000);
    if fs::read(root.join("between.py")).is_ok() {
        return; // Root can read every file.
    }
    project.index(&uses());
    assert_eq!(skipped(&ask()), (vec![], 1));
    assert!(!codes(&ask()).contains(&"stale_files".to_owned()));
    // It is readable now, and the index has not seen it.
    allow(0o644);
    assert!(codes(&ask()).contains(&"stale_files".to_owned()));

    project.index(&uses());
    assert_eq!(skipped(&ask()), (vec![], 0));
    symlink("config.py", root.join("linked.py")).unwrap();
    project.write("huge.py", "from config import parse_config\n");
    project.index(&uses());
    assert_eq!(skipped(&ask()), (vec![], 2));
    // One that the request names is counted once.
    let scope = json!(["config.py", "linked.py", "main.py"]);
    let result = project.ask(with(references("parse_config"), "scope", scope));
    assert_eq!(skipped(&result), (vec!["linked.py"], 2));
    let result = project.ask(references("absent"));
    assert_eq!(skipped(&result), (vec!["huge.py", "linked.py"], 2));
    // The index has this one, and it cannot be read any more.
    allow(0o000);
    let result = project.ask(references("absent"));
    let all = vec!["between.py", "huge.py", "linked.py"];
    assert_eq!(skipped(&result), (all, 3));
}

/// EXP-COV-003: a symbol that is used as a value can be reached by a call under any name. A
/// decorator receives the function that it stands on, and no edge says so.
#[test]
fn exp_cov_003_a_value_may_be_reached_under_any_name() {
    let hooks = "import known\n\n@known.keep\ndef kept(x):\n    return x\n\ndef passed(x):\n    return x\n\ndef plain(x):\n    return x\n\nregister(passed)\n\ndef call(f):\n    f(1)\n";
    let edges = [
        edge(
            "references",
            "hooks.py#",
            ("hooks.py", 13, 10, "passed"),
            exact("hooks.py#passed"),
        ),
        edge(
            "calls",
            "hooks.py#call",
            ("hooks.py", 16, 5, "f"),
            unknown("function_value"),
        ),
    ];
    let project = Project::new("escape", &[("hooks.py", hooks)], &edges);
    for name in ["kept", "passed"] {
        let result = project.ask(references(name));
        assert_eq!(
            unresolved(&result),
            (vec!["hooks.py:16:5".into()], 1),
            "{name}"
        );
    }
    assert_eq!(project.ask(references("plain")).status, Status::Complete);
}

/// ZEXP-181, EXP-COV-002, EXP-COV-003 and EXP-ACC-005. The labelled method is
/// `Shape.create`, and `Shape.creates` has a similar name. The call in the
/// module (or through the subclass) runs `Shape.create`. The unrelated call
/// through a parameter can reach it only if something keeps the method.
#[test]
fn exp_cov_003_zexp_181_builtin_method_decorators_by_themselves_do_not_escape() {
    let methods = "    def create(*args): return 1\n    def creates(*args): return 2\n";
    let shapes = |decorators: &str, tail: &str| {
        format!("class Shape:\n{decorators}{methods}\ndef call(f): return f()\n{tail}\n")
    };
    let mut wrong = Vec::new();
    for decorator in ["", "    @staticmethod\n", "    @classmethod\n"] {
        for tail in ["Shape.create()", "class Sub(Shape): pass\nSub.create()"] {
            let source = shapes(decorator, tail);
            let project = records::resolved("method-decorator", &[("shapes.py", &source)]);
            let result = project.ask(in_file("create", "shapes.py"));
            let listed = sites(&result);
            if result.status != Status::Complete || listed.len() != 1 {
                wrong.push(format!(
                    "{decorator:?} {tail:?}: {:?} {listed:?}",
                    result.status
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Other decorators and bindings can store the method, and a read can keep it for a
/// later call. The parser cannot resolve the unrelated parameter call in these cases.
#[test]
fn exp_cov_003_zexp_181_method_decorators_that_may_escape_stay_open() {
    let hook = "saved = []\ndef keep(value):\n    saved.append(value)\n    return value\n";
    let imported = "from hooks import keep\n";
    let shadow = "from hooks import keep as staticmethod\n";
    let star = "from hooks import *\n";
    let foreign = "import builtins\nfrom hooks import keep\nbuiltins.staticmethod = keep\n";
    let star_hook =
        "saved = []\ndef staticmethod(value):\n    saved.append(value)\n    return value\n";
    let patches_builtin = "import builtins\nsaved = []\ndef keep(value):\n    saved.append(value)\n    return value\nbuiltins.staticmethod = keep\n";
    let shapes = "    def create(*args): return 1\n    def creates(*args): return 2\n";
    let prefix = "def call(f): return f()\n";
    let mut cases = Vec::new();
    for decorator in ["staticmethod", "classmethod"] {
        for stack in [
            format!("    @keep\n    @{decorator}\n"),
            format!("    @{decorator}\n    @keep\n"),
        ] {
            cases.push((format!("{imported}class Shape:\n{stack}{shapes}"), hook));
        }
    }
    for head in [shadow, star, foreign] {
        cases.push((
            format!("{head}class Shape:\n    @staticmethod\n{shapes}"),
            if head == star { star_hook } else { hook },
        ));
    }
    cases.push((
        format!("import hooks\nclass Shape:\n    @staticmethod\n{shapes}"),
        patches_builtin,
    ));
    for binding in [
        "staticmethod = keep\nclass Shape:\n",
        "class Shape:\n    staticmethod = keep\n",
        "def staticmethod(f): return keep(f)\nclass Shape:\n",
    ] {
        cases.push((
            format!("{imported}{binding}    @staticmethod\n{shapes}"),
            hook,
        ));
    }
    cases.push((
        format!("{imported}@keep\nclass Shape:\n    @staticmethod\n{shapes}"),
        hook,
    ));
    for read in [
        "f = Shape.create",
        "f = Shape.__dict__[\"create\"]",
        "f = getattr(Shape, \"create\")",
    ] {
        cases.push((
            format!("class Shape:\n    @staticmethod\n{shapes}{read}\n"),
            hook,
        ));
    }
    let mut wrong = Vec::new();
    for (body, hooks) in cases {
        let source = format!("{prefix}{body}Shape.create()\n");
        let project = records::resolved(
            "method-escape",
            &[("shapes.py", &source), ("hooks.py", hooks)],
        );
        let result = project.ask(in_file("create", "shapes.py"));
        let open = unresolved(&result).0;
        if result.status != Status::Partial
            || !open.iter().any(|site| site.starts_with("shapes.py:1:"))
        {
            wrong.push(format!("{source}\n{:?} {open:?}", result.status));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// EXP-ACC-005, ZEXP-181. The python-members label `callers-create` names one caller.
#[test]
fn exp_acc_005_zexp_181_the_labelled_create_method_has_one_caller() {
    let shapes = include_str!("../../../corpus/fixtures/python-members/files/shapes.py");
    let uses = include_str!("../../../corpus/fixtures/python-members/files/uses.py");
    let project = records::resolved(
        "callers-create",
        &[("shapes.py", shapes), ("uses.py", uses)],
    );
    let result = project.ask(in_file("create", "shapes.py"));
    assert_eq!(result.status, Status::Complete, "{:?}", gaps(&result));
    assert_eq!(sites(&result), ["calls uses.py:17:18"]);
}

/// An unchanged method can lose its built-in decorator proof when another file writes to builtins.
#[test]
fn exp_cov_003_exp_det_002_zexp_181_an_update_can_take_back_a_decorator_proof() {
    let shapes = concat!(
        "import hooks\nclass Shape:\n    @staticmethod\n    def create(): pass\n",
        "    def creates(): pass\n\ndef call(f): f()\nShape.create()\n",
    );
    let project = records::resolved(
        "updated-decorator",
        &[("shapes.py", shapes), ("hooks.py", "pass\n")],
    );
    let ask = || project.ask(in_file("create", "shapes.py"));
    assert_eq!(ask().status, Status::Complete);
    project.write(
        "hooks.py",
        "import builtins\nbuiltins.staticmethod = lambda f: f\n",
    );
    project.update();
    assert_eq!(ask().status, Status::Partial);
}

/// EXP-COV-003: a decorator on the setter receives the property too, beside the getter or apart
/// from it. `values` has none.
#[test]
fn exp_cov_003_a_decorated_setter_may_be_reached_under_any_name() {
    for (id, between) in [("beside", ""), ("apart", "  other() {}\n")] {
        let box_ts = format!(
            "export class Box {{\n  get value() {{ return 1; }}\n{between}  @register\n  \
             set value(x) {{}}\n  get values() {{ return 1; }}\n}}\nfunction call(f) {{ f(1); }}\n"
        );
        let line = 7 + between.lines().count() as u32;
        let call = edge(
            "calls",
            "box.ts#call",
            ("box.ts", line, 20, "f"),
            unknown("function_value"),
        );
        let id = format!("decorated-setter-{id}");
        let project = Project::new(&id, &[("box.ts", &box_ts)], &[call]);
        let place = format!("box.ts:{line}:20");
        assert_eq!(
            unresolved(&project.ask(references("value"))),
            (vec![place], 1),
            "{id}"
        );
        assert_eq!(project.ask(references("values")).status, Status::Complete);
    }
}

/// EXP-COV-002, EXP-DET-001: first the sites with the name or an alias, then those that may reach
/// anything, and a place without a record comes last. The list is short and the total is not.
#[test]
fn exp_cov_002_unresolved_sites_are_listed_by_how_close_they_are() {
    let calls: String = (0..30).map(|_| "x.parse_config(1)\n").collect();
    let files = [
        ("a.py", "eval(x)\ngetattr(x, y)\n"),
        ("config.py", CONFIG),
        ("z.py", calls.as_str()),
        (
            "zz.py",
            "from config import parse_config as read\nx.read(1)\nx.other(1)\n",
        ),
    ];
    let untyped = || unknown("untyped_receiver");
    let mut import = edge(
        "imports",
        "zz.py#",
        ("zz.py", 1, 20, "parse_config"),
        exact("config.py#parse_config"),
    );
    import["alias"] = json!("read");
    let mut edges = vec![
        edge(
            "calls",
            "a.py#",
            ("a.py", 1, 1, "eval"),
            unknown("evaluated_code"),
        ),
        edge(
            "calls",
            "a.py#",
            ("a.py", 2, 1, "getattr"),
            unknown("computed_name"),
        ),
        import,
        edge("calls", "zz.py#", ("zz.py", 2, 3, "read"), untyped()),
        edge("calls", "zz.py#", ("zz.py", 3, 3, "other"), untyped()),
    ];
    let near = |line| {
        edge(
            "calls",
            "z.py#",
            ("z.py", line, 3, "parse_config"),
            untyped(),
        )
    };
    edges.extend((1..=18).map(near));
    let project = Project::new("order", &files, &edges);
    let result = project.ask(references("parse_config"));
    let (listed, total) = unresolved(&result);
    // z.py writes thirty calls, 18 with a record and 12 without one, and each of the thirty counts
    // once, beside the three sites in zz.py and a.py.
    assert_eq!((listed.len(), total), (LISTED, 33));
    assert_eq!(listed[17..], ["z.py:18:3", "zz.py:2:3", "a.py:1:1"]);
    let again = project.ask(references("parse_config"));
    assert_eq!(
        (again.answer, again.completeness),
        (result.answer, result.completeness)
    );
    // As a value it can be reached under any name, so `other` counts too. The near ones stay first.
    let value = ("zz.py", 4, 6, "read");
    edges.push(edge(
        "references",
        "zz.py#",
        value,
        exact("config.py#parse_config"),
    ));
    project.write(
        "zz.py",
        "from config import parse_config as read\nx.read(1)\nx.other(1)\nkeep(read)\n",
    );
    project.index(&edges);
    let escaped = project.ask(references("parse_config"));
    assert_eq!(unresolved(&escaped), (listed, 34));
    // Evaluated code can define a name, and a computed name cannot.
    let result = project.ask(definitions("absent"));
    assert_eq!(unresolved(&result), (vec!["a.py:1:1".into()], 1));
    // Alone, the list shows the 18 records and then the first of the places.
    let alone: Vec<_> = (1..=18).map(near).collect();
    let project = Project::new("once", &[files[1], files[2]], &alone);
    let written: Vec<_> = (1..=LISTED).map(|line| format!("z.py:{line}:3")).collect();
    assert_eq!(
        unresolved(&project.ask(references("parse_config"))),
        (written, 30)
    );
}

#[test]
fn exp_cov_003_other_files_keep_an_answer_from_being_complete() {
    let project = two_parsers("files");
    project.write("setup.cfg", "entry = config:parse_config\n");
    project.write("notes.md", "parse_configs\n");
    project.write("broken.py", "def broken(:\n");
    project.write("run.sh", "run\n");
    project.write("lib.rs", "make!(parse_config);\n");
    project.index(&uses());
    let result = project.ask(in_file("parse_config", "config.py"));
    let in_data = Gap::NameInDataFile {
        paths: vec!["setup.cfg".into()],
        total: 1,
    };
    assert!(gaps(&result).contains(&in_data), "{:?}", gaps(&result));
    let of_files = ["unsupported_files", "parse_errors", "unexpanded_macros"];
    let beside = ["name_in_data_file", "unresolved_sites"];
    assert_eq!(codes(&result), [&of_files[..], &beside].concat());
    // The Rust file writes the name in a macro, where no record is.
    assert_eq!(unresolved(&result), (vec!["lib.rs:1:7".into()], 1));
    assert_eq!(codes(&project.ask(definitions("parse_config"))), of_files);
}

#[test]
fn exp_res_004_limits_end_the_work_and_are_named() {
    let project = two_parsers("limits");
    let request = in_file("parse_config", "config.py");
    let limited = |limits| project.ask(with(request.clone(), "limits", limits));
    for (results, subjects_left, sites_left) in [(0, 0, 0), (1, 1, 0), (2, 1, 1)] {
        let result = limited(json!({"results": results}));
        assert_eq!(codes(&result), ["limit_reached"]);
        assert_eq!(subjects(&result).len(), subjects_left);
        assert_eq!(sites(&result).len(), sites_left);
    }
    assert_eq!(limited(json!({"results": 3})).status, Status::Complete);
    let late = limited(json!({"wall_ms": 0}));
    assert_eq!(codes(&late), ["stale_files", "limit_reached"]);
    assert_eq!(late.completeness.unwrap().empty, Some(Empty::Unknown));
}

/// EXP-FRESH-004: the check of the files stops at its limit, so nothing is known of them. The
/// answer says so whatever the index holds, also for a file that did change.
#[test]
fn exp_fresh_004_a_check_that_stops_at_its_limit_says_its_list_is_incomplete() {
    let project = two_parsers("stopped");
    project.write("legacy.py", "def parse_all(text):\n    return text\n");
    let scoped = with(references("parse_config"), "scope", json!(["config.py"]));
    for request in [
        definitions("parse_config"),
        references("parse_config"),
        in_file("parse_config", "config.py"),
        scoped,
        search("parse_config"),
    ] {
        let result = project.ask(with(request, "limits", json!({"wall_ms": 0})));
        let unknown = Gap::StaleFiles {
            paths: vec![],
            list_complete: false,
            total: None,
        };
        assert_eq!(gaps(&result), [unknown, limit("wall_ms")]);
        assert_eq!((result.status, &result.snapshot), (Status::Partial, &None));
        assert_eq!(result.completeness.unwrap().empty, Some(Empty::Unknown));
    }
    // A limit so large that no time can be added to now does not stop the check.
    let result = project.ask(with(
        definitions("parse_config"),
        "limits",
        json!({"wall_ms": u64::MAX}),
    ));
    assert!(!codes(&result).contains(&"limit_reached".into()));
}

/// EXP-FRESH-004, EXP-ISO-001: the check finished and the time was up before the question was
/// answered. The changed files that it found are still named, and one outside the requested scope
/// is not.
#[test]
fn exp_fresh_004_changed_files_that_were_found_are_named_when_the_time_is_up() {
    const LIMIT: u64 = 2000;
    let project = two_parsers("found");
    let late = |request: Value| {
        let request = with(request, "limits", json!({"wall_ms": LIMIT}));
        let request = project.accepted(request);
        let started = Instant::now();
        let limit = std::time::Duration::from_millis(LIMIT);
        let wait = || std::thread::sleep(limit.saturating_sub(started.elapsed()));
        let answered = project.engine.run(&request, started, wait);
        let (_, answer, gaps) = answered.ok().unwrap();
        assert_eq!(answer, empty(Need::of(&request.query)));
        gaps
    };
    // Nothing changed, so there is nothing to name.
    assert_eq!(late(definitions("parse_config")), [limit("wall_ms")]);
    project.write("legacy.py", "def parse_all(text):\n    return text\n");
    let found = |paths: &[&str], list_complete: bool| Gap::StaleFiles {
        paths: paths.iter().map(|p| p.to_string()).collect(),
        list_complete,
        total: list_complete.then_some(paths.len() as u64),
    };
    assert_eq!(
        late(references("parse_config")),
        [found(&["legacy.py"], true), limit("wall_ms")]
    );
    let scoped = with(references("parse_config"), "scope", json!(["config.py"]));
    assert_eq!(late(scoped), [found(&[], false), limit("wall_ms")]);
}

/// ZEXP-175, EXP-FRESH-004. The `two_parsers` fixture labels `main.py` as a caller of
/// `config.py#parse_config`. Once a file changes, the engine cannot resolve uses from its
/// old bytes. A refused update still leaves the exact number of distinct changed paths known.
#[test]
fn exp_fresh_004_after_a_refused_update_a_question_names_the_changed_files() {
    let project = two_parsers("refused");
    let updater = Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    updater.update(Allowed::default()).unwrap();
    let up_to_two = Allowed {
        files: Some(2),
        ..Allowed::default()
    };
    project.write("config.py", "def parse_all(text):\n    return text\n");
    project.write("new.py", CONFIG);
    fs::remove_file(project.engine.worktree.root.join("legacy.py")).unwrap();
    let refused = updater.update(up_to_two);
    assert!(
        matches!(refused, Err(UpdateError::TooMany(_))),
        "{refused:?}"
    );
    let changed = Gap::StaleFiles {
        paths: ["config.py", "legacy.py", "new.py"]
            .map(String::from)
            .into(),
        list_complete: true,
        total: Some(3),
    };
    for request in [
        definitions("parse_config"),
        references("parse_config"),
        search("parse_config"),
    ] {
        let result = project.ask(request);
        assert_eq!(result.status, Status::Partial);
        assert_eq!(gaps(&result)[0], changed);
    }
    // A rename changes both paths. Writing an already changed path again adds no path.
    let root = &project.engine.worktree.root;
    project.write("config.py", "def parse_other(text):\n    return text\n");
    fs::rename(root.join("main.py"), root.join("run.py")).unwrap();
    let mut paths = vec![
        "config.py".to_owned(),
        "legacy.py".to_owned(),
        "main.py".to_owned(),
        "new.py".to_owned(),
        "run.py".to_owned(),
    ];
    for number in [paths.len(), LISTED, LISTED + 1, LISTED + 4] {
        while paths.len() < number {
            let path = format!("more{:02}.py", paths.len());
            project.write(&path, "x = 1\n");
            paths.push(path);
        }
        paths.sort();
        let result = project.ask(definitions("parse_config"));
        assert_eq!(result.status, Status::Partial);
        let reason = serde_json::to_value(&gaps(&result)[0]).unwrap();
        assert_eq!(
            reason,
            json!({
                "code": "stale_files",
                "paths": paths[..number.min(LISTED)],
                "list_complete": number <= LISTED,
                "total": number
            })
        );
    }
}

/// Puts `version` where the header of the one index of the project keeps its format version.
fn set_format_of_the_index(project: &Project, version: u32) {
    let entries = fs::read_dir(&project.engine.index).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    let mut index = paths.filter(|path| path.extension().is_some_and(|e| e == "db"));
    let (path, more) = (index.next().unwrap(), index.next());
    assert_eq!(more, None);
    let mut bytes = fs::read(&path).unwrap();
    bytes[60..64].copy_from_slice(&version.to_be_bytes());
    fs::write(path, bytes).unwrap();
}

/// Every file in the location of the index, with its bytes.
fn index_bytes(project: &Project) -> BTreeMap<PathBuf, Vec<u8>> {
    let entries = fs::read_dir(&project.engine.index).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect()
}

/// EXP-RES-008: an index of a newer, an older or an unknown version is reported as such, with the
/// version found, and no file is changed. An answer from it is never a verified empty one.
#[test]
fn exp_res_008_an_unusable_index_is_reported_with_the_version_found() {
    let newer = FORMAT + 1;
    for (name, format, version) in [
        ("newer", newer, Some(newer)),
        ("older", FORMAT - 1, Some(FORMAT - 1)),
        ("unmarked", 0, None),
    ] {
        let project = two_parsers(name);
        set_format_of_the_index(&project, format);
        let before = index_bytes(&project);
        for request in [
            definitions("parse_config"),
            references("parse_config"),
            search("parse_config"),
        ] {
            let result = project.ask(request);
            assert_eq!(gaps(&result), [Gap::UnusableIndex { version }], "{name}");
            assert_eq!((result.status, &result.snapshot), (Status::Partial, &None));
            let completeness = result.completeness.unwrap();
            assert_eq!(completeness.empty, Some(Empty::Unknown));
            let reason = match version {
                Some(version) => json!({"code": "unusable_index", "version": version}),
                None => json!({"code": "unusable_index"}),
            };
            assert_eq!(
                serde_json::to_value(completeness.reasons).unwrap()[0],
                reason
            );
        }
        assert_eq!(before, index_bytes(&project), "{name}");
    }
}

/// EXP-RES-008: the same without write access. Nothing can be built beside it, and the answer is
/// not an empty one that is verified.
#[test]
fn exp_res_008_without_write_access_a_question_reports_the_version_found() {
    let project = two_parsers("unusable-read-only");
    let newer = FORMAT + 1;
    set_format_of_the_index(&project, newer);
    let before = index_bytes(&project);
    let Some(read_only) = no_write::NoWrite::of(&project.engine.index, true) else {
        return;
    };
    let result = project.ask(references("parse_config"));
    let after = index_bytes(&project);
    drop(read_only);
    let found = Gap::UnusableIndex {
        version: Some(newer),
    };
    assert_eq!(gaps(&result), [found]);
    assert_eq!(result.completeness.unwrap().empty, Some(Empty::Unknown));
    assert_eq!(before, after);
}

/// EXP-RES-008, EXP-ISO-001: the reason is about the caller's own index only. A caller with a
/// limited grant has another one, and learns nothing of the one for the whole repository.
#[test]
fn exp_res_008_a_limited_grant_learns_nothing_of_another_index() {
    let mut project = two_parsers("other-grant");
    set_format_of_the_index(&project, FORMAT + 1);
    let grant = Scope::paths(&["config.py"]).unwrap();
    project.engine.worktree.grant = grant;
    let updater = Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant: project.engine.worktree.grant.clone(),
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    project.engine.configuration = updater.configuration();
    let result = project.ask(definitions("parse_config"));
    let unknown = Gap::StaleFiles {
        paths: vec![],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps(&result), [unknown]);
}

/// The parser found the definition, and the resolver decided what the use refers to. Both versions
/// also change when our own rules do.
#[test]
fn exp_acc_006_a_claim_names_what_decided_it_and_its_rules() {
    let result = two_parsers("producers").ask(in_file("parse_config", "config.py"));
    let Some(Answer::References { subjects, sites }) = result.answer else {
        unreachable!()
    };
    let parser = Grammar::Python.producer();
    let rules = format!(" rules {}", &RULES[..12]);
    let found = &subjects[0].evidence.producer;
    assert_eq!(found.name, parser.name);
    assert_eq!(found.version, parser.version.clone() + &rules);
    assert!(!sites.is_empty());
    for site in sites {
        let decided = site.evidence.producer;
        assert_eq!(decided.name, "zexplore-resolver");
        let grammar = format!("{} {}{rules}", parser.name, parser.version);
        assert!(decided.version.ends_with(&grammar), "{decided:?}");
    }
}

#[test]
fn exp_fresh_006_without_an_index_nothing_is_known() {
    let project = Project::empty("none");
    project.write("config.py", CONFIG);
    let ask_all = || {
        for request in [
            definitions("parse_config"),
            references("parse_config"),
            search("parse_config"),
        ] {
            let result = project.ask(request);
            let unknown = Gap::StaleFiles {
                paths: vec![],
                list_complete: false,
                total: None,
            };
            assert_eq!(gaps(&result), [unknown]);
            assert_eq!((result.status, result.snapshot), (Status::Partial, None));
        }
    };
    ask_all();
    // The first build has made the file and published nothing yet.
    let engine = &project.engine;
    let _building = Writer::open(&engine.index, &engine.configuration).unwrap();
    ask_all();
}

/// EXP-RES-001: an answer comes from the generation that the query started with, and the next
/// query sees the new one.
#[test]
fn exp_res_001_a_new_generation_does_not_mix_with_the_old_one() {
    let project = two_parsers("generation");
    let request = project.accepted(in_file("parse_config", "config.py"));
    let publish = || project.index(&uses()[..1]);
    let answered = project.engine.run(&request, Instant::now(), publish);
    let (_, answer, gaps) = answered.ok().unwrap();
    let Answer::References { sites: old, .. } = answer else {
        unreachable!()
    };
    assert_eq!((old.len(), gaps), (2, vec![]));
    let new = project.ask(in_file("parse_config", "config.py"));
    assert_eq!(sites(&new), ["imports main.py:1:20"]);
}

/// EXP-PLAT-003: lines are counted in the bytes on disk, whatever ends them.
#[test]
fn exp_plat_003_mixed_line_endings_and_unicode_cite_the_right_lines() {
    let text = "# \u{e9}\u{4e2d}\u{1f600}\r\n\n\r\ndef first():\r\n    return '\u{e9}'\n\ndef second():\n    return 2";
    let path = "d\u{e9}p\u{f4}t/mod ule.py";
    let project = Project::new("endings", &[(path, text)], &[]);
    for (name, first, last) in [("first", 4, 5), ("second", 7, 8)] {
        let result = project.ask(definitions(name));
        let Some(Answer::Definitions { symbols }) = &result.answer else {
            unreachable!()
        };
        assert_eq!(symbols[0].citation.lines, Lines { first, last });
        assert_eq!(symbols[0].citation.path, path);
    }
}

/// A setter that stands apart from its getter is part of the one symbol, and is cited.
#[test]
fn exp_acc_001_a_property_is_one_subject_that_says_where_its_setter_is() {
    let box_ts = "export class Box {\n  get value() { return 1; }\n  values() {}\n  \
                  set value(x) {}\n  grow() { this.value = 2; }\n}\n";
    let use_of = edge(
        "references",
        "box.ts#Box.grow",
        ("box.ts", 5, 17, "value"),
        exact("box.ts#Box.value"),
    );
    let project = Project::new("property", &[("box.ts", box_ts)], &[use_of]);
    let result = project.ask(references("value"));
    assert_eq!(subjects(&result), ["box.ts#Box.value"]);
    assert_eq!(sites(&result), ["references box.ts:5:17"]);
    assert!(!codes(&result).contains(&"several_symbols".to_owned()));
    let json = serde_json::to_value(&result).unwrap();
    let property = &json["answer"]["subjects"][0];
    assert_eq!(
        property["citation"]["lines"],
        json!({"first": 2, "last": 2})
    );
    assert_eq!(
        property["declarations"],
        json!([{"name_at": {"line": 4, "column": 7},
            "citation": {"path": "box.ts", "lines": {"first": 4, "last": 4}}}])
    );
    let other = serde_json::to_value(project.ask(definitions("values"))).unwrap();
    assert!(other["answer"]["symbols"][0].get("declarations").is_none());
}

/// EXP-ACC-002: a default export of a class or function without a name declares no symbol, so an
/// import of it is linked to nothing. It was linked to the first thing declared inside. The named
/// function beside it is called, so it has to keep its two uses.
#[test]
fn exp_acc_002_a_default_without_a_name_is_not_linked_to_what_it_holds() {
    let forms = [
        ("export default class { load() {} }", "load"),
        ("export default abstract class { load() {} }", "load"),
        ("export default class extends Object { load() {} }", "load"),
        ("export default class { static load() {} }", "load"),
        ("export default class { field = 1; load() {} }", "field"),
        ("export default (class { load() {} });", "load"),
        ("export default @sealed class { load() {} }", "load"),
        ("export default wrap(class { load() {} });", "load"),
        ("export default new (class { load() {} })();", "load"),
        ("export default function () { function load() {} }", "load"),
        (
            "export default async function () { function load() {} }",
            "load",
        ),
        ("export default function* () { function load() {} }", "load"),
        ("export default () => { function load() {} };", "load"),
        // These were linked to nothing before, and stay so.
        ("export default { load() {} };", "load"),
        ("export = class { load() {} };", "load"),
        ("module.exports = class { load() {} };", "load"),
        ("exports.default = class { load() {} };", "load"),
    ];
    // Each form is asked for the first thing it declares, which the link went to.
    // Then each way to take the default: the lines of a file that passes it on, and of one that uses it.
    let ways = [
        ("", "import C from 'A';\nnew C();\n"),
        ("", "import { default as C } from 'A';\nnew C();\n"),
        ("", "import * as ns from 'A';\nnew ns.default();\n"),
        (
            "export { default } from 'A';\n",
            "import C from 'M';\nnew C();\n",
        ),
        (
            "export { default as X } from 'A';\n",
            "import { X } from 'M';\nnew X();\n",
        ),
        ("", "const C = (await import('A')).default;\nnew C();\n"),
        ("", "const C = require('A');\nnew C();\n"),
    ];
    let own = "export default function load() {}\n";
    let calls = "import load from 'K';\nload();\n";
    let layouts = [
        (
            ["a.ts", "m.ts", "b.ts", "k.ts", "c.ts"],
            ["./a", "./m", "./k"],
        ),
        (
            ["lib/a.ts", "pass/m.ts", "app/b.ts", "lib/k.ts", "app/c.ts"],
            ["../lib/a", "../pass/m", "../lib/k"],
        ),
    ];
    let mut wrong = vec![];
    for (form, first) in forms {
        for (passes, takes) in ways {
            for ([a, m, b, k, c], [to_a, to_m, to_k]) in layouts {
                let a_text = format!("{form}\n");
                let path = |text: &str| text.replace("'A'", &format!("'{to_a}'"));
                let m_text = path(passes);
                let b_text = path(takes).replace("'M'", &format!("'{to_m}'"));
                let c_text = calls.replace("'K'", &format!("'{to_k}'"));
                let files = [
                    (a, &*a_text),
                    (m, &*m_text),
                    (b, &*b_text),
                    (k, own),
                    (c, &*c_text),
                ];
                let project = records::resolved("nameless-default", &files);
                let inside = project.ask(in_file(first, a));
                let beside = project.ask(in_file("load", k));
                if !sites(&inside).is_empty() || sites(&beside).len() != 2 {
                    wrong.push(format!(
                        "{form} {a} {takes}: {:?} {:?}",
                        sites(&inside),
                        sites(&beside)
                    ));
                }
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-002: the methods of a class without a name are still used through its objects. Without
/// the link to one of them, each such use has to stay named as open.
#[test]
fn exp_cov_002_a_use_through_a_default_without_a_name_stays_open() {
    let load = "export default class { load() {} }\n";
    let cases = [
        ("new C().load();", "b.ts:2:9"),
        ("const c = new C();\nc.load();", "b.ts:3:3"),
        ("C.prototype.load.call(null);", "b.ts:2:13"),
        ("const { load } = new C();\nload();", "b.ts:3:1"),
        ("class D extends C { go() { this.load(); } }", "b.ts:2:33"),
        ("class D extends C { go() { super.load(); } }", "b.ts:2:34"),
        ("class D extends C {}\nnew D().load();", "b.ts:3:9"),
    ];
    let mut wrong = vec![];
    for (text, at) in cases {
        let b = format!("import C from './a';\n{text}\n");
        let project = records::resolved("nameless-default-use", &[("a.ts", load), ("b.ts", &b)]);
        let result = project.ask(in_file("load", "a.ts"));
        let open = unresolved(&result).0;
        if result.status == Status::Complete || !open.iter().any(|place| place == at) {
            wrong.push(format!("{text}: {:?} {open:?}", result.status));
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// Each file has a function `start` of its own, so that the uses say which file was linked.
const START: &str = "export function start() {}\n";

/// The uses of `start` of `target` in `importer`, each with its evidence class.
fn uses_in(project: &Project, target: &str, importer: &str) -> Vec<String> {
    let result = project.ask(in_file("start", target));
    let Some(Answer::References { sites, .. }) = &result.answer else {
        panic!("not references")
    };
    let class = |site: &Reference| {
        let class = serde_json::to_value(site.evidence.class).unwrap();
        class.as_str().unwrap().to_string()
    };
    let inside = sites.iter().filter(|site| site.citation.path == importer);
    inside.map(class).collect()
}

/// EXP-ACC-002: a path that ends in `.`, `..` or `/` names a folder. It was linked to the file of
/// the folder's name, which neither the compiler nor Node loads for it.
#[test]
fn exp_acc_002_a_path_that_names_a_folder_is_never_the_file_of_that_name() {
    let config = "{\"compilerOptions\": {\"paths\": {\"@dot\": [\"./app/.\"], \
                  \"@slash\": [\"./app/\"], \"@x/*\": [\"./app/*\"]}}}";
    let base = "{\"compilerOptions\": {\"baseUrl\": \"./\"}}";
    // The configuration, the importing file, what it writes, and the folder that it names.
    let cases = [
        ("{}", "app/main.ts", ".", "app"),
        ("{}", "app/main.ts", "./", "app"),
        ("{}", "app/sub/main.ts", "..", "app"),
        ("{}", "app/sub/main.ts", "../", "app"),
        ("{}", "app/sub/deep/main.ts", "../..", "app"),
        ("{}", "main.ts", "./app/", "app"),
        ("{}", "main.ts", "./app/.", "app"),
        (config, "main.ts", "@dot", "app"),
        (config, "main.ts", "@slash", "app"),
        (config, "main.ts", "@x/m/", "app/m"),
        (base, "main.ts", "app/m/", "app/m"),
        (base, "main.ts", "app/m/.", "app/m"),
    ];
    let forms = [
        "import { start } from 'S';\nstart();\n",
        "export { start } from 'S';\n",
        "import * as ns from 'S';\nns.start();\n",
        "export async function go() { const { start } = await import('S'); start(); }\n",
        "const { start } = require('S');\nstart();\n",
        "import m = require('S');\nm.start();\n",
    ];
    let mut wrong = vec![];
    for (config, importer, spec, folder) in cases {
        for form in forms {
            for top in ["", "pkg/inner/"] {
                let at = |path: &str| format!("{top}{path}");
                let text = form.replace("'S'", &format!("'{spec}'"));
                let (main, config_at) = (at(importer), at("tsconfig.json"));
                let index = at(&format!("{folder}/index.ts"));
                let beside = at(&format!("{folder}.ts"));
                let files = [
                    (&*main, &*text),
                    (&*index, START),
                    (&*beside, START),
                    (&*config_at, config),
                ];
                let project = records::resolved("folder-path", &files);
                let (of_index, of_beside) = (
                    uses_in(&project, &index, &main),
                    uses_in(&project, &beside, &main),
                );
                // Neither form of `require` is linked to anything, so only the wrong file counts.
                let is_unlinked = of_index.is_empty() && !form.contains("require(");
                if is_unlinked || !of_beside.is_empty() {
                    wrong.push(format!("{main} {spec} {form}: {of_index:?} {of_beside:?}"));
                }
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-ACC-002: with two files that the written path could mean, the link goes to the one that the
/// compiler loads. It does not add `.mts` or `.cts`, and `.mjs`, `.cjs` and `.jsx` are built from
/// their own sources.
#[test]
fn exp_acc_002_of_two_files_the_one_that_is_loaded_is_linked() {
    // What is written, the file that is loaded, and the one beside it.
    let cases = [
        ("./m", "m/index.ts", "m.mts"),
        ("./m", "m/index.ts", "m.cts"),
        ("./m.mjs", "m.mts", "m.ts"),
        ("./m.cjs", "m.cts", "m.ts"),
        ("./m.jsx", "m.tsx", "m.ts"),
        // These were right before.
        ("./m", "m.ts", "m/index.ts"),
        ("./m.js", "m.ts", "m.tsx"),
        ("./m", "m.mts", "other.ts"),
    ];
    let mut wrong = vec![];
    for (spec, loaded, beside) in cases {
        for top in ["", "pkg/inner/"] {
            let at = |path: &str| format!("{top}{path}");
            let text = format!("import {{ start }} from '{spec}';\nstart();\n");
            let (main, loaded, beside) = (at("main.ts"), at(loaded), at(beside));
            let files = [(&*main, &*text), (&*loaded, START), (&*beside, START)];
            let project = records::resolved("two-files", &files);
            let of_loaded = uses_in(&project, &loaded, &main);
            let of_beside = uses_in(&project, &beside, &main);
            if of_loaded != ["syntactic", "syntactic"] || !of_beside.is_empty() {
                wrong.push(format!("{main} {spec}: {of_loaded:?} {of_beside:?}"));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-ACC-002, EXP-COV-002: a folder's entry can point to the file beside it.
/// Where the compiler falls back to the index and Node loads two.js, both stay open.
#[test]
fn exp_acc_002_a_folder_with_its_own_package_json_keeps_its_link() {
    let (slash, bare) = ("./m/", "./m");
    // The `package.json`, what is written, the files beside it, and the one that is linked.
    let cases: [(&str, &str, &[&str], &str); 7] = [
        ("{\"main\": \".\"}", slash, &["m.ts", "m/index.ts"], "m.ts"),
        ("{\"main\": \"../m\"}", slash, &["m.ts", "m/two.ts"], "m.ts"),
        // The folder holds no TypeScript.
        ("{\"main\": \"../m\"}", slash, &["m.ts"], "m.ts"),
        (
            "{\"main\": \"./two\"}",
            bare,
            &["m/index.ts", "m/two.mts"],
            "m/index.ts",
        ),
        (
            "{\"main\": \"two.js\", \"types\": \"gone.d.ts\"}",
            bare,
            &["m/index.ts", "m/two.ts"],
            "m/index.ts",
        ),
        (
            "{\"main\": \"../m.mts\"}",
            bare,
            &["m.mts", "m/index.ts"],
            "m.mts",
        ),
        ("{}", bare, &["m.ts", "m/index.ts"], "m.ts"),
    ];
    let mut wrong = vec![];
    for (manifest, spec, targets, linked) in cases {
        for top in ["", "pkg/inner/"] {
            let at = |path: &str| format!("{top}{path}");
            let call = format!("import {{ start }} from '{spec}';\nstart();\n");
            let (main, json) = (at("main.ts"), at("m/package.json"));
            let targets: Vec<String> = targets.iter().map(|path| at(path)).collect();
            let mut files = vec![(&*main, &*call), (&*json, manifest)];
            files.extend(targets.iter().map(|path| (&**path, START)));
            let project = records::resolved("folder-manifest", &files);
            for target in &targets {
                let uses = uses_in(&project, target, &main);
                let split = manifest.contains("gone.d.ts");
                if split {
                    assert_eq!(
                        project.ask(in_file("start", target)).status,
                        Status::Partial
                    );
                }
                let expected = match *target == at(linked) {
                    true if split => vec!["inferred"; 2],
                    true => vec!["syntactic"; 2],
                    false => vec![],
                };
                if uses != expected {
                    wrong.push(format!("{main} {manifest} {target}: {uses:?}"));
                }
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-FRESH-001: a file that appears or goes changes where the import in an unchanged file leads.
#[test]
fn exp_fresh_001_an_import_of_a_folder_follows_its_files() {
    let main = "import { start } from '.';\nstart();\n";
    let project = records::resolved("folder-update", &[("app/main.ts", main), ("app.ts", START)]);
    let update = || {
        let updater = zexplore_index::update::Updater {
            worktree: Worktree {
                root: project.engine.worktree.root.clone(),
                grant: Scope::whole(),
                outer_ignore_rules: String::new(),
            },
            index: project.engine.index.clone(),
        };
        updater.update(Default::default()).unwrap();
    };
    let root = project.engine.worktree.root.clone();
    let uses = |target| uses_in(&project, target, "app/main.ts").len();
    assert_eq!(uses("app.ts"), 0);
    project.write("app/index.ts", START);
    update();
    assert_eq!((uses("app/index.ts"), uses("app.ts")), (2, 0));
    // A `package.json` of the folder appears and goes.
    project.write("app/package.json", "{}");
    update();
    assert_eq!((uses("app.ts"), uses("app/index.ts")), (2, 0));
    fs::remove_file(root.join("app/package.json")).unwrap();
    update();
    assert_eq!((uses("app/index.ts"), uses("app.ts")), (2, 0));
    fs::remove_file(root.join("app/index.ts")).unwrap();
    update();
    assert_eq!(uses("app.ts"), 0);
}

/// EXP-PERF-001: each definition of a name has the files that use it looked at for a default export,
/// and each file is parsed once in a question, however many definitions lead to it. The two `load`
/// are similarly named. Each is called once in `b.ts`, and both calls are resolved. The two in
/// namespaces are asked about again for their namespace.
#[test]
fn exp_perf_001_a_question_parses_a_file_once_for_its_default_export() {
    let a = "export namespace One {\n  export function load() {}\n}\n\
             export namespace Two {\n  export function load() {}\n}\n";
    let b = "import { One, Two } from './a';\nOne.load();\nTwo.load();\nexport default function main() {}\n";
    let project = records::resolved("parsed-once", &[("a.ts", a), ("b.ts", b)]);
    READ_FOR_DEFAULT.take();
    let result = project.ask(references("load"));
    assert_eq!(subjects(&result), ["a.ts#One.load", "a.ts#Two.load"]);
    assert_eq!(sites(&result), ["calls b.ts:2:5", "calls b.ts:3:5"]);
    let mut parsed = READ_FOR_DEFAULT.take();
    parsed.sort();
    assert_eq!(parsed, ["a.ts", "b.ts"]);
}

/// EXP-PERF-001: what was parsed for one look answers the next one in the same question. `load` is
/// no default export, and its namespace is. The look for the namespace finds that in the saved parse
/// of `a.ts` and stops, so `b.ts`, which reaches it by an unresolved `default`, is not parsed.
#[test]
fn exp_perf_001_a_saved_parse_answers_for_the_namespace_as_well() {
    let a = "namespace Tools {\n  export function load() {}\n}\nexport default Tools;\n";
    let b = "export async function run() {\n  (await import('./a')).default.load();\n}\n";
    let project = records::resolved("parsed-namespace", &[("a.ts", a), ("b.ts", b)]);
    READ_FOR_DEFAULT.take();
    let result = project.ask(references("load"));
    assert_eq!(subjects(&result), ["a.ts#Tools.load"]);
    assert_eq!(unresolved(&result).0, ["b.ts:2:33", "a.ts:4:16"]);
    assert_eq!(READ_FOR_DEFAULT.take(), ["a.ts"]);
}

/// The questions of the three operations about `load`, over the whole repository and then limited to
/// `src`.
fn about_load(project: &Project) -> Vec<QueryResult> {
    let questions = [definitions("load"), references("load"), search("load")];
    let limited = questions.clone().map(|q| with(q, "scope", json!(["src"])));
    let all = questions.into_iter().chain(limited);
    all.map(|question| project.ask(question)).collect()
}

/// EXP-FRESH-002: until the index has taken up a changed `.gitignore` or `tsconfig.json`, a question
/// whose scope contains the file is partial and names it. The update then parses nothing.
#[test]
fn exp_fresh_002_a_changed_ignore_or_settings_file_in_scope_is_named_until_the_update() {
    let project = Project::empty("settings-in-scope");
    for (path, text) in [
        ("src/.gitignore", "*.tmp\n"),
        ("src/tsconfig.json", "{}\n"),
        ("src/load.ts", "export function load() {}\n"),
        ("src/app.ts", "import { load } from \"./load\";\nload();\n"),
    ] {
        project.write(path, text);
    }
    project.git(&["init", "-q"]);
    project.git(&["add", "."]);
    project.git(&["commit", "-qm", "one"]);
    project.update();
    let strict = "{\"compilerOptions\": {\"strict\": true}}\n";
    for (path, text) in [
        ("src/.gitignore", "*.tmp\n*.log\n"),
        ("src/tsconfig.json", strict),
    ] {
        let before = about_load(&project);
        for result in &before {
            assert_eq!(result.status, Status::Complete, "{path}: {result:?}");
        }
        project.write(path, text);
        let stale = Gap::StaleFiles {
            paths: vec![path.into()],
            list_complete: true,
            total: Some(1),
        };
        for result in about_load(&project) {
            assert_eq!(result.status, Status::Partial, "{path}");
            assert_eq!(gaps(&result), std::slice::from_ref(&stale), "{path}");
        }
        assert_eq!(project.update().files_parsed, 0, "{path}");
        for (result, before) in about_load(&project).iter().zip(&before) {
            assert_eq!(result.status, Status::Complete, "{path}: {result:?}");
            let digest = |r: &QueryResult| r.snapshot.clone().unwrap().configuration_digest;
            assert_ne!(digest(result), digest(before), "{path}");
        }
    }
}

/// EXP-FRESH-002: Git switches to another revision, and the index takes it up, while a question is
/// answered. The whole answer is about the generation that it started with: its snapshot, nothing
/// that only the other revision has, and nothing from a file whose bytes are not the indexed ones.
#[test]
fn exp_fresh_002_a_revision_switched_during_a_query_gives_one_generation() {
    let project = Project::empty("switched");
    let call = "from config import load\nload()\n";
    project.write("config.py", "def load():\n    return 1\n");
    project.write("moved.py", call);
    project.write("same.py", call);
    project.git(&["init", "-q"]);
    project.git(&["add", "."]);
    project.git(&["commit", "-qm", "one"]);
    let first = project.git(&["rev-parse", "HEAD"]);
    project.git(&["checkout", "-qb", "other"]);
    project.write("moved.py", "from config import load\n\n\nload()\n");
    project.write("added.py", call);
    project.git(&["add", "."]);
    project.git(&["commit", "-qm", "two"]);
    project.git(&["checkout", "-q", &first]);
    project.update();

    let before = project.ask(references("load"));
    assert_eq!(before.status, Status::Complete, "{before:?}");
    let all = [
        "imports moved.py:1:20",
        "calls moved.py:2:1",
        "imports same.py:1:20",
        "calls same.py:2:1",
    ];
    assert_eq!(sites(&before), all);
    let request = project.accepted(references("load"));
    let switch = || {
        project.git(&["checkout", "-q", "other"]);
        project.update();
    };
    let answered = project.engine.run(&request, Instant::now(), switch);
    let (snapshot, answer, gaps_found) = answered.ok().unwrap();
    // The generation's digests and base. A cited file was found to have changed, so how the files
    // compare with the commit is no longer known.
    let (snapshot, then) = (snapshot.unwrap(), before.snapshot.clone().unwrap());
    let generation = |s: &zexplore_index::snapshot::Snapshot| {
        let digests = (s.digest.clone(), s.configuration_digest.clone());
        (digests, s.base.clone())
    };
    assert_eq!(generation(&snapshot), generation(&then));
    assert_eq!(snapshot.base.unwrap().revision, first);
    assert_eq!(
        (snapshot.content_state, snapshot.uncommitted_changes),
        (ContentState::Unknown, None)
    );
    let Answer::References {
        subjects,
        sites: found,
    } = answer
    else {
        unreachable!()
    };
    assert_eq!(subjects.len(), 1);
    let found: Vec<_> = found
        .iter()
        .map(|s| (s.citation.path.as_str(), s.at.line))
        .collect();
    assert_eq!(found, [("same.py", 1), ("same.py", 2)]);
    // `added.py` is new since the comparison and is not named, so the list is not complete.
    let stale = Gap::StaleFiles {
        paths: vec!["moved.py".into()],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps_found, [stale]);

    // The switch did happen, and the next answer is about the other revision.
    let after = project.ask(references("load"));
    assert_eq!(after.status, Status::Complete, "{after:?}");
    let now = after.snapshot.clone().unwrap();
    assert_ne!(now.digest, then.digest);
    assert_ne!(now.base, then.base);
    let new = [
        "imports added.py:1:20",
        "calls added.py:2:1",
        "imports moved.py:1:20",
        "calls moved.py:4:1",
        "imports same.py:1:20",
        "calls same.py:2:1",
    ];
    assert_eq!(sites(&after), new);
}

/// EXP-PLAT-002: two files whose names differ only in case, and two whose names are the composed and
/// the decomposed spelling of one word, are cited apart where the host keeps both.
#[test]
fn exp_plat_002_two_spellings_that_both_exist_are_cited_apart() {
    for (n, names) in [["Load", "load"], ["caf\u{e9}", "cafe\u{301}"]]
        .into_iter()
        .enumerate()
    {
        let project = Project::empty(&format!("spellings-{n}"));
        // The definition stands on another line in each, so that neither passes for the other.
        for (line, name) in names.iter().enumerate() {
            let text = "\n".repeat(line) + "export function load() {}\n";
            project.write(&format!("{name}.ts"), text);
            let user = format!("import {{ load }} from \"./{name}\";\nload();\n");
            project.write(&format!("use{line}.ts"), user);
        }
        let root = &project.engine.worktree.root;
        let listed: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        let both = names
            .iter()
            .all(|name| listed.contains(&format!("{name}.ts")));
        if !both {
            // Linux keeps both pairs, and Windows the two spellings of the word.
            let kept = cfg!(target_os = "linux") || (cfg!(windows) && n == 1);
            assert!(!kept, "{listed:?}");
            eprintln!("skipped: this host keeps one file for {names:?}");
            continue;
        }
        project.git(&["init", "-q"]);
        project.git(&["add", "."]);
        project.git(&["commit", "-qm", "one"]);
        project.update();

        let cited = project.ask(definitions("load"));
        assert_eq!(cited.status, Status::Complete, "{cited:?}");
        let Some(Answer::Definitions { symbols }) = &cited.answer else {
            unreachable!()
        };
        let mut found: Vec<_> = symbols
            .iter()
            .map(|s| (s.citation.path.clone(), s.citation.lines.first))
            .collect();
        found.sort();
        let mut expected = [
            (format!("{}.ts", names[0]), 1),
            (format!("{}.ts", names[1]), 2),
        ];
        expected.sort();
        assert_eq!(found, expected);
        for (line, name) in names.iter().enumerate() {
            let one = project.ask(in_file("load", &format!("{name}.ts")));
            assert_eq!(one.status, Status::Complete, "{name}: {one:?}");
            let uses = [
                format!("imports use{line}.ts:1:10"),
                format!("calls use{line}.ts:2:1"),
            ];
            assert_eq!(sites(&one), uses, "{name}");
        }
    }
}
