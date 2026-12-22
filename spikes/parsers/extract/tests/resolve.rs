//! Developer probes for the spike, not the comparison ground truth (that is ZEXP-9's corpus).
//! Each language: two `parse_config` definitions, their expected callers, and calls that
//! syntax alone cannot resolve.

use zx_parser_spike::lang::Lang;
use zx_parser_spike::model::Site;
use zx_parser_spike::project::{SourceFile, Tree};
use zx_parser_spike::resolve::{Analysis, Edge, EdgeKind, Tier};
use zx_parser_spike::{analyze, scip_read, score};

fn tree(files: &[(&str, &str)]) -> Tree {
    let files = files
        .iter()
        .map(|(p, s)| SourceFile {
            path: p.to_string(),
            lang: Lang::from_path(p).unwrap(),
            bytes: s.as_bytes().to_vec(),
        })
        .collect();
    Tree {
        files,
        ..Default::default()
    }
}

/// `caller -> target file:line` for every call edge to a `parse_config`.
fn calls(a: &Analysis) -> Vec<String> {
    let mut v: Vec<String> = a
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.to.text == "parse_config")
        .map(|e| {
            format!(
                "{} -> {}:{}",
                e.from.as_ref().map_or("<file>", |f| &f.text),
                e.to.file,
                e.to.line
            )
        })
        .collect();
    v.sort();
    v
}

fn unresolved_calls(a: &Analysis) -> Vec<&str> {
    a.unresolved
        .iter()
        .filter(|u| u.kind == EdgeKind::Calls)
        .map(|u| u.site.text.as_str())
        .collect()
}

#[test]
fn exp_acc_001_rust_two_parse_configs() {
    let t = tree(&[
        ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ("src/a.rs", "pub fn parse_config() {}\n"),
        ("src/b.rs", "pub fn parse_config() {}\n"),
        (
            "src/c.rs",
            "use crate::a::parse_config;\npub fn first() { parse_config() }\npub fn second() { crate::b::parse_config() }\npub fn shadowed(parse_config: fn()) { parse_config() }\npub fn dynamic(x: &dyn Fn()) { make().parse_config() }\n",
        ),
    ]);
    let scoped = analyze(&t, Tier::Scoped);
    assert_eq!(
        calls(&scoped),
        ["first -> src/a.rs:1", "second -> src/b.rs:1"]
    );
    assert!(
        unresolved_calls(&scoped).contains(&"parse_config"),
        "shadowing and unknown receivers stay unresolved"
    );
    // The name policy claims both targets at all four sites.
    assert_eq!(calls(&analyze(&t, Tier::Name)).len(), 8);
}

#[test]
fn exp_acc_001_typescript_two_parse_configs() {
    let t = tree(&[
        ("src/a.ts", "export function parse_config() {}\n"),
        ("src/b.ts", "export function parse_config() {}\n"),
        (
            "src/index.ts",
            "export { parse_config as loadB } from './b';\n",
        ),
        (
            "src/c.ts",
            "import { parse_config } from './a';\nimport * as b from './b.js';\nimport { loadB } from './index';\nexport function first() { parse_config() }\nexport function second() { b.parse_config() }\nexport const third = () => loadB();\nexport function dynamic(o: any) { o.parse_config() }\n",
        ),
    ]);
    let scoped = analyze(&t, Tier::Scoped);
    let all: Vec<_> = scoped
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls)
        .map(|e| (e.from.as_ref().unwrap().text.as_str(), e.to.file.as_str()))
        .collect();
    assert_eq!(
        all,
        [
            ("first", "src/a.ts"),
            ("second", "src/b.ts"),
            ("third", "src/b.ts")
        ]
    );
    assert_eq!(unresolved_calls(&scoped), ["parse_config"]);
}

