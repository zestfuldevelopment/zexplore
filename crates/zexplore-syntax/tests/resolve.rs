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
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{Position, SymbolKind};
use zexplore_syntax::resolve::{Key, Resolved, resolve};

const FIXTURES: [&str; 5] = [
    "python-renamed-value",
    "python-similar-names",
    "python-unknown-empty",
    "rust-similar-names",
    "typescript-similar-names",
];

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
        if !found {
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
    for id in all.inferred.iter().chain(&all.disclosed).chain(&all.silent) {
        assert!(may.contains(id), "{id} is labelled syntax");
    }
    assert!(all.silent.iter().all(|id| may.contains(id)));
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

/// The edges at the sites of `name`, in order, without the positions.
fn at(edges: &[String], name: &str) -> Vec<String> {
    let start = format!("{name} ");
    edges
        .iter()
        .filter_map(|e| e.strip_prefix(&start).map(str::to_string))
        .collect()
}

#[test]
fn exp_acc_001_a_path_says_which_macro_is_meant() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\n[dependencies]\ntracing = \"0.1\"\n",
        ),
        (
            "src/lib.rs",
            "mod m;\nmacro_rules! info { () => {} }\npub fn f() {\n    tracing::info!();\n    \
             crate::m::info!();\n    std::vec![1];\n    vec![2];\n}\n",
        ),
        ("src/m.rs", "macro_rules! vec { () => {} }\n"),
    ];
    let edges = of(&files, "src/lib.rs");
    assert_eq!(
        at(&edges, "info"),
        [
            "calls Syntactic external",
            "calls Unresolved unresolved NotFound"
        ],
        "{edges:?}"
    );
    // Whether the private `vec!` of another module hides the language's own is not read.
    assert_eq!(
        at(&edges, "vec"),
        [
            "calls Syntactic external",
            "calls Unresolved unresolved Ambiguous"
        ],
        "{edges:?}"
    );
}

#[test]
fn exp_acc_001_a_use_of_a_macro_brings_it_in() {
    let files = [
        (
            "src/lib.rs",
            "mod m;\nmod n;\nuse crate::m::shout;\npub fn f() {\n    shout!();\n    \
             crate::cry!();\n}\n",
        ),
        (
            "src/m.rs",
            "macro_rules! shout { () => {} }\npub(crate) use shout;\n",
        ),
        (
            "src/n.rs",
            "#[macro_export]\nmacro_rules! cry { () => {} }\n",
        ),
    ];
    let edges = of(&files, "src/lib.rs");
    assert_eq!(
        at(&edges, "shout"),
        [
            "imports Syntactic -> src/m.rs#shout",
            "calls Syntactic -> src/m.rs#shout"
        ],
        "{edges:?}"
    );
    // `#[macro_export]` is not read.
    assert_eq!(
        at(&edges, "cry"),
        ["calls Inferred -> src/n.rs#cry"],
        "{edges:?}"
    );
}

#[test]
fn exp_acc_001_python_looks_through_bases_in_its_own_order() {
    let source = "from ext import Out\n\
        class A:\n    def m(self): pass\n\
        class B(A):\n    def go(self): self.m()\n    def up(self): super().m()\n\
        class C(A):\n    def m(self): pass\n\
        class D(B, C):\n    def run(self): self.m()\n\
        class E(D):\n    def run(self): super().m()\n\
        class F(Out, A):\n    def run(self): self.m()\n";
    let edges = of(&[("a.py", source)], "a.py");
    let calls: Vec<String> = at(&edges, "m")
        .into_iter()
        .filter(|e| e.starts_with("calls"))
        .collect();
    assert_eq!(
        calls,
        [
            // A `D` runs `C.m` from the method that `B` has.
            "calls Syntactic ~> a.py#A.m",
            "calls Inferred -> a.py#A.m",
            "calls Syntactic -> a.py#C.m",
            "calls Syntactic -> a.py#C.m",
            // A base that cannot be read comes first.
            "calls Inferred -> a.py#A.m",
        ],
        "{edges:?}"
    );
}

#[test]
fn exp_acc_001_a_keyword_or_a_key_is_a_field_only_as_far_as_a_guess() {
    let python = "class Client:\n    def __init__(self, retry=True): pass\n    def retry(self): pass\n\
        class Row:\n    size: int = 0\n\
        def f():\n    Client(retry=False)\n    Row(size=1)\n";
    let edges = of(&[("a.py", python)], "a.py");
    assert_eq!(at(&edges, "retry"), [""; 0], "{edges:?}");
    assert_eq!(
        at(&edges, "size"),
        ["references Inferred -> a.py#Row.size"],
        "{edges:?}"
    );

    let typescript = "interface Source { name: string }\n\
        export function f(name: string) { const s: Source = { name: name }; }\n";
    let edges = of(&[("a.ts", typescript)], "a.ts");
    let keys = at(&edges, "name");
    assert_eq!(
        keys,
        ["references Inferred -> a.ts#Source.name"],
        "{edges:?}"
    );
}

