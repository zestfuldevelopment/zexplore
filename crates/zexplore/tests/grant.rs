//! EXP-ISO-001 as a caller sees it: an answer under a limited grant is the one that a repository
//! without the withheld files would give. The updater and the resolver build both indexes.
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Scope, Worktree};

#[path = "../../zexplore-index/src/scratch.rs"]
mod scratch;

/// `visible/` calls `hidden/`, and `hidden/` calls back. Each language has a `load` on both sides.
const VISIBLE: [(&str, &str); 7] = [
    (
        "visible/app.py",
        "from hidden.secret_py import load as fetch, only_hidden\nfrom visible.config import load\n\n\n\
         def run(x):\n    return load(x) + fetch(x) + only_hidden(x)\n",
    ),
    ("visible/config.py", "def load(x):\n    return x\n"),
    (
        "visible/app.ts",
        "import { load as fetch, onlyHidden } from \"../hidden/secret\";\nimport { load } from \"./config\";\n\
         export * from \"../hidden/secret\";\n\
         export function run(x: string) { return load(x) + fetch(x) + onlyHidden(x); }\n",
    ),
    (
        "visible/config.ts",
        "export function load(x: string) { return x; }\n",
    ),
    (
        "visible/lib.rs",
        "#[path = \"../hidden/secret.rs\"]\nmod secret;\npub fn load(x: u8) -> u8 {\n    x\n}\n\
         pub fn run(x: u8) -> u8 {\n    load(x) + secret::load(x) + secret::only_hidden(x)\n}\n",
    ),
    ("visible/settings.toml", "entry = \"run\"\n"),
    ("visible/start.sh", "run only_hidden\n"),
];
const HIDDEN: [(&str, &str); 7] = [
    (
        "hidden/secret_py.py",
        "from visible.app import run\nfrom visible.config import load as other\n\n\n\
         def load(x):\n    return other(x)\n\n\ndef only_hidden(x):\n    return run(load(x))\n",
    ),
    ("hidden/__init__.py", ""),
    (
        "hidden/secret.ts",
        "import { run } from \"../visible/app\";\nimport { load as other } from \"../visible/config\";\n\
         export function load(x: string) { return other(x); }\n\
         export function onlyHidden(x: string): string { return run(load(x)); }\n",
    ),
    (
        "hidden/secret.rs",
        "pub fn load(x: u8) -> u8 {\n    crate::load(x)\n}\npub fn only_hidden(x: u8) -> u8 {\n    crate::run(x)\n}\n",
    ),
    ("hidden/data.toml", "entry = \"run load\"\n"),
    ("hidden/start.sh", "run load\n"),
    (
        "tsconfig.json",
        "{\"compilerOptions\": {\"paths\": {\"./config\": [\"./hidden/secret\"]}}}\n",
    ),
];
const NAMES: [&str; 8] = [
    "load",
    "run",
    "fetch",
    "only_hidden",
    "onlyHidden",
    "other",
    "secret",
    "absent",
];

