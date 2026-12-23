//! A module that is passed on whole takes every symbol it exports with it (ZEXP-107).

use super::records::resolved;
use super::*;

/// What an answer about `load` lists as open, for a project of `files`.
fn open_places(files: &[(&str, &str)]) -> Vec<String> {
    let project = resolved("passed-on", files);
    let result = project.ask(in_file("load", files[0].0));
    let (places, _) = unresolved(&result);
    assert_eq!(
        result.status == Status::Complete,
        places.is_empty(),
        "{places:?}"
    );
    places
}

#[test]
fn exp_cov_002_a_module_that_is_passed_on_takes_its_symbols_with_it() {
    // `load` and `save` are similarly named. The open call names neither.
    let module = "export function load() {}\nexport function save() {}\n";
    let index = "export * from './plugins';\n";
    let run = "export function run(o: any) { o.go(); }\n";
    let ns = "import * as ns from './plugins';\n";
    let through = "import * as ns from './index';\n";
    let typescript = [
        // Only names are taken from it.
        ("known", format!("{ns}ns.save();\n"), false),
        // The symbol itself is passed on: the open call counts against it already.
        (
            "itself",
            "import { load } from './plugins';\nregister(load);\n".into(),
            true,
        ),
        (
            "values",
            format!("{ns}for (const f of Object.values(ns)) f();\n"),
            true,
        ),
        ("argument", format!("{ns}register(ns);\n"), true),
        (
            "spread",
            format!("{ns}export const all = {{ ...ns }};\n"),
            true,
        ),
        ("rest", format!("{ns}const {{ ...rest }} = ns;\n"), true),
        ("export", format!("{ns}export {{ ns }};\n"), true),
        ("re-exported", format!("{through}register(ns);\n"), true),
        (
            "require",
            "import ns = require('./plugins');\nregister(ns);\n".into(),
            true,
        ),
        // `require` as a call, which the resolver does not bind.
        (
            "required member",
            "require('./plugins').save();\n".into(),
            false,
        ),
        (
            "required names",
            "const { save } = require('./plugins');\nsave();\n".into(),
            false,
        ),
        (
            "required only to run",
            "require('./plugins');\n".into(),
            false,
        ),
        (
            "required whole",
            "const ns = require('./plugins');\nregister(ns);\n".into(),
            true,
        ),
        (
            "required rest",
            "const { ...rest } = require('./plugins');\n".into(),
            true,
        ),
        (
            "dynamic",
            "export async function all() { register(await import('./plugins')); }\n".into(),
            true,
        ),
    ];
    let mut wrong = vec![];
    for (name, main, is_open) in typescript {
        let main = format!("{main}{run}");
        let files = [
            ("plugins.ts", module),
            ("index.ts", index),
            ("main.ts", main.as_str()),
        ];
        if open_places(&files).is_empty() == is_open {
            wrong.push(format!("typescript {name}"));
        }
    }

    // `export * as ns` offers the module under a name of its own.
    let barrel = "export * as ns from './plugins';\n";
    for (name, main) in [
        (
            "named namespace",
            "import { ns } from './index';\nregister(ns);\n",
        ),
        (
            "holder of a namespace",
            "import * as all from './index';\nregister(all);\n",
        ),
    ] {
        let main = format!("{main}{run}");
        let files = [
            (
                "plugins.ts",
                "export function load() {}\nexport function save() {}\n",
            ),
            ("index.ts", barrel),
            ("main.ts", main.as_str()),
        ];
        if open_places(&files).is_empty() {
            wrong.push(format!("typescript {name}"));
        }
    }

    let module = "def load():\n    pass\n\ndef save():\n    pass\n";
    let run = "def run(o):\n    o.go()\n";
    let python = [
        ("known", "from pkg import plugins\nplugins.save()\n", false),
        (
            "itself",
            "from pkg.plugins import load\nregister(load)\n",
            true,
        ),
        (
            "argument",
            "from pkg import plugins\nregister(plugins)\n",
            true,
        ),
        (
            "vars",
            "from pkg import plugins\nfor f in vars(plugins).values():\n    f()\n",
            true,
        ),
        (
            "dict",
            "from pkg import plugins\nregister(plugins.__dict__)\n",
            true,
        ),
        (
            "dotted",
            "import pkg.plugins\nregister(pkg.plugins)\n",
            true,
        ),
        ("renamed", "import pkg.plugins as p\nregister(p)\n", true),
        (
            "relative",
            "from . import plugins\nregister(plugins)\n",
            true,
        ),
        // The package has the module as an attribute.
        ("package", "import pkg.plugins\nregister(pkg)\n", true),
    ];
    for (name, main, is_open) in python {
        let main = format!("{main}{run}");
        let files = [
            ("pkg/plugins.py", module),
            ("pkg/__init__.py", ""),
            ("pkg/main.py", main.as_str()),
        ];
        if open_places(&files).is_empty() == is_open {
            wrong.push(format!("python {name}"));
        }
    }
    // A question limited to a folder: a file outside it passes the module on.
    let main = "import * as ns from '../app/plugins';\nregister(ns);\n";
    let run = "export function run(o: any) { o.go(); }\n";
    let module = "export function load() {}\nexport function save() {}\n";
    let files = [
        ("app/plugins.ts", module),
        ("app/run.ts", run),
        ("lib/main.ts", main),
    ];
    let project = resolved("passed-on", &files);
    let question = in_file("load", "app/plugins.ts");
    let in_folder = project.ask(with(question, "scope", json!(["app"])));
    if unresolved(&in_folder).0.is_empty() {
        wrong.push("typescript outside the folder".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
