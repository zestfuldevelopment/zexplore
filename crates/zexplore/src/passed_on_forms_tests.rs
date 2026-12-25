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
    ];
    let closed = [
        "window.save();",
        "window.setTimeout(save);",
        "Math.load();",
        "document.load();",
        "window.other.load();",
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
