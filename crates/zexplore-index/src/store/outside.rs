//! What a file says about modules that the resolver did not find (ZEXP-110, EXP-COV-002).
//!
//! Such a module can still be a file here, for example through a path that a build tool maps. The
//! engine has to know then whether the file uses it as a whole or hands it on.

use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;
use zexplore_syntax::facts::{FileFacts, Import, Language, Position};

/// An import or a load without a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideImport {
    pub path: String,
    pub at: Position,
    /// The module as written.
    pub module: String,
    /// What it is called in the file. After `import a.b` that is `a.b`.
    pub name: Option<String>,
    /// Whether the file uses what it gets as a whole, as in `register(module)`.
    pub is_passed_on: bool,
    /// Whether others get it from this file.
    pub is_offered: bool,
    /// Where the edge of the import is, if it has one.
    pub edge_at: Position,
    /// The folder that the resolver finds there, if it is a Python package without a file.
    pub folder: Option<String>,
}

/// Where the edges of an import are. `import x from "./m"` names its target `x`.
fn record(import: &Import) -> Position {
    let token = import.member.as_ref().or(import.local_name.as_ref());
    token.map_or(import.at, |token| token.at)
}

/// Whether the resolver looks for this path itself and knows that no file here has it. It does not
/// know the file in `./work.ts?worker`, where a bundler reads the end.
pub fn is_looked_up(module: &str) -> bool {
    module.starts_with('.') && !module.contains(['?', '#'])
}

/// Those without a target. `found` tells whether the record at a place has one.
pub(super) fn imports(facts: &FileFacts, found: impl Fn(Position) -> bool) -> Vec<OutsideImport> {
    if facts.language == Language::Rust {
        return Vec::new();
    }
    let whole = &facts.modules.whole_paths;
    // The empty path is the file itself.
    let is_outside =
        |module: &str, at: Position| !module.is_empty() && !is_looked_up(module) && !found(at);
    let imports = facts.imports.iter();
    let imports = imports.filter(|import| is_outside(&import.module, record(import)));
    let imports = imports.map(|import| {
        let name = import.local_name.as_ref();
        // `import a.b` writes the name with the path.
        let is_path = facts.language == Language::Python
            && import.member.is_none()
            && name.is_some_and(|name| name.at == import.at);
        let is_used = |used: &String| match name {
            // An escape or another spelling of a letter can stand for the name.
            Some(_) if used.contains('\\') || !used.is_ascii() => true,
            Some(_) if is_path => has_all(used, &import.module),
            Some(name) => last(used) == name.text,
            None => false,
        };
        // A class keeps what its body imports, and hands it on with itself.
        let is_held = name.is_some_and(|name| facts.modules.held_imports.contains(&name.at));
        let is_whole = is_held || whole.iter().any(is_used);
        OutsideImport {
            path: String::new(),
            at: import.at,
            module: import.module.clone(),
            name: match is_path {
                true => Some(import.module.clone()),
                false => name.map(|name| name.text.clone()),
            },
            // `export * as name from` gives the module a name that has no record.
            is_passed_on: is_whole || name.is_some() && import.re_export && import.member.is_none(),
            // In Python an imported name is one of the module's own.
            is_offered: facts.language == Language::Python || import.re_export,
            edge_at: record(import),
            folder: None,
        }
    });
    let required = facts.modules.required.iter();
    let required = required.filter(|module| is_outside(&module.text, module.at));
    let required = required.map(|module| OutsideImport {
        path: String::new(),
        at: module.at,
        module: module.text.clone(),
        name: None,
        is_passed_on: facts.modules.whole.contains(&module.at),
        is_offered: false,
        edge_at: module.at,
        folder: None,
    });
    imports.chain(required).collect()
}

