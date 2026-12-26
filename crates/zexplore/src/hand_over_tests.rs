//! A query takes the update's check in place of a second one (ZEXP-192). Each test puts its change
//! before the update, or through the hook between the update and the answer, and compares with the
//! answer of the same question when the engine checks the files itself.
use super::*;
use crate::engine::tests::scratch;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What the hook does with the update's check.
type Check = Option<Checked>;

/// The places that use `parse_config` of `src/config.rs` in `rust-similar-names`, apart from the one
/// inside `format!`, which no parser reads. The other function of that name has none of them.
const USES: [&str; 6] = [
    "src/config.rs:11",
    "src/lib.rs:9",
    "src/loader.rs:1",
    "src/loader.rs:26",
    "src/loader.rs:5",
    "src/loader.rs:9",
];

/// `rust-similar-names` as a Git checkout with a built index.
struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(name: &str) -> Project {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (process, number) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = scratch::dir().join(format!("zx-handover-{process}-{number}-{name}"));
        let project = Project(dir);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/fixtures/rust-similar-names/files");
        for file in [
            "Cargo.toml",
            "src/config.rs",
            "src/generated.rs",
            "src/legacy.rs",
        ] {
            project.write(file, fs::read_to_string(fixture.join(file)).unwrap());
        }
        for file in ["src/lib.rs", "src/loader.rs", "src/source.rs"] {
            project.write(file, fs::read_to_string(fixture.join(file)).unwrap());
        }
        project.git(&["init", "-q"]);
        project.git(&["config", "core.autocrlf", "false"]);
        project.commit();
        // On ext4 a file written in the last two seconds is read again by every check, and the first
        // one after that writes its record. So the index is built from files that are older.
        std::thread::sleep(Duration::from_millis(2100));
        // The first question builds the index, and reads and writes every file doing it.
        let (_, handed) = project.ask(&uses(None), |_| ());
        assert!(!handed, "the first build is not handed over");
        project
    }

    fn root(&self) -> PathBuf {
        self.0.join("files")
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn append(&self, path: &str, text: &str) {
        let old = fs::read_to_string(self.root().join(path)).unwrap();
        self.write(path, old + text);
    }

    fn git(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(self.root())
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

    fn commit(&self) {
        self.git(&["add", "--all", "."]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "c"]);
    }

    /// The result without what differs between any two requests, and whether the update's check
    /// was there to hand over. `between` runs after the update. Here no time passes from the
    /// update's check to the query, however slow the machine is, unless `between` says so.
    fn ask_with_grant(
        &self,
        request: &Value,
        grant: Scope,
        between: impl FnOnce(&mut Check),
    ) -> (Value, bool) {
        let launch = Launch {
            root: self.root(),
            index_dir: Some(self.0.join(format!("index-{}", grant.is_whole()))),
            grant,
            max_results: None,
            cancelled: None,
        };
        let until = Instant::now() + Duration::from_secs(60);
        let mut handed = false;
        let hook = |check: &mut Check| {
            handed = check.is_some();
            if let Some(check) = check {
                // A time that is still to come has had nothing pass since.
                check.at = until;
            }
            between(check);
        };
        let input = request.to_string();
        let result = query_with(input.as_bytes(), launch, until, |_| (), hook).unwrap();
        let mut result = serde_json::to_value(result).unwrap();
        result.as_object_mut().unwrap().remove("request_id");
        result.as_object_mut().unwrap().remove("usage");
        (result, handed)
    }

    fn ask(&self, request: &Value, between: impl FnOnce(&mut Check)) -> (Value, bool) {
        self.ask_with_grant(request, Scope::whole(), between)
    }

    /// The answer when the engine checks the files itself, as before ZEXP-192.
    fn checked_again(&self, request: &Value) -> Value {
        self.ask(request, |check| *check = None).0
    }
}

fn question(operation: &str, scope: Option<&[&str]>) -> Value {
    let mut request = json!({"version": 1, "operation": operation,
        "target": {"name": "parse_config", "path": "src/config.rs"}});
    if let Some(scope) = scope {
        request["scope"] = json!(scope);
    }
    request
}

fn uses(scope: Option<&[&str]>) -> Value {
    question("references", scope)
}

/// Where the uses are that a result names.
fn places(result: &Value) -> Vec<String> {
    let sites = result["answer"]["sites"].as_array().unwrap();
    let mut places: Vec<String> = sites
        .iter()
        .map(|site| {
            let citation = &site["citation"];
            let path = citation["path"].as_str().unwrap();
            format!("{path}:{}", citation["lines"]["first"])
        })
        .collect();
    places.sort();
    places
}

/// Whether a result names a use inside the function `late`.
fn names_late(result: &Value) -> bool {
    let sites = result["answer"]["sites"].as_array().unwrap();
    sites.iter().any(|site| site["from"] == "late")
}

fn says(result: &Value, text: &str) -> bool {
    result.to_string().contains(text)
}

const NEW_CALLER: &str = "\npub fn late() -> usize {\n    crate::config::parse_config(\"x\")\n}\n";

#[test]
fn exp_fresh_004_an_unchanged_project_gets_the_same_answers_from_one_check() {
    let project = Project::new("unchanged");
    let search = json!({"version": 1, "operation": "search", "target": {"text": "parse_config"}});
    let requests = [
        uses(None),
        question("definitions", None),
        search,
        question("definitions", Some(&["src/config.rs"])),
        uses(Some(&["src/loader.rs"])),
        uses(Some(&["src"])),
    ];
    for request in &requests {
        let (answer, handed) = project.ask(request, |_| ());
        assert!(handed, "{request}");
        assert_eq!(answer, project.checked_again(request), "{request}");
    }
    let answer = project.ask(&uses(None), |_| ()).0;
    assert_eq!(places(&answer), USES, "{answer}");
    assert_eq!(answer["snapshot"]["uncommitted_changes"], false);
}

