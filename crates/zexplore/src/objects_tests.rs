//! EXP-COV-003: a function gets into an object, and a file calls it from there by a name that is
//! computed. Nothing at the call writes the function's name. The answer has to contain that call, or
//! not be `complete`.
//!
//! A case has one entry from each of four columns:
//!
//! 1. how the function gets into the object,
//! 2. where that happens: in the file of the function, in another one inside or outside the folder
//!    of the question, or in the file that calls it,
//! 3. how that file gets the function,
//! 4. how the object is read and the function called.
//!
//! Each case can run, and its last line calls the function. `ZEXPLORE_CASES=<empty folder>` writes
//! them there with the key that each reads, so that this can be checked without zexplore.
//!
//! The test that always runs takes each pair of the first column with the last one, and with the two
//! between. The other one takes everything:
//! `cargo test --release -p zexplore --lib -- --ignored --nocapture way_into_an_object`
use super::ways::{Case, ask_all, in_parts, index_all, on_threads};
use super::*;

/// How the object can be read.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `o[key]`, also every object of TypeScript.
    Item,
    /// `o[int(key)]`.
    Index,
    /// `getattr(o, key)`.
    Member,
}

use Kind::{Index, Item, Member};

/// One way into an object.
struct Way {
    name: &'static str,
    /// `FN` is the function here and `BOX` the object.
    text: String,
    /// The object, which can be an expression.
    object: &'static str,
    key: &'static str,
    kind: Kind,
    needs: Needs,
}

/// What a way needs to have of the function.
#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Anything,
    /// A name for it, as in `{ GO }`.
    Name,
    /// The module that has it, as `m`.
    Module,
    /// To stand in the file that defines it, which has `DEF` where the definition goes.
    Definition,
}

use Needs::{Anything, Definition, Module, Name};

/// How the file with the object gets the function.
#[derive(Clone, Copy, PartialEq)]
enum Get {
    Defines,
    Imports,
    Renames,
    ImportsModule,
}

/// Where the object is filled.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// In the file of the function, and that file calls it too.
    Alone,
    /// In the file of the function, and another one calls it.
    Beside,
    Inside,
    Outside,
    /// In the file that calls it.
    AtTheCall,
}

/// The places with every way to get the function that they allow.
const SETTINGS: [(Place, Get); 11] = [
    (Place::Alone, Get::Defines),
    (Place::Beside, Get::Defines),
    (Place::Inside, Get::Imports),
    (Place::Outside, Get::Imports),
    (Place::AtTheCall, Get::Imports),
    (Place::Inside, Get::Renames),
    (Place::Outside, Get::Renames),
    (Place::AtTheCall, Get::Renames),
    (Place::Inside, Get::ImportsModule),
    (Place::Outside, Get::ImportsModule),
    (Place::AtTheCall, Get::ImportsModule),
];

/// A way whose object is `BOX` and has the function under `run`.
fn way(name: &'static str, text: &str) -> Way {
    Way {
        name,
        text: format!("{text}\n"),
        object: "BOX",
        key: "run",
        kind: Item,
        needs: Anything,
    }
}

impl Way {
    fn at(self, key: &'static str) -> Way {
        Way { key, ..self }
    }

    fn of(self, object: &'static str) -> Way {
        Way { object, ..self }
    }

    fn read_as(self, kind: Kind) -> Way {
        Way { kind, ..self }
    }

    fn needs(self, needs: Needs) -> Way {
        Way { needs, ..self }
    }
}

mod typescript {
    use super::*;

