//! EXP-COV-001 and EXP-PLAT-001: rebuild a fixture and notice every change.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

use zexplore_eval::corpus::{Report, Status, export, read_manifest, verify};
use zexplore_eval::digest;
use zexplore_eval::host::TempDir;

const LIB: &str = "// caf\u{e9}\r\nfn parse() {}\r\nfn parse_all() { parse() }\r\n";

/// Two similarly named symbols. `parse_all` calls `parse`.
fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    let files = root(&dir).join("files/src");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("lib.rs"), LIB).unwrap();
    std::fs::write(files.join("sp ace.txt"), "x\n").unwrap();
    write(
        &root(&dir),
        "manifest.json",
        &manifest(json!({"type": "embedded", "root": "files"})),
    );
    let site = |line: u32, column: u32, text: &str| json!({"file": "src/lib.rs", "line": line, "column": column, "text": text});
    let symbol = |id: &str, name: &str, line: u32| {
        json!({"id": id, "name": name, "kind": "function", "language": "rust", "file": "src/lib.rs",
            "line": line, "column": 4, "extent": [line, line], "container": null, "requires": "syntax"})
    };
    let labels = json!({
        "schema_version": 1, "corpus": "tiny", "tree_sha256": tree(), "labelling": "exhaustive",
        "derivation": {"method": "source_reading", "author": "test", "date": "2026-12-22"},
        "symbols": [symbol("src/lib.rs#parse", "parse", 2), symbol("src/lib.rs#parse_all", "parse_all", 3)],
        "edges": [{"id": "e1", "kind": "calls", "from": "src/lib.rs#parse_all", "site": site(3, 18, "parse"),
            "resolution": "exact", "to": "src/lib.rs#parse", "requires": "syntax"}],
        "text_matches": [],
        "queries": [{"id": "q1", "operation": "callers", "subject": "src/lib.rs#parse", "depth": 1,
            "expected": {"completeness": "complete", "blockers": [],
                "results": [{"symbol": "src/lib.rs#parse_all", "depth": 1, "certainty": "certain"}]}}]
    });
    write(&root(&dir), "labels.json", &labels);
    dir
}

fn tree() -> String {
    let (a, b) = (digest::sha256(LIB.as_bytes()), digest::sha256(b"x\n"));
    digest::sha256(format!("{a}  src/lib.rs\n{b}  src/sp ace.txt\n").as_bytes())
}

fn manifest(source: Value) -> Value {
    json!({
        "schema_version": 1, "id": "tiny", "description": "d", "requirements": ["EXP-COV-001"],
        "languages": ["rust"], "source": source, "file_count": 2, "tree_sha256": tree(),
        "files": [
            {"path": "src/lib.rs", "bytes": LIB.len(), "sha256": digest::sha256(LIB.as_bytes()),
                "line_endings": "crlf", "language": "rust", "role": "source"},
            {"path": "src/sp ace.txt", "bytes": 2, "sha256": digest::sha256(b"x\n"),
                "line_endings": "lf", "language": null, "role": "other"}
        ],
        "excluded": [],
        "filesystem": {"requires_case_sensitive": false, "requires_unicode_preserving": false,
            "requires_symlinks": false, "longest_path_bytes": 14}
    })
}

fn write(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, value.to_string()).unwrap();
    path
}

/// The fixture's own directory, which must carry its id.
fn root(dir: &TempDir) -> PathBuf {
    dir.path().join("tiny")
}

fn check(dir: &TempDir) -> Report {
    verify(&root(dir).join("manifest.json"), None).unwrap()
}

fn failed(dir: &TempDir, needle: &str) {
    let report = check(dir);
    assert_eq!(report.status, Status::Fail);
    assert!(
        report.problems.iter().any(|p| p.contains(needle)),
        "{:?}",
        report.problems
    );
}

fn edit(dir: &TempDir, file: &str, from: &str, to: &str) {
    let path = root(dir).join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from));
    std::fs::write(path, text.replacen(from, to, 1)).unwrap();
}

