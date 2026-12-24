//! EXP-COV-003: an answer about uses is complete only if every place that writes the name has a
//! record. These tests leave out records on purpose, as a resolver with a gap does.
//!
//! Each project has two functions with similar names. For `config`'s, the expected uses are:
//!
//! | | Python | TypeScript |
//! | --- | --- | --- |
//! | Import | `main.py` 1:20 | `main.ts` 1:10 |
//! | Call in `run` | `main.py` 4:12 | `main.ts` 4:10 |
//! | Not a use | `parse_config_line`, the comment, the text, the local in `hidden` | The same |
//!
//! The parser can place each of them. What it cannot place is in the tests below.
use super::*;
use crate::records::{Places, Subject, Wanted, without_record};
use zexplore_index::store::{StoredDefinition, StoredEdge};

const PYTHON: [(&str, &str); 2] = [
    (
        "config.py",
        "def parse_config(text):\n    return text\n\ndef parse_config_line(text):\n    return text\n",
    ),
    (
        "main.py",
        "from config import parse_config\n\ndef run(text):\n    return parse_config(text)\n\n\
         def hidden(parse_config):\n    # parse_config(text) is not a call.\n    \
         print(\"no parse_config here\")\n    return parse_config\n",
    ),
];
const TYPESCRIPT: [(&str, &str); 2] = [
    (
        "config.ts",
        "export function parseConfig(text: string) {\n  return text;\n}\n\
         export function parseConfigLine(text: string) {\n  return text;\n}\n",
    ),
    (
        "main.ts",
        "import { parseConfig } from \"./config\";\n\nexport function run(text: string) {\n  \
         return parseConfig(text);\n}\nexport function hidden(parseConfig: string) {\n  \
         // parseConfig(text) is not a call.\n  console.log(\"no parseConfig here\");\n  \
         return parseConfig;\n}\n",
    ),
];

/// The two uses, for a file with the extension.
fn uses_in(extension: &str) -> Vec<Value> {
    let (name, column, call) = match extension {
        "py" => ("parse_config", 20, 12),
        _ => ("parseConfig", 10, 10),
    };
    let (main, config) = (
        format!("main.{extension}"),
        format!("config.{extension}#{name}"),
    );
    vec![
        edge(
            "imports",
            &format!("{main}#"),
            (&main, 1, column, name),
            exact(&config),
        ),
        edge(
            "calls",
            &format!("{main}#run"),
            (&main, 4, call, name),
            exact(&config),
        ),
    ]
}

/// Asks for the uses of `name`, defined in the first file, and says what keeps the answer from
/// being complete.
fn missing(id: &str, files: &[(&str, &str)], edges: &[Value], name: &str) -> Vec<String> {
    let project = Project::new(&format!("records-{id}"), files, edges);
    let result = project.ask(in_file(name, files[0].0));
    let (places, total) = unresolved(&result);
    assert_eq!(places.len() as u64, total);
    // The place is the only reason.
    assert_eq!(
        codes(&result).len(),
        usize::from(total > 0),
        "{:?}",
        codes(&result)
    );
    assert_eq!(result.status == Status::Complete, total == 0);
    places
}

#[test]
fn exp_cov_003_a_use_that_the_resolver_leaves_out_is_named() {
    for (files, extension, name) in [
        (PYTHON, "py", "parse_config"),
        (TYPESCRIPT, "ts", "parseConfig"),
    ] {
        let uses = uses_in(extension);
        assert_eq!(missing(extension, &files, &uses, name), [""; 0]);
        for left_out in 0..uses.len() {
            let mut known = uses.clone();
            let site = known.remove(left_out)["site"].clone();
            let place = format!("main.{extension}:{}:{}", site["line"], site["column"]);
            let id = format!("{extension}-{left_out}");
            assert_eq!(missing(&id, &files, &known, name), [place]);
        }
        // Nobody uses this one, and that is still certain.
        let id = format!("{extension}-line");
        let line = [name, if extension == "py" { "_line" } else { "Line" }].concat();
        assert_eq!(missing(&id, &files, &uses, &line), [""; 0]);
    }
}

/// The forms for which main said `complete` without them (ZEXP-99). They have no edge here,
/// whatever the resolver does with them now.
#[test]
fn exp_cov_003_a_form_that_the_resolver_does_not_know_is_named() {
    let keys = "export enum Flags {\n  IS_REF = 1,\n}\nexport type Turn = (n: number) => number;\n\
                export const KEY = Symbol();\n";
    let uses = "import { Flags, KEY, Turn } from \"./keys\";\nclass Ref {\n  \
                readonly [Flags.IS_REF] = true;\n}\ntype Slots = { [KEY]?: number };\n\
                export const twice: Turn = (n) => n * 2;\n";
    let files = [("keys.ts", keys), ("uses.ts", uses)];
    let import = |name, column| {
        let to = exact(&format!("keys.ts#{name}"));
        edge("imports", "uses.ts#", ("uses.ts", 1, column, name), to)
    };
    let imports = [import("Flags", 10), import("KEY", 17), import("Turn", 22)];
    for (name, place) in [
        ("IS_REF", "uses.ts:3:19"),
        ("Flags", "uses.ts:3:13"),
        ("KEY", "uses.ts:5:17"),
        ("Turn", "uses.ts:6:21"),
    ] {
        assert_eq!(missing(name, &files, &imports, name), [place], "{name}");
    }
}

