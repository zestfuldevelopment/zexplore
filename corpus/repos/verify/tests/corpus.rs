//! EXP-COV-001 and EXP-PLAT-001 against a synthetic repository.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// `parse` and `parse_config` are deliberately similar; only `run` calls `parse`.
const LIB: &[u8] =
    b"def parse(s):\n    return s\n\ndef parse_config(s):\n    return s\n\ndef run():\n    return parse(\"x\")\n";
const CRLF: &[u8] = b"a\r\nb\r\n";

fn git(dir: &Path, args: &[&str]) -> String {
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

fn put(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn get(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

struct Fixture {
    root: PathBuf,
    cache: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&base);
        let (source, root) = (base.join("source"), base.join("root"));
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("lib.py"), LIB).unwrap();
        fs::write(source.join("win.txt"), CRLF).unwrap();
        fs::write(source.join("LICENSE"), "synthetic\n").unwrap();
        git(&source, &["init", "-q"]);
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-qm", "fixture"]);
        let commit = git(&source, &["rev-parse", "HEAD"]);
        put(
            &root.join("corpus/repos/demo/manifest.json"),
            &json!({"schema_version": 1, "id": "demo",
                    "source": {"type": "git", "url": source.to_str().unwrap(),
                               "commit": commit, "licence": "Apache-2.0"}}),
        );
        put(
            &root.join("corpus/repos/selection.json"),
            &json!({"repositories": [{"id": "demo", "primary_language": "python"}]}),
        );
        let fixture = Fixture {
            root,
            cache: base.join("cache"),
        };
        // The digest is defined over blob bytes, so it is computable here.
        let listing: String = [
            ("LICENSE", b"synthetic\n".as_slice()),
            ("lib.py", LIB),
            ("win.txt", CRLF),
        ]
        .iter()
        .map(|(p, b)| format!("{}  {p}\n", zexplore_corpus::hex(b)))
        .collect();
        put(
            &fixture.questions(),
            &json!({"schema_version": 1, "corpus": "demo", "canary": "zxcanary-demo",
                    "tree_sha256": zexplore_corpus::hex(listing.as_bytes()),
                    "questions": [
                      {"id": "demo-1", "class": "direct_lookup", "set": "study", "prompt": "Where is parse?",
                       "expected": {"decidable": true, "answer": "lib.py line 1", "required_facts": ["line 1"],
                         "citations": [{"file": "lib.py", "lines": [1, 2], "anchor": "def parse("}]}},
                      {"id": "demo-2", "class": "absent", "set": "study", "prompt": "Where is parse_args?",
                       "expected": {"decidable": true, "answer": "It does not exist.", "required_facts": ["not found"],
                         "citations": [], "absent_names": ["parse_args"]}}]}),
        );
        fixture
    }

    fn questions(&self) -> PathBuf {
        self.root.join("corpus/questions/demo.json")
    }

    fn run(&self, write: bool) -> Vec<String> {
        zexplore_corpus::run(&self.root, &self.cache, write).unwrap()
    }

    fn edit(&self, change: impl FnOnce(&mut Value)) {
        let mut value = get(&self.questions());
        change(&mut value);
        put(&self.questions(), &value);
    }
}

#[test]
fn exp_cov_001_rebuild_matches_the_manifest() {
    let f = Fixture::new("rebuild");
    assert_eq!(f.run(true), Vec::<String>::new());
    assert_eq!(f.run(false), Vec::<String>::new());
    let manifest = get(&f.root.join("corpus/repos/demo/manifest.json"));
    assert_eq!(manifest["file_count"], 3);
    assert_eq!(manifest["tree_sha256"], get(&f.questions())["tree_sha256"]);
}

#[test]
fn exp_cov_001_editing_a_label_or_unsupported_marker_fails() {
    let f = Fixture::new("lock");
    f.run(true);
    f.edit(|q| {
        q["questions"][0]["expected"]["decidable"] = json!(false);
        q["questions"][0]["expected"]["undecidable_reason"] = json!("changed");
    });
    assert_eq!(
        f.run(false),
        ["corpus.lock.json does not match the corpus files"]
    );
}

#[test]
fn exp_cov_001_bad_evidence_is_rejected() {
    let f = Fixture::new("evidence");
    f.edit(|q| {
        q["questions"][0]["expected"]["citations"] = json!([
            {"file": "lib.py", "lines": [1, 99]},
            {"file": "lib.py", "lines": [4, 5], "anchor": "def parse("},
            {"file": "gone.py", "lines": [1, 1]}]);
        q["questions"][1]["expected"]["absent_names"] = json!(["parse_config"]);
    });
    let errors = f.run(true).join("\n");
    for expected in [
        "outside its 8 lines",
        "does not contain",
        "not in the snapshot",
        "declared absent but occurs in lib.py",
    ] {
        assert!(errors.contains(expected), "{expected}: {errors}");
    }
}

#[test]
fn exp_plat_001_export_reproduces_blob_bytes() {
    let f = Fixture::new("export");
    f.run(true);
    let dest = f.cache.join("out");
    zexplore_corpus::export(&f.root, &f.cache, "demo", &dest).unwrap();
    assert_eq!(fs::read(dest.join("win.txt")).unwrap(), CRLF);
    assert!(!dest.join(".git").exists());
}

#[test]
fn exp_cov_001_ranks_and_canaries_are_enforced() {
    let f = Fixture::new("rank");
    f.run(true);
    assert_eq!(get(&f.questions())["questions"][0]["rank"], 1);
    f.edit(|q| {
        q["questions"][0]["rank"] = json!(2);
        q["canary"] = json!("");
    });
    let errors = f.run(false).join("\n");
    for expected in ["not at its fixed rank", "canary is missing or reused"] {
        assert!(errors.contains(expected), "{expected}: {errors}");
    }
}

#[test]
fn exp_cov_001_freeze_digest_follows_instructions() {
    let f = Fixture::new("freeze");
    f.run(true);
    let grading = f.root.join("grading.md");
    let digest = |text: &str| {
        fs::write(&grading, text).unwrap();
        zexplore_corpus::freeze_digest(&f.root, &["grading.md".into()]).unwrap()
    };
    assert_ne!(digest("strict"), digest("lenient"));
}

#[test]
fn exp_eval_001_freeze_digest_follows_labels_and_markers() {
    let f = Fixture::new("freeze-labels");
    f.run(true);
    fs::write(f.root.join("grading.md"), "strict").unwrap();
    let digest = || zexplore_corpus::freeze_digest(&f.root, &["grading.md".into()]).unwrap();
    let original = fs::read(f.questions()).unwrap();
    let before = digest();
    let changes: [fn(&mut Value); 2] = [
        |q| q["questions"][0]["expected"]["answer"] = json!("changed"),
        |q| q["questions"][0]["expected"]["decidable"] = json!(false),
    ];
    for change in changes {
        f.edit(change);
        assert_ne!(digest(), before);
        fs::write(f.questions(), &original).unwrap();
    }
    assert_eq!(digest(), before);
}

#[test]
fn exp_perf_001_a_corpus_too_small_for_the_rule_gives_no_list() {
    let f = Fixture::new("queries");
    f.run(true);
    assert!(zexplore_corpus::queries(&f.root, &f.cache)
        .unwrap_err()
        .contains("too few names"));
}
