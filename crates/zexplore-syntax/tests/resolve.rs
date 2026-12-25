//! The resolver against the labelled fixtures: ZEXP-62. EXP-ACC-001, EXP-ACC-002 and
//! EXP-ACC-006.
//!
//! Edges are graded by "Grading" in docs/design/graph-semantics.md. A tool's target is matched
//! to a label by the position of its name, never by the text of its ID.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::{Memory, files_below};
use serde_json::Value;
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{FileFacts, Position, SymbolKind};
use zexplore_syntax::resolve::{Key, Resolved, resolve};

const FIXTURES: [&str; 16] = [
    "python-bindings-and-mentions",
    "python-broken-file",
    "python-lines-crlf",
    "python-lines-lf",
    "python-members",
    "python-renamed-value",
    "python-similar-names",
    "python-unknown-empty",
    "python-unsupported-file",
    "rust-paths-and-patterns",
    "rust-similar-names",
    "typescript-access-forms",
    "typescript-members",
    "typescript-similar-names",
    "typescript-star-exports",
    "typescript-typed-values",
];

/// Labels that the resolver does not find yet, and the ticket that changes that. The engine
/// changes and not the label, so this list only gets shorter. It is empty before the engine is
/// frozen for the accuracy sample.
const KNOWN_FAILURES: [(&str, &str); 0] = [];

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

fn json(path: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn position(v: &Value) -> Position {
    Position {
        line: v["line"].as_u64().unwrap() as u32,
        column: v["column"].as_u64().unwrap() as u32,
    }
}

type Place = (String, Position);

fn kind_name(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Calls => "calls",
        EdgeKind::References => "references",
        EdgeKind::Imports => "imports",
        EdgeKind::ReExports => "re_exports",
        EdgeKind::Implements => "implements",
        EdgeKind::Overrides => "overrides",
    }
}

/// Where the target's name is, and whether it is a module.
fn place_of(project: &Memory, target: &Target) -> (Place, bool) {
    let facts = &project.facts[&target.path];
    if target.qualified_name.is_empty() {
        let at = Position { line: 1, column: 1 };
        return ((target.path.clone(), at), true);
    }
    let definition = facts
        .definitions
        .iter()
        .find(|d| d.qualified_name == target.qualified_name)
        .unwrap_or_else(|| panic!("no such target: {target:?}"));
    let module = definition.kind == SymbolKind::Module;
    ((target.path.clone(), definition.name.at), module)
}

fn targets(edge: &Edge) -> Vec<&Target> {
    match &edge.outcome {
        Outcome::Exact { to } => vec![to],
        Outcome::Dispatch { to, candidates, .. } => std::iter::once(to).chain(candidates).collect(),
        Outcome::Unresolved { candidates, .. } => candidates.iter().collect(),
        Outcome::External => Vec::new(),
    }
}

/// The edge's one target, if it claims one.
fn claimed(edge: &Edge) -> Option<&Target> {
    match &edge.outcome {
        Outcome::Exact { to } | Outcome::Dispatch { to, .. } => Some(to),
        _ => None,
    }
}

fn shown(path: &str, edge: &Edge) -> String {
    let name = &edge.name;
    format!(
        "{path}:{}:{} {} {} {:?} {}",
        name.at.line,
        name.at.column,
        name.text,
        kind_name(edge.kind),
        edge.class,
        match &edge.outcome {
            Outcome::Exact { to } => format!("-> {}#{}", to.path, to.qualified_name),
            Outcome::Dispatch { to, .. } => format!("~> {}#{}", to.path, to.qualified_name),
            Outcome::External => "external".into(),
            Outcome::Unresolved { reason, .. } => format!("unresolved {reason:?}"),
        }
    )
}

#[derive(Default)]
struct Grade {
    correct: u32,
    inferred: Vec<String>,
    disclosed: Vec<String>,
    silent: Vec<String>,
    wrong: Vec<String>,
    overclaimed: Vec<String>,
}

