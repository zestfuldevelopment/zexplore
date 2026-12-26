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
//! There are far too many cases to run all. The table that always runs takes every pair of entries
//! from two columns, each in one of the six places that the file between can have. One hosted job
//! runs all of it, with `ZEXPLORE_WAYS=whole`. Without that it is a sample, in which each entry is
//! there at least once: `cargo test` takes it, and so do the hosts whose paths differ. The other one
//! takes every pair in all six places and every three in one of them. It is for a change to the
//! rules of a complete answer:
//! `cargo test --release -p zexplore --lib -- --ignored --nocapture every_way`
//! `ZEXPLORE_START` is a number from 0 to 5, 0 if it is not set. It moves each three to the next
//! place, so the six runs together have every three in all places.
//! Only the other one crosses columns 2 and 4: two files that each load a module meet only through
//! what the first of them offers.
//!
//! Most cases share an index, where each has a folder and names of its own, and the caller may read
//! only that folder. There `app.first` is not at the top, so the resolver finds less than in most
//! repositories. The cases are therefore asked again in a project of their own, see [`Layout`].
//! `ZEXPLORE_ALONE` is how many cases each of those layouts takes, 100000 for all of the table that
//! always runs. With it the other one takes only those layouts, and not the folders, and
//! `ZEXPLORE_LAYOUT` takes one of them alone: `Top`, `Src` or `NoPackageFile`.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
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
    /// Whether `it` is a module.
    is_module: bool,
    /// For Python: how many of the given names, from the first on, hold a module.
    held: usize,
    /// The same for `own` and the given names after it.
    own_held: usize,
}

type Entry = (String, Result<Got, Rule>);