#[test]
fn exp_cov_001_rebuilds_the_expected_symbol_set() {
    let report = check(&fixture());
    assert_eq!(report.problems, Vec::<String>::new());
    assert_eq!(report.status, Status::Pass);
    assert_eq!(
        report.symbol_ids,
        ["src/lib.rs#parse", "src/lib.rs#parse_all"]
    );
}

#[test]
fn exp_plat_001_digests_do_not_depend_on_the_host() {
    let report = check(&fixture());
    // Literals, so that a host computing anything else fails.
    assert_eq!(
        report.tree_sha256,
        "cac967d61d9f58a4c2cc83b9477e4d89e7765098a0d54875c6e3b8444f356f1e"
    );
    assert_eq!(
        report.labels_sha256.as_deref(),
        Some("69353ddde45c75054743c6d54753534409b2024e392a0f70e07db9719aec4eab")
    );
}

#[test]
fn exp_cov_001_one_changed_byte_is_detected() {
    let dir = fixture();
    edit(&dir, "files/src/lib.rs", "{}", "{ ");
    failed(&dir, "src/lib.rs: sha256 is");
}

#[test]
fn exp_plat_001_converted_line_endings_are_detected() {
    let dir = fixture();
    edit(&dir, "files/src/lib.rs", "\r\n", "\n");
    failed(&dir, "line endings are mixed");
}

#[test]
fn exp_cov_001_missing_and_extra_files_are_detected() {
    let dir = fixture();
    std::fs::rename(
        root(&dir).join("files/src/sp ace.txt"),
        root(&dir).join("files/extra"),
    )
    .unwrap();
    failed(&dir, "src/sp ace.txt: missing");
    failed(&dir, "extra: not listed");
}