#[test]
fn exp_acc_001_python_two_parse_configs() {
    let t = tree(&[
        ("pkg/__init__.py", ""),
        ("pkg/a.py", "def parse_config():\n    pass\n"),
        ("pkg/b.py", "def parse_config():\n    pass\n"),
        (
            "pkg/c.py",
            "from .a import parse_config\nfrom pkg import b\n\ndef first():\n    parse_config()\n\ndef second():\n    b.parse_config()\n\ndef dynamic(o):\n    o.parse_config()\n    getattr(o, 'parse_config')()\n",
        ),
    ]);
    let scoped = analyze(&t, Tier::Scoped);
    assert_eq!(
        calls(&scoped),
        ["first -> pkg/a.py:1", "second -> pkg/b.py:1"]
    );
    assert!(unresolved_calls(&scoped).contains(&"parse_config"));
}

#[test]
fn exp_acc_002_comments_and_strings_are_not_references() {
    let t = tree(&[(
        "a.py",
        "def parse_config():\n    pass\n\n# parse_config()\nx = 'parse_config()'\n",
    )]);
    assert!(analyze(&t, Tier::Name).edges.is_empty());
}

#[test]
fn exp_acc_001_same_method_name_on_two_types() {
    let t = tree(&[(
        "src/lib.rs",
        "mod a { pub struct C; impl C { pub fn run(&self) {} pub fn go(&self) { self.run() } } }\nmod b { pub struct C; impl C { pub fn run(&self) {} } }\npub fn f(c: b::C) { c.run() }\n",
    )]);
    let a = analyze(&t, Tier::Scoped);
    let got: Vec<_> = a
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls)
        .map(|e| (e.from.as_ref().unwrap().text.as_str(), e.to.line))
        .collect();
    assert_eq!(got, [("go", 1), ("f", 2)]);
}

#[test]
fn exp_cov_002_broken_file_is_flagged_and_still_yields_definitions() {
    let t = tree(&[("a.rs", "fn ok() {}\nfn broken( {\n")]);
    let facts = zx_parser_spike::project::parse_one(&t.files[0]);
    assert!(facts.parse_errors > 0);
    assert!(facts.defs.iter().any(|d| d.site.text == "ok"));
}

#[test]
fn exp_cov_002_calls_inside_rust_macros_are_counted_not_resolved() {
    let t = tree(&[(
        "src/lib.rs",
        "fn g() -> u8 { 1 }\nfn f() { assert_eq!(g(), 1); }\n",
    )]);
    let facts = zx_parser_spike::project::parse_one(&t.files[0]);
    assert_eq!(facts.opaque_macro_calls, 1);
    assert!(analyze(&t, Tier::Scoped).edges.is_empty());
}

#[test]
fn exp_det_001_input_order_does_not_change_output() {
    let files = [
        ("a.py", "def f():\n    pass\n"),
        ("b.py", "from a import f\nf()\n"),
    ];
    let forward = tree(&files);
    let mut backward = tree(&files);
    backward.files.reverse();
    let json = |t: &Tree| serde_json::to_string(&analyze(t, Tier::Scoped)).unwrap();
    assert_eq!(json(&forward), json(&backward));
}

#[test]
fn scip_paths_cannot_leave_the_snapshot() {
    for bad in ["../x.rs", "/etc/passwd", "a/../../b", "c:\\x", "a//b", ""] {
        assert!(!scip_read::safe_path(bad), "{bad}");
    }
    assert!(scip_read::safe_path("src/lib.rs"));
}

#[test]
fn exp_plat_001_walked_paths_use_forward_slashes_on_every_host() {
    let t =
        zx_parser_spike::project::load(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let paths: Vec<_> = t.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"src/lang/mod.rs"), "{paths:?}");
    assert!(
        paths.windows(2).all(|w| w[0] < w[1]),
        "sorted regardless of directory order"
    );
}

#[test]
fn glob_import_cycles_terminate() {
    let t = tree(&[
        (
            "src/lib.rs",
            "mod a;\nmod b;\nuse a::*;\nuse missing::*;\nfn f() { nowhere(); }\n",
        ),
        ("src/a.rs", "pub use crate::b::*;\nuse super::*;\n"),
        (
            "src/b.rs",
            "pub use crate::a::*;\nuse inner::*;\nfn g() { nowhere(); inner::h(); }\n",
        ),
    ]);
    assert!(
        analyze(&t, Tier::Scoped)
            .edges
            .iter()
            .all(|e| e.to.text != "nowhere")
    );
}