    pub fn ways() -> Vec<Way> {
        let any = "const BOX: any = {};\n";
        let with = |name, text: &str| way(name, &format!("{any}{text}"));
        let is = |name, value: &str| way(name, &format!("const BOX: any = {{ run: {value} }};"));
        let after = |name, text: &str, value: &str| {
            way(
                name,
                &format!("{text}\nconst BOX: any = {{ run: {value} }};"),
            )
        };
        let class = |name, body: &str| {
            way(
                name,
                &format!("class SPACE {{\n  {body}\n}}\nconst BOX: any = new SPACE();"),
            )
        };
        vec![
            is("{ k: a }", "FN"),
            way("{ a }", "const BOX: any = { GO };")
                .at("GO")
                .needs(Name),
            way("{ 'k': a }", "const BOX: any = { \"run\": FN };"),
            way(
                "{ [k]: a }",
                "const name = \"run\";\nconst BOX: any = { [name]: FN };",
            ),
            way("{ ...{ k: a } }", "const BOX: any = { ...{ run: FN } };"),
            with("o.k = a", "BOX.run = FN;"),
            with("o['k'] = a", "BOX[\"run\"] = FN;"),
            with("o[k] = a", "const name = \"run\";\nBOX[name] = FN;"),
            with("o.k ??= a", "BOX.run ??= FN;"),
            with("({ x: o.k } = { x: a })", "({ x: BOX.run } = { x: FN });"),
            with("[o.k] = [a]", "[BOX.run] = [FN];"),
            with("for (o.k of [a])", "for (BOX.run of [FN]);"),
            way("[a]", "const BOX: any = [FN];").at("0"),
            way("o.push(a)", "const BOX: any = [];\nBOX.push(FN);").at("0"),
            way("[...[a]]", "const BOX: any = [...[FN]];").at("0"),
            way("new Set([a])", "const BOX: any = [...new Set([FN])];").at("0"),
            after(
                "new Map([[k, a]])",
                "const map = new Map([[\"run\", FN]]);",
                "map.get(\"run\")",
            ),
            with(
                "Object.assign(o, { k: a })",
                "Object.assign(BOX, { run: FN });",
            ),
            with(
                "Object.defineProperty(o, k, { value: a })",
                "Object.defineProperty(BOX, \"run\", { value: FN, enumerable: true });",
            ),
            way(
                "Object.create(null, { k: { value: a } })",
                "const BOX: any = Object.create(null, { run: { value: FN } });",
            ),
            with("Reflect.set(o, k, a)", "Reflect.set(BOX, \"run\", FN);"),
            way(
                "Object.fromEntries([[k, a]])",
                "const BOX: any = Object.fromEntries([[\"run\", FN]]);",
            ),
            way(
                "new Proxy({}, { get: () => a })",
                "const BOX: any = new Proxy({}, { get: () => FN });",
            ),
            class("class { k = a }", "run = FN;"),
            way(
                "class { static k = a }",
                "class SPACE {\n  static run = FN;\n}",
            )
            .of("(SPACE as any)"),
            way(
                "class { static { this.k = a } }",
                "class SPACE {\n  static run: any;\n  static {\n    this.run = FN;\n  }\n}",
            )
            .of("(SPACE as any)"),
            class(
                "constructor() { this.k = a }",
                "run: any;\n  constructor() {\n    this.run = FN;\n  }",
            ),
            way(
                "new C(a)",
                "class SPACE {\n  run: any;\n  constructor(run: any) {\n    this.run = run;\n  }\n}\n\
                 const BOX: any = new SPACE(FN);",
            ),
            class(
                "constructor(public k = a)",
                "constructor(public run = FN) {}",
            ),
            class("get k() { return a }", "get run() {\n    return FN;\n  }"),
            way(
                "C.prototype.k = a",
                "class SPACE {}\n(SPACE.prototype as any).run = FN;\n\
                 const BOX: any = new SPACE();",
            ),
            way(
                "(k = a) => ({ k })",
                "const make = (run = FN) => ({ run });\nconst BOX: any = make();",
            ),
            way(
                "({ k = a }) => ({ k })",
                "const make = ({ run = FN }: any = {}) => ({ run });\nconst BOX: any = make();",
            ),
            after(
                "{ k = a } = {}",
                "const { run: kept = FN }: any = {};",
                "kept",
            ),
            after("[k = a] = []", "const [kept = FN]: any[] = [];", "kept"),
            way(
                "arguments",
                "function make(..._: any[]): any {\n  return arguments;\n}\n\
                 const BOX: any = make(FN);",
            )
            .at("0"),
            way(
                "(...all) => all",
                "const make = (...all: any[]) => all;\nconst BOX: any = make(FN);",
            )
            .at("0"),
            way(
                "f`${a}`",
                "const make = (_: any, ...all: any[]) => all;\nconst BOX: any = make`${FN}`;",
            )
            .at("0"),
            after("const x = a", "const kept = FN;", "kept"),
            after("x = a", "let kept: any;\nkept = FN;", "kept"),
            after(
                "for (const x of [a])",
                "let kept: any;\nfor (const x of [FN]) kept = x;",
                "kept",
            ),
            after("() => a", "const make = () => FN;", "make()"),
            after("return a", "function make() {\n  return FN;\n}", "make()"),
            after(
                "yield a",
                "function* make() {\n  yield FN;\n}",
                "[...make()][0]",
            ),
            after(
                "yield* [a]",
                "function* make() {\n  yield* [FN];\n}",
                "[...make()][0]",
            ),
            after(
                "throw a",
                "let kept: any;\ntry {\n  throw FN;\n} catch (e) {\n  kept = e;\n}",
                "kept",
            ),
            is("await a", "await FN"),
            is("await Promise.resolve(a)", "await Promise.resolve(FN)"),
            is("(a)", "(FN)"),
            is("a as any", "FN as any"),
            is("a!", "FN!"),
            is("a satisfies ..", "FN satisfies unknown"),
            is("c ? a : b", "process.argv.length ? FN : null"),
            is("b ?? a", "undefined ?? FN"),
            is("a || b", "FN || null"),
            is("b, a", "(0, FN)"),
            is("a.bind(null)", "FN.bind(null)"),
            is("Object(a)", "Object(FN)"),
            is("new WeakRef(a).deref()", "new WeakRef(FN).deref()"),
            way("a.k = a", "(FN as any).run = FN;").of("(FN as any)"),
            way("a.prototype.constructor", "const BOX: any = FN.prototype;").at("constructor"),
            way("globalThis.k = a", "(globalThis as any).run = FN;").of("(globalThis as any)"),
            way(
                "namespace { export const k = a }",
                "namespace SPACE {\n  export const run = FN;\n}",
            )
            .of("(SPACE as any)"),
            way(
                "namespace { export import k = m.a }",
                "namespace SPACE {\n  export import run = m.GO;\n}",
            )
            .of("(SPACE as any)")
            .needs(Module),
            // The module itself is the object.
            way("m", "").of("(m as any)").at("GO").needs(Module),
            way("c = m", "const BOX: any = m;").at("GO").needs(Module),
            way("{ ...m }", "const BOX: any = { ...m };")
                .at("GO")
                .needs(Module),
            way("{ m }.m", "const BOX: any = { m }.m;")
                .at("GO")
                .needs(Module),
            way("{ ...rest } = m", "const { ...BOX }: any = m;")
                .at("GO")
                .needs(Module),
            way("import * as itself", "import * as self from ITSELF;\nDEF")
                .of("(self as any)")
                .at("GO")
                .needs(Definition),
            // A script has no import and no export, and its functions are members of `globalThis`.
            way("a script", "SCRIPT")
                .of("(globalThis as any)")
                .at("GO")
                .needs(Definition),
        ]
    }