#[test]
fn exp_fresh_004_an_update_that_read_a_file_hands_nothing_over() {
    let project = Project::new("edited");
    project.append("src/loader.rs", NEW_CALLER);
    let (answer, handed) = project.ask(&uses(None), |_| ());
    assert!(!handed);
    assert!(names_late(&answer), "{answer}");
    assert_eq!(answer["snapshot"]["uncommitted_changes"], true);
    // The next question finds nothing changed. One of the two after it may still write the record
    // of the edited file, once its time has settled.
    std::thread::sleep(Duration::from_millis(2100));
    project.ask(&uses(None), |_| ());
    let (again, handed) = project.ask(&uses(None), |_| ());
    assert!(handed);
    assert_eq!(again, project.checked_again(&uses(None)));
}

#[test]
fn exp_fresh_005_an_update_that_wrote_new_git_facts_hands_nothing_over() {
    let project = Project::new("committed");
    project.commit();
    let (answer, handed) = project.ask(&uses(None), |_| ());
    assert!(!handed);
    let head = project.git(&["rev-parse", "HEAD"]);
    assert!(says(&answer, &head), "{answer}");
    assert!(project.ask(&uses(None), |_| ()).1);
}

#[test]
fn exp_fresh_004_a_cited_file_that_changes_after_the_update_is_not_cited() {
    let project = Project::new("cited");
    let (answer, handed) = project.ask(&uses(None), |_| {
        project.append("src/loader.rs", "// later\n");
    });
    assert!(handed);
    assert_eq!(places(&answer), USES[..2], "{answer}");
    assert!(says(&answer, "stale_files"), "{answer}");
}

#[test]
fn exp_fresh_004_a_new_file_after_the_update_shows_in_the_next_answer() {
    let project = Project::new("new-file");
    let before = project.ask(&uses(None), |_| ()).0;
    let (answer, handed) = project.ask(&uses(None), |_| {
        project.write("src/late.rs", NEW_CALLER);
    });
    assert!(handed);
    // The answer speaks of the update's check.
    assert_eq!(answer, before);
    assert_ne!(project.ask(&uses(None), |_| ()).0, before);
}

#[test]
fn exp_fresh_005_a_commit_after_the_update_shows_in_the_next_answer() {
    let project = Project::new("late-commit");
    let head = project.git(&["rev-parse", "HEAD"]);
    let (answer, handed) = project.ask(&uses(None), |_| project.commit());
    assert!(handed);
    assert!(says(&answer, &head), "{answer}");
}

#[test]
fn exp_fresh_004_a_wait_after_the_update_leads_to_a_second_check() {
    let project = Project::new("wait");
    let (answer, handed) = project.ask(&uses(None), |check| {
        // As if that long had passed since the update's check.
        let longer = crate::engine::HAND_OVER + Duration::from_millis(1);
        check.as_mut().unwrap().at = Instant::now().checked_sub(longer).unwrap();
        project.write("src/late.rs", NEW_CALLER);
    });
    assert!(handed);
    assert!(says(&answer, "stale_files"), "{answer}");
    assert!(says(&answer, "src/late.rs"), "{answer}");
}

#[test]
fn exp_fresh_004_a_generation_published_after_the_update_is_compared_again() {
    let project = Project::new("published");
    let (answer, handed) = project.ask(&uses(None), |_| {
        project.write("src/late.rs", NEW_CALLER);
        project.append("src/lib.rs", "mod late;\n");
        // Another process updates the same index.
        let other = project.ask(&uses(None), |_| ()).0;
        assert!(names_late(&other), "{other}");
    });
    assert!(handed);
    assert!(!says(&answer, "stale_files"), "{answer}");
    assert!(names_late(&answer), "{answer}");
}

#[test]
fn exp_iso_001_a_narrowed_scope_gets_nothing_from_the_wider_check() {
    let project = Project::new("scope");
    let request = uses(Some(&["src/loader.rs"]));
    let before = project.ask(&request, |_| ()).0;
    // Outside the scope. The pass over the grant is the update's, so it shows next time.
    let (answer, handed) = project.ask(&request, |_| {
        project.write("src/late.rs", NEW_CALLER);
    });
    assert!(handed);
    assert_eq!(answer, before);
    // Inside the scope the files are compared again.
    let project = Project::new("scope-inside");
    let (answer, _) = project.ask(&request, |_| {
        project.append("src/loader.rs", "// later\n");
    });
    assert!(says(&answer, "stale_files"), "{answer}");
}

#[test]
fn exp_iso_001_a_narrowed_grant_gets_nothing_from_outside_it() {
    let project = Project::new("grant");
    let grant = || Scope::paths(&["src/config.rs", "src/loader.rs"]).unwrap();
    let request = uses(None);
    project.ask_with_grant(&request, grant(), |_| ());
    let (before, handed) = project.ask_with_grant(&request, grant(), |_| ());
    assert!(handed);
    project.write("src/late.rs", NEW_CALLER);
    let (answer, handed) = project.ask_with_grant(&request, grant(), |_| {
        project.append("src/legacy.rs", "// later\n");
    });
    assert!(handed);
    assert_eq!(answer, before);
    assert!(!says(&answer, "late"), "{answer}");
}
