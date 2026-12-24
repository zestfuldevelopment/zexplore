//! Files that no parser here reads, such as `.js`, `.vue` or `.pyx` (EXP-COV-002).
//!
//! Such a file can hand a whole module to a function and write none of its names:
//! `register(require("./plugins"))`. Only the path of the module says so. If the path is computed,
//! or the loader has another name, the file may load any module. Nothing can be seen in a compiled
//! or compressed file.
use crate::records::{decoded, module_name, without_end, written_parts};
use std::collections::BTreeSet;
use zexplore_syntax::facts::Language;

/// The modules to look for, by the last part of the path that imports them.
pub struct Paths {
    language: Language,
    names: BTreeSet<String>,
    /// Whether one of them is the `index` of a folder, so that `..` can mean it.
    has_index: bool,
}

impl Paths {
    pub fn new(language: Language, files: &BTreeSet<String>) -> Paths {
        let is_index = |path: &String| {
            let name = path.rsplit('/').next().unwrap_or(path);
            name.starts_with("index.") || name.starts_with("__init__.")
        };
        Paths {
            language,
            names: files.iter().map(|path| module_name(path)).collect(),
            has_index: files.iter().any(is_index),
        }
    }

    /// Whether the file imports one of the modules and may take more from it than members by their
    /// names. What is not sure counts.
    pub fn may_be_passed_on(&self, bytes: &[u8]) -> bool {
        // UTF-16 has a zero beside each ASCII letter, and a line can end with two characters.
        let is_letter = |b: &u8| !matches!(b, 0 | b'\r');
        let letters: Vec<u8> = bytes.iter().copied().filter(is_letter).collect();
        let text = String::from_utf8_lossy(&letters);
        let may_be = |text: &str| match self.language {
            Language::Python => may_load_any(text, &PYTHON) || self.in_python(text),
            _ => may_load_any(text, &JAVASCRIPT) || self.in_javascript(text),
        };
        may_be(&text) || text.contains('\\') && may_be(&decoded(&letters))
    }

    /// Whether a string is a path to one of the modules, and more than names are taken from it.
    fn in_javascript(&self, text: &str) -> bool {
        let is_quote = |c: char| matches!(c, '"' | '\'' | '`');
        let ends = text.match_indices(is_quote);
        ends.into_iter().any(|(end, quote)| {
            // The text up to the same sign before it, whether or not a string starts there. A path
            // can have a space or another quotation mark in it.
            let Some(start) = text[..end].rfind(quote) else {
                return false;
            };
            let path = &text[start + 1..end];
            let own = without_end(path);
            let last = own.rsplit('/').next().unwrap_or(own);
            let is_folder = self.has_index && !own.is_empty() && matches!(last, "" | "." | "..");
            // A string of dots is often another path. It is a module right after an import.
            let is_import = |before: &str| {
                let before = before.trim_end();
                let call = before.strip_suffix('(').map_or(before, str::trim_end);
                // A comment can stand before the path.
                let line = call.rsplit('\n').next().unwrap_or(call);
                if call.ends_with("*/") || line.contains("//") {
                    return true;
                }
                ["from", "import", "require"]
                    .iter()
                    .any(|word| call.ends_with(word))
            };
            let before = &text[..start];
            (is_folder && is_import(before)
                || written_parts(path).any(|part| self.names.contains(&part)))
                && !takes_names(before, &text[end + 1..])
        })
    }

    /// Whether an import has the module, other than `from module import name`.
    fn in_python(&self, text: &str) -> bool {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut names = self.names.iter().filter(|name| !name.is_empty());
        // `from . import *` and `from .. import module` write a package only as dots.
        let is_dots = |text: &str| {
            let from = text.split("from").skip(1);
            from.map(str::trim_start).any(|rest| {
                let after = rest.trim_start_matches('.');
                after.len() < rest.len() && takes_all(after)
            })
        };
        // What gives a module by the text of its name can stand anywhere in the file.
        let has_loader = [
            "import_module",
            "__import__",
            "modules",
            "runpy",
            "importlib",
        ]
        .iter()
        .any(|word| text.contains(word));
        self.has_index && (is_dots(text) || has_loader)
            || names.any(|name| {
                text.match_indices(name.as_str()).any(|(at, _)| {
                    let (before, after) = (&text[..at], &text[at + name.len()..]);
                    if before.ends_with(is_word) || after.starts_with(is_word) {
                        return false;
                    }
                    // The rest of the line, or of the brackets, that `import` begins.
                    let since = before.rfind("import").map(|at| &before[at..]);
                    // `@import` in a style sheet takes no module.
                    let since =
                        since.filter(|since| !before[..before.len() - since.len()].ends_with('@'));
                    let is_imported = since.is_some_and(|since| {
                        let lines = since.split('\n');
                        let code = lines.map(|line| line.split('#').next().unwrap_or(line));
                        let since = code.collect::<Vec<_>>().join("\n");
                        let is_open = since.contains('(') && !since.contains(')');
                        is_open || !since.replace("\\\n", " ").contains('\n')
                    });
                    // `package.module`, other than in `from package.module import name`.
                    let is_member = before.ends_with('.')
                        && !after.trim_start().starts_with("import")
                        && !after.starts_with('.');
                    has_loader
                        || is_imported
                        || is_member
                        || takes_all(after.trim_start_matches(|c| is_word(c) || c == '.'))
                })
            })
    }
}