#[test]
fn exp_cov_001_wrong_labels_are_detected() {
    for (from, to, needle) in [
        (
            r#""name":"parse_all""#,
            r#""name":"parse_any""#,
            "is not at",
        ),
        (
            r#""to":"src/lib.rs#parse""#,
            r#""to":"src/lib.rs#parser""#,
            "is not labelled",
        ),
        (
            r#""completeness":"complete""#,
            r#""completeness":"partial""#,
            "the edges give",
        ),
        (
            r#""depth":1,"symbol""#,
            r#""depth":2,"symbol""#,
            "the edges give",
        ),
        (
            r#""id":"e1""#,
            r#""alias":"parse_all","id":"e1""#,
            "alias is not on the line",
        ),
        (r#""tree_sha256":""#, r#""tree_sha256":"0"#, "stale"),
    ] {
        let dir = fixture();
        edit(&dir, "labels.json", from, to);
        failed(&dir, needle);
    }
}

/// EXP-ACC-001: a file's own module has no name in the source. A named one, such as an inline Rust
/// `mod`, is a definition like any other.
#[test]
fn exp_acc_001_a_named_module_is_a_definition() {
    let named = r#""id":"src/lib.rs#parse_all","kind":"module""#;
    let function = r#""id":"src/lib.rs#parse_all","kind":"function""#;
    let dir = fixture();
    edit(&dir, "labels.json", function, named);
    edit(
        &dir,
        "labels.json",
        r#""name":"parse_all""#,
        r#""name":"parse_any""#,
    );
    failed(&dir, "is not at");

    // A function cannot skip that check by taking the id of its file's module.
    let dir = fixture();
    edit(
        &dir,
        "labels.json",
        r#""id":"src/lib.rs#parse_all""#,
        r#""id":"src/lib.rs#""#,
    );
    edit(
        &dir,
        "labels.json",
        r#""name":"parse_all""#,
        r#""name":"parse_any""#,
    );
    failed(&dir, "is not at");

    let query = |results: Value| {
        let dir = fixture();
        edit(&dir, "labels.json", function, named);
        let path = root(&dir).join("labels.json");
        let mut labels: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        // The file's own module has the same name here, and is not in the answer.
        let mut own = labels["symbols"][1].clone();
        own["id"] = json!("src/lib.rs#");
        own["line"] = json!(1);
        own["column"] = json!(1);
        own["extent"] = json!([1, 3]);
        labels["symbols"].as_array_mut().unwrap().push(own);
        labels["queries"] = json!([{"id": "q1", "operation": "definitions", "name": "parse_all",
            "expected": {"completeness": "complete", "blockers": [], "results": results}}]);
        std::fs::write(path, labels.to_string()).unwrap();
        dir
    };
    failed(&query(json!([])), "the edges give");
    let dir = query(json!([{"symbol": "src/lib.rs#parse_all"}]));
    let report = verify(&root(&dir).join("manifest.json"), None).unwrap();
    assert_eq!(report.status, Status::Pass, "{:?}", report.problems);
}

/// EXP-ACC-007 and EXP-COV-003. No open calls anywhere in this fixture.
/// Only parse_all calls parse. An empty answer holds in one direction.
#[test]
fn exp_acc_007_verified_absence_depends_on_the_direction() {
    let dir = fixture();
    let path = root(&dir).join("labels.json");
    let mut labels: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    labels["queries"] = json!([{
        "id": "no-path", "operation": "path",
        "subject": "src/lib.rs#parse", "destination": "src/lib.rs#parse_all",
        "expected": {"completeness": "complete", "blockers": [], "results": []}
    }]);
    std::fs::write(&path, labels.to_string()).unwrap();
    assert_eq!(check(&dir).status, Status::Pass);
    labels["queries"][0]["subject"] = json!("src/lib.rs#parse_all");
    labels["queries"][0]["destination"] = json!("src/lib.rs#parse");
    std::fs::write(&path, labels.to_string()).unwrap();
    failed(&dir, "no-path: the edges give");
    labels["queries"][0]["destination"] = json!("src/lib.rs#absent");
    std::fs::write(&path, labels.to_string()).unwrap();
    failed(&dir, "arguments do not fit");
}

/// The project's own fixtures, checked from this checkout alone.
#[test]
fn exp_plat_001_every_project_fixture_passes() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let mut checked = 0;
    for entry in std::fs::read_dir(fixtures).unwrap() {
        let manifest = entry.unwrap().path().join("manifest.json");
        if manifest.exists() {
            let report = verify(&manifest, None).unwrap();
            // A host that cannot hold a fixture's paths reports Blocked.
            assert_ne!(report.status, Status::Fail, "{:?}", report.problems);
            checked += 1;
        }
    }
    assert!(checked >= 17, "only {checked} fixtures were found");
}

/// EXP-COV-002: a file that was not read or parsed makes every answer partial, also one that no
/// edge blocks. A name in a string or a data file does that only for who uses the symbol.
#[test]
fn exp_cov_002_answers_can_be_partial_without_an_edge() {
    let blocked = |blocker: Value| {
        let dir = fixture();
        let labels = root(&dir).join("labels.json");
        let mut value: Value = serde_json::from_slice(&std::fs::read(&labels).unwrap()).unwrap();
        value["other_blockers"] = json!([blocker]);
        std::fs::write(labels, value.to_string()).unwrap();
        dir
    };
    for (why, file, needle) in [
        ("parse_errors", "src/lib.rs", "the edges give"),
        ("unsupported_file", "src/sp ace.txt", "the edges give"),
        ("parse_errors", "src/sp ace.txt", "does not fit"),
        ("unsupported_file", "src/lib.rs", "does not fit"),
        ("parse_errors", "src/other.rs", "does not fit"),
    ] {
        failed(&blocked(json!({"why": why, "file": file})), needle);
    }
    let site = json!({"file": "src/lib.rs", "line": 3, "column": 18, "text": "parse"});
    failed(
        &blocked(json!({"why": "name_in_string", "site": site})),
        "is no string at",
    );

    let completeness = |name: &str, query: &str| {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
        let labels = std::fs::read(fixtures.join(name).join("labels.json")).unwrap();
        let labels: Value = serde_json::from_slice(&labels).unwrap();
        let queries = labels["queries"].as_array().unwrap();
        let found = queries.iter().find(|q| q["id"] == query);
        found.unwrap()["expected"]["completeness"].clone()
    };
    for (name, query, expected) in [
        ("python-broken-file", "define-absent", "partial"),
        ("python-unsupported-file", "define-absent", "partial"),
        ("python-bindings-and-mentions", "define-start", "complete"),
        (
            "python-bindings-and-mentions",
            "references-start",
            "partial",
        ),
        (
            "python-bindings-and-mentions",
            "references-line-parser",
            "partial",
        ),
        (
            "python-bindings-and-mentions",
            "references-depth",
            "complete",
        ),
    ] {
        assert_eq!(completeness(name, query), expected, "{name} {query}");
    }
}

