//! Extraction from one file's bytes: ZEXP-61. Input for EXP-ACC-001, EXP-ACC-002 and
//! EXP-COV-002.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use zexplore_syntax::facts::{Binding, Definition, FileFacts, Holds, Lines, SiteKind};
use zexplore_syntax::lang::{Grammar, extract, extract_all};

/// Definitions that the parser gets wrong so far, and the ticket that changes that. The parser
/// changes and not the label, so this list only gets shorter. It is empty before the engine is
/// frozen for the accuracy sample.
const KNOWN_FAILURES: [(&str, &str, &str); 0] = [];

fn fixtures() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let found: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("labels.json").is_file())
        .collect();
    assert_eq!(found.len(), 20, "{found:?}");
    found
}

/// Every source file of the fixtures, with its grammar and bytes.
fn sources() -> Vec<(PathBuf, Grammar, Vec<u8>)> {
    let mut dirs: Vec<_> = fixtures().iter().map(|f| f.join("files")).collect();
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if let Some(grammar) = path.to_str().and_then(Grammar::from_path) {
                let bytes = std::fs::read(&path).unwrap();
                found.push((path, grammar, bytes));
            }
        }
    }
    assert!(found.len() > 10, "{}", found.len());
    found
}

fn facts(grammar: Grammar, source: &str) -> FileFacts {
    extract(grammar, source.as_bytes())
}

fn names(f: &FileFacts) -> Vec<&str> {
    f.definitions
        .iter()
        .map(|d| d.qualified_name.as_str())
        .collect()
}

#[test]
fn zexp_187_exp_cov_002_implicit_enum_keys_need_a_runtime_declaration() {
    let source = "enum Local { First }\n\
        declare enum Direct { Second }\n\
        declare namespace N { enum Nested { Third } }\n\
        declare module 'host' { enum InModule { Fourth } }\n\
        declare global { enum Global { Fifth } }\n\
        const enum LocalConst { Sixth }\n\
        declare const enum ExternalConst { Seventh }";
    let facts = facts(Grammar::TypeScript, source);
    let implicit: Vec<_> = facts
        .computed
        .implicit_enum_numbers("source.ts")
        .iter()
        .map(|at| at.line)
        .collect();
    assert_eq!(implicit, [1, 6]);
    for file in ["source.d.ts", "source.d.mts", "source.d.cts"] {
        assert!(facts.computed.implicit_enum_numbers(file).is_empty());
    }
}

#[test]
fn exp_acc_001_every_labelled_definition_is_found_where_it_is_labelled() {
    let mut checked = 0;
    let mut beyond_syntax = Vec::new();
    let mut failures = BTreeSet::new();
    for fixture in fixtures() {
        let labels: Value =
            serde_json::from_slice(&std::fs::read(fixture.join("labels.json")).unwrap()).unwrap();
        let mut files = BTreeMap::new();
        for label in labels["symbols"].as_array().unwrap() {
            let id = label["id"].as_str().unwrap();
            let file = label["file"].as_str().unwrap();
            let f = files.entry(file.to_string()).or_insert_with(|| {
                let grammar = Grammar::from_path(file).unwrap();
                extract(
                    grammar,
                    &std::fs::read(fixture.join("files").join(file)).unwrap(),
                )
            });
            let at = (&label["line"], &label["column"]);
            let number = |v: &Value| v.as_u64().unwrap() as u32;
            let (line, column) = (number(at.0), number(at.1));
            let extent = (number(&label["extent"][0]), number(&label["extent"][1]));
            if label["requires"] == "expansion" {
                // A macro makes it, so syntax sees only the macro's use (EXP-COV-002).
                assert!(f.definitions.iter().all(|d| d.name.at.line != line), "{id}");
                assert!(
                    f.sites
                        .iter()
                        .any(|s| s.kind == SiteKind::MacroCall && s.name.at.line == line),
                    "{id}"
                );
                beyond_syntax.push(id.to_string());
                continue;
            }
            checked += 1;
            // A file's module has an empty name. The facts give its extent.
            if id.ends_with('#') {
                assert_eq!(label["kind"], "module", "{id}");
                assert_eq!((line, column, extent), (1, 1, (1, f.lines)), "{id}");
                continue;
            }
            let found: Vec<_> = f
                .definitions
                .iter()
                .filter(|d| (d.name.at.line, d.name.at.column) == (line, column))
                .collect();
            let [d] = found[..] else {
                panic!("{id}: {} definitions at the label", found.len())
            };
            assert_eq!(d.name.text, label["name"].as_str().unwrap(), "{id}");
            assert_eq!(d.qualified_name, id.split_once('#').unwrap().1, "{id}");
            if (d.extent.first, d.extent.last) != extent {
                failures.insert((id.to_string(), "other lines"));
            }
            if serde_json::to_value(d.kind).unwrap() != label["kind"] {
                failures.insert((id.to_string(), "another kind"));
            }
        }
    }
    assert!(checked > 90, "{checked}");
    // And nothing else: a local taken for a definition would pass every check above.
    for fixture in fixtures() {
        let labels: Value =
            serde_json::from_slice(&std::fs::read(fixture.join("labels.json")).unwrap()).unwrap();
        let labelled: Vec<_> = labels["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        for (path, grammar, bytes) in sources() {
            let Ok(file) = path.strip_prefix(fixture.join("files")) else {
                continue;
            };
            let file = file.to_str().unwrap().replace('\\', "/");
            for d in extract(grammar, &bytes).definitions {
                let id = format!("{file}#{}", d.qualified_name);
                if !labelled.contains(&id.as_str()) {
                    failures.insert((id, "not labelled"));
                }
            }
        }
    }
    assert_eq!(beyond_syntax, ["src/generated.rs#parse_config_fast"]);
    // Exactly these, so that a repaired one has to leave the list.
    let known = KNOWN_FAILURES.map(|(id, what, _)| (id.to_string(), what));
    assert_eq!(failures, BTreeSet::from(known));
}