#[test]
fn hostile_nesting_does_not_overflow_the_stack() {
    let deep = 20_000;
    let sources = [
        (
            "src/lib.rs",
            format!("fn f(x: {}u8) {{}}\n", "&".repeat(deep)),
        ),
        (
            "src/m.rs",
            format!("fn f() {{ m!{}{}; }}\n", "(".repeat(deep), ")".repeat(deep)),
        ),
        (
            "a.ts",
            format!("const x = {}1{};\n", "[".repeat(deep), "]".repeat(deep)),
        ),
        (
            "a.py",
            format!("x = {}1{}\n", "(".repeat(deep), ")".repeat(deep)),
        ),
    ];
    let files: Vec<_> = sources.iter().map(|(p, s)| (*p, s.as_str())).collect();
    let t = tree(&files);
    // Debug-build frames at the depth limit need more than a test thread's 2 MiB.
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || analyze(&t, Tier::Scoped))
        .unwrap()
        .join()
        .unwrap();
    let t = tree(&[(
        "a.ts",
        &format!("const x = {}1{};\n", "[".repeat(1000), "]".repeat(1000)),
    )]);
    let facts = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || zx_parser_spike::project::parse_one(&t.files[0]))
        .unwrap()
        .join()
        .unwrap();
    assert!(
        facts.truncated_subtrees > 0,
        "a skipped subtree is reported, not dropped silently"
    );
}

/// Found by comparing with rust-analyzer on pinned repositories: fields and
/// macros do not share a namespace with methods and functions.
#[test]
fn exp_acc_001_rust_fields_and_macros_are_not_call_targets() {
    let t = tree(&[(
        "src/lib.rs",
        "pub struct S {\n    parse_config: u8,\n}\nimpl S {\n    fn parse_config(&self) {}\n}\nfn method(s: S) {\n    s.parse_config();\n}\nfn invocation() {\n    parse_config!();\n}\nfn parse_config() {}\nfn plain() {\n    parse_config();\n}\n",
    )]);
    let scoped = analyze(&t, Tier::Scoped);
    assert_eq!(
        calls(&scoped),
        ["method -> src/lib.rs:5", "plain -> src/lib.rs:13"],
        "the method, not the field; no edge from the macro invocation to the function"
    );
}

/// ZEXP-9 ruling on a label's `alias` token: an edge there to the same target is
/// neither a true nor a false positive, one to any other target is wrong.
#[test]
fn alias_tokens_are_ignored_only_for_the_aliased_target() {
    let source = "mod a;\npub use a::real as other_name;\n";
    let t = tree(&[
        ("lib.rs", source),
        ("a.rs", "pub fn real() {}\npub fn decoy() {}\n"),
    ]);
    let symbol = |name: &str, line: u32| serde_json::json!({"id": name, "kind": "function", "file": "a.rs", "line": line, "column": 8});
    let labels = serde_json::json!({"labelling": "exhaustive", "symbols": [symbol("real", 1), symbol("decoy", 2)],
        "edges": [{"id": "e1", "kind": "re_exports", "to": "real", "alias": "other_name",
                   "site": {"file": "lib.rs", "line": 2, "column": 12, "text": "real"}}]});
    let site = |column: u32| Site {
        file: "lib.rs".into(),
        line: 2,
        column,
        text: String::new(),
    };
    let edge = |column: u32, line: u32| Edge {
        kind: EdgeKind::References,
        from: None,
        site: site(column),
        to: Site {
            file: "a.rs".into(),
            line,
            column: 8,
            text: String::new(),
        },
        evidence: "syntactic",
    };
    // `other_name` starts at column 20 of line 2.
    let grade = |edges: Vec<Edge>| {
        let analysis = Analysis {
            edges,
            ..Default::default()
        };
        score::score(&labels, &t, &analysis, false)["edges"].clone()
    };
    let same = grade(vec![edge(20, 1)]);
    assert!(same["references"].is_null(), "ignored: {same}");
    assert_eq!(
        same["re_exports"]["false_negative"], 1,
        "it does not replace the labelled site"
    );
    assert_eq!(grade(vec![edge(20, 2)])["references"]["false_positive"], 1);
}