    /// How a file reads `it` and calls what it finds.
    pub fn calls() -> Vec<(&'static str, &'static str)> {
        vec![
            ("o[k]()", "IT[KEY]();"),
            ("o[k]?.()", "IT[KEY]?.();"),
            ("o?.[k]()", "IT?.[KEY]();"),
            ("(o[k])()", "(IT[KEY])();"),
            ("o[`${k}`]()", "IT[`${KEY}`]();"),
            ("o[k].call()", "IT[KEY].call(null);"),
            ("o[k]``", "IT[KEY]``;"),
            ("f = o[k]", "const f = IT[KEY];\nf();"),
            ("{ [k]: f } = o", "const { [KEY]: f } = IT;\nf();"),
            ("f(o[k])", "const first = (f: any) => f();\nfirst(IT[KEY]);"),
            ("[0].forEach(o[k])", "[0].forEach(IT[KEY]);"),
            ("Reflect.get(o, k)()", "Reflect.get(IT, KEY)();"),
            ("Reflect.apply(o[k])", "Reflect.apply(IT[KEY], null, []);"),
            (
                "this[k]()",
                "(function (this: any) { this[KEY](); }).call(IT);",
            ),
            ("({ o }).o[k]()", "({ o: IT }).o[KEY]();"),
            ("(o as any)[k]()", "(IT as any)[KEY]();"),
        ]
    }
}

mod python {
    use super::*;

