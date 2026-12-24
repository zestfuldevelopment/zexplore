//! EXP-COV-003: a function leaves its file under some name, may go through a file between, and is
//! called once in a third file. The answer has to contain that call, or not be `complete`.
//!
//! A case has one entry from each of five columns:
//!
//! 1. how the defining file offers the function,
//! 2. how the file between gets its module or one of its names,
//! 3. how the file between hands that on,
//! 4. how the calling file gets it,
//! 5. how the calling file calls the function with what it got.
//!
//! No entry knows the others. It says only what it gets and what it gives, so each is crossed with
//! each. What a language does not allow has a [`Rule`], and the tests print how many pairs each
//! rule leaves out. The expected answer is the last line of the calling file.
//!
//! There are far too many cases to run all. The test that always runs takes every pair of entries
//! from two columns, each in one of the six places that the file between can have. The other one
//! takes every pair in all six places and every three in one of them. It is for a change to the
//! rules of a complete answer:
//! `cargo test --release -p zexplore --lib -- --ignored --nocapture every_way`
//! `ZEXPLORE_START` is a number from 0 to 5, 0 if it is not set. It moves each three to the next
//! place, so the six runs together have every three in all places.
//! Only the other one crosses columns 2 and 4: two files that each load a module meet only through
//! what the first of them offers.
//!
//! Every case has a folder and names of its own, and the caller may read only that folder.
use super::*;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Mutex;
use zexplore_index::update::{Allowed, Updater};

/// How a module gives the function: the names after the module, as `["ns", "GO"]` for `m.ns.GO`.
/// Empty if the module itself is the function.
type Given = Vec<&'static str>;

/// The name of the way and the text.
type Text = (String, String);

/// Why two entries make no case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    /// The question's folder has no file between, or a case without one is the same elsewhere.
    NoFileBetween,
    /// The entry reads a member or a member of a member, and what it has is the function.
    NothingToRead,
    /// `default` is no name that a file can have.
    DefaultIsNoName,
    /// Only a default export or the module itself has it.
    NoDefault,
    /// The form takes a name, and the file has an expression.
    NeedsName,
    /// The form takes an imported module.
    NeedsModule,
    /// An export stands at the top of the file, and not in a function.
    NotAtTop,
    /// A `.js` file has none of the forms that only TypeScript has.
    OnlyTypeScript,
    /// The entry differs from another one only in how it writes a dot, and it writes none.
    WritesNoDot,
    /// The path is relative, so the resolver finds it, or there is no package for it.
    NoPackage,
    /// The calling file is a function that gets the module, so it imports nothing.
    GetsArgument,
}

/// What a file gets from another one.
#[derive(Clone)]
struct Got {
    /// The statements before it.
    text: String,
    /// The expression for it.
    it: String,
    /// The names after it.
    given: Given,
    /// The names under which a Python module offers it, if it has one.
    own: Given,
    /// What ends the statement that the file is in.
    end: &'static str,
    is_module: bool,
}

type Entry = (String, Result<Got, Rule>);

/// What the file between gives to the calling file.
#[derive(Clone)]
enum Handed {
    Module(Given),
    /// It calls a function of that file with it.
    Argument(Given),
}

fn member(of: &str, given: &[&str]) -> String {
    given
        .iter()
        .fold(of.to_owned(), |all, name| format!("{all}.{name}"))
}

/// A name in which an escape stands for the first letter. The mark becomes that escape once the name
/// is final.
fn respelled(name: &str) -> String {
    format!("{MARK}{name}")
}