fn grade(root: &Path, grade: &mut Grade) {
    let fixture = root.file_name().unwrap().to_str().unwrap();
    let labels = json(root.join("labels.json"));
    let project = Memory::read(&files_below(&root.join("files")));
    let resolved = resolve(&project);

    // Where each labelled symbol's name is.
    let symbols: BTreeMap<&str, Place> = labels["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (text(&s["id"]), (text(&s["file"]).into(), position(s))))
        .collect();
    let at_site: BTreeMap<Place, Vec<&Edge>> = resolved
        .iter()
        .flat_map(|(path, r)| r.edges.iter().map(move |e| ((path.clone(), e.name.at), e)))
        .fold(BTreeMap::new(), |mut map, (place, edge)| {
            map.entry(place).or_default().push(edge);
            map
        });
    let mut labelled: BTreeSet<(Place, &str)> = BTreeSet::new();
    let mut alias_tokens: BTreeMap<Place, Place> = BTreeMap::new();

    for label in labels["edges"].as_array().unwrap() {
        let site = &label["site"];
        let place: Place = (text(&site["file"]).into(), position(site));
        let kind = text(&label["kind"]);
        let id = format!("{fixture} {}", text(&label["id"]));
        labelled.insert((place.clone(), kind));
        let to = label["to"].as_str().map(|to| symbols[to].clone());
        let candidates: Vec<&Place> = label["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| &symbols[text(c)])
            .collect();
        if let (Some(alias), Some(to)) = (label["alias"].as_str(), &to) {
            let source = &project.sources[&place.0];
            let line = source.split(|b| *b == b'\n').nth(place.1.line as usize - 1);
            let line = String::from_utf8_lossy(line.unwrap());
            let after = place.1.column as usize - 1 + text(&site["text"]).len();
            // An alias that is the site's own token has no second one.
            if let Some(found) = line[after..].find(alias) {
                let column = (after + found) as u32 + 1;
                let at = Position {
                    line: place.1.line,
                    column,
                };
                alias_tokens.insert((place.0.clone(), at), to.clone());
            }
        }
        let here: Vec<&Edge> = at_site
            .get(&place)
            .into_iter()
            .flatten()
            .copied()
            .filter(|e| kind_name(e.kind) == kind)
            .collect();
        let types = text(&label["requires"]) != "syntax";
        let resolution = text(&label["resolution"]);
        let mut found = false;
        for edge in &here {
            for target in targets(edge) {
                let at = place_of(&project, target).0;
                let declared = matches!(resolution, "exact" | "dispatch");
                if Some(&at) != to.as_ref() && !candidates.contains(&&at) {
                    grade.wrong.push(format!("{id}: {}", shown(&place.0, edge)));
                } else if declared && claimed(edge) == Some(target) && Some(&at) == to.as_ref() {
                    found = true;
                    match edge.class {
                        EvidenceClass::Inferred => grade.inferred.push(id.clone()),
                        _ if types => grade.overclaimed.push(id.clone()),
                        _ => grade.correct += 1,
                    }
                }
            }
            if resolution == "unresolvable" {
                match (&edge.outcome, claimed(edge)) {
                    (Outcome::Unresolved { .. }, _) => {
                        found = true;
                        grade.correct += 1;
                    }
                    (_, Some(_)) if edge.class != EvidenceClass::Inferred => {
                        grade.wrong.push(format!("{id}: {}", shown(&place.0, edge)));
                    }
                    _ => {}
                }
            }
        }
        // An `external` label has no target that could be missing. A target in the snapshot is
        // wrong there, which the loop above notices.
        if !found && resolution != "external" {
            let disclosed = here
                .iter()
                .any(|e| matches!(e.outcome, Outcome::Unresolved { .. }));
            match disclosed {
                true => grade.disclosed.push(id),
                false => grade.silent.push(id),
            }
        }
    }

    // Every labelling here is exhaustive: a target anywhere else is a false positive.
    for (place, edges) in &at_site {
        for edge in edges {
            if labelled.contains(&(place.clone(), kind_name(edge.kind))) {
                continue;
            }
            let Some(target) = claimed(edge) else {
                continue;
            };
            let (at, module) = place_of(&project, target);
            if !module && alias_tokens.get(place) != Some(&at) {
                grade
                    .wrong
                    .push(format!("{fixture} unlabelled: {}", shown(&place.0, edge)));
            }
        }
    }
    // A name in a comment, a string or a hidden local has no edge of any kind.
    for matched in labels["text_matches"].as_array().unwrap() {
        let site = &matched["site"];
        let place: Place = (text(&site["file"]).into(), position(site));
        for edge in at_site.get(&place).into_iter().flatten() {
            grade
                .wrong
                .push(format!("{fixture} text match: {}", shown(&place.0, edge)));
        }
    }
}

#[test]
fn exp_acc_001_the_fixtures_have_no_wrong_and_no_overclaimed_edge() {
    let mut all = Grade::default();
    for fixture in FIXTURES {
        grade(&corpus().join(fixture), &mut all);
    }
    println!("correct {}", all.correct);
    println!("inferred {:?}", all.inferred);
    println!("missed, disclosed {:?}", all.disclosed);
    println!("missed, silent {:?}", all.silent);
    let known: BTreeSet<&str> = KNOWN_FAILURES.iter().map(|(id, _)| *id).collect();
    // A site that names two targets shows up as wrong too.
    let id = |wrong: &String| wrong.split(": ").next().unwrap().to_owned();
    all.wrong
        .retain(|wrong| !known.contains(id(wrong).as_str()));
    assert_eq!(all.wrong, [""; 0]);
    assert_eq!(all.overclaimed, [""; 0]);
    // Only what the floors let through may be missing or merely `inferred`: every one of these
    // needs types or macro expansion (corpus/fixtures/floors.json).
    let floors = json(corpus().join("floors.json"));
    let may: BTreeSet<String> = floors["languages"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|l| l["references"]["may_be_missed"].as_array().unwrap())
        .map(|v| text(v).replace(':', ""))
        .collect();
    let missing = all.inferred.iter().chain(&all.disclosed).chain(&all.silent);
    let missing: BTreeSet<&str> = missing.map(String::as_str).collect();
    for id in &missing {
        assert!(
            may.contains(*id) || known.contains(id),
            "{id} is labelled syntax"
        );
    }
    for id in known {
        assert!(
            missing.contains(id),
            "{id} is found now, so take it off the list"
        );
    }
}

#[test]
fn exp_acc_006_every_edge_has_the_class_that_its_outcome_allows() {
    for fixture in FIXTURES {
        let root = corpus().join(fixture).join("files");
        let project = Memory::read(&files_below(&root));
        for (path, resolved) in resolve(&project) {
            for edge in &resolved.edges {
                let unresolved = matches!(edge.outcome, Outcome::Unresolved { .. });
                assert_eq!(
                    edge.class == EvidenceClass::Unresolved,
                    unresolved,
                    "{}",
                    shown(&path, edge)
                );
                assert_ne!(edge.class, EvidenceClass::CompilerConfirmed);
            }
        }
    }
}

fn edges(resolved: &BTreeMap<String, Resolved>) -> Vec<String> {
    resolved
        .iter()
        .flat_map(|(path, r)| r.edges.iter().map(move |e| shown(path, e)))
        .collect()
}

#[test]
fn exp_det_001_the_order_of_the_files_changes_nothing() {
    for fixture in FIXTURES {
        let root = corpus().join(fixture).join("files");
        let mut project = Memory::read(&files_below(&root));
        let first = resolve(&project);
        assert!(!edges(&first).is_empty(), "{fixture}");
        for turn in 1..project.order.len() {
            project.order.rotate_left(1);
            project.order.swap(0, turn);
            assert_eq!(resolve(&project), first, "{fixture}");
        }
    }
}

#[test]
fn exp_acc_001_a_lookup_is_recorded_for_the_site_that_made_it() {
    let project = Memory::read(&files_below(&corpus().join("rust-similar-names/files")));
    let resolved = resolve(&project);
    let loader = &resolved["src/loader.rs"];
    for edge in &loader.edges {
        // Computed and indirect calls, and fields by name alone, look nothing up.
        let looked = loader.lookups.values().any(|at| at.contains(&edge.name.at));
        assert!(
            looked || edge.class == EvidenceClass::Unresolved,
            "{edge:?}"
        );
    }
    assert!(!loader.lookups.is_empty());
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

#[test]
fn exp_acc_001_path_aliases_and_package_names_reach_the_right_function() {
    let mut all = Grade::default();
    grade(&data("typescript-aliases"), &mut all);
    assert_eq!(all.wrong, [""; 0]);
    assert_eq!(all.disclosed, [""; 0]);
    assert_eq!(all.silent, [""; 0]);
    // The two that only a convention reaches.
    assert_eq!(
        all.inferred,
        ["typescript-aliases e9", "typescript-aliases e10"]
    );
    // The package that is not in the snapshot reaches neither function.
    let project = Memory::read(&files_below(&data("typescript-aliases").join("files")));
    let resolved = resolve(&project);
    let outside = &resolved["packages/app/src/outside.ts"].edges;
    assert_eq!(outside.len(), 2);
    assert!(outside.iter().all(|e| e.outcome == Outcome::External));
    // What was read to find the modules is recorded, for the configuration digest.
    let load = &resolved["packages/app/src/load.ts"].lookups;
    for read in ["packages/app/tsconfig.json", "tsconfig.base.json"] {
        assert!(load.contains_key(&Key::File(read.into())), "{read}");
    }
}

/// The edges of one file as short lines.
fn of(files: &[(&str, &str)], path: &str) -> Vec<String> {
    let resolved = resolve(&Memory::of(files));
    resolved[path]
        .edges
        .iter()
        .map(|e| {
            let shown = shown(path, e);
            shown.split_once(' ').unwrap().1.to_string()
        })
        .collect()
}

#[test]
fn exp_acc_001_two_declarations_of_one_name_give_no_edge() {
    let python =
        "if x:\n    def read():\n        pass\nelse:\n    def read():\n        pass\nread()\n";
    assert_eq!(
        of(&[("a.py", python)], "a.py"),
        ["read calls Unresolved unresolved Ambiguous"]
    );
    let rust = "#[cfg(unix)]\nfn read() {}\n#[cfg(windows)]\nfn read() {}\nfn f() { read(); }\n";
    assert_eq!(
        of(&[("src/lib.rs", rust)], "src/lib.rs"),
        ["read calls Unresolved unresolved Ambiguous"]
    );
}

#[test]
fn exp_acc_001_globs_and_reexports_that_go_round_end() {
    let typescript = [
        (
            "a.ts",
            "export * from './b';\nexport { x as y } from './b';\n",
        ),
        (
            "b.ts",
            "export * from './a';\nexport { y as x } from './a';\n",
        ),
        ("c.ts", "import { x, z } from './a';\nx(); z();\n"),
    ];
    assert_eq!(
        of(&typescript, "c.ts"),
        [
            "x imports Unresolved unresolved NotFound",
            "z imports Unresolved unresolved NotFound",
            "x calls Unresolved unresolved NotFound",
            "z calls Unresolved unresolved NotFound",
        ]
    );
    let python = [
        ("p/__init__.py", "from .a import *\n"),
        ("p/a.py", "from .b import *\n"),
        (
            "p/b.py",
            "from .a import *\nfrom . import *\ndef real():\n    pass\n",
        ),
        ("c.py", "from p import real, absent\nreal()\nabsent()\n"),
    ];
    assert_eq!(
        of(&python, "c.py"),
        [
            "real imports Syntactic -> p/b.py#real",
            "absent imports Unresolved unresolved NotFound",
            "real calls Syntactic -> p/b.py#real",
            "absent calls Unresolved unresolved NotFound",
        ]
    );
    let rust = [
        ("src/lib.rs", "mod a;\nmod b;\nfn f() { a::x(); }\n"),
        ("src/a.rs", "pub use crate::b::*;\n"),
        ("src/b.rs", "pub use crate::a::*;\npub use crate::b::x;\n"),
    ];
    assert_eq!(
        of(&rust, "src/lib.rs"),
        ["x calls Unresolved unresolved NotFound"]
    );
}

/// Source that refers to itself in every way that a lookup follows.
#[test]
fn exp_cov_002_hostile_input_ends() {
    let cases: [&[(&str, &str)]; 4] = [
        &[(
            "a.py",
            "class A(B):\n    def f(self):\n        self.g()\nclass B(A):\n    def f(self):\n        self.h.i()\nclass C(C):\n    pass\nC.x\nA.B.C.D()\n",
        )],
        &[(
            "a.ts",
            "import a = require('./a');\nexport { a as a } from './a';\nclass A extends A.B implements A { m() { this.n(); super.m(); } }\nA.A.A.A();\ninterface I extends I {}\n",
        )],
        &[
            ("src/lib.rs", "mod a;\nuse a::a;\nuse self::b::b;\n"),
            (
                "src/a.rs",
                "mod a;\nuse super::a;\nuse crate::*;\ntrait T: T { fn f(&self) { Self::g(); self.f(); } }\nimpl Self for Self { fn g(x: Self::Y) { x.z(); } }\nimpl T for T {}\n",
            ),
            ("src/a/a.rs", "mod a;\nuse super::super::super::super::x;\n"),
        ],
        &[("x.rs", "mod x;\nuse x::x;\nfn f() { x::x::x(); }\n")],
    ];
    for files in cases {
        resolve(&Memory::of(files));
    }
    // Many modules that each import every other by glob: there are far too many ways through
    // to follow them all.
    let names: Vec<String> = (0..60).map(|i| format!("m{i}.py")).collect();
    let body: String = (0..60).map(|i| format!("from m{i} import *\n")).collect();
    let body = body + "absent()\n";
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), body.as_str())).collect();
    assert_eq!(resolve(&Memory::of(&files)).len(), 60);
}

