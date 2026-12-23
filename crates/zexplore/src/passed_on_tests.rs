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
        // `hasattr` gives a boolean, and `getattr` with a written name reads one member.
        (
            "hasattr",
            "from pkg import plugins\nhasattr(plugins, 'save')\n",
            false,
        ),
        (
            "getattr dunder",
            "from pkg import plugins\nfile = getattr(plugins, '__file__', None)\n",
            false,
        ),
        (
            "getattr read from",
            "from pkg import plugins\nprint(getattr(plugins, 'save').__name__)\n",
            false,
        ),
        (
            "getattr of the whole",
            "from pkg import plugins\nregister(getattr(plugins, '__dict__'))\n",
            true,
        ),
        // The member may be a module, and its name says nothing of what that one holds.
        (
            "getattr of a module",
            "import pkg.plugins\nregister(getattr(pkg, 'plugins'))\n",
            true,
        ),
        (
            "getattr redefined",
            "from other import getattr\nfrom pkg import plugins\ngetattr(plugins, '__file__')\n",
            true,
        ),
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
    // A module that another one holds, and forms that do not write the names they take.
    let module = "export function load() {}\nexport function save() {}\n";
    let run = "export function run(o: any) { o.go(); }\n";
    let barrel = "export * as inner from './plugins';\n";
    let through = "import * as ns from './index';\n";
    let ns = "import * as ns from './plugins';\n";
    let default = "import * as ns from './plugins';\nexport default ns;\n";
    let await_ = "const ns = await import('./plugins');\n";
    for (name, index, main, is_open) in [
        (
            "computed key",
            "",
            format!("{ns}const {{ [key]: f }} = ns;\nf();\n"),
            true,
        ),
        (
            "taken namespace",
            barrel,
            format!("{through}const {{ inner }} = ns;\nregister(inner);\n"),
            true,
        ),
        (
            "nested rest",
            barrel,
            format!("{through}const {{ inner: {{ ...rest }} }} = ns;\n"),
            true,
        ),
        (
            "default export",
            default,
            "import all from './index';\nregister(all);\n".into(),
            true,
        ),
        (
            "then",
            "",
            "import('./plugins').then(register);\n".into(),
            true,
        ),
        (
            "awaited",
            "",
            format!("export async function all() {{ {await_}register(ns); }}\n"),
            true,
        ),
    ] {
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

    // A module can pass itself on.
    for (name, itself, is_open) in [
        ("itself", "register(sys.modules[__name__])\n", true),
        (
            "itself by getattr",
            "getattr(sys.modules[__name__], 'x')\n",
            true,
        ),
        (
            "itself, one member",
            "sys.modules[__name__].save()\n",
            false,
        ),
    ] {
        let module =
            format!("import sys\ndef load():\n    pass\n\ndef save():\n    pass\n{itself}");
        let files = [
            ("plugins.py", module.as_str()),
            ("main.py", "def run(o):\n    o.go()\n"),
        ];
        if open_places(&files).is_empty() == is_open {
            wrong.push(format!("python {name}"));
        }
    }

    // A question limited to a folder: a file outside it passes the module on.
    for (name, language, main) in [
        (
            "namespace",
            "ts",
            "import * as ns from '../app/plugins';\nregister(ns);\n",
        ),
        ("then", "ts", "import('../app/plugins').then(register);\n"),
        (
            "awaited",
            "ts",
            "export async function all() { register(await import('../app/plugins')); }\n",
        ),
        ("require", "ts", "register(require('../app/plugins'));\n"),
        (
            "import_module",
            "py",
            "import importlib\nregister(importlib.import_module('app.plugins'))\n",
        ),
        (
            "sys.modules",
            "py",
            "import sys\nregister(sys.modules['app.plugins'])\n",
        ),
    ] {
        let (module, run) = match language {
            "ts" => (module, run),
            _ => (
                "def load():\n    pass\n\ndef save():\n    pass\n",
                "def run(o):\n    o.go()\n",
            ),
        };
        let [plugins, user, outside] =
            ["app/plugins", "app/run", "lib/main"].map(|path| format!("{path}.{language}"));
        let files = [
            (plugins.as_str(), module),
            (user.as_str(), run),
            (outside.as_str(), main),
        ];
        let project = resolved("passed-on", &files);
        let question = in_file("load", &plugins);
        let in_folder = project.ask(with(question.clone(), "scope", json!(["app"])));
        if unresolved(&in_folder).0.is_empty() {
            wrong.push(format!("{language} {name} outside the folder"));
        }
        if unresolved(&project.ask(question)).0.is_empty() {
            wrong.push(format!("{language} {name}, the whole repository"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