const MARK: char = '§';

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

    /// What a file gets from the module at `from`. The names are for the module and for a member.
    pub fn entries(given: &Given, from: &str, [all, one]: [&'static str; 2]) -> Vec<Entry> {
        let first = given.first().copied();
        let rest: Given = given.iter().skip(1).copied().collect();
        let got = |text: String, it: &str, given: &Given, end| Got {
            text,
            it: it.into(),
            given: given.clone(),
            own: vec![],
            end,
            is_module: false,
        };
        let whole = |text: String| Ok(got(text, all, given, ""));
        let default = match first {
            None | Some("default") => Ok(()),
            _ => Err(Rule::NoDefault),
        };
        let named = first.ok_or(Rule::NothingToRead);
        let plain = named.and_then(|name| match name {
            "default" => Err(Rule::DefaultIsNoName),
            name => Ok(name),
        });
        let star = |text: String| {
            let got = got(text, all, given, "");
            Ok(Got {
                is_module: true,
                ..got
            })
        };
        let mut entries: Vec<(&str, Result<Got, Rule>)> = vec![
            (
                "import * as m",
                star(format!("import * as {all} from \"{from}\";\n")),
            ),
            (
                "import * as m from // comment",
                star(format!("import * as {all} from // mapped\n  \"{from}\";\n")),
            ),
            (
                "import * as m from /* comment */",
                star(format!(
                    "import * as {all} from /* mapped */ \"{from}\";\r\n"
                )),
            ),
            (
                "import m = require",
                star(format!("import {all} = require(\"{from}\");\n")),
            ),
            (
                "import m",
                default.map(|()| got(format!("import {one} from \"{from}\";\n"), one, &rest, "")),
            ),
            (
                "import().default",
                default.map(|()| {
                    let text = format!("const {one} = (await import(\"{from}\")).default;\n");
                    got(text, one, &rest, "")
                }),
            ),
            (
                "import { a }",
                plain.map(|a| got(format!("import {{ {a} }} from \"{from}\";\n"), a, &rest, "")),
            ),
            (
                "import { a as b }",
                named.map(|a| {
                    let text = format!("import {{ {a} as {one} }} from \"{from}\";\n");
                    got(text, one, &rest, "")
                }),
            ),
            (
                "import { 'a' as b }",
                named.map(|a| {
                    let text = format!("import {{ \"{a}\" as {one} }} from \"{from}\";\n");
                    got(text, one, &rest, "")
                }),
            ),
            (
                "import { a as b }, a with an escape",
                named.map(|a| {
                    let a = respelled(a);
                    let text = format!("import {{ {a} as {one} }} from \"{from}\";\n");
                    got(text, one, &rest, "")
                }),
            ),
            (
                "import { 'a' as b }, a with an escape",
                named.map(|a| {
                    let a = respelled(a);
                    let text = format!("import {{ \"{a}\" as {one} }} from \"{from}\";\n");
                    got(text, one, &rest, "")
                }),
            ),
            (
                "import().then(m)",
                Ok(got(
                    format!("import(\"{from}\").then(({all}) => {{\n"),
                    all,
                    given,
                    " });",
                )),
            ),
            (
                "import().then({ a })",
                plain.map(|a| {
                    let text = format!("import(\"{from}\").then(({{ {a} }}) => {{\n");
                    got(text, a, &rest, " });")
                }),
            ),
            (
                "import().then({ a: b })",
                named.map(|a| {
                    let text = format!("import(\"{from}\").then(({{ {a}: {one} }}) => {{\n");
                    got(text, one, &rest, " });")
                }),
            ),
        ];
        let mut ways: Vec<Entry> = entries.drain(..).map(|(n, e)| (n.into(), e)).collect();
        for (name, before, load) in LOADERS {
            for (kind, path) in [
                ("written", format!("\"{from}\"")),
                ("after // comment", format!("// chunk\n  \"{from}\"\n")),
                ("escaped", format!("\"{}\"", escaped(from))),
                ("computed", "process.argv[2]!".into()),
            ] {
                let text = format!("{before}const {all} = {load}{path});\n");
                ways.push((format!("{name}, {kind}"), whole(text)));
            }
            let it = format!("({load}\"{from}\"))");
            ways.push((
                format!("{name}, no name"),
                Ok(got(before.into(), &it, given, "")),
            ));
        }
        ways
    }

    /// How the file between hands on what it got. The first ones are one statement with the way in.
    pub fn hands(defined: &Given, from: &str, got: Option<&Got>) -> Vec<(String, Hand)> {
        let first = defined.first().copied();
        let named = first.ok_or(Rule::NothingToRead);
        let and = |name: &'static str, rest: &[&'static str]| [&[name], rest].concat();
        let rest: Given = defined.iter().skip(1).copied().collect();
        let direct = |text: String, given: Given| Ok((text, Handed::Module(given)));
        let plain = match first {
            None => Err(Rule::NothingToRead),
            Some("default") => Err(Rule::DefaultIsNoName),
            Some(_) => Ok(()),
        };
        let one = named.and_then(|a| {
            direct(
                format!("export {{ {a} }} from \"{from}\";\n"),
                defined.clone(),
            )
        });
        // The module itself is its default export for one that writes `export =`.
        let a = first.unwrap_or("default");
        let mut ways: Vec<(&str, Hand)> = vec![
            (
                "export *",
                plain
                    .and_then(|()| direct(format!("export * from \"{from}\";\n"), defined.clone())),
            ),
            ("export { a } from", one),
            (
                "export { a as b } from",
                direct(
                    format!("export {{ {a} as KEPT }} from \"{from}\";\n"),
                    and("KEPT", &rest),
                ),
            ),
            (
                "export { a as default } from",
                direct(
                    format!("export {{ {a} as default }} from \"{from}\";\n"),
                    and("default", &rest),
                ),
            ),
            (
                "export { 'a' as b } from",
                direct(
                    format!("export {{ \"{a}\" as KEPT }} from \"{from}\";\n"),
                    and("KEPT", &rest),
                ),
            ),
            (
                "export * as ns from",
                direct(
                    format!("export * as KEPT from \"{from}\";\n"),
                    and("KEPT", defined),
                ),
            ),
            (
                "export import = require",
                direct(
                    format!("export import KEPT = require(\"{from}\");\n"),
                    and("KEPT", defined),
                ),
            ),
        ];
        let Some(got) = got else {
            return ways.into_iter().map(|(n, w)| (n.into(), w)).collect();
        };
        let (it, given) = (&got.it, &got.given);
        let whole = member(it, given);
        let at_top = |statement: String, given: Given| match got.end {
            "" => direct(got.text.clone() + &statement, given),
            _ => Err(Rule::NotAtTop),
        };
        let is_name = !it.contains(['.', '(']);
        let name = |statement: String, given| match is_name {
            true => at_top(statement, given),
            false => Err(Rule::NeedsName),
        };
        ways.extend([
            (
                "export { b }",
                name(format!("export {{ {it} as KEPT }};\n"), and("KEPT", given)),
            ),
            (
                "export default b",
                at_top(format!("export default {it};\n"), and("default", given)),
            ),
            (
                "export default b.a",
                at_top(format!("export default {whole};\n"), vec!["default"]),
            ),
            (
                "export const c = b",
                at_top(format!("export const KEPT = {it};\n"), and("KEPT", given)),
            ),
            (
                "export const c = b.a",
                at_top(format!("export const KEPT = {whole};\n"), vec!["KEPT"]),
            ),
            (
                "export default { c: b }",
                at_top(
                    format!("export default {{ KEPT: {it} }};\n"),
                    [&["default", "KEPT"], &given[..]].concat(),
                ),
            ),
            (
                "export const { a: c } = b",
                match given.split_first() {
                    None => Err(Rule::NothingToRead),
                    Some((a, rest)) => at_top(
                        format!("export const {{ {a}: KEPT }} = {it};\n"),
                        and("KEPT", rest),
                    ),
                },
            ),
            (
                "export const { a: c } = b, a with an escape",
                match given.split_first() {
                    None => Err(Rule::NothingToRead),
                    Some((a, rest)) => {
                        let a = respelled(a);
                        at_top(
                            format!("export const {{ {a}: KEPT }} = {it};\n"),
                            and("KEPT", rest),
                        )
                    }
                },
            ),
            (
                "export import c = b.a",
                match given {
                    _ if !got.is_module => Err(Rule::NeedsModule),
                    given if given.is_empty() => Err(Rule::NothingToRead),
                    given if given.contains(&"default") => Err(Rule::DefaultIsNoName),
                    _ => at_top(format!("export import KEPT = {whole};\n"), vec!["KEPT"]),
                },
            ),
            (
                "export = b",
                at_top(format!("export = {it};\n"), given.clone()),
            ),
            (
                "f(b)",
                Ok((
                    format!(
                        "import {{ TAKE }} from \"../app/third\";\n{}TAKE({it});{}\n",
                        got.text, got.end
                    ),
                    Handed::Argument(given.clone()),
                )),
            ),
        ]);
        ways.into_iter().map(|(n, w)| (n.into(), w)).collect()
    }

    /// How a file calls the function with what it got. The call stands alone on the last line.
    pub fn uses(got: &Got) -> Vec<(String, Result<String, Rule>)> {
        let (it, given) = (&got.it, &got.given);
        let whole = member(it, given);
        let some = given.split_first().ok_or(Rule::NothingToRead);
        let last = given.split_last().ok_or(Rule::NothingToRead);
        let last = last.map(|(last, before)| (*last, member(it, before)));
        // A member of a member, with what stands before the function in the first of them.
        let deep = some.and_then(|(a, rest)| match rest.split_last() {
            None => Err(Rule::NothingToRead),
            Some((_, between)) => Ok((*a, between)),
        });
        let pick = "const pick = (o: any) => Object.values(o)[0] as any;\n";
        let same = "const same = (o: any) => o;\n";
        let uses: Vec<(&str, Result<String, Rule>)> = vec![
            ("b.a()", Ok(format!("{whole}()"))),
            (
                "b['a']()",
                last.clone()
                    .map(|(a, before)| format!("{before}[\"{a}\"]()")),
            ),
            (
                "{ a } = b",
                some.and_then(|(a, rest)| match *a {
                    "default" => Err(Rule::DefaultIsNoName),
                    a => Ok(format!("const {{ {a} }} = {it};\n{}()", member(a, rest))),
                }),
            ),
            (
                "{ a: c } = b",
                some.map(|(a, rest)| {
                    format!("const {{ {a}: HELD }} = {it};\n{}()", member("HELD", rest))
                }),
            ),
            (
                "{ 'a': c } = b",
                some.map(|(a, rest)| {
                    format!(
                        "const {{ \"{a}\": HELD }} = {it};\n{}()",
                        member("HELD", rest)
                    )
                }),
            ),
            (
                "({ a: c } = b)",
                some.map(|(a, rest)| {
                    let text = format!("let HELD: any;\n({{ {a}: HELD }} = {it});\n");
                    format!("{text}{}()", member("HELD", rest))
                }),
            ),
            ("c = b.a", Ok(format!("const HELD = {whole};\nHELD()"))),
            (
                "c = b",
                Ok(format!("const HELD = {it};\n{}()", member("HELD", given))),
            ),
            ("f(b.a)()", Ok(format!("{same}same({whole})()"))),
            (
                "b.a(), a with an escape",
                some.map(|(a, rest)| {
                    format!("{}()", member(&format!("{it}.{}", respelled(a)), rest))
                }),
            ),
            (
                "b['a'](), a with an escape",
                some.map(|(a, rest)| {
                    format!("{}()", member(&format!("{it}[\"{}\"]", respelled(a)), rest))
                }),
            ),
            (
                "{ a: c } = b, a with an escape",
                some.map(|(a, rest)| {
                    let a = respelled(a);
                    format!("const {{ {a}: HELD }} = {it};\n{}()", member("HELD", rest))
                }),
            ),
            (
                "{ 'a': c } = b, a with an escape",
                some.map(|(a, rest)| {
                    let a = respelled(a);
                    format!(
                        "const {{ \"{a}\": HELD }} = {it};\n{}()",
                        member("HELD", rest)
                    )
                }),
            ),
            // From here on, no name of what they call is written.
            (
                "each",
                last.clone()
                    .map(|(_, b)| format!("for (const f of Object.values({b}) as any[])\nf()")),
            ),
            (
                "f(b)",
                last.clone()
                    .map(|(_, before)| format!("{pick}pick({before})()")),
            ),
            (
                "{ ...b }",
                last.map(|(_, before)| {
                    format!("{pick}const HELD = {{ ...{before} }};\npick(HELD)()")
                }),
            ),
            (
                "{ a: c } = b, f(c)",
                deep.map(|(a, rest)| {
                    let taken = format!("const {{ {a}: HELD }} = {it};\n");
                    format!("{pick}{taken}pick({})()", member("HELD", rest))
                }),
            ),
            (
                "{ a: c } = b, a with an escape, f(c)",
                deep.map(|(a, rest)| {
                    let taken = format!("const {{ {}: HELD }} = {it};\n", respelled(a));
                    format!("{pick}{taken}pick({})()", member("HELD", rest))
                }),
            ),
            (
                "({ a: c } = b), f(c)",
                deep.map(|(a, rest)| {
                    let taken = format!("let HELD: any;\n({{ {a}: HELD }} = {it});\n");
                    format!("{pick}{taken}pick({})()", member("HELD", rest))
                }),
            ),
            (
                "{ a: { ...c } } = b",
                deep.map(|(a, rest)| {
                    let nested = rest.iter().rev();
                    let nested = nested.fold("{ ...HELD }".to_owned(), |inner, name| {
                        format!("{{ {name}: {inner} }}")
                    });
                    format!("{pick}const {{ {a}: {nested} }} = {it};\npick(HELD)()")
                }),
            ),
            (
                "f(b['a'])",
                deep.map(|(a, rest)| {
                    let own = member(&format!("{it}[\"{a}\"]"), rest);
                    format!("{pick}pick({own})()")
                }),
            ),
        ];
        uses.into_iter()
            .map(|(name, call)| (name.into(), call))
            .collect()
    }

    /// The function that gets it as `o`.
    pub fn take(call: &str) -> String {
        format!("export const TAKE = (o: any) => {{\n{call} }};\n")
    }
}