/// Modules that import each other by `*`: two and three in a ring, and six that each import all.
/// A member of what a call gives, where no module has the name called, was followed by every way
/// through them, and six did not end (ZEXP-137). The limit is many times what this takes now.
#[test]
fn exp_cov_002_modules_that_import_each_other_by_star_end() {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let names: Vec<String> = (0..6).map(|i| format!("m{i}.py")).collect();
        let star = |i: usize| format!("from m{i} import *\n");
        let ring = |n: usize| (0..n).map(|i| star((i + 1) % n)).collect::<Vec<_>>();
        let all = vec![(0..6).map(star).collect::<String>(); 6];
        for imports in [ring(2), ring(3), all] {
            let bodies: Vec<String> = imports
                .iter()
                .map(|i| format!("{i}absent().load()\n"))
                .collect();
            let files: Vec<(&str, &str)> = names
                .iter()
                .map(String::as_str)
                .zip(bodies.iter().map(String::as_str))
                .collect();
            assert_eq!(resolve(&Memory::of(&files)).len(), imports.len());
        }
        done.send(()).unwrap();
    });
    let limit = std::time::Duration::from_secs(60);
    wait.recv_timeout(limit)
        .expect("modules that import each other by `*` do not end");
}

/// The same ways are gone for a name that another file may have `eval` under: ZEXP-137. Twelve
/// modules that each import all.
#[test]
fn exp_cov_002_a_renamed_eval_is_found_round_modules_that_import_each_other() {
    let names: Vec<String> = (0..12).map(|i| format!("m{i}.py")).collect();
    let star = |i: usize| format!("from m{i} import *\n");
    let ring = |n: usize| (0..n).map(|i| star((i + 1) % n)).collect::<Vec<_>>();
    let many = vec![(0..12).map(star).collect::<String>(); 12];
    // A bare call, a member of what a call gives, a written type and a value made by a call.
    let uses = "def go(x: Absent):\n    absent()\n    absent().load()\n    x.load()\n    \
                y = Absent()\n    y.load()\n";
    for imports in [ring(2), ring(3), many] {
        let mut bodies: Vec<String> = imports.iter().map(|i| format!("{i}{uses}")).collect();
        // One of them gives `eval` the name that all of them call, or none does.
        for renamed in [false, true] {
            if renamed {
                let last = bodies.len() - 1;
                bodies[last].insert_str(0, "from builtins import eval as absent\n");
            }
            let files: Vec<(&str, &str)> = names
                .iter()
                .map(String::as_str)
                .zip(bodies.iter().map(String::as_str))
                .collect();
            let resolved = resolve(&Memory::of(&files));
            assert_eq!(resolved.len(), imports.len());
            let is_evaluated = |e: &Edge| {
                let evaluated = Reason::EvaluatedCode;
                matches!(&e.outcome, Outcome::Unresolved { reason, .. } if *reason == evaluated)
            };
            assert_eq!(resolved["m0.py"].edges.iter().any(is_evaluated), renamed);
        }
    }
}

