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
    let (places, _) = unresolved(&result);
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
