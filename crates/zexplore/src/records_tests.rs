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
        ("parse(1);", Some("3:1")),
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