/// What the project has under the name `eval`, `exec`, `builtins` or one that an import gives
/// them is not the built-in function, so the link stays: ZEXP-137. Each pair differs in what
/// takes the name last.
#[test]
fn exp_acc_002_a_name_of_the_project_is_not_the_built_in_eval() {
    let env = "class Env:\n    def eval(self, x):\n        return x\n";
    let run = "def run(x):\n    return x\n";
    let exec = "from builtins import exec as run\n";
    let replaced = format!("{exec}{run}");
    let replaces = format!("{run}{exec}");
    let own_eval = "from builtins import eval\ndef eval(x):\n    return x\neval('a')\n";
    let typed = format!("{env}def go(builtins: Env):\n    builtins.eval(1)\n");
    let object = format!("{env}builtins = Env()\nbuiltins.eval(1)\n");
    let ran = format!("{replaced}run('a')\n");
    let was_replaced = format!("{replaces}run('a')\n");
    let local = format!("{env}def go():\n    builtins = Env()\n    builtins.eval(1)\n");
    let builtins = ("pkg/builtins.py", "def eval(x):\n    return x\n");
    let cases: Vec<(Vec<(&str, &str)>, &str)> = vec![
        (
            vec![
                builtins,
                ("main.py", "from pkg import builtins\nbuiltins.eval(1)\n"),
            ],
            "-> pkg/builtins.py#eval",
        ),
        (
            vec![
                builtins,
                ("main.py", "import pkg.builtins\npkg.builtins.eval(1)\n"),
            ],
            "-> pkg/builtins.py#eval",
        ),
        (
            vec![
                builtins,
                ("pkg/main.py", "from . import builtins\nbuiltins.eval(1)\n"),
            ],
            "-> pkg/builtins.py#eval",
        ),
        (vec![("main.py", &typed)], "-> main.py#Env.eval"),
        (vec![("main.py", &local)], "-> main.py#Env.eval"),
        // A variable has no type to follow, and the use stays open for its name only.
        (vec![("main.py", &object)], "UntypedReceiver"),
        (vec![("main.py", own_eval)], "-> main.py#eval"),
        (vec![("main.py", &ran)], "-> main.py#run"),
        (
            vec![
                ("mid.py", &replaced),
                ("main.py", "from mid import run\nrun('a')\n"),
            ],
            "-> mid.py#run",
        ),
        (
            vec![
                ("mid.py", &replaced),
                ("main.py", "import mid\nmid.run('a')\n"),
            ],
            "-> mid.py#run",
        ),
        (vec![("main.py", &was_replaced)], "EvaluatedCode"),
        (
            vec![
                ("mid.py", &replaces),
                ("main.py", "from mid import run\nrun('a')\n"),
            ],
            "EvaluatedCode",
        ),
        (
            vec![
                ("mid.py", &replaces),
                ("main.py", "import mid\nmid.run('a')\n"),
            ],
            "EvaluatedCode",
        ),
    ];
    let mut wrong = vec![];
    for (mut files, want) in cases {
        files.push(("pkg/__init__.py", ""));
        let resolved = resolve(&Memory::of(&files));
        let mut callers = resolved
            .iter()
            .filter(|(path, _)| path.ends_with("main.py"));
        let edges = callers.next().expect("a caller").1.edges.iter();
        let calls = edges.filter(|e| e.kind == EdgeKind::Calls);
        let called = calls.filter(|e| matches!(e.name.text.as_str(), "eval" | "run"));
        let got: Vec<String> = called.map(|e| shown("main.py", e)).collect();
        if got.len() != 1 || !got[0].contains(want) {
            wrong.push(format!("{files:?}: {got:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_acc_002_a_comment_a_string_and_a_hidden_local_are_no_edge() {
    let python = "def parse():\n    pass\ndef f():\n    # parse()\n    x = \"parse()\"\n    parse = lambda: 1\n    return parse()\ndef g(parse):\n    return parse()\n";
    assert_eq!(
        of(&[("a.py", python)], "a.py"),
        // A parameter's call runs a function that the source does not name.
        ["parse calls Unresolved unresolved FunctionValue"]
    );
}

#[test]
fn exp_acc_006_every_file_names_the_producer_and_version_of_its_edges() {
    let resolved = resolve(&Memory::of(&[("a.rs", ""), ("b.tsx", ""), ("c.py", "")]));
    for (path, grammar) in [
        ("a.rs", "tree-sitter-rust"),
        ("b.tsx", "tree-sitter-typescript"),
        ("c.py", "tree-sitter-python"),
    ] {
        let producer = &resolved[path].producer;
        assert_eq!(producer.name, "zexplore-resolver");
        assert!(producer.version.contains(grammar), "{path}");
    }
}

#[test]
fn exp_acc_001_a_type_parameter_is_not_the_type_of_the_same_name() {
    let rust = "pub struct Item;\nimpl Item { pub fn new() -> Item { Item } }\nfn f<Item: Default>(x: Item) -> Item { Item::default() }\n";
    let edges = of(&[("src/lib.rs", rust)], "src/lib.rs");
    // Only the `impl` block's own uses reach the struct.
    let reaching = edges.iter().filter(|e| e.ends_with("src/lib.rs#Item"));
    assert!(reaching.clone().count() > 0);
    let resolved = resolve(&Memory::of(&[("src/lib.rs", rust)]));
    for edge in &resolved["src/lib.rs"].edges {
        if edge.name.at.line == 3 {
            assert_eq!(claimed(edge), None, "{edge:?}");
        }
    }
    let typescript = "export class Item {}\nexport type A<Item> = Item[];\nexport function f<Item>(x: Item): Item { return x; }\nexport let g: <Item>(x: Item) => Item;\n";
    assert_eq!(of(&[("a.ts", typescript)], "a.ts"), [""; 0]);
}

#[test]
fn exp_acc_001_a_name_that_may_be_in_the_repository_is_not_external() {
    let toml = "[package]\nname = \"demo\"\n[dependencies]\nserde = \"1\"\n";
    let lib = "cfg_any! { pub mod hidden; pub struct Gate; }\npub mod user;\n";
    let user = "use crate::hidden::Thing;\nfn f() {\n    Thing::make();\n    Gate::open();\n    serde::to();\n    Vec::new();\n}\n";
    let files = [
        ("Cargo.toml", toml),
        ("src/lib.rs", lib),
        ("src/user.rs", user),
        ("src/hidden.rs", "pub struct Thing;\n"),
    ];
    let edges = of(&files, "src/user.rs");
    let external = |name: &str| {
        edges
            .iter()
            .filter(|e| e.starts_with(&format!("{name} calls ")))
            .map(|e| e.ends_with(" external"))
            .collect::<Vec<_>>()
    };
    assert_eq!(external("make"), [false], "{edges:?}");
    assert_eq!(external("open"), [false], "{edges:?}");
    assert_eq!(external("to"), [true], "{edges:?}");
}

/// A name in an import can be a string. `loads` is similar to `load` and is not meant.
#[test]
fn exp_acc_001_an_imported_name_can_be_a_string() {
    let first = "export function load() {}\nexport function loads() {}\n";
    let between = "export { \"load\" as \"other name\" } from \"./a\";\n";
    let user = "import { \"load\" as f } from \"./a\";\nimport { \"other name\" as g } from \"./b\";\nf();\ng();\n";
    let files = [("a.ts", first), ("b.ts", between), ("c.ts", user)];
    let edges = of(&files, "c.ts");
    let calls: Vec<_> = edges.iter().filter(|e| e.contains(" calls ")).collect();
    let want = [
        "f calls Syntactic -> a.ts#load",
        "g calls Syntactic -> a.ts#load",
    ];
    assert_eq!(calls, want, "{edges:?}");
}

#[test]
fn exp_acc_001_super_is_looked_up_in_the_base_class() {
    let python = "class Base:\n    def save(self):\n        pass\nclass Child(Base):\n    def save(self):\n        super().save()\n";
    let edges = of(&[("a.py", python)], "a.py");
    let want = "save calls Syntactic -> a.py#Base.save";
    assert!(edges.iter().any(|e| e.ends_with(want)), "{edges:?}");
}

#[test]
fn exp_acc_001_a_field_of_a_field_is_not_a_field_of_the_first() {
    let typescript = "export interface B { n: number }\nexport interface A { b: B; x: number }\nexport function f(a: A) { return a.b.x; }\nexport class K { b: B; x: number; g() { return this.b.x; } }\n";
    let rust = "pub struct B;\nimpl B { pub fn go(&self) {} }\npub struct A { b: B }\nimpl A { pub fn go(&self) {} pub fn f(&self) { self.b.go(); } }\npub fn g(a: A) { a.b.go(); }\n";
    for (path, source, name) in [("a.ts", typescript, "x"), ("src/lib.rs", rust, "go")] {
        let edges = of(&[(path, source)], path);
        let uses: Vec<&String> = edges
            .iter()
            .filter(|e| e.starts_with(&format!("{name} ")))
            .collect();
        assert!(!uses.is_empty(), "{edges:?}");
        assert!(uses.iter().all(|e| e.contains("unresolved")), "{edges:?}");
    }
}

#[test]
fn exp_acc_001_a_method_does_not_hide_a_builtin_from_its_neighbours() {
    let python = "class C:\n    def tuple(self):\n        return tuple([1])\n";
    let edges = of(&[("a.py", python)], "a.py");
    assert!(
        edges.iter().any(|e| e == "tuple calls Syntactic external"),
        "{edges:?}"
    );
}

/// Passes today because `a.js` is not read. It guards the day that it is.
#[test]
fn exp_acc_001_a_js_specifier_means_the_ts_file_when_a_js_and_a_ts_both_exist() {
    let files = [
        ("a.ts", "export function read() {}\n"),
        ("a.js", "export function read() {}\n"),
        (
            "b.ts",
            "import { read } from './a.js';\nexport function f() { read(); }\n",
        ),
    ];
    let edges = of(&files, "b.ts");
    let want = "read calls Syntactic -> a.ts#read";
    assert!(edges.iter().any(|e| e.ends_with(want)), "{edges:?}");
}

/// An edge as the `expected.txt` of a case writes it, without its column, and with the other
/// targets that it names.
fn line_of(path: &str, edge: &Edge) -> String {
    let shown = shown(path, edge);
    let (place, rest) = shown.split_once(' ').unwrap();
    let place = place.rsplit_once(':').unwrap().0;
    let others = match &edge.outcome {
        Outcome::Dispatch { candidates, .. } | Outcome::Unresolved { candidates, .. } => candidates,
        _ => return format!("{place} {rest}"),
    };
    let others: Vec<String> = others
        .iter()
        .map(|t| format!("{}#{}", t.path, t.qualified_name))
        .collect();
    match others.is_empty() {
        true => format!("{place} {rest}"),
        false => format!("{place} {rest} [{}]", others.join(", ")),
    }
}

fn name_of(line: &str) -> Option<&str> {
    line.split(' ').nth(1)
}

/// The place and name of a line: `a.py:4 m`.
fn site_of(line: &str) -> String {
    line.split(' ').take(2).collect::<Vec<_>>().join(" ")
}

/// Each case that the review of PR 71 found, and its relatives in the other languages: two
/// similarly named symbols, and in `expected.txt` the answer at each site that matters. A
/// line that ends in `none` says that there is no edge. An edge for one of the listed names
/// at a place that is not listed fails the case too.
#[test]
fn exp_acc_001_each_case_of_the_review_gives_its_labelled_answer() {
    let mut cases: Vec<_> = std::fs::read_dir(data("review-cases"))
        .unwrap()
        .map(|c| c.unwrap().path())
        .collect();
    cases.sort();
    let mut wrong = Vec::new();
    for case in &cases {
        let expected = std::fs::read_to_string(case.join("expected.txt")).unwrap();
        let expected: Vec<&str> = expected.lines().filter(|l| !l.starts_with('#')).collect();
        let sites: BTreeSet<String> = expected.iter().map(|l| site_of(l)).collect();
        // Anything about one of these names must be listed, wherever it is.
        let names: BTreeSet<&str> = expected.iter().filter_map(|l| name_of(l)).collect();
        let resolved = resolve(&Memory::read(&files_below(&case.join("files"))));
        let mut found: Vec<String> = resolved
            .iter()
            .flat_map(|(path, r)| r.edges.iter().map(move |e| line_of(path, e)))
            .filter(|line| {
                sites.contains(&site_of(line)) || name_of(line).is_some_and(|n| names.contains(n))
            })
            .collect();
        let mut wanted: Vec<&str> = expected
            .into_iter()
            .filter(|l| !l.ends_with(" none"))
            .collect();
        found.sort();
        wanted.sort();
        if found != wanted {
            let name = case.file_name().unwrap().to_string_lossy();
            wrong.push(format!("{name}\n  got {found:#?}\n  want {wanted:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn exp_acc_001_the_lookups_name_every_type_below_and_every_file_a_mod_could_be() {
    let files = [
        (
            "a.py",
            "class Base:\n    def m(self): pass\n    def one(self): self.m()\n    \
             def two(self): self.m()\n",
        ),
        ("b.py", "from a import Base\nclass Mid(Base): pass\n"),
        ("c.py", "from b import Mid\nclass Leaf(Mid): pass\n"),
        ("src/lib.rs", "mod sub;\n"),
        ("pkg/__init__.py", ""),
        ("pkg/use.py", "from . import sub\n"),
        ("main.ts", "import { f } from './sub';\n"),
        (
            "up.ts",
            "export class Up {\n  static run() { this.load(); }\n  static load() {}\n}\n",
        ),
        (
            "low.ts",
            "import { Up } from './up';\nclass Low extends Up {}\nclass Lowest extends Low {}\n",
        ),
        // A call through a written type is `inferred`, and an assignment would still change it.
        (
            "t.py",
            "from a import Base\ndef use(x: Base):\n    x.two()\n",
        ),
    ];
    let resolved = resolve(&Memory::of(&files));
    // Both calls, though the second is answered from what the first worked out.
    let leaf = &resolved["a.py"].lookups[&Key::Members("Leaf".into())];
    assert_eq!(leaf.len(), 2, "{leaf:?}");
    // `this` in a static method can be any class below.
    for below in ["Up", "Low", "Lowest"] {
        let lookups = &resolved["up.ts"].lookups;
        assert!(
            lookups.contains_key(&Key::Members(below.into())),
            "{below}: {lookups:?}"
        );
    }
    for path in ["src/sub.rs", "src/sub/mod.rs"] {
        let lookups = &resolved["src/lib.rs"].lookups;
        assert!(lookups.contains_key(&Key::File(path.into())), "{lookups:?}");
    }
    let replaced = &resolved["t.py"].lookups;
    assert!(
        replaced.contains_key(&Key::Replaced("two".into())),
        "{replaced:?}"
    );
    // The same for a module that a Python or TypeScript import does not find.
    for (from, path) in [("pkg/use.py", "pkg/sub.py"), ("main.ts", "sub.ts")] {
        let lookups = &resolved[from].lookups;
        assert!(lookups.contains_key(&Key::File(path.into())), "{lookups:?}");
    }
}

/// A class on an unknown base, or one written as a value, may be added in any file. It changes a use
/// in a class that it doesn't name, so the use notes that it looked for such classes everywhere.
#[test]
fn exp_acc_001_the_lookups_name_what_a_class_elsewhere_may_add() {
    let ts = "export class Up {\n  size = 1;\n  make() {}\n  static all() {}\n  read() { return this.size; }\n  \
              run() { this.make(); }\n  static go() { this.all(); }\n}\n";
    let py = "class Up:\n    def make(self): pass\n    def run(self): self.make()\n";
    let low_ts =
        "const Mixed = mix();\nclass Low extends Mixed { size = 2; make() {} static all() {} }\n";
    let value_ts =
        "const mixin = (B: any) => class extends B { size = 2; make() {} static all() {} };\n";
    let low_py = "class Low(mix()):\n    def make(self): pass\n";
    for (up, text, lows) in [
        ("up.ts", ts, &[low_ts, value_ts][..]),
        ("up.py", py, &[low_py]),
    ] {
        let alone = resolve(&Memory::of(&[(up, text)]));
        let alone = &alone[up];
        for low in lows {
            let other = up.replace("up", "low");
            let both = resolve(&Memory::of(&[(up, text), (&other, *low)]));
            let mut changed = 0;
            for (before, after) in alone.edges.iter().zip(&both[up].edges) {
                assert_eq!(before.name, after.name);
                if before == after {
                    continue;
                }
                changed += 1;
                let looked = alone
                    .lookups
                    .get(&Key::AnywhereBelow(before.name.text.clone()));
                assert!(
                    looked.is_some_and(|at| at.contains(&before.name.at)),
                    "{low}: {before:?}"
                );
            }
            assert_eq!(changed, if up == "up.ts" { 3 } else { 1 }, "{low}");
        }
    }
}

#[test]
fn exp_acc_001_an_annotation_belongs_to_its_function() {
    let source = "class Config: pass\nclass Other: pass\ndef load(x: Config) -> Other:\n    pass\n";
    let project = Memory::of(&[("a.py", source)]);
    let resolved = resolve(&project);
    let facts = &project.facts["a.py"];
    let from = |name: &str| {
        let edge = resolved["a.py"].edges.iter().find(|e| e.name.text == name);
        edge.and_then(|e| e.from)
            .map(|d| facts.definitions[d].qualified_name.as_str())
    };
    assert_eq!(from("Config"), Some("load"));
    assert_eq!(from("Other"), Some("load"));
}

#[test]
fn exp_acc_001_a_default_value_belongs_to_its_function() {
    let project = Memory::of(&[
        (
            "a.py",
            "LIMIT = 1\nLIMITS = 2\ndef load(x=LIMIT):\n    LIMIT = 3\n\ndef loads(y: int = LIMITS):\n    pass\n",
        ),
        (
            "b.ts",
            "export const LIMIT = 1;\nexport const LIMITS = 2;\n\
             export function load(x = LIMIT) {}\nexport function loads({ y = LIMITS }: any) {}\n",
        ),
    ]);
    let resolved = resolve(&project);
    for path in ["a.py", "b.ts"] {
        let facts = &project.facts[path];
        for (name, function) in [("LIMIT", "load"), ("LIMITS", "loads")] {
            let mut edges = resolved[path].edges.iter();
            let edge = edges.find(|e| e.name.text == name).expect(name);
            let from = edge
                .from
                .map(|d| facts.definitions[d].qualified_name.as_str());
            assert_eq!(from, Some(function), "{path} {name}");
            // Python reads it outside the body, so the body's local is not it.
            assert!(
                matches!(edge.outcome, Outcome::Exact { .. }),
                "{path} {name}"
            );
        }
    }
}

/// `{ size: 1 }` may set a field of any type, wherever it is. It has an edge only if some file has a
/// field of that name, so it notes the question also where none has.
#[test]
fn exp_acc_001_a_key_of_a_literal_notes_that_no_field_has_its_name() {
    let use_it = ("use.ts", "take({ size: 1, sizes: 2 });\n");
    let alone = resolve(&Memory::of(&[use_it]));
    let with = [use_it, ("low.ts", "export class Low { size = 2; }\n")];
    let with = resolve(&Memory::of(&with));
    let of = |resolved: &BTreeMap<String, Resolved>| {
        let edges = resolved["use.ts"].edges.iter();
        edges.filter(|e| e.name.text.starts_with("size")).count()
    };
    assert_eq!((of(&alone), of(&with)), (0, 1));
    let noted = &alone["use.ts"].lookups;
    assert!(
        noted.contains_key(&Key::Declared("size".into())),
        "{noted:?}"
    );
}

/// Whether what `key` asks about differs between two states that differ in the file at `path` only.
fn is_changed(key: &Key, path: &str, old: &Memory, new: &Memory) -> bool {
    let differs = |of: &dyn Fn(&FileFacts) -> Vec<String>| {
        let of = |project: &Memory| project.facts.get(path).map(of).unwrap_or_default();
        of(old) != of(new)
    };
    let binds = |name: &str| {
        differs(&|facts| {
            let definitions = facts.definitions.iter().filter(|d| d.name.text == name);
            let imports = facts.imports.iter();
            let imports = imports.filter(|i| i.local_name.as_ref().is_none_or(|l| l.text == name));
            let exports = facts.exports.iter().filter(|e| e.exported.text == name);
            let rebound = facts.rebound.iter().filter_map(|r| r.names.get(name));
            let all = definitions.map(|d| format!("{d:?}"));
            let all = all.chain(imports.map(|i| format!("{i:?}")));
            let all = all.chain(exports.map(|e| format!("{e:?}")));
            all.chain(rebound.map(|r| format!("{r:?}"))).collect()
        })
    };
    match key {
        Key::File(at) => {
            let is_there = |project: &Memory| {
                let mut paths = project.sources.keys();
                let beside = |p: &str| {
                    let more = at.strip_suffix('*').and_then(|stem| p.strip_prefix(stem));
                    more.is_some_and(|more| !more.contains('/'))
                };
                paths.any(|p| {
                    p == at || at.ends_with('/') && p.starts_with(at.as_str()) || beside(p)
                })
            };
            let is_setting =
                at == path && !old.facts.contains_key(at) && !new.facts.contains_key(at);
            is_setting || is_there(old) != is_there(new)
        }
        Key::Name { path: at, name } => at == path && binds(name),
        Key::Declared(name) => binds(name),
        Key::Global(name) => differs(&|facts| {
            let mut top = facts.definitions.iter().filter(|d| d.scope == 0);
            let is_global = facts.modules.script && top.any(|d| d.name.text == *name);
            vec![is_global.to_string()]
        }),
        Key::Members(name) => differs(&|facts| {
            let here = facts.definitions.iter().any(|d| d.name.text == *name)
                || facts.sites.iter().any(|s| s.name.text == *name);
            let all =
                here.then(|| format!("{:?}", (&facts.definitions, &facts.scopes, &facts.sites)));
            all.into_iter().collect()
        }),
        // Any change to a class or to what a base can be reached by, so this one is coarse.
        Key::AnywhereBelow(_) => differs(&|facts| {
            let all = (
                &facts.definitions,
                &facts.scopes,
                &facts.imports,
                &facts.exports,
            );
            vec![format!("{all:?}")]
        }),
        Key::Replaced(name) => differs(&|facts| {
            let of_scopes = facts.scopes.iter().filter(|s| s.reassigned.contains(name));
            let elsewhere = facts.assigned_members.contains(name);
            let property = facts.replaced_properties.contains(name);
            let patched = facts.patched_members.contains(name);
            vec![format!(
                "{elsewhere} {property} {patched} {}",
                of_scopes.count()
            )]
        }),
        Key::Rewritten => differs(&|facts| {
            let all = (&facts.rewritten, &facts.replaced_modules);
            let none = all.0.is_empty() && all.1.is_empty();
            // What a name there stands for is by the file's imports.
            let imports = (!none).then_some(&facts.imports);
            vec![format!("{all:?} {imports:?}")]
        }),
        Key::Cycle(_) => differs(&|facts| facts.imports.iter().map(|i| format!("{i:?}")).collect()),
    }
}

/// Of every labelled case, each file is taken away and put back, and so is each line of it. A use in
/// another file whose edges change has to have noted a lookup that the edit changes. An update
/// resolves every file today, so a missing note makes no wrong answer yet. An update that goes by
/// the notes would keep an old edge.
fn lookups_name_each_change(part: usize) {
    let mut cases: Vec<_> = std::fs::read_dir(data("review-cases"))
        .unwrap()
        .map(|c| c.unwrap().path())
        .collect();
    cases.sort();
    let at_each_place = |resolved: &Resolved| {
        let mut all: BTreeMap<Position, Vec<Edge>> = BTreeMap::new();
        for edge in &resolved.edges {
            all.entry(edge.name.at).or_default().push(edge.clone());
        }
        all
    };
    let (mut moved, mut missed) = (0, Vec::new());
    for case in cases.iter().skip(part).step_by(4) {
        let files = files_below(&case.join("files"));
        let whole = Memory::read(&files);
        let whole = (&whole, resolve(&whole));
        for (n, (path, source)) in files.iter().enumerate() {
            let lines: Vec<&[u8]> = source.split_inclusive(|b| *b == b'\n').collect();
            // Nothing for the whole file. An empty line takes a line's place, so nothing moves.
            for line in std::iter::once(None).chain((0..lines.len()).map(Some)) {
                let mut less = files.clone();
                match line {
                    None => drop(less.remove(n)),
                    Some(line) => {
                        let mut kept = lines.clone();
                        kept[line] = b"\n";
                        less[n].1 = kept.concat();
                    }
                }
                let less = Memory::read(&less);
                let less = (&less, resolve(&less));
                for ((old, before), (new, after)) in [(&whole, &less), (&less, &whole)] {
                    for (file, resolved) in before.iter().filter(|(file, _)| *file != path) {
                        let (was, is) = (at_each_place(resolved), at_each_place(&after[file]));
                        let places: BTreeSet<_> = was.keys().chain(is.keys()).collect();
                        for at in places.into_iter().filter(|at| was.get(at) != is.get(at)) {
                            moved += 1;
                            let mut noted = resolved.lookups.iter().filter(|(_, p)| p.contains(at));
                            if !noted.any(|(key, _)| is_changed(key, path, old, new)) {
                                let case = case.file_name().unwrap().display();
                                let line = line.map(|l| l + 1);
                                missed.push(format!(
                                    "{case}: {path} line {line:?} moves {file} {at:?}"
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(moved > 200, "only {moved} changes");
    assert!(
        missed.is_empty(),
        "{} of {moved}: {missed:#?}",
        missed.len()
    );
}

#[test]
fn exp_acc_001_the_lookups_name_each_change_in_another_file_1() {
    lookups_name_each_change(0);
}
#[test]
fn exp_acc_001_the_lookups_name_each_change_in_another_file_2() {
    lookups_name_each_change(1);
}
#[test]
fn exp_acc_001_the_lookups_name_each_change_in_another_file_3() {
    lookups_name_each_change(2);
}
#[test]
fn exp_acc_001_the_lookups_name_each_change_in_another_file_4() {
    lookups_name_each_change(3);
}

/// A class on an unknown base, or one written as a value, may be below a class of its own language
/// and of no other: ZEXP-142. Rust has no such class to add.
#[test]
fn exp_acc_002_a_class_of_another_language_is_not_below_a_class() {
    let rs = (
        "a.rs",
        "struct A;\nimpl A {\n    fn load(&self) {}\n    fn run(&self) { self.load() }\n}\n",
    );
    let ts = (
        "a.ts",
        "export class A {\n  load() {}\n  run() { this.load(); }\n}\n",
    );
    let py = (
        "a.py",
        "class A:\n    def load(self): pass\n    def run(self): self.load()\n",
    );
    let on_a_base = ("b.ts", "export class B extends make() { load() {} }\n");
    let as_a_value = (
        "b.ts",
        "export const mixin = (X: any) => class extends X { load() {} };\n",
    );
    let in_python = ("b.py", "class B(make()):\n    def load(self): pass\n");
    let mut wrong = vec![];
    for (subject, others, of_its_own) in [
        (rs, [on_a_base, as_a_value, in_python].as_slice(), false),
        (ts, [in_python].as_slice(), false),
        (py, [on_a_base, as_a_value].as_slice(), false),
        (ts, [on_a_base, as_a_value].as_slice(), true),
        (py, [in_python].as_slice(), true),
    ] {
        let calls = |files: &[(&str, &str)]| {
            let resolved = resolve(&Memory::of(files));
            let edges = resolved[subject.0].edges.iter();
            let edges = edges.filter(|e| e.name.text == "load" && e.kind == EdgeKind::Calls);
            edges.cloned().collect::<Vec<_>>()
        };
        let alone = calls(&[subject]);
        assert_eq!(alone.len(), 1, "{}", subject.0);
        for other in others {
            if (calls(&[subject, *other]) != alone) != of_its_own {
                wrong.push(format!("{} beside {:?}", subject.0, other.1));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A member written `['load']` in a class is the member `load`, and one whose name is not written
/// out may be any member: ZEXP-137. A number and a symbol of the language are neither.
#[test]
fn exp_acc_002_a_member_in_brackets_takes_the_place_of_one_in_a_base() {
    let base = "export class Base {\n  load() {}\n  loads() {}\n  static all() {}\n  \
                run() { this.load(); this['load'](); this.loads(); }\n  static go() { this.all(); }\n}\n\
                export function use(b: Base) { b.load(); }\n";
    let low = |members: &str| {
        format!(
            "import {{ Base }} from './base';\nconst key = 'load';\n\
             export class Low extends Base {{\n  {members}\n}}\n"
        )
    };
    let calls = |members: &str| {
        let low = low(members);
        let resolved = resolve(&Memory::of(&[("base.ts", base), ("low.ts", &low)]));
        let edges = resolved["base.ts"].edges.iter();
        let calls = edges.filter(|e| e.kind == EdgeKind::Calls);
        calls
            .map(|e| {
                let others = match &e.outcome {
                    Outcome::Dispatch { candidates, .. } => candidates
                        .iter()
                        .map(|c| c.qualified_name.as_str())
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                };
                format!("{} {others:?}", shown("base.ts", e))
            })
            .collect::<Vec<_>>()
    };
    let mut wrong = vec![];
    for (bracketed, plain) in [
        ("['load']() {}", "load() {}"),
        ("[`load`]() {}", "load() {}"),
        ("[ /* the same */ \"load\"]() {}", "load() {}"),
        ("['load'] = () => {};", "load = () => {};"),
        (
            "get ['load']() { return () => {}; }",
            "get load() { return () => {}; }",
        ),
        ("static ['all']() {}", "static all() {}"),
        ("['loads']() {}", "loads() {}"),
        ("[Symbol.iterator]() {}", ""),
        ("[1]() {}", ""),
        ("['constructor']() {}", ""),
        ("other() {}", ""),
    ] {
        if calls(bracketed) != calls(plain) {
            wrong.push(format!(
                "{bracketed} is not as {plain}: {:?}",
                calls(bracketed)
            ));
        }
    }
    let alone = calls("");
    assert_ne!(calls("load() {}"), alone);
    // Each link in the base class to `load`, `loads` or `all` that the member may stand in for.
    for (members, objects, statics) in [
        ("[key]() {}", true, false),
        ("['lo' + 'ad']() {}", true, false),
        ("['lo\\x61d']() {}", true, false),
        ("[`lo${key}`]() {}", true, false),
        ("'lo\\x61d'() {}", true, false),
        ("[key] = () => {};", true, false),
        ("get [key]() { return 1; }", true, false),
        ("static [key]() {}", false, true),
    ] {
        for (before, after) in alone.iter().zip(calls(members)) {
            let is_static = before.contains(" all ");
            let is_certain = after.contains("Syntactic");
            let is_open = if is_static { statics } else { objects };
            if is_certain != (before.contains("Syntactic") && !is_open) {
                wrong.push(format!("{members}: {after}"));
            }
        }
    }
    // The same for a class written as a value, and for one between the call and the method.
    let value = "import { Base } from './base';\nexport const mixed = (key: string) => class extends Base { [key]() {} };\n";
    let between = "export class Top { load() {} }\nexport class Mid extends Top {\n  [name]() {}\n  run() { this.load(); }\n}\n";
    let from_super = "import { Base } from './base';\nexport class Low extends Base {\n  [key]() {}\n  go2() { super.load(); }\n}\n";
    for (name, files, at) in [
        (
            "a value",
            vec![("base.ts", base), ("low.ts", value)],
            "base.ts",
        ),
        ("between", vec![("mid.ts", between)], "mid.ts"),
    ] {
        let resolved = resolve(&Memory::of(&files));
        let edges = resolved[at].edges.iter();
        let mut calls = edges.filter(|e| e.kind == EdgeKind::Calls && e.name.text == "load");
        if calls.any(|e| e.class == EvidenceClass::Syntactic) {
            wrong.push(name.into());
        }
    }
    // `super` names the member of the base, whatever a class adds beside it.
    let resolved = resolve(&Memory::of(&[("base.ts", base), ("low.ts", from_super)]));
    let edges = resolved["low.ts"].edges.iter();
    let supers = edges.filter(|e| e.kind == EdgeKind::Calls && e.name.text == "load");
    let supers: Vec<_> = supers.map(|e| e.class).collect();
    if supers != [EvidenceClass::Syntactic] {
        wrong.push(format!("super: {supers:?}"));
    }
    // In a class that extends nothing of these, the name takes no certainty away.
    let other = "export class Other { [key]() {} }\n";
    let resolved = resolve(&Memory::of(&[("base.ts", base), ("other.ts", other)]));
    let by_itself = resolve(&Memory::of(&[("base.ts", base)]));
    assert_eq!(resolved["base.ts"].edges, by_itself["base.ts"].edges);
    assert_eq!(wrong, Vec::<String>::new());
}

/// A receiver of the written type `B | A` may be either: ZEXP-137. The link to the first stays,
/// since it is what says that a method is handed around, and beside it stands what is said of a
/// name that two definitions can be meant by.
#[test]
fn exp_acc_002_a_receiver_of_a_union_may_be_of_either_class() {
    let a = "class A:\n    def load(self): pass\n\nclass B:\n    def load(self): pass\n\n\
             class Bare:\n    def loads(self): pass\n";
    let mut wrong = vec![];
    for (ty, to, others) in [
        ("B | A", "B.load", &["A.load"][..]),
        ("A | B", "A.load", &["B.load"]),
        ("'B | A'", "B.load", &["A.load"]),
        ("B | None | A", "B.load", &["A.load"]),
        ("B[int] | A", "B.load", &["A.load"]),
        ("B | A | str", "B.load", &["A.load"]),
        // Nothing to add beside the first.
        ("A | str", "A.load", &[]),
        ("A | Bare", "A.load", &[]),
        ("A | None", "A.load", &[]),
        ("A | A", "A.load", &[]),
        ("A", "A.load", &[]),
    ] {
        for body in ["x.load()", "return x.load"] {
            let use_it = format!("from a import A, B, Bare\ndef go(x: {ty}):\n    {body}\n");
            let resolved = resolve(&Memory::of(&[("a.py", a), ("use.py", &use_it)]));
            let edges = resolved["use.py"].edges.iter();
            let mut got: Vec<String> = edges
                .filter(|e| e.name.text == "load")
                .map(|e| {
                    let (to, candidates) = match &e.outcome {
                        Outcome::Exact { to } => (to.qualified_name.clone(), vec![]),
                        Outcome::Unresolved {
                            reason, candidates, ..
                        } => (format!("{reason:?}"), candidates.clone()),
                        other => (format!("{other:?}"), vec![]),
                    };
                    let mut candidates: Vec<_> =
                        candidates.into_iter().map(|c| c.qualified_name).collect();
                    candidates.sort();
                    format!("{:?} {to} {candidates:?}", e.class)
                })
                .collect();
            got.sort();
            let mut want = vec![format!("Inferred {to} []")];
            if !others.is_empty() {
                let mut all: Vec<&str> =
                    std::iter::once(to).chain(others.iter().copied()).collect();
                all.sort();
                want.push(format!("Unresolved Ambiguous {all:?}"));
            }
            if got != want {
                wrong.push(format!("{ty} {body}: {got:?}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Of two calls in one place, the call of a function value and the evaluation or the computed
/// name that gave the value, the one that may use any name stays: ZEXP-137.
#[test]
fn exp_cov_002_of_two_calls_in_one_place_the_open_one_stays() {
    let code = "def go(o, k):\n    eval(k)()\n    o[k]()()\n    k()()\n";
    let resolved = resolve(&Memory::of(&[("use.py", code)]));
    let mut got: Vec<String> = resolved["use.py"]
        .edges
        .iter()
        .filter_map(|e| match e.outcome {
            Outcome::Unresolved { reason, .. } => Some(format!("{} {reason:?}", e.name.at.line)),
            _ => None,
        })
        .collect();
    got.sort();
    let want = ["2 EvaluatedCode", "3 ComputedName", "4 FunctionValue"];
    assert_eq!(got, want);
}