/// One file with a function `parse` and one line more, which has no edge.
#[test]
fn exp_cov_003_a_place_without_an_edge_needs_another_proof() {
    let python = [
        // Shown to be something else.
        ("def f(parse):\n    return parse", None),
        ("def f():\n    parse = 1\n    return parse", None),
        ("def f():\n    parse = 1\n    parse = 2", None),
        ("print([parse for parse in range(3)])", None),
        ("print(end='', parse=1)", None),
        ("print('could not parse(x)')", None),
        // Characters outside ASCII do not make a text a name.
        (
            "'''Wie man \u{2014} parse \u{2014} \u{fc}bersetzt.'''",
            None,
        ),
        ("print('\\ud83d', '\\uffff', '\\N{BULLET}')", None),
        ("__all__ = ['parse']", None),
        // Not shown.
        ("parse(1)", Some("3:1")),
        ("print(parse)", Some("3:7")),
        (
            "class A:\n    def f(self):\n        self.parse = 1",
            Some("5:14"),
        ),
        // Another function has a local of the name, and this one does not.
        ("def f(parse):\n    pass\nprint(parse)", Some("5:7")),
        // The method's own name is not seen from the function in it.
        (
            "class A:\n    def f(self):\n        def g(parse): pass\n        return parse",
            Some("6:16"),
        ),
        // Read before the new name is there.
        ("def f(parse=parse): pass", Some("3:13")),
        ("def f(parse: parse): pass", Some("3:14")),
        ("f = lambda parse=parse: parse", Some("3:18")),
        ("print([parse for parse in parse(1)])", Some("3:27")),
        // Text that something may turn into a call.
        ("print('parse')", Some("3:8")),
        ("print('m.parse')", Some("3:8")),
        ("print('p\\x61rse')", Some("3:8")),
        ("print('pa\\\nrse')", Some("3:8")),
        ("def f(a: 'list[parse]'): pass", Some("3:11")),
    ];
    let typescript = [
        ("function f(parse: number) { return parse; }", None),
        (
            "const f = (a: number) => { const parse = a; return parse; };",
            None,
        ),
        ("const f = { parse: 1 };", None),
        ("console.log(`could not parse ${1}`);", None),
        ("function f<parse>(a: parse) {}", None),
        ("parse(1);", Some("3:1")),
        ("const f = { parse };", Some("3:13")),
        // A type parameter does not hide a function.
        ("function f<parse>() { return parse(1); }", Some("3:30")),
        // A pattern takes a member, also under another name.
        (
            "function f(a: any) { const { parse } = a; return parse; }",
            Some("3:30"),
        ),
        (
            "function f(a: any) { const { parse: b } = a; return b; }",
            Some("3:30"),
        ),
        ("function f({ parse = 1 }) { return parse; }", Some("3:14")),
        // The other file can give it any name.
        ("export = parse;", Some("3:10")),
        ("const f: typeof parse = (n) => n;", Some("3:17")),
        ("console.log('parse');", Some("3:14")),
        ("p\\u0061rse(1);", Some("3:1")),
    ];
    let python = python.map(|(line, place)| ("m.py", "def parse(x):\n    return x\n", line, place));
    let typescript = typescript.map(|(line, place)| {
        (
            "m.ts",
            "export function parse(x: number) {\n  return x; }\n",
            line,
            place,
        )
    });
    for (i, (path, start, line, place)) in python.into_iter().chain(typescript).enumerate() {
        let text = format!("{start}{line}\n");
        let found = missing(&format!("form-{i}"), &[(path, &text)], &[], "parse");
        let expected: Vec<_> = place.map(|at| format!("{path}:{at}")).into_iter().collect();
        assert_eq!(found, expected, "{line}");
    }
}

/// Python takes several spellings for one name.
#[test]
fn exp_cov_003_a_name_outside_ascii_is_found_in_every_spelling() {
    let text = "def m\u{b5}(x):\n    return x\nprint('m\\N{GREEK SMALL LETTER MU}')\nm\u{3bc}(1)\n";
    let found = missing("unicode", &[("m.py", text)], &[], "m\u{b5}");
    assert_eq!(found, ["m.py:3:8", "m.py:4:1"]);
}

/// A file is only read as code if it can have the name, and an escape can hide that.
#[test]
fn exp_cov_003_an_escape_hides_no_file() {
    let own = ("a.ts", "export function parse(n) { return n }\n");
    for (line, hidden) in [
        (r"load('par\se');", true),
        (r"load('p\u0061rse');", true),
        ("load('par\\\nse');", true),
        (r"x = /\w+\d/;", false),
        (r"load('\parse');", true),
        (r"load('p\ar\se');", true),
        ("load('par\\\r\nse');", true),
        ("load('par\\\u{2028}se');", true),
        ("load('par\\\n\\se');", true),
    ] {
        let found = missing("escape", &[own, ("b.ts", line)], &[], "parse");
        let expected: &[&str] = if hidden { &["b.ts:1:7"] } else { &[] };
        assert_eq!(found, expected, "{line}");
    }
}