/// EXP-PLAT-003: the pair holds the same text and the same facts. Only the line endings differ,
/// and with them every digest.
#[test]
fn exp_plat_003_the_line_ending_pair_differs_in_nothing_else() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let read = |name: &str, file: &str| std::fs::read(fixtures.join(name).join(file)).unwrap();
    let json = |name, file| serde_json::from_slice::<Value>(&read(name, file)).unwrap();
    let (lf, crlf) = ("python-lines-lf", "python-lines-crlf");

    let text = String::from_utf8(read(lf, "files/app.py")).unwrap();
    assert!(!text.contains('\r'));
    let converted = text.replace('\n', "\r\n").into_bytes();
    assert_eq!(converted, read(crlf, "files/app.py"));
    let (a, b) = (json(lf, "manifest.json"), json(crlf, "manifest.json"));
    assert_ne!(a["tree_sha256"], b["tree_sha256"]);
    assert_ne!(a["files"][0]["sha256"], b["files"][0]["sha256"]);

    let facts = |name| {
        let mut labels = json(name, "labels.json");
        for own in ["corpus", "tree_sha256"] {
            labels.as_object_mut().unwrap().remove(own).unwrap();
        }
        labels
    };
    assert_eq!(facts(lf), facts(crlf));
    // At least one labelled site has text of more than one byte for each character before it.
    let after_multibyte = |edge: &Value| {
        let line = edge["site"]["line"].as_u64().unwrap() as usize - 1;
        let column = edge["site"]["column"].as_u64().unwrap() as usize - 1;
        !text.lines().nth(line).unwrap()[..column].is_ascii()
    };
    let labels = facts(lf);
    assert!(
        labels["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(after_multibyte)
    );
}

/// Removing the only call would turn "one caller" into a false "no callers".
#[test]
fn exp_cov_001_a_missing_edge_is_detected() {
    let dir = fixture();
    let path = root(&dir).join("labels.json");
    let mut labels: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    labels["edges"] = json!([]);
    labels["queries"][0]["expected"]["results"] = json!([]);
    std::fs::write(path, labels.to_string()).unwrap();
    failed(&dir, "unlabelled parse at src/lib.rs:3:18");
}