/// What the file between says in all, and what it gives.
type Hand = Result<(String, Handed), Rule>;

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
    const LOADERS: [(&str, &str, &str); 17] = [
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
        (
            "import_module renamed like a class",
            "from importlib import import_module as Load\n",
            "Load(PATH)",
        ),
        (
            "__builtins__",
            "",
            "__builtins__.__import__(PATH, fromlist=[\"x\"])",
        ),
        (
            "__builtins__ from globals()",
            "",
            "globals()[\"__builtins__\"].__import__(PATH, fromlist=[\"x\"])",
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

    /// What a file in the folder `own` gets from the module in the package.
    pub fn entries(
        given: &Given,
        (package, module): (&'static str, &'static str),
        own: &str,
        [all, one]: [&'static str; 2],
    ) -> Vec<Entry> {
        let (first, rest) = given.split_first().unwrap();
        let rest = rest.to_vec();
        let from = path_of(package, module);
        let twin = path_of(package, TWIN);
        let got = |text: String, it: &str, given: &Given, own: Given| Got {
            text,
            it: it.into(),
            given: given.clone(),
            own,
            end: "",
            is_module: false,
        };
        let whole = |text: String| Ok(got(text, all, given, vec![all]));
        let member = |text: String| Ok(got(text, one, &rest, vec![one]));
        let same = |text: String| Ok(got(text, first, &rest, vec![*first]));
        let relative = match !package.is_empty() && package == own {
            true => Ok(()),
            false => Err(Rule::NoPackage),
        };
        let packaged = match package {
            "" => Err(Rule::NoPackage),
            _ => Ok(()),
        };
        let path = match package {
            "" => vec![module],
            _ => vec![package, module],
        };
        let mut entries: Vec<(String, Result<Got, Rule>)> = [
            (
                "import p.m",
                Ok(got(format!("import {from}\n"), &from, given, path)),
            ),
            (
                "import p.m as m",
                whole(format!("import {from} as {all}\n")),
            ),
            (
                "from p import m",
                packaged.and_then(|()| whole(format!("from {package} import {module} as {all}\n"))),
            ),
            (
                "from p import \\ m, line ends of Windows",
                packaged.and_then(|()| {
                    whole(format!(
                        "from {package} import \\\r\n    {module} as {all}\r\n"
                    ))
                }),
            ),
            (
                "from . import m",
                relative.and_then(|()| whole(format!("from . import {module} as {all}\n"))),
            ),
            (
                "from .m import a",
                relative.and_then(|()| same(format!("from .{module} import {first}\n"))),
            ),
            (
                "from m import a",
                same(format!("from {from} import {first}\n")),
            ),
            (
                "from m import a as b",
                member(format!("from {from} import {first} as {one}\n")),
            ),
            ("from m import *", same(format!("from {from} import *\n"))),
            (
                "import in a function",
                Ok(got(
                    format!(
                        "def run():\n    from {from} import {first} as {one}\n    return {one}\n"
                    ),
                    "run()",
                    &rest,
                    vec![],
                )),
            ),
        ]
        .map(|(name, got)| (name.into(), got))
        .into();
        for (place, text) in either(
            &format!("from {from} import {first}"),
            &format!("from {twin} import {first}"),
        ) {
            entries.push((format!("a in {place}"), same(text)));
        }
        for (place, text) in either(
            &format!("from {from} import {first} as {one}"),
            &format!("from {twin} import {first} as {one}"),
        ) {
            entries.push((format!("a as b in {place}"), member(text)));
        }
        for (place, text) in either(
            &format!("import {from} as {all}"),
            &format!("import {twin} as {all}"),
        ) {
            entries.push((format!("m in {place}"), whole(text)));
        }
        // The names of the file itself have the module, and a string reads it from them.
        for names in ["globals", "vars", "locals"] {
            let text = format!("import {from} as {all}\n");
            let it = format!("{names}()[\"{all}\"]");
            let kept = whole(format!("import {from} as x\n{all} = {names}()[\"x\"]\n"));
            entries.push((format!("{names}()['m']"), kept));
            let no_name = got(text, &it, given, vec![]);
            entries.push((format!("{names}()['m'], no name"), Ok(no_name)));
        }
        for (name, before, load) in LOADERS {
            for (kind, path) in [
                ("written", format!("\"{from}\"")),
                ("on its own line", format!("\n    \"{from}\"\n")),
                ("escaped", format!("\"{}\"", escaped(&from))),
                ("computed", "input()".into()),
            ] {
                let load = load.replace("PATH", &path);
                let text = format!("{before}{all} = {load}\n");
                entries.push((format!("{name}, {kind}"), whole(text)));
            }
            let load = load.replace("PATH", &format!("\"{from}\""));
            let no_name = got(before.into(), &load, given, vec![]);
            entries.push((format!("{name}, no name"), Ok(no_name)));
        }
        entries
    }

    /// `of.a.b` as `getattr(getattr(of, "a"), "b")`.
    fn read(of: &str, given: &[&str]) -> String {
        given.iter().fold(of.to_owned(), |all, name| {
            format!("getattr({all}, \"{name}\")")
        })
    }

    /// How the file between hands on what it got. `third` is the package of the calling file.
    pub fn hands(got: &Got, third: &str) -> Vec<(String, Hand)> {
        let (it, given) = (&got.it, &got.given);
        let whole = member(it, given);
        let text = |statement: String| got.text.clone() + &statement;
        let and = |name: &'static str, rest: &[&'static str]| [&[name], rest].concat();
        let to = |statement: String, given: Given| Ok((text(statement), Handed::Module(given)));
        [
            (
                "its own name",
                match got.own.is_empty() {
                    true => Err(Rule::NeedsName),
                    false => to(String::new(), [&got.own[..], given].concat()),
                },
            ),
            ("c = b", to(format!("KEPT = {it}\n"), and("KEPT", given))),
            ("c = b.a", to(format!("KEPT = {whole}\n"), vec!["KEPT"])),
            (
                "c = getattr(b, 'a')",
                match given.split_first() {
                    None => Err(Rule::NothingToRead),
                    Some((a, rest)) => to(
                        format!("KEPT = getattr({it}, \"{a}\")\n"),
                        and("KEPT", rest),
                    ),
                },
            ),
            (
                "c = getattr(b.., 'a')",
                to(format!("KEPT = {}\n", read(it, given)), vec!["KEPT"]),
            ),
            (
                "globals()['c'] = b",
                to(format!("globals()[\"KEPT\"] = {it}\n"), and("KEPT", given)),
            ),
            (
                "f(b)",
                Ok((
                    format!(
                        "from {} import TAKE\n{}TAKE({it})\n",
                        path_of(third, "third"),
                        got.text
                    ),
                    Handed::Argument(given.clone()),
                )),
            ),
            (
                "f(b), with a type",
                Ok((
                    format!(
                        "from {} import TAKE_TYPED\n{}TAKE_TYPED({it})\n",
                        path_of(third, "third"),
                        got.text
                    ),
                    Handed::Argument(given.clone()),
                )),
            ),
        ]
        .map(|(name, hand)| (name.into(), hand))
        .into()
    }

    /// How a file calls the function with what it got. The call stands alone on the last line. Each
    /// use reads the members once with dots and once with `getattr`.
    pub fn uses(got: &Got) -> Vec<(String, Result<String, Rule>)> {
        let with_dots = uses_with(got, &member);
        let with_calls = uses_with(got, &read);
        let calls = with_calls.into_iter().zip(&with_dots);
        let calls = calls.map(|((name, call), (_, dots))| {
            let is_same = call.is_ok() && call == *dots;
            let call = if is_same {
                Err(Rule::WritesNoDot)
            } else {
                call
            };
            (format!("{name}, dots as getattr"), call)
        });
        let calls: Vec<_> = calls.collect();
        let dots = with_dots.into_iter();
        dots.map(|(name, call)| (name.to_owned(), call))
            .chain(calls)
            .collect()
    }

    /// `reads` writes how the members are read.
    fn uses_with(
        got: &Got,
        reads: &dyn Fn(&str, &[&str]) -> String,
    ) -> Vec<(&'static str, Result<String, Rule>)> {
        let (it, given) = (&got.it, &got.given);
        let whole = reads(it, given);
        let last = given.split_last().ok_or(Rule::NothingToRead);
        let last = last.map(|(last, before)| (*last, reads(it, before)));
        let rest: Given = given.iter().skip(1).copied().collect();
        let some = given.first().map(|_| ()).ok_or(Rule::NothingToRead);
        let name = match it.contains(['.', '(', '[']) {
            true => Err(Rule::NeedsName),
            false => Ok(()),
        };
        // `f` is what the file calls `it`.
        let own = |all: &str| Ok(format!("f = {all}[input()]\n{}()", reads("f", given)));
        let last_of = |text: &dyn Fn(&str, &str) -> String| {
            let last = last.clone();
            last.map(|(a, before)| text(a, &before))
        };
        // The names of the file that defines the function `main`.
        let globals = format!("{it}.main.__globals__[input()]");
        vec![
            ("b.a()", Ok(format!("{whole}()"))),
            ("c = b.a", Ok(format!("HELD = {whole}\nHELD()"))),
            (
                "c = b",
                Ok(format!("HELD = {it}\n{}()", reads("HELD", given))),
            ),
            (
                "f(b.a)()",
                Ok(format!("same = lambda o: o\nsame({whole})()")),
            ),
            (
                "getattr(b, 'a')",
                last_of(&|a, b| format!("getattr({b}, \"{a}\")()")),
            ),
            (
                "getattr(b, 'a'), a with an escape",
                last_of(&|a, b| format!("getattr({b}, \"{}\")()", respelled(a))),
            ),
            (
                "b.__dict__['a']",
                last_of(&|a, b| format!("{b}.__dict__[\"{a}\"]()")),
            ),
            (
                "vars(b)['a']",
                last_of(&|a, b| format!("vars({b})[\"{a}\"]()")),
            ),
            // From here on, no name of what they call is written.
            (
                "each",
                last_of(&|_, b| format!("for f in filter(callable, vars({b}).values()):\n    f()")),
            ),
            (
                "f(b)",
                last_of(&|_, b| {
                    format!(
                        "pick = lambda o: next(filter(callable, vars(o).values()))\npick({b})()"
                    )
                }),
            ),
            (
                "c = b.__dict__[..]",
                last_of(&|_, b| format!("f = {b}.__dict__[input()]\nf()")),
            ),
            (
                "c = vars(b)[..]",
                last_of(&|_, b| format!("f = vars({b})[input()]\nf()")),
            ),
            (
                "c = getattr(b, ..)",
                last_of(&|_, b| format!("f = getattr({b}, input())\nf()")),
            ),
            ("c = globals()[..]", name.and_then(|()| own("globals()"))),
            (
                "globals()[..]()",
                name.map(|()| format!("{}()", reads("globals()[input()]", given))),
            ),
            ("c = vars()[..]", name.and_then(|()| own("vars()"))),
            (
                "c = f_globals[..]",
                name.and_then(|()| own("sys._getframe().f_globals"))
                    .map(|text| format!("import sys\n{text}")),
            ),
            (
                "c = __globals__[..]",
                some.map(|()| format!("f = {globals}\n{}()", reads("f", &rest))),
            ),
            (
                "__globals__[..]()",
                some.map(|()| format!("{}()", reads(&globals, &rest))),
            ),
        ]
    }

    /// The function that gets it as `o`.
    pub fn take(call: &str, is_typed: bool) -> String {
        let lines: Vec<String> = call.lines().map(|line| format!("    {line}")).collect();
        let (first, head) = match is_typed {
            true => (
                "from types import ModuleType as Kind\n",
                "TAKE_TYPED(o: Kind)",
            ),
            false => ("", "TAKE(o)"),
        };
        format!("{first}def {head}:\n{}\n", lines.join("\n"))
    }
}

/// Where the file between lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

use Between::{Inside, Mapped, Outside, OutsideUnknown, Unknown, Unread};

impl Between {
    const ALL: [Between; 6] = [Inside, Outside, Unread, Mapped, Unknown, OutsideUnknown];

    fn name(self) -> &'static str {
        match self {
            Inside => "the file between inside",
            Outside => "the file between outside",
            Unread => "the file between unread",
            Mapped => "a path that is mapped",
            Unknown => "a path that nobody maps",
            OutsideUnknown => "outside, by a path that nobody maps",
        }
    }

    fn is_inside(self) -> bool {
        matches!(self, Inside | Mapped | Unknown)
    }

    fn folder(self) -> &'static str {
        if self.is_inside() { "app" } else { "lib" }
    }
}

