//! Lists worked out by hand for a repository with two similarly named functions.
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CONFIG: &str = "def parse(text):\n    return parse_line(text)\n\n\ndef parse_line(line):\n    return len(line)\n";
const APP: &str = "from config import parse, parse_line as line\n\n\ndef load(text):\n    return parse(text) + line(text)\n";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("zx-ask-{}-{name}", std::process::id()));
        fs::create_dir_all(path.join("work")).unwrap();
        fs::create_dir_all(path.join("out")).unwrap();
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
            let settings = settings.iter().flat_map(|setting| ["-c", setting]);
            let git = Command::new("git").current_dir(self.0.join(name));
            let mut git = git;
            assert!(git.args(settings).args(args).status().unwrap().success());
        }
    }
    fn sample(&self) -> Output {
        let folders = ["whole", "copy", "work", "out"].map(|name| self.path(name));
        let options = ["--repository", "--copy", "--work", "--out"];
        let args = options.iter().zip(&folders).flat_map(|(o, f)| [*o, f]);
        run(["sample"].into_iter().chain(args))
    }
    fn lines(&self, name: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.0.join(name)).unwrap();
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    }
}

fn run<'a>(args: impl IntoIterator<Item = &'a str>) -> Output {
    let program = Command::new(env!("CARGO_BIN_EXE_zexplore-ask"));
    let mut program = program;
    program.args(args).output().unwrap()
}

fn at(path: &str, line: u32, column: u32) -> Value {
    json!({"path": path, "line": line, "column": column})
}

/// Each name, whether its answer is complete, and its uses in the order of the files.
fn expected(shell_script: bool) -> [(&'static str, bool, Vec<Value>); 3] {
    let complete = !shell_script;
    [
        ("load", complete, vec![]),
        (
            "parse",
            complete,
            vec![at("app.py", 1, 20), at("app.py", 5, 12)],
        ),
        (
            "parse_line",
            complete,
            vec![
                at("app.py", 1, 27),
                at("app.py", 5, 26),
                at("config.py", 2, 12),
            ],
        ),
    ]
}

#[test]
fn exp_acc_001_the_lists_are_those_worked_out_by_hand() {
    let f = Folder::new("lists");
    let code = [("config.py", CONFIG), ("app.py", APP)];
    let script = [("run.sh", "python app.py\n")];
    f.repository("whole", &[&code[..], &script].concat());
    f.repository("copy", &code);
    let output = f.sample();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut reported = f.lines("out/reported.jsonl");
    let mut pairs = Vec::new();
    for (name, _, uses) in expected(true) {
        let line = if name == "parse" { 1 } else { 5 };
        pairs.extend(uses.into_iter().map(|site| {
            json!({"site": site, "target": at("config.py", line, 5), "module": false,
                "evidence": "syntactic"})
        }));
    }
    for list in [&mut reported, &mut pairs] {
        list.sort_by_key(Value::to_string);
    }
    assert_eq!(reported, pairs);

    let mut complete = Vec::new();
    for scope in ["whole", "copy"] {
        for (name, is_complete, uses) in expected(scope == "whole") {
            let mut line = json!({"name": name, "operation": "references", "scope": scope,
                "complete": is_complete});
            if is_complete {
                line["uses"] = json!(uses);
            }
            complete.push(line);
        }
    }
    assert_eq!(f.lines("out/complete.jsonl"), complete);

    // Whoever runs it learns numbers and no name or place.
    let expected = json!({"names": 3,
        "whole": {"complete_answers": 0, "answers_with_skipped_files": 0},
        "copy": {"complete_answers": 3, "answers_with_skipped_files": 0}});
    assert_eq!(serde_json::from_str::<Value>(&said).unwrap(), expected);

    // Lists are frozen once they are there.
    let again = f.sample();
    assert_eq!(again.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&again.stderr).contains("not replaced"));
}

#[test]
fn exp_cov_002_a_run_that_stops_writes_no_list() {
    let f = Folder::new("stops");
    f.repository("whole", &[("config.py", CONFIG), ("app.py", APP)]);
    f.repository("copy", &[("config.py", CONFIG)]);
    let output = f.sample();
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(said.contains("other names"), "{said}");
    assert_eq!(fs::read_dir(f.0.join("out")).unwrap().count(), 0);
}

#[test]
fn exp_acc_005_every_question_gets_its_answer() {
    let f = Folder::new("answers");
    f.write("fixtures/tiny/files/config.py", CONFIG);
    f.write("fixtures/tiny/files/app.py", APP);
    let ask = |operation: &str, name: &str| {
        json!({"fixture": "tiny", "request": {"version": 1, "operation": operation,
            "target": {"name": name}}})
    };
    let questions = [
        ask("references", "parse"),
        ask("definitions", "parse_line"),
        ask("definitions", "absent"),
    ];
    let text: String = questions.iter().map(|q| format!("{q}\n")).collect();
    f.write("questions.jsonl", &text);
    let command = |fixtures: &Path, work: &str| {
        fs::create_dir_all(f.0.join(work)).unwrap();
        let (questions, work) = (f.path("questions.jsonl"), f.path(work));
        let fixtures = fixtures.to_str().unwrap();
        run([
            "answers",
            &questions,
            "--fixtures",
            fixtures,
            "--work",
            &work,
        ])
    };
    let output = command(&f.0.join("fixtures"), "work");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    for (line, question) in lines.iter().zip(&questions) {
        assert_eq!(
            (&line["fixture"], &line["request"]),
            (&question["fixture"], &question["request"])
        );
        assert_eq!(line["result"]["status"], "complete");
        assert_eq!(line.as_object().unwrap().len(), 3);
    }
    let answer = |at: usize, part: &str| lines[at]["result"]["answer"][part].clone();
    assert_eq!(answer(0, "sites").as_array().unwrap().len(), 2);
    assert_eq!(
        answer(1, "symbols")[0]["name_at"],
        json!({"line": 5, "column": 5})
    );
    assert_eq!(answer(2, "symbols"), json!([]));

    // A fixture that is not there, a refused request and a name that leaves the folder.
    assert_eq!(
        command(&f.0.join("nowhere"), "work-2").status.code(),
        Some(2)
    );
    for (at, bad) in [
        json!({"fixture": "tiny", "request": {"version": 1, "operation": "unknown"}}),
        json!({"fixture": "../tiny", "request": {}}),
    ]
    .iter()
    .enumerate()
    {
        f.write("questions.jsonl", &format!("{bad}\n"));
        let output = command(&f.0.join("fixtures"), &format!("bad-{at}"));
        assert_eq!(
            (output.status.code(), output.stdout.len()),
            (Some(2), 0),
            "{bad}"
        );
    }
}
