//! EXP-COV-003: a function leaves its file under some name, may go through a file between, and is
//! called once in a third file. The answer has to contain that call, or not be `complete`.
//!
//! The cases are the product of four tables: the ways out, through and in, and where the file
//! between lies. A way says for which names it is possible, so these are left out:
//!
//! - what the language does not allow, such as `import { default } from` without a new name,
//! - in a `.js` file, the forms that only TypeScript has (`export =`, `import x = require`),
//! - a question in a folder without the definition, because it finds no subject,
//! - in TypeScript, an import that can mean two files, because the resolver takes one path for one
//!   file. In Python, `try` and `except ImportError` can give two, and the tables have that.
//!
//! The whole product is about 76,000 cases and needs a minute and a half on a large machine. So the test that
//! always runs leaves most of it out. For each place of the file between it takes every pair of
//! ways, out and through, through and in, out and in, at least once. The other test is for a change to
//! the rules of a complete answer and takes all:
//! `cargo test --release -p zexplore --lib -- --ignored --nocapture every_way`
//!
//! Every case has a folder and names of its own, and the caller may read only that folder.
use super::*;
use std::sync::Mutex;
use zexplore_index::update::{Allowed, Updater};

/// How a module gives the function: the names after the module, as `["ns", "GO"]` for `m.ns.GO`.
/// None if the module itself is the function.
type Given = Vec<&'static str>;

/// The name of the way and the text.
type Text = (String, String);

fn member(of: &str, given: &[&str]) -> String {
    given
        .iter()
        .fold(of.to_owned(), |all, name| format!("{all}.{name}"))
}

/// The text with an escape for its last letter, which is the same string in both languages.
fn escaped(text: &str) -> String {
    let (last, _) = text.char_indices().last().unwrap();
    format!("{}\\x{:02x}", &text[..last], text.as_bytes()[last])
}

mod typescript {
    use super::*;

    /// What loads a module, as a statement before it and a call that lacks its path.
    const LOADERS: [(&str, &str, &str); 6] = [
        ("require", "", "require("),
        ("require renamed", "const load = require;\n", "load("),
        (
            "createRequire",
            "import { createRequire } from \"node:module\";\nconst load = createRequire(import.meta.url);\n",
            "load(",
        ),
        (
            "createRequire renamed",
            "import { createRequire as make } from \"node:module\";\n",
            "make(import.meta.url)(",
        ),
        (
            "createRequire of a module",
            "import * as all from \"node:module\";\n",
            "all.createRequire(import.meta.url)(",
        ),
        ("import()", "", "await import("),
    ];

    /// The function is called in a module that one of them loads, by its name and as one of all.
    fn loaded(given: &Given, from: &str) -> Vec<Text> {
        let before = member("m", &given[..given.len().max(1) - 1]);
        let whole = member("m", given);
        let mut ways = vec![];
        for (name, first, load) in LOADERS {
            let paths = [
                ("written", format!("\"{from}\"")),
                ("escaped", format!("\"{}\"", escaped(from))),
                ("computed", "process.argv[2]!".into()),
            ];
            for (kind, path) in paths {
                let m = format!("{first}const m = {load}{path});\n");
                ways.push((format!("{name}, {kind}, m.a"), format!("{m}{whole}()\n")));
                let each = format!("{m}for (const f of Object.values({before})) (f as any)()\n");
                ways.push((format!("{name}, {kind}, each"), each));
            }
        }
        ways
    }

    pub fn out() -> Vec<(Text, Given)> {
        let go = "function GO() { return 1; }\n";
        let ways: [(&str, String, Given); 14] = [
            ("export function", format!("export {go}"), vec!["GO"]),
            (
                "export default function",
                format!("export default {go}"),
                vec!["default"],
            ),
            (
                "export default name",
                format!("{go}export default GO;\n"),
                vec!["default"],
            ),
            (
                "export { a }",
                format!("{go}export {{ GO }};\n"),
                vec!["GO"],
            ),
            (
                "export { a as b }",
                format!("{go}export {{ GO as OTHER }};\n"),
                vec!["OTHER"],
            ),
            (
                "export { a as default }",
                format!("{go}export {{ GO as default }};\n"),
                vec!["default"],
            ),
            (
                "export { a as 'b' }",
                format!("{go}export {{ GO as \"OTHER\" }};\n"),
                vec!["OTHER"],
            ),
            ("export =", format!("{go}export = GO;\n"), vec![]),
            (
                "another variable",
                format!("{go}export const OTHER = GO;\n"),
                vec!["OTHER"],
            ),
            (
                "export default { a }",
                format!("{go}export default {{ GO }};\n"),
                vec!["default", "GO"],
            ),
            (
                "export default { b: a }",
                format!("{go}export default {{ OTHER: GO }};\n"),
                vec!["default", "OTHER"],
            ),
            (
                "export default (a)",
                format!("{go}export default (GO as () => number);\n"),
                vec!["default"],
            ),
            (
                "namespace",
                format!("export namespace SPACE {{ export {go}}}\n"),
                vec!["SPACE", "GO"],
            ),
            (
                "import alias",
                format!("namespace SPACE {{ export {go}}}\nexport import OTHER = SPACE.GO;\n"),
                vec!["OTHER"],
            ),
        ];
        ways.map(|(name, text, given)| ((name.into(), text), given))
            .into()
    }