struct Case {
    name: String,
    files: Vec<(String, String)>,
    /// The name of the calling file.
    user: String,
}

/// The columns of the table.
const OUT: usize = 0;
const LOAD: usize = 1;
const HAND: usize = 2;
const ENTER: usize = 3;
const USE: usize = 4;

/// The number of an entry in each column.
type Row = [usize; 5];

/// Builds the cases of one language and one place.
struct Table {
    is_python: bool,
    between: Between,
    out: Vec<(Text, Given)>,
    /// The entries that were built, by what the module gives and where it lies.
    entries: BTreeMap<(Given, &'static str), Rc<Vec<Entry>>>,
    /// The ways to hand on, by what the module gives and the entry that got it, if any.
    hands: BTreeMap<(Given, Option<usize>), Hands>,
    /// The uses, by what is given, the module and the entry that got it. An argument has no entry.
    uses: BTreeMap<(Given, Option<Way>), Uses>,
}

type Hands = Rc<Vec<(String, Hand)>>;
type Use = (String, Result<String, Rule>);
type Uses = Rc<Vec<Use>>;
/// The module and the entry that got something from it.
type Way = (&'static str, usize);

/// A way through that has no file between, and those that have their own way in.
const NO_FILE: usize = 0;

impl Table {
    fn new(is_python: bool, between: Between) -> Table {
        let out = match is_python {
            true => python::out(),
            false => typescript::out(),
        };
        Table {
            is_python,
            between,
            out,
            entries: BTreeMap::new(),
            hands: BTreeMap::new(),
            uses: BTreeMap::new(),
        }
    }

    /// How many entries each column has.
    fn sizes(&mut self) -> Row {
        let (hands, entries) = match self.is_python {
            true => {
                let entries = self.enter(&vec!["GO", "GO"], "first");
                let got = entries[1].1.clone().unwrap();
                (python::hands(&got, "app").len(), entries.len())
            }
            false => {
                let entries = self.enter(&vec!["GO", "GO"], "first");
                let got = entries[0].1.clone().unwrap();
                (
                    typescript::hands(&vec!["GO"], "", Some(&got)).len(),
                    entries.len(),
                )
            }
        };
        let got = Got {
            text: String::new(),
            it: "o".into(),
            given: vec!["GO", "GO"],
            own: vec![],
            end: "",
            is_module: false,
        };
        let uses = match self.is_python {
            true => python::uses(&got).len(),
            false => typescript::uses(&got).len(),
        };
        [self.out.len(), entries, hands + 1, entries, uses]
    }

    /// The numbers of the plain entries in each column.
    fn plain(&mut self) -> [Vec<usize>; 5] {
        let given = vec!["GO", "GO"];
        let entries = self.enter(&given, "first");
        let got = entries
            .iter()
            .find_map(|(_, got)| got.clone().ok())
            .unwrap();
        let hands = match self.is_python {
            true => python::hands(&got, "app"),
            false => typescript::hands(&given, "", Some(&got)),
        };
        let entries: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
        let no_file = [String::new()].into_iter();
        let names = [
            self.out.iter().map(|((name, _), _)| name.clone()).collect(),
            entries.clone(),
            no_file
                .chain(hands.into_iter().map(|(name, _)| name))
                .collect(),
            entries,
            self.all_uses(&got)
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
        ];
        let mut column = 0;
        names.map(|names: Vec<String>| {
            let all = names.iter().enumerate();
            let plain = all
                .filter(|(_, name)| is_plain(column, name))
                .map(|(n, _)| n)
                .collect();
            column += 1;
            plain
        })
    }

    /// Where the calling file (`second` or `first`), or the file between, finds a module.
    fn path(&self, module: &'static str, is_between: bool) -> String {
        let folder = self.between.folder();
        match (self.between, module, is_between) {
            (Unknown | OutsideUnknown, "first", true) => "@/first".into(),
            (_, "first", true) => "../app/first".into(),
            (Mapped | Unknown, ..) => format!("@/{module}"),
            (_, "first", _) => "./first".into(),
            _ => format!("../{folder}/{module}"),
        }
    }

    fn package(&self, module: &'static str, is_between: bool) -> &'static str {
        match (self.between, module, is_between) {
            (Mapped | Unknown, ..) => "",
            // `first` is not above the outermost package of `lib`, nor at a usual root.
            (OutsideUnknown, "first", true) => "",
            (_, "first", _) => "app",
            _ => self.between.folder(),
        }
    }

    /// What the calling file can get.
    fn enter(&mut self, given: &Given, module: &'static str) -> Rc<Vec<Entry>> {
        let key = (given.clone(), module);
        if let Some(found) = self.entries.get(&key) {
            return found.clone();
        }
        let names = ["m", "MINE"];
        let entries = match self.is_python {
            true => python::entries(given, (self.package(module, false), module), "app", names),
            false => typescript::entries(given, &self.path(module, false), names),
        };
        let entries = Rc::new(entries);
        self.entries.insert(key, entries.clone());
        entries
    }

    /// What the file between can get.
    fn load(&mut self, given: &Given) -> Rc<Vec<Entry>> {
        let key = (given.clone(), "between");
        if let Some(found) = self.entries.get(&key) {
            return found.clone();
        }
        let names = ["ALL", "VIA"];
        let folder = self.between.folder();
        let entries = match self.is_python {
            true => python::entries(given, (self.package("first", true), "first"), folder, names),
            false => typescript::entries(given, &self.path("first", true), names),
        };
        let entries = Rc::new(entries);
        self.entries.insert(key, entries.clone());
        entries
    }

    /// The case, and which of its columns count for it.
    fn case(&mut self, row: Row) -> Result<(Case, [bool; 5]), Rule> {
        let mut counts = [true; 5];
        let ((out, own), defined) = self.out[row[OUT]].clone();
        let mut names = vec![out];
        let mut second = None;
        let mut handed = Handed::Module(defined.clone());
        if row[HAND] == NO_FILE {
            if !self.between.is_inside() {
                return Err(Rule::NoFileBetween);
            }
            counts[LOAD] = false;
            names.push(String::new());
        } else {
            let entries = self.load(&defined);
            let (load, got) = &entries[row[LOAD]];
            let hand = row[HAND] - 1;
            let direct = (!self.is_python).then(|| self.hands(&defined, None));
            let (name, given) = match direct.filter(|direct| hand < direct.len()) {
                // These have their own way in.
                Some(direct) => {
                    counts[LOAD] = false;
                    direct[hand].clone()
                }
                None => {
                    let got = got.as_ref().map_err(|rule| *rule)?;
                    self.hands(&defined, Some((row[LOAD], got)))[hand].clone()
                }
            };
            let (text, given) = given?;
            names.push(match counts[LOAD] {
                true => format!("{load} | {name}"),
                false => name,
            });
            let only = ["= require", "export =", "export import"];
            if self.between == Unread && !self.is_python && only.iter().any(|w| text.contains(w)) {
                return Err(Rule::OnlyTypeScript);
            }
            second = Some(text);
            handed = given;
        }
        let module = if second.is_some() { "second" } else { "first" };
        let (user, given) = match handed {
            Handed::Module(given) => {
                let entries = self.enter(&given, module);
                let (enter, got) = &entries[row[ENTER]];
                let got = got.clone()?;
                names.push(enter.clone());
                let from = Some((module, row[ENTER]));
                let (name, call) = self.uses(&given, from, &got)[row[USE]].clone();
                names.push(name);
                (format!("{}{}{}\n", got.text, call?, got.end), given)
            }
            Handed::Argument(given) => {
                counts[ENTER] = false;
                let got = Got {
                    text: String::new(),
                    it: "o".into(),
                    given: given.clone(),
                    own: vec![],
                    end: "",
                    is_module: false,
                };
                let (name, call) = self.uses(&given, None, &got)[row[USE]].clone();
                names.push(name);
                let text = match self.is_python {
                    true => {
                        let text = second.as_deref().unwrap_or_default();
                        python::take(&call?, text.contains("TAKE_TYPED"))
                    }
                    false => typescript::take(&call?),
                };
                (text, given)
            }
        };
        let folder = self.between.folder();
        let files = match self.is_python {
            true => self.python_files(own, user, second, folder, (&defined, &given)),
            false => {
                let mut files = vec![("app/first.ts".into(), own), ("app/third.ts".into(), user)];
                if self.between == Mapped {
                    let paths = "{\"compilerOptions\": {\"paths\": {\"@/*\": [\"./app/*\"]}}}\n";
                    files.push(("tsconfig.json".into(), paths.into()));
                }
                let extension = if self.between == Unread { "js" } else { "ts" };
                files.extend(second.map(|text| (format!("{folder}/second.{extension}"), text)));
                files
            }
        };
        let language = if self.is_python { "python " } else { "" };
        let name = format!("{}: {language}{}", self.between.name(), names.join(" | "));
        let user = files[1].0.clone();
        Ok((Case { name, files, user }, counts))
    }

    /// How the file between can hand on what it got, or the module itself without a way in.
    fn hands(&mut self, defined: &Given, got: Option<(usize, &Got)>) -> Hands {
        let key = (defined.clone(), got.map(|(entry, _)| entry));
        if let Some(found) = self.hands.get(&key) {
            return found.clone();
        }
        let got = got.map(|(_, got)| got);
        let hands = match got.filter(|_| self.is_python) {
            Some(got) => python::hands(got, self.package("third", false)),
            None => typescript::hands(defined, &self.path("first", true), got),
        };
        let hands = Rc::new(hands);
        self.hands.insert(key, hands.clone());
        hands
    }

    /// How the calling file can use what it got.
    fn uses(&mut self, given: &Given, from: Option<Way>, got: &Got) -> Uses {
        let key = (given.clone(), from);
        if let Some(found) = self.uses.get(&key) {
            return found.clone();
        }
        let uses = Rc::new(self.all_uses(got));
        self.uses.insert(key, uses.clone());
        uses
    }

    fn all_uses(&self, got: &Got) -> Vec<Use> {
        match self.is_python {
            true => python::uses(got),
            false => typescript::uses(got),
        }
    }

    fn python_files(
        &self,
        own: String,
        user: String,
        second: Option<String>,
        folder: &str,
        (defined, given): (&Given, &Given),
    ) -> Vec<(String, String)> {
        let mut files = vec![
            ("app/first.py".to_owned(), own),
            ("app/third.py".into(), user),
            ("app/__init__.py".into(), String::new()),
            ("lib/__init__.py".into(), String::new()),
        ];
        // A folder with scripts is no package.
        files.retain(|(path, _)| self.between != Mapped || path != "app/__init__.py");
        // The twin of the module that a file imports lies beside it.
        let mut twins: BTreeMap<String, String> = BTreeMap::new();
        if files[1].1.contains(python::TWIN) {
            let beside = if second.is_some() { folder } else { "app" };
            *twins.entry(format!("{beside}/twin.py")).or_default() += &python::twin(given);
        }
        if second
            .as_ref()
            .is_some_and(|text| text.contains(python::TWIN))
        {
            *twins.entry("app/twin.py".into()).or_default() += &python::twin(defined);
        }
        let extension = if self.between == Unread { "pyx" } else { "py" };
        files.extend(second.map(|text| (format!("{folder}/second.{extension}"), text)));
        files.extend(twins);
        files
    }
}

/// The entries that the engine is known to see through, for the columns that a combination does not
/// name. With another one the answer could be incomplete because of that, and hide a wrong one.
fn is_plain(column: usize, name: &str) -> bool {
    let plain: &[&str] = match column {
        OUT => &["export function", "export default function", "def"],
        LOAD | ENTER => &[
            "import { a }",
            "import m",
            "import * as m",
            "from m import a",
            "import p.m as m",
        ],
        HAND => &["", "export *", "export { a } from", "its own name"],
        _ => &["b.a()", "f(b)"],
    };
    plain.contains(&name)
}

/// How many cases a combination gets.
#[derive(Clone, Copy, PartialEq)]
enum Fill {
    /// One with plain entries in the other columns, which take turns, and only in one of the six
    /// places, which take turns too. The number moves all to the next place.
    InOnePlace(usize),
    /// One with plain entries in the other columns.
    One,
}

/// The cases of one language and place in which each combination of entries from these columns is
/// there, and how many combinations each rule leaves out.
fn cover(mut table: Table, columns: &[(&[usize], Fill)]) -> (Vec<Case>, BTreeMap<Rule, usize>) {
    let (mut cases, mut left_out) = (vec![], BTreeMap::new());
    let sizes = table.sizes();
    let plain = table.plain();
    let mut seen = std::collections::HashSet::new();
    for (own, fill) in columns {
        let others: Vec<usize> = (0..5).filter(|column| !own.contains(column)).collect();
        let all: usize = others.iter().map(|column| sizes[*column]).product();
        let few: usize = others.iter().map(|column| plain[*column].len()).product();
        let count: usize = own.iter().map(|column| sizes[*column]).product();
        for number in 0..count {
            let mut row = [0; 5];
            let mut rest = number;
            for column in *own {
                row[*column] = rest % sizes[*column];
                rest /= sizes[*column];
            }
            let place = table.between as usize;
            let turn = place + own.iter().map(|column| row[*column]).sum::<usize>();
            if let Fill::InOnePlace(start) = fill
                && !(turn + start).is_multiple_of(6)
            {
                continue;
            }
            let (mut rule, mut is_there) = (None, false);
            // If no plain ones fit, any do. Only then is the combination left out.
            for step in 0..few + all {
                if is_there {
                    break;
                }
                let mut rest = if step < few {
                    (number + step) % few
                } else {
                    step - few
                };
                for column in &others {
                    let (size, from) = match step < few {
                        true => (plain[*column].len(), Some(&plain[*column])),
                        false => (sizes[*column], None),
                    };
                    row[*column] = from.map_or(rest % size, |plain| plain[rest % size]);
                    rest /= size;
                }
                match table.case(row) {
                    Ok((case, counts)) if own.iter().all(|column| counts[*column]) => {
                        is_there = true;
                        for column in 0..5 {
                            row[column] = if counts[column] {
                                row[column]
                            } else {
                                usize::MAX
                            };
                        }
                        if seen.insert(row) {
                            cases.push(case);
                        }
                    }
                    Ok((_, counts)) => {
                        let no_enter = !counts[ENTER] && own.contains(&ENTER);
                        let why = if no_enter {
                            Rule::GetsArgument
                        } else {
                            Rule::NoFileBetween
                        };
                        rule = rule.or(Some(why));
                    }
                    Err(why) => rule = Some(why),
                }
            }
            if !is_there {
                *left_out.entry(rule.unwrap()).or_default() += 1;
            }
        }
    }
    (cases, left_out)
}

/// Runs the work on four threads and returns what each part gave.
pub(super) fn on_threads<T: Send, R: Send>(parts: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let (parts, found) = (Mutex::new(parts.into_iter()), Mutex::new(vec![]));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let part = parts.lock().unwrap().next();
                    let Some(part) = part else { break };
                    let result = work(part);
                    found.lock().unwrap().push(result);
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// What the cases of one index say: how many answers are complete, and which of them lack the call.
fn ask_all(cases: &[(usize, Case)]) -> (usize, Vec<String>) {
    let mut project = Project::empty("ways");
    let own = |n: usize, text: &str| {
        let words = [
            "GO", "OTHER", "VIA", "MINE", "SPACE", "ALL", "TAKE", "KEPT", "HELD",
        ];
        let text = words.iter().fold(text.to_owned(), |text, word| {
            text.replace(word, &format!("{}{n}", word.to_lowercase()))
        });
        let mut parts = text.split(MARK);
        let first = parts.next().unwrap().to_owned();
        parts.fold(first, |text, part| {
            let letter = part.chars().next().unwrap();
            let rest = &part[letter.len_utf8()..];
            format!("{text}\\u{:04x}{rest}", letter as u32)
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
        let grant = Scope::paths(&[format!("case{n}")]).unwrap();
        project.force_a_grant_on_a_wider_index(grant);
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

fn check(columns: &[(&[usize], Fill)]) {
    let places = [false, true].into_iter();
    let places = places.flat_map(|is_python| Between::ALL.map(|between| (is_python, between)));
    let built = on_threads(places.collect(), |(is_python, between)| {
        cover(Table::new(is_python, between), columns)
    });
    let (mut cases, mut left_out) = (vec![], BTreeMap::<Rule, usize>::new());
    for (some, rules) in built {
        cases.extend(some);
        for (rule, count) in rules {
            *left_out.entry(rule).or_default() += count;
        }
    }
    let all = cases.len();
    let mut parts = vec![];
    let mut cases = cases.into_iter().enumerate();
    loop {
        let part: Vec<_> = cases.by_ref().take(60).collect();
        if part.is_empty() {
            break;
        }
        parts.push(part);
    }
    let (mut complete, mut wrong) = (0, vec![]);
    for (some, names) in on_threads(parts, |part| ask_all(&part)) {
        complete += some;
        wrong.extend(names);
    }
    wrong.sort();
    let sum: usize = left_out.values().sum();
    eprintln!("{sum} combinations make no sense and are left out: {left_out:?}");
    eprintln!(
        "{all} cases, {complete} complete, {} of them wrong",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{:#?}", wrong);
}

/// Every pair of columns but the two loads.
const PAIRS: [&[usize]; 9] = [
    &[ENTER, USE],
    &[LOAD, USE],
    &[LOAD, HAND],
    &[HAND, ENTER],
    &[HAND, USE],
    &[OUT, ENTER],
    &[OUT, LOAD],
    &[OUT, USE],
    &[OUT, HAND],
];

#[test]
fn exp_cov_003_no_way_out_and_in_hides_a_call() {
    check(&PAIRS.map(|pair| (pair, Fill::InOnePlace(0))));
}

#[test]
#[ignore = "has hundreds of thousands of cases"]
fn exp_cov_003_no_combination_of_every_way_hides_a_call() {
    let start = std::env::var("ZEXPLORE_START").map_or(0, |start| start.parse().unwrap());
    assert!(start < 6, "a start is a number from 0 to 5");
    eprintln!("start {start}");
    let mut columns = PAIRS.map(|pair| (pair, Fill::One)).to_vec();
    let threes: [&[usize]; 7] = [
        &[HAND, ENTER, USE],
        &[LOAD, HAND, USE],
        &[OUT, ENTER, USE],
        &[OUT, LOAD, USE],
        &[OUT, HAND, ENTER],
        &[OUT, LOAD, HAND],
        &[OUT, HAND, USE],
    ];
    columns.extend(threes.map(|three| (three, Fill::InOnePlace(start))));
    columns.push((&[LOAD, ENTER], Fill::One));
    check(&columns);
}