/// A key names a member of something. For a function of a module that is something else, and for a
/// method it may be the method.
#[test]
fn exp_cov_003_a_key_may_name_a_method() {
    let text = "export interface Source {\n  read(): string;\n}\nexport function read() {}\n\
                export const made = { read: () => \"\" };\n";
    let project = Project::new("records-key-and-function", &[("m.ts", text)], &[]);
    let result = project.ask(references("read"));
    assert_eq!(codes(&result), ["several_symbols"]);
    let only = text.replace("export function read() {}", "");
    let places = missing("key", &[("m.ts", &only)], &[], "read");
    assert_eq!(places, ["m.ts:5:23"]);
}

/// A call that names a base method can run the one that overrides it, so it is no use of
/// something else.
#[test]
fn exp_cov_003_a_call_of_an_overridden_method_may_run_this_one() {
    let base = "class Base:\n    def read(self): pass\n    def run(self):\n        self.read()\n";
    let own = "from base import Base\nclass Own(Base):\n    def read(self): pass\n";
    let files = [("own.py", own), ("base.py", base)];
    let call = |to| {
        edge(
            "calls",
            "base.py#Base.run",
            ("base.py", 4, 14, "read"),
            exact(to),
        )
    };
    let overrides = edge(
        "overrides",
        "own.py#Own.read",
        ("own.py", 3, 9, "read"),
        exact("base.py#Base.read"),
    );
    let only_base = [call("base.py#Base.read"), overrides];
    assert_eq!(
        missing("base", &files, &only_base, "read"),
        ["base.py:4:14"]
    );
    // The question about the base method has it as a use.
    let project = Project::new("records-of-base", &files, &only_base);
    let result = project.ask(in_file("read", "base.py"));
    assert_eq!(
        (result.status, sites(&result)),
        (Status::Complete, vec!["calls base.py:4:14".into()])
    );
}

/// A guess does not show that something else is meant.
#[test]
fn exp_cov_003_a_guess_is_no_proof() {
    let mut files = PYTHON.to_vec();
    files.push(("legacy.py", "def parse_config(text):\n    return [text]\n"));
    let mut uses = uses_in("py");
    uses[1]["to"] = json!("legacy.py#parse_config");
    // Shown to be the other one.
    assert_eq!(missing("shown", &files, &uses, "parse_config"), [""; 0]);
    uses[1]["evidence"] = json!("inferred");
    assert_eq!(
        missing("guess", &files, &uses, "parse_config"),
        ["main.py:4:12"]
    );
}

/// The path of an import says nothing about a symbol if the resolver read the import.
#[test]
fn exp_cov_003_an_import_path_needs_a_record_too() {
    let main = "import { other } from \"./parse\";\nimport { parse } from \"./parse\";\n";
    let files = [
        (
            "parse.ts",
            "export function parse() {}\nexport function other() {}\n",
        ),
        ("main.ts", main),
    ];
    let import = |line, name| {
        let to = exact(&format!("parse.ts#{name}"));
        edge("imports", "main.ts#", ("main.ts", line, 10, name), to)
    };
    let both = [import(1, "other"), import(2, "parse")];
    assert_eq!(missing("path", &files, &both, "parse"), [""; 0]);
    assert_eq!(
        missing("path-not-read", &files, &both[1..], "parse"),
        ["main.ts:1:24"]
    );
    let loads = "export const load = () => import(\"./parse\");\n";
    let files = [files[0], ("load.ts", loads)];
    assert_eq!(
        missing("path-loaded", &files, &[], "parse"),
        ["load.ts:1:35"]
    );
}

/// The new name in an import has its record at the old one.
#[test]
fn exp_cov_003_an_alias_is_searched_too() {
    let main =
        "from config import parse_config as parse\n\ndef run(text):\n    return parse(text)\n";
    let files = [PYTHON[0], ("main.py", main)];
    let mut uses = uses_in("py");
    uses[0]["alias"] = json!("parse");
    uses[1]["site"]["text"] = json!("parse");
    assert_eq!(missing("alias", &files, &uses, "parse_config"), [""; 0]);
    assert_eq!(
        missing("alias-call", &files, &uses[..1], "parse_config"),
        ["main.py:4:12"]
    );
}

/// EXP-ISO-001: a place outside the scope is neither searched nor named.
#[test]
fn exp_iso_001_a_place_outside_the_scope_is_not_named() {
    let project = Project::new("records-scope", &PYTHON, &uses_in("py")[..1]);
    let ask =
        |scope: Value| project.ask(with(in_file("parse_config", "config.py"), "scope", scope));
    assert_eq!(ask(json!(["config.py"])).status, Status::Complete);
    assert_eq!(
        unresolved(&ask(json!(["config.py", "main.py"]))).0,
        ["main.py:4:12"]
    );
}