/// What loads a module whose path is written as a string. The last character opens the argument.
struct Loaders {
    /// They load what they get.
    by_path: &'static [(&'static str, char)],
    /// They give something that loads any module, whatever stands beside them.
    any: &'static [&'static str],
}

const JAVASCRIPT: Loaders = Loaders {
    by_path: &[("import", '('), ("require", '(')],
    any: &["createRequire", "importScripts"],
};
const PYTHON: Loaders = Loaders {
    by_path: &[
        ("import_module", '('),
        ("__import__", '('),
        ("sys.modules", '['),
        ("sys.modules.get", '('),
    ],
    any: &["runpy", "module_from_spec", "from sys import modules"],
};

/// Whether the text has a load of a path that is not one written string, or keeps a loader under
/// another name.
fn may_load_any(text: &str, loaders: &Loaders) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
    let by_path = loaders.by_path.iter().any(|(word, open)| {
        text.match_indices(word).any(|(at, _)| {
            let (before, after) = (&text[..at], &text[at + word.len()..]);
            let is_part = before.ends_with(|c| is_name(c) && (c != '.' || !word.contains('.')))
                && !before.ends_with("importlib.")
                || after.starts_with(is_name);
            if is_part {
                return false;
            }
            match skip(after).strip_prefix(*open) {
                Some(argument) => !starts_with_string(skip(argument)),
                // `import` alone is a statement, and any other loader alone is a value there.
                None => {
                    let before = before.strip_suffix("importlib.").unwrap_or(before);
                    *word != "import" && is_value(before, after)
                }
            }
        })
    });
    by_path || loaders.any.iter().any(|word| text.contains(word))
}

/// The text without the white space and the comments before it.
fn skip(text: &str) -> &str {
    let mut text = text.trim_start();
    loop {
        let rest = match text {
            _ if text.starts_with("/*") => text.split_once("*/"),
            _ if text.starts_with("//") || text.starts_with('#') => text.split_once('\n'),
            _ => return text,
        };
        let Some((_, rest)) = rest else { return "" };
        text = rest.trim_start();
    }
}

/// Whether the argument is one string without parts that are put in when it runs.
fn starts_with_string(text: &str) -> bool {
    let Some(quote) = text.chars().next().filter(|c| "\"'`".contains(*c)) else {
        return false;
    };
    let Some((path, rest)) = text[1..].split_once(quote) else {
        return false;
    };
    !(quote == '`' && path.contains("${")) && skip(rest).starts_with([')', ']', ','])
}

/// Whether a name stands where a value is kept or given on, and not in a sentence.
fn is_value(before: &str, after: &str) -> bool {
    let after = after.trim_start_matches([' ', '\t']);
    before
        .trim_end()
        .ends_with(['=', '(', ',', ':', '[', '{', '?'])
        && (after.is_empty() || after.starts_with([';', '\n', ')', ',', ']', '}', ':', '|']))
        || before.trim_end().ends_with(" import") && after.starts_with("as ")
}

/// Whether `import *` comes next.
fn takes_all(after: &str) -> bool {
    let rest = after.trim_start().strip_prefix("import");
    rest.is_some_and(|rest| {
        rest.trim_start_matches(['(', ' ', '\t', '\\', '\n'])
            .starts_with('*')
    })
}

