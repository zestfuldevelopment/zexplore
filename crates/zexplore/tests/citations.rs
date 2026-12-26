//! EXP-EVD-001 and EXP-PLAT-003: every citation is opened again in the pinned bytes, and what
//! stands there is compared with what the answer says about it (ZEXP-68).
//!
//! That a file which changes during a query is not cited is tested in `engine_tests.rs`, which can
//! reach into a query.
mod support;

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use support::*;
use zexplore::result::{Answer, Citation, Gap, QueryResult, Symbol};
use zexplore_index::worktree::Scope;
use zexplore_syntax::facts::{Lines, Position};

/// The cited lines. `Err` if the range does not exist in these bytes.
fn open<'a>(files: &'a Files, citation: &Citation) -> Result<Vec<&'a [u8]>, String> {
    let bytes = files.get(&citation.path);
    let bytes = bytes.ok_or_else(|| format!("{}: no such file", citation.path))?;
    let lines = logical_lines(bytes);
    let Lines { first, last } = citation.lines;
    if first == 0 || first > last || last as usize > lines.len() {
        let (path, count) = (&citation.path, lines.len());
        return Err(format!("{path}: lines {first}-{last} of {count}"));
    }
    Ok(lines[first as usize - 1..last as usize].to_vec())
}

/// What is written from a position to the end of its line. Columns count bytes.
fn written_at<'a>(files: &'a Files, path: &str, at: Position) -> &'a [u8] {
    let line = logical_lines(&files[path])
        .get(at.line as usize - 1)
        .copied();
    line.and_then(|line| line.get(at.column as usize - 1..))
        .unwrap_or_default()
}

fn number(value: &Value) -> u32 {
    value.as_u64().unwrap().try_into().unwrap()
}

/// The place of a labelled symbol, site or declaration.
fn labelled_at(value: &Value) -> (&str, Position) {
    let (line, column) = (number(&value["line"]), number(&value["column"]));
    (value["file"].as_str().unwrap(), Position { line, column })
}

fn one_line(path: &str, at: Position) -> Citation {
    Citation {
        path: path.into(),
        lines: Lines {
            first: at.line,
            last: at.line,
        },
    }
}

/// The labelled symbol that an answer's symbol is, after comparing all that the answer cites for it.
fn check_symbol<'a>(fixture: &'a Fixture, symbol: &Symbol) -> Result<&'a Value, String> {
    let path = &symbol.citation.path;
    let label = fixture
        .list("symbols")
        .iter()
        .find(|label| labelled_at(label) == (path.as_str(), symbol.name_at));
    let label = label.ok_or_else(|| format!("{path}: no symbol at {:?}", symbol.name_at))?;
    let name = label["name"].as_str().unwrap().as_bytes();
    if !written_at(&fixture.files, path, symbol.name_at).starts_with(name) {
        return Err(format!("{}: its name is not there", label["id"]));
    }
    let extent = [symbol.citation.lines.first, symbol.citation.lines.last];
    if label["extent"] != json!(extent) {
        return Err(format!("{}: cited lines {extent:?}", label["id"]));
    }
    let others = label["declarations"].as_array().into_iter().flatten();
    let others: BTreeSet<_> = others.map(|d| labelled_at(d).1).collect();
    let cited: BTreeSet<_> = symbol.declarations.iter().map(|d| d.name_at).collect();
    if others != cited {
        return Err(format!("{}: declarations at {cited:?}", label["id"]));
    }
    for declaration in &symbol.declarations {
        let lines = declaration.citation.lines;
        let holds =
            lines.first <= declaration.name_at.line && declaration.name_at.line <= lines.last;
        let at = written_at(
            &fixture.files,
            &declaration.citation.path,
            declaration.name_at,
        );
        if !holds || !at.starts_with(name) {
            return Err(format!("{}: a declaration's lines", label["id"]));
        }
    }
    Ok(label)
}

/// Whether a word or a quoted name begins at a position: not a space, and not inside a word.
fn starts_a_token(files: &Files, path: &str, at: Position) -> bool {
    let line = logical_lines(&files[path])[at.line as usize - 1];
    let is_word = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || !b.is_ascii();
    let column = at.column as usize - 1;
    let first = line.get(column);
    let before = column.checked_sub(1).and_then(|c| line.get(c));
    first.is_some_and(|b| is_word(b) && !before.is_some_and(is_word) || matches!(b, b'"' | b'\''))
}