/// Characters in a name that a quick look for escapes can miss.
#[test]
fn exp_cov_003_signs_and_other_letters_hide_no_file() {
    for (name, text) in [
        ("parse_all", r"load('parse\_all');"),
        ("$parse", r"load('\$parse');"),
        ("$parse", "load('$\\\nparse');"),
        ("v8", r"load('v\8');"),
        ("caf\u{e9}", "load('caf\\\u{e9}');"),
        ("gr\u{f6}\u{df}e", "load('gr\u{f6}\\\n\u{df}e');"),
    ] {
        let own = format!("export function {name}(n) {{ return n }}\n");
        let files = [("a.ts", own.as_str()), ("b.ts", text)];
        assert_eq!(missing("signs", &files, &[], name), ["b.ts:1:7"], "{text}");
    }
    let own = ("a.py", "def m\u{3bc}(x):\n    return x\n");
    for text in ["\u{feff}m\u{b5}(1)\n", "'\u{2014}'; m\u{b5}(1)\n"] {
        let found = missing("letters", &[own, ("b.py", text)], &[], "m\u{3bc}");
        assert_eq!(found.len(), 1, "{text}");
    }
    // One byte that is not UTF-8, in a comment.
    let project = Project::empty("not-utf-8");
    project.write("a.py", own.1);
    project.write("b.py", b"# caf\xe9\nm\xc2\xb5(1)\n");
    project.index(&[]);
    let result = project.ask(references("m\u{3bc}"));
    assert_eq!(unresolved(&result), (vec!["b.py:2:1".into()], 1));
}

/// A default export can get any name, also from an import whose file is not found.
#[test]
fn exp_cov_003_a_default_export_has_another_name_for_others() {
    let own = (
        "parse.ts",
        "export default function parse() {\n  return 1;\n}\n",
    );
    let run = "\nexport const run = () => custom();\n";
    let import = |rest| edge("imports", "app.ts#", ("app.ts", 1, 8, "custom"), rest);
    for (path, from) in [
        ("./missing/parse", None),
        ("./missing/other", None),
        ("./parse", Some(())),
    ] {
        let app = format!("import custom from \"{path}\";{run}");
        let files = [own, ("app.ts", app.as_str())];
        let edges = match from {
            None => vec![import(unknown("not_found"))],
            Some(()) => {
                let mut import = import(exact("parse.ts#parse"));
                import["alias"] = json!("custom");
                let call = ("app.ts", 2, 26, "custom");
                let call = edge("calls", "app.ts#run", call, exact("parse.ts#parse"));
                vec![import, call]
            }
        };
        let project = Project::new("default", &files, &edges);
        let (places, _) = unresolved(&project.ask(references("parse")));
        assert_eq!(places.is_empty(), from.is_some(), "{path}: {places:?}");
        assert_eq!(
            places.contains(&"app.ts:1:8".into()),
            from.is_none(),
            "{path}"
        );
        // Without any record the import is missing too.
        let left_out = missing("default-left-out", &files, &[], "parse");
        assert!(
            left_out.contains(&"app.ts:1:8".into()),
            "{path}: {left_out:?}"
        );
    }
    // A glob has no record that says whether its file was found.
    let own = ("parse.ts", "export function parse() {}\n");
    let all = ("all.ts", "export * from \"./missing/parse\";\n");
    assert_eq!(missing("glob", &[own, all], &[], "parse"), ["all.ts:1:16"]);
}

/// A variable does not hide a type of its name, and a type parameter does.
#[test]
fn exp_cov_003_a_variable_does_not_explain_a_type() {
    let own = (
        "config.ts",
        "export interface Config {\n  port: number;\n}\n",
    );
    let import = "import { Config } from \"./config\";\n";
    let edges = [edge(
        "imports",
        "app.ts#",
        ("app.ts", 1, 10, "Config"),
        exact("config.ts#Config"),
    )];
    for (line, place) in [
        (
            "export function f(Config: Config) { return Config.port; }",
            Some("app.ts:2:27"),
        ),
        (
            "export function f() { const Config = { port: 80 } as Config; }",
            Some("app.ts:2:54"),
        ),
        ("export function f<Config>(a: Config) { return a; }", None),
    ] {
        let app = format!("{import}{line}\n");
        let found = missing("types", &[own, ("app.ts", &app)], &edges, "Config");
        assert_eq!(found, Vec::from_iter(place), "{line}");
    }
}

/// What one file writes of the name of a symbol in it, without the rest of the engine.
fn of_file(project: &Project, path: &str, name: &str) -> (Places, Subject) {
    let bytes = fs::read(project.engine.worktree.root.join(path)).unwrap();
    let wanted = Wanted::new(&[name.to_owned()].into());
    let places = wanted.places(Grammar::from_path(path).unwrap(), &bytes);
    let mut reader = Reader::open(&project.engine.index, &project.engine.configuration).unwrap();
    let view = reader.view().unwrap();
    let subject = view.definition(path, name).unwrap().unwrap();
    (places.unwrap(), Subject::new(&view, &subject).unwrap())
}