/// Whether only members with a written name are taken from the module whose path lies between the
/// two texts: `import { a } from ".."`, `import a from ".."`, `const { a } = require("..")` or
/// `require("..").a`.
fn takes_names(before: &str, after: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    // What stands before the names in braces, if nothing else is in them.
    let before_names = |text: &str| -> Option<String> {
        let text = text.trim_end().strip_suffix('}')?;
        let (before, names) = text.rsplit_once('{')?;
        let is_whole = names.contains("...") || names.contains(['}', '[', '/', '=']);
        (!is_whole).then(|| before.trim_end().to_owned())
    };
    let last_word = |text: &str| {
        let start = text.trim_end_matches(is_name).len();
        text[start..].to_owned()
    };
    let before = before.trim_end();
    if let Some(import) = before.strip_suffix("from") {
        let import = import.trim_end();
        let rest = before_names(import).unwrap_or_else(|| import.to_owned());
        let had_names = rest.len() < import.len();
        let rest = rest.trim_end_matches(',').trim_end();
        if had_names && matches!(&*last_word(rest), "import" | "export" | "type") {
            return true;
        }
        // The default export has a name of its own.
        let own = last_word(rest);
        let word = last_word(rest[..rest.len() - own.len()].trim_end());
        return !own.is_empty() && matches!(&*word, "import" | "type");
    }
    let Some(call) = before.strip_suffix('(').map(str::trim_end) else {
        return false;
    };
    let after = after.trim_start().strip_prefix(')');
    let Some(after) = after.map(str::trim_start) else {
        return false;
    };
    let word = last_word(call);
    if !matches!(&*word, "require" | "import") {
        return false;
    }
    let reads_member = after.starts_with('.') || after.starts_with("?.");
    let member = after.trim_start_matches(['?', '.']);
    if word == "require" && reads_member && member.starts_with(is_name) {
        return true;
    }
    // Another part of the expression can take it whole.
    let ends = after.is_empty()
        || after.starts_with([';', '\n', ')', '}'])
        || is_name(after.chars().next().unwrap_or(' '));
    let call = call[..call.len() - word.len()].trim_end();
    let call = call.strip_suffix("await").unwrap_or(call).trim_end();
    let names = call.strip_suffix('=').and_then(before_names);
    ends && names.is_some_and(|before| matches!(&*last_word(&before), "const" | "let" | "var"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(language: Language, files: &[&str]) -> Paths {
        Paths::new(language, &files.iter().map(|f| f.to_string()).collect())
    }

    #[test]
    fn exp_cov_002_a_script_passes_a_module_on_unless_it_takes_names() {
        let plugins = paths(Language::TypeScript, &["src/plugins.ts"]);
        for (text, expected) in [
            ("register(require(\"./plugins\"));", true),
            ("register(require('../src/plugins.js'));", true),
            ("const p = require(\"./plugins\");\nregister(p);", true),
            ("import * as p from \"./plugins\";\nregister(p);", true),
            ("export * from \"./plugins\";", true),
            ("export * as p from \"./plugins\";", true),
            ("import(\"./plugins\").then(register);", true),
            ("import(\"./plugins\").then((p) => p.load());", true),
            ("const { load, ...rest } = require(\"./plugins\");", true),
            ("const { load } = register(require(\"./plugins\"));", true),
            ("const { load } = require(\"./plugins\"), all = 1;", true),
            ("register({ load } = require(\"./plugins\"));", true),
            ("load(\"./pl\\u0075gins\");", true),
            ("module.exports = require(\"../my app/plugins\");", true),
            ("module.exports = require(\"../a's app/plugins.js\");", true),
            ("export * from './plugins.js?v=2';", true),
            ("export * from './plugins.js?v=2#x';", true),
            ("export * from '#own/src/plugins';", true),
            ("export * from '#own/src/plugins?x';", true),
            ("export * from '#plugins';", true),
            ("export * from '#own/src/plugin';", false),
            ("export * from '#';", false),
            ("export * from '?plugins';", false),
            ("export * from '#?plugins';", false),
            ("const { load } = require(\"../my app/plugins\");", false),
            ("jest.mock(\"./plugins\", { load });", true),
            (
                "import { load } from \"./other\";\nregister(\"@/plugins\");",
                true,
            ),
            (
                "import { load } from \"./plugins\";\nregister(load);",
                false,
            ),
            (
                "import {\n  load,\n  save as keep,\n} from './plugins.js';",
                false,
            ),
            ("import type { Load } from \"./plugins\";", false),
            ("import main, { load } from \"./plugins\";", false),
            ("import main from \"./plugins\";", false),
            ("export { load } from \"./plugins\";", false),
            ("const { load } = require(\"./plugins\");", false),
            ("const { load } = await import(\"./plugins\");", false),
            ("require(\"./plugins\").load();", false),
            ("import * as p from \"./plugin\";", false),
            (
                "// All the plugins are here.\nregister(\"my plugins\");",
                false,
            ),
            ("import * as p from \"..\";", false),
            ("register(require(process.argv[2]));", true),
            ("register(require(`./${name}`));", true),
            ("register(require(\"./plug\" + name));", true),
            ("export const p = await import(\n  name\n);", true),
            ("export const p = await import(/* any */ name);", true),
            ("const load = require;\nregister(load(name));", true),
            ("run({ require, name });", true),
            ("const load = require\r\nregister(load(name))", true),
            (
                "import { createRequire as make } from \"node:module\";\nregister(make(url)(name));",
                true,
            ),
            ("register(require(\"./other\"));", false),
            ("register(require(/* all */ \"./other\"));", false),
            ("const p = await import(\"./other\", options);", false),
            ("// We require that, and import (rarely) more.", true),
            ("// We require that, and import more.", false),
            ("require.resolve(name);\nmy.require(name);", false),
        ] {
            assert_eq!(
                plugins.may_be_passed_on(text.as_bytes()),
                expected,
                "{text}"
            );
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert_eq!(plugins.may_be_passed_on(&wide), expected, "wide {text}");
        }
        let index = paths(Language::TypeScript, &["src/plugins/index.ts"]);
        for path in ["..", ".", "./", "../plugins", "../plugins/index.js"] {
            let text = format!("register(require(\"{path}\"));");
            assert!(index.may_be_passed_on(text.as_bytes()), "{path}");
        }
        assert!(!index.may_be_passed_on(b"join(here, \"..\");"));
        for text in [
            "import * as p from // all\n  \"..\";",
            "register(require(/* all */ \"..\"));",
            "register(require( // all\r\n  \"..\"));",
        ] {
            assert!(index.may_be_passed_on(text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn exp_cov_002_an_extension_module_passes_a_module_on_unless_it_takes_names() {
        let plugins = paths(Language::Python, &["app/plugins.py"]);
        for (text, expected) in [
            ("from app import plugins\nregister(plugins)\n", true),
            ("import app.plugins as p\nregister(p)\n", true),
            ("from app import (\n    other,\n    plugins,\n)\n", true),
            ("from app import other, \\\n    plugins\n", true),
            (
                "from app import other, \\\r\n    plugins\r\nregister(plugins)\r\n",
                true,
            ),
            (
                "from app import ( # ) all\n    other,\n    plugins)\n",
                true,
            ),
            (
                "import sys\nm = sys.modules[\"app.plugins\"]\nregister(m)\n",
                true,
            ),
            (
                "import sys\nregister(sys.modules[\n    \"app.plugins\"\n])\n",
                true,
            ),
            ("register(__import__(\n  'app.plugins'))\n", true),
            ("from .plugins import *\n", true),
            ("register(importlib.import_module(\"app.plugins\"))\n", true),
            (
                "register(importlib.import_module(\n    \"app.plugins\"))\n",
                true,
            ),
            ("import app\nregister(app.plugins)\n", true),
            ("import app\napp.plugins.load()\n", false),
            ("from app.plugins import load\nregister(load)\n", false),
            ("from app.plugins import (load, save)\n", false),
            ("import app.plugins_old\n", false),
            ("@import url(\"plugins.css\");\n", false),
            ("register(import_module(name))\n", true),
            ("register(importlib.import_module(f\"app.{name}\"))\n", true),
            ("register(__import__(name))\n", true),
            ("register(sys.modules[name])\n", true),
            ("register(sys.modules.get(name))\n", true),
            (
                "load = importlib.import_module\nregister(load(name))\n",
                true,
            ),
            (
                "from importlib import import_module as load\nregister(load(name))\n",
                true,
            ),
            ("load = import_module\r\nregister(load(name))\r\n", true),
            ("register(import_module(\"app.other\"))\n", false),
            ("register(sys.modules[__name__])\n", true),
            // A licence.
            (
                "offer to sell, import, and otherwise transfer\nthe plugins\n",
                false,
            ),
        ] {
            assert_eq!(
                plugins.may_be_passed_on(text.as_bytes()),
                expected,
                "{text}"
            );
        }
        let package = paths(Language::Python, &["app/__init__.py"]);
        assert!(package.may_be_passed_on(b"from . import *\n"));
        assert!(!package.may_be_passed_on(b"from . import load\n"));
    }
}