    /// The file between. `from` is the path of the defining file.
    pub fn through(given: &Given, from: &str) -> Vec<(Text, Given)> {
        let mut ways: Vec<(&str, String, Given)> = vec![];
        let Some((first, rest)) = given.split_first() else {
            return [
                (
                    "import = export =",
                    format!("import d = require(\"{from}\");\nexport = d;\n"),
                    vec![],
                ),
                (
                    "import = export const",
                    format!("import d = require(\"{from}\");\nexport const VIA = d;\n"),
                    vec!["VIA"],
                ),
                (
                    "export import =",
                    format!("export import VIA = require(\"{from}\");\n"),
                    vec!["VIA"],
                ),
                (
                    "export { default as b }",
                    format!("export {{ default as VIA }} from \"{from}\";\n"),
                    vec!["VIA"],
                ),
                (
                    "import default, export",
                    format!("import d from \"{from}\";\nexport {{ d as VIA }};\n"),
                    vec!["VIA"],
                ),
            ]
            .map(|(name, text, given)| ((name.into(), text), given))
            .into();
        };
        let and = |first: &'static str| [&[first], rest].concat();
        let in_star = member("all", given);
        let star = format!("import * as all from \"{from}\";\n");
        let own = format!("import {{ {first} as d }} from \"{from}\";\n");
        if *first != "default" {
            ways.push((
                "export *",
                format!("export * from \"{from}\";\n"),
                given.clone(),
            ));
            ways.push((
                "export { a }",
                format!("export {{ {first} }} from \"{from}\";\n"),
                given.clone(),
            ));
        } else {
            ways.push((
                "export { default }",
                format!("export {{ default }} from \"{from}\";\n"),
                given.clone(),
            ));
            ways.push((
                "import a, export default a",
                format!("import d from \"{from}\";\nexport default d;\n"),
                given.clone(),
            ));
        }
        ways.extend([
            (
                "export { a as b }",
                format!("export {{ {first} as VIA }} from \"{from}\";\n"),
                and("VIA"),
            ),
            (
                "export { a as default }",
                format!("export {{ {first} as default }} from \"{from}\";\n"),
                and("default"),
            ),
            (
                "export { 'a' as b }",
                format!("export {{ \"{first}\" as VIA }} from \"{from}\";\n"),
                and("VIA"),
            ),
            (
                "export * as ns",
                format!("export * as ALL from \"{from}\";\n"),
                [&["ALL"], &given[..]].concat(),
            ),
            (
                "import, export { b }",
                format!("{own}export {{ d as VIA }};\n"),
                and("VIA"),
            ),
            (
                "import, export default",
                format!("{own}export default d;\n"),
                and("default"),
            ),
            (
                "import, export const",
                format!("{own}export const VIA = d;\n"),
                and("VIA"),
            ),
            (
                "import, export const, a member",
                format!("{star}export const VIA = {in_star};\n"),
                vec!["VIA"],
            ),
            (
                "import * export default a.b",
                format!("{star}export default {in_star};\n"),
                vec!["default"],
            ),
            (
                "import * export { all }",
                format!("{star}export {{ all as ALL }};\n"),
                [&["ALL"], &given[..]].concat(),
            ),
            (
                "import * export default all",
                format!("{star}export default all;\n"),
                [&["default"], &given[..]].concat(),
            ),
            (
                "export default { b: a }",
                format!("{own}export default {{ VIA: d }};\n"),
                [&["default", "VIA"], rest].concat(),
            ),
            (
                "destructuring",
                format!("{star}export const {{ {first}: VIA }} = all;\n"),
                and("VIA"),
            ),
        ]);
        // It gives the whole module to a function of the calling file.
        let take = "import { TAKE } from \"../app/third\";\n";
        ways.extend([
            ("f(m)", format!("{take}{star}TAKE(all);\n"), vec!["TAKEN"]),
            (
                "f(require())",
                format!("{take}TAKE(require(\"{from}\"));\n"),
                vec!["TAKEN"],
            ),
        ]);
        if !given.contains(&"default") {
            ways.push((
                "export import",
                format!("{star}export import VIA = {in_star};\n"),
                vec!["VIA"],
            ));
        }
        ways.into_iter()
            .map(|(name, text, given)| ((name.into(), text), given))
            .collect()
    }