/// The parameter of a constructor that is also a field binds a local too. That explains nothing
/// elsewhere in the file.
#[test]
fn exp_cov_003_a_local_explains_only_its_own_place() {
    let text = "export function parse() {}\nclass Box { constructor(private parse: number) {} }\n\
                export function f(a: any) { for (const parse in a) {} }\n";
    let project = Project::new("own-place", &[("m.ts", text)], &[]);
    let (mut places, subject) = of_file(&project, "m.ts", "parse");
    let lines = |places: &_| -> Vec<u32> {
        let missing = without_record(places, &[], &subject);
        missing.iter().map(|at| at.line).collect()
    };
    assert_eq!(lines(&places), [0; 0]);
    // As if the parser did not see the loop.
    for scope in &mut places.facts.scopes {
        for bound in scope.names.values_mut() {
            bound.retain(|b| {
                !matches!(b, zexplore_syntax::facts::Binding::Local { name_at, .. } if name_at.line == 3)
            });
        }
    }
    assert_eq!(lines(&places), [3]);
}

/// A member of an object without a name has no other name before its own, and is a member still.
#[test]
fn exp_cov_003_a_key_may_name_a_member_of_an_unnamed_class() {
    let own = (
        "source.ts",
        "export default class {\n  read() { return 1; }\n}\n",
    );
    let other = ("other.ts", "export const made = { read: () => 2 };\n");
    let found = missing("unnamed", &[own, other], &[], "read");
    assert_eq!(found, ["other.ts:1:23"]);
}

/// `export = parse` has a record, and `import run = require("./parse")` has none. So the record
/// is not enough.
#[test]
fn exp_cov_003_an_export_that_is_not_followed_counts_with_a_record_too() {
    let own = "function parse() {}\nexport = parse;\n";
    let app = "import run = require(\"./m\");\nrun();\n";
    let record = edge(
        "references",
        "m.ts#",
        ("m.ts", 2, 10, "parse"),
        exact("m.ts#parse"),
    );
    let files = [("m.ts", own), ("app.ts", app)];
    assert_eq!(missing("equals", &files, &[record], "parse"), ["m.ts:2:10"]);
}

/// The new name of a Rust `let` is not there yet in its own value, and a name in a pattern may be
/// a constant.
#[test]
fn exp_cov_003_a_rust_local_explains_only_what_can_see_it() {
    for (line, column, is_named) in [
        ("fn f() { let parse = parse(); }", 22, true),
        ("fn f() { let parse = 1; g(parse); }", 27, false),
        ("fn f(a: u8) { match a { PARSE => {} _ => {} } }", 25, true),
    ] {
        let name = if line.contains("PARSE") {
            "PARSE"
        } else {
            "parse"
        };
        let own = match name {
            "PARSE" => "const PARSE: u8 = 1;",
            _ => "fn parse() -> u8 { 1 }",
        };
        let text = format!("{own}\n{line}\n");
        let project = Project::new("rust", &[("m.rs", &text)], &[]);
        let (places, subject) = of_file(&project, "m.rs", name);
        let missing = without_record(&places, &[], &subject);
        let is_there = missing.iter().any(|at| (at.line, at.column) == (2, column));
        assert_eq!(is_there, is_named, "{line}");
    }
}

/// `{ read }` in an object uses the variable and the field. A record of one says nothing about the
/// other.
#[test]
fn exp_cov_003_one_word_for_a_variable_and_a_field_needs_both() {
    let text = "export interface Source { read: number }\nconst read = 1;\n\
                export const made: Source = { read };\n";
    let project = Project::new("both", &[("m.ts", text)], &[]);
    let (mut places, _) = of_file(&project, "m.ts", "read");
    let mut reader = Reader::open(&project.engine.index, &project.engine.configuration).unwrap();
    let view = reader.view().unwrap();
    let symbol = |name| view.definition("m.ts", name).unwrap().unwrap();
    let both = [symbol("Source.read"), symbol("read")];
    let at = Position {
        line: 3,
        column: 31,
    };
    let edge = |to: &StoredDefinition| StoredEdge {
        at,
        kind: EdgeKind::References,
        class: EvidenceClass::Syntactic,
        to: Some(to.key),
        candidates: vec![],
        open: false,
    };
    let edges = both.each_ref().map(edge);
    let about = both.each_ref().map(|of| Subject::new(&view, of).unwrap());
    // Whether the place is named for a question about the field, and about the variable.
    let is_named = |places: &Places, edges: &[StoredEdge]| {
        (about.each_ref()).map(|about| without_record(places, edges, about) == [at])
    };
    let one_of_two = |places: &Places| {
        assert_eq!(is_named(places, &edges), [false, false]);
        assert_eq!(is_named(places, &edges[..1]), [false, true]);
        assert_eq!(is_named(places, &edges[1..]), [true, false]);
    };
    one_of_two(&places);
    // As if the parser did not see a use there.
    places.facts.sites.retain(|site| site.name.at != at);
    one_of_two(&places);
}

/// A project as the updater and the resolver see it.
fn resolved(name: &str, files: &[(&str, &str)]) -> Project {
    let mut project = Project::empty(name);
    for (path, text) in files {
        project.write(path, text);
    }
    let updater = zexplore_index::update::Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant: Scope::whole(),
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    updater.update(Default::default()).unwrap();
    project.engine.configuration = updater.configuration();
    project
}