/// All places of a text, as a reader without the engine finds them.
fn places(files: &Files, text: &str) -> BTreeSet<(String, Position)> {
    let mut all = BTreeSet::new();
    for (path, bytes) in files {
        for (line, content) in (1..).zip(logical_lines(bytes)) {
            let mut from = 0;
            while let Some(found) = content[from..]
                .windows(text.len())
                .position(|window| window == text.as_bytes())
            {
                let column = (from + found) as u32 + 1;
                all.insert((path.clone(), Position { line, column }));
                from += found + text.len();
            }
        }
    }
    all
}

/// What is wrong with the citations of one result. Nothing, if all of them are right.
fn problems(fixture: &Fixture, request: &Value, result: &QueryResult) -> Vec<String> {
    let mut wrong = vec![];
    for citation in citations(result) {
        if let Err(why) = open(&fixture.files, citation) {
            wrong.push(why);
        }
    }
    if !wrong.is_empty() {
        return wrong;
    }
    match result.answer.as_ref().unwrap() {
        Answer::Definitions { symbols } => {
            wrong.extend(
                symbols
                    .iter()
                    .filter_map(|s| check_symbol(fixture, s).err()),
            );
        }
        Answer::References { subjects, sites } => {
            let labels: Vec<_> = subjects.iter().map(|s| check_symbol(fixture, s)).collect();
            wrong.extend(labels.iter().filter_map(|l| l.clone().err()));
            for site in sites {
                let path = site.citation.path.as_str();
                let Ok(subject) = &labels[site.to] else {
                    continue;
                };
                let edge = fixture.list("edges").iter().find(|edge| {
                    labelled_at(&edge["site"]) == (path, site.at) && edge["to"] == subject["id"]
                });
                let Some(edge) = edge else {
                    wrong.push(format!("{path}: no edge at {:?}", site.at));
                    continue;
                };
                let text = edge["site"]["text"].as_str().unwrap().as_bytes();
                if !written_at(&fixture.files, path, site.at).starts_with(text) {
                    wrong.push(format!("{path}: {:?} does not read as labelled", site.at));
                }
                if site.citation != one_line(path, site.at) {
                    wrong.push(format!("{path}: {:?} cites other lines", site.at));
                }
            }
        }
        Answer::Callers { .. } | Answer::Callees { .. } => {
            panic!("unexpected graph answer to a ZE-M1 query")
        }
        Answer::Search { matches } => {
            let text = request["target"]["text"].as_str().unwrap();
            let found: BTreeSet<_> = matches
                .iter()
                .map(|m| (m.citation.path.clone(), m.at))
                .collect();
            if found != places(&fixture.files, text) || found.len() != matches.len() {
                wrong.push(format!("the matches of {text} are not the places of it"));
            }
            let off = matches
                .iter()
                .filter(|m| m.citation != one_line(&m.citation.path, m.at));
            wrong.extend(off.map(|m| format!("{}: {:?} cites other lines", m.citation.path, m.at)));
        }
    }
    // A reason's place is where the labels have a site, or where the asked name is written. The
    // labels leave out calls into the standard library, so any other place has to be the start of a
    // word or of a quoted name.
    for site in gap_sites(result) {
        let path = site.citation.path.as_str();
        let labelled = fixture
            .list("edges")
            .iter()
            .chain(fixture.list("text_matches"));
        let texts: Vec<_> = labelled
            .filter(|edge| labelled_at(&edge["site"]) == (path, site.at))
            .map(|edge| edge["site"]["text"].as_str().unwrap())
            .collect();
        let written = written_at(&fixture.files, path, site.at);
        let is_labelled = !texts.is_empty();
        let reads = match is_labelled {
            true => texts.iter().all(|t| written.starts_with(t.as_bytes())),
            false => starts_a_token(&fixture.files, path, site.at),
        };
        if !reads || site.citation != one_line(path, site.at) {
            let written = String::from_utf8_lossy(written);
            wrong.push(format!(
                "{path}: {:?} of a reason reads {written:?}",
                site.at
            ));
        }
    }
    wrong
}

/// The questions of all fixtures. A new fixture or label changes the number.
const QUESTIONS: usize = 1262;

/// The answers to the questions of one fixture, in their order.
type Answers = Arc<OnceLock<Vec<QueryResult>>>;