    pub fn ways() -> Vec<Way> {
        let is = |name, value: &str| way(name, &format!("BOX = {{\"run\": {value}}}"));
        let after = |name, text: &str, value: &str| {
            way(name, &format!("{text}\nBOX = {{\"run\": {value}}}"))
        };
        let with = |name, text: &str| way(name, &format!("BOX = {{}}\n{text}"));
        let list = |name, text: &str| way(name, text).at("0").read_as(Index);
        let class = |name, text: &str| way(name, text).of("SPACE").read_as(Member);
        let function = "def make():\n    pass\n";
        let own = |name, text: &str| way(name, text).at("GO").needs(Definition);
        vec![
            is("{ k: a }", "FN"),
            way("dict(k=a)", "BOX = dict(run=FN)"),
            way("{**{ k: a }}", "BOX = {**{\"run\": FN}}"),
            way("{ k: a } | {}", "BOX = {\"run\": FN} | {}"),
            way("dict([(k, a)])", "BOX = dict([(\"run\", FN)])"),
            way("dict(zip([k], [a]))", "BOX = dict(zip([\"run\"], [FN]))"),
            way("dict.fromkeys([k], a)", "BOX = dict.fromkeys([\"run\"], FN)"),
            way("{ k: a for .. }", "BOX = {k: FN for k in [\"run\"]}"),
            way("{ f.__name__: f for f in [a] }", "BOX = {f.__name__: f for f in [FN]}").at("GO"),
            with("o[k] = a", "BOX[\"run\"] = FN"),
            with("o[k], x = a, 1", "BOX[\"run\"], kept = FN, 1"),
            with("for o[k] in [a]", "for BOX[\"run\"] in [FN]:\n    pass"),
            with("o.update(k=a)", "BOX.update(run=FN)"),
            with("o.update({ k: a })", "BOX.update({\"run\": FN})"),
            with("o |= { k: a }", "BOX |= {\"run\": FN}"),
            with("o.setdefault(k, a)", "BOX.setdefault(\"run\", FN)"),
            with("operator.setitem(o, k, a)", "import operator\noperator.setitem(BOX, \"run\", FN)"),
            list("[a]", "BOX = [FN]"),
            list("(a,)", "BOX = (FN,)"),
            list("[*[a]]", "BOX = [*[FN]]"),
            list("list({a})", "BOX = list({FN})"),
            list("l.append(a)", "BOX = []\nBOX.append(FN)"),
            list("l += [a]", "BOX = []\nBOX += [FN]"),
            list("l[0:0] = [a]", "BOX = []\nBOX[0:0] = [FN]"),
            list("x, *l = 0, a", "kept, *BOX = 0, FN"),
            list("f(*all)", "def make(*all):\n    return all\nBOX = make(FN)"),
            way("f(**all)", "def make(**all):\n    return all\nBOX = make(run=FN)"),
            list("f.__defaults__", "def make(x=FN):\n    pass\nBOX = make.__defaults__"),
            way(
                "f.__kwdefaults__",
                "def make(*, run=FN):\n    pass\nBOX = make.__kwdefaults__",
            ),
            list("(lambda x=a: x).__defaults__", "BOX = (lambda x=FN: x).__defaults__"),
            way(
                "f.__annotations__ of a parameter",
                "def make(run: FN):\n    pass\nBOX = make.__annotations__",
            ),
            way(
                "f.__annotations__ of the result",
                "def make() -> FN:\n    pass\nBOX = make.__annotations__",
            )
            .at("return"),
            way(
                "__annotations__ of a class",
                "class SPACE:\n    run: FN\nBOX = SPACE.__annotations__",
            ),
            way("__annotations__ of a module", "run: FN\nBOX = __annotations__"),
            list(
                "Annotated[int, a]",
                "from typing import Annotated\nBOX = Annotated[int, FN].__metadata__",
            ),
            list(
                "x: Annotated[int, a]",
                "from typing import Annotated\ndef make(x: Annotated[int, FN]):\n    pass\n\
                 BOX = make.__annotations__[\"x\"].__metadata__",
            ),
            class("class: k = a", "class SPACE:\n    run = FN"),
            class("class: k: t = a", "class SPACE:\n    run: object = FN"),
            class("class: k = staticmethod(a)", "class SPACE:\n    run = staticmethod(FN)"),
            class("class: import a", "class SPACE:\n    from PATH import GO").at("GO").needs(Module),
            class("class: import a as k", "class SPACE:\n    from PATH import GO as run").needs(Module),
            way("class: import m", "class SPACE:\n    import PATH as inner")
                .of("SPACE.inner")
                .at("GO")
                .read_as(Member)
                .needs(Module),
            class("C.k = a", "class SPACE:\n    pass\nSPACE.run = FN"),
            class("setattr(C, k, a)", "class SPACE:\n    pass\nsetattr(SPACE, \"run\", FN)"),
            class("type('C', (), { k: a })", "SPACE = type(\"C\", (), {\"run\": FN})"),
            class(
                "@dataclass k: t = a",
                "from dataclasses import dataclass\n@dataclass\nclass SPACE:\n    run: object = FN",
            ),
            way(
                "self.k = a",
                "class SPACE:\n    def __init__(self):\n        self.run = FN\nBOX = SPACE()",
            )
            .read_as(Member),
            way(
                "C(a)",
                "class SPACE:\n    def __init__(self, run):\n        self.run = run\nBOX = SPACE(FN)",
            )
            .read_as(Member),
            way(
                "@property k returns a",
                "class SPACE:\n    @property\n    def run(self):\n        return FN\nBOX = SPACE()",
            )
            .read_as(Member),
            way(
                "property(lambda self: a)",
                "class SPACE:\n    run = property(lambda self: FN)\nBOX = SPACE()",
            )
            .read_as(Member),
            way(
                "__getattr__ returns a",
                "class SPACE:\n    def __getattr__(self, name):\n        return FN\nBOX = SPACE()",
            )
            .read_as(Member),
            way("__getattr__ of a module", "def __getattr__(name):\n    return FN\nimport sys\nBOX = sys.modules[__name__]")
                .read_as(Member),
            way(
                "SimpleNamespace(k=a)",
                "from types import SimpleNamespace\nBOX = SimpleNamespace(run=FN)",
            )
            .read_as(Member),
            way(
                "namedtuple(..)(a)",
                "from collections import namedtuple\nBOX = namedtuple(\"Kind\", \"run\")(FN)",
            )
            .read_as(Member),
            way("f.k = a", &format!("{function}make.run = FN")).of("make").read_as(Member),
            way("a.k = a", "FN.run = FN").of("FN").read_as(Member),
            after("x = a", "kept = FN", "kept"),
            after("x = y = a", "kept = other = FN", "kept"),
            after("x, y = a, 1", "kept, other = FN, 1", "kept"),
            after("(x := a)", "(kept := FN)", "kept"),
            after("for x in [a]", "for kept in [FN]:\n    pass", "kept"),
            after("for x in a,", "for kept in FN,:\n    pass", "kept"),
            after(
                "with f(a) as x",
                "from contextlib import nullcontext\nwith nullcontext(FN) as kept:\n    pass",
                "kept",
            ),
            after("match a: case x", "match FN:\n    case kept:\n        pass", "kept"),
            after(
                "raise E(a)",
                "try:\n    raise ValueError(FN)\nexcept ValueError as e:\n    kept = e.args[0]",
                "kept",
            ),
            after("lambda: a", "make = lambda: FN", "make()"),
            after("return a", "def make():\n    return FN", "make()"),
            after("yield a", "def make():\n    yield FN", "next(make())"),
            after("yield from [a]", "def make():\n    yield from [FN]", "next(make())"),
            is("(a)", "(FN)"),
            is("a if c else b", "FN if __name__ else None"),
            is("a or b", "FN or None"),
            is("b or a", "None or FN"),
            after("partial(a)", "from functools import partial", "partial(FN)"),
            after(
                "wraps(a)(f).__wrapped__",
                "from functools import wraps",
                "wraps(FN)(lambda: 0).__wrapped__",
            ),
            is("a.__get__(1)", "FN.__get__(1)"),
            is("a.__call__", "FN.__call__"),
            // A decorator gets the function without another use of its name.
            own("@f", "BOX = {}\ndef add(f):\n    BOX[f.__name__] = f\n    return f\n@add\nDEF"),
            way(
                "@f(k)",
                "BOX = {}\ndef add(name):\n    def keep(f):\n        BOX[name] = f\n        return f\n    \
                 return keep\n@add(\"run\")\nDEF",
            )
            .needs(Definition),
            // The names of the file itself.
            own("globals()", "DEF\nBOX = globals()"),
            own("vars()", "DEF\nBOX = vars()"),
            own("locals()", "DEF\nBOX = locals()"),
            own("f.__globals__", &format!("DEF\n{function}BOX = make.__globals__")),
            way("a.__globals__", "BOX = FN.__globals__").at("GO"),
            own(
                "f_globals",
                "import sys\nDEF\nBOX = sys._getframe().f_globals",
            ),
            own("sys.modules[__name__]", "import sys\nDEF\nBOX = sys.modules[__name__]").read_as(Member),
            own(
                "import_module(__name__)",
                "from importlib import import_module\nDEF\nBOX = import_module(__name__)",
            )
            .read_as(Member),
            own(
                "inspect.getmodule(f)",
                &format!("import inspect\nDEF\n{function}BOX = inspect.getmodule(make)"),
            )
            .read_as(Member),
            way("inspect.getmodule(a)", "import inspect\nBOX = inspect.getmodule(FN)")
                .at("GO")
                .read_as(Member),
            way("globals() with an import", "from PATH import GO\nBOX = globals()")
                .at("GO")
                .needs(Module),
            // An import inside a function is a name of the module only with `global`.
            way(
                "globals() with an import under global",
                "def make():\n    global GO\n    from PATH import GO\nmake()\nBOX = globals()",
            )
            .at("GO")
            .needs(Module),
            way(
                "globals() with a module under global",
                "def make():\n    global inner\n    import PATH as inner\nmake()\n\
                 BOX = vars(globals()[\"inner\"])",
            )
            .at("GO")
            .needs(Module),
            way("globals() with import *", "from PATH import *\nBOX = globals()")
                .at("GO")
                .needs(Module),
            // The module is the object.
            way("m", "").of("m").at("GO").read_as(Member).needs(Module),
            way("c = m", "BOX = m").at("GO").read_as(Member).needs(Module),
            way("vars(m)", "BOX = vars(m)").at("GO").needs(Module),
            way("m.__dict__", "BOX = m.__dict__").at("GO").needs(Module),
            way("{**vars(m)}", "BOX = {**vars(m)}").at("GO").needs(Module),
            way("{ k: m }[k]", "BOX = {\"run\": m}[\"run\"]").at("GO").read_as(Member).needs(Module),
            way(
                "dict(inspect.getmembers(m))",
                "import inspect\nBOX = dict(inspect.getmembers(m))",
            )
            .at("GO")
            .needs(Module),
            way(
                "import_module(..)",
                "from importlib import import_module\nBOX = import_module(\"PATH\")",
            )
            .at("GO")
            .read_as(Member)
            .needs(Module),
        ]
    }