/// Any file can make a symbol its default export. An import whose file is not found may mean it.
#[test]
fn exp_cov_003_another_file_can_export_it_as_the_default() {
    let own = ("app/go.ts", "export function go() {}\n");
    let exports = [
        "import { go } from \"../app/go\";\nexport default go;\n",
        "import { go as run } from \"../app/go\";\nexport default run;\n",
        "export { go as default } from \"../app/go\";\n",
        "import { go } from \"../app/go\";\nexport { go as default };\n",
    ];
    for export in exports {
        for (from, is_open) in [("../lib/missing", true), ("../lib/b", false)] {
            let app = format!("import custom from \"{from}\";\ncustom();\n");
            let files = [own, ("lib/b.ts", export), ("app/use.ts", &app)];
            let project = resolved("default-elsewhere", &files);
            for question in [
                references("go"),
                with(references("go"), "scope", json!(["app"])),
            ] {
                let (places, _) = unresolved(&project.ask(question));
                assert_eq!(!places.is_empty(), is_open, "{export}{app}{places:?}");
            }
        }
    }
}

/// A file outside the requested folder can give the symbol a name that the folder uses. The answer
/// then points at the definition and not at that file.
#[test]
fn exp_cov_003_a_file_outside_the_folder_may_give_another_name() {
    let own = ("app/turn.ts", "export interface Turn { size: number }\n");
    let name = "import { Turn } from \"../app/turn\";\n";
    let all = "import * as t from \"../app/turn\";\n";
    for (outside, inside, is_open) in [
        (
            format!("{name}export = Turn;\n"),
            "import Any = require(\"../lib/b\");\nexport const f = (o: Any) => o;\n",
            true,
        ),
        (
            format!("{all}export import Other = t.Turn;\n"),
            "import { Other } from \"../lib/b\";\nexport const f = (o: Other) => o;\n",
            true,
        ),
        // Known uses, a similar name, and a comment.
        (
            "import { Turn } from \"../app/turn\";\nexport { Turn as Other };\n".into(),
            "import { Other } from \"../lib/b\";\nexport type A = Other;\n",
            false,
        ),
        ("export const Turns = 1; // Turn\n".into(), "", false),
    ] {
        let files = [own, ("lib/b.ts", outside.as_str()), ("app/use.ts", inside)];
        let project = resolved("outside", &files);
        let in_folder = project.ask(with(references("Turn"), "scope", json!(["app"])));
        let expected = Vec::from_iter(is_open.then(|| "app/turn.ts:1:18".to_owned()));
        assert_eq!(unresolved(&in_folder).0, expected, "{outside}");
        let whole = unresolved(&project.ask(references("Turn"))).0;
        assert_eq!(!whole.is_empty(), is_open, "{outside}{whole:?}");
        assert!(
            whole.iter().all(|at| at.starts_with("lib/b.ts")),
            "{whole:?}"
        );
    }
}

/// A call outside the folder gives no name, also on an object that nobody knows. Reading the
/// method without a call can.
#[test]
fn exp_cov_003_a_call_outside_the_folder_gives_no_other_name() {
    let own = (
        "app/a.py",
        "class Source:\n    def read(self):\n        return 1\n",
    );
    for (outside, is_open) in [
        ("def f(x):\n    x.read()\n", false),
        ("def f(x):\n    return x.read\n", true),
    ] {
        let project = resolved("outside-call", &[own, ("lib/b.py", outside)]);
        let result = project.ask(with(references("read"), "scope", json!(["app"])));
        let expected = Vec::from_iter(is_open.then(|| "app/a.py:2:9".to_owned()));
        assert_eq!(unresolved(&result).0, expected, "{outside}");
    }
}

/// EXP-ISO-001: a file outside the grant changes nothing, not even that something is open.
#[test]
fn exp_iso_001_a_new_name_outside_the_grant_leaves_no_trace() {
    let turn = ("app/turn.ts", "export interface Turn { size: number }\n");
    let app = "import Any from \"../lib/missing\";\nexport const f = (o: Any) => o;\n";
    let hidden = "import { Turn } from \"../app/turn\";\nexport = Turn;\nexport default Turn;\n";
    let answer = |files: &[(&str, &str)], grant: &[&str], scope: &[&str]| {
        let mut project = resolved("outside-grant", files);
        let paths: Vec<String> = grant.iter().map(|path| path.to_string()).collect();
        let grant = Scope::paths(&paths).unwrap();
        project.engine.worktree.grant = grant.clone();
        let updater = zexplore_index::update::Updater {
            worktree: Worktree {
                root: project.engine.worktree.root.clone(),
                grant,
                outer_ignore_rules: String::new(),
            },
            index: project.engine.index.with_extension("granted"),
        };
        updater.update(Default::default()).unwrap();
        project.engine.index = updater.index.clone();
        project.engine.configuration = updater.configuration();
        let result = project.ask(with(references("Turn"), "scope", json!(scope)));
        let mut result = serde_json::to_value(result).unwrap();
        for part in ["request_id", "correlation_id", "usage"] {
            result.as_object_mut().unwrap().remove(part);
        }
        result
    };
    let without = [turn, ("app/use.ts", app), ("web/w.ts", "export {};\n")];
    let with_hidden = [&without[..], &[("lib/b.ts", hidden)]].concat();
    for grant in [&["app"][..], &["app", "web"]] {
        let hidden = answer(&with_hidden, grant, &["app"]);
        assert_eq!(hidden, answer(&without, grant, &["app"]), "{grant:?}");
        assert_eq!(hidden["status"], "complete", "{hidden}");
    }
    // The same file counts once the caller may read it.
    let seen = answer(&with_hidden, &["app", "lib"], &["app"]);
    assert_eq!(seen["status"], "partial");
    assert!(!seen.to_string().contains("lib/b"), "{seen}");
}