/// What the engine answers about a fixture as it is pinned. Two tests need these answers, which take
/// long on some hosts, so they are asked once: by the test that comes first, while the other waits.
fn pinned_answers(fixture: &Fixture, questions: &[Value]) -> Answers {
    static ASKED: Mutex<BTreeMap<String, Answers>> = Mutex::new(BTreeMap::new());
    let answers = Arc::clone(
        ASKED
            .lock()
            .unwrap()
            .entry(fixture.name.clone())
            .or_default(),
    );
    answers.get_or_init(|| ask_all(&fixture.name, &fixture.files, questions));
    answers
}

/// Every question asked of these files, indexed in a project of their own.
fn ask_all(name: &str, files: &Files, questions: &[Value]) -> Vec<QueryResult> {
    let project = Project::new(name, files);
    project.update(&Scope::whole());
    questions
        .iter()
        .map(|request| project.ask(request))
        .collect()
}

#[test]
fn exp_evd_001_every_citation_of_the_fixtures_reopens_as_what_it_is_said_to_be() {
    let (mut wrong, mut opened, mut declarations, mut of_reasons) = (vec![], 0, 0, 0);
    let mut compared = 0;
    for fixture in fixtures() {
        let questions = fixture.questions();
        let answers = pinned_answers(&fixture, &questions);
        let before = opened;
        for (request, result) in questions.iter().zip(answers.get().unwrap()) {
            compared += 1;
            opened += citations(result).len();
            of_reasons += gap_sites(result).len();
            if let Some(Answer::Definitions { symbols }) = &result.answer {
                declarations += symbols.iter().map(|s| s.declarations.len()).sum::<usize>();
            }
            let found = problems(&fixture, request, result);
            wrong.extend(
                found
                    .into_iter()
                    .map(|why| format!("{} {request}: {why}", fixture.name)),
            );
        }
        assert!(opened > before, "{}: nothing was cited", fixture.name);
    }
    assert!(
        wrong.is_empty(),
        "{} invalid:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!(compared, QUESTIONS);
    // So that the test cannot pass for want of a kind of citation.
    assert!(
        opened > 500 && declarations > 0 && of_reasons > 0,
        "{opened} {declarations} {of_reasons}"
    );
}

/// The same bytes with CRLF after every other line, and LF after the rest.
fn mixed(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for (number, line) in logical_lines(bytes).into_iter().enumerate() {
        out.extend_from_slice(line);
        out.extend_from_slice(if number % 2 == 0 { b"\r\n" } else { b"\n" });
    }
    if !bytes.ends_with(b"\n") {
        while out.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            out.pop();
        }
    }
    out
}

/// Every fixture again with mixed line endings. Only the endings differ, so every answer has to be
/// the same, and so has the text of every cited line.
#[test]
fn exp_evd_001_mixed_line_endings_change_no_citation_of_the_fixtures() {
    let (mut mixed_files, mut compared) = (0, 0);
    for fixture in fixtures() {
        let changed: Files = fixture
            .files
            .iter()
            .map(|(path, bytes)| (path.clone(), mixed(bytes)))
            .collect();
        mixed_files += changed
            .values()
            .filter(|bytes| {
                let crlf = bytes.windows(2).filter(|two| *two == b"\r\n").count();
                crlf > 0 && crlf < bytes.iter().filter(|b| **b == b'\n').count()
            })
            .count();
        let questions = fixture.questions();
        // The changed copy first: the other test is asking about the pinned one meanwhile.
        let of_changed = ask_all(&fixture.name, &changed, &questions);
        let answers = pinned_answers(&fixture, &questions);
        let pairs = answers.get().unwrap().iter().zip(&of_changed);
        for (request, (expected, found)) in questions.iter().zip(pairs) {
            compared += 1;
            let at = format!("{} {request}", fixture.name);
            assert_eq!(found.answer, expected.answer, "{at}");
            assert_eq!(found.completeness, expected.completeness, "{at}");
            for (a, b) in citations(expected).into_iter().zip(citations(found)) {
                assert_eq!(open(&fixture.files, a), open(&changed, b), "{at}");
            }
        }
    }
    assert_eq!(compared, QUESTIONS);
    assert!(mixed_files >= 16, "{mixed_files}");
}