#[test]
fn exp_acc_001_another_this_or_self_is_not_the_class_s() {
    let typescript = "export class A {\n  helper() {}\n  run() {\n    \
        const o = { go() { this.helper(); }, helper() {} };\n    \
        function f() { this.helper(); }\n    \
        const g = function () { this.helper(); };\n    \
        const h = () => this.helper();\n  }\n}\n";
    let python = "class A:\n    def helper(self): pass\n    \
        @staticmethod\n    def s(self): self.helper()\n    \
        def run(self):\n        def inner(self): self.helper()\n        \
        f = lambda self: self.helper()\n        def closure(): self.helper()\n";
    for (path, source) in [("a.ts", typescript), ("a.py", python)] {
        let edges = of(&[(path, source)], path);
        let unknown = "calls Unresolved unresolved UntypedReceiver";
        let own = format!("calls Syntactic -> {path}#A.helper");
        assert_eq!(
            at(&edges, "helper"),
            [unknown, unknown, unknown, own.as_str()],
            "{edges:?}"
        );
    }
}

#[test]
fn exp_acc_001_a_local_that_is_assigned_again_keeps_neither_type_nor_function() {
    let python = "class F:\n    def read(self): pass\n\
        class M:\n    def read(self): pass\n\
        def two():\n    s = F()\n    s.read()\n    s = M()\n    s.read()\n\
        def maybe(cond, other):\n    s = other\n    if cond:\n        s = M()\n    s.read()\n\
        def from_within():\n    s = F()\n    def set():\n        nonlocal s\n        s = M()\n    \
        set()\n    s.read()\n\
        def once():\n    s = F()\n    s.read()\n";
    let edges = of(&[("a.py", python)], "a.py");
    let unknown = "calls Unresolved unresolved UntypedReceiver";
    assert_eq!(
        at(&edges, "read"),
        [
            unknown,
            unknown,
            unknown,
            unknown,
            "calls Inferred -> a.py#F.read"
        ],
        "{edges:?}"
    );

    let typescript = "class F { read() {} }\nclass M { read() {} }\n\
        function parse() {}\n\
        export function two() { let s = new F(); s = new M(); s.read(); }\n\
        export function once() { let s = new F(); s.read(); }\n\
        export function written() { let s: F = new F(); s = new M(); s.read(); }\n\
        export function swapped() { let f = () => 1; f = parse; f(); }\n\
        export function inner() { let g = () => 1; const set = () => { g = parse; }; g(); }\n\
        export function still() { let h = () => 1; h = () => 2; h(); }\n";
    let edges = of(&[("a.ts", typescript)], "a.ts");
    assert_eq!(
        at(&edges, "read"),
        [
            unknown,
            "calls Inferred -> a.ts#F.read",
            "calls Inferred -> a.ts#F.read"
        ],
        "{edges:?}"
    );
    let open = ["calls Unresolved unresolved FunctionValue"];
    assert_eq!(at(&edges, "f"), open, "{edges:?}");
    assert_eq!(at(&edges, "g"), open, "{edges:?}");
    assert_eq!(at(&edges, "h"), [""; 0], "{edges:?}");

    let rust = "fn parse() {}\npub fn f() {\n    let mut g: fn() = || {};\n    g = parse;\n    g();\n}\n\
        pub fn h() {\n    let k = || {};\n    k();\n}\n";
    let edges = of(&[("src/lib.rs", rust)], "src/lib.rs");
    assert_eq!(at(&edges, "g"), open, "{edges:?}");
    assert_eq!(at(&edges, "k"), [""; 0], "{edges:?}");
}

#[test]
fn exp_acc_001_an_interface_is_not_called_where_a_function_has_its_name() {
    let source = "export interface Config {}\nexport function Config() {}\n\
        export function f() { Config(); }\n";
    let edges = of(&[("a.ts", source)], "a.ts");
    let want = "calls Syntactic -> a.ts#Config~2".to_string();
    assert!(at(&edges, "Config").contains(&want), "{edges:?}");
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
    ];
    let resolved = resolve(&Memory::of(&files));
    // Both calls, though the second is answered from what the first worked out.
    let leaf = &resolved["a.py"].lookups[&Key::Members("Leaf".into())];
    assert_eq!(leaf.len(), 2, "{leaf:?}");
    for path in ["src/sub.rs", "src/sub/mod.rs"] {
        let lookups = &resolved["src/lib.rs"].lookups;
        assert!(lookups.contains_key(&Key::File(path.into())), "{lookups:?}");
    }
}