    /// How a file reads `it` and calls what it finds, for each kind of object.
    pub fn calls(kind: Kind) -> Vec<(&'static str, &'static str)> {
        match kind {
            Item => vec![
                ("o[k]()", "IT[KEY]()"),
                ("(o[k])()", "(IT[KEY])()"),
                ("o.get(k)()", "IT.get(KEY)()"),
                ("o.__getitem__(k)()", "IT.__getitem__(KEY)()"),
                ("dict(o).pop(k)()", "dict(IT).pop(KEY)()"),
                ("f = o[k]", "f = IT[KEY]\nf()"),
                ("(f := o[k])()", "(f := IT[KEY])()"),
                ("f(o[k])", "first = lambda f: f()\nfirst(IT[KEY])"),
                (
                    "itemgetter(k)(o)()",
                    "import operator\noperator.itemgetter(KEY)(IT)()",
                ),
                (
                    "operator.call(o[k])",
                    "import operator\noperator.call(IT[KEY])",
                ),
                ("[o[k]() for ..]", "[IT[k]() for k in [KEY]]"),
                (
                    "SimpleNamespace(**o)",
                    "from types import SimpleNamespace\ngetattr(SimpleNamespace(**IT), KEY)()",
                ),
            ],
            Index => vec![
                ("l[i]()", "IT[int(KEY)]()"),
                ("f = l[i]", "f = IT[int(KEY)]\nf()"),
                ("next(iter(l))()", "next(iter(IT))()"),
                ("for f in l", "for f in IT: f()"),
                ("[f() for f in l]", "[f() for f in IT]"),
                ("f, = l", "f, *_ = IT\nf()"),
                ("map(.., l)", "list(map(lambda f: f(), IT))"),
                (
                    "itemgetter(i)(l)()",
                    "import operator\noperator.itemgetter(int(KEY))(IT)()",
                ),
            ],
            Member => vec![
                ("getattr(o, k)()", "getattr(IT, KEY)()"),
                ("getattr(o, k, None)()", "getattr(IT, KEY, None)()"),
                ("f = getattr(o, k)", "f = getattr(IT, KEY)\nf()"),
                (
                    "f(getattr(o, k))",
                    "first = lambda f: f()\nfirst(getattr(IT, KEY))",
                ),
                ("getattr renamed", "read = getattr\nread(IT, KEY)()"),
                (
                    "attrgetter(k)(o)()",
                    "import operator\noperator.attrgetter(KEY)(IT)()",
                ),
                (
                    "methodcaller(k)(o)",
                    "import operator\noperator.methodcaller(KEY)(IT)",
                ),
                (
                    "partial(getattr, o)(k)()",
                    "from functools import partial\npartial(getattr, IT)(KEY)()",
                ),
                (
                    "[getattr(o, k)() for ..]",
                    "[getattr(IT, k)() for k in [KEY]]",
                ),
                ("({ k: o })[k]..", "getattr({\"o\": IT}[\"o\"], KEY)()"),
            ],
        }
    }
}

