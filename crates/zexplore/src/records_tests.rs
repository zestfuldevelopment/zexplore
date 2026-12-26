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
use super::ways::{Layout, is_whole, on_threads};
use super::*;
use crate::records::{Modules, Places, Subject, Wanted, without_record};
use unicode_normalization::UnicodeNormalization;
use zexplore_index::data::is_in_name;
use zexplore_index::store::{StoredDefinition, StoredEdge};
use zexplore_index::update::{Allowed, Updater};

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
    let import = edge(
        "imports",
        "own.py#",
        ("own.py", 1, 18, "Base"),
        exact("base.py#Base"),
    );
    let only_base = [call("base.py#Base.read"), overrides, import];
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
    // Nor does the name in quotes hide what takes it.
    let quoted = (
        "app.ts",
        "import { \"default\" as custom } from \"./missing/other\";\n",
    );
    assert_eq!(
        missing("quoted", &[own, quoted], &[], "parse"),
        ["app.ts:1:11"]
    );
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
        let missing = without_record(places, &[], &subject, &|| true);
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
        let missing = without_record(&places, &[], &subject, &|| true);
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
        open_for_escaped: false,
    };
    let edges = both.each_ref().map(edge);
    let about = both.each_ref().map(|of| Subject::new(&view, of).unwrap());
    // Whether the place is named for a question about the field, and about the variable.
    let is_named = |places: &Places, edges: &[StoredEdge]| {
        (about.each_ref()).map(|about| without_record(places, edges, about, &|| true) == [at])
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
pub(super) fn resolved(name: &str, files: &[(&str, &str)]) -> Project {
    resolved_in_grant(name, files, Scope::whole())
}

/// Build the index under the grant, as in an actual launch.
pub(super) fn resolved_in_grant(name: &str, files: &[(&str, &str)], grant: Scope) -> Project {
    let mut project = Project::empty(name);
    for (path, text) in files {
        project.write(path, text);
    }
    project.engine.worktree.grant = grant.clone();
    let updater = zexplore_index::update::Updater {
        worktree: Worktree {
            root: project.engine.worktree.root.clone(),
            grant,
            outer_ignore_rules: String::new(),
        },
        index: project.engine.index.clone(),
    };
    updater.update(Default::default()).unwrap();
    project.engine.configuration = updater.configuration();
    project
}

/// EXP-COV-003: the resolver finds the file of an import, and not what the name in it is. The name
/// can still be the module that the file has from an uncertain import.
#[test]
fn exp_cov_003_a_name_that_a_found_file_has_from_elsewhere_may_be_a_file_here() {
    let own = ("tools/pkg/sub.py", "def go(): return 1\n");
    let files = [
        ("tools/pkg/__init__.py", "from . import sub\n"),
        own,
        ("app/__init__.py", ""),
        ("app/mid.py", "from pkg import sub\n"),
    ];
    let each = "def run(m):\n    for f in filter(callable, vars(m).values()): f()\n";
    for (import, uses) in [
        ("from app.mid import sub as n\n", "run(n)\n"),
        ("from app.mid import sub as n\n", "k = n\nrun(k)\n"),
        ("from .mid import sub as n\n", "run(n)\n"),
    ] {
        let text = format!("{import}{each}{uses}");
        let files = [&files[..], &[("app/caller.py", &text)]].concat();
        let result = resolved("found", &files).ask(in_file("go", own.0));
        assert_ne!(result.status, Status::Complete, "{text}");
    }
    // Here nothing hands it on, and the only use has a name of its own.
    let text = "from app.mid import sub as n\nn.goes()\n";
    let files = [&files[..], &[("app/caller.py", text)]].concat();
    let result = resolved("found", &files).ask(in_file("go", own.0));
    assert_eq!(result.status, Status::Complete, "{result:?}");
}

/// EXP-COV-003: Node's own paths begin with `#`, as `package.json` gives them under `imports`. The
/// resolver does not read those. The file between is one that a parser reads, or one that none does.
#[test]
fn exp_cov_003_a_path_that_begins_with_a_hash_may_be_a_file_here() {
    let own = ("app/first.ts", "export function go() { return 1; }\n");
    let user = "const run = (o: any) => o.other;\nimport * as m from \"../lib/second\";\nrun(m);\n";
    let mut wrong = vec![];
    for between in ["lib/second.js", "lib/second.ts"] {
        for (path, is_complete) in [
            ("#own/app/first", false),
            ("#own/app/first?x", false),
            ("#first", false),
            ("./../app/first.js?v=2#x", false),
            // A sign alone names no file, and other files are none of its business.
            ("#", true),
            ("#?first", true),
            ("#own/app/other", true),
            ("#other", true),
            ("./other.js?v=2#first", true),
        ] {
            let text = format!("import * as b from \"{path}\";\nexport {{ b }};\n");
            let project = resolved("hash", &[own, (between, &text), ("app/third.ts", user)]);
            let result = project.ask(with(in_file("go", own.0), "scope", json!(["app"])));
            if (result.status == Status::Complete) != is_complete {
                wrong.push(format!("{between} {path}: {:?}", result.status));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-003: `import app.first` also gives the name `app`. A package without an `__init__.py` has
/// no file, and what is done with it counts all the same. Each answer is the same with the file.
#[test]
fn exp_cov_003_a_package_without_a_file_is_handed_on_too() {
    const FIRST: &str = "app/first.py";
    const INNER: &str = "app/inner/first.py";
    let mut wrong = vec![];
    for (own, between, user, is_complete) in [
        (FIRST, "", "import app.first\nrun(app)\n", false),
        (FIRST, "", "import app.first as f\nrun(f)\n", false),
        (
            FIRST,
            "",
            "import app.first\nimport app.second\nrun(app)\n",
            false,
        ),
        (
            "app/second.py",
            "",
            "import app.first\nimport app.second\nrun(app)\n",
            false,
        ),
        // Another file can have loaded `first`.
        (FIRST, "", "import app.other\nrun(app)\n", false),
        (
            FIRST,
            "",
            "import app.first\nc = getattr(app, \"first\")\nrun(c)\n",
            false,
        ),
        (
            FIRST,
            "import app.first\n",
            "from lib.mid import app as b\nrun(b)\n",
            false,
        ),
        (
            FIRST,
            "import app.first\n",
            "from lib.mid import app as b\nrun(b.first)\n",
            false,
        ),
        (
            FIRST,
            "import app.first\n",
            "from lib import mid\nrun(getattr(mid.app, \"first\"))\n",
            false,
        ),
        (INNER, "", "import app.inner.first\nrun(app)\n", false),
        (INNER, "", "import app.inner.first\nrun(app.inner)\n", false),
        (INNER, "", "from app import inner\nrun(inner)\n", false),
        (INNER, "", "import app.inner as i\nrun(i)\n", false),
        (
            INNER,
            "import app.inner.first\n",
            "from lib.mid import app as b\nrun(b.inner)\n",
            false,
        ),
        // Only what is written is taken from the package.
        (FIRST, "", "import app.first\napp.first.other()\n", true),
        (
            FIRST,
            "import app.first\n",
            "import app.first\napp.first.go()\n",
            true,
        ),
        (
            INNER,
            "",
            "import app.inner.first\napp.inner.first.other()\n",
            true,
        ),
        (
            FIRST,
            "",
            "import app.first\nimport os.path\nrun(os)\n",
            true,
        ),
        // A function that is used as a value gets no other name through a package.
        (
            FIRST,
            "import app.other\n",
            "from app.first import go\nkept = go\n",
            true,
        ),
    ] {
        // The resolver looks for packages at the top, in `src` and above the package of the file.
        for (root, has_files) in ["", "src/", "tests/"]
            .iter()
            .flat_map(|r| [(*r, true), (*r, false)])
        {
            let go = "def go():\n    return 1\n";
            let mut files = vec![
                (own, go),
                ("app/other.py", "x = 1\n"),
                ("lib/mid.py", between),
            ];
            // A call of any function is open for one that is kept.
            let run = match user.contains("kept") {
                true => "",
                false => "def run(o):\n    for f in vars(o).values(): f()\n",
            };
            let user = format!("{run}{user}");
            files.push(("use/third.py", &user));
            // With these the folder above is a root.
            files.extend([("use/__init__.py", ""), ("lib/__init__.py", "")]);
            if has_files {
                let packages = ["app/__init__.py", "app/inner/__init__.py"];
                files.extend(packages.map(|path| (path, "")));
            }
            let files: Vec<_> = (files.iter())
                .map(|(path, text)| (format!("{root}{path}"), *text))
                .collect();
            let files: Vec<_> = files
                .iter()
                .map(|(path, text)| (path.as_str(), *text))
                .collect();
            let project = resolved("package", &files);
            let result = project.ask(with(
                in_file("go", &format!("{root}{own}")),
                "scope",
                json!([format!("{root}app"), format!("{root}use")]),
            ));
            if (result.status == Status::Complete) != is_complete {
                let status = result.status;
                wrong.push(format!(
                    "{root}{own}, files {has_files}, {between}{user}: {status:?}"
                ));
            }
        }
    }
    assert_eq!(wrong, [""; 0], "{wrong:#?}");
}

/// EXP-COV-003: a package is found below the same roots, whether or not it has a file, and what is
/// done with another thing of that name is none of its business.
#[test]
fn exp_cov_003_a_package_is_known_below_each_root() {
    // A call of anything, and the same without one.
    let open = "def go(): pass\ndef other(o): o()\n";
    let closed = "def go(): pass\ndef other(o): pass\n";
    let handed_on = "import forms.models\nkeep(forms)\n";
    let used = "import forms.models\nforms.models.other(1)\n";
    let mut wrong = vec![];
    for (own_folder, packages) in [
        ("forms", &["forms"][..]),
        ("src/forms", &["src/forms"]),
        ("tests/forms", &["tests/forms"]),
        ("tests/forms", &["tests/forms", "src/forms"]),
        ("forms", &[]),
        ("src/forms", &[]),
        ("tests/forms", &[]),
        // The name is at the top too, and there the package has no file.
        ("forms", &["src/forms"]),
        // Not below a root of the file that imports it.
        ("other/forms", &["other/forms"]),
    ] {
        for (own, user, is_complete) in [
            (open, handed_on, false),
            // Another thing that is called `forms`.
            (open, used, own_folder != "other/forms"),
            // Nothing is called in the requested folder, so nothing there can call it. But the module
            // itself is not found from there, and then its import may be any.
            (closed, handed_on, own_folder != "other/forms"),
        ] {
            let mut files = vec![
                ("tests/shell/__init__.py".to_owned(), ""),
                ("tests/shell/user.py".to_owned(), user),
                (
                    "tests/shell/view.py".to_owned(),
                    "def show(forms): keep(forms)\n",
                ),
                (format!("{own_folder}/models.py"), own),
            ];
            files.extend(
                packages
                    .iter()
                    .map(|folder| (format!("{folder}/__init__.py"), "")),
            );
            let files: Vec<_> = files
                .iter()
                .map(|(path, text)| (path.as_str(), *text))
                .collect();
            let question = in_file("go", &format!("{own_folder}/models.py"));
            let question = with(question, "scope", json!([own_folder]));
            let status = resolved("roots", &files).ask(question).status;
            if (status == Status::Complete) != is_complete {
                wrong.push(format!(
                    "{own_folder} {packages:?}, {own}{user}: {status:?}"
                ));
            }
        }
    }
    assert_eq!(wrong, [""; 0], "{wrong:#?}");
}

/// EXP-COV-003: a folder without a file is a package only if no other place has one with a file. The
/// resolver takes the first that it finds, and Python the one with the file.
#[test]
fn exp_cov_003_a_folder_without_a_file_may_not_be_the_package_that_is_meant() {
    let own = "def go(): pass\ndef other(o): o()\n";
    for (user, is_complete) in [
        ("import forms\nkeep(forms)\n", false),
        ("import forms as f\nkeep(f)\n", false),
        ("from forms import models\nkeep(models)\n", false),
        ("import form\nkeep(form)\n", true),
    ] {
        let files = [
            ("src/forms/__init__.py", ""),
            ("src/forms/models.py", own),
            ("forms/notes.py", "x = 1\n"),
            ("form/notes.py", "x = 1\n"),
            ("use.py", user),
        ];
        let question = in_file("go", "src/forms/models.py");
        let question = with(question, "scope", json!(["src/forms"]));
        let status = resolved("another", &files).ask(question).status;
        assert_eq!(
            status == Status::Complete,
            is_complete,
            "{user}: {status:?}"
        );
    }
}

/// EXP-COV-003: a package without a file can have parts in several folders. The resolver may find one
/// that does not have the module.
#[test]
fn exp_cov_003_another_part_of_a_package_may_have_the_module() {
    let own = "def go(): pass\ndef other(o): o()\n";
    for user in [
        "import forms.models as m\nkeep(m)\n",
        "import forms.models\nkeep(forms)\n",
        "from forms import models\nkeep(models)\n",
        "import forms\nkeep(forms)\n",
        "import forms.sub.models as m\nkeep(m)\n",
        "from forms.sub import models\nkeep(models)\n",
        "import forms.sub as s\nkeep(s)\n",
    ] {
        let is_sub = user.contains("sub");
        let first = if is_sub {
            "deep/forms/sub/models.py"
        } else {
            "deep/forms/models.py"
        };
        let files = [
            (first, own),
            ("forms/notes.py", "x = 1\n"),
            ("forms/sub/notes.py", "x = 1\n"),
            ("use.py", user),
        ];
        let question = with(in_file("go", first), "scope", json!(["deep"]));
        let status = resolved("parts", &files).ask(question).status;
        assert_ne!(status, Status::Complete, "{user}");
    }
}

/// EXP-COV-003: a class has what its body imports, and hands it on with itself. That holds as well if
/// the resolver does not find the file. `first` is the module, and `firsts` the similar name.
#[test]
fn exp_cov_003_a_class_hands_on_what_its_body_imports() {
    let own = "def go(): return 1\ndef other(): return 2\n";
    for (user, is_complete) in [
        ("class Box:\n    IMPORT\nkeep(Box)\n", false),
        ("class Box:\n    IMPORT\nkeep(Box())\n", false),
        (
            "class Box:\n    IMPORT\n    def run(self):\n        keep(self)\n",
            false,
        ),
        (
            "class Box:\n    IMPORT\nclass Two(Box): pass\nkeep(Two)\n",
            false,
        ),
        ("class Box:\n    IMPORT\n", false),
        ("def run():\n    IMPORT\n    keep(locals())\n", false),
        ("def run():\n    IMPORT\n    m.other()\n", true),
        ("IMPORT\nm.other()\n", true),
        ("import app.firsts as m\nclass Box: pass\nkeep(Box)\n", true),
    ] {
        for import in ["import app.first as m", "from app import first as m"] {
            let user = user.replace("IMPORT", import);
            let files = [
                ("deep/app/__init__.py", ""),
                ("deep/app/first.py", own),
                ("use/third.py", user.as_str()),
                ("use/last.py", "from use.third import Box\nkeep(Box)\n"),
            ];
            // The other file hands the class on where the first one only has it.
            let files = match user.ends_with("m\n") {
                true => &files[..],
                false => &files[..3],
            };
            let question = in_file("go", "deep/app/first.py");
            let question = with(question, "scope", json!(["use", "deep/app"]));
            let status = resolved("class", files).ask(question).status;
            assert_eq!(
                status == Status::Complete,
                is_complete,
                "{user}: {status:?}"
            );
        }
    }
}

/// EXP-COV-003: the ways in which a file can come to a package and hand it on, with and without a file
/// in each of the packages.
#[test]
fn exp_cov_003_a_package_is_handed_on_with_and_without_its_file() {
    let own = "def run(): pass\ndef go(x):\n    x()\n";
    let (app, deep, lib) = ("app/user.py", "app/x/user.py", "lib/user.py");
    let mut wrong = vec![];
    for (user, text, between, is_complete) in [
        (app, "from . import sub\nKEPT = sub\n", "", false),
        (app, "from . import sub as s\nKEPT = s\n", "", false),
        (app, "from . import sub\noutside.call(sub)\n", "", false),
        (
            app,
            "from .sub import a\nfrom . import sub\nKEPT = sub\n",
            "",
            false,
        ),
        (
            app,
            "from .more import s\nKEPT = s\n",
            "from . import sub as s\n",
            false,
        ),
        (deep, "from .. import sub\nKEPT = sub\n", "", false),
        (lib, "from app import sub\nKEPT = sub\n", "", false),
        (lib, "from app import sub as s\nKEPT = s\n", "", false),
        (lib, "import app.sub\nKEPT = app.sub\n", "", false),
        (lib, "import app.sub as s\nKEPT = s\n", "", false),
        (
            lib,
            "import app\nimport app.sub.a\nKEPT = app.sub\n",
            "",
            false,
        ),
        (
            lib,
            "import app\nfrom app.sub import a\nKEPT = app.sub\n",
            "",
            false,
        ),
        (
            lib,
            "import app\nKEPT = app.sub\n",
            "from app.sub import a\n",
            false,
        ),
        (
            lib,
            "import app as p\nKEPT = p.sub\n",
            "from app.sub import a\n",
            false,
        ),
        (
            lib,
            "from lib.more import sub\nKEPT = sub\n",
            "from app import sub\n",
            false,
        ),
        (
            lib,
            "from lib import more\nKEPT = more.sub\n",
            "from app import sub\n",
            false,
        ),
        (
            lib,
            "from lib import more\nKEPT = more.s\n",
            "from app import sub as s\n",
            false,
        ),
        (
            lib,
            "from lib.more import s\nKEPT = s\n",
            "from app import sub as s\n",
            false,
        ),
        (lib, "from app.sub import a\nKEPT = a\n", "", false),
        (lib, "from app import sub\nsub.a.other()\n", "", true),
        (lib, "from app.sub import a\na.other()\n", "", true),
    ] {
        for packages in [
            &["app", "app/sub", "app/x", "lib"][..],
            &["app", "app/x", "lib"],
            &["lib"],
            &[],
        ] {
            let more = match user {
                "lib/user.py" => "lib/more.py",
                _ => "app/more.py",
            };
            let files = [("app/sub/a.py", own), (user, text), (more, between)];
            let mut files = files.map(|(path, text)| (path.to_owned(), text)).to_vec();
            files.extend(
                packages
                    .iter()
                    .map(|folder| (format!("{folder}/__init__.py"), "")),
            );
            let files: Vec<_> = files
                .iter()
                .map(|(path, text)| (path.as_str(), *text))
                .collect();
            let question = with(in_file("run", "app/sub/a.py"), "scope", json!(["app"]));
            let status = resolved("ways-to-a-package", &files).ask(question).status;
            if (status == Status::Complete) != is_complete {
                wrong.push(format!("{packages:?} {user}: {text}{between}: {status:?}"));
            }
        }
    }
    assert_eq!(wrong, [""; 0], "{wrong:#?}");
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

/// The file that defines it can make it the default export on a line of its own, and another file
/// through a namespace. What takes `default` from an unknown object can then be a use.
#[test]
fn exp_cov_003_a_default_export_in_a_statement_of_its_own_counts() {
    let go = "function go() { return 1; }\n";
    let named = "export function go() { return 1; }\n";
    let from_b = |value: &str| {
        let b = format!("import * as g from \"../app/go\";\nexport default {value};\n");
        (named.to_owned(), b)
    };
    let own = |export: &str| (format!("{go}{export}\n"), "export {};\n".to_owned());
    for ((own, other), is_open) in [
        (own("export default go;"), true),
        (own("export { go as default };"), true),
        (own("export { go as \"default\" };"), true),
        (own("export default (go as () => number);"), true),
        (own("export default window ? go : null;"), true),
        (from_b("g.go"), true),
        (from_b("g.go!"), true),
        (from_b("g[\"go\"]"), true),
        // Another symbol is the default export.
        (
            own("function going() {}\nexport default going;\ngo();"),
            false,
        ),
        (from_b("g.going"), false),
        (own("export default 1;\ngo();"), false),
        (own("export default go();"), false),
    ] {
        for take in ["{ default: fn }", "{ \"default\": fn }"] {
            let app = format!("import * as mod from \"./go\";\nexport const {take} = mod;\n");
            let files = [
                ("app/go.ts", own.as_str()),
                ("lib/b.ts", &other),
                ("app/use.ts", &app),
            ];
            let project = resolved("default-apart", &files);
            for question in [
                references("go"),
                with(references("go"), "scope", json!(["app"])),
            ] {
                let result = project.ask(question);
                let (places, _) = unresolved(&result);
                let is_named = places.iter().any(|at| at.starts_with("app/use.ts:2"));
                // Nothing records `g["go"]`, so that place alone keeps the answer partial.
                let is_first = other.contains('[') && places.len() == 1;
                // Where the resolver follows the default export, the place is a use in the answer.
                let mut uses = sites(&result).into_iter();
                let is_use = uses.any(|site| site.contains(" app/use.ts:2:"));
                let is_seen = is_named || is_first || is_use;
                // Either way of writing the key: no use where another symbol is the default
                // export, and one where the file itself exports this one by its name.
                let is_its_own = own.contains("default go;") || own.contains("go as ");
                let finds_it = is_its_own && !own.contains("(go as ");
                assert_eq!(is_use, finds_it, "{own}{other}{app}");
                if take.contains('"') {
                    // Careful, though complete would be right where the place is no use, or is
                    // listed as one: a quoted key isn't read as a written name (ZEXP-134), see
                    // ZEXP-150.
                    assert_eq!(result.status, Status::Partial, "{own}{other}{app}");
                    continue;
                }
                assert_eq!(is_seen, is_open, "{own}{other}{app}{places:?}");
                assert_eq!(
                    result.status == Status::Partial,
                    is_open && !is_use,
                    "{own}{other}{app}"
                );
            }
        }
    }
}

/// `default` is an ordinary word in a text, unless it is the symbol's own name or names a member.
#[test]
fn exp_cov_003_the_word_default_is_excused_only_as_a_text() {
    let encoder = "export class Encoder {\n  default() { return 1; }\n}\n";
    let go = "function go() { return 1; }\nexport default go;\n";
    let py = "def default(value):\n    return value\n";
    for (own, name, other, is_open) in [
        (
            ("a.py", py),
            "default",
            ("b.py", "HOOK = \"default\"\n"),
            true,
        ),
        (
            ("a.ts", encoder),
            "default",
            ("b.ts", "export const HOOK = \"default\";\n"),
            true,
        ),
        (
            ("a.ts", go),
            "go",
            ("b.ts", "export const mode = \"default\";\n"),
            false,
        ),
        (
            ("a.ts", go),
            "go",
            ("b.ts", "export const f = (m: any) => [m[\"default\"]];\n"),
            true,
        ),
        (
            ("a.ts", go),
            "go",
            ("b.ts", "export const f = (m: any) => [m?.[\"default\"]];\n"),
            true,
        ),
        (
            ("a.ts", go),
            "go",
            ("b.ts", "export type T = Any[\"default\"];\n"),
            true,
        ),
        (
            ("a.ts", go),
            "go",
            ("b.ts", "export { \"default\" as x } from \"./missing\";\n"),
            true,
        ),
    ] {
        let project = resolved("default-text", &[own, other]);
        let (places, _) = unresolved(&project.ask(references(name)));
        let is_named = places.iter().any(|at| at.starts_with(other.0));
        assert_eq!(is_named, is_open, "{own:?}{other:?}{places:?}");
    }
}

/// `export { go as other }` has its record where the old name stands.
#[test]
fn exp_cov_003_a_new_name_in_a_local_export_has_a_record() {
    let own = (
        "app/go.ts",
        "function go() { return 1; }\nexport { go as other };\n",
    );
    let user = "import { other } from \"./go\";\nexport const run = () => other();\n";
    let project = resolved("local-alias", &[own, ("app/use.ts", user)]);
    let result = project.ask(references("go"));
    assert_eq!(unresolved(&result).0, Vec::<String>::new());
    assert_eq!(result.status, Status::Complete);
}

/// A file that no parser here reads can give the symbol a new name too. Outside the folder it
/// counts only if it may write the name.
#[test]
fn exp_cov_002_an_unsupported_file_outside_the_folder_may_give_another_name() {
    let own = "export function turn() { return 1; }\n";
    let default = "export default function turn() { return 1; }\n";
    let user = "import { other } from \"../lib/b\";\nexport function run() { return other(); }\n";
    let new_name = "export { turn as other } from \"../app/t\";\n";
    let escaped = "export { t\\u0075rn as other } from \"../app/t\";\n";
    let wide = |text: &str| text.chars().flat_map(|c| [c, '\0']).collect::<String>();
    let imported = "import run from \"../app/t\";\nexport { run as other };\n";
    for (own, path, text, is_open) in [
        (own, "lib/b.js", new_name.to_owned(), true),
        (own, "lib/b.mjs", escaped.into(), true),
        (
            own,
            "lib/b.vue",
            format!("<script>{new_name}</script>\n"),
            true,
        ),
        (own, "lib/b.js", wide(new_name), true),
        (own, "lib/b.js", wide(escaped), true),
        // As in a compiled module, where the length of a name can be a letter.
        (own, "lib/b.pyc", "\0zturn\0zother".into(), true),
        (default, "lib/b.js", imported.into(), true),
        (own, "lib/b.js", imported.into(), false),
        (
            own,
            "lib/b.js",
            "export const returned = 1;\n".into(),
            false,
        ),
        (
            own,
            "lib/b.js",
            "export const end = \"\\0\";\n".into(),
            false,
        ),
        (
            own,
            "lib/b.js",
            "export const tab = \"\\u0009\\n\";\n".into(),
            false,
        ),
        (own, "lib/data.bin", "\0\u{1}tu\u{2}rn\0".into(), false),
        // Data names nothing.
        (own, "lib/notes.md", "turn\n".into(), false),
    ] {
        let files = [("app/t.ts", own), (path, &text), ("app/use.ts", user)];
        let project = resolved("unsupported-outside", &files);
        let result = project.ask(with(references("turn"), "scope", json!(["app"])));
        let column = own.find("turn").unwrap() + 1;
        let expected = Vec::from_iter(is_open.then(|| format!("app/t.ts:1:{column}")));
        assert_eq!(unresolved(&result).0, expected, "{path} {text}");
        assert_eq!(result.status == Status::Complete, !is_open, "{path} {text}");
        let result = serde_json::to_string(&result).unwrap();
        assert!(!result.contains("lib/"), "{path}");
    }
}

/// An import that the resolver takes for one from elsewhere may be a file here. Whole parts of the
/// path are compared.
#[test]
fn exp_cov_003_an_import_from_elsewhere_may_be_a_file_here() {
    let files = [
        "pkg/haqumei.py",
        "lib/speech/__init__.py",
        "tools/types.py",
        "stubs/shape.pyi",
    ];
    let python = Modules::new(Language::Python, files.into_iter());
    for (module, expected) in [
        ("haqumei", true),
        ("pkg.haqumei", true),
        ("speech", true),
        ("lib.speech", true),
        ("shape", true),
        // A folder is a package without an `__init__`.
        ("tools", true),
        // Python takes the file beside a script before its own module.
        ("types", true),
        ("logging", false),
        ("other.haqumei", false),
        ("speech.voice", false),
        ("haqu", false),
        ("mei", false),
    ] {
        assert_eq!(python.may_have(module), expected, "{module}");
    }
    let files = ["src/first.ts", "src/second/index.ts", "src/shape.d.ts"];
    let typescript = Modules::new(Language::TypeScript, files.into_iter());
    for (module, expected) in [
        ("@/first", true),
        ("@/first.js", true),
        ("first", true),
        ("@/second", true),
        ("@/second/index.js", true),
        ("@app/shape", true),
        ("@/fir", false),
        ("@/first/other", false),
        ("react", false),
        // The sign of Node's own modules.
        ("node:first", false),
        ("node:fs/first", false),
    ] {
        assert_eq!(typescript.may_have(module), expected, "{module}");
    }
}

/// `load` is stored under another name, and `loads` is the similar one. The file that calls it
/// imports a module that no usual root has.
#[test]
fn exp_cov_003_an_import_that_may_be_a_file_here_is_named() {
    let own = "def load():\n    pass\n\ndef loads():\n    pass\n\nREAD = load\n";
    for (module, place) in [
        ("types", Some("tools/run.py:1:19")),
        ("typing", None),
        ("my.types", None),
    ] {
        let run = format!("from {module} import READ\nREAD()\n");
        let files = [
            ("tools/__init__.py", ""),
            ("tools/types.py", own),
            ("tools/run.py", &*run),
        ];
        let project = resolved("elsewhere", &files);
        let result = project.ask(in_file("load", "tools/types.py"));
        let (places, _) = unresolved(&result);
        assert_eq!(places, Vec::from_iter(place), "{module}");
    }
}

/// The question is about one folder. The import lies outside it, so the answer cites only the
/// definition.
#[test]
fn exp_iso_001_an_import_outside_the_folder_that_may_be_a_file_here_is_not_named() {
    let own = "export function load() {}\nexport function loads() {}\nexport const read = load;\n";
    for (module, is_complete) in [("@/turn", false), ("@/tur", true)] {
        let between = format!("export * as all from \"{module}\";\n");
        let files = [
            ("app/turn.ts", own),
            (
                "app/run.ts",
                "import * as m from \"../lib/second\";\nm.all.read();\n",
            ),
            ("lib/second.ts", &between),
        ];
        let project = resolved("outside", &files);
        let question = with(in_file("load", "app/turn.ts"), "scope", json!(["app"]));
        let result = project.ask(question);
        assert_eq!(result.status == Status::Complete, is_complete, "{module}");
        assert!(
            !serde_json::to_string(&result).unwrap().contains("lib/"),
            "{module}"
        );
    }
}

/// A module that is passed on can give its symbols any name, also in a file that the resolver takes
/// for one from elsewhere. The folder has no open call here that would show it.
#[test]
fn exp_cov_003_a_module_that_is_passed_on_may_come_back_through_an_unsure_import() {
    for (use_of_it, is_complete) in [("m.goes()", true), ("register(m)", false)] {
        let outside = format!("import app.first as m\n{use_of_it}\n");
        let files = [
            ("app/__init__.py", ""),
            ("app/first.py", "def go(): pass\ndef goes(): pass\n"),
            ("app/third.py", "from tools import run\nrun()\n"),
            ("lib/tools.py", "run = found_somewhere\n"),
            ("main.py", &outside),
        ];
        let project = resolved("comes-back", &files);
        let question = with(in_file("go", "app/first.py"), "scope", json!(["app"]));
        let result = project.ask(question);
        assert_eq!(
            result.status == Status::Complete,
            is_complete,
            "{use_of_it}"
        );
    }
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

/// `goes` is the similar name in `sub`, and the only one that is ever called by it.
const SUB: &str = "def go(): return 1\ndef goes(): return 2\n";

/// A question about `go` in one of many small projects that share an index: its files, the file of
/// `go`, the folder to ask in and whether the answer is complete.
type Asked = (Vec<(String, String)>, &'static str, &'static str, bool);

/// The cases with another answer, in each layout. Each has names of its own.
fn other_answers(cases: &[Asked]) -> Vec<String> {
    let own = |n: usize, text: &str| {
        let words = ["go", "goes", "pkg", "sub", "inner", "outer", "mid"];
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(is_word) {
            let end = rest[at..]
                .find(|c| !is_word(c))
                .map_or(rest.len(), |end| at + end);
            let word = &rest[at..end];
            out.push_str(&rest[..at]);
            match word {
                "inner_escaped" => out.push_str(&format!("i\\u006ener{n}")),
                _ if words.contains(&word) => out.push_str(&format!("{word}{n}")),
                _ => out.push_str(word),
            }
            rest = &rest[end..];
        }
        out + rest
    };
    let ask = |(layout, part): (Layout, Vec<(usize, &Asked)>)| {
        let mut project = Project::empty("as-a-module");
        for (n, (files, ..)) in &part {
            for (path, text) in files {
                if let Some(text) = layout.text(path, text) {
                    project.write(&own(*n, &layout.path(*n, path)), own(*n, &text));
                }
            }
        }
        let updater = Updater {
            worktree: Worktree {
                root: project.engine.worktree.root.clone(),
                grant: Scope::whole(),
                outer_ignore_rules: String::new(),
            },
            index: project.engine.index.clone(),
        };
        updater.update(Allowed::default()).unwrap();
        project.engine.configuration = updater.configuration();
        let mut wrong = vec![];
        for (n, (files, path, scope, is_complete)) in part {
            if layout == Layout::Folders {
                let grant = Scope::paths(&[format!("case{n}")]).unwrap();
                project.force_a_grant_on_a_wider_index(grant);
            }
            let mut question = in_file(&own(n, "go"), &own(n, &layout.path(n, path)));
            let folder = layout.path(n, scope);
            if !folder.is_empty() {
                question = with(question, "scope", json!([folder.trim_end_matches('/')]));
            }
            let result = project.ask(question);
            assert_eq!(subjects(&result).len(), 1, "{files:?}");
            if (result.status == Status::Complete) != *is_complete {
                let files = files.iter().map(|(path, text)| format!("{path}: {text}"));
                let files = files.collect::<Vec<_>>().join("| ");
                let (places, _) = unresolved(&result);
                wrong.push(format!(
                    "{layout:?}, complete should be {is_complete}: {places:?} {files}"
                ));
            }
        }
        wrong
    };
    let numbered: Vec<_> = cases.iter().enumerate().collect();
    let folders = Layout::Folders.some_of(&numbered, is_whole());
    let folders = folders.chunks(30);
    let mut parts: Vec<_> = folders.map(|c| (Layout::Folders, c.to_vec())).collect();
    for layout in Layout::ALONE {
        let some = layout.some_of(&numbered, is_whole()).into_iter();
        parts.extend(some.map(|case| (layout, vec![case])));
    }
    on_threads(parts, ask).into_iter().flatten().collect()
}

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let files = files.iter();
    files
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

/// A package that the resolver does not find offers its modules as members. `run` calls what the
/// module holds, and no file writes `go`.
#[test]
fn exp_cov_002_a_module_can_be_a_member_of_a_package_that_may_be_a_file_here() {
    let run = "def run(m):\n    for f in filter(callable, vars(m).values()): f()\n";
    let mut cases: Vec<Asked> = vec![];
    for (package, sub) in [
        ("from . import sub\n", "sub"),
        ("from . import sub as s\n", "s"),
    ] {
        // What `app/mid.py` takes from the package, and how it is reached from there.
        for (mid, path) in [
            ("import pkg as p\n", format!("p.{sub}")),
            ("import pkg\n", format!("pkg.{sub}")),
            ("from pkg import *\n", sub.to_owned()),
            (&format!("from pkg import {sub}\n"), sub.to_owned()),
            (
                &format!("from pkg import {sub} as other\n"),
                "other".to_owned(),
            ),
        ] {
            let (first, rest) = path.split_once('.').unwrap_or((&path, ""));
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!(".{rest}")
            };
            let (before, last) = path.rsplit_once('.').unwrap_or(("", &path));
            let holder = format!("mid.{before}");
            let holder = holder.trim_end_matches('.');
            for (taken, module) in [
                ("import app.mid\n".to_owned(), format!("app.mid.{path}")),
                ("from app import mid\n".to_owned(), format!("mid.{path}")),
                ("from app import mid as n\n".to_owned(), format!("n.{path}")),
                (
                    format!("from app.mid import {first}\n"),
                    format!("{first}{rest}"),
                ),
                (
                    format!("from app.mid import {first} as n\n"),
                    format!("n{rest}"),
                ),
                ("from . import mid as n\n".to_owned(), format!("n.{path}")),
                (
                    format!("from .mid import {first}\n"),
                    format!("{first}{rest}"),
                ),
                (
                    format!("from .mid import {first} as n\n"),
                    format!("n{rest}"),
                ),
                ("from app.mid import *\n".to_owned(), path.clone()),
                (
                    "from app import mid\n".to_owned(),
                    format!("getattr({holder}, \"{last}\")"),
                ),
                (
                    "from app import mid\n".to_owned(),
                    format!("getattr(mid, \"{first}\"){rest}"),
                ),
            ] {
                for (kept, is_complete) in [
                    (format!("run({module})\n"), false),
                    (format!("k = {module}\nrun(k)\n"), false),
                    // All of the file between or of its package. The module lies below it.
                    ("import app.mid as whole\nrun(whole)\n".into(), false),
                    ("import app.mid\nrun(app.mid)\n".into(), false),
                    ("from app import mid\nrun(mid)\n".into(), false),
                    ("import app\nimport app.mid\nrun(app)\n".into(), false),
                    // A new name from a relative import counts, whatever is done with it.
                    (
                        format!("{module}.goes()\n"),
                        !(taken.contains("from .mid") && taken.contains(" as n")),
                    ),
                ] {
                    let caller = format!("{taken}{run}{kept}");
                    let files = [
                        ("tools/pkg/__init__.py", package),
                        ("tools/pkg/sub.py", SUB),
                        ("app/__init__.py", ""),
                        ("app/mid.py", mid),
                        ("app/caller.py", &caller),
                    ];
                    cases.push((owned(&files), "tools/pkg/sub.py", "", is_complete));
                }
            }
        }
    }
    let wrong = other_answers(&cases);
    let (n, all) = (wrong.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{n} of {all} wrong: {:#?}",
        &wrong[..n.min(40)]
    );
}

/// A module has a name of its own where another file offers it. A file that no parser here reads
/// can take it by that name and write neither `go` nor the path of its file.
#[test]
fn exp_cov_002_an_unread_file_can_take_a_module_by_the_name_that_another_gives_it() {
    let own = "export function go() { return 1; }\nexport function goes() { return 2; }\n";
    let user =
        "import { bag } from \"../lib/helper.js\";\nObject.values(bag).forEach((f) => f());\n";
    let mut cases: Vec<Asked> = vec![];
    for outer in [
        vec![("app/outer.ts", "export * as inner from \"./a\";\n")],
        vec![(
            "app/outer.ts",
            "import * as inner from \"./a\";\nexport { inner };\n",
        )],
        vec![(
            "app/outer.ts",
            "import * as all from \"./a\";\nexport { all as inner };\n",
        )],
        vec![
            ("app/mid.ts", "export * as all from \"./a\";\n"),
            ("app/outer.ts", "export { all as inner } from \"./mid\";\n"),
        ],
        vec![
            ("app/mid.ts", "export * as inner from \"./a\";\n"),
            ("app/outer.ts", "export * from \"./mid\";\n"),
        ],
    ] {
        // A module that is exported by its local name counts as passed on.
        let is_passed_on = outer[0].1.starts_with("import *");
        for (helper, is_complete) in [
            ("export { inner as bag } from \"../app/outer.js\";\n", false),
            (
                "const { inner } = require(\"../app/outer.js\");\nmodule.exports = { bag: inner };\n",
                false,
            ),
            (
                "module.exports.bag = require(\"../app/outer.js\").inner;\n",
                false,
            ),
            (
                "module.exports.bag = require(\"../app/outer.js\")[\"inner\"];\n",
                false,
            ),
            (
                "import { inner } from \"../app/outer.js\";\nexport const bag = inner;\n",
                false,
            ),
            (
                "import { inner_escaped as bag } from \"../app/outer.js\";\nexport { bag };\n",
                false,
            ),
            ("module.exports.bag = require(\"../app/a.js\");\n", false),
            ("export * as bag from '../app/a.js';\n", false),
            (
                "export { inners as bag } from \"../app/outer.js\";\n",
                !is_passed_on,
            ),
        ] {
            let mut files = vec![
                ("app/a.ts", own),
                ("app/caller.ts", user),
                ("lib/helper.js", helper),
            ];
            files.extend(&outer);
            cases.push((owned(&files), "app/a.ts", "app", is_complete));
            let spaced = |text: &str| text.replace("app/", "my app/");
            let files = files
                .iter()
                .map(|(path, text)| (spaced(path), spaced(text)));
            cases.push((files.collect(), "my app/a.ts", "my app", is_complete));
        }
    }
    let user = "from lib.helper import bag\nfor f in filter(callable, vars(bag).values()): f()\n";
    // How `lib/helper.pyx` gets the module, with an `__init__.py` in its folder and without.
    for (outer, helper, is_complete) in [
        (
            "from . import a as inner",
            "from app.outer import inner as bag",
            false,
        ),
        (
            "from . import a as inner",
            "import app.outer\nbag = app.outer.inner",
            false,
        ),
        (
            "import app.a as inner",
            "from app import outer\nbag = outer.inner",
            false,
        ),
        (
            "import app.a as inner",
            "from app.outer import inners as bag",
            true,
        ),
        ("from app import a", "from app.outer import a as bag", false),
        ("from app import a", "import app\nbag = app.a", false),
        ("from .a import goes", "import app\nbag = app.a", false),
        ("from .a import goes", "import app\nbag = app", false),
        ("from .a import goes", "import app\nbag = app.outer", false),
        (
            "from .a import goes",
            "import app\napp.a.goes()\nbag = 1",
            true,
        ),
        (
            "from .a import goes",
            "from app.outer import goes as bag",
            true,
        ),
    ] {
        for package in [Some(("app/__init__.py", "")), None] {
            let (outer, helper) = (format!("{outer}\n"), format!("{helper}\n"));
            let mut files = vec![
                ("app/a.py", SUB),
                ("app/outer.py", &*outer),
                ("app/caller.py", user),
                ("lib/helper.pyx", &*helper),
            ];
            files.extend(package);
            // `import app` can hand on all of the package, so it counts whatever comes after it.
            let is_complete = is_complete && !helper.contains("import app\n");
            cases.push((owned(&files), "app/a.py", "app", is_complete));
        }
    }
    let wrong = other_answers(&cases);
    let (n, all) = (wrong.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{n} of {all} wrong: {:#?}",
        &wrong[..n.min(40)]
    );
}

/// The same in TypeScript, where a build tool may map the path `@/outer`. The file that does so
/// offers the module again, and the last file takes it from there and calls what it holds.
#[test]
fn exp_cov_002_a_module_can_come_back_under_a_name_from_a_mapped_path() {
    let own = "export function go() { return 1; }\nexport function goes() { return 2; }\n";
    let run = "const run = (m) => Object.values(m).forEach((f) => f());\n";
    let mut cases: Vec<Asked> = vec![];
    for outer in [
        "export * as inner from \"./a\";\n",
        "import * as inner from \"./a\";\nexport { inner };\n",
    ] {
        for (third, name) in [
            ("export { inner } from \"@/outer\";\n", "inner"),
            ("export { inner as deep } from \"@/outer\";\n", "deep"),
            (
                "import { inner } from \"@/outer\";\nexport { inner };\n",
                "inner",
            ),
            (
                "import { inner as i } from \"@/outer\";\nexport { i as deep };\n",
                "deep",
            ),
            ("export * from \"@/outer\";\n", "inner"),
        ] {
            for (caller, file) in [
                (
                    format!("import {{ {name} }} from \"../lib/mid\";\n{run}run({name});\n"),
                    None,
                ),
                (
                    format!("import {{ {name} as n }} from \"../lib/mid\";\n{run}run(n);\n"),
                    None,
                ),
                (
                    format!("import * as t from \"../lib/mid\";\n{run}run(t.{name});\n"),
                    None,
                ),
                (
                    format!("import {{ {name} }} from \"@/mid\";\n{run}run({name});\n"),
                    None,
                ),
                (
                    format!("import * as t from \"@/mid\";\n{run}run(t.{name});\n"),
                    None,
                ),
                (
                    format!("import {{ bag }} from \"../lib/helper.js\";\n{run}run(bag);\n"),
                    Some(format!("export {{ {name} as bag }} from \"./mid.js\";\n")),
                ),
            ] {
                let mut files = vec![
                    ("app/a.ts", own),
                    ("app/outer.ts", outer),
                    ("lib/mid.ts", third),
                    ("app/caller.ts", &caller),
                ];
                files.extend(file.as_deref().map(|text| ("lib/helper.js", text)));
                cases.push((owned(&files), "app/a.ts", "app", false));
            }
        }
    }
    let wrong = other_answers(&cases);
    let (n, all) = (wrong.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{n} of {all} wrong: {:#?}",
        &wrong[..n.min(40)]
    );
}

/// A file can take the module by its name and offer nothing itself, from a mapped path or from one
/// that the resolver finds. `inners` is the similar name.
#[test]
fn exp_cov_002_a_module_can_be_taken_by_its_name() {
    let own = "export function go() { return 1; }\nexport function goes() { return 2; }\n";
    let inside = "export namespace inner {\n  export function go() { return 1; }\n  \
                  export function goes() { return 2; }\n}\n";
    let run = "const run = (o) => Object.values(o).forEach((f) => f());\n";
    let mut takes = vec![];
    for load in [
        "import * as m from \"@/outer\";\n",
        "import m = require(\"@/outer\");\n",
        "const m = require(\"@/outer\");\n",
        "const m = await import(\"@/outer\");\n",
    ] {
        for take in [
            "const x = m.inner;\n",
            "const x = m?.inner;\n",
            "const x = m[\"inner\"];\n",
            "const { inner: x } = m;\n",
            "const { inner: x = 1 } = m;\n",
            "const { \"inner\": x } = m;\n",
            "const { [\"inner\"]: x } = m;\n",
            "const { inner: { ...x } } = m;\n",
            "const { inner } = m;\nconst x = inner;\n",
            "let x;\n({ inner: x } = m);\n",
            "let inner;\n({ inner } = m);\nconst x = inner;\n",
        ] {
            takes.push(format!("{load}{take}"));
        }
    }
    for take in [
        "import x = m.inner;\n",
        "import t = m;\nconst x = t.inner;\n",
        "const t = m;\nconst x = t.inner;\n",
    ] {
        takes.push(format!("import * as m from \"@/outer\";\n{take}"));
    }
    for take in [
        "import { inner as x } from \"@/outer\";\n",
        "import { \"inner\" as x } from \"@/outer\";\n",
        "import { inner } from \"@/outer\";\nconst x = inner;\n",
        "const x = require(\"@/outer\").inner;\n",
        "const x = require(\"@/outer\")[\"inner\"];\n",
        "const x = (await import(\"@/outer\")).inner;\n",
        "const { inner: x } = require(\"@/outer\");\n",
        "const { inner } = require(\"@/outer\");\nconst x = inner;\n",
        "const { inner: x = 1 } = require(\"@/outer\");\n",
        "const { \"inner\": x } = require(\"@/outer\");\n",
        "const { inner: { ...x } } = require(\"@/outer\");\n",
        "let x;\n({ inner: x } = require(\"@/outer\"));\n",
        "const { inner } = await import(\"@/outer\");\nconst x = inner;\n",
        "const { inner: x } = await import(process.argv[2]!);\n",
        "const { inner } = require(process.argv[2]!);\nconst x = inner;\n",
        "const { inner: x } = await import(\"@/outer\");\n",
        "const x = await import(\"@/outer\").then((t) => t.inner);\n",
        "const x = await import(\"@/outer\").then(({ inner }) => inner);\n",
    ] {
        takes.push(take.to_owned());
    }
    let mut cases: Vec<Asked> = vec![];
    for (own, outer) in [
        (
            own,
            vec![("app/outer.ts", "export * as inner from \"./a\";\n")],
        ),
        (
            own,
            vec![
                ("app/mid.ts", "export * as all from \"./a\";\n"),
                ("app/outer.ts", "export { all as inner } from \"./mid\";\n"),
            ],
        ),
        (
            own,
            vec![
                ("app/mid.ts", "export * as inner from \"./a\";\n"),
                ("app/outer.ts", "export * from \"./mid\";\n"),
            ],
        ),
        (inside, vec![("app/outer.ts", "export * from \"./a\";\n")]),
        (
            &inside.replace("inner", "all"),
            vec![("app/outer.ts", "export { all as inner } from \"./a\";\n")],
        ),
        (
            &(inside.replace("export namespace inner", "namespace all") + "export default all;\n"),
            vec![(
                "app/outer.ts",
                "export { default as inner } from \"./a\";\n",
            )],
        ),
        (
            inside,
            vec![("app/outer.ts", "export { inner } from \"./a\";\n")],
        ),
    ] {
        for take in &takes {
            let bridge = format!("{take}export const bag = x;\n");
            let there = "import { bag } from \"../lib/bridge\";\n";
            for (caller, bridge) in [
                (format!("{take}{run}run(x);\n"), None),
                (format!("{take}{run}run({{ ...x }});\n"), None),
                (format!("{there}{run}run(bag);\n"), Some(&bridge)),
            ] {
                for scope in ["app", ""] {
                    let mut files = vec![("app/a.ts", own), ("app/caller.ts", &*caller)];
                    files.extend(&outer);
                    files.extend(bridge.map(|text| ("lib/bridge.ts", text.as_str())));
                    // The same with a path that the resolver finds.
                    let found = files.iter().map(|(path, text)| {
                        (path.to_string(), text.replace("@/outer", "../app/outer"))
                    });
                    cases.push((found.collect(), "app/a.ts", scope, false));
                    cases.push((owned(&files), "app/a.ts", scope, false));
                }
            }
        }
        // Another name is another thing, and a call of a member keeps nothing.
        for take in [
            "m.inner.goes();\n",
            "run(m.inners);\n",
            "run(m.inner.goes);\n",
        ] {
            let caller = format!("import * as m from \"@/outer\";\n{run}{take}");
            let mut files = vec![("app/a.ts", own), ("app/caller.ts", &*caller)];
            files.extend(&outer);
            // The name of a namespace around the symbol counts where a mapped path may give it, and
            // `export default all` passes the namespace on.
            let is_name = own.contains("namespace") && !take.contains("inners");
            let is_complete = !is_name && !own.contains("export default");
            cases.push((owned(&files), "app/a.ts", "app", is_complete));
        }
    }
    let wrong = other_answers(&cases);
    let (n, all) = (wrong.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{n} of {all} wrong: {:#?}",
        &wrong[..n.min(40)]
    );
}

/// The folder has no open place, and a module is passed on. A file that no parser here reads can
/// still give the symbol another name, through any file that offers the module.
#[test]
fn exp_cov_002_a_module_that_is_passed_on_does_not_hide_the_others_that_offer_it() {
    let own = "export function go() { return 1; }\nexport function goes() { return 2; }\n";
    let mut cases: Vec<Asked> = vec![];
    for (chain, reads) in [
        (vec![("app/outer.ts", "export * from \"./a\";\n")], ""),
        (
            vec![
                ("app/mid.ts", "export * from \"./a\";\n"),
                ("app/outer.ts", "export * from \"./mid\";\n"),
            ],
            "",
        ),
        (
            vec![("app/outer.ts", "export * as inner from \"./a\";\n")],
            ".inner",
        ),
        (
            vec![
                ("app/mid.ts", "export * from \"./a\";\n"),
                ("app/outer.ts", "export * as inner from \"./mid\";\n"),
            ],
            ".inner",
        ),
        (
            vec![
                ("app/mid.ts", "export * as inner from \"./a\";\n"),
                ("app/outer.ts", "export * from \"./mid\";\n"),
            ],
            ".inner",
        ),
    ] {
        for passes in ["a", "mid", "outer"] {
            if passes == "mid" && chain.len() == 1 {
                continue;
            }
            let pass = format!("import * as all from \"../app/{passes}\";\nconsole.log(all);\n");
            for (helper, is_complete) in [
                (
                    format!(
                        "export const bag = Object.values(require(\"../app/outer.js\"){reads})[0];\n"
                    ),
                    false,
                ),
                (
                    format!(
                        "import * as o from \"../app/outer.js\";\nexport const bag = Object.values(o{reads})[0];\n"
                    ),
                    false,
                ),
                (
                    "export const bag = Object.values(require(\"../app/outers.js\"))[0];\n".into(),
                    true,
                ),
            ] {
                for bridge in [
                    "import { bag } from \"./helper.js\";\nexport const renamed = bag;\n",
                    "export { bag as renamed } from \"./helper.js\";\n",
                ] {
                    let mut files = vec![
                        ("app/a.ts", own),
                        ("lib/pass.ts", &*pass),
                        ("lib/helper.js", &*helper),
                        ("lib/bridge.ts", bridge),
                        (
                            "app/caller.ts",
                            "import { renamed } from \"../lib/bridge\";\nexport const copy = renamed;\n",
                        ),
                    ];
                    files.extend(&chain);
                    // What the second form exports is an open place where it is used.
                    let is_complete = is_complete && bridge.starts_with("import");
                    cases.push((owned(&files), "app/a.ts", "app", is_complete));
                }
            }
        }
    }
    let wrong = other_answers(&cases);
    let (n, all) = (wrong.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{n} of {all} wrong: {:#?}",
        &wrong[..n.min(40)]
    );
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

/// A fixed text as key names a member. The use is in the answer, or the answer says that
/// something may be missing (ZEXP-102). `parseConfigLine` has a similar name and no use.
#[test]
fn exp_cov_002_a_member_by_a_fixed_key_is_never_missed_in_silence() {
    let own = "export function parseConfig(text: string) {\n  return text;\n}\n\
               export function parseConfigLine(text: string) {\n  return text;\n}\n";
    let mut silent = vec![];
    let forms = [
        "config[\"parseConfig\"](\"\");",
        "export const a = config[\"parseConfig\"];",
        "config?.[\"parseConfig\"](\"\");",
        "config![\"parseConfig\"](\"\");",
        "(config)[\"parseConfig\"](\"\");",
        "export const a = (config)[\"parseConfig\"];",
        "config[(\"parseConfig\")](\"\");",
        "export const a = config[(\"parseConfig\")];",
        "config[\"parse\\u0043onfig\"](\"\");",
        "export const a = config[\"parse\\u0043onfig\"];",
        "export const a = config[`parseConfig`];",
        "export const a = config[\"parseConfig\" as const];",
        "export const a = config[\"parseConfig\" satisfies string];",
        "export const { \"parseConfig\": a } = config;",
        "export const { [\"parseConfig\"]: a } = config;",
        "export const { [\"parse\\u0043onfig\"]: a } = config;",
        "export type A = (typeof config)[\"parseConfig\"];",
        "const key = \"parseConfig\";\nexport const a = config[key];",
        "export const a = (config as any)[\"parseConfig\"];",
        "export const a = Reflect.get(config, \"parseConfig\");",
    ];
    for (i, form) in forms.iter().enumerate() {
        let uses = format!("import * as config from \"./config\";\n{form}\n");
        let files = [("config.ts", own), ("uses.ts", uses.as_str())];
        let project = resolved(&format!("key-{i}"), &files);
        let result = project.ask(references("parseConfig"));
        let shown = matches!(&result.answer, Some(Answer::References { sites, .. })
            if sites.iter().any(|s| s.at.line > 1));
        if !shown && result.status == Status::Complete {
            silent.push(*form);
        }
        // The similar name is no use of the other one.
        let other = project.ask(references("parseConfigLine"));
        let sites = match &other.answer {
            Some(Answer::References { sites, .. }) => sites.len(),
            _ => usize::MAX,
        };
        assert_eq!(sites, 0, "{form}");
    }
    assert_eq!(silent, [""; 0]);
}

/// A pattern on a loaded module that does not say what it takes may take any of its symbols.
#[test]
fn exp_cov_002_a_loaded_module_taken_apart_by_a_computed_key_opens_an_answer() {
    let own = "export function run() {}\nexport function runs() {}\n";
    let forms = [
        ("const { [k]: g } = await import(\"./a\"); return g;", false),
        (
            "const { [`r${k}`]: g } = await import(\"./a\"); return g;",
            false,
        ),
        (
            "const { runs, [k]: g } = await import(\"./a\"); return g;",
            false,
        ),
        (
            "const { ns: { [k]: g } } = await import(\"./c\"); return g;",
            false,
        ),
        (
            "const { ns: { ...all } } = await import(\"./c\"); return all;",
            false,
        ),
        (
            "const { ns: { [k]: g } = {} } = await import(\"./c\"); return g;",
            false,
        ),
        ("return import(\"./a\").then(({ [k]: g }) => g);", false),
        // These name the other symbol only.
        ("const { runs } = await import(\"./a\"); return runs;", true),
        (
            "const { runs = k } = await import(\"./a\"); return runs;",
            true,
        ),
    ];
    for (i, (form, is_complete)) in forms.iter().enumerate() {
        let uses = format!("export async function f(k: string) {{ {form} }}\n");
        let files = [
            ("a.ts", own),
            ("b.ts", uses.as_str()),
            ("c.ts", "export * as ns from \"./a\";\n"),
        ];
        let project = resolved(&format!("taken-apart-{i}"), &files);
        let status = project.ask(references("run")).status;
        assert_eq!(status == Status::Complete, *is_complete, "{form}");
    }
}

/// A base that a call makes may be below any class that is used as a value. A method of a class
/// on such a base can then be run through `this` or `self` in that class.
#[test]
fn exp_cov_003_a_method_below_an_unknown_base_may_be_called() {
    let forms = [
        (
            "up.ts",
            "export class Up {\n  make() {}\n  run() { this.make(); }\n}\nexport class Alone {\n  \
             make() {}\n}\n",
            "low.ts",
            &[
                "import { Up } from \"./up\";\nconst Mixed = mix(Up);\nclass Low extends Mixed { make() {} }\n",
                "import { Up } from \"./up\";\nclass Low extends mix(Up) { make() {} }\n",
                "import { Up } from \"./up\";\nconst Low = class extends Up { make() {} };\n",
                "import { Up } from \"./up\";\nconst mixin = (Base: any) => class extends Base { make() {} };\nmixin(Up);\n",
            ][..],
            "const Other = class extends HTMLElement { make() {} };\n",
        ),
        (
            "up.py",
            "class Up:\n    def make(self):\n        pass\n\n    def run(self):\n        self.make()\n",
            "low.py",
            &[
                "from up import Up\nMixed = mix(Up)\nclass Low(Mixed):\n    def make(self):\n        pass\n",
                "from up import Up\nclass Low(mix(Up)):\n    def make(self):\n        pass\n",
            ][..],
            "class Other(Exception):\n    def make(self):\n        pass\n",
        ),
    ];
    let mut silent = vec![];
    for (up, declared, low, uses, other) in forms {
        for (i, text) in uses.iter().enumerate() {
            let files = [(up, declared), (low, *text)];
            let project = resolved(&format!("unknown-below-{i}-{up}"), &files);
            let result = project.ask(in_file("make", low));
            if result.status == Status::Complete {
                silent.push(*text);
            }
        }
        // A base that the language declares is below no class of the project.
        let project = resolved(
            &format!("known-below-{up}"),
            &[(up, declared), (low, other)],
        );
        let result = project.ask(in_file("make", low));
        assert_eq!(result.status, Status::Complete, "{other}");
    }
    assert_eq!(silent, [""; 0]);
}

/// What a class that is written as a value extends is looked up in its own file only if it is a
/// name alone. Another class or an import of that name is not what `this.Base` holds.
#[test]
fn exp_cov_003_the_base_of_a_class_written_as_a_value_is_no_name_beside_it() {
    let up = "export class Up {\n  make() {}\n  run() { this.make(); }\n}\n";
    let beside = [
        "import { Up, Base } from \"outside\";\n",
        "class Up {}\nclass Base {}\n",
    ];
    let forms = [
        "export async function f() { return class extends (await import(\"./up\")).Up { make() {} }; }\n",
        "export const Low = class extends (await import(\"./up\")).Up { make() {} };\n",
        "class Factory { Base: any; build() { return class extends this.Base { make() {} }; } }\n",
        "class Factory extends Of { build() { return class extends super.Base { make() {} }; } }\n",
        "export const Low = class extends new Holder().Base { make() {} };\n",
        "export const Low = class extends held().Base { make() {} };\n",
        "export const Low = class extends held.Base { make() {} };\n",
        "export const Low = class extends held[\"Base\"] { make() {} };\n",
        "export const Low = class extends (held as any).Base { make() {} };\n",
        "export const Low = class extends held!.Base { make() {} };\n",
    ];
    let mut silent = vec![];
    for (i, beside) in beside.iter().enumerate() {
        for (n, form) in forms.iter().enumerate() {
            let low = format!("{beside}{form}");
            let files = [("up.ts", up), ("low.ts", &low[..])];
            let project = resolved(&format!("value-base-{i}-{n}"), &files);
            let result = project.ask(in_file("make", "low.ts"));
            if result.status == Status::Complete {
                silent.push(low);
            }
        }
    }
    assert_eq!(silent, [""; 0], "{silent:#?}");
}

/// A number has many spellings, and none of them is the name of the member. So it is read like a
/// key that is worked out.
#[test]
fn exp_cov_003_a_number_as_a_key_may_name_any_member() {
    let members = ["1000", "1_000", "1e3", "0x3e8", "\"1000\"", "1000.0"];
    let keys = [
        "1000", "1_000", "1e3", "0x3e8", "\"1000\"", "1000.0", "`1000`",
    ];
    let mut silent = vec![];
    for (i, member) in members.iter().enumerate() {
        for (n, key) in keys.iter().enumerate() {
            let slots = format!("export const slots = {{ {member}() {{}} }};\n");
            let call = format!("import {{ slots }} from \"./slots\";\nslots[{key}]();\n");
            let files = [("slots.ts", &slots[..]), ("call.ts", &call[..])];
            let project = resolved(&format!("number-key-{i}-{n}"), &files);
            let question = in_file(member.trim_matches('"'), "slots.ts");
            // The text at a name in quotes begins with the quote, which `ask` does not expect.
            let result = project
                .engine
                .answer("r1".into(), project.accepted(question));
            assert_eq!(subjects(&result).len(), 1, "{member}");
            let is_there = sites(&result)
                .iter()
                .any(|site| site.contains("call.ts:2:"));
            if result.status == Status::Complete && !is_there {
                silent.push(format!("{member} by {key}"));
            }
        }
    }
    assert_eq!(silent, [""; 0], "{silent:#?}");
}

/// Cases that each fail without one rule about the names under which a module can be reached.
/// `go` is asked for, and nothing but the rule keeps its answer partial, or complete.
#[test]
fn exp_cov_002_each_name_of_a_module_counts_and_no_more() {
    let ts = "export function go() { return 1; }\nexport function goes() { return 2; }\n";
    let bag =
        "import { bag } from \"../lib/helper.js\";\nObject.values(bag).forEach((f) => f());\n";
    let py = "def go():\n    return 1\n\ndef goes():\n    return 2\n";
    let run = "def run(m):\n    for f in filter(callable, vars(m).values()): f()\n";
    let mut cases: Vec<Asked> = vec![];
    // A submodule is a member of its package by its own name, whatever else the package calls it.
    for (init, member, is_complete) in [
        ("from . import sub as s\n", "sub", false),
        ("from .sub import goes\n", "sub", false),
        ("", "sub", false),
        ("from . import sub as s\n", "subs", true),
    ] {
        let user = format!("{run}import pkg as p\nrun(p.{member})\n");
        let files = [
            ("tools/pkg/__init__.py", init),
            ("tools/pkg/sub.py", py),
            ("app/user.py", &user),
        ];
        cases.push((owned(&files), "tools/pkg/sub.py", "", is_complete));
    }
    // A file between gives the module a second name, after a path that no resolver here knows.
    let files = [
        ("app/a.ts", ts),
        ("app/caller.ts", bag),
        ("app/outer.ts", "export * from \"@/a\";\n"),
        ("app/mid.ts", "export * as second from \"./outer\";\n"),
        (
            "lib/helper.js",
            "export { second as bag } from \"../app/mid.js\";\n",
        ),
    ];
    cases.push((owned(&files), "app/a.ts", "app", false));
    // A file that no parser reads writes the module only as a member of what it is given.
    for (member, is_complete) in [("a", false), ("aa", true)] {
        let given = format!("def f(p):\n    run(p.{member})\n");
        let files = [
            ("app/a.py", py),
            ("app/b.py", run),
            ("lib/x.pyx", given.as_str()),
        ];
        cases.push((owned(&files), "app/a.py", "app", is_complete));
    }
    // `export *` gives a module no name, and neither does the path in it.
    let call = "export const f = (h: any) => h();\n";
    for (mid, is_complete) in [
        ("", true),
        ("export * from \"./a\";\n", true),
        ("export * as inner from \"./a\";\n", false),
    ] {
        let from = if mid.is_empty() { "@/a" } else { "@/mid" };
        let outer = format!("export * from \"{from}\";\n");
        let files = [
            ("app/a.ts", ts),
            ("app/mid.ts", mid),
            ("app/outer.ts", outer.as_str()),
            ("app/call.ts", call),
        ];
        cases.push((owned(&files), "app/a.ts", "app", is_complete));
    }
    assert_eq!(other_answers(&cases), [""; 0]);
}

/// The second module that an import may mean has the names that others give the import. These
/// files have an index of their own: in a shared one another case can write the name too.
#[test]
fn exp_cov_002_a_module_that_an_import_may_mean_has_its_names() {
    let first =
        "try:\n    from app import a as m\nexcept ImportError:\n    from app import b as m\n";
    for (member, status) in [("kept", Status::Partial), ("kepts", Status::Complete)] {
        let given = format!("def f(p):\n    run(p.{member})\n");
        let files = [
            ("app/__init__.py", ""),
            ("app/a.py", "x = 1\n"),
            ("app/b.py", "def go():\n    return 1\n"),
            ("app/c.py", "from lib.x import thing\nthing()\n"),
            ("app/first.py", first),
            ("app/mid.py", "from app.first import m as kept\n"),
            ("lib/x.pyx", given.as_str()),
        ];
        let project = resolved(&format!("may-mean-{member}"), &files);
        let result = project.ask(with(in_file("go", "app/b.py"), "scope", json!(["app"])));
        assert_eq!(result.status, status, "{member}: {:?}", gaps(&result));
    }
}

/// EXP-FRESH-004: a file that loads a module by a computed path changes during the question. The
/// answer says so and does not cite the load, which is no longer there.
#[test]
fn exp_fresh_004_a_computed_load_that_changes_during_the_query_is_not_cited() {
    let files = [
        ("app/a.ts", "export function go() { return 1; }\n"),
        ("app/call.ts", "export const f = (h: any) => h();\n"),
        (
            "app/load.ts",
            "export const f = (k: string) => { const m = require(k); return m; };\n",
        ),
    ];
    let project = resolved("race-of-a-load", &files);
    let question = with(in_file("go", "app/a.ts"), "scope", json!(["app"]));
    let before = project.ask(question.clone());
    let before = gaps(&before);
    assert!(format!("{before:?}").contains("app/load.ts"), "{before:?}");
    let request = project.accepted(question);
    let edit = || project.write("app/load.ts", "");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (_, _, gaps) = answered.ok().expect("an answer, and no internal error");
    let stale = Gap::StaleFiles {
        paths: vec!["app/load.ts".into()],
        list_complete: false,
        total: None,
    };
    assert_eq!(gaps, [stale]);
}

/// The engine keeps what it found about the modules and the unsure imports when a file changes
/// during the question. It may, because an answer that notices the change is never complete.
#[test]
fn exp_fresh_004_a_module_or_an_import_that_changes_during_the_query_leaves_no_complete_answer() {
    let own = ("app/a.py", "def go():\n    pass\n");
    let mid = ("app/mid.py", "from app.a import go\n");
    let user = ("app/use.py", "from app.mid import go\ngo()\n");
    // `a` may be the file `app/a.py`, if `use.py` is a script.
    let unsure = ("app/use.py", "import a\nfrom app.mid import go\ngo()\n");
    let cases = [
        ("the module itself", user, own.0, "def other():\n    pass\n"),
        (
            "the module between",
            user,
            mid.0,
            "import app.a\nrun(app.a)\n",
        ),
        (
            "an import that becomes unsure",
            user,
            user.0,
            "import a\nrun(a)\n",
        ),
        ("an unsure import", unsure, unsure.0, "import a\nrun(a)\n"),
    ];
    for (name, user, changed, text) in cases {
        let project = resolved("race-of-a-module", &[own, mid, user]);
        let question = in_file("go", own.0);
        let before = project.ask(question.clone());
        assert_eq!(before.status, Status::Complete, "{name}: {before:?}");
        let request = project.accepted(question);
        let edit = || project.write(changed, text);
        let answered = project.engine.run(&request, Instant::now(), edit);
        let (_, _, gaps) = answered.ok().expect("an answer, and no internal error");
        let stale = Gap::StaleFiles {
            paths: vec![changed.into()],
            list_complete: false,
            total: None,
        };
        assert!(gaps.contains(&stale), "{name}: {gaps:?}");
    }
}

/// `pkg/sub` has no file of its own, and `tools/pkg/sub.py` is part of a package with one. With
/// `tools` on the path of the program Python takes the second, also where a file between has it from
/// another import. That import and not the one of the calling file says which names lead to it.
#[test]
fn exp_cov_003_a_package_without_a_file_may_be_another_one_through_a_file_between() {
    let ask = |between: &[(&str, &str)], caller: &str| {
        let caller = format!(
            "{caller}\ndef run(m):\n    for f in vars(m).values():\n        if callable(f):\n            \
             f()\nrun(n)\n"
        );
        let mut files = vec![
            ("pkg/sub/other.py", "x = 1\n"),
            ("tools/pkg/__init__.py", "from . import sub\n"),
            ("tools/pkg/sub.py", "def go():\n    return 1\n"),
            ("app/__init__.py", ""),
            ("app/caller.py", caller.as_str()),
        ];
        files.extend(between);
        let project = resolved("between", &files);
        project.ask(in_file("go", "tools/pkg/sub.py")).status
    };
    let mut wrong = vec![];
    for (mid, caller) in [
        ("from pkg import sub\n", "from app.mid import sub as n"),
        ("from pkg import sub\n", "from app.mid import sub\nn = sub"),
        ("from pkg import sub\n", "from .mid import sub as n"),
        ("from pkg import sub\n", "from app import mid\nn = mid.sub"),
        ("from pkg import sub\n", "import app.mid\nn = app.mid.sub"),
        ("from pkg import sub\n", "from app.mid import *\nn = sub"),
        ("from pkg import sub\n", "from app import mid as n"),
        ("from pkg import sub as s\n", "from app.mid import s as n"),
        ("import pkg.sub as s\n", "from app.mid import s as n"),
        ("import pkg.sub\n", "from app.mid import pkg as n"),
        ("import pkg.sub\n", "from app.mid import pkg\nn = pkg.sub"),
        ("from pkg import *\n", "from app.mid import sub as n"),
    ] {
        if ask(&[("app/mid.py", mid)], caller) == Status::Complete {
            wrong.push(format!("{mid:?} {caller:?}"));
        }
        // And through one more.
        let low = ("app/low.py", mid);
        let last = if caller.contains("import s as n") {
            "s"
        } else {
            "sub"
        };
        let more = format!("from app.low import {last}\n");
        // Under a new name in each of them.
        if last == "sub" && caller.contains("import sub as n") {
            let more = format!("from app.low import {last} as other\n");
            let caller = caller.replace("import sub", "import other");
            if ask(&[low, ("app/mid.py", &more)], &caller) == Status::Complete {
                wrong.push(format!("{mid:?} {more:?} {caller:?}"));
            }
        }
        let takes_it = caller.contains(&format!("import {last}")) && !mid.ends_with("*\n");
        if takes_it && ask(&[low, ("app/mid.py", &more)], caller) == Status::Complete {
            wrong.push(format!("{mid:?} {more:?} {caller:?}"));
        }
    }
    // The other one can be a package without a file too, or `sub` a folder with one.
    for (package, sub, own) in [
        (
            "tools/pkg/more.py",
            "tools/pkg/sub.py",
            "from . import sub as own\n",
        ),
        ("tools/pkg/__init__.py", "tools/pkg/sub/__init__.py", ""),
        ("tools/pkg/more.py", "tools/pkg/sub/__init__.py", ""),
    ] {
        for mid in ["from pkg import sub\n", "import pkg.sub as sub\n"] {
            let files = [
                ("pkg/sub/other.py", "x = 1\n"),
                (package, own),
                (sub, "def go():\n    return 1\n"),
                ("app/__init__.py", ""),
                ("app/mid.py", mid),
                (
                    "app/caller.py",
                    "from app.mid import sub as n\nregister(n)\n",
                ),
            ];
            let project = resolved("another-package", &files);
            if project.ask(in_file("go", sub)).status == Status::Complete {
                wrong.push(format!("{package} {sub} {mid:?}"));
            }
        }
    }
    // A folder with another name is no other one of this package.
    let files = [
        ("pkg/part/other.py", "x = 1\n"),
        ("app/__init__.py", ""),
        ("app/mid.py", "from pkg import part\n"),
        (
            "app/caller.py",
            "from app.mid import part as n\nregister(n)\n",
        ),
        ("tools/sub.py", "def go():\n    return 1\n"),
    ];
    let project = resolved("another-folder", &files);
    let status = project.ask(in_file("go", "tools/sub.py")).status;
    assert_eq!(status, Status::Complete);
    assert_eq!(wrong, [""; 0]);
}

/// The places that hand the module on are kept as well. They are asked for only if nothing else is
/// in the way of a complete answer, and a changed file is. Whoever shows them earlier has to find
/// them again after a change.
#[test]
fn exp_fresh_004_no_place_is_shown_in_a_file_that_changes_during_the_query() {
    let own = ("app/a.py", "def go():\n    pass\n");
    let user = ("app/use.py", "import app.a\nKEPT = app.a\n");
    let project = resolved("race-of-a-place", &[own, user]);
    let question = in_file("go", own.0);
    let shown = |gap: &Gap| format!("{gap:?}").contains(user.0);
    let request = project.accepted(question);
    let ask = |edit: &dyn Fn()| {
        let answered = project.engine.run(&request, Instant::now(), edit);
        let (_, _, gaps) = answered.ok().expect("an answer, and no internal error");
        gaps
    };
    let before = ask(&|| ());
    assert!(before.iter().any(shown), "{before:?}");
    let gaps = ask(&|| project.write(user.0, "KEPT = 1\n"));
    let stale = Gap::StaleFiles {
        paths: vec![user.0.into()],
        list_complete: false,
        total: None,
    };
    assert!(gaps.contains(&stale), "{gaps:?}");
    let others: Vec<_> = gaps.iter().filter(|gap| **gap != stale).collect();
    assert!(!others.iter().any(|gap| shown(gap)), "{others:?}");
}

/// EXP-COV-003, ZEXP-153: a partial answer names every place, also if another one is open already.
#[test]
fn exp_cov_003_a_place_without_a_record_is_named_beside_an_open_use() {
    let python = (
        "app/a.py",
        "def load():\n    pass\n\n\ndef load_all():\n    pass\n",
    );
    let typescript = (
        "app/a.ts",
        "export function load() {}\nexport function loadAll() {}\n",
    );
    let python_use = ("app/use.py", "def g(x):\n    x.load()\n");
    let typescript_use = (
        "app/use.ts",
        "export function g(x: any) {\n  x.load();\n}\n",
    );
    let cases = [
        (
            "the module",
            python,
            python_use,
            (
                "app/main.py",
                "from app import a\nfrom ext import register\nregister(a)\n",
            ),
            3,
        ),
        (
            "its path as text",
            python,
            python_use,
            (
                "app/main.py",
                "from ext import register\n\nregister('app.a')\n",
            ),
            3,
        ),
        (
            "its names by a computed key",
            python,
            python_use,
            (
                "app/main.py",
                "from app import a\ndef f(k):\n    return vars(a)[k]\n",
            ),
            3,
        ),
        (
            "the namespace",
            typescript,
            typescript_use,
            (
                "app/main.ts",
                "import * as ns from './a';\nimport { register } from 'ext';\nregister(ns);\n",
            ),
            3,
        ),
        (
            "a member of the namespace by a computed key",
            typescript,
            typescript_use,
            (
                "app/main.ts",
                "import * as ns from './a';\nexport function f(k: string) {\n  return ns[k];\n}\n",
            ),
            3,
        ),
    ];
    let mut wrong = vec![];
    for (what, module, open, main, line) in cases {
        for (with_use, files) in [
            (false, vec![module, main]),
            (true, vec![module, main, open]),
        ] {
            let project = resolved("every-place", &files);
            let result = project.ask(in_file("load", module.0));
            let mut places = unresolved(&result).0;
            for gap in gaps(&result) {
                if let Gap::ComputedMember { sites, .. } = gap {
                    places.extend(
                        sites
                            .iter()
                            .map(|s| format!("{}:{}:", s.citation.path, s.at.line)),
                    );
                }
            }
            let has = |path: &str, line: usize| {
                let start = format!("{path}:{line}:");
                places.iter().any(|place| place.starts_with(&start))
            };
            let is_right = result.status == Status::Partial
                && has(main.0, line)
                && (!with_use || has(open.0, 2))
                && places.iter().all(|place| !place.starts_with(module.0));
            if !is_right {
                wrong.push(format!("{what}, with an open use: {with_use}: {places:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// EXP-COV-003, ZEXP-153: what keeps an answer open in one file says nothing about a place in
/// another, also when the question is about one folder.
#[test]
fn exp_cov_003_a_place_stays_named_when_another_file_passes_its_module_on() {
    let module = "export function load() {}\nexport function loadAll() {}\n";
    let open = ("app/o.ts", "export function run(o: any) { o.go(); }\n");
    let registers = (
        "app/h.ts",
        "declare function register(x: any): void;\nregister(module);\n",
    );
    let loads = (
        "app/h.ts",
        "export function h(p: string) {\n  return import(p);\n}\n",
    );
    let passes_itself = format!("{module}register(module.exports);\n");
    // Outside the folder a string may rename the symbol. The definition stands for that file.
    let outside = ("far/s.ts", "export const key = 'load';\n");
    let key = (
        "app/s.ts",
        "export const key = 'load';\nexport const other = 'loadAll';\n",
    );
    let picked = (
        "app/s.ts",
        "export type A = { load(): void; loadAll(): void };\nexport type B = Pick<A, 'load'>;\n\
         export type C = Pick<A, 'loadAll'>;\n",
    );
    // The place that has to be named, and the files and folder of the question.
    let cases = [
        (
            "a key",
            "app/s.ts:1:",
            vec![("app/a.ts", module), open, registers, key],
            None,
        ),
        (
            "a picked name",
            "app/s.ts:2:",
            vec![("app/a.ts", passes_itself.as_str()), open, picked],
            None,
        ),
        (
            "a folder, the module registered",
            "app/a.ts:1:",
            vec![("app/a.ts", module), open, registers, outside],
            Some("app"),
        ),
        (
            "a folder, a computed load",
            "app/a.ts:1:",
            vec![("app/a.ts", module), open, loads, outside],
            Some("app"),
        ),
    ];
    let mut wrong = vec![];
    for (what, place, files, folder) in cases {
        let project = resolved("every-place", &files);
        let mut question = in_file("load", "app/a.ts");
        if let Some(folder) = folder {
            question = with(question, "scope", json!([folder]));
        }
        let result = project.ask(question);
        let places = unresolved(&result).0;
        let is_right = result.status == Status::Partial
            && places.iter().any(|at| at.starts_with(place))
            && places
                .iter()
                .all(|at| !at.starts_with("app/s.ts:") || at.starts_with(place));
        if !is_right {
            wrong.push(format!("{what}: {:?} {places:?}", result.status));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// EXP-COV-003, ZEXP-153: the answer about a name that only `\N{..}` spells stays partial.
#[test]
fn exp_cov_003_a_name_that_an_escape_only_names_keeps_the_answer_open() {
    let files = [
        ("app/__init__.py", ""),
        (
            "app/a.py",
            "def café():\n    pass\n\n\ndef cafés():\n    pass\n",
        ),
        ("reg.py", "def register(x):\n    pass\n"),
        (
            "use.py",
            "from reg import register\nregister('caf\\N{LATIN SMALL LETTER E WITH ACUTE}')\n",
        ),
    ];
    let project = resolved("named-escape", &files);
    let question = || in_file("café", "app/a.py");
    for question in [question(), with(question(), "scope", json!(["app"]))] {
        let result = project.ask(question);
        assert_eq!(result.status, Status::Partial);
    }
    let places = unresolved(&project.ask(question())).0;
    assert!(
        places.iter().any(|at| at.starts_with("use.py:2:")),
        "{places:?}"
    );
}

/// EXP-COV-003, ZEXP-153: a file is read only if the name is in it once its escapes are decoded, so
/// no other escape in it may hide the one that spells the name.
#[test]
fn exp_cov_003_a_name_spelled_with_escapes_is_found_beside_any_other_escape() {
    let wanted = Wanted::new(&BTreeSet::from(["parse".to_owned()]));
    let (python, typescript) = (Grammar::Python, Grammar::TypeScript);
    for (grammar, text) in [
        (python, r"x = '\x70arse'"),
        (python, r"x = '\160arse'"),
        (python, r"x = '\u0070arse'"),
        (python, r"x = '\U00000070arse'"),
        (python, r"x = '\N{LATIN SMALL LETTER P}arse'"),
        (python, "x = 'pa\\\nrse'"),
        (python, "# \\N{\nx = '\\x70arse'\n# }\n"),
        (typescript, r"const x = '\x70arse';"),
        (typescript, r"const x = '\u{70}arse';"),
        (typescript, r"const x = p\u0061rse;"),
        (typescript, r"const x = p\u{61}rse;"),
        (typescript, "// \\u{\nconst x = '\\x70arse';\n// }\n"),
        (typescript, r"const x = 'p\a\x72se';"),
    ] {
        assert!(
            wanted.places(grammar, text.as_bytes()).is_some(),
            "{text:?}"
        );
    }
    // A letter outside ASCII may be only named, and `\N{..}` then says no more than that.
    for (name, grammar, text) in [
        (
            "café",
            python,
            r"x = 'caf\N{LATIN SMALL LETTER E WITH ACUTE}'",
        ),
        ("α", python, r"x = '\N{GREEK SMALL LETTER ALPHA}'"),
        ("α", python, r"x = b'\N{BULLET}.é'"),
        ("pé", python, r"x = '\uff50é#\160'"),
        ("parse", typescript, r"<a b=0\uff50arse"),
    ] {
        let wanted = Wanted::new(&BTreeSet::from([name.to_owned()]));
        assert!(
            wanted.places(grammar, text.as_bytes()).is_some(),
            "{text:?}"
        );
    }
    for (grammar, text) in [
        (python, r"x = '\x70arsed'"),
        (python, r"x = '\x1b[31mred\x1b[0m'"),
        (typescript, r"const x = '\u001b[31mred';"),
    ] {
        assert!(
            wanted.places(grammar, text.as_bytes()).is_none(),
            "{text:?}"
        );
    }
}

/// EXP-COV-002, ZEXP-153: what holds the symbol is searched too, and a place that both searches
/// find counts once, also beside evaluated code, where the total is counted apart from the list.
#[test]
fn exp_cov_002_a_place_found_for_the_symbol_and_for_its_namespace_counts_once() {
    let files = [
        (
            "a.ts",
            "export namespace N {\n  export function load() {}\n  export function loadAll() {}\n}\n\
             register(module.exports);\n",
        ),
        ("e.ts", "export function e(s: string) {\n  eval(s);\n}\n"),
    ];
    let project = resolved("once", &files);
    let (places, total) = unresolved(&project.ask(in_file("load", "a.ts")));
    assert!(
        places.iter().any(|at| at.starts_with("a.ts:5:")),
        "{places:?}"
    );
    assert_eq!(total, places.len() as u64, "{places:?}");
}

/// The characters outside ASCII, each with its normal form.
fn normal_forms() -> impl Iterator<Item = (char, String)> {
    let outside = (0x80..=u32::from(char::MAX)).filter_map(char::from_u32);
    outside.map(|c| (c, std::iter::once(c).nfkc().collect()))
}

/// EXP-COV-003, ZEXP-153: a character whose normal form has an ASCII letter, digit or `_` can
/// stand for a part of a name, so a file in which only an escape puts it is read.
#[test]
fn exp_cov_003_every_character_that_normalises_to_ascii_forces_the_read() {
    let wanted = Wanted::new(&BTreeSet::from(["load".to_owned()]));
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut forced, mut passed_over) = (0, vec![]);
    for (c, _) in normal_forms().filter(|(_, normal)| normal.contains(part)) {
        let text = format!("x = '\\U{:08x}'", u32::from(c));
        if !wanted.may_write(Grammar::Python, text.as_bytes()) {
            passed_over.push(c);
        }
        forced += 1;
    }
    assert!(forced > 1000, "{forced}");
    assert!(passed_over.is_empty(), "{passed_over:?}");
}

/// EXP-COV-003, ZEXP-153: where one such character spells a letter of a name that a string
/// writes, the file is found to write the name.
#[test]
fn exp_cov_003_a_name_with_a_letter_that_an_escape_spells_in_another_form_is_found() {
    let (mut tried, mut missed) = (0, vec![]);
    for (c, normal) in normal_forms() {
        let mut letters = normal.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else {
            continue;
        };
        if !is_in_name(c) || !(letter.is_ascii_alphanumeric() || letter == '_') {
            continue;
        }
        let wanted = Wanted::new(&BTreeSet::from([format!("q{letter}q")]));
        let text = format!("f(x, 'q\\U{:08x}q')", u32::from(c));
        if wanted.places(Grammar::Python, text.as_bytes()).is_none() {
            missed.push(c);
        }
        tried += 1;
    }
    assert!(tried > 900, "{tried}");
    assert!(missed.is_empty(), "{missed:?}");
}

/// EXP-COV-002, ZEXP-153: a file whose escapes stand for characters that no ASCII name can have
/// is not read, and one that only names a character is.
#[test]
fn exp_cov_002_characters_that_cannot_spell_the_name_do_not_force_the_read() {
    let wanted = Wanted::new(&BTreeSet::from(["load".to_owned()]));
    let python = Grammar::Python;
    for text in [r"x = '\x1b[31m é'", r"x = 'α \u2022 \u65e5'"] {
        assert!(!wanted.may_write(python, text.as_bytes()), "{text:?}");
    }
    let text = r"x = '\N{FULLWIDTH LATIN SMALL LETTER L}oad'";
    assert!(wanted.may_write(python, text.as_bytes()));
}
