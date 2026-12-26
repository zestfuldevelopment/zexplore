//! EXP-PERF-001 (ZEXP-163): a question parses no file that is as indexed. It takes the written
//! places, the facts and the default exports from the index. The count of parser calls is the
//! process's own, so this file has one test and no other.
use std::fs;
use std::num::NonZeroU64;
use zexplore::engine::Engine;
use zexplore::request::{Accepted, Query, Request};
use zexplore::result::QueryResult;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Scope, Worktree};
use zexplore_syntax::lang::parses;

#[path = "../../zexplore-index/src/scratch.rs"]
mod scratch;

/// Two functions called `load` and two called `parse`, one of them in a namespace that its file
/// exports by default, and a use of each outside `src`.
const FILES: [(&str, &str); 7] = [
    (
        "src/config.py",
        "def parse(text):\n    return text\n\n\ndef load(path):\n    return parse(path)\n",
    ),
    (
        "src/main.py",
        "from config import load\n\n\ndef run():\n    return load(\"parse\")\n",
    ),
    (
        "src/tools.ts",
        "namespace Tools {\n  export function parse(text: string) {\n    return text;\n  }\n  \
         export function load() {\n    return parse(\"load\");\n  }\n}\nexport default Tools;\n",
    ),
    (
        "src/use.ts",
        "export async function run() {\n  (await import('./tools')).default.load();\n}\n",
    ),
    (
        "outside/again.py",
        "from config import load as again\n\nagain(1)\n",
    ),
    (
        "outside/reader.ts",
        "import tools from '../src/tools';\ntools.parse('x');\n",
    ),
    ("notes.md", "parse and load\n"),
];

fn typed(query: Query, scope: Option<&str>) -> Accepted {
    let request = r#"{"version":1,"operation":"definitions","target":{"name":"x"}}"#;
    let request = Request::parse(request).unwrap();
    let mut accepted = request.accept(&Scope::whole()).unwrap();
    accepted.query = query;
    accepted.scope = scope.map(|scope| vec![scope.to_owned()]);
    accepted
}

#[test]
fn exp_perf_001_a_question_parses_no_file_that_is_as_indexed() {
    let dir = scratch::dir().join(format!("zx-no-parse-{}", std::process::id()));
    for (path, text) in FILES {
        let path = dir.join("files").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let worktree = || Worktree {
        root: dir.join("files"),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let updater = Updater {
        worktree: worktree(),
        index: dir.join("index"),
    };
    updater.update(Allowed::default()).unwrap();
    let engine = Engine {
        worktree: worktree(),
        index: dir.join("index"),
        configuration: updater.configuration(),
    };
    let ask = |query: Query, scope: Option<&str>| -> QueryResult {
        engine.answer("p".into(), typed(query, scope))
    };
    let depth = NonZeroU64::new(2).unwrap();
    let built = parses();
    assert!(built > 0);
    let mut listed = 0;
    for name in ["load", "parse"] {
        for scope in [None, Some("src")] {
            let name = || name.to_owned();
            for query in [
                Query::Definitions {
                    name: name(),
                    path: None,
                },
                Query::References {
                    name: name(),
                    path: None,
                },
                Query::References {
                    name: name(),
                    path: Some("src/config.py".into()),
                },
                Query::References {
                    name: name(),
                    path: Some("src/tools.ts".into()),
                },
                Query::Callers {
                    name: name(),
                    path: Some("src/config.py".into()),
                    depth,
                },
                Query::Callees {
                    name: name(),
                    path: Some("src/config.py".into()),
                    depth,
                },
                Query::Search { text: name() },
            ] {
                let result = ask(query.clone(), scope);
                assert!(result.answer.is_some(), "{query:?}: {result:?}");
                let json = serde_json::to_string(&result.answer).unwrap();
                listed += json.matches("src/").count();
                assert_eq!(parses(), built, "{query:?} in {scope:?}");
            }
        }
    }
    // The answers have places, so the questions went through the files.
    assert!(listed > 20, "{listed}");
    fs::remove_dir_all(&dir).unwrap();
}