/// `load` and `loads` in three languages. Text of two, three and four bytes stands before the
/// names, the lines end in two ways, and one file has no break at its end.
const MIXED: [(&str, &str); 6] = [
    (
        "d\u{e9}p\u{f4}t/a b.py",
        "# \u{e9}\u{4e2d}\u{1f600}\r\n\n@\u{e9}t\u{e9}\r\ndef load():\n    return '\u{e9}'\r\n\r\n\
         def loads():\r\n    s = '\u{1f600}'; return load()",
    ),
    (
        "src/\u{4e2d}.ts",
        "// \u{1f600}\r\nexport function fetch() {\n}\r\n",
    ),
    (
        "src/use.ts",
        "import { fetch } from \"./\u{4e2d}\";\n/* \u{e9} */ fetch();\r\n",
    ),
    (
        "Cargo.toml",
        "[package]\r\nname = \"m\"\nversion = \"0.1.0\"\r\nedition = \"2021\"\n",
    ),
    (
        "src/lib.rs",
        "// \u{e9}\u{4e2d}\r\npub fn parse() {}\n\r\npub fn run() {\r\n    /* \u{1f600} */ parse();\n}\r\n",
    ),
    (
        "notes.txt",
        "\u{e9} load\r\nload\u{4e2d} load\n\u{1f600}load",
    ),
];

/// Each citation of a result with the text that it opens to.
fn texts(files: &Files, result: &QueryResult) -> Vec<(String, u32, String)> {
    let cited = match result.answer.as_ref().unwrap() {
        Answer::Definitions { symbols } => symbols.iter().map(|s| &s.citation).collect(),
        Answer::References { sites, .. } => sites.iter().map(|s| &s.citation).collect::<Vec<_>>(),
        Answer::Callers { .. } | Answer::Callees { .. } => {
            panic!("unexpected graph answer to a ZE-M1 query")
        }
        Answer::Search { matches } => matches.iter().map(|m| &m.citation).collect(),
    };
    let text = |c: &Citation| {
        let lines = open(files, c).unwrap().join(&b'\n');
        let text = String::from_utf8(lines).unwrap();
        (c.path.clone(), c.lines.first, text)
    };
    cited.into_iter().map(text).collect()
}

#[test]
fn exp_evd_001_citations_reopen_with_multibyte_text_and_mixed_line_endings() {
    let files: Files = MIXED
        .iter()
        .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()))
        .collect();
    let project = Project::new("mixed", &files);
    project.update(&Scope::whole());
    let at = |path: &str, line, text: &str| (path.to_owned(), line, text.to_owned());
    let py = "d\u{e9}p\u{f4}t/a b.py";
    for (request, expected) in [
        (
            definitions("load"),
            vec![at(
                py,
                3,
                "@\u{e9}t\u{e9}\ndef load():\n    return '\u{e9}'",
            )],
        ),
        (
            definitions("loads"),
            vec![at(
                py,
                7,
                "def loads():\n    s = '\u{1f600}'; return load()",
            )],
        ),
        (
            references("load"),
            vec![at(py, 8, "    s = '\u{1f600}'; return load()")],
        ),
        (
            definitions("fetch"),
            vec![at("src/\u{4e2d}.ts", 2, "export function fetch() {\n}")],
        ),
        (
            references("fetch"),
            vec![
                at("src/use.ts", 1, "import { fetch } from \"./\u{4e2d}\";"),
                at("src/use.ts", 2, "/* \u{e9} */ fetch();"),
            ],
        ),
        (
            definitions("parse"),
            vec![at("src/lib.rs", 2, "pub fn parse() {}")],
        ),
        (
            references("parse"),
            vec![at("src/lib.rs", 5, "    /* \u{1f600} */ parse();")],
        ),
    ] {
        let result = project.ask(&request);
        assert_eq!(texts(&files, &result), expected, "{request}");
    }
    let result = project.ask(&search("load"));
    let Some(Answer::Search { matches }) = &result.answer else {
        unreachable!()
    };
    let found: BTreeSet<_> = matches
        .iter()
        .map(|m| (m.citation.path.clone(), m.at))
        .collect();
    assert_eq!(found, places(&files, "load"));
    for found in matches {
        let written = written_at(&files, &found.citation.path, found.at);
        assert!(written.starts_with(b"load"), "{found:?}");
        assert_eq!(found.citation, one_line(&found.citation.path, found.at));
    }
}

