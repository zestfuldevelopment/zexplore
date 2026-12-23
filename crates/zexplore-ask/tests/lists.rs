//! Lists worked out by hand for a repository with two similarly named functions (EXP-ACC-001,
//! EXP-ACC-005, EXP-COV-002).
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore_index::update::Updater;
use zexplore_index::worktree::{Scope, Worktree};

// `parse` is used in its folder and at the top. `parse_line` is used under another name too.
// Three files define a `load`, two of them in `app`, so only a question about one of the files can
// get a complete answer.
const CONFIG: &str = "def parse(text):\n    return parse_line(text)\n\n\n\
                      def parse_line(line):\n    return len(line)\n";
const USE: &str = "from app.config import parse, parse_line as line\n\n\n\
                   def load(text):\n    return parse(text) + line(text)\n";
const MAIN: &str = "from app.config import parse\n\n\ndef load(text):\n    return parse(text)\n";
const CODE: [(&str, &str); 5] = [
    ("app/__init__.py", ""),
    ("app/config.py", CONFIG),
    ("app/deep/other.py", "def load(text):\n    return text\n"),
    ("app/use.py", USE),
    ("main.py", MAIN),
];
const SCRIPT: (&str, &str) = ("run.sh", "python main.py\n");

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("zx-ask-{}-{name}", std::process::id()));
        for folder in ["work", "out"] {
            fs::create_dir_all(path.join(folder)).unwrap();
        }
        Folder(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A Git repository with these files and one commit.
    fn repository(&self, name: &str, files: &[(&str, &str)]) {
        for (path, text) in files {
            self.write(&format!("{name}/{path}"), text);
        }
        for args in [&["init", "-q"][..], &["add", "."], &["commit", "-qm", "t"]] {
            let settings = [
                "user.name=t",
                "user.email=t@example.invalid",
                "core.autocrlf=false",
            ];
            let mut git = Command::new("git");
            git.args(settings.iter().flat_map(|setting| ["-c", setting]));
            let status = git.current_dir(self.0.join(name)).args(args).status();
            assert!(status.unwrap().success());
        }
    }

    fn sample(&self) -> Output {
        let folders = ["whole", "copy", "work", "out"].map(|name| self.path(name));
        let options = ["--repository", "--copy", "--work", "--out"];
        let args = options
            .iter()
            .zip(&folders)
            .flat_map(|(o, f)| [*o, f.as_str()]);
        run(["sample"].into_iter().chain(args))
    }

    fn lines(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.0.join(name)).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The printed record is the one in the folder, and its digests are those of the files.
    fn recorded(&self, output: &Output) -> Value {
        assert!(output.status.success(), "{}", said(output));
        let run: Value = serde_json::from_slice(&output.stdout).unwrap();
        let file = fs::read_to_string(self.0.join("out/run.json")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), run);
        for (name, digest) in run["sha256"].as_object().unwrap() {
            let bytes = fs::read(self.0.join("out").join(name)).unwrap();
            assert_eq!(*digest, json!(format!("{:x}", Sha256::digest(bytes))));
        }
        assert_eq!(
            run["build"],
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
        );
        let commit = run["engine_commit"].as_str().unwrap();
        assert_eq!(commit, zexplore_ask::COMMIT);
        run
    }
}

fn run<'a>(args: impl IntoIterator<Item = &'a str>) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_zexplore-ask"));
    program.args(args).output().unwrap()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn at(path: &str, line: u32, column: u32) -> Value {
    json!({"path": path, "line": line, "column": column})
}

