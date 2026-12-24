//! What a library or the language holds under a name may be an object of the project
//! (EXP-COV-002, ZEXP-148). `A.load` and `B.loads` are similarly named. The parser cannot tell what
//! `app` in `from extlib import app` is, so `app.load()` leaves an answer about `load` open, and
//! one about `loads` stays complete.

use super::records::resolved;
use super::*;

const PYTHON: &str = "class A:\n    def load(self):\n        return 1\n\nclass B:\n    def loads(self):\n        return 2\n";
const TYPESCRIPT: &str =
    "export class A { load() { return 1; } }\nexport class B { loads() { return 2; } }\n";

/// What is wrong with the answers about both members, for a project with these files beside the
/// one that declares them.
fn wrong(extension: &str, files: &[(&str, &str)], is_open: bool) -> Option<String> {
    let first = format!("a.{extension}");
    let own = match extension {
        "py" => PYTHON,
        _ => TYPESCRIPT,
    };
    let mut all = vec![(first.as_str(), own)];
    all.extend(files);
    let project = resolved("held", &all);
    let is_complete = |name: &str| {
        let result = project.ask(in_file(name, &first));
        result.status == Status::Complete
    };
    let got = (is_complete("load"), is_complete("loads"));
    (got != (!is_open, true)).then(|| format!("complete: {got:?}, open = {is_open}: {files:?}"))
}

fn wrong_of(extension: &str, cases: &[&str], is_open: bool) -> Vec<String> {
    let main = format!("main.{extension}");
    let wrong = cases
        .iter()
        .filter_map(|text| wrong(extension, &[(&main, text)], is_open));
    wrong.collect()
}

#[test]
fn exp_cov_002_what_a_python_library_holds_may_be_an_object_of_the_project() {
    let mut wrong_ones = wrong_of(
        "py",
        &[
            "from extlib import app\napp.load()\n",
            "from extlib import app\ndef f():\n    app.load()\n",
            "from extlib import app\nrun(app.load)\n",
            "from extlib import app\nkept = app.load\n",
            "from extlib import app as own\nown.load()\n",
            "from extlib import App\nApp.load()\n",
            "from extlib import current\ncurrent.user.load()\n",
            "import extlib\nextlib.app.load()\n",
            "import extlib.state\nextlib.state.app.load()\n",
            "import extlib.state\nextlib.app.load()\n",
            "import extlib.state as s\ns.app.load()\n",
            "from extlib import *\napp.load()\n",
            "try:\n    from extlib import app\nexcept ImportError:\n    from json import app\napp.load()\n",
            "def f():\n    from extlib import app\n    app.load()\n",
        ],
        true,
    );
    // The project's own file only hands it on.
    let own = ("own.py", "from extlib import app\n");
    for text in [
        "from own import app\napp.load()\n",
        "import own\nown.app.load()\n",
    ] {
        wrong_ones.extend(wrong("py", &[own, ("main.py", text)], true));
    }
    // A module has no methods of a class, and Python's own libraries hold nothing of ours.
    wrong_ones.extend(wrong_of(
        "py",
        &[
            "import extlib\nextlib.load()\n",
            "import extlib as e\ne.load()\n",
            "import extlib.state\nextlib.state.load()\n",
            "import extlib.state\nimport extlib.other\nextlib.state.load()\nextlib.other.load()\n",
            "import extlib.state as s\ns.load()\n",
            "import sys\nsys.stdin.load()\n",
            "import os.path\nos.path.load()\n",
            "from os import path\npath.load()\n",
            "from datetime import datetime\ndatetime.load()\n",
            "from unittest import mock\nmock.sentinel.load()\n",
        ],
        false,
    ));
    assert!(wrong_ones.is_empty(), "{wrong_ones:#?}");
}