/// The case of one entry from each column, if the way fits the setting.
fn case(
    is_python: bool,
    way: &Way,
    (place, get): (Place, Get),
    call: (&str, &str),
) -> Option<Case> {
    let fits = match way.needs {
        Anything => true,
        Name => matches!(get, Get::Defines | Get::Imports),
        Module => get == Get::ImportsModule,
        Definition => get == Get::Defines,
    };
    if !fits {
        return None;
    }
    let definition = match is_python {
        true => "def GO(*_):\n    return 1",
        false => "function GO(..._: any[]) { return 1; }\nexport { GO };",
    };
    let folder = if place == Place::Outside {
        "lib"
    } else {
        "app"
    };
    let (from, value) = match (is_python, get) {
        (_, Get::Defines) => (format!("{definition}\n"), "GO"),
        (true, Get::Imports) => ("from app.first import GO\n".into(), "GO"),
        (true, Get::Renames) => ("from app.first import GO as OTHER\n".into(), "OTHER"),
        (true, Get::ImportsModule) if way.needs == Module && way.text.contains("PATH") => {
            (String::new(), "m.GO")
        }
        (true, Get::ImportsModule) => ("import app.first as m\n".into(), "m.GO"),
        (false, Get::Imports) => ("import { GO } from \"../app/first.ts\";\n".into(), "GO"),
        (false, Get::Renames) => (
            "import { GO as OTHER } from \"../app/first.ts\";\n".into(),
            "OTHER",
        ),
        (false, Get::ImportsModule) => ("import * as m from \"../app/first.ts\";\n".into(), "m.GO"),
    };
    let is_script = way.text.contains("SCRIPT");
    // Such a way has its own place for the definition.
    let from = if way.needs == Definition {
        String::new()
    } else {
        from
    };
    let filled = way
        .text
        .replace("SCRIPT", "function GO(..._: any[]) { return 1; }")
        .replace("ITSELF", "\"./first.ts\"")
        .replace("DEF", definition)
        .replace("PATH", "app.first")
        .replace("FN", value);
    let object = way.object.replace("FN", value);
    let (it, export, import) = match (place, is_python) {
        (Place::Alone | Place::AtTheCall, _) => (object, String::new(), String::new()),
        // A script gives nothing on, and each file has its functions.
        _ if is_script => (object, String::new(), String::new()),
        (_, true) => {
            let file = if place == Place::Beside {
                "first"
            } else {
                "second"
            };
            let import = format!("from {folder}.{file} import KEPT\n");
            ("KEPT".into(), format!("KEPT = {object}\n"), import)
        }
        (_, false) => {
            let file = if place == Place::Beside {
                "first"
            } else {
                "second"
            };
            let import = format!("import {{ KEPT }} from \"../{folder}/{file}.ts\";\n");
            (
                "KEPT".into(),
                format!("export const KEPT: any = {object};\n"),
                import,
            )
        }
    };
    let key = if is_python {
        "input()"
    } else {
        "process.argv[2]!"
    };
    let call_text = call.1.replace("IT", &it).replace("KEY", key);
    let extension = if is_python { "py" } else { "ts" };
    let path = |folder: &str, file: &str| format!("{folder}/{file}.{extension}");
    let own = format!("{definition}\n");
    let (files, user) = match place {
        Place::Alone => {
            let text = format!("{from}{filled}{call_text}\n");
            (vec![(path("app", "first"), text)], path("app", "first"))
        }
        Place::Beside => {
            let text = format!("{from}{filled}{export}");
            let user = path("app", "third");
            let caller = (user.clone(), format!("{import}{call_text}\n"));
            (vec![(path("app", "first"), text), caller], user)
        }
        Place::AtTheCall => {
            let user = path("app", "third");
            let caller = (user.clone(), format!("{from}{filled}{call_text}\n"));
            (vec![(path("app", "first"), own), caller], user)
        }
        Place::Inside | Place::Outside => {
            let user = path("app", "third");
            let between = (path(folder, "second"), format!("{from}{filled}{export}"));
            let caller = (user.clone(), format!("{import}{call_text}\n"));
            (vec![(path("app", "first"), own), caller, between], user)
        }
    };
    let mut files = files;
    if is_python {
        files.extend(["app", "lib"].map(|folder| (path(folder, "__init__"), String::new())));
    }
    let place = match place {
        Place::Alone => "all in one file",
        Place::Beside => "beside the function",
        Place::Inside => "in a file inside",
        Place::Outside => "in a file outside",
        Place::AtTheCall => "in the calling file",
    };
    let get = match get {
        Get::Defines => "a",
        Get::Imports => "import a",
        Get::Renames => "import a as b",
        Get::ImportsModule => "m.a",
    };
    let language = if is_python { "python " } else { "" };
    let name = format!("{language}{} | {place} | {get} | {}", way.name, call.0);
    let key = way.key.into();
    Some(Case {
        name,
        files,
        user,
        key,
    })
}