#[test]
fn exp_cov_002_a_broken_file_keeps_what_can_be_read_and_says_so() {
    for (grammar, source) in [
        (
            Grammar::Rust,
            "fn before() {}\nfn broken( { let = ; }\n\nfn after() {}\n",
        ),
        (
            Grammar::TypeScript,
            "function before() {}\nconst = = ;\nfunction after() {}\n",
        ),
        (
            Grammar::Python,
            "def before():\n    pass\n\nx = = 1\n\ndef after():\n    pass\n",
        ),
    ] {
        let f = facts(grammar, source);
        assert!(f.gaps.parse_errors > 0, "{grammar:?}");
        for name in ["before", "after"] {
            assert!(
                names(&f).contains(&name),
                "{grammar:?} {name}: {:?}",
                names(&f)
            );
        }
    }
}

#[test]
fn exp_acc_001_crlf_and_lf_copies_give_the_same_facts() {
    // Names that run over lines, as well as the fixtures.
    let mut all: Vec<(String, Grammar, Vec<u8>)> = sources()
        .into_iter()
        .map(|(p, g, b)| (p.display().to_string(), g, b))
        .collect();
    for (grammar, source) in [
        (
            Grammar::Rust,
            "use a::{\n    b,\n    c as d,\n};\nimpl a::\nB {\n    fn f() {}\n}\n",
        ),
        (
            Grammar::Python,
            "class A(B[\n    int,\n    str,\n]):\n    pass\n",
        ),
        (
            Grammar::TypeScript,
            "class A extends ns\n.Base {}\nimport {\n  a,\n} from './a';\n",
        ),
    ] {
        all.push((source.into(), grammar, source.into()));
    }
    for (name, grammar, bytes) in all {
        let lf = String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        assert_eq!(facts(grammar, &lf), facts(grammar, &crlf), "{name}");
    }
}