    /// The file that calls it. The call stands alone on the last line.
    pub fn enter(given: &Given, from: &str) -> Vec<Text> {
        if given == &["TAKEN"] {
            let take = "export const TAKE = (o: any) =>\n(Object.values(o)[0] as any)()\n";
            return vec![("f(m) from there".into(), take.into())];
        }
        let mut ways: Vec<(String, String)> = vec![];
        let mut add = |name: &str, text: String| ways.push((name.into(), text + "\n"));
        let modules = [
            ("import *", format!("import * as m from \"{from}\";\n")),
            (
                "import = require",
                format!("import m = require(\"{from}\");\n"),
            ),
            ("require()", format!("const m = require(\"{from}\");\n")),
            (
                "await import()",
                format!("const m = await import(\"{from}\");\n"),
            ),
        ];
        let Some((first, rest)) = given.split_first() else {
            for (name, m) in &modules {
                add(name, format!("{m}m()"));
            }
            add("import default", format!("import d from \"{from}\";\nd()"));
            add(
                "await import().default",
                format!("const m = await import(\"{from}\");\nm.default()"),
            );
            return ways;
        };
        for (name, text) in loaded(given, from) {
            ways.push((name, text));
        }
        let mut add = |name: &str, text: String| ways.push((name.into(), text + "\n"));
        let (whole, tail) = (member("m", given), member("MINE", rest));
        if *first == "default" {
            add(
                "import default",
                format!("import MINE from \"{from}\";\n{tail}()"),
            );
        } else {
            let direct = member(first, rest);
            add(
                "import { a }",
                format!("import {{ {first} }} from \"{from}\";\n{direct}()"),
            );
            for (name, m) in &modules {
                add(
                    &format!("{name}, {{ a }}"),
                    format!("{m}const {{ {first} }} = m;\n{direct}()"),
                );
            }
            add(
                "import().then({ a })",
                format!("import(\"{from}\").then(({{ {first} }}) =>\n{direct}())"),
            );
        }
        add(
            "import { a as b }",
            format!("import {{ {first} as MINE }} from \"{from}\";\n{tail}()"),
        );
        add(
            "import { 'a' as b }",
            format!("import {{ \"{first}\" as MINE }} from \"{from}\";\n{tail}()"),
        );
        add(
            "import().then(m)",
            format!("import(\"{from}\").then((m) =>\n{whole}())"),
        );
        add(
            "import().then({ a: b })",
            format!("import(\"{from}\").then(({{ {first}: MINE }}) =>\n{tail}())"),
        );
        for (name, m) in &modules {
            let last = given.last().unwrap();
            let before = member("m", &given[..given.len() - 1]);
            add(&format!("{name}, m.a"), format!("{m}{whole}()"));
            add(
                &format!("{name}, m['a']"),
                format!("{m}{before}[\"{last}\"]()"),
            );
            add(
                &format!("{name}, {{ a: b }}"),
                format!("{m}const {{ {first}: MINE }} = m;\n{tail}()"),
            );
            add(
                &format!("{name}, {{ 'a': b }}"),
                format!("{m}const {{ \"{first}\": MINE }} = m;\n{tail}()"),
            );
            add(
                &format!("{name}, b = m.a"),
                format!("{m}const MINE = {whole};\nMINE()"),
            );
            // These write no name of what they call.
            let values = format!("Object.values({before})");
            add(
                &format!("{name}, each"),
                format!("{m}for (const f of {values})\nf()"),
            );
            let first = "const first = (o: any) => Object.values(o)[0] as any;\n";
            add(
                &format!("{name}, f(m)"),
                format!("{m}{first}first({before})()"),
            );
            if !rest.is_empty() {
                let inner = member("MINE", &rest[..rest.len() - 1]);
                let taken = format!("const {{ {} }} = m;\n", format_args!("{}: MINE", given[0]));
                let text = format!("{m}{first}{taken}first({inner})()");
                add(&format!("{name}, {{ a: b }}, f(b)"), text);
                let inner = member("MINE", &rest[..rest.len() - 1]);
                let taken = format!("let MINE: any;\n({{ {}: MINE }} = m);\n", given[0]);
                add(
                    &format!("{name}, ({{ a: b }} = m), f(b)"),
                    format!("{m}{first}{taken}first({inner})()"),
                );
                let nested = rest[..rest.len() - 1].iter().rev();
                let nested = nested.fold("{ ...MINE }".to_owned(), |inner, name| {
                    format!("{{ {name}: {inner} }}")
                });
                add(
                    &format!("{name}, {{ a: {{ ...b }} }}"),
                    format!(
                        "{m}{first}const {{ {}: {nested} }} = m;\nfirst(MINE)()",
                        given[0]
                    ),
                );
                let own = format!("m[\"{}\"]", given[0]);
                let inner = member(&own, &rest[..rest.len() - 1]);
                add(
                    &format!("{name}, f(m['a'])"),
                    format!("{m}{first}first({inner})()"),
                );
            }
            let copy = format!("{m}{first}const all = {{ ...{before} }};\nfirst(all)()");
            add(&format!("{name}, {{ ...m }}"), copy);
            add(
                &format!("{name}, b = m"),
                format!("{m}const all = m;\n{}()", member("all", given)),
            );
        }
        ways
    }
}