/// The digest of the files on disk by the published rule `zexplore-worktree-1`
/// (docs/architecture.md, "Snapshot identity"), written here from that text.
fn published_digest(files: &Files) -> String {
    let mut text = "zexplore-worktree-1\n".to_owned();
    for (path, bytes) in files {
        text += &format!("file {}  {path}\n", sha256(bytes));
    }
    sha256(text.as_bytes())
}

/// The regular files of a project as they are now.
fn on_disk(project: &Project) -> Files {
    fn add(root: &Path, dir: &Path, files: &mut Files) {
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if entry.file_name() == ".git" {
                continue;
            }
            if entry.file_type().unwrap().is_dir() {
                add(root, &path, files);
            } else {
                let name: Vec<_> = path
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_str().unwrap())
                    .collect();
                files.insert(name.join("/"), fs::read(&path).unwrap());
            }
        }
    }
    let (root, mut files) = (project.root(), Files::new());
    add(&root, &root, &mut files);
    files
}

/// A reader of citations. It opens them only in the snapshot that the result names.
fn reopen(project: &Project, result: &QueryResult) -> Result<Vec<Vec<u8>>, String> {
    let snapshot = result.snapshot.as_ref().ok_or("no snapshot")?;
    let files = on_disk(project);
    if snapshot.rule != "zexplore-worktree-1"
        || snapshot.digest.as_str() != published_digest(&files)
    {
        return Err("stale: these are not the files of the digest".into());
    }
    let cited = citations(result).into_iter();
    cited
        .map(|c| open(&files, c).map(|lines| lines.join(&b'\n')))
        .collect()
}

#[test]
fn exp_plat_003_the_pair_reopens_each_range_against_its_own_digest() {
    let (lf, crlf) = (fixture("python-lines-lf"), fixture("python-lines-crlf"));
    let (a, b) = (&lf.files["app.py"], &crlf.files["app.py"]);
    assert!(!a.contains(&b'\r') && !a.is_ascii() && b.windows(2).any(|two| two == b"\r\n"));
    assert_eq!(logical_lines(a), logical_lines(b));
    let (one, two) = (
        Project::new("lf", &lf.files),
        Project::new("crlf", &crlf.files),
    );
    one.update(&Scope::whole());
    two.update(&Scope::whole());
    let mut compared = 0;
    for request in lf.questions() {
        let (first, second) = (one.ask(&request), two.ask(&request));
        let digest = |r: &QueryResult| r.snapshot.clone().unwrap().digest;
        assert_ne!(digest(&first), digest(&second), "{request}");
        assert_eq!(first.answer, second.answer, "{request}");
        let lines = reopen(&one, &first).unwrap();
        assert_eq!(Ok(&lines), reopen(&two, &second).as_ref(), "{request}");
        compared += lines.len();
        // Neither digest opens the files of the other checkout.
        assert!(
            reopen(&two, &first).is_err() && reopen(&one, &second).is_err(),
            "{request}"
        );
    }
    assert!(compared > 20, "{compared}");
}

#[test]
fn exp_plat_003_a_stale_digest_is_refused() {
    for name in ["python-lines-lf", "python-lines-crlf"] {
        let fixture = fixture(name);
        let project = Project::new(name, &fixture.files);
        project.update(&Scope::whole());
        let request = references("parse_config");
        let old = project.ask(&request);
        assert!(reopen(&project, &old).is_ok(), "{name}");
        // One byte more in the last line. Every cited range still exists.
        let mut bytes = project.read("app.py");
        bytes.push(b'#');
        project.write("app.py", &bytes);
        assert!(
            reopen(&project, &old).unwrap_err().starts_with("stale"),
            "{name}"
        );

        // Before an update the engine cites nothing from the file and says why.
        let between = project.ask(&request);
        assert_eq!(citations(&between), Vec::<&Citation>::new(), "{name}");
        let reasons = &between.completeness.as_ref().unwrap().reasons;
        let stale = Gap::StaleFiles {
            paths: vec!["app.py".into()],
            list_complete: true,
            total: Some(1),
        };
        assert!(reasons.contains(&stale), "{name}: {reasons:?}");

        project.update(&Scope::whole());
        let new = project.ask(&request);
        assert!(reopen(&project, &new).is_ok(), "{name}");
        assert!(reopen(&project, &old).is_err(), "{name}");
    }
}