#[test]
fn exp_cov_002_very_deep_nesting_ends_and_reports_the_cut_off() {
    const DEPTH: usize = 50_000;
    let wrap = |open: &str, close: &str| (open.repeat(DEPTH), close.repeat(DEPTH));
    let cases = [
        (Grammar::Rust, "fn f() { ", wrap("(", ")"), " }"),
        (Grammar::Rust, "fn f() ", wrap("{", "}"), ""),
        (Grammar::Rust, "fn f() { a", wrap(".b()", ""), "; }"),
        (Grammar::Rust, "fn f() { let ", wrap("(", ")"), " = x; }"),
        (Grammar::Rust, "use ", wrap("a::{", "}"), ";"),
        (Grammar::TypeScript, "f(", wrap("[", "]"), ");"),
        (Grammar::TypeScript, "a", wrap(".b()", ""), ";"),
        (Grammar::TypeScript, "const ", wrap("[", "]"), " = x;"),
        (Grammar::Tsx, "const x = ", wrap("<a>", "</a>"), ";"),
        (Grammar::Python, "x = ", wrap("[", "]"), "\n"),
        (Grammar::Python, "a", wrap(".b()", ""), "\n"),
        (Grammar::Python, "", wrap("(", ")"), " = x\n"),
    ];
    // Less than any main thread has, so the caller's stack cannot be what saves it.
    std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(move || {
            for (grammar, before, (open, close), after) in cases {
                let source = format!("{before}{open}x{close}{after}");
                let f = facts(grammar, &source);
                assert!(
                    f.gaps.depth_cutoffs + f.gaps.parse_errors > 0,
                    "{grammar:?} {before:?}: {:?}",
                    f.gaps
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn exp_det_001_many_files_on_one_thread_give_what_one_at_a_time_gives() {
    let all = sources();
    let files: Vec<_> = all.iter().map(|(_, g, b)| (*g, b.as_slice())).collect();
    let one_by_one: Vec<_> = files.iter().map(|(g, b)| extract(*g, b)).collect();
    assert_eq!(extract_all(&files), one_by_one);
}

#[test]
fn exp_det_001_the_same_bytes_give_the_same_facts() {
    for (path, grammar, bytes) in sources() {
        let first = serde_json::to_string(&extract(grammar, &bytes)).unwrap();
        let again = serde_json::to_string(&extract(grammar, &bytes)).unwrap();
        assert_eq!(first, again, "{}", path.display());
        let stored: FileFacts = serde_json::from_str(&first).unwrap();
        assert_eq!(stored, extract(grammar, &bytes), "{}", path.display());
    }
}

#[test]
fn exp_acc_001_facts_that_do_not_say_what_is_replaced_are_refused() {
    let source = "class A:\n    def read(self): pass\n";
    let all = serde_json::to_value(extract(Grammar::Python, source.as_bytes())).unwrap();
    // Read as empty, either would let a replaced method be claimed as certain.
    for field in ["/assigned_members", "/scopes/0/reassigned"] {
        let mut old = all.clone();
        let (parent, name) = field.rsplit_once('/').unwrap();
        let object = old.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        assert!(object.remove(name).is_some(), "{field}");
        assert!(serde_json::from_value::<FileFacts>(old).is_err(), "{field}");
    }
}

#[test]
fn exp_cov_002_any_bytes_give_facts_and_no_panic() {
    for (_, grammar, bytes) in sources() {
        // Cut off anywhere, in the middle of a character too.
        for end in 0..=bytes.len() {
            extract(grammar, &bytes[..end]);
        }
        let mut damaged = bytes.clone();
        for i in (0..damaged.len()).step_by(7) {
            damaged[i] = 0xFF;
        }
        extract(grammar, &damaged);
    }
    let empty = facts(Grammar::Rust, "");
    assert_eq!((empty.lines, empty.definitions.len()), (1, 0));
}

#[test]
fn exp_acc_006_a_name_declared_twice_keeps_both_declarations() {
    for (grammar, source) in [
        (
            Grammar::Python,
            "if x:\n    def read():\n        pass\nelse:\n    def read():\n        pass\n",
        ),
        (
            Grammar::Rust,
            "#[cfg(unix)]\nfn read() {}\n#[cfg(not(unix))]\nfn read() {}\n",
        ),
    ] {
        let f = facts(grammar, source);
        assert_eq!(names(&f), ["read", "read~2"], "{grammar:?}");
        assert_eq!(f.scopes[0].names["read"].len(), 2, "{grammar:?}");
    }
    // Assigning to a variable again is not a second declaration.
    let f = facts(Grammar::Python, "count = 0\ncount = 1\n");
    assert_eq!(names(&f), ["count"]);
    // A function replaced by a value has two meanings, and the value is no symbol.
    let f = facts(Grammar::Python, "def f():\n    pass\nf = wrap(f)\n");
    assert!(matches!(
        f.scopes[0].names["f"][..],
        [Binding::Definition(_), Binding::Local { .. }]
    ));
    assert_eq!(names(&f), ["f"]);
    let f = facts(Grammar::Python, "from b import limit\nlimit = 3\n");
    assert!(f.definitions.is_empty());
}

#[test]
fn exp_acc_001_overloads_are_one_symbol_at_the_implementation() {
    let ts = "export function f(a: string): A;\nexport function f(a: number): B;\n\
              export function f(a: any) {}\nclass C {\n  m(a: string): void;\n  m(a: any) {}\n}\n\
              interface I {\n  g(a: A): void;\n  g(a: B): void;\n}\n";
    let f = facts(Grammar::TypeScript, ts);
    assert_eq!(names(&f), ["f", "C", "C.m", "I", "I.g"]);
    let extents: Vec<_> = f
        .definitions
        .iter()
        .map(|d| (d.extent.first, d.extent.last))
        .collect();
    assert_eq!(extents, [(1, 3), (4, 7), (5, 6), (8, 11), (9, 10)]);
    // The signatures' types are still used.
    for name in ["A", "B"] {
        assert!(f.sites.iter().any(|s| s.name.text == name), "{name}");
    }
    let py = "from typing import overload\n@overload\ndef f(a: int) -> int: ...\n\
              @overload\ndef f(a: str) -> str: ...\ndef f(a):\n    return a\n";
    let f = facts(Grammar::Python, py);
    assert_eq!(names(&f), ["f"]);
    let d = &f.definitions[0];
    assert_eq!((d.name.at.line, d.extent.first, d.extent.last), (6, 2, 7));
}

#[test]
fn exp_acc_001_attributes_and_decorators_belong_to_the_extent() {
    let rust = "/// Doc.\n#[inline]\n// Why.\n#[must_use]\nfn f() {}\n\
                impl T for S {\n    #[cold]\n    fn g(&self) {}\n}\n";
    let f = facts(Grammar::Rust, rust);
    assert_eq!(names(&f), ["f", "<S as T>.g"]);
    assert_eq!(
        (f.definitions[0].extent.first, f.definitions[1].extent.first),
        (2, 7)
    );
    let ts = "class C {\n  @log\n  @trace()\n  m() {}\n}\nconst o = { m() {} };\n";
    let f = facts(Grammar::TypeScript, ts);
    assert_eq!(names(&f), ["C", "C.m", "o", "o.m"]);
    assert_eq!(f.definitions[1].extent.first, 2);
    // A method of an object is not reached by its bare name.
    assert!(!f.scopes[0].names.contains_key("m"));
}

#[test]
fn exp_cov_002_calls_inside_macro_arguments_are_counted() {
    let f = facts(Grammar::Rust, "fn t() { assert_eq!(a(1), b.c(2)); }\n");
    assert_eq!(f.gaps.possible_macro_calls, 2);
}

/// EXP-PRIV-001: parsing runs nothing from the source, and the crate opens no files.
#[test]
fn exp_priv_001_the_crate_reads_no_files_and_starts_no_process() {
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut read = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            read += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            for barred in ["std::fs", "std::process", "std::net", "std::env", "File::"] {
                assert!(!text.contains(barred), "{}: {barred}", path.display());
            }
        }
    }
    assert!(read >= 7, "{read}");
}

#[test]
fn exp_acc_006_the_producer_names_the_grammar_that_is_locked() {
    let lock =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"))
            .unwrap()
            .replace("\r\n", "\n");
    for grammar in [
        Grammar::Rust,
        Grammar::TypeScript,
        Grammar::Tsx,
        Grammar::Python,
    ] {
        let p = grammar.producer();
        let entry = format!("name = \"{}\"\nversion = \"{}\"\n", p.name, p.version);
        assert!(lock.contains(&entry), "{entry}");
    }
}

/// The table of symbols in docs/design/graph-semantics.md.
#[test]
fn exp_acc_001_each_kind_of_declaration_is_a_symbol_or_not() {
    let cases: [(Grammar, &str, &[&str]); 3] = [
        (
            Grammar::Python,
            "X = 1\nX = 2\nclass C:\n    a = 1\n    b: int\n    c, d = 1, 2\n    a = 3\n    a, b = 2, 3\n    (a, b) = 4, 5\n\
             \x20   def f(self):\n        self.e = 1\ndef g():\n    h = 1\n    class I:\n        pass\n\
             p, (q, *r) = 1, (2, 3)\nX, s = 1, 2\nfor t in []:\n    pass\ntype Al = int\n",
            &[
                "X variable",
                "C class",
                "C.a field",
                "C.b field",
                "C.c field",
                "C.d field",
                "C.f method",
                "g function",
                "g.I class",
                "p variable",
                "q variable",
                "r variable",
                "s variable",
                "Al type_alias",
            ],
        ),
        (
            Grammar::TypeScript,
            "interface I { a: { b: string }; m(): void }\ntype T = { c: string; n(): void };\n\
             enum U { A, B = 2, \"C\" = 3 }\n\
             class C { d = 1; constructor(private e: number, readonly f: string, g: number) {} }\n\
             namespace N { const h = 1; }\nconst o = { k: 1, l: () => 1 };\n\
             function p() { const x = () => 1; const y = function z() {}; interface J { q: A } }\n\
             const { u: v, w = 1, ...rest } = y; const [z0] = y;\n\
             namespace geo.shapes { export function area() {} }\n\
             interface K { \"read\": string; \"go\"(): void; [k]: number }\n\
             class M { [x]() {} [y] = 1; #z = 1; #w() {} } interface L { [x](): void }\n\
             const ob = { [x]() {} };\n\
             let la = () => 1; var va = function () {}; let [de] = y; var n2 = 1;\n",
            &[
                "I interface",
                "I.a field",
                "I.m method",
                "T type_alias",
                "U enum",
                "U.A enum_member",
                "U.B enum_member",
                "U.C enum_member",
                "C class",
                "C.d field",
                "C.constructor method",
                "C.e field",
                "C.f field",
                "N module",
                "N.h constant",
                "o constant",
                "p function",
                "p.J interface",
                "p.J.q field",
                "v constant",
                "w constant",
                "rest constant",
                "z0 constant",
                "geo module",
                "geo.shapes module",
                "geo.shapes.area function",
                "K interface",
                "K.read field",
                "K.go method",
                "M class",
                "M.#z field",
                "M.#w method",
                "L interface",
                "ob constant",
                "la variable",
                "va variable",
                "de variable",
                "n2 variable",
            ],
        ),
        (
            Grammar::Rust,
            "struct S { a: u32 }\nenum E { V, W(u32) }\ntrait T { const K: u32; }\n\
             impl T for S { const K: u32 = 1; }\n\
             fn f() { const L: u32 = 1; static M: u32 = 2; struct Inner; let n = || 1; }\n\
             enum F { A { value: u8 }, B { value: u8 } }\n",
            &[
                "S struct",
                "S.a field",
                "E enum",
                "E.V enum_member",
                "E.W enum_member",
                "T interface",
                "T.K constant",
                "<S as T>.K constant",
                "f function",
                "f.L constant",
                "f.M constant",
                "f.Inner struct",
                "F enum",
                "F.A enum_member",
                "F.A.value field",
                "F.B enum_member",
                "F.B.value field",
            ],
        ),
    ];
    for (grammar, source, expected) in cases {
        let f = facts(grammar, source);
        assert_eq!(f.gaps.parse_errors, 0, "{grammar:?}");
        let found: Vec<_> = f
            .definitions
            .iter()
            .map(|d| {
                let kind = serde_json::to_value(d.kind).unwrap();
                format!("{} {}", d.qualified_name, kind.as_str().unwrap())
            })
            .collect();
        assert_eq!(found, expected, "{grammar:?}");
    }
}

#[test]
fn exp_acc_001_a_symbol_is_where_its_name_is_first_written() {
    let at = |grammar, source: &str, name: &str| {
        let f = facts(grammar, source);
        let found: Vec<_> = f
            .definitions
            .iter()
            .filter(|d| d.qualified_name == name)
            .map(|d| (d.name.at.line, d.name.at.column))
            .collect();
        found
    };
    let class = "class C:\n    a = 1\n    a, b = 2, 3\n    (a, b) = 4, 5\n";
    assert_eq!(at(Grammar::Python, class, "C.a"), [(2, 5)]);
    assert_eq!(at(Grammar::Python, class, "C.b"), [(3, 8)]);
    // Inside the quotes.
    let quoted = "enum E { \"Ready\" = 1 }\ninterface I { \"read\": string }\n";
    assert_eq!(at(Grammar::TypeScript, quoted, "E.Ready"), [(1, 11)]);
    assert_eq!(at(Grammar::TypeScript, quoted, "I.read"), [(2, 16)]);
}

#[test]
fn exp_cov_002_a_parameter_property_is_one_declaration() {
    let f = facts(
        Grammar::TypeScript,
        "class Box { constructor(private port: number, host: string) {} }\n",
    );
    let held: Vec<_> = f
        .scopes
        .iter()
        .flat_map(|s| &s.names)
        .filter_map(|(name, bound)| match bound[..] {
            [Binding::Local { ref holds, .. }] => Some((name.as_str(), holds.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(held, [("host", Holds::Unknown), ("port", Holds::Property)]);
}

#[test]
fn exp_acc_002_a_default_in_a_pattern_is_a_use_and_binds_nothing() {
    let f = facts(
        Grammar::TypeScript,
        "const { a = first(), [key]: b } = x;\nfunction f([c = second]) {}\n",
    );
    let sites: Vec<_> = f.sites.iter().map(|s| s.name.text.as_str()).collect();
    // `a` is read from `x`. What a computed key reads has no name.
    assert_eq!(sites, ["a", "first", "key", "x", "second"]);
    let bound: Vec<_> = f.scopes.iter().flat_map(|s| s.names.keys()).collect();
    assert_eq!(bound, ["a", "b", "f", "c"]);
}

/// No name is empty, and every reference between the parts of the facts holds.
fn assert_sound(f: &FileFacts, source: &[u8]) {
    let shown = String::from_utf8_lossy(source);
    for d in &f.definitions {
        // An empty qualified name is the file's own module's.
        assert!(!d.name.text.is_empty(), "{shown}");
        assert!(!d.qualified_name.is_empty(), "{shown}");
        let parts = &d.qualified_name;
        assert!(!parts.contains("..") && !parts.ends_with('.'), "{shown}");
        if let Some(body) = d.body {
            let owner = f.scopes[body].definition.map(|o| &f.definitions[o]);
            assert_eq!(owner, Some(d), "{shown}");
        }
    }
    for scope in &f.scopes {
        assert!(scope.definition.is_none_or(|d| d < f.definitions.len()));
        assert_ne!(scope.type_name.as_deref(), Some(""), "{shown}");
        assert!(scope.bases.iter().all(|b| !b.is_empty()), "{shown}");
        for (name, bound) in &scope.names {
            assert!(!name.is_empty() && !bound.is_empty(), "{shown}");
            for binding in bound {
                match binding {
                    Binding::Definition(d) if name != "default" => {
                        assert_eq!(&f.definitions[*d].name.text, name, "{shown}");
                    }
                    Binding::Definition(d) => assert!(*d < f.definitions.len()),
                    Binding::Import(i) => assert!(*i < f.imports.len()),
                    Binding::Local { written_type, .. } => {
                        assert_ne!(written_type.as_deref(), Some(""), "{shown}");
                    }
                }
            }
        }
    }
    assert!(f.sites.iter().all(|s| !s.name.text.is_empty()), "{shown}");
    for i in &f.imports {
        for token in [&i.member, &i.local_name].into_iter().flatten() {
            assert!(!token.text.is_empty(), "{shown}");
        }
    }
}

/// Error recovery can invent a name that has no text. What is beside it, and inside what it
/// would have named, is still read.
#[test]
fn exp_cov_002_a_name_that_error_recovery_invents_is_left_out() {
    let cases: [(Grammar, &str, &[&str], &str); 7] = [
        (
            Grammar::TypeScript,
            "x({ () { helper(); } });\nfunction near() {}\n",
            &["near"],
            "helper",
        ),
        (
            Grammar::TypeScript,
            "class C { () { helper(); } near() {} }",
            &["C", "C.near"],
            "helper",
        ),
        (
            Grammar::TypeScript,
            "export default { () { helper(); } };",
            &[],
            "helper",
        ),
        (Grammar::TypeScript, "x = !;", &[], "x"),
        (
            Grammar::TypeScript,
            "import { helper as } from 'x';",
            &[],
            "",
        ),
        (Grammar::Rust, "fn f(a: &) { helper(a); }", &["f"], "helper"),
        (
            Grammar::Python,
            "@a.(b)\ndef near():\n    pass\n",
            &["near"],
            "b",
        ),
    ];
    for (grammar, source, definitions, site) in cases {
        let f = facts(grammar, source);
        assert!(f.gaps.parse_errors > 0, "{source}");
        assert_sound(&f, source.as_bytes());
        let found: Vec<_> = f.definitions.iter().map(|d| &d.qualified_name).collect();
        assert_eq!(found, definitions, "{source}");
        assert!(
            site.is_empty() || f.sites.iter().any(|s| s.name.text == site),
            "{source}"
        );
    }
    // Each fixture cut off anywhere, and without each of its words.
    for (_, grammar, bytes) in sources() {
        for start in 0..bytes.len() {
            let word = bytes[start..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                .count();
            let rest = &bytes[start + word.max(1)..];
            for source in [bytes[..start].to_vec(), [&bytes[..start], rest].concat()] {
                assert_sound(&extract(grammar, &source), &source);
            }
        }
    }
}

/// Name, whether it is a property, its lines, and the line and lines of each other declaration.
fn declared(f: &FileFacts) -> Vec<String> {
    let lines = |l: Lines| format!("{}-{}", l.first, l.last);
    let one = |d: &Definition| {
        let more = d.declarations.iter();
        let more: Vec<_> = more
            .map(|m| format!("{}:{} {}", m.at.line, m.at.column, lines(m.extent)))
            .collect();
        let property = if d.property { "property " } else { "" };
        format!(
            "{property}{} {} {more:?}",
            d.qualified_name,
            lines(d.extent)
        )
    };
    f.definitions.iter().map(one).collect()
}

#[test]
fn exp_acc_001_the_accessors_of_a_property_are_one_symbol_at_the_first() {
    let py = "class Box:\n    @property\n    def value(self):\n        return 1\n    @value.setter\n    \
              def value(self, given):\n        def inner(): pass\n    def values(self): pass\n    \
              @value.deleter\n    def value(self): pass\n";
    assert_eq!(
        declared(&facts(Grammar::Python, py)),
        [
            "Box 1-10 []",
            // The setter follows it. The deleter stands apart, so it has only its own lines.
            r#"property Box.value 2-7 ["6:9 5-7", "10:9 9-10"]"#,
            "Box.value.inner 7-7 []",
            "Box.values 8-8 []",
        ]
    );
    let ts = "class Box {\n  get value() { return 1; }\n  set value(x) {}\n  static get value() { return 2; }\n  \
              get #own() { return 1; }\n  set #own(x) {}\n}\ninterface I {\n  get size(): A;\n  \
              set size(x: B);\n}\nconst o = {\n  get at() { return 1; },\n  set at(x) {},\n};\n\
              const p = { get at() { return 1; } };\nconst q = {\n  get at() { return 1; },\n  // Same.\n\n  \
              set at(x) {},\n};\nconst r = {\n  get at() { return 1; },\n  key: 1,\n  set at(x) {},\n};\n";
    assert_eq!(
        declared(&facts(Grammar::TypeScript, ts)),
        [
            "Box 1-7 []",
            r#"property Box.value 2-3 ["3:7 3-3"]"#,
            "property Box.value~2 4-4 []",
            r#"property Box.#own 5-6 ["6:7 6-6"]"#,
            "I 8-11 []",
            r#"property I.size 9-10 ["10:7 10-10"]"#,
            "o 12-15 []",
            r#"property o.at 13-14 ["14:7 14-14"]"#,
            "p 16-16 []",
            "property p.at 16-16 []",
            "q 17-22 []",
            // A comment and a blank line do not part them. A key does.
            r#"property q.at 18-21 ["21:7 21-21"]"#,
            "r 23-27 []",
            r#"property r.at 24-24 ["26:7 26-26"]"#,
        ]
    );
}

#[test]
fn exp_acc_001_only_accessors_of_one_property_are_joined() {
    // Another property's setter, a decorator that is not `property`, a function that took the
    // name in between, and one outside a class.
    let py = "class A:\n    @property\n    def x(self): pass\n    @x.setter\n    def y(self, v): pass\n    \
              @cached_property\n    def z(self): pass\n    @z.setter\n    def z(self, v): pass\n    \
              @property\n    def w(self): pass\n    w = 1\n    @w.setter\n    def w(self, v): pass\n\
              @property\ndef f(self): pass\n@f.setter\ndef f(self, v): pass\n";
    let f = facts(Grammar::Python, py);
    assert!(f.definitions.iter().all(|d| d.declarations.is_empty()));
    let properties: Vec<_> = f.definitions.iter().filter(|d| d.property).collect();
    let properties: Vec<_> = properties.iter().map(|d| &d.qualified_name).collect();
    assert_eq!(properties, ["A.x", "A.w"]);
    // Methods that are only called `get` and `set`, and names that are computed.
    let ts = "class A {\n  get() {}\n  set() {}\n  get [k]() { return 1; }\n  set [k](x) {}\n}\n";
    let f = facts(Grammar::TypeScript, ts);
    assert!(f.definitions.iter().all(|d| d.declarations.is_empty()));
    assert!(f.definitions.iter().all(|d| !d.property));
}

#[test]
fn exp_acc_001_overload_signatures_are_declarations() {
    let ts = "export function f(a: string): A;\nexport function f(a: number): B;\n\
              export function f(a: any) {}\nexport function g() {}\n";
    let expected = [r#"f 1-3 ["1:17 1-1", "2:17 2-2"]"#, "g 4-4 []"];
    assert_eq!(declared(&facts(Grammar::TypeScript, ts)), expected);
    let py = "@overload\ndef f(a: int) -> int: ...\ndef f(a):\n    return a\ndef g(): pass\n";
    let expected = [r#"f 1-4 ["2:5 1-2"]"#, "g 5-5 []"];
    assert_eq!(declared(&facts(Grammar::Python, py)), expected);
}

#[test]
fn exp_acc_001_typescript_declarations_that_merge_are_one_symbol() {
    let lines = [
        "interface A { x: B }",
        "// Same.",
        "",
        "export class A { y() {} }",
        "function other() {}",
        "namespace A { export function make() {} }",
        "function f(a: string): B;",
        "function f(a: any) {}",
        "namespace f.inner { export const one = 1; }",
        "enum E { P }",
        "enum E { Q }",
        // Beside a value, an interface is a symbol of its own.
        "interface V { x: B }",
        "const V = 1;",
        "interface V { y: B }",
        "namespace N { interface A { z: B } }",
        "namespace N { interface A { z: B } }",
    ];
    let expected = [
        // The interface directly before the class is in its lines. The namespace stands apart.
        r#"A 1-4 ["1:11 1-1", "6:11 6-6"]"#,
        "A.x 1-1 []",
        "A.y 4-4 []",
        "other 5-5 []",
        "A.make 6-6 []",
        r#"f 7-9 ["7:10 7-7", "9:11 9-9"]"#,
        "f.inner 9-9 []",
        "f.inner.one 9-9 []",
        r#"E 10-11 ["11:6 11-11"]"#,
        "E.P 10-10 []",
        "E.Q 11-11 []",
        r#"V 12-12 ["14:11 14-14"]"#,
        "V.x 12-12 []",
        "V~2 13-13 []",
        "V.y 14-14 []",
        // Two blocks are two scopes, so what is in them stays apart.
        r#"N 15-16 ["16:11 16-16"]"#,
        "N.A 15-15 []",
        "N.A.z 15-15 []",
        "N.A~2 16-16 []",
        "N.A~2.z 16-16 []",
    ];
    let f = facts(Grammar::TypeScript, &lines.join("\n"));
    assert_eq!(declared(&f), expected);
    // It is exported once, although the declaration that says so comes second.
    let exported: Vec<_> = f.exports.iter().filter(|e| e.scope == 0).collect();
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].exported.text, "A");
    // `namespace f.inner` exports `inner` from `f`.
    let inner = f.exports.iter().find(|e| e.exported.text == "inner");
    let holder = f.scopes[inner.unwrap().scope].definition.unwrap();
    assert_eq!(f.definitions[holder].qualified_name, "f");
}

/// The name of a local's written type is what it was before ZEXP-138, which the checks from
/// before read: the arguments that its rules need stand beside it, and are never cut out of it
/// again (EXP-COV-002).
#[test]
fn a_local_keeps_the_name_of_its_type_apart_from_the_arguments() {
    let cases = [
        ("A", "A", None),
        ("&mut A", "A", None),
        ("A<u8>", "A", Some("A<u8>")),
        ("&'static A\n<u8>", "A", Some("A<u8>")),
        ("A/*c*/<u8>", "A", Some("A<u8>")),
        ("Vec<u8>::Item", "Vec<u8>::Item", None),
        (
            "Vec<u8>::Item<u8>",
            "Vec<u8>::Item",
            Some("Vec<u8>::Item<u8>"),
        ),
        (
            "<A<u8> as T>::Item<u8>",
            "<A<u8> as T>::Item",
            Some("<A<u8> as T>::Item<u8>"),
        ),
        ("dyn T<u8>", "dyn T<u8>", None),
    ];
    for (written, name, full) in cases {
        let source = format!("fn f(x: {written}) {{}}\n");
        let facts = extract(Grammar::Rust, source.as_bytes());
        let found = facts.scopes.iter().find_map(|scope| {
            scope
                .names
                .get("x")?
                .iter()
                .find_map(|binding| match binding {
                    Binding::Local {
                        written_type,
                        full_type,
                        ..
                    } => Some((written_type.as_deref(), full_type.as_deref())),
                    _ => None,
                })
        });
        assert_eq!(found, Some((Some(name), full)), "{written:?}");
    }
}

/// EXP-ACC-003, EXP-COV-002. These declarations have no callers. The type
/// annotation on line 4 cannot pass a value. The query on line 5 reads a
/// value name. On line 6 only the first ParseMode is in a type position.
#[test]
fn exp_acc_003_type_only_is_proved_at_the_use() {
    let ts = "class Parser {}\n\
              function parse() {}\n\
              enum ParseMode { Fast }\n\
              let parser: Parser;\n\
              type Callback = typeof parse;\n\
              let mode: ParseMode = ParseMode.Fast;\n\
              const saved = parse;\n";
    for grammar in [Grammar::TypeScript, Grammar::Tsx] {
        let f = facts(grammar, ts);
        assert_eq!(f.gaps, Default::default());
        let types = f.type_only_sites();
        let places: Vec<_> = f
            .sites
            .iter()
            .filter(|s| matches!(s.name.text.as_str(), "Parser" | "parse" | "ParseMode"))
            .map(|s| (s.name.at.line, s.name.at.column, types.contains(&s.name.at)))
            .collect();
        assert_eq!(
            places,
            [
                (4, 13, true),
                (5, 24, false),
                (6, 11, true),
                (6, 23, false),
                (7, 15, false)
            ]
        );
    }
}

/// EXP-COV-002. A namespace prefix, a runtime base class and a computed
/// property in a type must not be excused by the surrounding type syntax.
#[test]
fn exp_cov_002_type_context_is_not_enough() {
    let ts = "namespace API { export class Parser {} }\n\
              type Alias = API.Parser;\n\
              class Runtime extends API.Parser {}\n\
              type Factory = typeof API.Parser;\n\
              type Fields = { [key]: string };\n";
    let f = facts(Grammar::TypeScript, ts);
    assert_eq!(f.gaps, Default::default());
    let types = f.type_only_sites();
    let at = zexplore_syntax::facts::Position {
        line: 2,
        column: 18,
    };
    assert_eq!(types, [at].into());
    let broken = facts(Grammar::TypeScript, &format!("{ts}type Broken = ("));
    assert!(broken.gaps.parse_errors > 0);
    assert!(broken.type_only_sites().is_empty());
    let py = facts(Grammar::Python, "def f(arg: Parser): pass\n");
    assert!(py.type_only_sites().is_empty());
}

/// EXP-ACC-003, EXP-COV-002. With tsc 5.9.3 --experimentalDecorators
/// --emitDecoratorMetadata, design:type, design:paramtypes and
/// design:returntype can name Parser at runtime. Keep the whole annotation
/// open even when tsc emits only Box or Object. Local types are erased.
#[test]
fn exp_cov_002_decorator_metadata_can_take_a_value_from_an_annotation() {
    let source = r#"declare function inject(...args: any[]): any;
class Parser {}
class Box<T> {}
@inject()
export class Service implements Parser {
    @inject() prop!: Parser;
    constructor(private p: Parser) {}
    @inject() run(a: Parser): Parser {
        interface Shape { prop: Parser }
        type Item = Parser;
        let local: Parser = a;
        return local;
    }
    @inject() get item(): Parser { return this.p }
    set item(p: Parser) { this.p = p; }
    @inject() nested!: Box<Parser>;
    @inject() union!: Parser | string;
}
"#;
    for grammar in [Grammar::TypeScript, Grammar::Tsx] {
        for decorated in [true, false] {
            let ts = if decorated {
                source.to_owned()
            } else {
                source.replace("@inject()", "")
            };
            let f = facts(grammar, &ts);
            assert_eq!(f.gaps, Default::default());
            let types = f.type_only_sites();
            let places: Vec<_> = f
                .sites
                .iter()
                .filter(|s| s.name.text == "Parser")
                .map(|s| (s.name.at.line, types.contains(&s.name.at)))
                .collect();
            let member = !decorated;
            assert_eq!(
                places,
                [
                    (5, true),
                    (6, member),
                    (7, member),
                    (8, member),
                    (8, member),
                    (9, true),
                    (10, true),
                    (11, true),
                    (14, member),
                    (15, member),
                    (16, member),
                    (17, member)
                ]
            );
        }
    }
}

/// One decorator anywhere on the class suffices, even on a later member.
/// Legacy tsc rejects decorators in class expressions (TS1206). Treat
/// their annotations with the same caution when the grammar accepts them.
#[test]
fn exp_cov_002_one_decorator_affects_just_its_class() {
    for class in [
        "@inject() class A { p!: Parser; constructor(a: Parser) {} }",
        "@inject() export class A { p!: Parser; constructor(a: Parser) {} }",
        "class A { p!: Parser; @inject() q!: Parser; }",
        "class A { p!: Parser; @inject() get q(): Parser { return this.p } }",
        "class A { p!: Parser; @inject() m(a: Parser) {} }",
        "class A { p!: Parser; m(@inject() a: Parser) {} }",
        "class A { p!: Parser; constructor(@inject() a: Parser) {} }",
        "const A = class { @inject() p!: Parser; q!: Parser; };",
        "@inject() export default class { p!: Parser; constructor(a: Parser) {} }",
    ] {
        let twin = class
            .replace("@inject()", "")
            .replace(" A ", " B ")
            .replace("export default class", "class B");
        let ts = format!(
            "declare function inject(...args: any[]): any;\nclass Parser {{}}\n{class}\n{twin}"
        );
        for grammar in [Grammar::TypeScript, Grammar::Tsx] {
            let f = facts(grammar, &ts);
            assert_eq!(f.gaps, Default::default(), "{class}");
            let types = f.type_only_sites();
            let uses: Vec<_> = f
                .sites
                .iter()
                .filter(|s| s.name.text == "Parser")
                .map(|s| types.contains(&s.name.at))
                .collect();
            assert_eq!(uses, [false, false, true, true], "{class}");
        }
    }
}