#[test]
fn exp_cov_002_what_a_typescript_library_or_the_global_object_holds_may_be_ours() {
    let mut wrong_ones = wrong_of(
        "ts",
        &[
            "import { app } from \"ext\";\napp.load();\n",
            "import app from \"ext\";\napp.load();\n",
            "import { app as own } from \"ext\";\nown.load();\n",
            "import { app } from \"ext\";\nexport const f = () => app.load;\n",
            "import { app } from \"ext\";\napp[\"load\"]();\n",
            "import { app } from \"ext\";\nconst { load } = app;\n",
            "import { current } from \"ext\";\ncurrent.user.load();\n",
            "import { current } from \"ext\";\ncurrent?.user?.load?.();\n",
            "import * as ext from \"ext\";\next.app.load();\n",
            "import { promises } from \"fs-extra\";\npromises.load();\n",
            "globalThis.app.load();\n",
            "global.app.load();\n",
            "window.app.load();\n",
            "self.app.load();\n",
            "window.window.app.load();\n",
            "document.body.load();\n",
            "window.document.activeElement.load();\n",
            "import { A } from \"./a\";\nglobalThis.app ??= new A();\nglobalThis.app.load();\n",
            "import type { A } from \"./a\";\ndeclare global { var app: A; }\nglobalThis.app.load();\n",
        ],
        true,
    );
    let own = ("own.ts", "export { app } from \"ext\";\n");
    let main = ("main.ts", "import { app } from \"./own\";\napp.load();\n");
    wrong_ones.extend(wrong("ts", &[own, main], true));
    wrong_ones.extend(wrong_of(
        "ts",
        &[
            "import * as ext from \"ext\";\next.load();\n",
            "console.load();\n",
            "window.console.load();\n",
            "process.stdout.load();\n",
            "document.load();\n",
            "import path from \"path\";\npath.load();\n",
            "import path from \"node:path\";\npath.posix.load();\n",
            "import * as fs from \"fs\";\nfs.promises.load();\n",
            "import { promises } from \"node:fs\";\npromises.load();\n",
            "import fs from \"fs/promises\";\nfs.load();\n",
        ],
        false,
    ));
    assert!(wrong_ones.is_empty(), "{wrong_ones:#?}");
}