/// A SCIP range with four elements may end on a later line. The reader cannot
/// place such a span, so it must count it rather than read its end column on
/// the start line.
#[test]
fn exp_cov_002_multiline_scip_ranges_are_rejected() {
    use protobuf::Message;
    use scip::types::{Document, Index, Occurrence, SymbolRole};

    let root = std::env::temp_dir().join(format!("zx-scip-multiline-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.rs"), "fn alpha() {}\nfn beta() {}\n").unwrap();
    let occurrence = |range: Vec<i32>, name: &str| Occurrence {
        range,
        symbol: format!("rust-analyzer cargo p 0 {name}()."),
        symbol_roles: SymbolRole::Definition.value(),
        ..Default::default()
    };
    use protobuf::Enum;
    let index = Index {
        documents: vec![Document {
            relative_path: "a.rs".into(),
            occurrences: vec![
                // Ends on line 2: columns 3..7 would read `alph` on line 1.
                occurrence(vec![0, 3, 1, 7], "spanning"),
                occurrence(vec![1, 3, 1, 7], "beta"),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let file = root.join("index.scip");
    std::fs::write(&file, index.write_to_bytes().unwrap()).unwrap();
    let read = scip_read::read(&file, &root, &Default::default()).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(read.info.multiline_ranges, 1);
    let found: Vec<_> = read
        .analysis
        .symbols
        .iter()
        .map(|s| s.1.text.as_str())
        .collect();
    assert_eq!(found, ["beta"]);
}

/// Found by comparing with scip-typescript on vue-core: a method written in an
/// object literal is not a name in the enclosing scope, and must not hide one.
#[test]
fn exp_acc_001_typescript_object_literal_methods_are_not_in_scope() {
    let t = tree(&[
        ("src/a.ts", "export function parse_config() {}\n"),
        (
            "src/imported.ts",
            "import { parse_config } from './a';\nexport const options = { parse_config() {} };\nexport function uses_import() { parse_config() }\n",
        ),
        (
            "src/unbound.ts",
            "export const options = { parse_config() {} };\nexport function uses_nothing() { parse_config() }\n",
        ),
    ]);
    assert_eq!(
        calls(&analyze(&t, Tier::Scoped)),
        ["uses_import -> src/a.ts:1"]
    );
}

/// A SCIP index is a sequence of fields with no overall length or count, so a
/// file cut between two documents reads as a smaller index. Only a cut inside a
/// document is an error.
#[test]
fn exp_cov_002_truncated_scip_index_can_read_as_complete() {
    use protobuf::Message;
    use scip::types::{Document, Index};

    let root = std::env::temp_dir().join(format!("zx-scip-truncated-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let document = |name: &str| {
        std::fs::write(root.join(name), "fn alpha() {}\n").unwrap();
        Document {
            relative_path: name.into(),
            ..Default::default()
        }
    };
    let mut index = Index {
        documents: vec![document("a.rs"), document("b.rs")],
        ..Default::default()
    };
    let whole = index.write_to_bytes().unwrap();
    index.documents.pop();
    let first = index.write_to_bytes().unwrap().len();
    let read = |len: usize| {
        let file = root.join("index.scip");
        std::fs::write(&file, &whole[..len]).unwrap();
        scip_read::read(&file, &root, &Default::default()).map(|r| r.info.documents)
    };
    let results = (
        read(whole.len()).ok(),
        read(first).ok(),
        read(first + 3).ok(),
    );
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(results, (Some(2), Some(1), None));
}
