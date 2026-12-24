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
        // A name that stands for a namespace which another name stands for.
        (
            "aliased",
            "import * as ns from './plugins';\nimport all = ns;\nregister(all);\n".into(),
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
        (
            "dotted known",
            "import pkg.plugins\npkg.plugins.save()\n",
            false,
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
    // Bare names that stand for a module by a namespace of the file and by a star import. Not
    // covered: `import A = N.M` has no site at `M`, so passing `A` on goes unseen.
    let inner = "export namespace Inner { export function load() {} }\n";
    let main = "namespace N { export function load() {} }\nregister(N);\n\
                export function run(o: any) { o.go(); }\n";
    if open_places(&[("main.ts", main)]).is_empty() {
        wrong.push("typescript a namespace of the file".into());
    }
    let files = [
        ("plugins.ts", inner),
        ("index.ts", "export * from './plugins';\n"),
        (
            "main.ts",
            "import * as all from './index';\nexport * from './index';\nregister(all.Inner);\n\
             export function run(o: any) { o.go(); }\n",
        ),
    ];
    if open_places(&files).is_empty() {
        wrong.push("typescript a namespace of another module".into());
    }
    let files = [
        ("pkg/plugins.py", "def load():\n    pass\n"),
        ("pkg/__init__.py", "from . import plugins\n"),
        (
            "pkg/main.py",
            "from pkg import *\nregister(plugins)\ndef run(o):\n    o.go()\n",
        ),
    ];
    if open_places(&files).is_empty() {
        wrong.push("python through a star import".into());
    }
    // Other names that reach a module: an alias of a namespace, of a module's namespace and of a
    // function in one, a global that a function imports, and a namespace of a script.
    let inner = "export namespace Inner { export function load() {} }\n";
    let function = "export function load() {}\n";
    let run = "export function run(o: any) { o.go(); }\n";
    let nested = "namespace N { export namespace M { export function load() {} } }\n";
    for (name, subject, main) in [
        (
            "an alias of a namespace",
            nested,
            "import A = N.M;\nregister(A);\n",
        ),
        (
            "an alias of a module's namespace",
            inner,
            "import * as t from './subject';\nimport A = t.Inner;\nregister(A);\n",
        ),
        (
            "an alias of a function",
            function,
            "import * as t from './subject';\nimport A = t.load;\nregister(A);\n",
        ),
    ] {
        let main = format!("{main}{run}");
        let open = match name {
            "an alias of a namespace" => {
                let main = format!("{subject}{main}");
                open_places(&[("subject.ts", main.as_str())])
            }
            _ => open_places(&[("subject.ts", subject), ("main.ts", main.as_str())]),
        };
        if open.is_empty() {
            wrong.push(format!("typescript {name}"));
        }
    }
    let load = "def load():\n    pass\n";
    for import in ["import plugins", "from pkg import plugins"] {
        let main = format!(
            "def setup():\n    global plugins\n    {import}\nregister(plugins)\n\
             def run(o):\n    o.go()\n"
        );
        let plugins = match import {
            "import plugins" => "plugins.py",
            _ => "pkg/plugins.py",
        };
        let files = [(plugins, load), ("pkg/__init__.py", ""), ("main.py", &main)];
        if open_places(&files).is_empty() {
            wrong.push(format!("python global {import}"));
        }
    }
    for (name, script, main) in [
        (
            "a global namespace",
            "namespace N { export function load() {} }\n",
            "register(N);\n",
        ),
        ("a member of a global namespace", nested, "register(N.M);\n"),
        (
            "a declared global namespace",
            "declare global { namespace N { function load(): void } }\nexport {};\n",
            "register(N);\n",
        ),
    ] {
        let main = format!("{main}function run(o: any) {{ o.go(); }}\n");
        if open_places(&[("a.ts", script), ("b.ts", &main)]).is_empty() {
            wrong.push(format!("typescript {name}"));
        }
    }
    // A name for one of two modules, taken into another module and passed on there.
    for name in ["m", "m as other"] {
        let mid = format!("from pkg import {name}\n");
        let either = "try:\n    import a as m\nexcept ImportError:\n    import b as m\n";
        let files = [
            ("a.py", load),
            ("b.py", load),
            ("pkg.py", either),
            ("mid.py", &mid),
            (
                "main.py",
                "import mid\nregister(mid)\ndef run(o):\n    o.go()\n",
            ),
        ];
        if open_places(&files).is_empty() {
            wrong.push(format!("python from pkg import {name}, one of two modules"));
        }
    }
    // A module that is only one of the candidates of a name.
    let either = "try:\n    import a as m\nexcept ImportError:\n    import b as m\nregister(m)\n";
    let main = format!("{either}def run(o):\n    o.go()\n");
    for subject in ["a.py", "b.py"] {
        let other = if subject == "a.py" { "b.py" } else { "a.py" };
        let files = [
            (subject, "def load():\n    pass\n"),
            (other, "def load():\n    pass\n"),
            ("main.py", main.as_str()),
        ];
        if open_places(&files).is_empty() {
            wrong.push(format!("python a candidate, {subject}"));
        }
    }
    // A member of a name for two modules, of which one has it.
    let load = "def load():\n    pass\n";
    let either =
        "try:\n    import app.second as m\nexcept ImportError:\n    import app.twin as m\n";
    for (name, subject, first, main) in [
        (
            "the member",
            "app/first.py",
            load,
            "for f in vars(m.ALL).values():\n    f()\n",
        ),
        (
            "a member of the member",
            "app/inner.py",
            "import app.inner as inner\n",
            "register(m.ALL.inner)\n",
        ),
    ] {
        let main = format!("{either}{main}def run(o):\n    o.go()\n");
        let other = if subject == "app/first.py" {
            ("app/inner.py", load)
        } else {
            ("app/first.py", first)
        };
        let files = [
            (subject, load),
            other,
            ("app/second.py", "import app.first as ALL\n"),
            ("app/twin.py", load),
            ("app/third.py", main.as_str()),
        ];
        if open_places(&files).is_empty() {
            wrong.push(format!("python {name} of one of two modules"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The reasons of an answer about `subject`, asked only about `app`, where `lib` loads modules,
/// and the places and number of its `computed_load` reason.
fn with_a_load(subject: &str, language: &str, outside: &str) -> (Vec<String>, usize, u64) {
    let (module, run) = match language {
        "ts" => (
            format!("export function {subject}() {{}}\nexport function save() {{}}\n"),
            "export function run(o: any) { o.go(); }\n",
        ),
        _ => (
            format!("def {subject}():\n    pass\n\ndef save():\n    pass\n"),
            "def run(o):\n    o.go()\n",
        ),
    };
    let [plugins, user, main] =
        ["app/plugins", "app/run", "lib/main"].map(|path| format!("{path}.{language}"));
    let files = [
        (plugins.as_str(), module.as_str()),
        (user.as_str(), run),
        (main.as_str(), outside),
    ];
    let project = resolved("computed-load", &files);
    let question = with(in_file(subject, &plugins), "scope", json!(["app"]));
    let result = project.ask(question);
    let reasons = &result.completeness.as_ref().expect("an answer").reasons;
    let load = reasons.iter().find_map(|gap| match gap {
        Gap::ComputedLoad { sites, total } => Some((sites.len(), *total)),
        _ => None,
    });
    let (listed, total) = load.unwrap_or_default();
    assert_eq!(result.status == Status::Complete, reasons.is_empty());
    (codes(&result), listed, total)
}

#[test]
fn exp_cov_002_a_module_that_is_loaded_by_a_computed_name_may_be_any_of_them() {
    let typescript = [
        ("statement", "require(name);\n", false),
        ("member", "require(name).save();\n", false),
        ("names", "const { save } = require(name);\nsave();\n", false),
        ("whole", "register(require(name));\n", true),
        ("kept", "const all = require(name);\n", true),
        ("rest", "const { ...rest } = require(name);\n", true),
        (
            "computed key",
            "const { [key]: f } = require(name);\n",
            true,
        ),
        ("then", "import(name).then(register);\n", true),
        (
            "a module out of it",
            "Object.values(require(name).sub);\n",
            true,
        ),
        ("further", "require(name).sub.save();\n", false),
        ("made", "new (require(name).Box)();\n", false),
        ("member kept", "const x = require(name).save;\n", true),
        (
            "a maker of require",
            "import { createRequire as make } from 'node:module';\n",
            true,
        ),
        (
            "a maker of require, called",
            "import * as m from 'module';\nm.createRequire(import.meta.url);\n",
            true,
        ),
        (
            "awaited names",
            "export async function all() { const { ToolExecutor } = await import(path); }\n",
            false,
        ),
        (
            "awaited whole",
            "export async function all() { const all = await import(`./${name}`); }\n",
            true,
        ),
    ];
    let python = [
        ("statement", "__import__(name)\n", false),
        (
            "member",
            "import importlib\nimportlib.import_module(name).save\n",
            false,
        ),
        (
            "member kept",
            "from importlib import import_module\nx = import_module(name).save\n",
            true,
        ),
        (
            "member called",
            "from importlib import import_module\nx = import_module(name).Box.make()\n",
            false,
        ),
        (
            "a module out of it",
            "from importlib import import_module\nvars(import_module(name).sub)\n",
            true,
        ),
        (
            "a dunder of it",
            "from importlib import import_module\nx = import_module(name).__version__\n",
            false,
        ),
        (
            "getattr",
            "from importlib import import_module\nx = getattr(import_module(name), 'save')\n",
            true,
        ),
        (
            "getattr called",
            "from importlib import import_module\ngetattr(import_module(name), 'save')()\n",
            false,
        ),
        (
            "getattr of any name",
            "from importlib import import_module\nx = getattr(import_module(name), other)\n",
            true,
        ),
        (
            "argument",
            "from importlib import import_module\nregister(import_module(name))\n",
            true,
        ),
        ("kept", "module = __import__(name)\n", true),
        (
            "from a spec",
            "from importlib.util import module_from_spec\nmodule = module_from_spec(spec)\n",
            true,
        ),
        (
            "table member",
            "import sys\nsys.modules[name].save()\n",
            false,
        ),
        (
            "table target",
            "import sys\nsys.modules[name] = other\n",
            false,
        ),
        ("table", "import sys\nregister(sys.modules[name])\n", true),
        (
            "table get",
            "import sys\nregister(sys.modules.get(name))\n",
            true,
        ),
        (
            "all of the table",
            "import sys\nfor m in sys.modules.values():\n    register(m)\n",
            true,
        ),
        (
            "table getter",
            "import sys\nfor m in map(sys.modules.__getitem__, names):\n    register(m)\n",
            true,
        ),
        ("table kept", "import sys\nmodules = sys.modules\n", true),
        ("table passed", "import sys\nregister(sys.modules)\n", true),
        (
            "table asked",
            "import sys\nfound = name in sys.modules\n",
            false,
        ),
        (
            "table of a renamed sys",
            "import sys as s\nregister(s.modules[name])\n",
            true,
        ),
        (
            "table renamed",
            "from sys import modules as loaded\nfor m in loaded.values():\n    register(m)\n",
            true,
        ),
        (
            "table from sys",
            "from sys import modules\nregister(modules[name])\n",
            true,
        ),
    ];
    let mut wrong = vec![];
    let cases = typescript.iter().map(|case| ("ts", case));
    for (language, (name, main, is_open)) in cases.chain(python.iter().map(|case| ("py", case))) {
        let (codes, listed, total) = with_a_load("load", language, main);
        // The load is outside the folder, so it is counted and not listed.
        let as_expected = match is_open {
            true => codes == ["computed_load", "unresolved_sites"] && (listed, total) == (0, 1),
            false => codes.is_empty(),
        };
        if !as_expected {
            wrong.push(format!("{language} {name}: {codes:?} {listed} of {total}"));
        }
    }
    // The one name that is taken is all that can be meant.
    let main = "export async function all() { const { ToolExecutor } = await import(path); }\n";
    if with_a_load("ToolExecutor", "ts", main).0 != ["unresolved_sites"] {
        wrong.push("the name that is taken".into());
    }
    // A written name that is read from a loaded module is open by that name.
    let python = [
        "import sys\nsys.modules[name].save()\n",
        "import sys\nsys.modules.get(name).save()\n",
        "from sys import modules\nmodules.pop(name).save()\n",
        "from importlib import import_module\nimport_module(name).save()\n",
        "from importlib import import_module\nx = import_module(name).save\n",
        "import importlib\nimportlib.import_module('app.plugins').save()\n",
        "__import__(name).save()\n",
        "from importlib import util\nutil.module_from_spec(spec).save()\n",
    ];
    let typescript = [
        "require(name).save();\n",
        "const { save } = require(name);\nsave();\n",
        "export async function all() { (await import(name)).save(); }\n",
    ];
    let read = python.iter().map(|code| ("py", *code));
    for (language, code) in read.chain(typescript.iter().map(|code| ("ts", *code))) {
        let module = match language {
            "py" => "def load():\n    pass\n\ndef save():\n    pass\n",
            _ => "export function load() {}\nexport function save() {}\n",
        };
        let [plugins, main] = ["plugins", "main"].map(|file| format!("app/{file}.{language}"));
        let files = [(plugins.as_str(), module), (main.as_str(), code)];
        let project = resolved("computed-load", &files);
        let answer = project.ask(in_file("save", &plugins));
        if answer.status == Status::Complete {
            wrong.push(format!("the name read by {code:?}"));
        }
    }
    // A load in one language says nothing of the modules of another.
    let files = [
        ("app/plugins.ts", "export function load() {}\n"),
        ("app/run.ts", "export function run(o: any) { o.go(); }\n"),
        (
            "lib/main.py",
            "from importlib import import_module\nregister(import_module(name))\n",
        ),
    ];
    let project = resolved("computed-load", &files);
    let question = with(in_file("load", "app/plugins.ts"), "scope", json!(["app"]));
    if project.ask(question).status != Status::Complete {
        wrong.push("a load in the other language".into());
    }
    // In the requested files the load is listed.
    let main = "from importlib import import_module\nregister(import_module(name))\n";
    let files = [
        ("app/plugins.py", "def load():\n    pass\n"),
        ("app/main.py", &format!("{main}def run(o):\n    o.go()\n")),
    ];
    let project = resolved("computed-load", &files);
    let result = project.ask(in_file("load", "app/plugins.py"));
    let listed = result.completeness.as_ref().and_then(|c| {
        c.reasons.iter().find_map(|gap| match gap {
            Gap::ComputedLoad { sites, total } => Some((sites.clone(), *total)),
            _ => None,
        })
    });
    let listed = listed.map(|(sites, total)| {
        let at = sites.iter().map(|s| (s.citation.path.clone(), s.at.line));
        (at.collect::<Vec<_>>(), total)
    });
    if listed != Some((vec![("app/main.py".to_owned(), 2)], 1)) {
        wrong.push(format!("the list in the requested files: {listed:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A load is cited like any other place: not from a file that is another one by now, and it is
/// not counted either.
#[test]
fn exp_fresh_004_a_load_in_a_file_that_changed_is_neither_cited_nor_counted() {
    let files = [
        ("app/plugins.py", "def load():\n    pass\n"),
        ("app/run.py", "def run(o):\n    o.go()\n"),
        (
            "app/loader.py",
            "from importlib import import_module\nregister(import_module(name))\n",
        ),
        (
            "lib/loader.py",
            "from importlib import import_module\nregister(import_module(name))\n",
        ),
    ];
    let total = |gaps: &[Gap]| {
        gaps.iter().find_map(|gap| match gap {
            Gap::ComputedLoad { sites, total } => Some((sites.len(), *total)),
            _ => None,
        })
    };
    let question = || with(in_file("load", "app/plugins.py"), "scope", json!(["app"]));

    let project = resolved("stale-load", &files);
    let request = project.accepted(question());
    // It changes after it was compared, so the citation is what finds out.
    let edit = || project.write("app/loader.py", "\n\n\n");
    let answered = project.engine.run(&request, Instant::now(), edit);
    let (_, _, gaps) = answered.ok().unwrap();
    assert_eq!(total(&gaps), Some((0, 1)), "{gaps:?}");
    let stale = |gap: &Gap| matches!(gap, Gap::StaleFiles { .. });
    assert!(gaps.iter().any(stale), "{gaps:?}");

    let project = resolved("stale-load-before", &files);
    project.write("app/loader.py", "\n");
    project.write("lib/loader.py", "\n");
    let result = project.ask(question());
    let reasons = result.completeness.expect("an answer").reasons;
    assert_eq!(total(&reasons), None, "{reasons:?}");
    assert!(reasons.iter().any(stale), "{reasons:?}");
}

/// A name read from what a loader gives stays open by that name, whatever the loader is called
/// there. What something else gives from outside stays outside.
#[test]
fn exp_cov_002_a_loader_is_known_by_what_its_name_is_bound_to() {
    let renamed = "from importlib import import_module as im\n";
    let cases: &[(&str, &str, bool)] = &[
        (
            "renamed",
            "from importlib import import_module as im\nim(name).save()\n",
            true,
        ),
        (
            "renamed, in a function",
            "def run(name):\n    from importlib import import_module as im\n    im(name).save()\n",
            true,
        ),
        (
            "renamed table",
            "from sys import modules as mods\nmods.get(name).save()\n",
            true,
        ),
        (
            "through another file",
            "from compat import im\nim(name).save()\n",
            true,
        ),
        (
            "through a star",
            "from compat import *\nim(name).save()\n",
            true,
        ),
        (
            "on the other file",
            "import compat\ncompat.im(name).save()\n",
            true,
        ),
        (
            "renamed runpy",
            "from runpy import run_module as r\nr(name).save()\n",
            true,
        ),
        (
            "a parameter that is a module",
            "import types\ndef run(m: types.ModuleType):\n    m.save()\n",
            true,
        ),
        (
            "getattr of a module",
            "import second\ngetattr(second, 'ALL').save()\n",
            true,
        ),
        (
            "getattr of a load",
            "from importlib import import_module\ngetattr(import_module(name), 'ALL').save()\n",
            true,
        ),
        (
            "further from a getattr",
            "import second\ngetattr(second, 'ALL').sub.save()\n",
            true,
        ),
        (
            "the type renamed",
            "from types import ModuleType as MT\ndef run(m: MT):\n    m.save()\n",
            true,
        ),
        (
            "a loader in capitals",
            "from importlib import import_module as IM\ndef run(name):\n    m = IM(name)\n    m.save()\n",
            true,
        ),
        (
            "one of the module's own names",
            "globals().get('a').save()\n",
            true,
        ),
        ("one that nobody uses", "print(1)\n", true),
        // What a function from outside gives may be a module of the project, whatever the
        // function is.
        (
            "another name from outside",
            "from os import path as im\nim(name).save()\n",
            true,
        ),
        (
            "another maker from outside",
            "from outside import make\nmake(name).save()\n",
            true,
        ),
    ];
    let module = "def load():\n    pass\n\ndef save():\n    pass\n";
    let mut wrong = vec![];
    for (name, code, is_open) in cases {
        let files = [
            ("a.py", module),
            ("second.py", "import a as ALL\n"),
            ("main.py", code),
            ("compat.py", renamed),
        ];
        // The renamed loader is an open place by itself, so only a case about it has the file.
        let has_loader = code.contains("compat") || name.contains("nobody uses");
        let files = &files[..if has_loader { 4 } else { 3 }];
        let project = resolved("renamed-loader", files);
        let answer = project.ask(in_file("save", "a.py"));
        if (answer.status != Status::Complete) != *is_open {
            wrong.push(format!("{name}: expected open = {is_open}"));
        }
        if name.contains("nobody uses") {
            assert_eq!(unresolved(&answer).0, ["compat.py:1:1"]);
        }
    }
    assert_eq!(wrong, [""; 0]);
}
