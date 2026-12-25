//! Many ways to hand a module on, each as a project of its own (ZEXP-107, EXP-COV-002,
//! EXP-COV-003). `load` and `save` are similarly named, and `o.go()` in each project names neither.
//! If the module can reach that call, the answer about `load` must not be complete.

use super::records::resolved;
use super::*;

/// A name, the files beside `a` and `main`, the code of `main`, and whether the answer about
/// `load` in `a` stays open.
type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, bool);

const PYTHON: &str = "def load():\n    pass\n\ndef save():\n    pass\n\n";
const PYTHON_RUN: &str = "def run(o):\n    o.go()\n";
const TYPESCRIPT: &str = "export function load() {}\nexport function save() {}\n";
const TYPESCRIPT_RUN: &str = "export function run(o: any) { o.go(); }\n";
/// `m` is one of two modules.
const EITHER: &str = "try:\n    import a as m\nexcept ImportError:\n    import b as m\n";

/// Whether the answer about `load` in the first file is open. The status has to say the same as
/// the list of open places.
fn is_open(files: &[(&str, &str)]) -> bool {
    let result = resolved("forms", files).ask(in_file("load", files[0].0));
    let (mut places, _) = unresolved(&result);
    // A member that is read by a computed name has a reason of its own (ZEXP-113).
    for gap in gaps(&result) {
        if let Gap::ComputedMember { sites, .. } = gap {
            places.extend(sites.iter().map(|s| format!("{:?}", s.at)));
        }
    }
    assert_eq!(
        result.status == Status::Complete,
        places.is_empty(),
        "{places:?}"
    );
    !places.is_empty()
}

/// The cases with another answer than the expected one.
fn wrong_of(cases: &[Case], module: &str, run: &str, extension: &str) -> Vec<String> {
    let (first, last) = (format!("a.{extension}"), format!("main.{extension}"));
    let mut wrong = vec![];
    for (name, others, main, expected) in cases {
        let main = format!("{main}{run}");
        let mut files = vec![(first.as_str(), module)];
        files.extend(others.iter().copied());
        files.push((last.as_str(), main.as_str()));
        if is_open(&files) != *expected {
            wrong.push(format!("{name}: expected open = {expected}"));
        }
    }
    wrong
}

#[test]
fn exp_cov_002_each_way_to_hand_a_python_module_on_keeps_the_answer_open() {
    let b = ("b.py", PYTHON);
    let cases: &[Case] = &[
        ("control: member only", &[], "import a\na.save()\n", false),
        ("control: import only", &[], "import a\n", false),
        (
            "control: from import of the other",
            &[],
            "from a import save\nregister(save)\n",
            false,
        ),
        (
            "cautious: getattr of the other",
            &[],
            "import a\ngetattr(a, 'save')()\n",
            true,
        ),
        (
            "either, chain of two",
            &[
                b,
                ("pkg.py", EITHER),
                ("mid.py", "from pkg import m\n"),
                ("top.py", "from mid import m\n"),
            ],
            "import top\nregister(top)\n",
            true,
        ),
        (
            "either, star import",
            &[b, ("pkg.py", EITHER), ("mid.py", "from pkg import *\n")],
            "import mid\nregister(mid)\n",
            true,
        ),
        (
            "either, as a member",
            &[b, ("pkg.py", EITHER)],
            "import pkg\nregister(pkg.m)\n",
            true,
        ),
        (
            "either, in a condition",
            &[b],
            "import a as m\nif x:\n    import b as m\nregister(m)\n",
            true,
        ),
        (
            "either, from a package",
            &[("pkg/__init__.py", ""), ("pkg/x.py", "")],
            "if y:\n    import a as m\nelse:\n    from pkg import x as m\nregister(m)\n",
            true,
        ),
        (
            "module or None",
            &[],
            "try:\n    import a\nexcept ImportError:\n    a = None\nregister(a)\n",
            true,
        ),
        ("assigned", &[], "import a\nx = a\nregister(x)\n", true),
        (
            "walrus",
            &[],
            "import a\nif (m := a):\n    register(m)\n",
            true,
        ),
        ("list", &[], "import a\nregister([a])\n", true),
        ("dict value", &[], "import a\nT = {'a': a}\n", true),
        (
            "returned",
            &[],
            "import a\ndef get():\n    return a\n",
            true,
        ),
        ("lambda", &[], "import a\nget = lambda: a\n", true),
        (
            "default argument",
            &[],
            "import a\ndef get(m=a):\n    pass\n",
            true,
        ),
        ("keyword argument", &[], "import a\nregister(m=a)\n", true),
        (
            "class attribute",
            &[],
            "import a\nclass C:\n    mod = a\n",
            true,
        ),
        (
            "on self",
            &[],
            "import a\nclass C:\n    def __init__(self):\n        self.mod = a\n",
            true,
        ),
        (
            "in a function",
            &[],
            "def get():\n    import a as m\n    return m\n",
            true,
        ),
        (
            "vars",
            &[],
            "import a\nfor f in vars(a).values():\n    f()\n",
            true,
        ),
        (
            "dict",
            &[],
            "import a\nfor f in a.__dict__.values():\n    f()\n",
            true,
        ),
        (
            "computed getattr",
            &[],
            "import a\ndef call(n):\n    getattr(a, n)()\n",
            true,
        ),
        (
            "conditional value",
            &[],
            "import a\nregister(a if x else None)\n",
            true,
        ),
        ("or", &[], "import a\nregister(x or a)\n", true),
        (
            "tuple unpacked",
            &[],
            "import a\nm, n = a, 1\nregister(m)\n",
            true,
        ),
        (
            "import_module",
            &[],
            "import importlib\nregister(importlib.import_module('a'))\n",
            true,
        ),
        (
            "import_module, module renamed",
            &[],
            "import importlib as il\nregister(il.import_module('a'))\n",
            true,
        ),
        (
            "import_module, renamed",
            &[],
            "from importlib import import_module as im\nregister(im('a'))\n",
            true,
        ),
        (
            "import_module, computed and renamed",
            &[],
            "from importlib import import_module as im\ndef get(n):\n    return im(n)\n",
            true,
        ),
        (
            "import_module as a value",
            &[],
            "from importlib import import_module\nall = map(import_module, names)\n",
            true,
        ),
        (
            "sys.modules renamed",
            &[],
            "from sys import modules as mods\nregister(mods['a'])\n",
            true,
        ),
        (
            "sys renamed",
            &[],
            "import sys as s\nregister(s.modules['a'])\n",
            true,
        ),
        (
            "runpy",
            &[],
            "import runpy\nregister(runpy.run_module('a'))\n",
            true,
        ),
        (
            "star import and globals",
            &[],
            "from a import *\nregister(globals())\n",
            true,
        ),
        (
            "reload",
            &[],
            "import a, importlib\nregister(importlib.reload(a))\n",
            true,
        ),
        (
            "package, submodule",
            &[
                ("pkg/__init__.py", "from . import sub\n"),
                ("pkg/sub.py", "from a import load\n"),
            ],
            "import pkg\nregister(pkg)\n",
            true,
        ),
        (
            "inside a package, relative",
            &[
                ("pkg/__init__.py", ""),
                ("pkg/sub.py", "import a\n"),
                ("pkg/use.py", "from . import sub\nregister(sub)\n"),
            ],
            "import pkg.use\n",
            true,
        ),
        ("cautious: a type annotation", &[], "import a\nx: a\n", true),
        (
            "import_module, module renamed and computed",
            &[],
            "import importlib as il\ndef get(n):\n    return il.import_module(n)\n",
            true,
        ),
        (
            "import_module handed on",
            &[],
            "from importlib import import_module\ncheck(import_module)('x')\n",
            true,
        ),
        (
            "runpy, a path",
            &[],
            "import runpy\nregister(runpy.run_path(p))\n",
            true,
        ),
        (
            "runpy, from import",
            &[],
            "from runpy import run_module\nregister(run_module('a'))\n",
            true,
        ),
    ];
    assert_eq!(wrong_of(cases, PYTHON, PYTHON_RUN, "py"), [""; 0]);
}

#[test]
fn exp_cov_002_each_way_to_hand_on_a_python_modules_own_names_keeps_the_answer_open() {
    let cases = [
        ("nothing", "", false),
        (
            "a computed name",
            "def call(n):\n    return globals()[n]()\n",
            true,
        ),
        ("passed on", "register(globals())\n", true),
        ("values", "for f in globals().values():\n    f()\n", true),
        ("get", "def call(n):\n    return globals().get(n)\n", true),
        ("spread", "run_code({**globals()})\n", true),
        ("only written to", "globals()['x'] = 1\n", false),
        (
            "only asked for a name",
            "if 'x' in globals():\n    save()\n",
            false,
        ),
        ("vars", "register(vars())\n", true),
        ("locals", "register(locals())\n", true),
        (
            "its own entry in sys.modules",
            "import sys\nregister(sys.modules[__name__])\n",
            true,
        ),
    ];
    let mut wrong = vec![];
    for (name, own, expected) in cases {
        let module = format!("{PYTHON}{own}{PYTHON_RUN}");
        if is_open(&[("a.py", &module)]) != expected {
            wrong.push(format!("{name}: expected open = {expected}"));
        }
    }
    assert_eq!(wrong, [""; 0]);
}

#[test]
fn exp_cov_002_each_way_to_hand_a_typescript_module_on_keeps_the_answer_open() {
    let cases: &[Case] = &[
        (
            "control: member only",
            &[],
            "import * as ns from './a';\nns.save();\n",
            false,
        ),
        (
            "control: optional member",
            &[],
            "import * as ns from './a';\nns?.save();\n",
            false,
        ),
        (
            "control: type query",
            &[],
            "import * as ns from './a';\nlet x: typeof ns;\n",
            false,
        ),
        (
            "default export",
            &[("mid.ts", "import * as ns from './a';\nexport default ns;\n")],
            "import x from './mid';\nregister(x);\n",
            true,
        ),
        (
            "exported as default",
            &[(
                "mid.ts",
                "import * as ns from './a';\nexport { ns as default };\n",
            )],
            "import x from './mid';\nregister(x);\n",
            true,
        ),
        (
            "export assignment",
            &[],
            "import * as ns from './a';\nexport = ns;\n",
            true,
        ),
        (
            "module.exports",
            &[],
            "import * as ns from './a';\nmodule.exports = ns;\n",
            true,
        ),
        (
            "shorthand",
            &[],
            "import * as ns from './a';\nexport const all = { ns };\n",
            true,
        ),
        (
            "array",
            &[],
            "import * as ns from './a';\nregister([ns]);\n",
            true,
        ),
        (
            "as any",
            &[],
            "import * as ns from './a';\nregister(ns as any);\n",
            true,
        ),
        (
            "non-null",
            &[],
            "import * as ns from './a';\nregister(ns!);\n",
            true,
        ),
        (
            "angle cast",
            &[],
            "import * as ns from './a';\nregister(<any>ns);\n",
            true,
        ),
        (
            "satisfies",
            &[],
            "import * as ns from './a';\nregister(ns satisfies object);\n",
            true,
        ),
        (
            "computed member",
            &[],
            "import * as ns from './a';\nexport function call(k: string) { (ns as any)[k](); }\n",
            true,
        ),
        (
            "computed member, bare",
            &[],
            "import * as ns from './a';\nexport function call(k: 'load') { ns[k](); }\n",
            true,
        ),
        (
            "for in",
            &[],
            "import * as ns from './a';\nfor (const k in ns) register(k);\n",
            true,
        ),
        (
            "arrow",
            &[],
            "import * as ns from './a';\nexport const get = () => ns;\n",
            true,
        ),
        (
            "class field",
            &[],
            "import * as ns from './a';\nclass C { mod = ns; }\n",
            true,
        ),
        (
            "nested pattern",
            &[],
            "import * as ns from './a';\nconst { ...rest } = ns;\n",
            true,
        ),
        (
            "assigned pattern with a rest",
            &[],
            "import * as ns from './a';\nlet rest: any;\n({ ...rest } = ns);\n",
            true,
        ),
        (
            "parameter default",
            &[],
            "import * as ns from './a';\nexport function f(m = ns) {}\n",
            true,
        ),
        (
            "dynamic, then",
            &[],
            "import('./a').then(m => register(m));\n",
            true,
        ),
        (
            "dynamic, then a pattern with a rest",
            &[],
            "import('./a').then(({ ...m }) => register(m));\n",
            true,
        ),
        (
            "dynamic, kept",
            &[],
            "const m = await import('./a');\nregister(m);\n",
            true,
        ),
        (
            "dynamic, promise in a list",
            &[],
            "register(Promise.all([import('./a')]));\n",
            true,
        ),
        (
            "dynamic, template",
            &[],
            "register(await import(`./a`));\n",
            true,
        ),
        (
            "dynamic, computed",
            &[],
            "export const get = (n: string) => import('./' + n);\n",
            true,
        ),
        (
            "lazy",
            &[],
            "export const get = () => import('./a');\n",
            true,
        ),
        (
            "require renamed",
            &[],
            "import { createRequire } from 'module';\nconst req = createRequire('x');\nregister(req('./a'));\n",
            true,
        ),
        (
            "require as a value",
            &[],
            "declare const names: string[];\nregister(names.map(require));\n",
            true,
        ),
        (
            "namespace value",
            &[],
            "import * as ns from './a';\nconst x = ns;\nregister(x);\n",
            true,
        ),
        (
            "export import",
            &[],
            "import * as ns from './a';\nexport import x = ns;\n",
            true,
        ),
        (
            "star of a star",
            &[
                ("i.ts", "export * from './a';\n"),
                ("j.ts", "export * from './i';\n"),
            ],
            "import * as ns from './j';\nregister(ns);\n",
            true,
        ),
        (
            "named again and passed on",
            &[("i.ts", "export { load as l } from './a';\n")],
            "import * as ns from './i';\nregister(ns);\n",
            true,
        ),
        (
            "a sibling is named again",
            &[("i.ts", "export { save } from './a';\n")],
            "import * as ns from './i';\nregister(ns);\n",
            false,
        ),
        (
            "namespace of the namespace",
            &[("i.ts", "export * as inner from './a';\n")],
            "import * as ns from './i';\nregister(ns);\n",
            true,
        ),
        (
            "vi.mock only",
            &[],
            "import * as ns from './a';\nns.save();\nvi.mock('./a');\n",
            false,
        ),
    ];
    assert_eq!(wrong_of(cases, TYPESCRIPT, TYPESCRIPT_RUN, "ts"), [""; 0]);
}