struct Repository(PathBuf);

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Repository {
    fn new(name: &str, files: &[&[(&str, &str)]]) -> Repository {
        let dir = scratch::dir().join(format!("zx-grant-{}-{name}", std::process::id()));
        let root = dir.join("files");
        for (path, text) in files.concat() {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let repository = Repository(dir);
        repository.git(&["init", "-q"]);
        repository.git(&["add", "."]);
        repository.git(&["commit", "-q", "-m", name]);
        repository
    }
    fn git(&self, args: &[&str]) {
        let settings = [
            "user.name=t",
            "user.email=t@example.invalid",
            "core.autocrlf=false",
        ];
        let settings = settings.iter().flat_map(|setting| ["-c", setting]);
        let git = Command::new("git")
            .current_dir(self.0.join("files"))
            .args(settings)
            .args(args)
            .output()
            .unwrap();
        assert!(
            git.status.success(),
            "{}",
            String::from_utf8_lossy(&git.stderr)
        );
    }
    fn worktree(&self, grant: &Scope) -> Worktree {
        Worktree {
            root: self.0.join("files"),
            grant: grant.clone(),
            outer_ignore_rules: String::new(),
        }
    }
    fn updater(&self, grant: &Scope) -> Updater {
        Updater {
            worktree: self.worktree(grant),
            index: self.0.join("index"),
        }
    }
    fn update(&self, grant: &Scope) {
        self.updater(grant).update(Allowed::default()).unwrap();
    }
    /// What a caller with this grant gets for each request, without the time that it took.
    fn answers(&self, grant: &Scope, index_of: &Scope) -> Vec<Value> {
        let engine = Engine {
            worktree: self.worktree(grant),
            index: self.0.join("index"),
            configuration: self.updater(index_of).configuration(),
        };
        let answer = |request: &Value| {
            let request = Request::parse(&request.to_string()).unwrap();
            let result = engine.answer("same".into(), request.accept(grant).unwrap());
            let mut result = serde_json::to_value(result).unwrap();
            result["usage"]["wall_ms"] = json!(null);
            result
        };
        requests().iter().map(answer).collect()
    }
}

fn requests() -> Vec<Value> {
    let mut all = vec![];
    for name in NAMES {
        for operation in ["definitions", "references"] {
            all.push(json!({"version": 1, "operation": operation, "target": {"name": name}}));
        }
        all.push(json!({"version": 1, "operation": "search", "target": {"text": name}}));
        for path in ["visible/app.py", "visible/config.ts", "visible/lib.rs"] {
            all.push(
                json!({"version": 1, "operation": "references", "scope": [path],
                "target": {"name": name}}),
            );
            all.push(json!({"version": 1, "operation": "references",
                "target": {"name": name, "path": path}}));
        }
    }
    all
}

#[test]
fn exp_iso_001_an_answer_is_the_same_as_without_the_withheld_files() {
    let grant = Scope::paths(&["visible"]).unwrap();
    let with = Repository::new("with", &[&VISIBLE, &HIDDEN]);
    let without = Repository::new("without", &[&VISIBLE]);
    scratch::wait_for_file_stamps();

    // An index of everything lies in the same directory. This caller never gets it, also while
    // there is no other.
    with.update(&Scope::whole());
    let no_index = without.answers(&grant, &grant);
    assert_eq!(with.answers(&grant, &grant), no_index);

    with.update(&grant);
    without.update(&grant);
    let (found, expected) = (
        with.answers(&grant, &grant),
        without.answers(&grant, &grant),
    );
    for ((request, found), expected) in requests().iter().zip(&found).zip(&expected) {
        assert_eq!(found, expected, "{request}");
        assert!(!found.to_string().contains("hidden/"), "{request}: {found}");
    }
    assert!(found.iter().zip(&no_index).all(|(a, b)| a != b));

    // From the other index, the import of a hidden function would no longer be unresolved, and that
    // tells the caller that the function exists. So there is no answer from it, nor from one for a
    // part of the grant. The refusal is the same for both and says nothing about either.
    let part = Scope::paths(&["visible/app.py"]).unwrap();
    with.update(&part);
    let refused = with.answers(&grant, &Scope::whole());
    assert_eq!(with.answers(&grant, &part), refused);
    for (request, answer) in requests().iter().zip(&refused) {
        assert_eq!(answer["status"], "failed", "{request}: {answer}");
        assert_eq!(answer["failure"], refused[0]["failure"], "{request}");
        assert_eq!(answer["snapshot"], json!(null), "{request}");
    }
    let text = refused[0]["failure"]["text"].as_str().unwrap();
    let digest = with.updater(&grant).configuration();
    for part in ["visible", "hidden", "index-v", &digest.as_str()[..8]] {
        assert!(!text.contains(part), "{text}");
    }
    // One grant that is written in another way is the same.
    let again = Scope::paths(&["visible/app.py", "visible"]).unwrap();
    assert_eq!(with.answers(&grant, &again), found);
}

/// The launcher's ignore rules decide which files are read, as the grant does.
#[test]
fn exp_iso_001_an_index_for_other_ignore_rules_is_refused() {
    let grant = Scope::paths(&["visible"]).unwrap();
    let repository = Repository::new("rules", &[&VISIBLE]);
    repository.update(&grant);
    let ask = |rules: &str| {
        let mut worktree = repository.worktree(&grant);
        worktree.outer_ignore_rules = rules.into();
        let engine = Engine {
            worktree,
            index: repository.0.join("index"),
            configuration: repository.updater(&grant).configuration(),
        };
        let request = json!({"version": 1, "operation": "search", "target": {"text": "load"}});
        let request = Request::parse(&request.to_string()).unwrap();
        let result = engine.answer("same".into(), request.accept(&grant).unwrap());
        serde_json::to_value(result).unwrap()["status"].clone()
    };
    assert_ne!(ask(""), "failed");
    assert_eq!(ask("config.py\n"), "failed");
}