#[test]
fn unknown_manifest_fields_and_versions_are_refused() {
    let dir = fixture();
    edit(
        &dir,
        "manifest.json",
        r#""schema_version":1"#,
        r#""schema_version":2"#,
    );
    assert!(verify(&root(&dir).join("manifest.json"), None).is_err());
    let dir = fixture();
    edit(&dir, "manifest.json", r#""id":"#, r#""surprise":1,"id":"#);
    assert!(verify(&root(&dir).join("manifest.json"), None).is_err());
}

/// A git source uses committed bytes even when attributes would rewrite them.
#[test]
fn exp_plat_001_git_source_uses_blob_bytes() {
    let repo = TempDir::new().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=none"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    std::fs::create_dir_all(repo.path().join("sub/src")).unwrap();
    std::fs::write(repo.path().join("sub/src/lib.rs"), LIB).unwrap();
    std::fs::write(repo.path().join("sub/src/sp ace.txt"), "x\n").unwrap();
    git(&["init", "-q"]);
    git(&["add", "."]);
    std::fs::write(
        repo.path().join(".gitattributes"),
        "* text eol=lf export-ignore\n",
    )
    .unwrap();
    git(&["add", ".gitattributes"]);
    git(&["commit", "-qm", "one"]);
    let commit = git(&["rev-parse", "HEAD"]);

    let dir = TempDir::new().unwrap();
    let source = json!({"type": "git", "url": "https://example.invalid/r", "commit": commit,
        "licence": "Apache-2.0", "subdir": "sub"});
    std::fs::create_dir(root(&dir)).unwrap();
    let path = write(&root(&dir), "manifest.json", &manifest(source));
    let report = verify(&path, Some(repo.path())).unwrap();
    assert_eq!(report.problems, Vec::<String>::new());

    let into = dir.path().join("export");
    std::fs::create_dir(&into).unwrap();
    let manifest = read_manifest(&path).unwrap();
    assert_eq!(
        export(&manifest, &root(&dir), Some(repo.path()), &into).unwrap(),
        tree()
    );
    assert_eq!(
        std::fs::read(into.join("src/lib.rs")).unwrap(),
        LIB.as_bytes()
    );
    assert!(!into.join(".git").exists());
}

/// EXP-ACC-003, EXP-COV-003. No fixture has an import as the only use
/// of a function. Check the distinction from references on two small files.
#[test]
fn exp_cov_003_import_alone_allows_verified_empty_callers() {
    use zexplore_eval::labels::{Labels, Source};
    let source = Source {
        id: "import-only",
        tree_sha256: "test",
        files: [
            ("lib.py", b"def parse(): pass\n".as_slice()),
            ("app.py", b"from lib import parse\n".as_slice()),
        ]
        .into(),
        parsed: vec!["lib.py", "app.py"],
    };
    let mut labels = json!({
        "schema_version": 1, "corpus": source.id, "tree_sha256": source.tree_sha256,
        "labelling": "exhaustive",
        "derivation": {"method": "source_reading", "author": "test", "date": "2026-12-26"},
        "symbols": [
            {"id": "lib.py#parse", "name": "parse", "kind": "function", "language": "python",
             "file": "lib.py", "line": 1, "column": 5, "extent": [1,1], "container": null, "requires": "syntax"},
            {"id": "app.py#", "name": "app", "kind": "module", "language": "python",
             "file": "app.py", "line": 1, "column": 1, "extent": [1,1], "container": null, "requires": "syntax"}
        ],
        "edges": [{"id": "e1", "kind": "imports", "from": "app.py#", "to": "lib.py#parse",
                   "site": {"file": "app.py", "line": 1, "column": 17, "text": "parse"},
                   "resolution": "exact", "requires": "syntax"}],
        "text_matches": [],
        "queries": [
            {"id": "uses", "operation": "references", "subject": "lib.py#parse",
             "expected": {"completeness": "complete", "results": [{"edge": "e1"}], "blockers": []}},
            {"id": "calls", "operation": "callers", "subject": "lib.py#parse", "depth": 1,
             "expected": {"completeness": "complete", "results": [], "blockers": []}}
        ]
    });
    let check = |v: &Value| {
        serde_json::from_value::<Labels>(v.clone())
            .unwrap()
            .check(&source)
    };
    assert_eq!(check(&labels), Vec::<String>::new());
    labels["queries"][1]["expected"]["results"] =
        json!([{"symbol": "app.py#", "depth": 1, "certainty": "certain"}]);
    assert!(
        check(&labels)
            .iter()
            .any(|p| p.contains("calls: the edges give"))
    );
}
