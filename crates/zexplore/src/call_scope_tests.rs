//! EXP-ACC-003, EXP-COV-002, EXP-ISO-001. A complete single-file
//! search must agree with the whole grant restricted to that file.
use super::*;
use sha2::{Digest, Sha256};

const OPEN: &[(&str, &str)] = &[
    (
        "a.py",
        "from b import g\nclass A:\n    def parse(self): pass\ndef h(): g(A())\n",
    ),
    ("b.py", "def g(x): x.parse()\n"),
];

#[test]
fn exp_cov_002_open_intermediate_caller_can_lead_back_into_scope() {
    let p = resolved("open", OPEN);
    let all = ask(&p, references("parse"), 1);
    assert_eq!(unresolved(&all), (vec!["b.py:1:13".into()], 1));
    let req = with(references("parse"), "scope", json!(["a.py"]));
    assert_eq!(ask(&p, req.clone(), 1).status, Status::Complete);
    let two = ask(&p, req, 2);
    assert!(hits(&two).is_empty());
    assert_eq!(two.status, Status::Partial);
    assert_eq!(codes(&two), ["outside_scope"]);
    assert_eq!(outside_scope(&two), (&[][..], 1));
    assert!(!serde_json::to_string(&two).unwrap().contains("b.py"));
    check_empty(&two);
}

type QueryFn = fn(&Project, Value, u64) -> QueryResult;

#[derive(Default)]
struct Checks {
    count: usize,
    complete: [usize; 3],
    direct: Sha256,
    failures: Vec<String>,
}

impl Checks {
    fn subject(
        &mut self,
        query: QueryFn,
        p: &mut Project,
        name: &str,
        subject: &str,
        files: &[&str],
    ) {
        let key = target(&json!(subject));
        let req = in_file(name, &key.path);
        p.engine.only_definition = Some(key.clone());
        let whole = [1, 2, 3].map(|d| query(p, req.clone(), d));
        for &file in files {
            self.count += 1;
            // An out-of-scope subject must go through the ordinary lookup.
            p.engine.only_definition = (file == key.path).then(|| key.clone());
            let narrow = with(req.clone(), "scope", json!([file]));
            for (i, all) in whole.iter().enumerate() {
                let depth = i as u64 + 1;
                let mut one = query(p, narrow.clone(), depth);
                if i == 0 {
                    one.usage.wall_ms = None;
                    self.direct.update(serde_json::to_vec(&one).unwrap());
                }
                if one.status != Status::Complete {
                    continue;
                }
                self.complete[i] += 1;
                let agrees = match one.answer.as_ref().unwrap() {
                    Answer::Callers { .. } => {
                        // At depth d-1 an outside caller can still lead back.
                        let expected = hits(all).iter().filter(|h| h.symbol.citation.path == file);
                        hits(&one).iter().eq(expected)
                            && (i == 0 || whole[i - 1].status == Status::Complete)
                    }
                    Answer::Callees { .. } => {
                        // Even at the last step a crossing call or an open
                        // call of an expanded symbol precludes completeness.
                        hits(&one) == hits(all)
                            && whole[..=i].iter().all(|r| accounted_for(r, file))
                    }
                    _ => unreachable!(),
                };
                if !agrees {
                    self.failures
                        .push(format!("{subject} in {file} at depth {depth}"));
                }
            }
        }
        p.engine.only_definition = None;
    }
}

/// Rule 2 checks files in the requested scope. A wider search can
/// report problems with other files. Require every such file to be
/// accounted for, and reject any gap about a symbol or call site.
fn accounted_for(result: &QueryResult, file: &str) -> bool {
    if result.status == Status::Complete {
        return true;
    }
    let reasons = gaps(result);
    !reasons.is_empty()
        && reasons.iter().all(|reason| match reason {
            Gap::ParseErrors { paths, total } => {
                *total > 0 && *total == paths.len() as u64 && paths.iter().all(|p| p != file)
            }
            Gap::UnsupportedFiles { files, total, .. } => {
                *total > 0 && *total == files.len() as u64 && files.iter().all(|f| f.path != file)
            }
            _ => false,
        })
}

#[test]
fn exp_cov_002_complete_single_file_callers_agree_with_the_grant() {
    check_scopes(ask);
}

#[test]
fn exp_cov_002_complete_single_file_callees_agree_with_the_grant() {
    check_scopes(callees::outgoing);
}

fn check_scopes(query: QueryFn) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let read = |path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let mut folders: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    folders.sort();
    assert_eq!(folders.len(), 20);
    let mut checks = Checks::default();
    for folder in folders {
        let labels = read(folder.join("labels.json"));
        let manifest = read(folder.join("manifest.json"));
        let mut p = Project::empty(labels["corpus"].as_str().unwrap());
        let files: Vec<_> = list(&manifest, "files")
            .iter()
            .map(|f| f["path"].as_str().unwrap())
            .collect();
        for path in &files {
            p.write(path, fs::read(folder.join("files").join(path)).unwrap());
        }
        p.update();
        for s in list(&labels, "symbols") {
            checks.subject(
                query,
                &mut p,
                s["name"].as_str().unwrap(),
                s["id"].as_str().unwrap(),
                &files,
            );
        }
    }
    for (files, subject) in [
        (OPEN, "a.py#A.parse"),
        (
            &[
                ("a.py", "def parse(): pass\nfrom b import g\ndef h(): g()\n"),
                ("b.py", "from a import parse\ndef g(): parse()\n"),
            ],
            "a.py#parse",
        ),
        (
            &[
                ("a.py", "def parse(): pass\n"),
                (
                    "b.py",
                    "from a import parse\nsaved = parse\ndef g(x): x()\n",
                ),
            ],
            "a.py#parse",
        ),
    ] {
        let mut p = resolved("chain", files);
        checks.subject(query, &mut p, "parse", subject, &["a.py", "b.py"]);
        checks.subject(query, &mut p, "g", "b.py#g", &["a.py", "b.py"]);
    }
    eprintln!(
        "{} single-file requests per depth, complete {:?}, depth-one digest {:x}",
        checks.count,
        checks.complete,
        checks.direct.finalize()
    );
    assert!(checks.complete.iter().all(|n| *n > 0));
    assert!(
        checks.failures.is_empty(),
        "{} counterexamples: {:?}",
        checks.failures.len(),
        checks.failures
    );
}

/// EXP-COV-002. The first page can contain only local gaps. Later
/// sites must still count without revealing their file.
#[test]
fn exp_cov_002_the_list_limit_does_not_hide_outside_sites() {
    let mut source = String::from("class A:\n    def parse(self): pass\ndef h(x):\n");
    source.push_str(&"    x.parse()\n".repeat(LISTED));
    let other = format!("def g(x):\n{}", "    x.parse()\n".repeat(LISTED + 2));
    let p = resolved("outside-many", &[("a.py", &source), ("b.py", &other)]);
    let scope = with(references("parse"), "scope", json!(["a.py"]));
    let two = ask(&p, scope, 2);
    assert_eq!(codes(&two), ["unresolved_sites", "outside_scope"]);
    assert_eq!(unresolved(&two).1, LISTED as u64);
    assert_eq!(outside_scope(&two), (&[][..], (LISTED + 2) as u64));
    assert!(!serde_json::to_string(&two).unwrap().contains("b.py"));
}