fn last(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// Whether what is used as a whole has the module `a.b` in it: `a.b` itself or `a`. If the start of
/// the path is not known, each part of the module's name counts.
fn has_all(used: &str, module: &str) -> bool {
    match used.starts_with('.') {
        true => module.split('.').any(|part| part == last(used)),
        false => {
            let rest = module.strip_prefix(used);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        }
    }
}

/// The names that a file uses as a whole, and in Python those that a relative import gives another
/// name without a record of what they are. Of other such imports [`imports`] has the new name. An
/// imported name is an attribute of the Python file that imports it, so another file can take it
/// there. The names are in Unicode form NFKC, as Python compares them.
pub(super) fn whole_names(facts: &FileFacts, found: impl Fn(Position) -> bool) -> BTreeSet<String> {
    let is_python = facts.language == Language::Python;
    let renamed = facts.imports.iter().filter_map(|import| {
        let member = import.member.as_ref()?;
        let is_same = import.local_name.as_ref().map(|name| &name.text) == Some(&member.text);
        let is_known = !import.module.starts_with('.') || found(record(import));
        (is_python && !is_same && !is_known).then(|| member.text.clone())
    });
    let whole = facts.modules.whole_paths.iter();
    // The last name says what is used: `register(package.module)` hands on `module`.
    let names = whole.map(|used| last(used).to_owned()).chain(renamed);
    names.map(|name| name.nfkc().collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zexplore_syntax::lang::{Grammar, extract};

    /// The modules, each with `whole` if it is used as a whole and `offered` if others get it.
    fn found(file: &str, text: &str) -> Vec<String> {
        let grammar = Grammar::from_path(file).unwrap();
        let mut found = Vec::new();
        for import in imports(&extract(grammar, text.as_bytes()), |_| false) {
            let mut line = import.module;
            for (is_so, word) in [
                (import.is_passed_on, " whole"),
                (
                    import.is_offered && grammar.language() != Language::Python,
                    " offered",
                ),
            ] {
                line += if is_so { word } else { "" };
            }
            found.push(line);
        }
        found
    }

    /// Whether `first` is recorded. `firsts` is the similar name, and `known` has a target.
    #[test]
    fn exp_cov_002_a_name_is_recorded_where_all_of_it_is_used() {
        for (text, expected) in [
            ("use(pkg.first)\n", true),
            ("use(pkg.\u{fb01}rst)\n", true),
            ("use(pkg.firsts)\npkg.first.go()\n", false),
            ("from . import first as f\nf.go()\n", true),
            ("from . import first\nfirst.go()\n", false),
            // The import itself is recorded with its new name.
            ("from pkg import first as f\nf.go()\n", false),
        ] {
            let facts = extract(Grammar::Python, text.as_bytes());
            let has = |found| whole_names(&facts, |_| found).contains("first");
            assert_eq!(has(false), expected, "{text}");
            assert_eq!(has(true), expected && !text.starts_with("from"), "{text}");
        }
    }

    #[test]
    fn exp_cov_002_a_name_that_typescript_keeps_is_recorded() {
        for (text, expected) in [
            ("run(m.first);\n", true),
            ("const { first: x } = m;\n", true),
            ("const { first } = m;\n", true),
            ("run(m.firsts);\nm.first.go();\n", false),
            ("export { first } from \"./a\";\n", false),
            // A declaration only gives a name.
            ("export namespace first {}\n", false),
            (
                "export function first() {}\nexport class firsts {}\n",
                false,
            ),
            ("export namespace first {}\nrun(first);\n", true),
        ] {
            let facts = extract(Grammar::TypeScript, text.as_bytes());
            let has = whole_names(&facts, |_| false).contains("first");
            assert_eq!(has, expected, "{text}");
        }
    }

    /// Every form that names a module, and the similar name `firsts` beside `first`.
    #[test]
    fn exp_cov_002_each_module_without_a_file_is_recorded() {
        for (text, expected) in [
            ("import first\n", "first"),
            ("import first\r\nuse(first)\r\n", "first whole"),
            ("import first, firsts\nuse(firsts)\n", "first|firsts whole"),
            ("import os; import first as f\nuse(f)\n", "os|first whole"),
            ("import pkg.first\npkg.first.go()\n", "pkg.first"),
            ("import pkg.first\nuse(pkg.first)\n", "pkg.first whole"),
            (
                "import pkg.first\nuse(pkg . \\\n    first)\n",
                "pkg.first whole",
            ),
            ("import pkg.first\nuse(pkg)\n", "pkg.first whole"),
            (
                "import pkg.first\nuse(pkg. # a\n    first)\n",
                "pkg.first whole",
            ),
            ("import pkg.first\nuse(run().first)\n", "pkg.first whole"),
            ("import pkg.first\nuse(pkg.firsts)\n", "pkg.first"),
            ("import pkg.first\nuse(pkg.first.go)\n", "pkg.first"),
            ("import pkg.first\nuse(other.first)\n", "pkg.first"),
            ("import pkg.first as f\nuse(f)\n", "pkg.first whole"),
            // One letter that Python reads as `fi`.
            ("import first\nuse(\u{fb01}rst)\n", "first whole"),
            ("from first import (\n    go,\n)\nuse(go)\n", "first whole"),
            ("from first import *\n", "first"),
            (
                "import importlib\nm = importlib.import_module(\"first\")\nuse(m)\n",
                "importlib|first whole",
            ),
            (
                "from importlib import import_module\nuse(import_module('first'))\n",
                "importlib whole|first whole",
            ),
            ("use(__import__(\"first\"))\n", "first whole"),
            (
                "import sys\nuse(sys.modules[\n    \"first\"\n])\n",
                "sys|first whole",
            ),
            (
                "import sys\nuse(sys.modules.get(\"first\"))\n",
                "sys|first whole",
            ),
            ("from .first import go\nfrom . import first\n", ""),
        ] {
            assert_eq!(found("a.py", text).join("|"), expected, "{text}");
        }
        for (text, expected) in [
            ("import { go } from \"@/first\";", "@/first"),
            (
                "import * as first from \"@/first\";\nuse(f\\u0069rst);",
                "@/first whole|@/first whole",
            ),
            (
                "import { go } from \"@/first\";\nimport { f\\u0069rsts } from \"./firsts\";",
                "@/first|@/first whole",
            ),
            (
                "import * as m from // mapped\n  \"@/first\";\nuse(m);",
                "@/first whole",
            ),
            (
                "import * as m from /* a */ \"@/first\";\r\nm.go();",
                "@/first",
            ),
            (
                "const m = require<First>(\"@/first\");\nuse(m);",
                "@/first whole",
            ),
            ("export * from \"@/first\";", "@/first offered"),
            ("export * as m from \"@/first\";", "@/first whole offered"),
            ("import f = require(\"@/first\");\nuse(f);", "@/first whole"),
            ("import { go } from \"./first\";", ""),
            ("describe(\"first\", run);", ""),
        ] {
            assert_eq!(found("a.ts", text).join("|"), expected, "{text}");
        }
    }
}