/// Forms that are close to a harmless one. Only what is listed as harmless passes nothing on.
#[test]
fn exp_cov_002_what_is_not_listed_as_harmless_passes_a_module_on() {
    let own = [
        (
            "a key that is put together",
            "def call(k):\n    f = globals()[k]\n",
            true,
        ),
        ("vars by a key", "f = vars()[key]\n", true),
        ("on the left of in", "found = globals() in seen\n", true),
        ("a key with an escape", "f = globals()['l\\x6fad']\n", true),
        ("another key", "f = globals()['save']\n", true),
        (
            "another key, read and called",
            "globals()['save'].run()\n",
            false,
        ),
        ("a key set", "globals()[key] = 1\n", false),
        ("a key deleted", "del globals()[key]\n", false),
        ("updated", "globals().update(x=1)\n", false),
        (
            "globals of a function",
            "f = other.__globals__[key]\n",
            true,
        ),
        (
            "globals of a function, written",
            "f = other.__globals__['load']\n",
            true,
        ),
        (
            "globals of a frame",
            "f = sys._getframe().f_globals[key]\n",
            true,
        ),
        (
            "globals of a function, set",
            "other.__globals__[key] = 1\n",
            false,
        ),
    ];
    let mut wrong = vec![];
    for (name, code, expected) in own {
        let module = format!("{PYTHON}{code}{PYTHON_RUN}");
        if is_open(&[("a.py", &module)]) != expected {
            wrong.push(format!("{name}: expected open = {expected}"));
        }
    }
    let inner = ("outer.ts", "export * as inner from './a';\n");
    let typescript: &[Case] = &[
        (
            "a key in quotes",
            &[inner],
            "import * as ns from './outer';\nconst { \"inner\": i } = ns;\nregister(i);\n",
            true,
        ),
        (
            "a key with an escape",
            &[],
            "import * as ns from './a';\nconst { \"\\u006coad\": f } = ns;\nf();\n",
            true,
        ),
        (
            "a plain key",
            &[],
            "import * as ns from './a';\nconst { save: s } = ns;\ns();\n",
            false,
        ),
        (
            "a path with an escape",
            &[],
            "register(require('./\\x61'));\n",
            true,
        ),
        (
            "require as a default",
            &[],
            "export const get = (r = require) => r(x);\n",
            true,
        ),
        (
            "require called by call",
            &[],
            "register(require.call(null, name));\n",
            true,
        ),
        (
            "require as a shorthand",
            &[],
            "register({ require });\n",
            true,
        ),
        (
            "createRequire taken",
            &[],
            "import * as m from 'module';\nexport const make = m.createRequire;\n",
            true,
        ),
        ("require resolved", &[], "require.resolve('./a');\n", false),
        (
            "require compared",
            &[],
            "if (require.main === module) {}\n",
            false,
        ),
    ];
    wrong.extend(wrong_of(typescript, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    let package = [("pkg/__init__.py", ""), ("pkg/a.py", "")];
    let python: &[Case] = &[
        (
            "a path with an escape",
            &[],
            "from importlib import import_module\nregister(import_module('\\x61'))\n",
            true,
        ),
        (
            "a package that is put together",
            &package,
            "from importlib import import_module\nregister(import_module('.a', pkg))\n",
            true,
        ),
        (
            "a level above a package",
            &package,
            "from importlib import import_module\nregister(import_module('..a', 'pkg'))\n",
            true,
        ),
        (
            "the top of a dotted name",
            &package,
            "register(__import__('pkg.a'))\n",
            true,
        ),
        (
            "a fromlist",
            &package,
            "register(__import__('pkg', fromlist=['a']))\n",
            true,
        ),
        (
            "the table from a star",
            &[],
            "from sys import *\nregister(modules[name])\n",
            true,
        ),
        (
            "spec loader renamed",
            &[],
            "from importlib.util import module_from_spec as make\nregister(make(spec))\n",
            true,
        ),
        (
            "spec loader of a renamed util",
            &[],
            "import importlib.util as u\nregister(u.module_from_spec(spec))\n",
            true,
        ),
    ];
    wrong.extend(wrong_of(python, PYTHON, PYTHON_RUN, "py"));
    let second = [("second.py", "import a as ALL\n")];
    let loaded: &[Case] = &[
        (
            "__import__ renamed",
            &[],
            "from builtins import __import__ as load\nfor f in vars(load('a')).values():\n    f()\n",
            true,
        ),
        (
            "a module out of a written load",
            &second,
            "from importlib import import_module\nfor f in vars(import_module('second').ALL).values():\n    f()\n",
            true,
        ),
        (
            "a module out of the table",
            &second,
            "import sys\nregister(sys.modules.get('second').ALL)\n",
            true,
        ),
        (
            "a module out of a load, by getattr",
            &second,
            "from importlib import import_module\nregister(getattr(import_module('second'), 'ALL'))\n",
            true,
        ),
    ];
    wrong.extend(wrong_of(loaded, PYTHON, PYTHON_RUN, "py"));
    let chain = [
        ("second.py", "import mid\n"),
        ("mid.py", "import a as ALL\n"),
    ];
    let out = "register(getattr(second, 'mid').ALL)\n";
    let passed: &[Case] = &[
        (
            "read from a getattr",
            &chain,
            &format!("import second\n{out}"),
            true,
        ),
        (
            "a written key kept",
            &[],
            "import a\nregister(globals()['a'])\n",
            true,
        ),
        (
            "a written key of a star",
            &second,
            "from second import *\nx = globals()['ALL']\n",
            true,
        ),
        (
            "control: a written key read and called",
            &[],
            "import a\nglobals()['a'].other()\n",
            false,
        ),
    ];
    wrong.extend(wrong_of(passed, PYTHON, PYTHON_RUN, "py"));
    let builtins: &[Case] = &[
        (
            "from the builtins",
            &[],
            "register(__builtins__.__import__(name))\n",
            true,
        ),
        (
            "from the builtins, a written path",
            &[],
            "register(__builtins__.__import__('a'))\n",
            true,
        ),
        (
            "from the builtins among the module's names",
            &[],
            "register(globals()['__builtins__'].__import__(name))\n",
            true,
        ),
        (
            "from the builtins by a key",
            &[],
            "register(__builtins__['__import__'](name))\n",
            true,
        ),
        (
            "from the builtins by getattr",
            &[],
            "register(getattr(__builtins__, '__import__')(name))\n",
            true,
        ),
        (
            "control: a call with a name",
            &[],
            "register(name)\n",
            false,
        ),
    ];
    wrong.extend(wrong_of(builtins, PYTHON, PYTHON_RUN, "py"));
    let outer = [("outer.ts", "export * as inner from './a';\n")];
    let escaped: &[Case] = &[
        (
            "an escape in a key",
            &outer,
            "import * as ns from './outer';\nconst { \\u0069nner: i } = ns;\nregister(i);\n",
            true,
        ),
        (
            "an escape in an import",
            &outer,
            "import { \\u0069nner as i } from './outer';\nregister(i);\n",
            true,
        ),
        (
            "an escape in an import of its own name",
            &outer,
            "import { \\u0069nner } from './outer';\nregister(inner);\n",
            true,
        ),
        (
            "an escape in a re-export",
            &outer,
            "export { \\u0069nner as i } from './outer';\n",
            true,
        ),
        (
            "an escape in a member",
            &outer,
            "import * as ns from './outer';\nregister(ns.\\u0069nner);\n",
            true,
        ),
        (
            "an escape in an import's own name",
            &outer,
            "import { load as \\u0066 } from './a';\nf();\n",
            true,
        ),
        (
            "an escape in a namespace import",
            &outer,
            "import * as \\u006es from './a';\nregister(ns);\n",
            true,
        ),
        (
            "an escape in a default import",
            &outer,
            "import \\u0064ef from './outer';\ndef();\n",
            true,
        ),
        (
            "an escape in an exported name",
            &outer,
            "export { load as \\u0066 } from './a';\n",
            true,
        ),
        (
            "an escape in an exported namespace",
            &outer,
            "export * as \\u0069nner from './a';\n",
            true,
        ),
        (
            "an escape in the path of an import",
            &outer,
            "import * as ns from './\\x61';\nregister(ns);\n",
            true,
        ),
        (
            "an escape in the path of a star",
            &outer,
            "export * from './\\x61';\n",
            true,
        ),
        (
            "an escape in the name a pattern binds",
            &outer,
            "import * as ns from './outer';\nconst { inner: \\u0069 } = ns;\nregister(i);\n",
            true,
        ),
        (
            "an escape in a name with a default",
            &outer,
            "import * as ns from './outer';\nconst { inner: \\u0069 = x } = ns;\nregister(i);\n",
            true,
        ),
        (
            "an escape beside a required module",
            &outer,
            "const ns = require('./a');\nconst \\u0066 = 1;\nns.save();\n",
            true,
        ),
        (
            "control: an escape in an ordinary string",
            &outer,
            "import * as ns from './outer';\nconsole.log('a\\nb');\nns.run();\n",
            false,
        ),
        (
            "an escape in a shorthand",
            &outer,
            "import * as ns from './outer';\nconst { \\u0069nner } = ns;\nregister(inner);\n",
            true,
        ),
    ];
    wrong.extend(wrong_of(escaped, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    let own = "export function load() {}\nexport const \\u006b = 1;\n";
    wrong.extend(wrong_of(
        &[("an escape beside the symbol itself", &[], "", true)],
        own,
        TYPESCRIPT_RUN,
        "ts",
    ));
    // What the file's own names count must not close the site where the escape stands.
    let computed = "const ALL = require(process.argv[2]!);\n";
    for (name, read) in [
        ("a pattern", "export const { \\u0064efault: KEPT } = ALL;\n"),
        ("a member", "export const KEPT = ALL.\\u0064efault;\n"),
    ] {
        let second = format!("{computed}{read}");
        let others = [("second.ts", second.as_str())];
        wrong.extend(wrong_of(
            &[(
                name,
                &others,
                "import { KEPT } from '@/second';\nKEPT();\n",
                true,
            )],
            "export default function load() {}\n",
            // No other open site, which would keep the answer open by itself.
            "",
            "ts",
        ));
    }
    // A script's function is a member of the global object, also by a name with an escape.
    wrong.extend(wrong_of(
        &[(
            "a member of the global object with an escape",
            &[],
            "register(window.\\u006coad);\n",
            true,
        )],
        "function load() {}\n",
        "",
        "ts",
    ));
    // A string that is a name, a key or a path, wherever it stands.
    let written = [
        (
            "an escape in the name of an exported namespace",
            "export * as \"\\u0069nner\" from './a';\n",
            "import { inner } from './outer';\nregister(inner);\n",
        ),
        (
            "an escape in a required template",
            "export * as inner from './a';\n",
            "const { inner } = require(`./\\x6futer`);\nregister(inner);\n",
        ),
        (
            "a path that goes on in the next line",
            "export * as inner from './a';\n",
            "import * as ns from './ou\\\nter';\nregister(ns);\n",
        ),
        (
            "an escape by its number",
            "export * as inner from './a';\n",
            "const { inner } = require('./\\157uter');\nregister(inner);\n",
        ),
    ];
    for (name, outer, main) in written {
        let others = [("outer.ts", outer)];
        wrong.extend(wrong_of(
            &[(name, &others, main, true)],
            TYPESCRIPT,
            TYPESCRIPT_RUN,
            "ts",
        ));
    }
    // A key with an escape takes a member, and no other open place stands for it.
    let class = "export class C {\n    get load() {\n        return 1;\n    }\n}\n\
                 export function make(): unknown {\n    return new C();\n}\n";
    let get = "import { make } from './a';\nconst c: any = make();\n";
    for (name, read) in [
        (
            "an escaped key in a pattern",
            "export const { \"\\u006coad\": KEPT } = c;\n",
        ),
        (
            "an escaped computed key",
            "export const { [\"\\u006coad\"]: KEPT } = c;\n",
        ),
    ] {
        let main = format!("{get}{read}");
        wrong.extend(wrong_of(&[(name, &[], &main, true)], class, "", "ts"));
    }
    // A backslash that spells nothing.
    let spells_nothing = "import * as ns from './a';\n\
        // \\u006coad and \\x61\n\
        /* \\u006c */\n\
        const rows = /\\d+\\u0041\\//;\n\
        console.log('a\\n\\r\\t\\\\\\'\\0', `\\`\\$`, rows);\n\
        console.log('\\u001b[31m', `\\x1b[0m`, '\\/');\n\
        ns.save();\n";
    wrong.extend(wrong_of(
        &[("control: nothing is spelt", &[], spells_nothing, false)],
        TYPESCRIPT,
        TYPESCRIPT_RUN,
        "ts",
    ));
    // `getattr` of the file's own is not Python's.
    let rebound = "from importlib import import_module\ndef getattr(a, b):\n    return a\n";
    let main = format!("{rebound}getattr(import_module(name).sub, '__name__')\n");
    wrong.extend(wrong_of(
        &[("a getattr of the file's own", &[], &main, true)],
        PYTHON,
        PYTHON_RUN,
        "py",
    ));
    assert_eq!(wrong, [""; 0]);
}

/// Forms that no rule of ZEXP-107 sees (ZEXP-115), with the ones beside them that hand nothing on.
#[test]
fn exp_cov_002_a_loader_by_another_way_keeps_the_answer_open() {
    let global = "def f():\n    global m\n    import a as m\ndef g():\n    ";
    let (passed, read) = (
        format!("{global}register(m)\n"),
        format!("{global}m.save()\n"),
    );
    let mid = ("mid.py", "import sys\n");
    let python: &[Case] = &[
        ("global import, passed on", &[], &passed, true),
        ("cautious: global import, read", &[], &read, true),
        (
            "global import in another file",
            &[("mid.py", "def f():\n    global a\n    import a\n")],
            "import mid\nregister(mid.a)\n",
            true,
        ),
        (
            "importlib as a value",
            &[],
            "import importlib\nlib = importlib\nlib.import_module(n)\n",
            true,
        ),
        (
            "importlib passed on",
            &[],
            "import importlib\nregister(importlib)\n",
            true,
        ),
        (
            "sys as a value",
            &[],
            "import sys\ns = sys\ns.modules[n].go()\n",
            true,
        ),
        (
            "sys of another file",
            &[mid],
            "import mid\nregister(mid.sys.modules)\n",
            true,
        ),
        (
            "all of importlib",
            &[],
            "from importlib import *\nregister(import_module(n))\n",
            true,
        ),
        (
            "importlib.__import__",
            &[],
            "import importlib\nregister(importlib.__import__(n))\n",
            true,
        ),
        (
            "builtins.__import__",
            &[],
            "import builtins\nregister(builtins.__import__(n))\n",
            true,
        ),
        (
            "control: importlib.resources",
            &[],
            "import importlib.resources as r\nr.files('x')\n",
            false,
        ),
        (
            "control: importlib.reload",
            &[("b.py", PYTHON)],
            "import importlib, b\nimportlib.reload(b)\n",
            false,
        ),
        (
            "control: sys.argv",
            &[],
            "import sys\nregister(sys.argv)\n",
            false,
        ),
        (
            "control: a name in sys.modules",
            &[],
            "import sys\nif 'json' in sys.modules:\n    pass\n",
            false,
        ),
        (
            "control: a parameter import_module",
            &[],
            "def f(import_module):\n    pass\n",
            false,
        ),
    ];
    let typescript: &[Case] = &[
        (
            "require as a shorthand",
            &[],
            "register({ require });\n",
            true,
        ),
        (
            "module.require",
            &[],
            "register(module.require(n));\n",
            true,
        ),
        (
            "require.context",
            &[],
            "register(require.context('./', true));\n",
            true,
        ),
        (
            "import.meta.glob",
            &[],
            "register(import.meta.glob('./*.ts'));\n",
            true,
        ),
        ("require with a cast", &[], "(require as any)(n);\n", true),
        (
            "vi.importActual",
            &[],
            "const m = await vi.importActual('./a');\nregister(m);\n",
            true,
        ),
        (
            "vi.importActual, computed",
            &[],
            "const m = await vi.importActual(n);\nregister(m);\n",
            true,
        ),
        (
            "the original in a vi.mock",
            &[],
            "vi.mock('./a', async (orig) => ({ ...(await orig()) }));\n",
            true,
        ),
        (
            "control: require.resolve",
            &[],
            "require.resolve(n);\n",
            false,
        ),
        (
            "control: typeof require",
            &[],
            "if (typeof require === 'function') {}\n",
            false,
        ),
        (
            "control: a key require",
            &[],
            "const o2 = { require: 1 };\n",
            false,
        ),
    ];
    let mut all = wrong_of(python, PYTHON, PYTHON_RUN, "py");
    all.extend(wrong_of(typescript, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    let mid = ("mid.py", "import importlib\n");
    let more_python: &[Case] = &[
        (
            "importlib of another file",
            &[mid],
            "import mid\nregister(mid.importlib.import_module(n))\n",
            true,
        ),
        (
            "sys through getattr",
            &[],
            "import sys\ngetattr(sys, name)\n",
            true,
        ),
        (
            "sys with the name of the table",
            &[],
            "import sys\nregister(getattr(sys, 'modules'))\n",
            true,
        ),
        (
            "__import__ of importlib, renamed",
            &[],
            "from importlib import __import__ as load\nregister(load(n))\n",
            true,
        ),
        (
            "control: a member of sys replaced in a test",
            &[],
            "import sys\npatch.object(sys, 'argv', [])\n",
            false,
        ),
        (
            "control: a member of sys asked for",
            &[],
            "import sys\nfrozen = getattr(sys, 'frozen', False)\n",
            false,
        ),
        (
            "control: a variable sys",
            &[],
            "for sys in systems:\n    register(sys)\n",
            false,
        ),
    ];
    all.extend(wrong_of(more_python, PYTHON, PYTHON_RUN, "py"));
    let string_name: &[(&str, &str)] = &[("kept.ts", "export * as KEPT from './a';\n")];
    let more_typescript: &[Case] = &[
        (
            "a path in any other call",
            &[],
            "const m = await bring('./a');\nregister(m);\n",
            true,
        ),
        ("a path to a constructor", &[], "new Plugin('./a');\n", true),
        (
            "jest.requireActual",
            &[],
            "register(jest.requireActual('./a'));\n",
            true,
        ),
        (
            "requireActual with a computed path",
            &[],
            "register(jest.requireActual(n));\n",
            true,
        ),
        (
            "import.meta.globEager",
            &[],
            "register(import.meta.globEager('./*.ts'));\n",
            true,
        ),
        (
            "a mock with the original",
            &[],
            "jest.mock('./a', (original) => original);\n",
            true,
        ),
        (
            "a comment before the path",
            &[],
            "const { save } = require(/* the first */ './a');\nsave();\n",
            false,
        ),
        (
            "a string name for a namespace",
            string_name,
            "import { 'KEPT' as b } from './kept';\nregister(b);\n",
            true,
        ),
        (
            "control: a mock with its own module",
            &[],
            "vi.mock('./a', () => ({ save: vi.fn() }));\n",
            false,
        ),
        (
            "control: the path of a file",
            &[],
            "require.resolve('./a');\n",
            false,
        ),
        (
            "control: the address of a file",
            &[],
            "register(new URL('./a', import.meta.url));\n",
            false,
        ),
        (
            "control: a path of a package",
            &[],
            "register('a');\n",
            false,
        ),
    ];
    all.extend(wrong_of(more_typescript, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    // A relative path to another call, written with an escape, which is not decoded.
    let escaped: &[Case] = &[
        (
            "an escape in the path",
            &[],
            r"register(pull('./\u0061'));",
            true,
        ),
        (
            "an escape for the dot",
            &[],
            r"register(pull('\x2e/a'));",
            true,
        ),
        (
            "an escape for the second dot",
            &[],
            r"register(pull('.\u{2e}/a'));",
            true,
        ),
        (
            "an escape for the slash",
            &[],
            r"register(pull('.\/a'));",
            true,
        ),
        ("in a template", &[], r"register(pull(`./\x61`));", true),
        ("given to new", &[], r"register(new Pull('./\141'));", true),
        (
            "a line that goes on",
            &[],
            "register(pull('\\\n./a'));",
            true,
        ),
        (
            "control: colour codes to a call",
            &[],
            "import * as ns from './a';\nns.save();\n\
             console.log('\\x1b[31m', '\\u001b[0m', '...\\u2026', '.hidden\\u2026', '\\056gitignore');",
            false,
        ),
        (
            "control: an address",
            &[],
            "import * as ns from './a';\nns.save();\nnew URL('./\\u0061', import.meta.url);",
            false,
        ),
    ];
    let escaped: Vec<_> = (escaped.iter())
        .map(|(name, others, main, open)| (*name, *others, format!("{main}\n"), *open))
        .collect();
    let escaped: Vec<Case> = (escaped.iter())
        .map(|(name, others, main, open)| (*name, *others, main.as_str(), *open))
        .collect();
    all.extend(wrong_of(&escaped, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    // The namespace of a script is one name in all scripts.
    let script = "namespace Both {\n  export function load(): void {}\n}\n";
    for other in [
        "namespace Both {\n  export function save(): void {}\n}\nregister(Both);\n",
        "namespace Both {\n  export function save(): void {}\n  register(Both);\n}\n",
    ] {
        if !is_open(&[("a.ts", script), ("b.ts", other)]) {
            all.push(format!("a namespace of two scripts: {other}"));
        }
    }
    assert_eq!(all, [""; 0]);
}

#[test]
fn exp_cov_002_a_module_reached_as_an_attribute_or_by_a_string_keeps_the_answer_open() {
    let package: &[(&str, &str)] = &[
        ("pkg/__init__.py", ""),
        ("pkg/inner.py", "from a import load\n"),
    ];
    let python: &[Case] = &[
        // A class body import is an attribute of the class.
        (
            "a function in a class body",
            &[],
            "class C:\n    from a import load\nregister(C)\n",
            true,
        ),
        (
            "a module in a class body",
            &[],
            "class C:\n    import a as m\nx = getattr(C.m, key)\n",
            true,
        ),
        (
            "control: another function in a class body",
            &[],
            "class C:\n    from a import save\nregister(C)\n",
            false,
        ),
        // An import inside a function is no name of the module, unless it is declared `global`.
        (
            "control: imported in a function, read from globals",
            &[],
            "def f():\n    from a import load\nx = globals()[key]\n",
            false,
        ),
        (
            "imported as a global, read from globals",
            &[],
            "def f():\n    global load\n    from a import load\nx = globals()[key]\n",
            true,
        ),
        (
            "imported in a function, read from its locals",
            &[],
            "def f():\n    from a import load\n    x = locals()[key]\n    x()\n",
            true,
        ),
        // `inspect.getmodule` gives the module that a function stands in.
        (
            "the module of a function",
            &[],
            "import inspect\nfrom a import save\nx = inspect.getmodule(save)\ny = getattr(x, key)\n",
            true,
        ),
        (
            "the module of any function",
            &[],
            "import inspect\ndef f(g):\n    register(inspect.getmodule(g))\n",
            true,
        ),
        (
            "getmodule by its own name",
            &[],
            "from inspect import getmodule\nregister(getmodule(f))\n",
            true,
        ),
        (
            "getmodule renamed",
            &[],
            "from inspect import getmodule as of\nregister(of(f))\n",
            true,
        ),
        (
            "getmodule as a value",
            &[],
            "import inspect\nregister(inspect.getmodule)\n",
            true,
        ),
        (
            "control: the name of the module of a function",
            &[],
            "import inspect\nregister(inspect.getmodule(f).__name__)\n",
            false,
        ),
        // A dotted name in a string, as a list of settings has it.
        (
            "a module in a string",
            package,
            "APPS = ['pkg.inner']\n",
            true,
        ),
        ("a string of one part", package, "APPS = ['inner']\n", false),
        (
            "control: a string that names no module",
            package,
            "APPS = ['pkg.other']\n",
            false,
        ),
        (
            "control: a written load that only reads a name",
            package,
            "from importlib import import_module\nimport_module('pkg.inner').save()\n",
            false,
        ),
    ];
    let mut wrong = wrong_of(python, PYTHON, PYTHON_RUN, "py");
    let url = "const u = new URL('./a', import.meta.url);\n";
    let typescript: &[Case] = &[
        // An address that goes into a load is a load like any other.
        (
            "an address imported",
            &[],
            &format!("{url}const m = await import(u.href);\nregister(m);\n"),
            true,
        ),
        (
            "an address required",
            &[],
            "register(require(new URL('./a', import.meta.url).pathname));\n",
            true,
        ),
        ("control: an address by itself", &[], url, false),
        // What a factory can get the module by.
        (
            "a factory that reads arguments",
            &[],
            "vi.mock('./a', function () { return arguments[0]; });\n",
            true,
        ),
        (
            "a factory that imports the module",
            &[],
            "vi.mock('./a', () => vi.importActual('./a'));\n",
            true,
        ),
        (
            "control: a factory that takes nothing",
            &[],
            "vi.mock('./a', function () { return {}; });\n",
            false,
        ),
    ];
    wrong.extend(wrong_of(typescript, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    // A script has no import and no export, and its functions are members of the global object.
    let script = "function load() {}\nfunction save() {}\n";
    let globals: &[Case] = &[
        (
            "taken by a key",
            &[],
            "const f = (globalThis as any)[key];\nf();\n",
            true,
        ),
        ("handed on", &[], "register((window as any)[key]);\n", true),
        ("the object handed on", &[], "register(globalThis);\n", true),
        (
            "the object kept",
            &[],
            "const g: any = window.window;\n",
            true,
        ),
        ("all of its members", &[], "Object.values(self);\n", true),
        (
            "control: a written member",
            &[],
            "window.addEventListener('x', run);\n",
            false,
        ),
        (
            "control: asked about",
            &[],
            "if (typeof window !== 'undefined' && window) {}\n",
            false,
        ),
        (
            "control: a member set",
            &[],
            "(window as any)[key] = 1;\n",
            false,
        ),
    ];
    wrong.extend(wrong_of(globals, script, TYPESCRIPT_RUN, "ts"));
    let exported: &[Case] = &[(
        "control: the symbol of a module",
        &[],
        "register((window as any)[key]);\n",
        false,
    )];
    wrong.extend(wrong_of(exported, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    assert_eq!(wrong, [""; 0]);
}

#[test]
fn exp_cov_002_a_script_function_had_from_the_global_object_keeps_the_answer_open() {
    let script = "function load() { return 1; }\nfunction save() { return 2; }\n";
    // A call of an unknown function, which leaves the file a script.
    let run = "function run(o: any) { o.go(); }\n";
    let open = [
        "globalThis.load();",
        "window.load();",
        "window[\"load\"]();",
        "globalThis['load']();",
        "global.load();",
        "window.window.load();",
        "globalThis.window.load();",
        "window?.load();",
        "window.load?.();",
        "new window.load();",
        "window.load`x`;",
        "const f = globalThis.load; f();",
        "register(window.load);",
        "function g(x = window.load) { x(); }",
        "globalThis.load.call(null);",
        "window.load.bind(null)();",
        "export class C { m() { return window.load(); } }",
        "register(this);",
        "const all = this;",
        "const f = () => register(this);",
        // Nothing shows what the global object holds as `other` (ZEXP-148).
        "window.other.load();",
    ];
    let closed = [
        "window.save();",
        "window.setTimeout(save);",
        "Math.load();",
        "document.load();",
        "this.save();",
        "class C { m() { register(this); } }",
        "const f = function () { register(this); };",
        "const o = { m() { register(this); } };",
        "export {}; register(this);",
    ];
    let cases: Vec<Case> = open
        .iter()
        .map(|body| (*body, &[][..], *body, true))
        .chain(closed.iter().map(|body| (*body, &[][..], *body, false)))
        .collect();
    let mut wrong = wrong_of(&cases, script, run, "ts");
    // A module's export is no member of the global object.
    wrong.extend(wrong_of(
        &[("a module", &[], "window.load();", false)],
        "export function load() { return 1; }\n",
        run,
        "ts",
    ));
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_loader_module_or_a_nonlocal_import_is_not_hidden_by_its_form() {
    let open = [
        "import importlib\nregister(getattr(importlib, 'import_module')(name))\n",
        "import importlib\ng = getattr(importlib, '__import__')\n",
        "import importlib\nregister(getattr(importlib, 'import_module'))\n",
        "import importlib\nf = getattr(importlib, 'import_module')\nregister(f)\n",
        "import importlib\nregister(importlib, 'plugins')\n",
        "import sys\nregister(sys, 'argv')\n",
        // Open before this test too: a `nonlocal` statement refers to the name, as a use of it.
        "def outer():\n    x = None\n    def inner():\n        nonlocal x\n        import a as x\n    inner()\n    return locals()['x']\n",
        "def outer():\n    x = None\n    def inner():\n        nonlocal x\n        from a import load as x\n    inner()\n    return x\n",
    ];
    let closed = [
        "import sys\npatch.object(sys, 'argv', [])\n",
        "import sys\nmock.patch.object(sys, 'stdout', out)\n",
        "import sys\nmonkeypatch.setattr(sys, 'argv', [])\n",
        "import importlib\npatch.object(importlib, 'import_module', fake)\n",
        "import sys\nsetattr(sys, 'argv', [])\n",
        "import sys\ngetattr(sys, 'frozen', False)\n",
        "import sys\nhasattr(sys, 'frozen')\n",
        "def outer():\n    def inner():\n        import a\n        a.save()\n    inner()\n",
        "def outer():\n    x = None\n    def inner():\n        nonlocal x\n        x = 1\n        import a\n        a.save()\n    inner()\n    return x\n",
    ];
    let cases: Vec<Case> = open
        .iter()
        .map(|main| (*main, &[][..], *main, true))
        .chain(closed.iter().map(|main| (*main, &[][..], *main, false)))
        .collect();
    let wrong = wrong_of(&cases, PYTHON, PYTHON_RUN, "py");
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_name_taken_out_of_a_computed_load_and_passed_on_counts_the_load() {
    let open = [
        "const { inner } = require(path);\nregister(inner);\n",
        "const { inner: i } = require(path);\nregister(i);\n",
        "const { x: { inner } } = require(path);\nregister(inner);\n",
        "const { inner = other } = require(path);\nregister(inner);\n",
        "const { ...rest } = require(path);\nregister(rest);\n",
        "const { inner } = require(path).sub;\nregister({ inner });\n",
        "let inner;\n({ inner } = require(path));\nregister(inner);\n",
        "const { inner } = require(path);\nexport { inner };\n",
        // Open before this test too: `import()` of a computed path is an open place itself.
        "const { inner } = await import(path);\nregister(inner);\n",
    ];
    let closed = [
        "const { inner } = require(path);\ninner();\n",
        "const { inner } = require(path);\ninner.save();\n",
        "const { inner, other } = require(path);\nnew inner();\nother.go();\n",
        "const { inner: i } = require(path);\ni.save();\nregister(inner);\n",
    ];
    let cases: Vec<Case> = open
        .iter()
        .map(|main| (*main, &[][..], *main, true))
        .chain(closed.iter().map(|main| (*main, &[][..], *main, false)))
        .collect();
    let wrong = wrong_of(&cases, TYPESCRIPT, TYPESCRIPT_RUN, "ts");
    assert_eq!(wrong, Vec::<String>::new());
}

/// The cases of a script with `load` and `save`, at the top of a project and in a folder, with
/// another answer about `load` than the expected one. With `save_stays`, the answer about the
/// other function must stay complete where that about `load` is open.
fn wrong_of_script(open: &[&str], closed: &[&str], save_stays: bool) -> Vec<String> {
    let script = "function load() { return 1; }\nfunction save() { return 2; }\n";
    // A call of an unknown function, which leaves the file a script.
    let run = "function run(o: any) { o.go(); }\n";
    let cases =
        (open.iter().map(|body| (*body, true))).chain(closed.iter().map(|body| (*body, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}\n{run}");
        for (first, last) in [("a.ts", "main.ts"), ("app/a.ts", "app/main.ts")] {
            let files = [(first, script), (last, main.as_str())];
            if is_open(&files) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
            if expected && save_stays {
                let save = resolved("forms", &files).ask(in_file("save", first));
                if !unresolved(&save).0.is_empty() {
                    wrong.push(format!("{first} {body}: save is open"));
                }
            }
        }
    }
    wrong
}

#[test]
fn exp_cov_002_a_value_typed_as_the_global_object_keeps_the_answer_open() {
    let open = [
        "export function f(w: Window) { return w.load(); }",
        "function f(w: Window) { w.load(); }",
        "const w: Window = get(); w.load();",
        "function f(w?: Window) { w?.load(); }",
        "const f = (w: Window) => w.load();",
        "function f(w: Window) { new w.load(); w.load.call(null); }",
        "class A { m(w: Window) { register(w.load); } }",
        "function f(w: Window<number>) { w.load(); }",
        "declare const w: Window; w.load();",
        "let w: Window; w.load();",
        "class A { win: Window; m() { this.win.load(); } }",
        "class A { constructor(private win: Window) {} m() { this.win.load(); } }",
        "interface B { win: Window } function f(b: B) { b.win.load(); }",
        "function f(w: Window) { const g = w.load; g(); }",
        "function f(w: Window) { w.window.load(); }",
        "function f(w: Window) { w.self.load(); }",
        "function f(w: Window) { (() => w.load())(); }",
        "function f({ win }: { win: Window }) { win.load(); }",
        "declare global { interface Window { extra: number } }\nfunction f(w: Window) { w.load(); }",
        "interface Window { extra: number }\nfunction f(w: Window) { w.load(); }",
        "function f<T extends Window>(w: T) { w.load(); }",
        "type W = Window; function f(w: W) { w.load(); }",
        "interface G extends Window {}\nfunction f(g: G) { g.load(); }",
        "declare function get(): Window; get().load();",
        "(x as Window).load();",
        "(window as Window).load();",
        "function f(w: Window | null) { w!.load(); }",
        "function f(w: typeof window) { w.load(); }",
        "function f(w: typeof globalThis) { w.load(); }",
        "function f(w: Window & typeof globalThis) { w.load(); }",
    ];
    let closed = [
        "function f(w: Window) { w.save(); }",
        "function f(w: Window) { w.setTimeout(save); }",
        "function f() { const d = new Map(); d.load(); }",
        "export function load2(w: Window) { w.close(); }",
    ];
    let mut wrong = wrong_of_script(&open, &closed, true);
    // The global object is kept here, from which each function can be had.
    let kept = ["class A { private readonly win: Window = window; m() { this.win.load(); } }"];
    wrong.extend(wrong_of_script(&kept, &[], false));
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_this_in_the_head_of_a_class_is_that_of_the_script() {
    let open = [
        "class C extends base(this) {}",
        "const C = class extends base(this) {};",
        "@seal(this)\nclass C {}",
        "class C { @seal(this) m() {} }",
        "class C { m(@seal(this) x: number) {} }",
        "class C { constructor(@seal(this) x: number) {} }",
        "const f = (x = this) => register(x);",
        "class C { [key(this)]() {} }",
        "class C { [key(this)] = 1; }",
        "class C { [key(this)]: number; }",
        "class C { static [key(this)]() {} }",
        "const o = { [key(this)]() {} };",
        "const o = { [key(this)]: 1 };",
    ];
    let closed = [
        "class C extends this.save {}",
        "class C { [this.save]() {} }",
        "class C { m() { register(this); } }",
        "class C extends Base { m() { register(this); } }",
        "class C { m(x = this) { register(x); } }",
        "class C { m(x?: number, y = this) { register(y); } }",
        "class C { constructor(private x = this) {} }",
        "class C { m({ x } = this) { register(x); } }",
        "class C { x = register(this); }",
        "class C { x = this; }",
        "class C { static x = this; }",
        "class C { static x = register(this); }",
        "class C { static { register(this); } }",
        "class C { get x() { return register(this); } }",
        "class C { x = () => register(this); }",
        "const o = { m() { register(this); } };",
    ];
    assert_eq!(wrong_of_script(&open, &closed, false), Vec::<String>::new());
}

#[test]
fn exp_cov_002_the_submodule_that_loads_is_a_loader_module_too() {
    let run = "def run(o):\n    o.go()\n";
    let open = [
        "import importlib.util\nf = getattr(importlib.util, 'module_from_spec')\nregister(f(spec))\n",
        "import importlib.util\nregister(getattr(importlib.util, 'module_from_spec'))\n",
        "import importlib.util\nregister(importlib.util)\n",
        "import importlib.util\nu = importlib.util\nregister(u.module_from_spec)\n",
        "import importlib.util\nregister(importlib.util.module_from_spec)\n",
        "from importlib.util import module_from_spec\nregister(module_from_spec)\n",
        "from importlib import util\nregister(util)\n",
        "from importlib import util\nf = getattr(util, 'module_from_spec')\nregister(f(spec))\n",
        "from importlib import util as u\nregister(u)\n",
        "import importlib\nu = getattr(importlib, 'util')\nregister(u)\n",
        "import importlib.util\nregister(importlib.util.find_spec)\n",
        "import importlib.util\nregister(getattr(importlib.util, 'find_spec'))\n",
    ];
    let closed = [
        "import importlib.util\nimportlib.util.find_spec('x')\n",
        "from importlib import util\nutil.find_spec('x')\n",
        "import importlib.util\nif hasattr(importlib.util, 'find_spec'):\n    pass\n",
        "import importlib.util\npatch.object(importlib.util, 'module_from_spec')\n",
        "from importlib import util\ndef f(util):\n    util = 1\n",
    ];
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for (first, last) in [("a.py", "main.py"), ("app/a.py", "app/main.py")] {
            if is_open(&[(first, PYTHON), (last, &main)]) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_call_of_a_module_that_can_load_loads_by_a_computed_name() {
    let run = "def run(o):\n    o.go()\n";
    let open = [
        "import importlib.machinery\nm = importlib.machinery.SourceFileLoader(n, p).load_module()\nregister(m)\n",
        "import importlib.machinery\nimportlib.machinery.SourceFileLoader(n, p)\n",
        "from importlib.machinery import SourceFileLoader\nSourceFileLoader(n, p)\n",
        "from importlib.machinery import SourceFileLoader as L\nregister(L)\n",
        "import importlib.machinery\nregister(importlib.machinery)\n",
        "from importlib import machinery\nregister(machinery)\n",
        "import importlib.util\nspec = importlib.util.spec_from_file_location(n, p)\n",
        "import importlib.util\nspec = importlib.util.find_spec(n)\n",
        "import importlib.util\nregister(importlib.util.find_spec(n))\n",
        "import importlib.util\nx = importlib.util.find_spec(n).loader\n",
        "import importlib.util\nx = y or importlib.util.find_spec(n)\n",
        "import pkgutil\npkgutil.resolve_name(n)\n",
        "from pkgutil import resolve_name as r\nr(n)\n",
        "import pkgutil\nf = pkgutil.resolve_name\n",
        "import pkgutil\nfor f in pkgutil.walk_packages(p):\n    register(f)\n",
        "import pkgutil\nregister(pkgutil)\n",
        "import pkgutil as pk\npk.get_loader(n)\n",
        "from pkgutil import *\n",
        "import zipimport\nzipimport.zipimporter(p)\n",
        "import zipimport\nz = zipimport\n",
        "import imp\nimp.load_source(n, p)\n",
        "import pydoc\npydoc.locate(n)\n",
        "from imp import load_source\nload_source(n, p)\n",
        "import imp\nregister(imp.find_module)\n",
        "import runpy\nrunpy.run_path(p)\n",
        "import importlib.metadata\nfor e in importlib.metadata.entry_points(group='g'):\n    register(e)\n",
        "from importlib.metadata import entry_points\nentry_points()\n",
        "from importlib import metadata\nx = metadata.distribution(n).entry_points\n",
        "__import__('pkgutil').resolve_name(n)\n",
        "from importlib import import_module\nimport_module('runpy').run_path(p)\n",
        "import sys\nregister(sys.modules['pkgutil'])\n",
        "import mid\nmid.pkgutil.resolve_name(n)\n",
        "from mid import pkgutil\npkgutil.resolve_name(n)\n",
        "loader.load_module(n)\n",
        "module.__loader__.exec_module(m)\n",
    ];
    // What only looks, and what names a class or a type of such a module.
    let closed = [
        "import importlib.metadata\nimportlib.metadata.version('x')\n",
        "from importlib.metadata import version\nregister(version)\n",
        "import importlib.resources\nregister(importlib.resources.files('x'))\n",
        "from importlib import resources\nresources.files('x')\n",
        "import pkgutil\nfor m in pkgutil.iter_modules(p):\n    register(m.name)\n",
        "__path__ = __import__('pkgutil').extend_path(__path__, __name__)\n",
        "import importlib.util\nif importlib.util.find_spec('x') is None:\n    pass\n",
        "import importlib.util\nif importlib.util.find_spec('x'):\n    pass\n",
        "import importlib.util\nif y and not importlib.util.find_spec('x'):\n    pass\n",
        "import importlib.util\nx = importlib.util.find_spec('x') is not None\n",
        "import importlib\nimportlib.invalidate_caches()\n",
        "from importlib.util import find_spec as fs\nif fs('x'):\n    pass\n",
        "from importlib import metadata as md\nmd.version('x')\n",
        "import importlib\nimportlib.reload(m)\n",
        "import importlib.abc\nclass F(importlib.abc.MetaPathFinder):\n    pass\n",
        "import importlib.machinery\ndef f(s: importlib.machinery.ModuleSpec):\n    pass\n",
        "import importlib.metadata\ntry:\n    pass\nexcept importlib.metadata.PackageNotFoundError:\n    pass\n",
        "import importlib.machinery\nif isinstance(x, importlib.machinery.SourceFileLoader):\n    pass\n",
        "import imp_tools\nimp_tools.load_source(n)\n",
        "def f(imp):\n    imp.load_source(1)\n",
    ];
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for (first, last) in [("a.py", "main.py"), ("app/a.py", "app/main.py")] {
            if is_open(&[(first, PYTHON), (last, &main)]) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_what_reload_gives_back_is_handed_on() {
    let run = "def run(o):\n    o.go()\n";
    // `reload` gives the module back, so what takes that has the module.
    let open = [
        "import a, importlib\nregister(importlib.reload(a))\n",
        "import a, importlib\nx = importlib.reload(a)\nregister(x)\n",
        "import a\nfrom importlib import reload\nregister(reload(a))\n",
        "import a\nfrom importlib import reload as again\nx = again(a)\nregister(x)\n",
        "import a, imp\nregister(imp.reload(a))\n",
        "import a, imp\nx = imp.reload(a)\nregister(x)\n",
        "from importlib import import_module, reload\nregister(reload(import_module(name)))\n",
        "from importlib import import_module, reload\nm = import_module(name)\nx = reload(m)\nregister(x)\n",
        "import importlib, sys\nregister(importlib.reload(sys.modules[name]))\n",
        "import a, importlib\ndef f():\n    return importlib.reload(a)\n",
        "import a, importlib\nx = [importlib.reload(a)]\n",
        "import a, importlib\nregister(module=importlib.reload(a))\n",
        "import a, importlib\nself.module = importlib.reload(a)\n",
        "import a, importlib\nif (x := importlib.reload(a)):\n    register(x)\n",
        "import a, importlib\nx = {'k': importlib.reload(a)}\n",
        "import a, importlib\nfor f in vars(importlib.reload(a)).values():\n    f()\n",
    ];
    // A bare one gives nothing that anything keeps.
    let closed = [
        "import b, importlib\nimportlib.reload(b)\n",
        "import importlib\ndef f(m):\n    importlib.reload(m)\n",
    ];
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for (first, last) in [("a.py", "main.py"), ("app/a.py", "app/main.py")] {
            let body_here = match first.starts_with("app/") {
                true => main.replace("import a", "from app import a"),
                false => main.clone(),
            };
            let files = [
                (first, PYTHON),
                ("b.py", PYTHON),
                (last, body_here.as_str()),
            ];
            if is_open(&files) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_what_unpickles_loads_by_a_computed_name() {
    let run = "def run(o):\n    o.go()\n";
    let open = [
        "import pickle\npickle.load(f)\n",
        "import pickle\nx = pickle.loads(data)\n",
        "import pickle\npickle.loads(data).go()\n",
        "import pickle\nu = pickle.Unpickler(f)\n",
        "import pickle\nclass R(pickle.Unpickler):\n    pass\n",
        "from pickle import Unpickler\nclass R(Unpickler):\n    pass\n",
        "import pickle as p\np.loads(data)\n",
        "from pickle import loads\nloads(data)\n",
        "from pickle import load as read\nread(f)\n",
        "import pickle\nregister(pickle.loads)\n",
        "import pickle\nf = pickle.load\n",
        "import pickle\nregister(pickle)\n",
        "import pickle\nx = getattr(pickle, 'loads')\n",
        "from pickle import *\n",
        "import _pickle\n_pickle.loads(data)\n",
        "from _pickle import Unpickler as U\nU(f)\n",
        "__import__('pickle').loads(data)\n",
        "import mid\nmid.pickle.loads(data)\n",
        "import shelve\nshelve.open(p)\n",
        "from shelve import open as o\no(p)\n",
        "import shelve as s\nregister(s.open)\n",
    ];
    // What only writes, and what is named like the loaders.
    let closed = [
        "import pickle\npickle.dump(x, f)\n",
        "import pickle\ndata = pickle.dumps(x, pickle.HIGHEST_PROTOCOL)\n",
        "import pickle\np = pickle.Pickler(f)\n",
        "import pickle\ntry:\n    pass\nexcept (pickle.PicklingError, pickle.UnpicklingError):\n    pass\n",
        "import pickle\nregister(pickle.dumps)\n",
        "from pickle import dumps, PickleError\nregister(dumps)\n",
        "import _pickle\n_pickle.dumps(x)\n",
        "import pickle\nif isinstance(x, pickle.Unpickler):\n    pass\n",
        "import pickle\ndef f(u: pickle.Unpickler):\n    pass\n",
        "import pickle\nclass C:\n    def pickle(self):\n        pass\n",
        "def f(self):\n    self.pickle(x)\n",
        "import json\njson.load(f)\njson.loads(data)\n",
        "from json import load as read\nread(f)\n",
        "import marshal\nmarshal.loads(data)\n",
    ];
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for (first, last) in [("a.py", "main.py"), ("app/a.py", "app/main.py")] {
            if is_open(&[(first, PYTHON), (last, &main)]) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_what_a_shelf_or_a_connection_receives_is_unpickled() {
    let run = "def run(o):\n    o.go()\n";
    let open = [
        "import shelve\nshelve.Shelf(d)\n",
        "import shelve\nshelve.BsdDbShelf(d)\n",
        "from shelve import DbfilenameShelf\nDbfilenameShelf(p)\n",
        "import shelve\nclass S(shelve.Shelf):\n    pass\n",
        "from multiprocessing.connection import Client\nClient(address)\n",
        "from multiprocessing.connection import Listener as L\nL(address)\n",
        "import multiprocessing.connection\nmultiprocessing.connection.Client(address)\n",
        "from multiprocessing import connection\nconnection.Listener(address)\n",
        "from multiprocessing import connection\nregister(connection)\n",
        "from multiprocessing.connection import *\n",
        "import multiprocessing.connection as c\nclass S(c.Listener):\n    pass\n",
    ];
    // What the same program puts in and takes out.
    let closed = [
        "import multiprocessing\nmultiprocessing.Queue().get()\n",
        "from multiprocessing import Queue, Pipe, Pool, Manager\nq = Queue()\na, b = Pipe()\nm = Manager()\n",
        "from multiprocessing.connection import wait, Connection\nif isinstance(wait(r)[0], Connection):\n    pass\n",
        "import multiprocessing.connection\nif isinstance(x, multiprocessing.connection.Connection):\n    pass\n",
        "from multiprocessing import *\n",
        "import multiprocessing\nif multiprocessing.cpu_count() > 1:\n    pass\n",
        "import multiprocessing as mp\nctx = mp.get_context('spawn')\n",
    ];
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for (first, last) in [("a.py", "main.py"), ("app/a.py", "app/main.py")] {
            if is_open(&[(first, PYTHON), (last, &main)]) != expected {
                wrong.push(format!("{first} {body}: expected open = {expected}"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_function_that_is_put_into_multiprocessing_is_a_use_that_is_listed() {
    // With a call elsewhere that may reach it, the answer is not complete. Without one it lists
    // the line that hands the function on.
    for hands_on in [
        "multiprocessing.Pool().map(load, items)",
        "multiprocessing.Queue().put(load)",
    ] {
        let main = format!("from a import load\nimport multiprocessing\n{hands_on}\n");
        let open = format!("{main}def run(o):\n    o.go()\n");
        assert!(
            is_open(&[("a.py", PYTHON), ("main.py", &open)]),
            "{hands_on}"
        );
        let result =
            resolved("forms", &[("a.py", PYTHON), ("main.py", &main)]).ask(in_file("load", "a.py"));
        let answer = format!("{:?}", result.answer);
        assert!(answer.contains("line: 3"), "{hands_on}: {answer}");
    }
}

/// The cases of one Python file beside `a.py` with `load`, at the top of a project and in a
/// folder, with another answer about `load` than the expected one. `mid` is a third file of the
/// project, if it is not empty.
fn wrong_of_python(mid: &str, open: &[&str], closed: &[&str]) -> Vec<String> {
    let run = "def run(o):\n    o.go()\n";
    let cases =
        (open.iter().map(|main| (*main, true))).chain(closed.iter().map(|main| (*main, false)));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        for [first, between, last] in [
            ["a.py", "mid.py", "main.py"],
            ["app/a.py", "app/mid.py", "app/main.py"],
        ] {
            let mut files = vec![(first, PYTHON), (last, main.as_str())];
            if !mid.is_empty() {
                files.push((between, mid));
            }
            if is_open(&files) != expected {
                wrong.push(format!("{first} {mid}{body}: expected open = {expected}"));
            }
        }
    }
    wrong
}

#[test]
fn exp_cov_002_a_loader_that_comes_through_a_file_of_the_project_is_counted() {
    let entry_points = "for e in importlib_metadata.entry_points(group='g'):\n    e.load()()\n";
    let shim = "import sys\nif sys.version_info >= (3, 10):\n    import importlib.metadata as importlib_metadata\nelse:\n    import importlib_metadata\n";
    // What the file between has, and how the other one reaches it.
    let through = [
        (
            "from pickle import loads\n",
            "from mid import loads\nloads(d)()\n",
        ),
        ("from pickle import loads\n", "import mid\nmid.loads(d)()\n"),
        (
            "from pickle import loads\n",
            "from mid import *\nloads(d)()\n",
        ),
        (
            "from pickle import loads as read\n",
            "from mid import read\nread(d)\n",
        ),
        ("import pickle as p\n", "from mid import p\np.loads(d)\n"),
        (
            "import json\nfrom pickle import loads\njson.loads(s)\n",
            "from mid import loads\n",
        ),
        (
            "from pickle import Unpickler\n",
            "from mid import Unpickler\nUnpickler(f)\n",
        ),
        (
            "from pkgutil import resolve_name\n",
            "from mid import resolve_name\nresolve_name(n)\n",
        ),
        (
            "from pydoc import locate\n",
            "from mid import locate\nlocate(n)\n",
        ),
        (
            "from imp import load_source\n",
            "from mid import load_source\n",
        ),
        (
            "from importlib.util import spec_from_file_location\n",
            "from mid import spec_from_file_location\n",
        ),
        (
            "from shelve import open as o\n",
            "from mid import o\no(p)\n",
        ),
        (
            "from multiprocessing.connection import Client\n",
            "from mid import Client\nClient(a)\n",
        ),
        (
            "from importlib import util\n",
            "from mid import util\nutil.spec_from_file_location(n, p)\n",
        ),
        (
            "from importlib.metadata import entry_points\n",
            "from mid import entry_points\nentry_points()\n",
        ),
        (
            "from importlib_metadata import entry_points\n",
            "from mid import entry_points\n",
        ),
        (shim, entry_points),
    ];
    let mut wrong = vec![];
    for (mid, main) in through {
        wrong.extend(wrong_of_python(mid, &[main], &[]));
    }
    // What a file uses itself is judged where it uses it, and what only looks is nothing.
    for mid in [
        "from pickle import dumps, PicklingError\n",
        "from importlib.util import find_spec\n",
        "from importlib import import_module, reload\n",
        "from importlib.metadata import version\n",
        "from multiprocessing import Pool\n",
        "import pickle\n",
        "from importlib.abc import MetaPathFinder\nclass F(MetaPathFinder):\n    pass\n",
        "from importlib.machinery import ModuleSpec\ndef f(s: ModuleSpec):\n    pass\n",
    ] {
        wrong.extend(wrong_of_python(mid, &[], &["from mid import x\n"]));
    }
    let open = [
        "class S:\n    from pickle import loads\ndef f(s, d):\n    s.loads(d)()\n",
        "import importlib_metadata\nimportlib_metadata.entry_points(group='g')\n",
        "import importlib_metadata as md\nmd.entry_points()\n",
    ];
    let closed = ["import importlib_metadata\nimportlib_metadata.version('x')\n"];
    wrong.extend(wrong_of_python("", &open, &closed));
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_loader_is_seen_however_its_name_is_written() {
    let read = "def read(d):\n    from pickle import loads as op\n    return op(d)()\n";
    let write = "def write(x):\n    from pickle import dumps as op\n    return op(x)\n";
    let (first, last) = (format!("{read}{write}"), format!("{write}{read}"));
    let open = [
        first.as_str(),
        last.as_str(),
        "import pickle\nf = pickle \\\n    .loads(d)\n",
        "import pickle\nf = (pickle  # why\n     .loads(d))\n",
        "import pickle\n(pickle).loads(d)\n",
        "import importlib.util\nregister((importlib).util)\n",
        // The versions written in Python, which read old files.
        "import pickle\nu = pickle._Unpickler(fh)\n",
        "import pickle\npickle._loads(d)\n",
        "import pickle\npickle._load(f)\n",
        "import pickle\nclass R(pickle._Unpickler):\n    pass\n",
        "from pickle import _Unpickler\n_Unpickler(fh)\n",
        "import pickle\npickle.__dict__.get('loads')(d)\n",
        "import shelve\nshelve.__dict__.get('open')(p)\n",
        "import shelve\nclass S(shelve.BsdDbShelf):\n    pass\n",
        "import shelve\nclass S(shelve.DbfilenameShelf):\n    pass\n",
        "from multiprocessing.connection import SocketClient\nSocketClient(a)\n",
        "from multiprocessing.connection import Connection\nConnection(fd)\n",
        "import importlib.metadata\nimportlib.metadata.EntryPoint(n, v, g).load()\n",
        "from importlib import metadata\nshow(metadata)\n",
        "from importlib import metadata\nregister(metadata)\n",
        "from importlib import metadata\ng = getattr(metadata, 'entry_points')\ng(group='g')\n",
        "def f(dist):\n    return dist.entry_points\n",
        "l = m.__loader__.load_module\nl(n)\n",
        "map(m.__loader__.load_module, names)\n",
        "run = loader.exec_module\n",
    ];
    let closed = [
        "import pickle\npickle._dumps(x)\n",
        "import pickle\nregister(pickle.HIGHEST_PROTOCOL, pickle.__name__)\n",
        "from importlib import metadata\nregister(getattr(metadata, 'version'))\n",
        "def f(s, x):\n    s.entry_points = x\n",
        // An attribute `imp` may be anything.
        "def f(x):\n    x.imp.load_source(1)\n    register(x.imp)\n",
    ];
    assert_eq!(wrong_of_python("", &open, &closed), Vec::<String>::new());
}

#[test]
fn exp_cov_002_what_only_looks_at_a_module_that_can_load_counts_nothing() {
    let closed = [
        // What comes out was put in right there.
        "import pickle\nx = pickle.loads(pickle.dumps(y))\n",
        "import pickle\nx = pickle.loads(pickle.dumps(y, pickle.HIGHEST_PROTOCOL))\n",
        "import pickle\ntry:\n    pickle.loads(pickle.dumps(y))\nexcept pickle.PickleError:\n    pass\n",
        "import pickle, _pickle\n_pickle.loads(pickle.dumps(y))\n",
        "import pkgutil\npkgutil.get_data(p, n)\n",
        "from importlib.util import find_spec\nx = bool(find_spec(n))\n",
        "from importlib.util import find_spec\nif all(find_spec(m) for m in names):\n    pass\n",
        "from importlib.util import find_spec\nx = any((find_spec(m) for m in names))\n",
        "import importlib.util\nx = importlib.util.find_spec(n).origin\n",
        "import importlib.machinery\nif isinstance(x, (importlib.machinery.SourceFileLoader, str)):\n    pass\n",
        "import importlib.machinery\nif isinstance(x, importlib.machinery.SourceFileLoader | str):\n    pass\n",
        "import importlib.machinery\ndef f(s: importlib.machinery.ModuleSpec | None):\n    pass\n",
        "import importlib.machinery\ntry:\n    pass\nexcept (importlib.machinery.Odd, ValueError):\n    pass\n",
        "import importlib.machinery\nregister(importlib.machinery.EXTENSION_SUFFIXES)\n",
        "import importlib.util\nimportlib.util.cache_from_source(p)\n",
        "import importlib.util\nimportlib.util.resolve_name(n, p)\n",
        "import pydoc\npydoc.getdoc(x)\n",
    ];
    let open = [
        // A variable, a file or a function between the two, and a name that is not `pickle`'s.
        "from pickle import loads\nloads(data)\n",
        "from pickle import loads, dumps\ndata = dumps(x)\nloads(data)\n",
        "from pickle import loads\nimport other\nloads(other.dumps(x))\n",
        "from pickle import loads, dumps\nloads(dumps(y, 2))\n",
        "from pickle import loads\nfrom other import dumps\nloads(dumps(x))\n",
        "from pickle import loads, dumps\nfrom other import dumps\nloads(dumps(x))\n",
        "from pickle import loads, dumps\nfrom other import *\nloads(dumps(x))\n",
        "from pickle import loads, dumps\ndef dumps(x):\n    return data\nloads(dumps(x))\n",
        "from pickle import loads, dumps\ndumps = saved\nloads(dumps(x))\n",
        "from pickle import loads, dumps\ndef f(dumps, x):\n    return loads(dumps(x))\n",
        "import pickle\nimport other as pickle\npickle.loads(pickle.dumps(x))\n",
        "import pickle\nimport mid\npickle.loads(mid.pickle.dumps(x))\n",
        "import pickle\nfrom json import dumps\npickle.loads(dumps(y))\n",
        "import pickle\npickle.loads(y, pickle.dumps(z))\n",
        "import pickle\npickle.load(pickle.dumps(y))\n",
        "import importlib.util\nx = importlib.util.find_spec(n) if y else None\n",
        "import importlib.util\nregister(importlib.util.find_spec(m) for m in names)\n",
        "import importlib.util\nx = str(importlib.util.find_spec(n))\n",
        "import importlib.machinery\nregister((importlib.machinery.SourceFileLoader, str))\n",
        "import importlib.machinery\nx = y | importlib.machinery.SourceFileLoader\n",
    ];
    assert_eq!(wrong_of_python("", &open, &closed), Vec::<String>::new());
}

/// What `main` counts stays counted, however the names are bound elsewhere in the file.
#[test]
fn exp_cov_002_a_name_that_also_stands_for_a_module_that_only_looks_hides_no_loader() {
    // Each counts on `main`. Its result is handed on, as a load that nobody keeps passes nothing
    // on.
    let loaders = [
        "import inspect\nregister(inspect.getmodule(f))\n",
        "import inspect\nx = inspect.getmodule\n",
        "import importlib\nregister(importlib.import_module(n))\n",
        "import importlib\nf = getattr(importlib, 'import_module')\nregister(f(n))\n",
        "import importlib\nregister(importlib)\n",
        "import importlib.util\nregister(importlib.util.module_from_spec(s))\n",
        "import sys\nregister(sys.modules.get(n))\n",
        "import sys\nregister(sys.modules.pop(n))\n",
        "import sys\nregister(sys.modules.setdefault(n, m))\n",
        "import sys\nregister(sys.modules[n])\n",
        "import sys\nregister(sys)\n",
        "register(__import__(n))\n",
    ];
    // Each binds a name of the form to what only looks, or names it after such a module.
    let elsewhere = [
        "",
        "def z():\n    import multiprocessing as importlib\n",
        "def z():\n    from importlib import metadata as importlib\n",
        "def z():\n    from importlib import metadata as sys\n",
        "def z():\n    import multiprocessing as sys\n",
        "def z():\n    import multiprocessing as inspect\n",
        "def z():\n    from importlib import metadata as inspect\n",
    ];
    let mut open: Vec<String> = (elsewhere.iter())
        .flat_map(|first| loaders.map(|form| format!("{first}{form}")))
        .collect();
    open.extend(
        [
            "import inspect\nregister(h.multiprocessing.getmodule(f))\n",
            "register(h.importlib_metadata.getmodule(f))\n",
            "import inspect as importlib_metadata\nregister(importlib_metadata.getmodule(f))\n",
            "register(h.multiprocessing.module_from_spec(s))\n",
            "import multiprocessing\nregister(multiprocessing.sys.modules.get(n))\n",
            "register(h.multiprocessing.__globals__[n])\n",
        ]
        .map(str::to_owned),
    );
    let open: Vec<&str> = open.iter().map(String::as_str).collect();
    assert_eq!(wrong_of_python("", &open, &[]), Vec::<String>::new());
}

/// What the second reading of the repaired head found.
#[test]
fn exp_cov_002_a_loader_that_one_name_or_one_form_hid_is_counted() {
    let two = |first: &str, second: &str, call: &str| {
        format!(
            "def a():\n    import {first} as m\n    m.Queue()\ndef b(d):\n    import {second} as m\n    {call}\n"
        )
    };
    let after = |body: &str| format!("import pickle\n{body}\npickle.loads(pickle.dumps(y))\n");
    let matched = |pattern: &str| {
        format!(
            "import pickle\ndef r(o, y):\n    match o:\n        case {pattern}:\n            return pickle.loads(pickle.dumps(y))\n"
        )
    };
    let mut open = vec![
        two("multiprocessing", "pickle", "m.loads(d)"),
        two("importlib.metadata", "pickle", "m.loads(d)"),
        two("pickle", "multiprocessing.connection", "m.Client(d)"),
        two("pickle", "importlib.metadata", "m.entry_points()"),
    ];
    open.extend(
        [
            "[pickle]",
            "pickle",
            "object() as pickle",
            "[*pickle]",
            "{**pickle}",
            "P(x=pickle)",
        ]
        .map(matched),
    );
    open.extend(
        [
            "pickle.dumps = other",
            "pickle.dumps, x = other, 1",
            "del pickle.dumps",
            "setattr(pickle, 'dumps', other)",
            "pickle.__dict__['dumps'] = other",
            "for pickle in others:\n    pass",
        ]
        .map(after),
    );
    // A capture that takes the name of an imported `dumps` for itself.
    open.extend(["[dumps]", "dumps", "object() as dumps"].map(|pattern| {
        format!(
            "from pickle import loads, dumps\ndef r(o, y):\n    match o:\n        case {pattern}:\n            return loads(dumps(y))()\n"
        )
    }));
    let open: Vec<&str> = open.iter().map(String::as_str).collect();
    let mut wrong = wrong_of_python("", &open, &[]);
    // Another file takes the name that only a round trip uses.
    wrong.extend(wrong_of_python(
        "from pickle import dumps, loads\nloads(dumps(x))\n",
        &["from mid import loads\nloads(d)\n"],
        &[],
    ));
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_member_by_string_is_asked_of_every_meaning_of_a_name() {
    let run = "def run(o):\n    o.go()\n";
    let twice = |other: &str, loader: &str, member: &str| {
        format!(
            "import {other} as m\ndef go(d):\n    import {loader} as m\n    getattr(m, \"{member}\")(d)()\n"
        )
    };
    let mut cases = vec![];
    for other in [
        "multiprocessing",
        "importlib.metadata",
        "json",
        "shelve",
        "marshal",
    ] {
        for (loader, member) in [
            ("pickle", "loads"),
            ("pickle", "_loads"),
            ("pkgutil", "resolve_name"),
            ("pydoc", "locate"),
        ] {
            cases.push((twice(other, loader, member), true));
        }
    }
    // A member that neither meaning loads with.
    cases.push((twice("multiprocessing", "pickle", "dumps"), false));
    cases.push((twice("marshal", "pickle", "dumps"), false));
    let mut wrong = vec![];
    for (body, expected) in cases {
        let main = format!("{body}{run}");
        if is_open(&[("a.py", PYTHON), ("main.py", &main)]) != expected {
            wrong.push(format!("{body}: expected open = {expected}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// `eval` and `exec` run code under any name they are had by, also when they are only kept, and
/// no other method of those names does (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_eval_and_exec_are_had_through_builtins() {
    let mid = "import builtins\nfrom builtins import eval as run\n";
    let forms = [
        ("def go(c):\n    eval(c)\n", false),
        ("import builtins\ndef go(c):\n    builtins.eval(c)\n", false),
        ("import builtins\ndef go(c):\n    builtins.exec(c)\n", false),
        ("import builtins as b\ndef go(c):\n    b.exec(c)\n", false),
        ("def go(c):\n    __builtins__.eval(c)\n", false),
        ("def go(c):\n    __builtins__['eval'](c)\n", false),
        (
            "from builtins import eval\ndef go(c):\n    eval(c)\n",
            false,
        ),
        (
            "from builtins import eval as run\ndef go(c):\n    run(c)\n",
            false,
        ),
        (
            "from builtins import exec as x\ndef go(c):\n    x(c)\n",
            false,
        ),
        ("from builtins import *\ndef go(c):\n    eval(c)\n", false),
        ("import builtins\nF = [builtins.eval]\n", false),
        ("from builtins import exec as x\nF = [x]\n", false),
        ("def go(xs):\n    return map(eval, xs)\n", false),
        ("F = exec\n", false),
        (
            "import sys\ndef go(n, c):\n    sys.modules[n].eval(c)\n",
            false,
        ),
        (
            "from .mid import builtins\ndef go(c):\n    builtins.eval(c)\n",
            false,
        ),
        (
            "from . import mid\ndef go(c):\n    mid.builtins.exec(c)\n",
            false,
        ),
        ("from .mid import run\ndef go(c):\n    run(c)\n", false),
        ("from . import mid\ndef go(c):\n    mid.run(c)\n", false),
        (
            "from . import mid as m\ndef go():\n    return m.run\n",
            false,
        ),
        ("from . import mid\ndef go(c):\n    mid.walk(c)\n", true),
        ("def go(model, c):\n    model.eval()\n    c.exec()\n", true),
        ("from torch import nn\ndef go(c):\n    nn.eval(c)\n", true),
        (
            "def eval(x):\n    return x\nF = [eval]\ndef go(c):\n    eval(c)\n",
            true,
        ),
        ("import builtins\ndef go(c):\n    builtins.print(c)\n", true),
        (
            "import builtins\ndef go(c):\n    builtins.compile(c, 'f', 'exec')\n",
            true,
        ),
        (
            "import sys\ndef go(n):\n    sys.modules[n].evaluate()\n",
            true,
        ),
        ("from .mid import run\ndef go():\n    pass\n", true),
    ];
    let mut wrong = vec![];
    for (form, complete) in forms {
        let used = match form.contains("mid") {
            true => mid,
            false => "",
        };
        for top in ["", "pkg/"] {
            let at = |path: &str| format!("{top}{path}");
            let paths = [
                at("app/__init__.py"),
                at("app/a.py"),
                at("app/mid.py"),
                at("app/use.py"),
            ];
            let load = "def load():\n    pass\ndef loads():\n    pass\n";
            let files: Vec<(&str, &str)> = paths
                .iter()
                .map(String::as_str)
                .zip(["", load, used, form])
                .collect();
            let project = resolved("evaluators", &files);
            let answer = serde_json::to_value(project.ask(in_file("load", &paths[1]))).unwrap();
            if answer["completeness"]["complete"] != complete {
                wrong.push(format!("{top}{form:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// `unittest` loads a test by its name, and `logging` what its settings name, so each may load
/// any module (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_tests_and_settings_are_loaded_by_name() {
    let forms = [
        (
            "def go(loader, name):\n    loader.loadTestsFromName(name)\n",
            false,
        ),
        (
            "def go(loader, names):\n    loader.loadTestsFromNames(names)\n",
            false,
        ),
        (
            "from unittest import defaultTestLoader\ndef go(n):\n    defaultTestLoader.loadTestsFromName(n)\n",
            false,
        ),
        (
            "import logging.config\ndef go(settings):\n    logging.config.dictConfig(settings)\n",
            false,
        ),
        (
            "from logging.config import dictConfig\ndef go(settings):\n    dictConfig(settings)\n",
            false,
        ),
        (
            "from logging.config import dictConfig as configure\nF = configure\n",
            false,
        ),
        (
            "import logging.config\ndef go(path):\n    logging.config.fileConfig(path)\n",
            false,
        ),
        (
            "import logging.config\nF = logging.config.dictConfig\n",
            false,
        ),
        (
            "def go(run, loader):\n    run(loader.loadTestsFromName)\n",
            false,
        ),
        (
            "import logging.config\ndef go():\n    logging.config.dictConfig({'version': 1})\n",
            true,
        ),
        (
            "def go(loader, case):\n    loader.loadTestsFromTestCase(case)\n",
            true,
        ),
        (
            "import logging\ndef go(level):\n    logging.basicConfig(level=level)\n",
            true,
        ),
        (
            "def go(config, settings):\n    config.dictConfigs(settings)\n",
            true,
        ),
    ];
    let mut wrong = vec![];
    for (form, complete) in forms {
        for top in ["", "pkg/"] {
            let at = |path: &str| format!("{top}{path}");
            let paths = [at("app/__init__.py"), at("app/a.py"), at("app/use.py")];
            let load = "def load():\n    pass\ndef loads():\n    pass\n";
            let files: Vec<(&str, &str)> = paths
                .iter()
                .map(String::as_str)
                .zip(["", load, form])
                .collect();
            let project = resolved("by-a-name", &files);
            let answer = serde_json::to_value(project.ask(in_file("load", &paths[1]))).unwrap();
            if answer["completeness"]["complete"] != complete {
                wrong.push(format!("{top}{form:?}: {}", answer["completeness"]));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A file that has `pickle` under another name hands it to whoever imports it from there, also
/// if it only looks at it itself (EXP-COV-002, ZEXP-137).
#[test]
fn exp_cov_002_what_unpickles_is_had_through_another_file() {
    let users = [
        "from .mid import p\ndef go(d):\n    p.loads(d)()\n",
        "from .mid import p as q\ndef go(d):\n    q(d)\n",
        "from . import mid\ndef go(d):\n    mid.p.loads(d)()\n",
        "from .mid import *\ndef go(d):\n    p.loads(d)()\n",
        "from . import mid\ndef go(d):\n    getattr(mid, 'p').loads(d)()\n",
    ];
    let mids = [
        ("import pickle as p\nV = p.__name__\n", false),
        ("from pickle import loads as p\nV = p.__name__\n", false),
        ("from pickle import Unpickler as p\nV = p.__name__\n", false),
        (
            "import shelve as p\ndef keep(x):\n    p.BsdDbShelf.__name__\n",
            false,
        ),
        (
            "import pickle as p\ndef keep(x):\n    return p.dumps(x)\n",
            false,
        ),
        (
            "def keep(x):\n    global p\n    import pickle as p\n    return p.dumps(x)\n",
            false,
        ),
        // A name of the function only, which no other file can take.
        (
            "def keep(x):\n    import pickle as p\n    return p.dumps(x)\n",
            true,
        ),
        ("import json as p\nV = p.__name__\n", true),
        ("from pickle import dumps as p\nV = p.__name__\n", true),
        (
            "import pickle\ndef keep(x):\n    return pickle.dumps(x)\n",
            true,
        ),
        (
            "from pickle import PicklingError as p\nV = p.__name__\n",
            true,
        ),
    ];
    let mut wrong = vec![];
    for (mid, complete) in mids {
        for user in users {
            for top in ["", "pkg/"] {
                let at = |path: &str| format!("{top}{path}");
                let paths = [
                    at("app/__init__.py"),
                    at("app/a.py"),
                    at("app/mid.py"),
                    at("app/use.py"),
                ];
                let load = "def load():\n    pass\ndef loads():\n    pass\n";
                let files: Vec<(&str, &str)> = paths
                    .iter()
                    .map(String::as_str)
                    .zip(["", load, mid, user])
                    .collect();
                let project = resolved("through-a-file", &files);
                let answer = serde_json::to_value(project.ask(in_file("load", &paths[1]))).unwrap();
                if answer["completeness"]["complete"] != complete {
                    wrong.push(format!(
                        "{top}{mid:?} {user:?}: {}",
                        answer["completeness"]["complete"]
                    ));
                }
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A project's own `eval` or `builtins` is answered as any other symbol of it, with its use, and
/// so is what replaces an `exec` that was imported (EXP-ACC-002, ZEXP-137). A parameter that is
/// only called `builtins` has its use listed; its answer is partial by the rule for that name.
#[test]
fn exp_acc_002_the_projects_own_eval_is_listed_and_complete() {
    let own = "def eval(x):\n    return x\n";
    let typed = "class Env:\n    def eval(self, x):\n        return x\n\
                 def go(builtins: Env):\n    builtins.eval(1)\n";
    let replaced = "from builtins import exec as run\ndef run(x):\n    return x\nrun('a')\n";
    type Case<'a> = (&'a [(&'a str, &'a str)], &'a str, &'a str, Status);
    let cases: [Case; 3] = [
        (
            &[
                ("pkg/__init__.py", ""),
                ("pkg/builtins.py", own),
                ("main.py", "from pkg import builtins\nbuiltins.eval(1)\n"),
            ],
            "eval",
            "pkg/builtins.py",
            Status::Complete,
        ),
        (&[("main.py", typed)], "eval", "main.py", Status::Partial),
        (&[("main.py", replaced)], "run", "main.py", Status::Complete),
    ];
    let mut wrong = vec![];
    for (files, name, declared, status) in cases {
        let project = resolved("own-eval", files);
        let result = project.ask(in_file(name, declared));
        let used = sites(&result);
        if result.status != status || used.len() != 1 {
            wrong.push(format!("{name} of {files:?}: {:?} {used:?}", result.status));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A project's own function under a name that a loader has keeps its link. Whether its answer
/// stays complete differs by the name: ZEXP-137 (EXP-COV-002, EXP-ACC-002). As before this
/// ticket, a module of the project that is called `pickle` or `shelve` counts as the library's,
/// and so does `patch.object` of a variable. The loaders that are found by their written name,
/// whatever they are called on, count for a function of a module. A method is not reached by one.
#[test]
fn exp_cov_002_a_projects_own_names_of_loaders_keep_their_links() {
    use Status::{Complete, Partial};
    let mut wrong = vec![];
    for (owner, name, of_a_module, of_a_class) in [
        ("pickle", "loads", Partial, Complete),
        ("shelve", "open", Partial, Complete),
        ("mocker", "patch", Complete, Complete),
        ("patch", "object", Complete, Partial),
        ("tools", "dictConfig", Partial, Complete),
        ("tools", "fileConfig", Partial, Complete),
        ("tools", "entry_points", Partial, Complete),
        ("tools", "loadTestsFromName", Partial, Complete),
        ("tools", "loadTestsFromNames", Partial, Complete),
    ] {
        let module = format!("app/{owner}.py");
        let body = format!("def {name}(x=None):\n    return x\n");
        let typed = format!(
            "class Env:\n    def {name}(self, x=None):\n        return x\n\
             def go({owner}: Env):\n    {owner}.{name}('a.b')\n"
        );
        let main = format!("from app import {owner}\ndef go():\n    {owner}.{name}('a.b')\n");
        let init = ("app/__init__.py", "");
        for (files, declared, status) in [
            (
                vec![init, (module.as_str(), body.as_str()), ("main.py", &main)],
                module.as_str(),
                of_a_module,
            ),
            (vec![("main.py", typed.as_str())], "main.py", of_a_class),
        ] {
            let project = resolved("own-names", &files);
            let result = project.ask(in_file(name, declared));
            let used = sites(&result);
            if result.status != status || used.len() != 1 {
                wrong.push(format!(
                    "{owner}.{name} in {declared}: {:?} {used:?}",
                    result.status
                ));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}
/// EXP-COV-003: `module.exports = { go }` says what a CommonJS file exports. It takes nothing, so
/// `load` beside it is not handed on. Whoever reads the exports as a whole hands it on.
#[test]
fn exp_cov_003_setting_what_a_file_exports_hands_nothing_on() {
    let cases = [
        ("module.exports = { go };", false),
        ("exports = module.exports = { go };", false),
        ("(module.exports as any) = { go };", false),
        ("module['exports'] = { go };", false),
        ("module.exports.go = go;", false),
        ("exports.go = go;", false),
        ("module.exports = { go };\nregister(module.exports);", true),
        ("register(exports);", true),
        ("const all = module.exports;", true),
        ("const all = exports = module.exports;", true),
        ("module.exports[key]();", true),
        ("exports[key]();", true),
        ("[module.exports] = [go];", true),
        ("register(module);", true),
        ("register(this);", true),
        ("const { exports: all } = module;", true),
        ("register(require.main.exports);", true),
        ("register(module.children);", true),
        ("register(process.mainModule);", true),
        // Asked about, or another thing with the name.
        ("if (require.main === module) go();", false),
        ("typeof module !== 'undefined' && module.id;", false),
        ("const module = make();\nregister(module);", false),
        (
            "function f(exports: any) { register(exports); }\nf(1);",
            false,
        ),
        ("class C { m() { register(this); } }", false),
    ];
    let mut wrong = vec![];
    for (text, expected) in cases {
        let own =
            format!("function load() {{}}\nfunction load_all() {{}}\nfunction go() {{}}\n{text}\n");
        if is_open(&[("a.ts", &own), ("main.ts", "require('./a').go();\n")]) != expected {
            wrong.push(format!("{text}: expected open = {expected}"));
        }
    }
    // The function of another file is not among the exports that are handed on.
    let files = [
        ("a.ts", TYPESCRIPT),
        (
            "b.ts",
            "export function load() {}\nregister(module.exports);\n",
        ),
    ];
    let other = resolved("forms", &files).ask(in_file("load", "a.ts"));
    if other.status != Status::Complete {
        wrong.push("another file's load is not handed on".to_owned());
    }
    // What the object is made of is handed on as anywhere else.
    for (text, expected) in [
        ("module.exports = { ...require('./a'), go };", true),
        (
            "exports = module.exports = { ...require('./a'), go };",
            true,
        ),
        (
            "module.exports = { read: require('./a').save(), go };",
            false,
        ),
    ] {
        let main = format!("function go() {{}}\n{text}\n");
        if is_open(&[("a.ts", TYPESCRIPT), ("main.ts", &main)]) != expected {
            wrong.push(format!("{text}: expected open = {expected}"));
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-003: a function that is used as a value may be what a computed read gives, and what gets
/// it can call it in code that is not here.
#[test]
fn exp_cov_003_a_value_that_is_read_by_a_computed_name_and_kept_may_be_called_elsewhere() {
    let python = [
        ("sorted([], key=all_of[k])\n", true),
        ("f = all_of[k]\n", true),
        ("def g(d: dict):\n    return d.get(k)\n", true),
        ("def g(d: dict):\n    return d.pop(k)\n", true),
        ("f = getattr(all_of, k)\n", true),
        ("f = all_of[0]\n", false),
        ("f = all_of['run']\n", false),
        ("all_of[k] = 1\n", false),
        ("del all_of[k]\n", false),
        ("x: dict[k, k] = {}\n", false),
        (
            "from operator import itemgetter\nsorted([], key=itemgetter(k))\n",
            true,
        ),
    ];
    let typescript = [
        ("setTimeout(all[k]);\n", true),
        ("export const f = all[k];\n", true),
        ("export const { [k]: f } = all;\n", true),
        (
            "export function g(m: Map<string, any>) {\n    return m.get(k);\n}\n",
            true,
        ),
        ("setTimeout(all[0]);\n", false),
        ("setTimeout(all.run);\n", false),
        ("all[k] = 1;\n", false),
    ];
    let mut wrong = vec![];
    for (language, extension, module, main) in [
        (
            "Python",
            "py",
            PYTHON,
            "from a import load\nk = input()\nall_of = [load]\nf = all_of[k]\n",
        ),
        (
            "TypeScript",
            "ts",
            TYPESCRIPT,
            "import { load } from './a';\ndeclare const k: any;\nconst all: any = [load];\nsetTimeout(all[k]);\n",
        ),
    ] {
        let (a, user) = (format!("a.{extension}"), format!("main.{extension}"));
        let project = resolved("kept", &[(&a, module), (&user, main)]);
        if project.ask(in_file("save", &a)).status != Status::Complete {
            wrong.push(format!("{language}: save is not used as a value"));
        }
    }
    for (is_value, holds) in [(true, "[load]"), (false, "[1]")] {
        for (text, expected) in python {
            let main = format!("from a import load\nk = input()\nall_of = {holds}\nload()\n{text}");
            if is_open(&[("a.py", PYTHON), ("main.py", &main)]) != (expected && is_value) {
                wrong.push(format!("{holds} {text}"));
            }
        }
        for (text, expected) in typescript {
            let main = format!(
                "import {{ load }} from './a';\ndeclare const k: any;\n\
                 const all: any = {holds};\nload();\n{text}"
            );
            if is_open(&[("a.ts", TYPESCRIPT), ("main.ts", &main)]) != (expected && is_value) {
                wrong.push(format!("{holds} {text}"));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// `mid.ts` takes everything from `a.ts` with `export *`, and is handed on. What it exports itself
/// under the same name hides the one from `a.ts`, if that is certainly a value.
#[test]
fn exp_cov_002_an_own_export_hides_what_a_star_export_would_bring() {
    const MAIN: &str = "import * as m from './mid';\nregister(m);\n";
    fn cases<'a>(all: &[(&'a str, &'a [(&'a str, &'a str)])], is_open: bool) -> Vec<Case<'a>> {
        let cases = all
            .iter()
            .map(|(name, files)| (*name, *files, MAIN, is_open));
        cases.collect()
    }
    let b = ("b.ts", "export function load() {}\n");
    let c = ("c.ts", "export function load() {}\n");
    let hidden: &[(&str, &[(&str, &str)])] = &[
        (
            "a function",
            &[(
                "mid.ts",
                "export * from './a';\nexport function load() {}\n",
            )],
        ),
        (
            "a constant, before the star",
            &[("mid.ts", "export const load = 1;\nexport * from './a';\n")],
        ),
        (
            "a class",
            &[("mid.ts", "export * from './a';\nexport class load {}\n")],
        ),
        (
            "a list of names",
            &[(
                "mid.ts",
                "export * from './a';\nfunction load() {}\nexport { load };\n",
            )],
        ),
        (
            "another function under this name",
            &[(
                "mid.ts",
                "export * from './a';\nfunction other() {}\nexport { other as load };\n",
            )],
        ),
        (
            "from another file",
            &[
                b,
                (
                    "mid.ts",
                    "export * from './a';\nexport { load } from './b';\n",
                ),
            ],
        ),
        (
            "imported from another file",
            &[
                b,
                (
                    "mid.ts",
                    "import { load } from './b';\nexport * from './a';\nexport { load };\n",
                ),
            ],
        ),
        (
            "through one more star",
            &[
                (
                    "low.ts",
                    "export * from './a';\nexport function load() {}\n",
                ),
                ("mid.ts", "export * from './low';\n"),
            ],
        ),
        (
            "at the end of two stars",
            &[
                ("low.ts", "export * from './a';\n"),
                (
                    "mid.ts",
                    "export * from './low';\nexport function load() {}\n",
                ),
            ],
        ),
    ];
    let open: &[(&str, &[(&str, &str)])] = &[
        (
            "nothing of its own",
            &[("mid.ts", "export * from './a';\n")],
        ),
        (
            "another name",
            &[(
                "mid.ts",
                "export * from './a';\nexport function read() {}\n",
            )],
        ),
        (
            "not exported",
            &[("mid.ts", "export * from './a';\nfunction load() {}\n")],
        ),
        (
            "its own under another name",
            &[(
                "mid.ts",
                "export * from './a';\nfunction load() {}\nexport { load as read };\n",
            )],
        ),
        (
            "both, and the other one under another name",
            &[(
                "mid.ts",
                "export * from './a';\nexport { load as read } from './a';\nexport function load() {}\n",
            )],
        ),
        (
            "both, and the module as a member",
            &[(
                "mid.ts",
                "export * from './a';\nexport * as all from './a';\nexport function load() {}\n",
            )],
        ),
        (
            "only on one of two ways",
            &[
                (
                    "low.ts",
                    "export * from './a';\nexport function load() {}\n",
                ),
                ("mid.ts", "export * from './low';\nexport * from './a';\n"),
            ],
        ),
        (
            "two stars",
            &[
                c,
                ("mid.ts", "export * from './a';\nexport * from './c';\n"),
            ],
        ),
        (
            "an interface",
            &[("mid.ts", "export * from './a';\nexport interface load {}\n")],
        ),
        (
            "a type alias",
            &[("mid.ts", "export * from './a';\nexport type load = 1;\n")],
        ),
        (
            "a type in a list of names",
            &[(
                "mid.ts",
                "export * from './a';\ninterface load {}\nexport { load };\n",
            )],
        ),
        (
            "export type of a class",
            &[(
                "mid.ts",
                "export * from './a';\nclass load {}\nexport type { load };\n",
            )],
        ),
        (
            "export { type a }",
            &[
                b,
                (
                    "mid.ts",
                    "export * from './a';\nexport { type load } from './b';\n",
                ),
            ],
        ),
        (
            "export type from another file",
            &[
                b,
                (
                    "mid.ts",
                    "export * from './a';\nexport type { load } from './b';\n",
                ),
            ],
        ),
        (
            "import type, then a list of names",
            &[
                b,
                (
                    "mid.ts",
                    "import type { load } from './b';\nexport * from './a';\nexport { load };\n",
                ),
            ],
        ),
        (
            "import { type a }, then a list of names",
            &[
                b,
                (
                    "mid.ts",
                    "import { type load } from './b';\nexport * from './a';\nexport { load };\n",
                ),
            ],
        ),
        (
            "from a file that has it from an export type",
            &[
                c,
                ("b.ts", "export type { load } from './c';\n"),
                (
                    "mid.ts",
                    "export * from './a';\nexport { load } from './b';\n",
                ),
            ],
        ),
        (
            "from a namespace that is a type",
            &[
                c,
                (
                    "b.ts",
                    "import type * as all from './c';\nexport import load = all.load;\n",
                ),
                (
                    "mid.ts",
                    "export * from './a';\nexport { load } from './b';\n",
                ),
            ],
        ),
        (
            "declared",
            &[(
                "mid.ts",
                "export * from './a';\nexport declare function load(): void;\n",
            )],
        ),
        (
            "declared, then a list of names",
            &[(
                "mid.ts",
                "export * from './a';\ndeclare const load: any;\nexport { load };\n",
            )],
        ),
        (
            "declared in another file",
            &[
                ("b.ts", "export declare const load: any;\n"),
                (
                    "mid.ts",
                    "export * from './a';\nexport { load } from './b';\n",
                ),
            ],
        ),
        (
            "a const enum",
            &[(
                "mid.ts",
                "export * from './a';\nexport const enum load { A }\n",
            )],
        ),
        (
            "a namespace with types only",
            &[(
                "mid.ts",
                "export * from './a';\nexport namespace load { export type A = 1; }\n",
            )],
        ),
        (
            "from a package",
            &[(
                "mid.ts",
                "export * from './a';\nexport { load } from 'pkg';\n",
            )],
        ),
    ];
    let mut wrong = wrong_of(&cases(hidden, false), TYPESCRIPT, TYPESCRIPT_RUN, "ts");
    wrong.extend(wrong_of(
        &cases(open, true),
        TYPESCRIPT,
        TYPESCRIPT_RUN,
        "ts",
    ));
    // A description only says what another file has.
    let described: &[Case] = &[(
        "a description",
        &[(
            "mid.d.ts",
            "export * from './a';\nexport function load(): void;\n",
        )],
        MAIN,
        true,
    )];
    wrong.extend(wrong_of(described, TYPESCRIPT, TYPESCRIPT_RUN, "ts"));
    // The parser does not know this form yet, and an error in the text has a reason of its own.
    let files = [
        ("a.ts", TYPESCRIPT),
        c,
        ("b.ts", "export type * from './c';\n"),
        (
            "mid.ts",
            "export * from './a';\nexport { load } from './b';\n",
        ),
        ("main.ts", MAIN),
    ];
    let of_types = resolved("types", &files).ask(in_file("load", "a.ts"));
    assert_eq!(of_types.status, Status::Partial);
    // `default` never passes through a star, but no rule says so.
    let default: &[Case] = &[(
        "cautious: the default export",
        &[("mid.ts", "export * from './a';\n")],
        MAIN,
        true,
    )];
    let module = "export default function load() {}\nexport function save() {}\n";
    wrong.extend(wrong_of(default, module, TYPESCRIPT_RUN, "ts"));
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-003: some functions of the language do nothing but call what they are given. That is a
/// call in another spelling, and an open one if no name stands for what is called.
#[test]
fn exp_cov_003_a_call_in_another_spelling_is_a_call() {
    // Outside the requested files, or the place that hands the module on would be open by itself.
    let is_open = |module: (&str, &str), hands_on: (&str, &str), main: (&str, &str)| {
        let project = resolved("spelling", &[module, hands_on, main]);
        let question = in_file("load", module.0);
        let result = project.ask(with(question, "scope", json!(["app"])));
        let is_named = unresolved(&result)
            .0
            .iter()
            .any(|at| at.starts_with(main.0));
        assert_eq!(
            is_named,
            result.status != Status::Complete,
            "{main:?} {:?}",
            gaps(&result)
        );
        is_named
    };
    let typescript = [
        ("Reflect.apply(o.go, null, []);", true),
        ("Reflect.apply(o['go'], null, []);", true),
        ("Reflect.apply((o.go), null, []);", true),
        ("Reflect.apply(/* now */ o.go, null, []);", true),
        ("Reflect?.apply(o.go, null, []);", true),
        ("globalThis.Reflect.apply(o.go, null, []);", true),
        ("Reflect.construct(o.go, []);", true),
        ("Function.prototype.call.call(o.go, null);", true),
        ("Function.prototype.apply.call(o.go, null);", true),
        ("const f = Reflect.apply; f(o.go, null, []);", true),
        ("export const f = Reflect.apply;", true),
        ("setTimeout(o.go);", false),
        ("Reflect.has(o, 'go');", false),
        ("Reflect.apply(Math.max, null, []);", true),
    ];
    let python = [
        ("import operator\noperator.call(o.go)\n", true),
        ("from operator import call\ncall(o.go)\n", true),
        ("from operator import call as now\nnow(o.go)\n", true),
        ("import operator\nKEEP = operator.call\n", true),
        ("import operator\noperator.itemgetter(0)\n", false),
        ("sorted([], key=o.go)\n", false),
    ];
    let mut wrong = vec![];
    for (text, expected) in typescript {
        let main = format!("declare const o: any;\n{text}\n");
        let hands_on = "import * as ns from '../app/a';\nexport default ns;\n";
        if is_open(
            ("app/a.ts", TYPESCRIPT),
            ("lib/all.ts", hands_on),
            ("app/main.ts", &main),
        ) != expected
        {
            wrong.push(format!("{text}: expected open = {expected}"));
        }
    }
    for (text, expected) in python {
        let hands_on = "import app.a\nALL = app.a\n";
        if is_open(
            ("app/a.py", PYTHON),
            ("lib/all.py", hands_on),
            ("app/main.py", text),
        ) != expected
        {
            wrong.push(format!("{text}: expected open = {expected}"));
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-003, ZEXP-154: a value that another function calls is called, whether it is read by a
/// written name or by a computed one. Beside a written name, a similarly named function that is not
/// read stays complete.
#[test]
fn exp_cov_003_a_value_that_another_function_calls_is_called() {
    let forms = [
        "Reflect.apply(VALUE, null, []);",
        "Function.prototype.call.call(VALUE, null);",
        "Function.prototype.apply.call(VALUE, null);",
        "Reflect.construct(VALUE, []);",
    ];
    let mut wrong = vec![];
    for form in forms {
        for (value, is_computed) in [("x.go", false), ("x[k]", true)] {
            let text = form.replace("VALUE", value);
            let take = format!("export function take(x: any, k: string) {{\n  {text}\n}}\n");
            let project = resolved(
                "called-by-another",
                &[
                    ("app/a.ts", "export function go() {}\n"),
                    ("app/other.ts", "export function goAll() {}\n"),
                    ("app/take.ts", &take),
                    (
                        "lib/main.ts",
                        "import * as ns from '../app/a';\nimport { take } from '../app/take';\n\
                         take(ns, process.argv[2]!);\n",
                    ),
                ],
            );
            let other = (!is_computed).then_some(("goAll", "app/other.ts", true));
            for (name, file, is_complete) in [Some(("go", "app/a.ts", false)), other]
                .into_iter()
                .flatten()
            {
                let question = with(in_file(name, file), "scope", json!(["app"]));
                let result = project.ask(question);
                if (result.status == Status::Complete) != is_complete {
                    wrong.push(format!("{text} {name}: {:?}", gaps(&result)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// EXP-COV-003: ways in which code reaches a function of its own module by a computed name. A rule
/// that rules out such a call (ZE-M2) has to keep each of them open. Every one runs `load` in
/// Python 3 or in Node, but for `eval('vars')()`, which gives the function's own names.
#[test]
fn exp_cov_003_a_module_reaches_its_own_functions_by_a_computed_name_in_many_ways() {
    let python = [
        "def g(k, v=vars()):\n    return v[k]()\n",
        "def g(k, *, v=locals()):\n    return v[k]()\n",
        "g = lambda k, v=vars(): v[k]()\n",
        "def g(k):\n    return eval('globals()')[k]()\n",
        "def g(k):\n    return eval('vars')()[k]()\n",
        "def g(k):\n    return getattr(__loader__.load_module(__name__), k)()\n",
    ];
    let typescript = [
        "const all = arguments[0];\nexport function g(k: string) { return all[k](); }\n",
        "export function g(k: string) { return eval('exports')[k](); }\n",
        "export function g(k: string) { return require('module')._cache[__filename].exports[k](); }\n",
        "export function g(k: string) { return (module as any).constructor._cache[__filename].exports[k](); }\n",
    ];
    let mut wrong = vec![];
    for form in python {
        let main = format!("from lib.own import load\n{form}");
        let project = resolved(
            "own-names",
            &[
                ("lib/own.py", "def load():\n    pass\n"),
                ("lib/other.py", "def load_all():\n    pass\n"),
                ("lib/reg.py", &main),
            ],
        );
        if project.ask(in_file("load", "lib/own.py")).status == Status::Complete {
            wrong.push(form);
        }
    }
    for form in typescript {
        let main = format!("export function load() {{}}\nexport function loadAll() {{}}\n{form}");
        let project = resolved("own-names", &[("lib/own.ts", &main)]);
        if project.ask(in_file("load", "lib/own.ts")).status == Status::Complete {
            wrong.push(form);
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-002: the path of an `export *` is no name that the file takes. `lib` in
/// `export * from 'lib'` must not be taken for `export { lib }`, or a file further up that exports
/// its own `lib` would seem to hide what the star brings. A similarly named function beside it
/// stays complete, and the function's own name still hides.
#[test]
fn exp_cov_002_the_path_of_a_star_export_is_no_name_that_it_brings() {
    // The path as written, and another export with the same name.
    let paths = [
        ("a package", "lib", "export const lib = 1;\n"),
        ("a tsconfig alias", "shared", "export const shared = 1;\n"),
        ("a path from the base folder", "a", "export const a = 1;\n"),
        (
            "a relative path",
            "./a",
            "const q = 1;\nexport { q as './a' };\n",
        ),
        (
            "a path that is `default`",
            "default",
            "const q = 1;\nexport { q as default };\n",
        ),
    ];
    let own_name = "export function load() {}\n";
    let mut wrong = vec![];
    for (name, path, same_name) in paths {
        let (file, mid, top, c, other) = match path {
            "lib" => (
                "pkg/lib/index.ts",
                "pkg/app/mid.ts",
                "pkg/app/top.ts",
                "pkg/app/c.ts",
                "pkg/app/other.ts",
            ),
            "default" => ("default.ts", "mid.ts", "top.ts", "c.ts", "other.ts"),
            _ => ("a.ts", "mid.ts", "top.ts", "c.ts", "other.ts"),
        };
        for (further_down, is_open) in [(same_name, true), (own_name, false)] {
            let star = format!("export * from '{path}';\n");
            let above = format!("export * from './mid';\n{further_down}");
            let project = resolved(
                "star-path",
                &[
                    (file, "export function load() {}\n"),
                    (
                        "package.json",
                        "{\"private\":true,\"workspaces\":[\"pkg/*\"]}",
                    ),
                    (
                        "pkg/lib/package.json",
                        "{\"name\":\"lib\",\"main\":\"index.ts\"}",
                    ),
                    (
                        "tsconfig.json",
                        "{\"compilerOptions\":{\"baseUrl\":\".\",\
                         \"paths\":{\"shared\":[\"./a\"]}}}",
                    ),
                    (mid, &star),
                    (top, &above),
                    (c, "import * as m from './top';\nregister(m);\n"),
                    (other, "export function loadAll() {}\nloadAll();\n"),
                ],
            );
            let result = project.ask(in_file("load", file));
            if (result.status != Status::Complete) != is_open {
                wrong.push(format!("{name}, {further_down:?}: {:?}", result.status));
            }
            let beside = project.ask(in_file("loadAll", other));
            if beside.status != Status::Complete {
                wrong.push(format!("{name}, the neighbour: {:?}", gaps(&beside)));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// EXP-COV-003: a name in a file outside the folder may be another name of the function there, and
/// the definition is listed to say so. A place in the folder that holds the module and is listed
/// does not say it, so it takes nothing away. No case here has a call, which would be an open site
/// and end the answer before the text is searched.
#[test]
fn exp_cov_003_a_listed_holder_does_not_hide_that_a_name_may_come_from_outside() {
    let load = "export function load() {}\nexport function save() {}\n";
    let far = ("far/o.ts", "export const key = 'load';\n");
    let cases = [
        ("h.ts", ""),
        ("h.ts", "export const m = module;"),
        ("h.ts", "export const m = require.main.exports;"),
        ("h.ts", "export const m = module.children;"),
        ("h.ts", "export const m = process.mainModule;"),
        ("h.ts", "import * as ns from './a';\nexport const m = [ns];"),
        ("a.ts", "export const m = module.exports;"),
        ("a.ts", "export const m = exports;"),
        ("a.ts", "export const m = this;"),
    ];
    let mut wrong = vec![];
    for (file, text) in cases {
        let in_a = file == "a.ts";
        let own = format!("{load}{}\n", if in_a { text } else { "" });
        let other = format!("{}\n", if in_a { "" } else { text });
        for (name, at) in [("load", "app/a.ts:1:17"), ("save", "app/a.ts:2:17")] {
            let files = [
                ("app/a.ts", own.as_str()),
                ("app/h.ts", other.as_str()),
                far,
            ];
            let question = with(in_file(name, "app/a.ts"), "scope", json!(["app"]));
            let result = resolved("outside-the-folder", &files).ask(question);
            let places = unresolved(&result).0;
            let is_listed = (places.iter()).any(|p| p.rsplit(' ').next() == Some(at));
            // The text outside has the name of `load` only.
            if is_listed != (name == "load") {
                wrong.push(format!("{name} {text}: {:?} {places:?}", result.status));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}