/// The setter of `size` stands apart from its getter. An answer about `size` lists it in
/// `declarations`, so it is no place without a record. `sizes` has a similar name.
#[test]
fn exp_cov_003_another_declaration_of_the_symbol_has_a_record() {
    let typescript = "export class Box {\n  get size() {\n    return 1;\n  }\n  sizes() {}\n  \
                      set size(n: number) {}\n}\n";
    let python = "class Box:\n    @property\n    def size(self): pass\n    def sizes(self): pass\n    \
                  @size.setter\n    def size(self, n): pass\n";
    let decorator = edge(
        "references",
        "box.py#",
        ("box.py", 5, 6, "size"),
        exact("box.py#Box.size"),
    );
    for (id, file, source, edges) in [
        ("setter-ts", "box.ts", typescript, vec![]),
        ("setter-py", "box.py", python, vec![decorator]),
    ] {
        assert_eq!(missing(id, &[(file, source)], &edges, "size"), [""; 0]);
    }
}

/// `this` in a static method can be a class below, so a read there may be of what that one has.
/// `vals` has a similar name, and nothing in the file of `Up` can mean it.
#[test]
fn exp_cov_003_a_read_through_a_static_this_may_be_of_a_class_below() {
    let up = "export class Up {\n  static val = 1;\n  static get size() { return 1; }\n  \
              static make() {}\n  static read() { return [this.val, this.size, this.make]; }\n}\n";
    let low = "import { Up } from \"./up\";\nexport class Low extends Up {\n  static val = 2;\n  \
               static get size() { return 2; }\n  static make() {}\n  static vals = 2;\n}\n\
               Low.read();\n";
    let project = resolved("static-below", &[("up.ts", up), ("low.ts", low)]);
    for (name, place) in [
        ("val", "up.ts:5:32"),
        ("size", "up.ts:5:42"),
        ("make", "up.ts:5:53"),
    ] {
        let result = project.ask(in_file(name, "low.ts"));
        assert_eq!(unresolved(&result).0, [place], "{name}");
        assert_eq!(result.status, Status::Partial, "{name}");
    }
    assert_eq!(unresolved(&project.ask(references("vals"))).0, [""; 0]);
}

/// EXP-COV-002: a base that is an expression is no use of its own. The names in it have their
/// records, so an answer about another symbol of such a name stays complete.
#[test]
fn exp_cov_002_a_base_that_is_an_expression_opens_no_answer() {
    for (case, name, source) in [
        (
            "call",
            "make_base",
            "def make_base():\n    return object\nclass Called(make_base()):\n    pass\n",
        ),
        (
            "subscript",
            "make_base",
            "def make_base():\n    return {}\nclass Part(make_base()[0]):\n    pass\n",
        ),
        (
            "attribute",
            "make_base",
            "def make_base():\n    return object\nclass Attr(make_base().Up):\n    pass\n",
        ),
        (
            "either",
            "Plain",
            "class Plain:\n    pass\nclass Star:\n    pass\nclass Either(Plain if Star else Star):\n    pass\n",
        ),
        (
            "starred",
            "bases",
            "def f(bases):\n    class Starred(*bases):\n        pass\n",
        ),
    ] {
        let other = format!("def {name}():\n    pass\n");
        let files = [("a.py", source), ("b.py", other.as_str())];
        let project = resolved(&format!("base-expression-{case}"), &files);
        let result = project.ask(in_file(name, "b.py"));
        let open = unresolved(&result).0;
        assert_eq!(result.status, Status::Complete, "{case}: {open:?}");
    }
}