/// Every case, or those in which each way meets each call once, and each setting once.
fn cases(is_whole: bool) -> Vec<Case> {
    let mut all = vec![];
    for is_python in [false, true] {
        let ways = if is_python {
            python::ways()
        } else {
            typescript::ways()
        };
        for (number, way) in ways.iter().enumerate() {
            let calls = match is_python {
                true => python::calls(way.kind),
                false => typescript::calls(),
            };
            let fits = |setting| case(is_python, way, setting, calls[0]).is_some();
            let settings: Vec<_> = SETTINGS.into_iter().filter(|s| fits(*s)).collect();
            assert!(!settings.is_empty(), "{}", way.name);
            let (s, c) = (settings.len(), calls.len());
            for turn in 0..s * c {
                let (setting, call) = (turn % s, turn / s);
                // Each call comes with one setting, and each setting with one call.
                let is_shown = (call + number) % s == setting || (setting + number) % c == call;
                if is_whole || is_shown {
                    all.extend(case(is_python, way, settings[setting], calls[call]));
                }
            }
        }
    }
    all
}

fn check(is_whole: bool) {
    let cases = cases(is_whole);
    if let Some(folder) = std::env::var_os("ZEXPLORE_CASES") {
        write_all(&cases, Path::new(&folder));
    }
    let all = cases.len();
    let (mut complete, mut wrong) = (0, vec![]);
    for (some, names) in on_threads(in_parts(cases), |part| ask_all(&part)) {
        complete += some;
        wrong.extend(names);
    }
    wrong.sort();
    eprintln!(
        "{all} cases, {complete} complete, {} of them wrong",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Writes each case into a folder of its own, with its name, the file that runs and the key.
fn write_all(cases: &[Case], folder: &Path) {
    for (n, case) in cases.iter().enumerate() {
        let folder = folder.join(format!("case{n}"));
        let own = |text: &str| super::ways::own_names(n, text);
        for (path, text) in &case.files {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, own(text)).unwrap();
        }
        let about = [case.name.as_str(), &case.user, &own(&case.key)];
        fs::write(folder.join("about.txt"), about.join("\n")).unwrap();
    }
}

#[test]
fn exp_cov_003_an_object_with_the_function_hides_no_call() {
    check(false);
}

#[test]
#[ignore = "takes minutes in a debug build"]
fn exp_cov_003_no_combination_of_every_way_into_an_object_hides_a_call() {
    check(true);
}

/// A command in `lib` picks a function by a computed key of `globals()`. That can be `load_all`,
/// which its file imports at the top, or `load_one`, which it imports under `global`. It is never
/// `load`, which only a function has under a name of its own. `run` calls what it is given.
const COMMAND: [(&str, &str); 2] = [
    (
        "app/first.py",
        r#"def load():
    return 1


def load_all():
    return 2


def load_one():
    return 3


def run(f):
    f()


load()
"#,
    ),
    (
        "lib/command.py",
        r#"from app.first import load_all, run


def local():
    from app.first import load
    load()


def shared():
    global load_one
    from app.first import load_one


shared()
run(globals()[input()])
"#,
    ),
];

fn ask_beside_the_command(name: &str) -> QueryResult {
    let mut project = Project::empty("command");
    for (path, text) in COMMAND {
        project.write(path, text);
    }
    for folder in ["app", "lib"] {
        project.write(&format!("{folder}/__init__.py"), String::new());
    }
    index_all(&mut project);
    let question = in_file(name, "app/first.py");
    project.ask(with(question, "scope", json!(["app"])))
}

#[test]
fn exp_cov_003_an_imported_name_can_be_read_from_globals() {
    for name in ["load_all", "load_one"] {
        let found = ask_beside_the_command(name);
        assert_eq!(found.status, Status::Partial, "{found:?}");
    }
}

#[test]
#[ignore = "too cautious until ZEXP-115"]
fn exp_cov_003_an_import_inside_a_function_is_no_name_of_the_module() {
    let found = ask_beside_the_command("load");
    assert_eq!(found.status, Status::Complete, "{found:?}");
    assert_eq!(sites(&found).len(), 1, "{found:?}");
}