/// By hand: each name, its definition in `app/`, its uses there, and those outside it.
fn expected() -> [(&'static str, Value, Vec<Value>, Vec<Value>); 3] {
    [
        ("load", at("app/use.py", 4, 5), vec![], vec![]),
        (
            "parse",
            at("app/config.py", 1, 5),
            vec![at("app/use.py", 1, 24), at("app/use.py", 5, 12)],
            vec![at("main.py", 1, 24), at("main.py", 5, 12)],
        ),
        (
            "parse_line",
            at("app/config.py", 5, 5),
            vec![
                at("app/config.py", 2, 12),
                at("app/use.py", 1, 31),
                at("app/use.py", 5, 26),
            ],
            vec![],
        ),
    ]
}

/// In one order, because the lists promise none.
fn sorted(mut lines: Vec<Value>) -> Vec<Value> {
    for line in &mut lines {
        if let Some(uses) = line.get_mut("uses") {
            uses.as_array_mut().unwrap().sort_by_key(Value::to_string);
        }
    }
    lines.sort_by_key(Value::to_string);
    lines
}

#[test]
fn exp_acc_001_the_lists_are_those_worked_out_by_hand() {
    let f = Folder::new("lists");
    f.repository("whole", &[&CODE[..], &[SCRIPT]].concat());
    f.repository("copy", &CODE);
    let output = f.sample();
    let run = f.recorded(&output);

    let (mut reported, mut complete, mut folders) = (vec![], vec![], vec![]);
    let mut definitions = vec![at("app/deep/other.py", 1, 5), at("main.py", 4, 5)];
    for (name, definition, inside, outside) in expected() {
        let uses = [&inside[..], &outside].concat();
        for site in &uses {
            reported.push(json!({"site": site, "target": definition, "module": false,
                "evidence": "syntactic"}));
        }
        // The shell script is in no supported language, so nothing about the whole is complete.
        let line = json!({"name": name, "operation": "references"});
        let with = |more: Value| {
            let mut line = line.clone();
            line.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            line
        };
        let mut reasons = json!(["unsupported_files"]);
        if name == "load" {
            reasons = json!(["unsupported_files", "several_symbols"]);
        }
        complete.push(with(
            json!({"scope": "whole", "complete": false, "reasons": reasons}),
        ));
        complete.push(with(if name == "load" {
            json!({"scope": "copy", "complete": false, "reasons": ["several_symbols"]})
        } else {
            json!({"scope": "copy", "complete": true, "reasons": [], "definition": definition,
                "uses": uses})
        }));
        // The `load` at the top is in no folder, so nobody asks about it.
        let file = &definition["path"];
        folders.push(with(json!({"file": file, "symbols": 1, "complete": true,
            "reasons": [], "definition": definition, "uses": inside})));
        definitions.push(definition);
    }
    folders.push(
        json!({"file": "app/deep/other.py", "name": "load", "operation": "references",
        "symbols": 1, "complete": true, "reasons": [],
        "definition": at("app/deep/other.py", 1, 5), "uses": []}),
    );
    assert_eq!(sorted(f.lines("out/reported.jsonl")), sorted(reported));
    assert_eq!(sorted(f.lines("out/complete.jsonl")), sorted(complete));
    assert_eq!(sorted(f.lines("out/folders.jsonl")), sorted(folders));
    let found = f.lines("out/definitions.jsonl");
    let shape = |d: &Value| (d["kind"].clone(), d["evidence"].clone());
    let function = (json!("function"), json!("syntactic"));
    assert!(found.iter().all(|d| shape(d) == function), "{found:#?}");
    let places = found.iter().map(|d| d["definition"].clone());
    assert_eq!(sorted(places.collect()), sorted(definitions));

    // Whoever runs it learns numbers, and no name or place.
    let of = |questions: u32, complete: u32| json!({"questions": questions, "complete_answers": complete, "answers_with_links": 0});
    let counts = json!({"reported": 7, "definitions": 5, "whole": of(3, 0), "copy": of(3, 2), "folders": of(4, 4),
        // By hand: 14 in `reported`, 5 definitions, 9 in the copy and 9 in the folders.
        "places": 37, "places_that_do_not_exist": 0});
    assert_eq!(run["counts"], counts);

    // A list is frozen once it is there.
    let before = fs::read(f.0.join("out/reported.jsonl")).unwrap();
    let again = f.sample();
    assert_eq!(again.status.code(), Some(2));
    assert!(said(&again).contains("not replaced"), "{}", said(&again));
    assert_eq!(fs::read(f.0.join("out/reported.jsonl")).unwrap(), before);
}

/// The engine lists the first 20 unresolved sites only, and the number says that there are more.
#[test]
fn exp_cov_002_an_answer_names_what_it_could_not_resolve() {
    let f = Folder::new("unresolved");
    let calls = "    x.read()\n".repeat(25);
    let code = format!("def read():\n    pass\n\n\ndef go(x):\n{calls}");
    f.repository("whole", &[("a/m.py", &code)]);
    f.repository("copy", &[("a/m.py", &code)]);
    f.recorded(&f.sample());
    let sites: Vec<Value> = (6..26).map(|line| at("a/m.py", line, 7)).collect();
    let unresolved = json!({"sites": sites, "total": 25});
    for (list, answers) in [("out/complete.jsonl", 2), ("out/folders.jsonl", 1)] {
        let lines = f.lines(list);
        let read: Vec<&Value> = lines.iter().filter(|l| l["name"] == "read").collect();
        assert_eq!(read.len(), answers);
        for line in read {
            assert_eq!(line["reasons"], json!(["unresolved_sites"]));
            assert_eq!(line["unresolved"], unresolved);
        }
        let go = lines.iter().find(|l| l["name"] == "go").unwrap();
        assert_eq!(go.get("unresolved"), None);
    }
}

/// A namespace is a symbol with a name, and not a file's own module. A submodule is no reason to
/// stop, because the engine never follows one.
#[test]
fn exp_acc_001_a_namespace_is_no_module_and_a_submodule_does_not_stop_the_run() {
    let f = Folder::new("namespace");
    let code = "export namespace Reader {\n  export function read() {}\n}\nReader.read();\n";
    f.repository("whole", &[("src/reader.ts", code)]);
    f.repository("copy", &[("src/reader.ts", code)]);
    // A clone without its submodules has an empty folder for each.
    fs::create_dir(f.0.join("whole/vendor")).unwrap();
    let entry = format!("160000,{},vendor", "1".repeat(40));
    let user = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    let add = ["update-index", "--add", "--cacheinfo", &entry];
    for args in [&add[..], &["commit", "-qm", "submodule"]] {
        let mut git = Command::new("git");
        let status = git
            .current_dir(f.0.join("whole"))
            .args(user)
            .args(args)
            .status();
        assert!(status.unwrap().success());
    }
    let output = f.sample();
    let counts = f.recorded(&output)["counts"].clone();
    let with_links = |part: &str| counts[part]["answers_with_links"].clone();
    assert_eq!([with_links("whole"), with_links("copy")], [2, 0]);
    let line = json!({"site": at("src/reader.ts", 4, 1), "target": at("src/reader.ts", 1, 18),
        "module": false, "evidence": "syntactic"});
    let reported = f.lines("out/reported.jsonl");
    assert!(reported.contains(&line), "{reported:#?}");
}

/// The repository can be a sealed one, so a message shows nothing of it.
#[test]
fn exp_cov_002_a_run_that_stops_writes_no_list_and_shows_no_name() {
    let f = Folder::new("stops");
    f.repository("whole", &CODE);
    f.repository("copy", &CODE[..2]);
    let output = f.sample();
    assert_eq!((output.status.code(), output.stdout.len()), (Some(2), 0));
    let message = said(&output);
    assert_eq!(
        message,
        "zexplore-ask: the copy defines other names than the repository\n"
    );
    assert_eq!(fs::read_dir(f.0.join("out")).unwrap().count(), 0);

    // Not a repository at all.
    fs::remove_dir_all(f.0.join("whole")).unwrap();
    fs::remove_dir_all(f.0.join("work")).unwrap();
    fs::create_dir_all(f.0.join("work")).unwrap();
    let message = said(&f.sample());
    assert!(
        message.starts_with("zexplore-ask: ") && !message.contains("whole"),
        "{message}"
    );
}

/// Rust quotes the text in which it could not cut, for example, and that can be a sealed file's.
#[test]
fn exp_cov_002_a_crash_shows_no_text() {
    if std::env::var_os("ZEXPLORE_ASK_CRASH").is_some() {
        zexplore_ask::hide_crash_messages();
        panic!("byte index 1 is not a char boundary; it is inside a secret");
    }
    let mut own = Command::new(std::env::current_exe().unwrap());
    own.args([
        "--exact",
        "exp_cov_002_a_crash_shows_no_text",
        "--nocapture",
    ]);
    let output = own.env("ZEXPLORE_ASK_CRASH", "1").output().unwrap();
    assert!(!output.status.success());
    let all = said(&output) + &String::from_utf8_lossy(&output.stdout);
    assert!(
        all.contains("crashed at ") && !all.contains("secret"),
        "{all}"
    );
}

/// Each line is what the engine answers to the same question asked directly.
#[test]
fn exp_acc_005_every_question_gets_the_answer_of_the_engine() {
    let f = Folder::new("answers");
    for (path, text) in CODE {
        f.write(&format!("fixtures/tiny/files/{path}"), text);
    }
    let ask = |operation: &str, name: &str| {
        json!({"fixture": "tiny", "request": {"version": 1, "operation": operation,
            "target": {"name": name}}})
    };
    let questions = [
        ask("references", "parse"),
        ask("definitions", "parse_line"),
        ask("definitions", "absent"),
        ask("references", "absent"),
    ];
    let command = |questions: &[Value], fixtures: &str, work: &str| {
        let text: String = questions.iter().map(|q| format!("{q}\n")).collect();
        f.write("questions.jsonl", &text);
        fs::create_dir_all(f.0.join(work)).unwrap();
        let [questions, fixtures, work, out] =
            ["questions.jsonl", fixtures, work, "out"].map(|name| f.path(name));
        run([
            "answers",
            &questions,
            "--fixtures",
            &fixtures,
            "--work",
            &work,
            "--out",
            &out,
        ])
    };

    // A fixture that is not there, a request that is refused, and a name that leaves the folder.
    let unknown = json!({"fixture": "tiny", "request": {"version": 1, "operation": "unknown"}});
    let outside = json!({"fixture": "../tiny", "request": {}});
    for (at, (questions, fixtures, why)) in [
        (&questions[..], "nowhere", "nowhere"),
        (
            &[questions[0].clone(), unknown],
            "fixtures",
            "tiny: question 2 of 2",
        ),
        (&[outside], "fixtures", "line 1: not a question"),
    ]
    .into_iter()
    .enumerate()
    {
        let output = command(questions, fixtures, &format!("bad-{at}"));
        assert_eq!((output.status.code(), output.stdout.len()), (Some(2), 0));
        assert!(said(&output).contains(why), "{}", said(&output));
        assert_eq!(fs::read_dir(f.0.join("out")).unwrap().count(), 0);
    }

    let output = command(&questions, "fixtures", "work");
    let run = f.recorded(&output);
    assert_eq!(run["counts"], json!({"questions": 4}));
    let again = command(&questions, "fixtures", "again");
    assert!(said(&again).contains("not replaced"), "{}", said(&again));
    let lines = f.lines("out/results.jsonl");
    assert_eq!(lines.len(), questions.len());

    let worktree = || Worktree {
        root: f.0.join("work/tiny"),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let index = f.0.join("work/tiny-index");
    let configuration = Updater {
        worktree: worktree(),
        index: index.clone(),
    }
    .configuration();
    let engine = Engine {
        worktree: worktree(),
        index,
        configuration,
    };
    for (line, question) in lines.iter().zip(&questions) {
        let request = Request::parse(&question["request"].to_string()).unwrap();
        let direct = engine.answer(
            "ask".into(),
            request.accept(&engine.worktree.grant).unwrap(),
        );
        let mut direct = json!({"fixture": "tiny", "request": question["request"],
            "result": serde_json::to_value(direct).unwrap()});
        // Only the time can differ.
        direct["result"]["usage"] = line["result"]["usage"].clone();
        assert_eq!(*line, direct);
    }
    let status = |at: usize| lines[at]["result"]["status"].clone();
    assert_eq!(
        [0, 1, 2, 3].map(status),
        ["complete", "complete", "complete", "partial"]
    );
    let answer = |at: usize, part: &str| lines[at]["result"]["answer"][part].clone();
    assert_eq!(answer(0, "sites").as_array().unwrap().len(), 4);
    assert_eq!(
        answer(1, "symbols")[0]["name_at"],
        json!({"line": 5, "column": 5})
    );
}

/// The scorer for the fixtures writes the questions and reads the answers, with no step between.
/// The fixture is made up here, so no real one is graded.
#[test]
fn exp_acc_005_the_scorer_reads_the_answers_unchanged() {
    const LIB: &str =
        "def load(name):\n    return name\n\n\ndef load_all():\n    return load(\"a\")\n";
    let f = Folder::new("scorer");
    f.write("fixtures/tiny/files/lib.py", LIB);
    let digest = |text: &str| format!("{:x}", Sha256::digest(text));
    let tree = digest(&format!("{}  lib.py\n", digest(LIB)));
    let manifest = json!({
        "schema_version": 1, "id": "tiny", "description": "d", "requirements": ["EXP-ACC-005"],
        "languages": ["python"], "source": {"type": "embedded", "root": "files"},
        "file_count": 1, "tree_sha256": tree,
        "files": [{"path": "lib.py", "bytes": LIB.len(), "sha256": digest(LIB),
            "line_endings": "lf", "language": "python", "role": "source"}],
        "excluded": [],
        "filesystem": {"requires_case_sensitive": false, "requires_unicode_preserving": false,
            "requires_symlinks": false, "longest_path_bytes": 6},
    });
    let symbol = |id: &str, name: &str, kind: &str, line: u32, column: u32, last: u32| {
        json!({"id": id, "name": name, "kind": kind, "language": "python", "file": "lib.py",
            "line": line, "column": column, "extent": [line, last], "container": null,
            "requires": "syntax"})
    };
    let query = |id: &str, operation: &str, about: [&str; 2], results: Value| {
        json!({"id": id, "operation": operation, about[0]: about[1],
            "expected": {"completeness": "complete", "results": results, "blockers": []}})
    };
    let labels = json!({
        "schema_version": 1, "corpus": "tiny", "tree_sha256": tree, "labelling": "exhaustive",
        "derivation": {"method": "source_reading", "author": "test", "date": "2026-12-23"},
        "symbols": [
            symbol("lib.py#", "lib", "module", 1, 1, 6),
            symbol("lib.py#load", "load", "function", 1, 5, 2),
            symbol("lib.py#load_all", "load_all", "function", 5, 5, 6),
        ],
        "edges": [{"id": "e1", "kind": "calls", "from": "lib.py#load_all",
            "site": {"file": "lib.py", "line": 6, "column": 12, "text": "load"},
            "resolution": "exact", "to": "lib.py#load", "requires": "syntax"}],
        "text_matches": [],
        "queries": [
            query("d", "definitions", ["name", "load"], json!([{"symbol": "lib.py#load"}])),
            query("r", "references", ["subject", "lib.py#load"], json!([{"edge": "e1"}])),
            query("none", "references", ["subject", "lib.py#load_all"], json!([])),
        ],
    });
    let (manifest, labels) = (manifest.to_string(), labels.to_string());
    f.write("fixtures/tiny/manifest.json", &manifest);
    f.write("fixtures/tiny/labels.json", &labels);
    let floors = json!({
        "schema_version": 1, "version": 1,
        "at_most": {"wrong": 0, "overclaimed": 0, "false_completeness": 0},
        "languages": {"python": {
            "definitions": {"labelled": 2, "required": 2, "may_be_missed": [],
                "modules_left_out": 1},
            "references": {"labelled": 1, "required": 1, "may_be_missed": [], "dispatch": 0},
            "queries": {"complete": 3, "partial": 0},
        }},
        "complete_answers": {"python": {"at_least": 3, "of": ["tiny: d", "tiny: none", "tiny: r"],
            "may_be_partial": {}}},
        "fixtures": {"tiny": {
            "manifest_sha256": digest(&manifest), "labels_sha256": digest(&labels),
        }},
    });
    let floors = floors.to_string();
    f.write("fixtures/floors.json", &floors);
    f.write(
        "fixtures/floors.sha256",
        &format!("{}  floors.json\n", digest(&floors)),
    );

    let fixtures = f.0.join("fixtures");
    let questions = zexplore_eval::score::questions(&fixtures).unwrap();
    let text: String = questions.iter().map(|q| format!("{q}\n")).collect();
    let [work, out] = ["work", "out"].map(|name| f.0.join(name));
    zexplore_ask::answers(&text, &fixtures, &work, &out).unwrap();
    let results = fs::read_to_string(out.join("results.jsonl")).unwrap();
    let report = zexplore_eval::score::score(&fixtures, &results).unwrap();
    let report = serde_json::to_value(report).unwrap();
    assert_eq!(report["passed"], true, "{report:#}");
    assert_eq!(report["languages"]["python"]["references"]["recall"], 1.0);
}