/// EXP-COV-002, EXP-COV-003: a class below can put a field that holds a function in the place of
/// a method. The call above can run that function, so the answer about it names the call.
#[test]
fn exp_cov_003_a_field_below_may_take_the_call_of_a_method() {
    let ts_up = "export class Up {\n  make() {}\n  static open() {}\n  run() { this.make(); }\n  static go() { this.open(); }\n}\n";
    let ts_low = "import { Up } from \"./up\";\nfunction target() {}\nfunction targets() {}\nclass Low extends Up { make = target; }\nnew Low().run();\ntargets();\n";
    let ts_static = "import { Up } from \"./up\";\nfunction target() {}\nfunction targets() {}\nclass Low extends Up { static open = target; }\nLow.go();\ntargets();\n";
    let py_up = "class Base:\n    def make(self):\n        pass\nclass Up(Base):\n    def run(self):\n        self.make()\nclass Left(Base):\n    def run(self):\n        super().make()\n";
    let py = |classes: &str| {
        format!(
            "from up import Base, Left, Up\ndef target(self):\n    pass\ndef targets():\n    pass\n{classes}\ntargets()\n"
        )
    };
    let below = py("class Low(Up):\n    make = target\nLow().run()");
    // An object of Both goes through Side before Up and Base.
    let beside =
        py("class Side:\n    make = target\nclass Both(Side, Up):\n    pass\nBoth().run()");
    // And here through Left, Right and Base.
    let between = py(
        "class Right(Base):\n    make = target\nclass Both(Left, Right):\n    pass\nBoth().run()",
    );
    for (case, [up, low], sources, field, call) in [
        (
            "ts",
            ["up.ts", "low.ts"],
            [ts_up, ts_low],
            "make",
            "up.ts:4:",
        ),
        (
            "static",
            ["up.ts", "low.ts"],
            [ts_up, ts_static],
            "open",
            "up.ts:5:",
        ),
        (
            "below",
            ["up.py", "low.py"],
            [py_up, &below],
            "make",
            "up.py:6:",
        ),
        (
            "beside",
            ["up.py", "low.py"],
            [py_up, &beside],
            "make",
            "up.py:6:",
        ),
        (
            "between",
            ["up.py", "low.py"],
            [py_up, &between],
            "make",
            "up.py:9:",
        ),
    ] {
        let files = [(up, sources[0]), (low, sources[1])];
        let project = resolved(&format!("field-takes-call-{case}"), &files);
        for name in ["target", field] {
            let result = project.ask(in_file(name, low));
            let open = unresolved(&result).0;
            let is_named = open.iter().any(|at| at.starts_with(call));
            assert!(is_named, "{case} {name}: {:?} {open:?}", codes(&result));
        }
        // No field holds the function with the similar name.
        let similar = project.ask(in_file("targets", low));
        assert_eq!(similar.status, Status::Complete, "{case}");
    }
}

/// EXP-COV-002, EXP-COV-003: `this` or `self` in a method can be an object of a class below. An
/// answer about what that class has is not complete while it leaves out the read above.
#[test]
fn exp_cov_003_a_read_above_may_be_of_a_member_below() {
    let ts_up = "export class Up {\n  val = 1;\n  vals = 1;\n  get size() { return 1; }\n  make() {}\n  far = 1;\n  read() { return [this.val, this.vals, this.size, this.make, this.far]; }\n}\nexport class Other { val = 1; }\n";
    let ts_low = "import { Up } from \"./up\";\nexport class Low extends Up {\n  val = 2;\n  get size() { return 2; }\n  make() {}\n  own = 2;\n}\nexport class Lower extends Low { far = 2; }\nnew Lower().read();\n";
    let py_up = "class Up:\n    val = 1\n    vals = 1\n    far = 1\n    @property\n    def size(self):\n        return 1\n    def make(self):\n        pass\n    def read(self):\n        return [self.val, self.vals, self.size, self.make, self.far]\n";
    let py_low = "from up import Up\n\nclass Low(Up):\n    val = 2\n    own = 2\n    @property\n    def size(self):\n        return 2\n    def make(self):\n        pass\n\nclass Lower(Low):\n    far = 2\n\nLower().read()\n";
    for (language, [up, low], sources, line) in [
        ("ts", ["up.ts", "low.ts"], [ts_up, ts_low], "up.ts:7:"),
        ("py", ["up.py", "low.py"], [py_up, py_low], "up.py:11:"),
    ] {
        let files = [(up, sources[0]), (low, sources[1])];
        let project = resolved(&format!("read-above-{language}"), &files);
        for name in ["val", "size", "make", "far"] {
            for path in [low, up] {
                let result = project.ask(in_file(name, path));
                let open = unresolved(&result).0;
                let is_named = open.iter().any(|at| at.starts_with(line));
                assert!(is_named, "{language} {name} {path}: {open:?}");
            }
        }
        // Nothing above reads it.
        assert_eq!(
            project.ask(in_file("own", low)).status,
            Status::Complete,
            "{language}"
        );
    }
    // Nothing below has the name, so the read is as certain as without a subclass.
    for (language, [up, low], sources) in [
        (
            "ts",
            ["up.ts", "low.ts"],
            [
                "export class Up {\n  val = 1;\n  read() { return this.val; }\n}\n",
                "import { Up } from \"./up\";\nexport class Low extends Up { vals = 2; }\nexport class Other { val = 2; }\n",
            ],
        ),
        (
            "py",
            ["up.py", "low.py"],
            [
                "class Up:\n    val = 1\n    def read(self):\n        return self.val\n",
                "from up import Up\n\nclass Low(Up):\n    vals = 2\n\nclass Other:\n    val = 2\n",
            ],
        ),
    ] {
        let files = [(up, sources[0]), (low, sources[1])];
        let project = resolved(&format!("read-alone-{language}"), &files);
        for (path, uses) in [(up, 1), (low, 0)] {
            let result = project.ask(in_file("val", path));
            assert_eq!(result.status, Status::Complete, "{language} {path}");
            assert_eq!(sites(&result).len(), uses, "{language} {path}");
        }
    }
}