/// What the file between gives to the calling file.
#[derive(Clone)]
enum Handed {
    /// With how many of them, from the first on, hold a Python module.
    Module(Given, usize),
    /// It calls a function of that file with it, which is a Python module or not.
    Argument(Given, bool),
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
        let ways: [(&str, String, Given); 17] = [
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
                "module.exports = { a }",
                format!("{go}module.exports = {{ GO }};\n"),
                vec!["GO"],
            ),
            (
                "module.exports = { b: a }",
                format!("{go}module.exports = {{ OTHER: GO }};\n"),
                vec!["OTHER"],
            ),
            (
                "exports.b = a",
                format!("{go}exports.OTHER = GO;\n"),
                vec!["OTHER"],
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
            held: 0,
            own_held: 0,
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
                held: 0,
                own_held: 0,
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
        let bare = from.trim_start_matches(['.', '/', '@']);
        let last = from.rsplit('/').next().unwrap_or(from);
        for (kind, path) in [
            ("#own/m", format!("#own/{bare}")),
            ("#m", format!("#{last}")),
            ("m?x", format!("{from}?x")),
        ] {
            let text = format!("import * as {all} from \"{path}\";\n");
            ways.push((format!("import * as m from {kind}"), star(text)));
        }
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
        let direct = |text: String, given: Given| Ok((text, Handed::Module(given, 0)));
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
                    Handed::Argument(given.clone(), false),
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
                "b[..]()",
                last.clone()
                    .map(|(_, b)| format!("({b} as any)[process.argv[2]!]()")),
            ),
            (
                "Reflect.get(b, ..)()",
                last.clone()
                    .map(|(_, b)| format!("Reflect.get({b}, process.argv[2]!)()")),
            ),
            (
                "Reflect.apply(b[..])",
                last.clone().map(|(_, b)| {
                    format!("Reflect.apply(({b} as any)[process.argv[2]!], null, [])")
                }),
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
    /// `held` is how many of the given names, from the first on, hold a module.
    pub fn entries(
        given: &Given,
        held: usize,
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
            held: 0,
            own_held: 0,
        };
        // `it` is the module, and the given names are what it holds.
        let as_module = |got: Got| Got {
            is_module: true,
            held,
            ..got
        };
        // `it` is what the first given name holds, which is a module if that name holds one.
        let taken = |got: Got| Got {
            is_module: held > 0,
            held: held.saturating_sub(1),
            ..got
        };
        let whole = |text: String| {
            let own_held = 1 + held;
            Ok(Got {
                own_held,
                ..as_module(got(text, all, given, vec![all]))
            })
        };
        let member = |text: String| {
            let own_held = held;
            Ok(Got {
                own_held,
                ..taken(got(text, one, &rest, vec![one]))
            })
        };
        let same = |text: String| {
            let own_held = held;
            Ok(Got {
                own_held,
                ..taken(got(text, first, &rest, vec![*first]))
            })
        };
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
            ("import p.m", {
                let own_held = path.len() + held;
                let whole = got(format!("import {from}\n"), &from, given, path);
                Ok(Got {
                    own_held,
                    ..as_module(whole)
                })
            }),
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
                Ok(taken(got(
                    format!(
                        "def run():\n    from {from} import {first} as {one}\n    return {one}\n"
                    ),
                    "run()",
                    &rest,
                    vec![],
                ))),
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
        // A class has what its body imports, and so have its objects.
        let class = format!("class BOX:\n    import {from} as x\n");
        let boxed = [&["x"], &given[..]].concat();
        for (name, it, given, own) in [
            ("import in a class", "BOX.x", given, vec!["BOX", "x"]),
            ("import in a class, all of it", "BOX", &boxed, vec!["BOX"]),
            ("import in a class, an object", "BOX()", &boxed, vec![]),
        ] {
            // Only `BOX.x` is the module. No class is one, and there `x` holds it.
            let class = got(class.clone(), it, given, own);
            let class = match it == "BOX.x" {
                true => as_module(class),
                false => Got {
                    held: 1 + held,
                    ..class
                },
            };
            entries.push((name.into(), Ok(class)));
        }
        let text = format!("def run():\n    import {from} as x\n    return locals()\n");
        let of_locals = as_module(got(text, "run()[\"x\"]", given, vec![]));
        entries.push(("import in a function, locals()".into(), Ok(of_locals)));
        // The names of the file itself have the module, and a string reads it from them.
        for names in ["globals", "vars", "locals"] {
            let text = format!("import {from} as {all}\n");
            let it = format!("{names}()[\"{all}\"]");
            let kept = whole(format!("import {from} as x\n{all} = {names}()[\"x\"]\n"));
            entries.push((format!("{names}()['m']"), kept));
            let no_name = as_module(got(text, &it, given, vec![]));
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
            let no_name = as_module(got(before.into(), &load, given, vec![]));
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
        let to = |statement: String, given: Given, held: usize| {
            Ok((text(statement), Handed::Module(given, held)))
        };
        // How many names hold modules from `it` on.
        let from_it = if got.is_module { 1 + got.held } else { 0 };
        [
            (
                "its own name",
                match got.own.is_empty() {
                    true => Err(Rule::NeedsName),
                    false => {
                        let offered = [&got.own[..], given].concat();
                        to(String::new(), offered, got.own_held)
                    }
                },
            ),
            (
                "c = b",
                to(format!("KEPT = {it}\n"), and("KEPT", given), from_it),
            ),
            ("c = b.a", to(format!("KEPT = {whole}\n"), vec!["KEPT"], 0)),
            (
                "c = getattr(b, 'a')",
                match given.split_first() {
                    None => Err(Rule::NothingToRead),
                    Some((a, rest)) => to(
                        format!("KEPT = getattr({it}, \"{a}\")\n"),
                        and("KEPT", rest),
                        got.held,
                    ),
                },
            ),
            (
                "c = getattr(b.., 'a')",
                to(format!("KEPT = {}\n", read(it, given)), vec!["KEPT"], 0),
            ),
            (
                "globals()['c'] = b",
                to(
                    format!("globals()[\"KEPT\"] = {it}\n"),
                    and("KEPT", given),
                    from_it,
                ),
            ),
            (
                "f(b)",
                Ok((
                    format!(
                        "from {} import TAKE\n{}TAKE({it})\n",
                        path_of(third, "third"),
                        got.text
                    ),
                    Handed::Argument(given.clone(), got.is_module),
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
                    Handed::Argument(given.clone(), got.is_module),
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
        // A module holds the first given name among the names of its file, so the rest is read from
        // that. What is no module holds them all: a class that is one of those names.
        let after: Given = match got.is_module {
            true => rest.clone(),
            false => given.clone(),
        };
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
            (
                "getattr(b, ..)()",
                last_of(&|_, b| format!("getattr({b}, input())()")),
            ),
            (
                "vars(b)[..]()",
                last_of(&|_, b| format!("vars({b})[input()]()")),
            ),
            (
                "b.__dict__[..]()",
                last_of(&|_, b| format!("{b}.__dict__[input()]()")),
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
                some.map(|()| format!("f = {globals}\n{}()", reads("f", &after))),
            ),
            (
                "__globals__[..]()",
                some.map(|()| format!("{}()", reads(&globals, &after))),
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

#[derive(Clone)]
struct Case {
    name: String,
    files: Vec<(String, String)>,
    /// The name of the calling file.
    user: String,
    /// The language, and the column and number of each entry in it.
    ways: Vec<(bool, usize, usize)>,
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
    /// The entries that were built, by what the module gives, how much of that is modules, and
    /// where it lies.
    entries: BTreeMap<(Given, usize, &'static str), Rc<Vec<Entry>>>,
    /// The ways to hand on, by what the module gives and the entry that got it, if any.
    hands: BTreeMap<(Given, Option<usize>), Hands>,
    /// The uses, by what is given, the module and the entry that got it, and whether that is a
    /// module. An argument has no entry.
    uses: BTreeMap<(Given, Option<Way>, bool), Uses>,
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
                let entries = self.enter(&vec!["GO", "GO"], 0, "first");
                let got = entries[1].1.clone().unwrap();
                (python::hands(&got, "app").len(), entries.len())
            }
            false => {
                let entries = self.enter(&vec!["GO", "GO"], 0, "first");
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
            held: 0,
            own_held: 0,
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
        let entries = self.enter(&given, 0, "first");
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
    fn enter(&mut self, given: &Given, held: usize, module: &'static str) -> Rc<Vec<Entry>> {
        let key = (given.clone(), held, module);
        if let Some(found) = self.entries.get(&key) {
            return found.clone();
        }
        let names = ["m", "MINE"];
        let entries = match self.is_python {
            true => python::entries(
                given,
                held,
                (self.package(module, false), module),
                "app",
                names,
            ),
            false => typescript::entries(given, &self.path(module, false), names),
        };
        let entries = Rc::new(entries);
        self.entries.insert(key, entries.clone());
        entries
    }

    /// What the file between can get.
    fn load(&mut self, given: &Given) -> Rc<Vec<Entry>> {
        let key = (given.clone(), 0, "between");
        if let Some(found) = self.entries.get(&key) {
            return found.clone();
        }
        let names = ["ALL", "VIA"];
        let folder = self.between.folder();
        let entries = match self.is_python {
            true => python::entries(
                given,
                0,
                (self.package("first", true), "first"),
                folder,
                names,
            ),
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
        let mut handed = Handed::Module(defined.clone(), 0);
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
            Handed::Module(given, held) => {
                let entries = self.enter(&given, held, module);
                let (enter, got) = &entries[row[ENTER]];
                let got = got.clone()?;
                names.push(enter.clone());
                let from = Some((module, row[ENTER]));
                let (name, call) = self.uses(&given, from, &got)[row[USE]].clone();
                names.push(name);
                (format!("{}{}{}\n", got.text, call?, got.end), given)
            }
            Handed::Argument(given, is_module) => {
                counts[ENTER] = false;
                let got = Got {
                    text: String::new(),
                    it: "o".into(),
                    given: given.clone(),
                    own: vec![],
                    end: "",
                    is_module,
                    held: 0,
                    own_held: 0,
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
        let mut files = files;
        add_mains(files.iter_mut().map(|(path, text)| (path.as_str(), text)));
        let language = if self.is_python { "python " } else { "" };
        let name = format!("{}: {language}{}", self.between.name(), names.join(" | "));
        let user = files[1].0.clone();
        let ways = (0..5).filter(|column| counts[*column]);
        let ways = ways.map(|column| (self.is_python, column, row[column]));
        let case = Case {
            name,
            files,
            user,
            ways: ways.collect(),
        };
        Ok((case, counts))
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
        let key = (given.clone(), from, got.is_module);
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

/// The two `__globals__` ways read the names of the file in which `main` is defined, so that what
/// they read it from needs one: each class of the case, and each module but the calling file, which
/// nothing imports.
fn add_mains<'a>(files: impl Iterator<Item = (&'a str, &'a mut String)>) {
    let files: Vec<_> = files.collect();
    if !files
        .iter()
        .any(|(_, text)| text.contains(".main.__globals__"))
    {
        return;
    }
    for (path, text) in files {
        if !path.ends_with(".py") && !path.ends_with(".pyx") {
            continue;
        }
        for class in ["class SPACE:\n", "class BOX:\n"] {
            let main = "    @staticmethod\n    def main():\n        pass\n";
            *text = text.replace(class, &format!("{class}{main}"));
        }
        if !path.ends_with("third.py") {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str("def main():\n    pass\n");
        }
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

/// Where the files of a case lie. The resolver looks for `app.first` at the top and in `src`, so an
/// import can have a target there that it has not in a folder of the case's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Many cases in one index, each in a folder with its number. This is fast. The files of other
    /// cases can add an open place to an answer.
    Folders,
    /// One case in a project of its own, as repositories are.
    Top,
    Src,
    /// At the top, and no package has an `__init__.py`.
    NoPackageFile,
}

/// Whether to run all cases of the tables that always run, and not a sample. One hosted job does,
/// see `.github/workflows/checks.yml`.
pub(super) fn is_whole() -> bool {
    match std::env::var("ZEXPLORE_WAYS").as_deref() {
        Ok("whole") => true,
        Ok(other) => panic!("ZEXPLORE_WAYS is `whole` or not set, not `{other}`"),
        Err(_) => false,
    }
}

impl Layout {
    pub(super) const ALONE: [Layout; 3] = [Layout::Top, Layout::Src, Layout::NoPackageFile];

    pub(super) fn path(self, n: usize, path: &str) -> String {
        match self {
            Layout::Folders => format!("case{n}/{path}"),
            Layout::Src if path != "tsconfig.json" => format!("src/{path}"),
            _ => path.to_owned(),
        }
    }

    /// How the case has the file, or `None` if it leaves it out.
    pub(super) fn text(self, path: &str, text: &str) -> Option<String> {
        match self {
            Layout::NoPackageFile if path.ends_with("__init__.py") && text.is_empty() => None,
            Layout::Src if path == "tsconfig.json" => Some(text.replace("./app", "./src/app")),
            _ => Some(text.to_owned()),
        }
    }

    /// What it takes of a long list. A part of it is spread evenly, whatever the order of the list
    /// repeats. `ZEXPLORE_ALONE` is another number for the cases with a project of their own.
    pub(super) fn some_of<T: Clone>(self, all: &[T], is_whole: bool) -> Vec<T> {
        let most = match (self, std::env::var("ZEXPLORE_ALONE")) {
            (Layout::Folders, _) if is_whole => all.len(),
            (Layout::Folders, _) => 600,
            (_, Ok(most)) => most.parse().expect("a number of cases"),
            (Layout::Top | Layout::NoPackageFile, _) if is_whole => all.len(),
            (Layout::Top, _) => 400,
            _ => 60,
        };
        spread(all, most)
    }
}

/// About so many of a list, spread evenly. It takes the same ones each time.
fn spread<T: Clone>(all: &[T], most: usize) -> Vec<T> {
    let place = |n: usize| u64::from((n as u32).wrapping_mul(0x9E37_79B9));
    let is_taken = |n: &usize| place(*n) * (all.len() as u64) < (most as u64) << 32;
    let taken = (0..all.len()).filter(is_taken);
    taken.map(|n| all[n].clone()).collect()
}

/// The text with names of the case's own, and with the escapes that it asks for.
fn spelled(n: usize, text: &str) -> String {
    let words = [
        "GO", "OTHER", "VIA", "MINE", "SPACE", "ALL", "TAKE", "KEPT", "HELD", "BOX",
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
}

/// What the cases of one index say: how many answers are complete, and which of them lack the call.
fn ask_all(cases: &[(usize, Case)], layout: Layout) -> (usize, Vec<String>) {
    let mut project = Project::empty("ways");
    for (n, case) in cases {
        for (path, text) in &case.files {
            if let Some(text) = layout.text(path, text) {
                project.write(&layout.path(*n, path), spelled(*n, &text));
            }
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
        if layout == Layout::Folders {
            let grant = Scope::paths(&[format!("case{n}")]).unwrap();
            project.force_a_grant_on_a_wider_index(grant);
        }
        project.engine.configuration = configuration.clone();
        // The file that calls it can have a variable of the same name.
        let own = layout.path(*n, &case.files[0].0);
        let question = in_file(&format!("go{n}"), &own);
        let question = with(question, "scope", json!([layout.path(*n, "app")]));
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
        let user = layout.path(*n, &case.user);
        let call = format!(" {user}:{}:", text.lines().count());
        if !sites(&result).iter().any(|site| site.contains(&call)) {
            wrong.push(format!("{layout:?}: {}", case.name));
        }
    }
    (complete, wrong)
}

/// The cases for these columns in both languages and all places, always in the same order.
fn build(columns: &[(&[usize], Fill)]) -> Vec<Case> {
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
    let sum: usize = left_out.values().sum();
    eprintln!("{sum} combinations make no sense and are left out: {left_out:?}");
    // The threads that built them can end in any order, and a part has to be the same each time.
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    cases
}

/// A few cases in which each entry of each column is there at least once.
fn sample() -> Vec<Case> {
    let alone: [&[usize]; 5] = [&[OUT], &[LOAD], &[HAND], &[ENTER], &[USE]];
    let mut cases = build(&alone.map(|column| (column, Fill::One)));
    // Not all from the first place.
    let mut mixed: Vec<_> = cases.drain(..).enumerate().collect();
    mixed.sort_by_key(|(n, _)| (*n as u32).wrapping_mul(0x9E37_79B9));
    cases.extend(mixed.into_iter().map(|(_, case)| case));
    let mut seen = BTreeSet::new();
    cases.retain(|case| {
        let before = seen.len();
        seen.extend(case.ways.iter().copied());
        seen.len() > before
    });
    cases
}

fn check(cases: Vec<Case>, layouts: &[Layout], is_whole: bool) {
    let cases: Vec<_> = cases.into_iter().enumerate().collect();
    let mut all_wrong = vec![];
    for layout in layouts {
        let asked = layout.some_of(&cases, is_whole);
        let together = if *layout == Layout::Folders { 60 } else { 1 };
        let parts: Vec<_> = asked.chunks(together).collect();
        let (mut complete, mut wrong) = (0, vec![]);
        for (some, names) in on_threads(parts, |part| ask_all(part, *layout)) {
            complete += some;
            wrong.extend(names);
        }
        eprintln!(
            "{layout:?}: {} of {} cases, {complete} complete, {} of them wrong",
            asked.len(),
            cases.len(),
            wrong.len()
        );
        all_wrong.extend(wrong);
    }
    all_wrong.sort();
    assert!(all_wrong.is_empty(), "{all_wrong:#?}");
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

/// Forms beside the two `__globals__` ways in which `GO` does run, as Python 3.12 shows: the file
/// that defines it has a `main`, or the globals of `GO` itself are read. None may be complete
/// without the call.
#[test]
fn exp_cov_002_exp_cov_003_zexp_181_globals_that_reach_the_function_hide_no_call() {
    let plain = "class SPACE:\n    @staticmethod\n    def GO():\n        return 1\n";
    let with_main = "class SPACE:\n    @staticmethod\n    def main():\n        pass\n\n    \
                     @staticmethod\n    def GO():\n        return 1\n";
    let taken = "from app.first import SPACE\nfrom app.third import TAKE\n";
    let beside = "def GO():\n    return 1\ndef main():\n    pass\n";
    let case = |name: &str, first: String, third: &str, second: Option<String>| {
        let mut files = vec![
            ("app/first.py".to_owned(), first),
            ("app/third.py".into(), third.into()),
            ("app/__init__.py".into(), String::new()),
        ];
        files.extend(second.map(|text| ("app/second.py".into(), text)));
        Case {
            name: name.into(),
            files,
            user: "app/third.py".into(),
            ways: vec![],
        }
    };
    let cases = vec![
        case(
            "a class with a main",
            with_main.into(),
            "from app.first import SPACE\nf = SPACE.main.__globals__[input()]\nf.GO()\n",
            None,
        ),
        case(
            "the globals of GO",
            plain.into(),
            "from app.first import SPACE\nf = SPACE.GO.__globals__[input()]\nf.GO()\n",
            None,
        ),
        case(
            "a module with a main",
            format!("{plain}def main():\n    pass\n"),
            "import app.first as m\nf = m.main.__globals__[input()]\nf.GO()\n",
            None,
        ),
        case(
            "given the function",
            plain.into(),
            "def TAKE(o):\n    f = o.__globals__[input()]\n    f.GO()\n",
            Some(format!("{taken}TAKE(SPACE.GO)\n")),
        ),
        case(
            "given the class",
            with_main.into(),
            "def TAKE(o):\n    f = o.main.__globals__[input()]\n    f.GO()\n",
            Some(format!("{taken}TAKE(SPACE)\n")),
        ),
        case(
            "under another name of the module",
            format!("{with_main}OTHER = SPACE.GO\n"),
            "from app.first import SPACE\nf = SPACE.main.__globals__[input()]\nf()\n",
            None,
        ),
        // Nothing here names the function, so only the read of `__globals__` keeps these open.
        case(
            "beside a function, imported",
            beside.into(),
            "from app.first import main\nf = main.__globals__[input()]\nf()\n",
            None,
        ),
        case(
            "beside a function, through the module",
            beside.into(),
            "import app.first as m\nf = m.main.__globals__[input()]\nf()\n",
            None,
        ),
        case(
            "beside a function, with get",
            beside.into(),
            "from app.first import main\nf = main.__globals__.get(input())\nf()\n",
            None,
        ),
        case(
            "beside a function that is given",
            beside.into(),
            "def TAKE(o):\n    f = o.__globals__[input()]\n    f()\n",
            Some("from app.first import main\nfrom app.third import TAKE\nTAKE(main)\n".into()),
        ),
        case(
            "beside a function, every value",
            beside.into(),
            "from app.first import main\nfor f in list(main.__globals__.values()):\n    \
             if callable(f):\n        f()\n",
            None,
        ),
    ];
    check(cases, &[Layout::Folders], true);
}

#[test]
fn exp_cov_003_no_way_out_and_in_hides_a_call() {
    let [top, src, no_package_file] = Layout::ALONE;
    let layouts = [Layout::Folders, top, src, no_package_file];
    let sample = sample();
    if !is_whole() {
        return check(sample, &layouts, false);
    }
    let cases = build(&PAIRS.map(|pair| (pair, Fill::InOnePlace(0))));
    let ways = |cases: &[Case]| BTreeSet::from_iter(cases.iter().flat_map(|c| c.ways.clone()));
    let missing: Vec<_> = ways(&cases).difference(&ways(&sample)).copied().collect();
    assert_eq!(missing, [], "the sample has to have each way at least once");
    check(cases, &layouts, true);
}

#[test]
#[ignore = "has hundreds of thousands of cases"]
fn exp_cov_003_no_combination_of_every_way_hides_a_call() {
    let start = std::env::var("ZEXPLORE_START").map_or(0, |start| start.parse().unwrap());
    assert!(start < 6, "a start is a number from 0 to 5");
    eprintln!("start {start}");
    let layouts = match std::env::var_os("ZEXPLORE_ALONE") {
        Some(_) => &Layout::ALONE[..],
        None => &[Layout::Folders],
    };
    let only = std::env::var("ZEXPLORE_LAYOUT").ok();
    let layouts: Vec<Layout> = layouts
        .iter()
        .copied()
        .filter(|layout| {
            only.as_ref()
                .is_none_or(|name| *name == format!("{layout:?}"))
        })
        .collect();
    assert!(
        !layouts.is_empty(),
        "no layout of this run is called {only:?}"
    );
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
    check(build(&columns), &layouts, true);
}

/// EXP-COV-003: nobody notices a table that runs nowhere.
#[test]
fn exp_cov_003_a_hosted_job_runs_the_whole_table() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../.github/workflows/checks.yml"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'));
    let text = lines.collect::<Vec<_>>().join("\n");
    let mut steps = text.split("\n      - ");
    let whole = |step: &&str| step.contains("ZEXPLORE_WAYS: whole");
    let step = steps.find(whole).expect("a step for the whole table");
    assert!(step.contains("Packages: "), "{step}");
    assert!(
        step.contains("cargo test") && step.contains("no_way_out_and_in"),
        "{step}"
    );
    // It runs on one host, which has to be there.
    let (_, host) = step.split_once("if: matrix.name == '").expect("a host");
    let (host, _) = host.split_once('\'').unwrap();
    assert!(text.contains(&format!("{{ name: {host}, ")), "{host}");
}

/// EXP-PLAT-001, EXP-PRIV-001: on Windows some tests run only without a network. None may be left out
/// of both steps.
#[test]
fn exp_plat_001_each_test_runs_in_one_of_the_two_steps_on_windows() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../.github/workflows/checks.yml"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let skipped = |start: &str| {
        let mut lines = text.lines().map(str::trim).filter(|l| l.starts_with(start));
        let line = lines.next().unwrap_or_else(|| panic!("no list {start}"));
        assert!(lines.next().is_none(), "one list {start}");
        let words = line.trim_end_matches(')').split_whitespace();
        let words: Vec<_> = words.collect();
        let after = words.windows(2).filter(|two| two[0] == "--skip");
        after.map(|two| two[1].to_owned()).collect::<Vec<_>>()
    };
    let (offline, workspace) = (skipped("tests=("), skipped("only_offline=(--"));
    assert!(!offline.is_empty() && !workspace.is_empty());
    let own = std::env::current_exe().unwrap();
    let list = std::process::Command::new(own).arg("--list").output();
    let list = String::from_utf8(list.unwrap().stdout).unwrap();
    let names: Vec<_> = list
        .lines()
        .filter_map(|l| l.strip_suffix(": test"))
        .collect();
    let is_in = |name: &str, all: &[String]| all.iter().any(|one| name.contains(one.as_str()));
    // Each entry leaves something out, so a group that is renamed does not run twice unseen.
    for one in offline.iter().chain(&workspace) {
        assert!(
            names.iter().any(|name| name.contains(one.as_str())),
            "{one}"
        );
    }
    let nowhere = names
        .iter()
        .filter(|n| is_in(n, &offline) && is_in(n, &workspace));
    assert_eq!(nowhere.collect::<Vec<_>>(), Vec::<&&str>::new());
}

/// A way in which a file comes to a package. `app/sub/first.py` defines the function.
struct Bound {
    name: &'static str,
    /// The folders that the file can lie in.
    folders: &'static [&'static str],
    got: Got,
    /// A file that hands the package on to this one.
    before: Option<(&'static str, &'static str)>,
}

/// Every way that Python has to bind the package `app` or `app.sub` in a file.
fn bound() -> Vec<Bound> {
    const ANY: &[&str] = &["app", "app/deep", "lib"];
    const TAKEN: &str = "from app import sub\n";
    let deep: Given = vec!["first", "GO"];
    let all: Given = vec!["sub", "first", "GO"];
    let ways = [
        ("import app", ANY, "import app\n", "app", &all, vec!["app"]),
        (
            "import app as b",
            ANY,
            "import app as ALL\n",
            "ALL",
            &all,
            vec!["ALL"],
        ),
        (
            "import app, read",
            ANY,
            "import app\n",
            "app.sub",
            &deep,
            vec!["app", "sub"],
        ),
        (
            "import app.sub",
            ANY,
            "import app.sub\n",
            "app.sub",
            &deep,
            vec!["app", "sub"],
        ),
        (
            "import app.sub, for app",
            ANY,
            "import app.sub\n",
            "app",
            &all,
            vec!["app"],
        ),
        (
            "import app.sub as b",
            ANY,
            "import app.sub as ALL\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "import app.sub.first",
            ANY,
            "import app.sub.first\n",
            "app.sub",
            &deep,
            vec!["app", "sub"],
        ),
        (
            "import app.sub.first, for app",
            ANY,
            "import app.sub.first\n",
            "app",
            &all,
            vec!["app"],
        ),
        ("from app import sub", ANY, TAKEN, "sub", &deep, vec!["sub"]),
        (
            "from app import sub as b",
            ANY,
            "from app import sub as ALL\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "from . import sub",
            &["app"],
            "from . import sub\n",
            "sub",
            &deep,
            vec!["sub"],
        ),
        (
            "from . import sub as b",
            &["app"],
            "from . import sub as ALL\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "from .. import sub",
            &["app/deep"],
            "from .. import sub\n",
            "sub",
            &deep,
            vec!["sub"],
        ),
        (
            "from .. import sub as b",
            &["app/deep"],
            "from .. import sub as ALL\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "from app import *",
            ANY,
            "from app import *\n",
            "sub",
            &deep,
            vec!["sub"],
        ),
        (
            "in a function",
            ANY,
            "def run():\n    from app import sub as x\n    return x\n",
            "run()",
            &deep,
            vec![],
        ),
        (
            "in a function, relative",
            &["app"],
            "def run():\n    from . import sub\n    return sub\n",
            "run()",
            &deep,
            vec![],
        ),
        (
            "in a class",
            ANY,
            "class SPACE:\n    from app import sub\n",
            "SPACE.sub",
            &deep,
            vec!["SPACE", "sub"],
        ),
        (
            "in a class, all of it",
            ANY,
            "class SPACE:\n    from app import sub\n",
            "SPACE",
            &all,
            vec!["SPACE"],
        ),
        (
            "in a class, an object",
            ANY,
            "class SPACE:\n    from app import sub\n",
            "SPACE()",
            &all,
            vec![],
        ),
        (
            "in a function, locals()",
            ANY,
            "def run():\n    from app import sub\n    return locals()\n",
            "run()[\"sub\"]",
            &deep,
            vec![],
        ),
        (
            "in a class, by its path",
            ANY,
            "class SPACE:\n    import app.sub as x\n",
            "SPACE.x",
            &deep,
            vec!["SPACE", "x"],
        ),
        (
            "for a type checker",
            ANY,
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from app import sub as ALL\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "in try",
            ANY,
            "try:\n    from app import sub as ALL\nexcept ImportError:\n    ALL = None\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "import_module",
            ANY,
            "from importlib import import_module\nALL = import_module(\"app.sub\")\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
        (
            "import_module, for app",
            ANY,
            "from importlib import import_module\nALL = import_module(\"app\")\n",
            "ALL",
            &all,
            vec!["ALL"],
        ),
        (
            "__import__",
            ANY,
            "ALL = __import__(\"app.sub\")\n",
            "ALL",
            &all,
            vec!["ALL"],
        ),
        (
            "sys.modules",
            ANY,
            "import sys\nALL = sys.modules[\"app.sub\"]\n",
            "ALL",
            &deep,
            vec!["ALL"],
        ),
    ];
    let bound = |name, folders, text: &str, it: &str, given: &Given, own| Bound {
        name,
        folders,
        got: Got {
            text: text.into(),
            it: it.into(),
            given: given.clone(),
            own,
            end: "",
            // All that this table binds is a package, but for the class that holds one.
            is_module: !matches!(it, "SPACE" | "SPACE()"),
            held: 0,
            own_held: 0,
        },
        before: None,
    };
    let mut all_ways: Vec<Bound> = (ways.into_iter())
        .map(|(name, folders, text, it, given, own)| bound(name, folders, text, it, given, own))
        .collect();
    for (name, folders, text, it, own, taken) in [
        (
            "taken over",
            ANY,
            "from lib.mid import sub\n",
            "sub",
            vec!["sub"],
            TAKEN,
        ),
        (
            "taken over as b",
            ANY,
            "from lib.mid import sub as ALL\n",
            "ALL",
            vec!["ALL"],
            TAKEN,
        ),
        (
            "taken over under a name",
            ANY,
            "from lib.mid import x\n",
            "x",
            vec!["x"],
            "from app import sub as x\n",
        ),
        (
            "taken over with *",
            ANY,
            "from lib.mid import *\n",
            "sub",
            vec!["sub"],
            TAKEN,
        ),
        (
            "read from another file",
            ANY,
            "import lib.mid as m\n",
            "m.sub",
            vec!["m", "sub"],
            TAKEN,
        ),
    ] {
        let mut way = bound(name, folders, text, it, &deep, own);
        way.before = Some(("lib/mid.py", taken));
        all_ways.push(way);
    }
    all_ways
}

/// A case with a package, and whether the function is called in it.
struct Packaged {
    name: String,
    files: Vec<(String, String)>,
    /// The file that calls it on its last line.
    user: Option<String>,
    /// Whether the file that binds the package lies in `app` or below it.
    is_in_app: bool,
}

/// Each way to bind, with each way to use it in the same file, with each way to hand it on, and with
/// nothing that calls the function. With the number of cases that are left out: a `__globals__` way
/// that would read `main` from a package, whose file is empty or not there, can never run.
fn packaged() -> (Vec<Packaged>, usize) {
    let (mut cases, mut left_out) = (vec![], 0);
    for way in bound() {
        for folder in way.folders {
            let got = &way.got;
            let mut add = |name: String, files: Vec<(String, String)>, user: Option<&str>| {
                let own = "def GO():\n    return 1\ndef other():\n    return 2\n";
                let mut all = vec![("app/sub/first.py".to_owned(), own.to_owned())];
                all.push(("lib/load.py".into(), "import app.sub.first\n".into()));
                all.extend(way.before.map(|(path, text)| (path.into(), text.into())));
                all.extend(files);
                add_mains(all.iter_mut().map(|(path, text)| (path.as_str(), text)));
                cases.push(Packaged {
                    name: format!("{} in {folder} | {name}", way.name),
                    files: all,
                    user: user.map(str::to_owned),
                    is_in_app: folder.starts_with("app"),
                });
            };
            // Another function of the module is called, or nothing is.
            let other = member(&got.it, &got.given).replace("GO", "other");
            let user = format!("{folder}/third.py");
            let text = format!("{}{other}()\n", got.text);
            add("another one".into(), vec![(user.clone(), text)], None);
            if folder.starts_with("app") {
                for (name, call) in python::uses(got) {
                    let Ok(call) = call else { continue };
                    if got.is_module && call.contains(".main.__globals__") {
                        left_out += 1;
                        continue;
                    }
                    let text = format!("{}{call}\n", got.text);
                    add(name, vec![(user.clone(), text)], Some(&user));
                }
            }
            for (n, (name, hand)) in python::hands(got, "app").into_iter().enumerate() {
                let Ok((text, handed)) = hand else { continue };
                let second = (format!("{folder}/second.py"), text);
                let from = folder.replace('/', ".");
                let (given, is_argument) = match &handed {
                    Handed::Module(given, _) => (given.clone(), false),
                    Handed::Argument(given, _) => (given.clone(), true),
                };
                let taken = Got {
                    text: format!("import {from}.second as ALL\n"),
                    it: if is_argument { "o" } else { "ALL" }.into(),
                    given,
                    own: vec![],
                    end: "",
                    // What is not handed to a function is read from the file between, a module.
                    is_module: match handed {
                        Handed::Module(..) => true,
                        Handed::Argument(_, is_module) => is_module,
                    },
                    held: 0,
                    own_held: 0,
                };
                if !is_argument {
                    add(format!("{name} | nothing"), vec![second.clone()], None);
                }
                // The uses take turns.
                let uses = python::uses(&taken).into_iter();
                let uses: Vec<_> = uses
                    .filter_map(|(name, call)| Some((name, call.ok()?)))
                    .collect();
                for turn in 0..3 {
                    let (used, call) = &uses[(n * 5 + turn * 13 + way.name.len()) % uses.len()];
                    // The argument can be the package itself.
                    if is_argument && taken.is_module && call.contains(".main.__globals__") {
                        left_out += 1;
                        continue;
                    }
                    let third = match is_argument {
                        true => python::take(call, second.1.contains("TAKE_TYPED")),
                        false => format!("{}{call}\n", taken.text),
                    };
                    let files = vec![second.clone(), ("app/third.py".into(), third)];
                    add(format!("{name} | {used}"), files, Some("app/third.py"));
                }
            }
        }
    }
    (cases, left_out)
}

/// EXP-COV-002, EXP-COV-003: a package without an `__init__.py` is one all the same. Each case is asked
/// with the file in each package and without some of them, and the answers have to be alike.
#[test]
fn exp_cov_003_no_way_out_and_in_differs_without_the_file_of_a_package() {
    let (cases, left_out) = packaged();
    eprintln!("Packages: {left_out} cases are left out, as they can never run");
    let cases: Vec<_> = cases.into_iter().enumerate().collect();
    let all: Vec<_> = cases.iter().collect();
    // Each case has four answers. So the hosted step takes a part, and always the same one.
    let asked = match (std::env::var("ZEXPLORE_ALONE"), is_whole()) {
        (Ok(most), _) => spread(&all, most.parse().expect("a number of cases")),
        (_, true) => spread(&all, 2000),
        (_, false) => spread(&all, 60),
    };
    let sets: [(&str, &[&str]); 4] = [
        ("each has its file", &["app", "app/sub"]),
        ("app/sub has none", &["app"]),
        ("app has none", &["app/sub"]),
        ("neither has one", &[]),
    ];
    let count = asked.len();
    let found = on_threads(asked, |(n, case)| {
        let root = ["", "src/", "tests/"][n % 3];
        let ask = |packages: &[&str]| {
            let mut project = Project::empty("package");
            for (path, text) in &case.files {
                project.write(&format!("{root}{path}"), spelled(*n, text));
            }
            for folder in ["lib", "app/deep"].iter().chain(packages) {
                project.write(&format!("{root}{folder}/__init__.py"), "");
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
            let question = in_file(&format!("go{n}"), &format!("{root}app/sub/first.py"));
            let result = project.ask(with(question, "scope", json!([format!("{root}app")])));
            let is_complete = result.status == Status::Complete;
            let is_missing = case.user.as_ref().is_some_and(|user| {
                let (_, text) = case.files.iter().find(|(path, _)| path == user).unwrap();
                let call = format!(" {root}{user}:{}:", text.lines().count());
                is_complete && !sites(&result).iter().any(|site| site.contains(&call))
            });
            (is_complete, is_missing)
        };
        let answers = sets.map(|(_, packages)| ask(packages));
        let name = format!("{root:6} {}", case.name);
        // The folder above the outermost package of a file is a root. Below `tests`, a file in `app` or
        // in `app/deep` finds `app` only if that is a package with a file.
        let needs_file = |set: &str| {
            root == "tests/"
                && case.is_in_app
                && (set == "app has none" || set == "neither has one")
        };
        let lines = sets.iter().zip(answers).filter_map(|((set, _), answer)| {
            let what = match (answer, answers[0]) {
                ((_, true), _) => "WRONG",
                ((true, _), (false, _)) => "complete, and partial with the files",
                ((false, _), (true, _)) if needs_file(set) => return None,
                ((false, _), (true, _)) => "partial, and complete with the files",
                _ => return None,
            };
            Some(format!("{what}: {set}: {name}"))
        });
        (answers[0].0, lines.collect::<Vec<_>>())
    });
    let complete = found.iter().filter(|(is_complete, _)| *is_complete).count();
    let mut differ: Vec<String> = found.into_iter().flat_map(|(_, lines)| lines).collect();
    differ.sort();
    eprintln!(
        "Packages: {count} of {} cases, {complete} complete, {} of them wrong",
        cases.len(),
        differ.len()
    );
    assert!(differ.is_empty(), "{differ:#?}");
}

/// A form in which a review found that the answer lost a use, or a case beside it that may be
/// `complete`. The table above cannot make these: several of them ask about a member.
struct Reviewed {
    name: &'static str,
    /// The first file defines what is asked about. The question is about the folder `app`.
    files: &'static [(&'static str, &'static str)],
    asked: &'static str,
    /// The line and column that the answer has to list or name. It is where the program uses, or can
    /// use, what is asked about; for a computed name, where that expression begins. In two rows the engine
    /// names no place of the use, and it is where the engine sees the form. `None` if nothing
    /// uses it.
    at: Option<(&'static str, u32, u32)>,
    expected: Expected,
}

#[derive(Clone, Copy, PartialEq)]
enum Expected {
    /// The source shows every use. The answer is `complete`, and it lists the use if there is one.
    Complete,
    /// The answer lists the place or names it as one that it could not decide. A partial answer
    /// is not enough: something else in the project can keep it partial while the use is lost.
    Named,
    /// The answer names the place among those that are read by a computed name. It names the key
    /// there, and not where the expression begins.
    ReadByName,
}

const PACKAGE: (&str, &str) = ("app/__init__.py", "");
const SCRIPT: (&str, &str) = ("app/s.ts", "function load() { return \"RAN\"; }\n");
const EXPORTED: (&str, &str) = ("app/a.ts", "export function load() { return \"RAN\"; }\n");
const MID: (&str, &str) = ("app/mid.ts", "export * as 'in-ner' from './a.ts';\n");
const MID_PLAIN: (&str, &str) = ("app/mid.ts", "export * as 'inner' from './a.ts';\n");
const GETTER: (&str, &str) = (
    "app/a.ts",
    "export class CustomError {\n    name = \"CustomError\";\n    get message() { return \"RAN\"; }\n}\n",
);
const FUNCTION: (&str, &str) = ("app/a.py", "def load():\n    return \"RAN\"\n");
const METHODS: (&str, &str) = (
    "app/a.py",
    "class A:\n    def load(self):\n        return \"RAN\"\n\nclass B:\n    def loads(self):\n        return \"B\"\n",
);
const CLASSES: (&str, &str) = (
    "app/a.ts",
    "export class A { load() { return \"RAN\"; } }\nexport class B { loads() { return \"B\"; } }\n",
);
const CALLS_IT: (&str, &str) = ("app/main.py", "def run(f):\n    return f()\n");

fn reviewed() -> Vec<Reviewed> {
    vec![
        Reviewed {
            name: "a pattern takes the global object out of itself",
            files: &[
                SCRIPT,
                (
                    "app/main.ts",
                    "export function go(k: string) {\n    const { parent: w } = window;\n    return w[k];\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 2, 27)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "a pattern takes what runs a text out of the global object",
            files: &[
                SCRIPT,
                (
                    "app/main.ts",
                    "export function go(k: string) {\n    const { Function: F } = window;\n    return new F('return this')()[k];\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 3, 12)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "a pattern takes any name out of the global object",
            files: &[
                SCRIPT,
                (
                    "app/main.ts",
                    "export function go(k: string) {\n    const { Array: x } = window;\n    return x.constructor('return this')()[k];\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 3, 12)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside them, a pattern on an object of the file",
            files: &[
                SCRIPT,
                (
                    "app/main.ts",
                    "export function go(k: string) {\n    const { parent: w } = { parent: { other: 1 } };\n    return w.other + k;\n}\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a quoted key takes a module in a pattern",
            files: &[
                EXPORTED,
                MID,
                (
                    "app/main.ts",
                    "import * as ns from './mid.ts';\nexport function go(k: string) {\n    const { 'in-ner': m } = ns;\n    return m[k];\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 4, 12)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, a quoted key on an object of the file",
            files: &[
                EXPORTED,
                (
                    "app/main.ts",
                    "export function go(k: string) {\n    const { 'in-ner': m } = { 'in-ner': { other: 1 } };\n    return m.other + k;\n}\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "import = require of a file, and a member of what it takes",
            files: &[
                EXPORTED,
                MID_PLAIN,
                (
                    "app/main.ts",
                    "import ns = require('./mid.ts');\nexport function go(k: string) {\n    return ns.inner[k];\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 1, 21)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, `import * as` of a file, used by a written member",
            files: &[
                EXPORTED,
                (
                    "app/main.ts",
                    "import * as ns from './a.ts';\nexport function go(k: string) {\n    return ns.load() + k;\n}\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 3, 15)),
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a destructured parameter with a type of the language",
            files: &[
                GETTER,
                (
                    "app/main.ts",
                    "import { CustomError } from \"./a.ts\";\nexport function read({ message }: Error) {\n    return message;\n}\nread(new CustomError());\n",
                ),
            ],
            asked: "message",
            at: Some(("app/main.ts", 2, 24)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, a destructured value of what the language makes",
            files: &[
                GETTER,
                (
                    "app/main.ts",
                    "export function read() {\n    const { message } = new Error(\"x\");\n    return message;\n}\n",
                ),
            ],
            asked: "message",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a module type under the name of a built-in type",
            files: &[
                FUNCTION,
                PACKAGE,
                (
                    "app/main.py",
                    "from types import ModuleType as List\nfrom app import a\ndef f(m: List):\n    return m.load()\nf(a)\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.py", 4, 14)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, the built-in type itself",
            files: &[
                FUNCTION,
                PACKAGE,
                ("app/main.py", "def f(m: list):\n    return m.load()\n"),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a loader under the name of a built-in, taken with a star",
            files: &[
                FUNCTION,
                PACKAGE,
                (
                    "app/own.py",
                    "from importlib import import_module as open\n",
                ),
                (
                    "app/main.py",
                    "from app.own import *\nopen(\"app.a\").load()\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.py", 2, 15)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside them, the built-in itself after a star",
            files: &[
                FUNCTION,
                PACKAGE,
                ("app/own.py", "def helper():\n    pass\n"),
                (
                    "app/main.py",
                    "from app.own import *\ndef g():\n    return open(\"x\").load()\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a method handed around outside through a written union",
            files: &[
                METHODS,
                PACKAGE,
                CALLS_IT,
                (
                    "give.py",
                    "from app.a import A, B\nfrom app.main import run\ndef give(x: A | str):\n    return run(x.load)\ngive(A())\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.py", 2, 12)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, only a member of the other type of the union",
            files: &[
                METHODS,
                PACKAGE,
                CALLS_IT,
                (
                    "give.py",
                    "from app.a import A, B\nfrom app.main import run\ndef give(x: A | str):\n    return run(x.upper)\ngive(\"s\")\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a value that a library holds, in Python",
            files: &[
                METHODS,
                PACKAGE,
                ("app/main.py", "from extlib import app\napp.load()\n"),
            ],
            asked: "load",
            at: Some(("app/main.py", 2, 5)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, a member of the library itself",
            files: &[
                METHODS,
                PACKAGE,
                ("app/main.py", "import extlib\nextlib.load()\n"),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a value that a library holds, in TypeScript",
            files: &[
                CLASSES,
                ("app/main.ts", "import { app } from \"ext\";\napp.load();\n"),
            ],
            asked: "load",
            at: Some(("app/main.ts", 2, 5)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "a value that the global object holds",
            files: &[CLASSES, ("app/main.ts", "globalThis.app.load();\n")],
            asked: "load",
            at: Some(("app/main.ts", 1, 16)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside them, members of the library itself and of Node's own",
            files: &[
                CLASSES,
                (
                    "app/main.ts",
                    "import * as ext from \"ext\";\nimport path from \"path\";\next.load();\nexport function go() {\n    return path.posix.load();\n}\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a value is read by a computed name and handed on",
            files: &[
                EXPORTED,
                (
                    "app/main.ts",
                    "import { load } from './a.ts';\nconst all: any = [load];\nexport function go(k: number) {\n    setTimeout(all[k]);\n}\ngo(0);\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 4, 20)),
            expected: Expected::ReadByName,
        },
        Reviewed {
            name: "beside it, an item under a written number",
            files: &[
                EXPORTED,
                (
                    "app/main.ts",
                    "import { load } from './a.ts';\nconst all: any = [load];\nsetTimeout(all[0]);\n",
                ),
            ],
            asked: "load",
            at: Some(("app/main.ts", 2, 19)),
            expected: Expected::Complete,
        },
        Reviewed {
            name: "a file hands on what it exports",
            files: &[(
                "app/a.ts",
                "const register = require(\"ext\");\nmodule.exports = { load() { return \"RAN\"; } };\nregister(module.exports);\n",
            )],
            asked: "load",
            at: Some(("app/a.ts", 3, 1)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, a file that only says what it exports",
            files: &[(
                "app/a.ts",
                "const register = require(\"ext\");\nmodule.exports = { load() { return \"RAN\"; } };\nregister(go);\nfunction go() {}\n",
            )],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "another function calls a member by a computed name",
            files: &[
                (
                    "app/a.ts",
                    "export function load() { return \"RAN\"; }\nexport function other() { return \"B\"; }\n",
                ),
                (
                    "app/take.ts",
                    "export function take(x: any, k: string) {\n    return Reflect.apply(x[k], null, []);\n}\n",
                ),
                (
                    "give.ts",
                    "import * as ns from './app/a.ts';\nimport { take } from './app/take.ts';\ntake(ns, process.argv[2]!);\n",
                ),
            ],
            asked: "load",
            at: Some(("app/take.ts", 2, 26)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, a written member, where only that function is handed over",
            files: &[
                (
                    "app/a.ts",
                    "export function load() { return \"RAN\"; }\nexport function other() { return \"B\"; }\n",
                ),
                (
                    "app/take.ts",
                    "export function take(x: any, k: string) {\n    return Reflect.apply(x.other, null, []);\n}\n",
                ),
                (
                    "give.ts",
                    "import { other } from './app/a.ts';\nimport { take } from './app/take.ts';\ntake({ other }, process.argv[2]!);\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "what evaluated code returns is called",
            files: &[FUNCTION, ("app/use.py", "def go(k):\n    eval(k)()\n")],
            asked: "load",
            at: Some(("app/use.py", 2, 5)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, what a function of the project returns is called",
            files: &[
                FUNCTION,
                (
                    "app/use.py",
                    "def evals():\n    return int\n\ndef go():\n    evals()()\n",
                ),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
        Reviewed {
            name: "what a call by a computed name returns is called",
            files: &[
                FUNCTION,
                ("app/use.py", "T = {}\n\ndef go(k):\n    T[k]()()\n"),
            ],
            asked: "load",
            at: Some(("app/use.py", 4, 5)),
            expected: Expected::Named,
        },
        Reviewed {
            name: "beside it, what a call by a written key returns is called",
            files: &[
                FUNCTION,
                ("app/use.py", "T = {}\n\ndef go():\n    T['x']()()\n"),
            ],
            asked: "load",
            at: None,
            expected: Expected::Complete,
        },
    ]
}

/// EXP-COV-002, EXP-COV-003: each form that lost a use in a review, and a case beside each.
#[test]
fn exp_cov_003_no_form_that_a_review_found_hides_a_use() {
    let [top, src, no_package_file] = Layout::ALONE;
    let mut wrong = vec![];
    for layout in [Layout::Folders, top, src, no_package_file] {
        for (n, case) in reviewed().iter().enumerate() {
            let files: Vec<_> = (case.files.iter())
                .filter_map(|(path, text)| Some((layout.path(n, path), layout.text(path, text)?)))
                .collect();
            let files: Vec<_> = (files.iter())
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let project = super::records::resolved("reviewed", &files);
            let question = in_file(case.asked, &layout.path(n, case.files[0].0));
            let scope = json!([layout.path(n, "app")]);
            let result = project.ask(with(question, "scope", scope));
            assert_eq!(subjects(&result).len(), 1, "{}", case.name);
            let is_complete = result.status == Status::Complete;
            let at = case
                .at
                .map(|(path, line, column)| format!("{}:{line}:{column}", layout.path(n, path)));
            let has = |places: &[String], at: &str| {
                (places.iter()).any(|place| place.rsplit(' ').next().unwrap() == at)
            };
            let at = at.as_deref();
            let is_listed = at.is_some_and(|at| has(&sites(&result), at));
            let is_read_by_name = |at: &str| {
                gaps(&result).iter().any(|gap| match gap {
                    Gap::ComputedMember { sites, .. } => sites.iter().any(|site| {
                        let (path, key) = (&site.citation.path, site.at);
                        format!("{path}:{}:{}", key.line, key.column) == at
                    }),
                    _ => false,
                })
            };
            let is_right = match case.expected {
                Expected::Complete => is_complete && (at.is_none() || is_listed),
                Expected::Named => {
                    is_listed || has(&unresolved(&result).0, at.expect("a place in this row"))
                }
                Expected::ReadByName => is_read_by_name(at.expect("a place in this row")),
            };
            if !is_right {
                let why = serde_json::to_value(&result).unwrap()["completeness"].to_string();
                wrong.push(format!("{layout:?}: {}: {why}", case.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