/// Something that the project writes onto what is not its own is there for each use of the name,
/// whichever file writes it. Only the name is compared.
#[test]
fn exp_cov_002_what_the_project_writes_onto_something_from_outside_is_not_outside() {
    let mut wrong_ones = vec![];
    let used = [
        ("import sys\nsys.app.load()\n", "sys", "app"),
        ("from sys import app\napp.load()\n", "sys", "app"),
        ("import sys\nsys.app.user.load()\n", "sys", "app"),
        ("import json\njson.load()\n", "json", "load"),
        ("import extlib\nextlib.load()\n", "extlib", "load"),
        ("import extlib\nrun(extlib.load)\n", "extlib", "load"),
    ];
    for (user, module, name) in used {
        for write in [
            format!("import {module}\n{module}.{name} = made\n"),
            format!("import {module} as m\nm.{name} = made\n"),
            format!("import {module}\nsetattr({module}, \"{name}\", made)\n"),
            format!("def test(monkeypatch):\n    monkeypatch.setattr(\"{module}.{name}\", made)\n"),
            format!(
                "import {module}\ndef test(monkeypatch):\n    monkeypatch.setattr({module}, \"{name}\", made)\n"
            ),
            format!(
                "from unittest.mock import patch\n@patch(\"{module}.{name}\", made)\ndef test():\n    pass\n"
            ),
            format!(
                "from unittest import mock\ndef test():\n    with mock.patch(\"{module}.{name}\", new=made):\n        pass\n"
            ),
            format!(
                "from unittest import mock\nimport {module}\ndef test():\n    mock.patch.object({module}, \"{name}\", made).start()\n"
            ),
        ] {
            // In the same file, and in another one.
            let together = format!("{write}{user}");
            wrong_ones.extend(wrong("py", &[("main.py", &together)], true));
            let files = [("main.py", user), ("write.py", write.as_str())];
            wrong_ones.extend(wrong("py", &files, true));
        }
    }
    let typescript = [
        ("process.app.load();\n", "process.app = made;\n"),
        ("process.app.load();\n", "(process as any).app = made;\n"),
        (
            "process.app.load();\n",
            "Object.assign(process, { app: made });\n",
        ),
        (
            "process.app.load();\n",
            "Object.defineProperty(process, \"app\", { value: made });\n",
        ),
        ("console.load();\n", "console.load = made;\n"),
        ("process.load();\n", "vi.stubGlobal(\"process\", made);\n"),
        ("globalThis.load();\n", "globalThis.load = made;\n"),
        ("window.load();\n", "globalThis.load = made;\n"),
        (
            "import fs from \"fs\";\nfs.app.load();\n",
            "import fs from \"node:fs\";\nfs.app = made;\n",
        ),
        // The class itself is another one.
        (
            "new WebSocket(\"\").load();\n",
            "globalThis.WebSocket = made;\n",
        ),
        (
            "export function f() { const s = new WebSocket(\"\"); s.load(); }\n",
            "globalThis.WebSocket = made;\n",
        ),
        (
            "export function f(s: WebSocket) { s.load(); }\n",
            "globalThis.WebSocket = made;\n",
        ),
        (
            "import * as ext from \"ext\";\nnew ext.Box().load();\n",
            "ext.Box = made;\n",
        ),
        (
            "import { Box } from \"ext\";\nnew Box().load();\n",
            "import { Box } from \"ext\";\nBox.prototype.load = made;\n",
        ),
        ("new Map().load();\n", "Map.prototype.load = made;\n"),
    ];
    for (user, write) in typescript {
        wrong_ones.extend(wrong("ts", &[("main.ts", user), ("write.ts", write)], true));
        // The write of another name says nothing.
        let mut other = write.to_string();
        for (name, by) in [
            ("app", "other"),
            ("load", "other"),
            ("WebSocket", "Other"),
            (".Box", ".Other"),
            ("\"process\"", "\"other\""),
        ] {
            other = other.replace(name, by);
        }
        // A parameter typed `WebSocket` is open whatever is written, since ZEXP-138.
        let by_itself = user.contains("s: WebSocket");
        wrong_ones.extend(wrong(
            "ts",
            &[("main.ts", user), ("write.ts", &other)],
            by_itself,
        ));
    }
    // So the write that says nothing is shown with a type of the language.
    let typed = "export function f(s: Map<string, number>) { s.load(); }\n";
    for (write, is_open) in [
        ("globalThis.Map = made;\n", true),
        ("globalThis.Other = made;\n", false),
    ] {
        wrong_ones.extend(wrong(
            "ts",
            &[("main.ts", typed), ("write.ts", write)],
            is_open,
        ));
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}

/// A test that puts its own function in the place of an imported one. `fake` and `faked` are
/// similarly named. The bare name in the project's file runs `fake`, and only that a file writes a
/// member of that name shows it.
#[test]
fn exp_cov_002_a_name_that_is_written_onto_a_module_is_not_outside() {
    let users = [
        "from extlib import load\ndef run():\n    load()\n",
        "from extlib import load\nload()\n",
        "from extlib import *\nload()\n",
        "from json import load\ndef run():\n    load()\n",
        "from extlib import load\nkept = [load]\n",
        // Under another name.
        "from extlib import load as go\ngo()\n",
        "import extlib\nextlib.load()\n",
    ];
    let writes = [
        "main.load = fake",
        "setattr(main, \"load\", fake)",
        "extlib.load = fake",
        "setattr(extlib, \"load\", fake)",
    ];
    let mut wrong_ones = vec![];
    for user in users {
        for write in writes {
            let head = "import extlib\nfrom app import main\ndef fake():\n    return 1\ndef faked():\n    return 2\n";
            for (text, is_open) in [
                (format!("{head}{write}\n"), true),
                (format!("{head}{}\n", write.replace("load", "loads")), false),
            ] {
                let files = [
                    ("app/__init__.py", ""),
                    ("app/main.py", user),
                    ("test_main.py", text.as_str()),
                ];
                let project = resolved("written", &files);
                let is_complete = |name: &str| {
                    let result = project.ask(in_file(name, "test_main.py"));
                    result.status == Status::Complete
                };
                let got = (is_complete("fake"), is_complete("faked"));
                if got != (!is_open, true) {
                    wrong_ones.push(format!(
                        "complete: {got:?}, open = {is_open}: {user:?} {text:?}"
                    ));
                }
            }
        }
    }
    // An object of the project in the place of a builtin.
    let user = [("main.py", "open(p).load()\n")];
    let set = "import builtins\nbuiltins.open = made\n";
    wrong_ones.extend(wrong("py", &[user[0], ("write.py", set)], true));
    for write in [
        "from unittest.mock import patch\n@patch(\"main.open\", made)\ndef test():\n    pass\n",
        "from unittest.mock import patch\npatch.multiple(\"main\", open=made)\n",
        "def test(mocker):\n    mocker.patch(\"builtins.open\", made)\n",
        "import main\ndef test(mocker):\n    mocker.patch.object(main, \"open\", new=made)\n",
    ] {
        wrong_ones.extend(wrong("py", &[user[0], ("write.py", write)], true));
        let other = write.replace("open", "opened");
        wrong_ones.extend(wrong("py", &[user[0], ("write.py", &other)], false));
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}

/// A module that is replaced as a whole, or gets members whose names nobody can read, may have any
/// member. `fake` and `faked` are similarly named, and `fake` is what the member may be.
#[test]
fn exp_cov_002_a_module_that_is_rewritten_may_have_any_member() {
    let mut wrong_ones = vec![];
    let head = "import sys\nimport extlib\nimport extlib.sub as sub\nfrom app import main\nfrom unittest import mock\ndef fake():\n    return 1\n";
    let uses = [
        ("extlib", "import extlib\nextlib.load()\n"),
        ("extlib", "import extlib as e\ne.load()\n"),
        ("extlib", "from extlib import load\nload()\n"),
        ("extlib", "from extlib import load as go\ngo()\n"),
        ("extlib", "from extlib.sub import load\nload()\n"),
        ("sub", "from extlib.sub import load\nload()\n"),
        ("sub", "import extlib.sub\nextlib.sub.load()\n"),
        ("sub", "import extlib.sub as s\ns.load()\n"),
        ("sys", "import sys\nsys.load()\n"),
        ("main", "from extlib import load\nload()\n"),
        ("main", "import json\ndef run():\n    json.load()\n"),
    ];
    let mut ask = |user: &str, text: &str, is_open: bool| {
        let files = [
            ("app/__init__.py", ""),
            ("app/main.py", user),
            ("test_main.py", text),
        ];
        let project = resolved("rewritten", &files);
        let result = project.ask(in_file("fake", "test_main.py"));
        // The write can be an open place itself, as where it hands on `sys.modules`.
        let is_there = (unresolved(&result).0.iter()).any(|at| at.starts_with("app/main.py:"));
        if is_there != is_open || is_open && result.status == Status::Complete {
            let status = &result.status;
            wrong_ones.push(format!("{status:?}, open = {is_open}: {user:?} {text:?}"));
        }
    };
    for (module, user) in uses {
        let put = format!("{head}def put(name):\n    setattr({module}, name, fake)\n");
        ask(user, &put, true);
        // Another module, and the similarly named `extlibs`.
        let other = put.replace(&format!("setattr({module},"), "setattr(mock,");
        ask(user, &other, false);
    }
    // `class Fake` holds the function, which takes the place of the module.
    let held = "import sys\nfrom unittest import mock\ndef fake():\n    return 1\nclass Fake:\n    load = fake\n";
    for (write, other) in [
        (
            "sys.modules[\"extlib\"] = Fake",
            "sys.modules[\"extlibs\"] = Fake",
        ),
        (
            "def test(monkeypatch):\n    monkeypatch.setitem(sys.modules, \"extlib\", Fake)",
            "def test(monkeypatch):\n    monkeypatch.setitem(sys.modules, \"extlibs\", Fake)",
        ),
        (
            "@mock.patch.dict(sys.modules, {\"extlib\": Fake})\ndef test():\n    pass",
            "@mock.patch.dict(sys.modules, {\"extlibs\": Fake})\ndef test():\n    pass",
        ),
        (
            "@mock.patch.dict(\"sys.modules\", {\"extlib\": Fake})\ndef test():\n    pass",
            "@mock.patch.dict(\"sys.modules\", {\"extlibs\": Fake})\ndef test():\n    pass",
        ),
        // A path that nobody can read may be any but the file's own.
        ("sys.modules[key] = Fake", "sys.modules[__name__] = Fake"),
        (
            "@mock.patch.dict(sys.modules, {key: Fake})\ndef test():\n    pass",
            "@mock.patch.dict(sys.modules, {__name__: Fake})\ndef test():\n    pass",
        ),
        (
            "@mock.patch.dict(\"sys.modules\", {**kept})\ndef test():\n    pass",
            "@mock.patch.dict(\"others\", {**kept})\ndef test():\n    pass",
        ),
    ] {
        for (module, user) in &uses[..5] {
            assert_eq!(*module, "extlib");
            ask(user, &format!("{held}{write}\n"), true);
            ask(user, &format!("{held}{other}\n"), false);
        }
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}

/// The same in TypeScript, for an object of a library or of the language and for the global object.
#[test]
fn exp_cov_002_an_object_that_is_rewritten_in_typescript_may_have_any_member() {
    let mut wrong_ones = vec![];
    let globals = [
        "fetch();\n",
        "window.fetch();\n",
        "process.load();\n",
        "globalThis.process.stdout.load();\n",
        "new WebSocket(\"\").load();\n",
    ];
    let of_process = ["process.load();\n", "window.process.load();\n"];
    let of_a_module = [
        "import fs from \"fs\";\nfs.load();\n",
        "import * as fs from \"node:fs\";\nfs.load();\n",
        "import { load } from \"fs\";\nload();\n",
        "import { load as go } from \"fs\";\ngo();\n",
    ];
    let mut writes: Vec<(String, &[&str], &[&str])> = vec![];
    for object in ["window", "globalThis", "(window as any)", "window.window"] {
        writes.push((format!("{object}[key] = fake;"), &globals, &of_a_module));
    }
    for object in ["process", "(process as any)", "window.process"] {
        writes.push((format!("{object}[key] = fake;"), &of_process, &globals[..2]));
    }
    for write in [
        "Object.assign(window, { [key]: fake });",
        "Object.assign(window, { ...given, kept: fake });",
        "const kept = { fake };\nObject.assign(globalThis, kept);",
        "Object.defineProperty(window, key, { value: fake });",
        "[window[key]] = [fake];",
    ] {
        writes.push((write.into(), &globals, &of_a_module));
    }
    let write = "import fs from \"node:fs\";\nfs[key] = fake;";
    writes.push((write.into(), &of_a_module, &globals));
    for (write, opened, closed) in &writes {
        let users = opened.iter().map(|user| (user, true));
        for (user, is_open) in users.chain(closed.iter().map(|user| (user, false))) {
            let text = format!("export function fake() {{ return 1; }}\n{write}\n");
            let files = [("write.ts", text.as_str()), ("main.ts", user)];
            let project = resolved("rewritten-ts", &files);
            let result = project.ask(in_file("fake", "write.ts"));
            let is_there = unresolved(&result)
                .0
                .iter()
                .any(|at| at.starts_with("main.ts:"));
            if is_there != is_open || is_open && result.status == Status::Complete {
                let status = &result.status;
                wrong_ones.push(format!("{status:?}, open = {is_open}: {user:?} {write:?}"));
            }
        }
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}

/// The resolver drops a read of `self.x` where the class has no `x`, and a keyword of a call that it
/// cannot follow. An answer is right only because the search for the name in the source finds them
/// again. Whoever loosens that search has to record these uses first.
#[test]
fn exp_cov_002_the_search_for_names_finds_what_the_resolver_drops() {
    let own = "import dataclasses\n@dataclasses.dataclass\nclass A:\n    size: int = 1\n    sizes: int = 2\n";
    let mut wrong_ones = vec![];
    for (text, line) in [
        // On `self` and `cls`: an object of a class below, or beside in an object of both.
        (
            "class Top:\n    def go(self):\n        return self.size\nclass Low(Top, A):\n    pass\n",
            4,
        ),
        (
            "class Top:\n    def go(self):\n        run(self.size)\nclass Low(Top, A):\n    pass\n",
            4,
        ),
        (
            "class Top:\n    @classmethod\n    def go(cls):\n        return cls.size\nclass Low(Top, A):\n    pass\n",
            5,
        ),
        // Keywords.
        ("import dataclasses\ndataclasses.replace(a, size=3)\n", 3),
        ("import functools\nmake = functools.partial(A, size=3)\n", 3),
        ("make = A\ndef f():\n    make(size=3)\n", 4),
        ("def f(kind):\n    kind(size=3)\n", 3),
        (
            "class Low(A):\n    def __init__(self):\n        super().__init__(size=3)\n",
            4,
        ),
        ("def new(**given):\n    return A(**given)\nnew(size=3)\n", 4),
    ] {
        let text = format!("from a import A\n{text}");
        let project = resolved("dropped", &[("a.py", own), ("main.py", &text)]);
        let result = project.ask(in_file("size", "a.py"));
        let place = format!("main.py:{line}:");
        let answer = serde_json::to_value(&result).unwrap();
        let sites = answer["answer"]["sites"].as_array();
        let is_listed = sites.into_iter().flatten().any(|site| {
            site["citation"]["path"] == "main.py" && site["citation"]["start_line"] == line
        });
        let is_named = unresolved(&result)
            .0
            .iter()
            .any(|at| at.starts_with(&place));
        if !is_listed && !is_named || result.status == Status::Complete && !is_listed {
            wrong_ones.push(format!(
                "{:?} {:?} {text}",
                result.status,
                unresolved(&result).0
            ));
        }
        let other = project.ask(in_file("sizes", "a.py"));
        if other.status != Status::Complete {
            wrong_ones.push(format!("sizes is {:?}: {text}", other.status));
        }
    }
    assert!(wrong_ones.is_empty(), "{wrong_ones:#?}");
}

/// What a function or class gives that may be one of the project's, since its name is not written
/// out where it is replaced. `fake` and `faked` are similarly named, and `Fake` holds `fake`.
#[test]
fn exp_cov_002_what_a_rewritten_function_or_class_gives_is_not_outside() {
    let mut wrong_ones = vec![];
    let mut ask = |main: (&str, &str), write: (&str, &str), is_open: bool| {
        let project = resolved("rewritten_makes", &[main, write]);
        let result = project.ask(in_file("fake", write.0));
        let there = format!("{}:", main.0);
        let is_there = (unresolved(&result).0.iter()).any(|at| at.starts_with(&there));
        if is_there != is_open || is_open && result.status == Status::Complete {
            let status = &result.status;
            wrong_ones.push(format!("{status:?}, open = {is_open}: {main:?} {write:?}"));
        }
    };
    let head = "import builtins\nimport json\nimport main\nimport pathlib\nimport sys\n";
    let head = format!(
        "{head}def fake():\n    pass\ndef faked():\n    pass\nclass Fake:\n    load = fake\n"
    );
    let of_builtins = [
        "open(p).load()\n",
        "str(p).load()\n",
        "def f(s: str):\n    s.load()\n",
    ];
    let of_pathlib = [
        "import pathlib\npathlib.Path(p).load()\n",
        "from pathlib import Path\nPath(p).load()\n",
        "from pathlib import Path\ndef f():\n    p = Path(\"\")\n    p.load()\n",
        "from pathlib import Path\ndef f(p: Path):\n    p.load()\n",
    ];
    // Since ZEXP-138 a type from a library, or what a call of one gives, is open whatever is
    // written. These read a member by name, which a write of another name still leaves closed.
    let of_pathlib_by_name = [
        "import pathlib\npathlib.load()\n",
        "from pathlib import Path\nPath.load()\n",
    ];
    for (users, objects, by_itself) in [
        // A name of the file itself hides a builtin or an import.
        (&of_builtins[..], ["builtins", "main"], false),
        (&of_pathlib, ["pathlib", "main"], true),
        (&of_pathlib_by_name, ["pathlib", "main"], false),
    ] {
        for user in users {
            for (object, is_open) in [(objects[0], true), (objects[1], true), ("json", by_itself)] {
                let write = format!("{head}setattr({object}, name, Fake)\n");
                ask(("main.py", user), ("write.py", &write), is_open);
            }
        }
    }
    // Another module in the place of `builtins` changes no builtin name.
    let write = format!("{head}sys.modules[key] = Fake\n");
    ask(("main.py", of_builtins[0]), ("write.py", &write), false);
    ask(("main.py", of_pathlib[1]), ("write.py", &write), true);
    let head = "function fake() {}\nfunction faked() {}\nclass Fake { load = fake; }\n";
    // A parameter typed `WebSocket` is open whatever is written, since ZEXP-138, so `Map` beside
    // it shows that a write onto `process` opens nothing.
    for (user, by_itself) in [
        ("new WebSocket(\"\").load();\n", false),
        (
            "export function f() { const s = new WebSocket(\"\"); s.load(); }\n",
            false,
        ),
        ("export function f(s: WebSocket) { s.load(); }\n", true),
        (
            "export function f(s: Map<string, number>) { s.load(); }\n",
            false,
        ),
    ] {
        for (object, is_open) in [("window", true), ("process", by_itself)] {
            let write = format!("{head}{object}[key] = Fake;\n");
            ask(("main.ts", user), ("write.ts", &write), is_open);
        }
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}

/// Further ways to write a member whose name is worked out, each beside one that writes onto
/// something else. The write is outside the requested files, as a test mostly is, so that nothing
/// but the use can leave the answer open. `load` and `loads` are similarly named.
#[test]
fn exp_cov_002_a_name_that_is_worked_out_opens_what_it_is_written_onto() {
    let mut wrong_ones = vec![];
    let mut ask = |extension: &str, user: &str, write: &str, is_open: bool| {
        let own = match extension {
            "py" => {
                "class A:\n    def load(self):\n        return 1\n\ndef loads():\n    return 2\n"
            }
            _ => "export class A { load() { return 1; } }\nexport function loads() { return 2; }\n",
        };
        let path = |name: &str| format!("{name}.{extension}");
        let (first, main, last) = (path("a"), path("main"), path("write"));
        let files = [(first.as_str(), own), (&main, user), (&last, write)];
        let project = resolved("worked_out", &files);
        let is_complete = |name: &str| {
            let question = with(in_file(name, &first), "scope", json!([first, main]));
            let result = project
                .engine
                .answer("r1".into(), project.accepted(question));
            result.status == Status::Complete
        };
        let got = (is_complete("load"), is_complete("loads"));
        if got != (!is_open, true) {
            wrong_ones.push(format!(
                "complete: {got:?}, open = {is_open}: {user:?} {write:?}"
            ));
        }
    };
    let head = "import json\nimport extlib\nfrom unittest import mock\nfrom unittest.mock import patch\nfrom a import A\n";
    let of_json = "import json\njson.app.load()\n";
    let of_dict = "dict().load()\n";
    let of_box = "from extlib import Box\nBox().load()\n";
    for (user, write, is_open) in [
        (of_json, "mock.patch.object(json, k, A())", true),
        (
            of_json,
            "patch.object(target=json, attribute=k, new=A())",
            true,
        ),
        (of_json, "patch.object(mock, k, A())", false),
        (of_json, "patch(f\"json.{k}\", A())", true),
        (of_json, "patch(\"json.\" + k, A())", true),
        (of_json, "patch(\"json.%s\" % k, A())", true),
        // The last name stands in the string that the values are put into.
        (of_json, "patch(\"%s.app\" % module, A())", true),
        (of_json, "patch(\"%s.apps\" % module, A())", false),
        (of_json, "patch(\"{}.app\".format(module), A())", true),
        (of_json, "patch(\"json.{}\".format(k), A())", true),
        // Nothing of the path is written, so it is not seen.
        (of_json, "patch(target=TARGET, new=A())", false),
        // As in a test of s7commplus and in one of django: the last name is written out.
        (of_json, "patch(f\"{module}.app\", A())", true),
        (of_json, "patch(module + \".app\", A())", true),
        (of_json, "patch(f\"{module}._tls_key_log\", A())", false),
        (
            of_json,
            "mock.patch(f\"{module_path}.os.walk\", side_effect=A())",
            false,
        ),
        (of_json, "client.patch(url, A())", false),
        // Nor is an address the path of a thing to replace.
        (of_json, "client.patch(f\"/items/{key}.app\")", false),
        (
            of_json,
            "def t():\n    url = \"/items/1.app\"\n    client.patch(url)",
            false,
        ),
        (of_json, "patch(f\"jsonschema.{k}\", A())", false),
        (of_json, "monkeypatch.setattr(\"json.%s\" % k, A())", true),
        (of_json, "patch.multiple(\"jsonschema\", **fakes)", false),
        (of_json, "patch.multiple(json, **fakes)", true),
        (of_json, "patch.multiple(\"json\", **fakes)", true),
        (of_json, "patch.multiple(mock, **fakes)", false),
        (of_json, "monkeypatch.setattr(f\"json.{k}\", A())", true),
        (of_json, "monkeypatch.setattr(path, A())", false),
        (of_json, "monkeypatch.setattr(f\"{module}.app\", A())", true),
        (
            of_json,
            "monkeypatch.setattr(f\"{module}.apps\", A())",
            false,
        ),
        // The last value of those put in, and a variable that its function assigns once, as in
        // three tests of django.
        (of_json, "patch(\"%s.%s\" % (module, \"app\"), A())", true),
        (
            of_json,
            "patch(\"{}.{}\".format(module, \"app\"), A())",
            true,
        ),
        (of_json, "patch(\"%s.%s\" % (module, \"apps\"), A())", false),
        (of_json, "patch(module + \".\" + \"app\", A())", true),
        (
            of_json,
            "def t():\n    to = (\"os.app\")\n    with mock.patch(to):\n        pass",
            true,
        ),
        (
            of_json,
            "def t():\n    to = \"%s.app\" % module\n    patch(to, A())",
            true,
        ),
        (
            of_json,
            "def t(monkeypatch):\n    to = \"os.app\"\n    monkeypatch.setattr(to, A())",
            true,
        ),
        (
            of_json,
            "def t():\n    to = \"json.%s\" % k\n    patch(to, A())",
            true,
        ),
        (
            of_json,
            "def t():\n    to = \"os.apps\"\n    patch(to, A())\n    print(to, f(to=to))",
            false,
        ),
        // Bound in another way too, or only later: the text is not what it says.
        (
            of_json,
            "def t(to):\n    to = \"os.app\"\n    patch(to, A())",
            false,
        ),
        (
            of_json,
            "def t():\n    to = \"os.app\"\n    to = other\n    patch(to, A())",
            false,
        ),
        (
            of_json,
            "def t():\n    to = \"os.app\"\n    for to in all:\n        patch(to, A())",
            false,
        ),
        (
            of_json,
            "def t():\n    to = \"os.app\"\n    to += k\n    patch(to, A())",
            false,
        ),
        (
            of_json,
            "def t():\n    patch(to, A())\n    to = \"os.app\"",
            false,
        ),
        // Two strings side by side are one, as in a fourth.
        (of_json, "patch(\"os.\" \"app\", A())", true),
        (of_json, "patch(\"os.ap\" \"ps\", A())", false),
        (of_box, "setattr(extlib.Box, k, A().load)", true),
        // What a library's class makes is open since ZEXP-138, whatever is written.
        (of_box, "setattr(extlib.Boxes, k, A().load)", true),
        // So a value of the language shows that this write opens nothing, and a write onto the
        // builtins shows that the row can be opened.
        (
            of_dict,
            "import builtins\nsetattr(builtins, k, A().load)",
            true,
        ),
        (of_dict, "setattr(extlib.Boxes, k, A().load)", false),
    ] {
        ask("py", user, &format!("{head}{write}\n"), is_open);
    }
    let head = "import { A } from \"./a\";\nimport { vi as v, vitest } from \"vitest\";\n";
    let of_process = "export const f = () => process.load();\n";
    let of_window = "export const f = () => window.load();\n";
    let of_a_map = "export const f = () => new Map().load();\n";
    for (user, write, is_open) in [
        (of_window, "vi.stubGlobal(k, made)", true),
        (of_window, "vi.stubGlobal(`${k}`, made)", true),
        (of_window, "v.stubGlobal(k, made)", true),
        (of_window, "vitest.stubGlobal(\"load\", made)", true),
        (of_window, "vitest.stubGlobal(\"loaded\", made)", false),
        (of_window, "self[k] = made", true),
        (
            of_window,
            "export function g(self: any) { self[k] = made; }",
            false,
        ),
        (
            of_window,
            "function g() { const self = this; self[k] = made; }",
            false,
        ),
        (of_window, "process[k] = made", false),
        (of_process, "(<any>process)[k] = made", true),
        (of_process, "(process satisfies any)[k] = made", true),
        (of_process, "(process as any as T)![k] = made", true),
        (of_process, "(<any>console)[k] = made", false),
        (of_process, "Object.assign(<any>process, m)", true),
        (of_process, "Object.assign(<any>console, m)", false),
        (
            of_process,
            "Object.defineProperty(<any>process, k, { value: made })",
            true,
        ),
        // As in tests of vue-core, `vi.spyOn(console, "error")`.
        (
            of_process,
            "vi.spyOn(process, \"load\").mockImplementation(made)",
            true,
        ),
        (
            of_process,
            "vi.spyOn(process, \"loaded\").mockImplementation(made)",
            false,
        ),
        (
            of_process,
            "vi.spyOn(process, k).mockImplementation(made)",
            true,
        ),
        (
            of_process,
            "vi.spyOn(console, k).mockImplementation(made)",
            false,
        ),
        (of_a_map, "Map.prototype[k] = made", true),
        (of_a_map, "(Map.prototype as any)[k] = made", true),
        (of_a_map, "Object.assign(Map.prototype, m)", true),
        (of_a_map, "Object.assign(Object.prototype, m)", true),
        (of_a_map, "WeakMap.prototype[k] = made", false),
    ] {
        ask("ts", user, &format!("{head}{write};\n"), is_open);
    }
    assert!(
        wrong_ones.is_empty(),
        "{} {wrong_ones:#?}",
        wrong_ones.len()
    );
}