mod python {
    use super::*;

    /// A file beside a script has no package.
    fn path_of(package: &str, module: &str) -> String {
        match package {
            "" => module.into(),
            _ => format!("{package}.{module}"),
        }
    }

    /// Two imports of which one runs, each of them once as the first.
    fn either(first: &str, second: &str) -> [(&'static str, String); 2] {
        let text = |a: &str, b: &str| format!("try:\n    {a}\nexcept ImportError:\n    {b}\n");
        [
            ("try", text(first, second)),
            ("except", text(second, first)),
        ]
    }

    /// What loads a module, as a statement before it and an expression with `PATH` for the path.
    const LOADERS: [(&str, &str, &str); 14] = [
        (
            "import_module",
            "from importlib import import_module\n",
            "import_module(PATH)",
        ),
        (
            "import_module renamed",
            "from importlib import import_module as load\n",
            "load(PATH)",
        ),
        (
            "importlib renamed",
            "import importlib as lib\n",
            "lib.import_module(PATH)",
        ),
        (
            "import_module in a name",
            "import importlib\nload = importlib.import_module\n",
            "load(PATH)",
        ),
        ("__import__", "", "__import__(PATH, fromlist=[\"x\"])"),
        (
            "__import__ in a name",
            "load = __import__\n",
            "load(PATH, fromlist=[\"x\"])",
        ),
        (
            "__import__ renamed",
            "from builtins import __import__ as load\n",
            "load(PATH, fromlist=[\"x\"])",
        ),
        ("sys.modules", "import sys\n", "sys.modules[PATH]"),
        ("sys.modules.get", "import sys\n", "sys.modules.get(PATH)"),
        (
            "sys renamed",
            "import sys as system\n",
            "system.modules[PATH]",
        ),
        ("modules", "from sys import modules\n", "modules[PATH]"),
        (
            "modules renamed",
            "from sys import modules as table\n",
            "table[PATH]",
        ),
        (
            "modules renamed, get",
            "from sys import modules as table\n",
            "table.get(PATH)",
        ),
        (
            "modules in a name",
            "import sys\ntable = sys.modules\n",
            "table[PATH]",
        ),
    ];

    /// The function is called in a module that one of them loads, by its name and as one of all.
    fn loaded(given: &Given, from: &str) -> Vec<Text> {
        let before = &given[..given.len() - 1];
        let mut ways = vec![];
        for (name, first, load) in LOADERS {
            let paths = [
                ("written", format!("\"{from}\"")),
                ("escaped", format!("\"{}\"", escaped(from))),
                ("computed", "input()".into()),
            ];
            for (kind, path) in paths {
                let load = load.replace("PATH", &path);
                let called = member(&load, given);
                ways.push((format!("{name}, {kind}, m.a"), format!("{first}{called}()")));
                let named = format!("{first}m = {load}\n{}()", member("m", given));
                ways.push((format!("{name}, {kind}, b = m, b.a"), named));
                let all = member(&load, before);
                let each = format!("{first}for f in vars({all}).values():\n    f()");
                ways.push((format!("{name}, {kind}, each"), each));
            }
        }
        ways
    }

    /// The second module that such an import can mean. It has functions with the same names.
    pub const TWIN: &str = "twin";

    pub fn twin(given: &Given) -> String {
        format!("def {}():\n    return 2\n", given[0])
    }

    pub fn out() -> Vec<(Text, Given)> {
        let go = "def GO():\n    return 1\n";
        let class = "class SPACE:\n    @staticmethod\n    def GO():\n        return 1\n";
        let ways: [(&str, String, Given); 7] = [
            ("def", go.into(), vec!["GO"]),
            ("__all__", format!("__all__ = [\"GO\"]\n{go}"), vec!["GO"]),
            ("another name", format!("{go}OTHER = GO\n"), vec!["OTHER"]),
            (
                "another name in __all__",
                format!("__all__ = [\"OTHER\"]\n{go}OTHER = GO\n"),
                vec!["OTHER"],
            ),
            (
                "globals()",
                format!("{go}globals()[\"OTHER\"] = GO\n"),
                vec!["OTHER"],
            ),
            (
                "read from globals()",
                format!("{go}OTHER = globals()[input()]\n"),
                vec!["OTHER"],
            ),
            ("in a class", class.into(), vec!["SPACE", "GO"]),
        ];
        ways.map(|(name, text, given)| ((name.into(), text), given))
            .into()
    }

    /// `from` is the package and the module.
    pub fn through(given: &Given, (package, module): (&str, &str)) -> Vec<(Text, Given)> {
        let (first, rest) = given.split_first().unwrap();
        let and = |first: &'static str| [&[first], rest].concat();
        let from = path_of(package, module);
        let whole = member("d", given);
        let in_all = [&["ALL"], &given[..]].concat();
        let mut ways: Vec<(&str, String, Given)> = vec![
            (
                "from m import a",
                format!("from {from} import {first}\n"),
                given.clone(),
            ),
            (
                "from m import a as b",
                format!("from {from} import {first} as VIA\n"),
                and("VIA"),
            ),
            (
                "from m import *",
                format!("from {from} import *\n"),
                given.clone(),
            ),
            (
                "import m as ns",
                format!("import {from} as ALL\n"),
                in_all.clone(),
            ),
            (
                "from p import m as ns",
                format!("from {package} import {module} as ALL\n"),
                in_all,
            ),
            (
                "b = m.a",
                format!("import {from} as d\nVIA = {whole}\n"),
                vec!["VIA"],
            ),
            (
                "import, b = a",
                format!("from {from} import {first} as d\nVIA = d\n"),
                and("VIA"),
            ),
            (
                "b = getattr(m, 'a')",
                format!("import {from} as d\nVIA = getattr(d, \"{first}\")\n"),
                and("VIA"),
            ),
        ];
        // It gives the whole module to a function of the calling file.
        let third = path_of(package, "third");
        let take = format!("from {third} import TAKE\nimport {from} as d\nTAKE(d)\n");
        ways.push(("f(m)", take, vec!["TAKEN"]));
        let ways = ways
            .into_iter()
            .filter(|(name, ..)| !(package.is_empty() && *name == "from p import m as ns"))
            .map(|(name, text, given)| ((name.into(), text), given));
        let mut ways: Vec<(Text, Given)> = ways.collect();
        let twin = path_of(package, TWIN);
        let symbols = either(
            &format!("from {from} import {first} as VIA"),
            &format!("from {twin} import {first} as VIA"),
        );
        let modules = either(
            &format!("import {from} as ALL"),
            &format!("import {twin} as ALL"),
        );
        let in_all = [&["ALL"], &given[..]].concat();
        for ((place, symbol), (_, module)) in symbols.into_iter().zip(modules) {
            ways.push(((format!("a in {place}"), symbol), and("VIA")));
            ways.push(((format!("m in {place}"), module.clone()), in_all.clone()));
            let take = format!("from {third} import TAKE\n{module}TAKE(ALL)\n");
            ways.push(((format!("m in {place}, f(m)"), take), vec!["TAKEN"]));
        }
        ways
    }

    pub fn enter(given: &Given, (package, module): (&str, &str)) -> Vec<Text> {
        if given == &["TAKEN"] {
            let take = "def TAKE(o):\n    for f in vars(o).values():\n        f()\n";
            return vec![("f(m) from there".into(), take.into())];
        }
        let (first, rest) = given.split_first().unwrap();
        let (direct, tail) = (member(first, rest), member("MINE", rest));
        let whole = member("m", given);
        let from = path_of(package, module);
        let long = member(&from, given);
        let before = member("m", &given[..given.len() - 1]);
        let last = given.last().unwrap();
        let m = format!("import {from} as m\n");
        let twin = path_of(package, TWIN);
        let plain = either(
            &format!("from {from} import {first}"),
            &format!("from {twin} import {first}"),
        );
        let renamed = either(
            &format!("from {from} import {first} as MINE"),
            &format!("from {twin} import {first} as MINE"),
        );
        let modules = either(
            &format!("import {from} as m"),
            &format!("import {twin} as m"),
        );
        let same = "same = lambda o: o\n";
        let mut either: Vec<Text> = vec![];
        for ((place, text), (renamed, module)) in
            plain.into_iter().zip(renamed.into_iter().zip(modules))
        {
            let (renamed, module) = (renamed.1, module.1);
            let each = format!("for f in vars({before}).values():\n    f()");
            either.extend([
                (format!("a in {place}"), format!("{text}{direct}()")),
                (
                    format!("a in {place}, f(a)"),
                    format!("{text}{same}same({direct})()"),
                ),
                (format!("a as b in {place}"), format!("{renamed}{tail}()")),
                (
                    format!("a as b in {place}, f(b)"),
                    format!("{renamed}{same}same({tail})()"),
                ),
                (format!("m in {place}"), format!("{module}{whole}()")),
                (format!("m in {place}, each"), format!("{module}{each}")),
            ]);
        }
        [
            ("import p.m", format!("import {from}\n{long}()")),
            ("import p.m as m", format!("{m}{whole}()")),
            (
                "from .m import a",
                format!("from .{module} import {first}\n{direct}()"),
            ),
            (
                "from p import m",
                format!("from {package} import {module} as m\n{whole}()"),
            ),
            (
                "from m import a",
                format!("from {from} import {first}\n{direct}()"),
            ),
            (
                "from m import a as b",
                format!("from {from} import {first} as MINE\n{tail}()"),
            ),
            (
                "from m import *",
                format!("from {from} import *\n{direct}()"),
            ),
            ("b = m.a", format!("{m}MINE = {whole}\nMINE()")),
            ("b = m", format!("{m}all = m\n{}()", member("all", given))),
            (
                "getattr(m, 'a')",
                format!("{m}getattr({before}, \"{last}\")()"),
            ),
            (
                "m.__dict__['a']",
                format!("{m}{before}.__dict__[\"{last}\"]()"),
            ),
            // These write no name of what they call.
            (
                "each",
                format!("{m}for f in vars({before}).values():\n    f()"),
            ),
            (
                "f(m)",
                format!("{m}first = lambda o: list(vars(o).values())[0]\nfirst({before})()"),
            ),
            ("vars(m)['a']", format!("{m}vars({before})[\"{last}\"]()")),
            (
                "import_module()",
                format!("import importlib\nm = importlib.import_module(\"{from}\")\n{whole}()"),
            ),
            (
                "__import__()",
                format!("m = __import__(\"{from}\", fromlist=[\"x\"])\n{whole}()"),
            ),
            (
                "globals()[..]",
                format!(
                    "from {from} import {first}\nf = globals()[input()]\n{}()",
                    member("f", rest)
                ),
            ),
            (
                "m.__dict__[..]",
                format!("{m}f = {before}.__dict__[input()]\nf()"),
            ),
            ("vars(m)[..]", format!("{m}f = vars({before})[input()]\nf()")),
            (
                "getattr(m, ..)",
                format!("{m}f = getattr({before}, input())\nf()"),
            ),
            (
                "f_globals[..]",
                format!("import sys\nfrom {from} import {first}\nf = sys._getframe().f_globals[input()]\n{}()", member("f", rest)),
            ),
            // It finds the names of the module that defines the function `m.main`.
            (
                "__globals__[..]",
                format!("{m}f = m.main.__globals__[input()]\n{}()", member("f", rest)),
            ),
            (
                "__globals__[..] at once",
                format!("{m}{}()", member("m.main.__globals__[input()]", rest)),
            ),
            (
                "globals()[..] at once",
                format!(
                    "from {from} import {first}\n{}()",
                    member("globals()[input()]", rest)
                ),
            ),
            (
                "vars()[..]",
                format!(
                    "from {from} import {first}\nf = vars()[input()]\n{}()",
                    member("f", rest)
                ),
            ),
            (
                "import in a function",
                format!(
                    "def run():\n    from {from} import {first} as MINE\n    return {tail}\nrun()()"
                ),
            ),
        ]
        .into_iter()
        // Only a file in the same package has a relative path here.
        .filter(|(name, _)| match *name {
            "from p import m" => !package.is_empty(),
            "from .m import a" => package == "app",
            _ => true,
        })
        .map(|(name, text)| (name.into(), text))
        .chain(either)
        .chain(loaded(given, &from))
        .map(|(name, text)| (name, text + "\n"))
        .collect()
    }
}

/// Where the file between lies.
#[derive(Clone, Copy, PartialEq)]
enum Between {
    /// In the folder that the question is about, like the other two.
    Inside,
    Outside,
    /// Outside, in a language that no parser here reads.
    Unread,
    /// Inside, and the calling file finds it in another way: with a path of `tsconfig.json`, or in
    /// Python as a file beside the script that runs.
    Mapped,
    /// The same without a sign of it: no path in a `tsconfig.json`, and a script inside a package.
    /// The resolver takes both for packages from elsewhere.
    Unknown,
    /// Outside, and it names the defining file in a way that the resolver does not know.
    OutsideUnknown,
}

struct Case {
    name: String,
    files: Vec<(String, String)>,
    /// The name of the calling file.
    user: String,
}

fn cases() -> Vec<Case> {
    use Between::{Inside, Mapped, Outside, OutsideUnknown, Unknown, Unread};
    let mut cases = vec![];
    for between in [Inside, Outside, Unread, Mapped, Unknown, OutsideUnknown] {
        let place = match between {
            Inside => "the file between inside",
            Outside => "the file between outside",
            Unread => "the file between unread",
            Mapped => "a path that is mapped",
            Unknown => "a path that nobody maps",
            OutsideUnknown => "outside, by a path that nobody maps",
        };
        let folder = if matches!(between, Inside | Mapped | Unknown) {
            "app"
        } else {
            "lib"
        };
        let from = |file: &str| match between {
            Mapped | Unknown => format!("@/{file}"),
            _ => format!("../{folder}/{file}"),
        };
        let first = match between {
            Unknown | OutsideUnknown => "@/first",
            _ => "../app/first",
        };
        for ((out, own), given) in typescript::out() {
            let mut ways = vec![];
            if matches!(between, Inside | Mapped | Unknown) {
                let own_file = match between {
                    Mapped | Unknown => "@/first".to_owned(),
                    _ => "./first".into(),
                };
                ways.push((None, given.clone(), own_file));
            }
            let through = typescript::through(&given, first);
            ways.extend(
                through
                    .into_iter()
                    .map(|(text, given)| (Some(text), given, from("second"))),
            );
            for (through, given, from) in ways {
                let extension = if between == Unread { "js" } else { "ts" };
                if let (Unread, Some((_, text))) = (between, &through)
                    && ["= require", "export =", "export import"]
                        .iter()
                        .any(|form| text.contains(form))
                {
                    continue;
                }
                for (enter, user) in typescript::enter(&given, &from) {
                    let mut files = vec![
                        ("app/first.ts".into(), own.clone()),
                        ("app/third.ts".into(), user),
                    ];
                    if between == Mapped {
                        let paths =
                            "{\"compilerOptions\": {\"paths\": {\"@/*\": [\"./app/*\"]}}}\n";
                        files.push(("tsconfig.json".into(), paths.into()));
                    }
                    let mut name = format!("{place}: {out} | ");
                    if let Some((way, text)) = &through {
                        name += way;
                        files.push((format!("{folder}/second.{extension}"), text.clone()));
                    }
                    let name = name + " | " + &enter;
                    cases.push(Case {
                        name,
                        files,
                        user: "app/third.ts".into(),
                    });
                }
            }
        }
        for ((out, own), given) in python::out() {
            let defined = given.clone();
            // The names of the packages are the case's own, so that no other case has them.
            let mut ways = vec![];
            let own_package = if matches!(between, Mapped | Unknown) {
                ""
            } else {
                "app"
            };
            let module = |module| {
                (
                    if matches!(between, Mapped | Unknown) {
                        ""
                    } else {
                        folder
                    },
                    module,
                )
            };
            if matches!(between, Inside | Mapped | Unknown) {
                ways.push((None, given.clone(), (own_package, "first")));
            }
            // `first` is not above the outermost package of `lib`, nor at a usual root.
            let first = if between == OutsideUnknown {
                ""
            } else {
                own_package
            };
            let through = python::through(&given, (first, "first"));
            ways.extend(
                through
                    .into_iter()
                    .map(|(text, given)| (Some(text), given, module("second"))),
            );
            for (through, given, from) in ways {
                let extension = if between == Unread { "pyx" } else { "py" };
                for (enter, user) in python::enter(&given, from) {
                    let mut files = vec![
                        ("app/first.py".into(), own.clone()),
                        ("app/third.py".into(), user),
                        ("app/__init__.py".into(), String::new()),
                        ("lib/__init__.py".into(), String::new()),
                    ];
                    // A folder with scripts is no package.
                    files.retain(|(path, _)| between != Mapped || path != "app/__init__.py");
                    // The twin of the module that the file imports lies beside it.
                    if files[1].1.contains(python::TWIN) {
                        let beside = if through.is_some() { folder } else { "app" };
                        files.push((format!("{beside}/twin.py"), python::twin(&given)));
                    }
                    let mut name = format!("{place}: python {out} | ");
                    if let Some((way, text)) = &through {
                        name += way;
                        files.push((format!("{folder}/second.{extension}"), text.clone()));
                        let own = ("app/twin.py".to_owned(), python::twin(&defined));
                        if text.contains(python::TWIN) && !files.iter().any(|f| f.0 == own.0) {
                            files.push(own);
                        }
                    }
                    let name = name + " | " + &enter;
                    cases.push(Case {
                        name,
                        files,
                        user: "app/third.py".into(),
                    });
                }
            }
        }
    }
    cases
}

/// What the cases of one index say: how many answers are complete, and which of them lack the call.
fn ask_all(cases: &[(usize, Case)]) -> (usize, Vec<String>) {
    let mut project = Project::empty("ways");
    let own = |n: usize, text: &str| {
        ["GO", "OTHER", "VIA", "MINE", "SPACE", "ALL", "TAKE"]
            .iter()
            .fold(text.to_owned(), |text, word| {
                text.replace(word, &format!("{}{n}", word.to_lowercase()))
            })
    };
    for (n, case) in cases {
        for (path, text) in &case.files {
            project.write(&format!("case{n}/{path}"), own(*n, text));
        }
    }
    let worktree = |grant| Worktree {
        root: project.engine.worktree.root.clone(),
        grant,
        outer_ignore_rules: String::new(),
    };
    let updater = Updater {
        worktree: worktree(Scope::whole()),
        index: project.engine.index.clone(),
    };
    updater.update(Allowed::default()).unwrap();
    let configuration = updater.configuration();
    let (mut complete, mut wrong) = (0, vec![]);
    for (n, case) in cases {
        project.engine.worktree.grant = Scope::paths(&[format!("case{n}")]).unwrap();
        project.engine.configuration = configuration.clone();
        // The file that calls it can have a variable of the same name.
        let own = format!("case{n}/{}", case.files[0].0);
        let question = in_file(&format!("go{n}"), &own);
        let question = with(question, "scope", json!([format!("case{n}/app")]));
        let result = project.ask(question);
        assert_eq!(subjects(&result).len(), 1, "{}", case.name);
        if result.status != Status::Complete {
            continue;
        }
        complete += 1;
        let (_, text) = case
            .files
            .iter()
            .find(|(path, _)| *path == case.user)
            .unwrap();
        let call = format!(" case{n}/{}:{}:", case.user, text.lines().count());
        if !sites(&result).iter().any(|site| site.contains(&call)) {
            wrong.push(case.name.clone());
        }
    }
    (complete, wrong)
}

/// Those that have a pair of ways that none before them has.
fn pairs(cases: Vec<Case>) -> Vec<Case> {
    let mut seen = BTreeSet::new();
    let mut has_new_pair = |case: &Case| {
        // The place and the way out, the way through and the way in.
        let ways: Vec<&str> = case.name.split(" | ").collect();
        let place = ways[0].split(": ").next().unwrap();
        let mut is_new = false;
        for (a, b) in [(0, 1), (1, 2), (0, 2)] {
            let is_python = case.user.ends_with(".py");
            let pair = (place, is_python, a, b, ways[a], ways[b]);
            is_new |= seen.insert(format!("{pair:?}"));
        }
        is_new
    };
    cases
        .into_iter()
        .filter(|case| has_new_pair(case))
        .collect()
}

fn check(cases: Vec<Case>) {
    let all = cases.len();
    let cases: Vec<_> = cases.into_iter().enumerate().collect();
    let found = Mutex::new((0, vec![]));
    let parts = Mutex::new(cases.into_iter());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let part: Vec<_> = parts.lock().unwrap().by_ref().take(60).collect();
                    if part.is_empty() {
                        break;
                    }
                    let (complete, wrong) = ask_all(&part);
                    let mut found = found.lock().unwrap();
                    found.0 += complete;
                    found.1.extend(wrong);
                }
            });
        }
    });
    let (complete, mut wrong) = found.into_inner().unwrap();
    wrong.sort();
    eprintln!(
        "{all} cases, {complete} complete, {} of them wrong",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{:#?}", wrong);
}

#[test]
fn exp_cov_003_no_way_out_and_in_hides_a_call() {
    check(pairs(cases()));
}

#[test]
#[ignore = "takes minutes in a debug build"]
fn exp_cov_003_no_combination_of_every_way_hides_a_call() {
    check(cases());
}
