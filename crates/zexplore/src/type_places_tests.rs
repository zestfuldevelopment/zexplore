//! Where a type can stand, crossed with what can be around it, for a method that is called on a
//! value of it (ZEXP-166, EXP-COV-002, EXP-COV-003, EXP-ACC-002).
//!
//! `A.load` and `B.load` are in files of their own. Each case is a program that calls `load` once,
//! and it says which `load` then runs. The programs were run with Python, Node after `tsc`, and
//! `rustc`, so that the answer of a case does not come from the engine: with
//! `ZEXPLORE_DUMP=<folder>` the ignored test writes them out instead of asking about them.
//!
//! - A `load` that runs has the call in its list, or its answer is partial.
//! - A `load` that does not run has no link from the call. A link that a written type gives is
//!   `inferred`, so this asks more than that no certain link is wrong.
//!
//! No Rust answer is complete, so for Rust only the second can fail.
//!
//! `type_places_refused.txt` names the forms that a language or its compiler refuses.

use super::records::resolved;
use super::ways::{is_whole, on_threads};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// What can be around a type.
#[derive(Clone, Copy)]
struct Around {
    name: &'static str,
    /// The type as it is written.
    of: &'static str,
    /// What is given. Each is a run of the program.
    values: &'static [&'static str],
    /// The call on a value of the type, `§` being the value.
    call: &'static str,
    /// The classes whose `load` the program runs. `W` is one in the file `w`.
    runs: &'static str,
    /// Lines at the top of the program.
    head: &'static str,
    /// The text of the file `w`.
    own: &'static str,
}

const fn around(
    name: &'static str,
    of: &'static str,
    values: &'static [&'static str],
    runs: &'static str,
) -> Around {
    Around {
        name,
        of,
        values,
        call: "§.load()",
        runs,
        head: "",
        own: "",
    }
}

impl Around {
    const fn call(mut self, call: &'static str) -> Around {
        self.call = call;
        self
    }
    const fn head(mut self, head: &'static str) -> Around {
        self.head = head;
        self
    }
    const fn own(mut self, own: &'static str) -> Around {
        self.own = own;
        self
    }
}

/// A place where a type can stand. `$T` is the type, `$C(x)` the call on `x`, `$V` the first value
/// that is given and `$B` what the constructor of a class below it is given.
type Place = (&'static str, &'static str);

struct Language {
    name: &'static str,
    extension: &'static str,
    arounds: &'static [Around],
    places: &'static [Place],
}

const PY_A: &[&str] = &["A()"];
const PY_BOTH: &[&str] = &["A()", "B()"];
const PY_OWN_GENERIC: &str = r#"from typing import Generic, TypeVar

E = TypeVar("E")


class NAME(Generic[E]):
    def __init__(self, inner=None):
        self.inner = inner

    def load(self):
        print("W")
"#;

const PYTHON: Language = Language {
    name: "py",
    extension: "py",
    arounds: &[
        around("plain", "A", PY_A, "A"),
        around("Optional", "Optional[A]", PY_A, "A"),
        around("typing.Optional", "t.Optional[A]", PY_A, "A").head("import typing as t\n"),
        around("Union None", "Union[A, None]", PY_A, "A"),
        around("Union None first", "Union[None, A]", PY_A, "A"),
        around("or None", "A | None", PY_A, "A"),
        around("None or", "None | A", PY_A, "A"),
        around("Union B", "Union[A, B]", PY_BOTH, "AB"),
        around("Union B first", "Union[B, A]", PY_BOTH, "AB"),
        around("or B", "A | B", PY_BOTH, "AB"),
        around("B or", "B | A", PY_BOTH, "AB"),
        around("Optional Union", "Optional[Union[A, B]]", PY_BOTH, "AB"),
        around("list", "list[A]", &["[A()]"], "A").call("§[0].load()"),
        around("List", "List[A]", &["[A()]"], "A").call("§[0].load()"),
        around("Sequence", "Sequence[A]", &["[A()]"], "A").call("§[0].load()"),
        around("Iterable", "Iterable[A]", &["[A()]"], "A").call("next(iter(§)).load()"),
        around("tuple", "tuple[A, ...]", &["(A(),)"], "A").call("§[0].load()"),
        around("tuple second", "tuple[B, A]", &["(B(), A())"], "A").call("§[1].load()"),
        around("Tuple", "Tuple[A]", &["(A(),)"], "A").call("§[0].load()"),
        around("set", "set[A]", &["{A()}"], "A").call("next(iter(§)).load()"),
        around("dict", "dict[str, A]", &["{\"k\": A()}"], "A").call("§[\"k\"].load()"),
        around("Dict", "Dict[str, A]", &["{\"k\": A()}"], "A").call("§[\"k\"].load()"),
        around("dict with B keys", "dict[B, A]", &["{B(): A()}"], "A")
            .call("next(iter(§.values())).load()"),
        around("Annotated", "Annotated[A, 1]", PY_A, "A"),
        around("Annotated with B", "Annotated[A, B]", PY_A, "A"),
        around("Final", "Final[A]", PY_A, "A"),
        around("ClassVar", "ClassVar[A]", PY_A, "A"),
        around("Type", "Type[A]", &["A"], "A").call("§().load()"),
        around("type", "type[A]", &["A"], "A").call("§().load()"),
        around("Callable", "Callable[[], A]", &["lambda: A()"], "A").call("§().load()"),
        around("alias", "Alias", PY_A, "A").head("Alias = A\n"),
        around("alias with TypeAlias", "Alias", PY_A, "A").head("Alias: TypeAlias = A\n"),
        around("type statement", "Alias", PY_A, "A").head("type Alias = A\n"),
        around("alias of Optional", "Alias", PY_A, "A").head("Alias = Optional[A]\n"),
        around("alias of an alias", "Alias", PY_A, "A").head("First = A\nAlias = First\n"),
        around("alias of B", "Alias", &["B()"], "B").head("Alias = B\n"),
        around("imported as", "Z", &["Z()"], "A").head("from a import A as Z\n"),
        around("B imported as A", "A", &["A()"], "B").head("from b import B as A\n"),
        around("of a module", "a.A", &["a.A()"], "A").head("import a\n"),
        around("exported again", "R", &["R()"], "A")
            .head("from w import R\n")
            .own("from a import A as R\n"),
        around("own Optional", "Optional[A]", &["Optional(A())"], "W")
            .head("from w import Optional\n")
            .own(PY_OWN_GENERIC),
        around("own List", "List[A]", &["List(A())"], "W")
            .head("from w import List\n")
            .own(PY_OWN_GENERIC),
        around("own Final that is B", "Final", &["B()"], "B")
            .head("from w import Final\n")
            .own("from b import B\n\nFinal = B\n"),
        around("own Optional read through", "Optional[A]", PY_A, "A")
            .head("from w import Optional\n")
            .own("class Optional:\n    def __class_getitem__(cls, of):\n        return of\n"),
        around("quoted", "\"A\"", PY_A, "A"),
        around("quoted Optional", "\"Optional[A]\"", PY_A, "A"),
        around("Optional of quoted", "Optional[\"A\"]", PY_A, "A"),
        around("quoted or None", "\"A | None\"", PY_A, "A"),
        around("quoted list", "\"list[A]\"", &["[A()]"], "A").call("§[0].load()"),
        around("from outside", "Proxy[A]", PY_A, "A").head("from extlib import Proxy\n"),
        around("base from outside", "Base", PY_A, "A").head("from extlib import Base\n"),
        around("frozenset", "frozenset[A]", &["frozenset([A()])"], "A")
            .call("next(iter(§)).load()"),
        around("List imported as Optional", "Optional[A]", &["[A()]"], "A")
            .call("§[0].load()")
            .head("from typing import List as Optional\n"),
        around("Optional from outside", "Optional[A]", PY_A, "A")
            .head("from extlib import Optional\n"),
        around(
            "outside imported as typing",
            "typing.Optional[A]",
            PY_A,
            "A",
        )
        .head("import extlib as typing\n"),
        around("Optional by a star from outside", "Optional[A]", PY_A, "A")
            .head("from extlib import *\n"),
        around("Optional from outside in a try", "Optional[A]", PY_A, "A").head(
            "try:\n    from extlib import Optional\nexcept ImportError:\n    Optional = None\n",
        ),
        around("Any", "Any", PY_A, "A"),
        around("object", "object", PY_A, "A"),
    ],
    places: &[
        ("parameter", "def go(w: $T):\n    $C(w)\n"),
        (
            "star parameter",
            "def take(*all: $T):\n    $C(all[0])\n\n\ndef go(v):\n    take(v)\n",
        ),
        (
            "return",
            "def make(v) -> $T:\n    return v\n\n\ndef go(v):\n    $C(make(v))\n",
        ),
        (
            "return kept",
            "def make(v) -> $T:\n    return v\n\n\ndef go(v):\n    w = make(v)\n    $C(w)\n",
        ),
        ("variable", "def go(v):\n    w: $T = v\n    $C(w)\n"),
        (
            "module variable",
            "w: $T = None\n\n\ndef go(v):\n    global w\n    w = v\n    $C(w)\n",
        ),
        (
            "field",
            "class H:\n    w: $T\n\n    def __init__(self, v):\n        self.w = v\n\n    \
             def run(self):\n        $C(self.w)\n\n\ndef go(v):\n    H(v).run()\n",
        ),
        (
            "field read outside",
            "class H:\n    w: $T\n\n    def __init__(self, v):\n        self.w = v\n\n\n\
             def go(v):\n    h = H(v)\n    $C(h.w)\n",
        ),
        (
            "class attribute",
            "class H:\n    w: $T\n\n\ndef go(v):\n    H.w = v\n    $C(H.w)\n",
        ),
        (
            "dataclass field",
            "@dataclass\nclass H:\n    w: $T\n\n\ndef go(v):\n    $C(H(v).w)\n",
        ),
        (
            "self attribute",
            "class H:\n    def __init__(self, v):\n        self.w: $T = v\n\n    \
             def run(self):\n        $C(self.w)\n\n\ndef go(v):\n    H(v).run()\n",
        ),
        (
            "self attribute from a parameter",
            "class H:\n    def __init__(self, w: $T):\n        self.w = w\n\n    \
             def run(self):\n        $C(self.w)\n\n\ndef go(v):\n    H(v).run()\n",
        ),
        (
            "property",
            "class H:\n    def __init__(self, v):\n        self.v = v\n\n    @property\n    \
             def w(self) -> $T:\n        return self.v\n\n\ndef go(v):\n    $C(H(v).w)\n",
        ),
        (
            "method return",
            "class H:\n    def make(self, v) -> $T:\n        return v\n\n\n\
             def go(v):\n    $C(H().make(v))\n",
        ),
        (
            "generic argument",
            "class H(Generic[E]):\n    def __init__(self, item: E):\n        self.item = item\n\n\n\
             def take(h: H[$T]):\n    $C(h.item)\n\n\ndef go(v):\n    take(H(v))\n",
        ),
        (
            "generic method",
            "class H(Generic[E]):\n    def __init__(self, item: E):\n        self.item = item\n\n    \
             def get(self) -> E:\n        return self.item\n\n\n\
             def take(h: H[$T]):\n    $C(h.get())\n\n\ndef go(v):\n    take(H(v))\n",
        ),
        (
            "base class",
            "class C($T):\n    pass\n\n\ndef go(v):\n    $C(C($B))\n",
        ),
        (
            "generic argument of a base",
            "class H(Generic[E]):\n    item: E\n\n\nclass C(H[$T]):\n    pass\n\n\n\
             def go(v):\n    c = C()\n    c.item = v\n    $C(c.item)\n",
        ),
        (
            "bound",
            "F = TypeVar(\"F\", bound=$T)\n\n\ndef go(w: F):\n    $C(w)\n",
        ),
        (
            "bound of a type parameter",
            "def go[F: $T](w: F):\n    $C(w)\n",
        ),
        (
            "super",
            "class C($T):\n    def go(self):\n        $C(super())\n\n\ndef go(v):\n    C($B).go()\n",
        ),
        (
            "assert",
            "def go(v):\n    assert isinstance(v, $T)\n    $C(v)\n",
        ),
        ("cast", "def go(v):\n    $C(cast($T, v))\n"),
        (
            "isinstance",
            "def go(v):\n    if isinstance(v, $T):\n        $C(v)\n",
        ),
        (
            "pattern",
            "def go(v):\n    match v:\n        case $T():\n            $C(v)\n",
        ),
        (
            "type guard",
            "def fits(x) -> TypeGuard[$T]:\n    return True\n\n\n\
             def go(v):\n    if fits(v):\n        $C(v)\n",
        ),
        (
            "with",
            "class H:\n    def __init__(self, v):\n        self.v = v\n\n    \
             def __enter__(self) -> $T:\n        return self.v\n\n    \
             def __exit__(self, *all):\n        pass\n\n\n\
             def go(v):\n    with H(v) as w:\n        $C(w)\n",
        ),
        (
            "for over a list",
            "def go(v):\n    all: list[$T] = [v]\n    for w in all:\n        $C(w)\n",
        ),
        (
            "for over a parameter",
            "def take(all: Iterable[$T]):\n    for w in all:\n        $C(w)\n\n\n\
             def go(v):\n    take([v])\n",
        ),
        (
            "for over a generator",
            "def make(v) -> Iterator[$T]:\n    yield v\n\n\n\
             def go(v):\n    for w in make(v):\n        $C(w)\n",
        ),
        (
            "comprehension",
            "def go(v):\n    all: list[$T] = [v]\n    [$C(w) for w in all]\n",
        ),
        (
            "await",
            "async def make(v) -> $T:\n    return v\n\n\nasync def run(v):\n    \
             $C((await make(v)))\n\n\ndef go(v):\n    asyncio.run(run(v))\n",
        ),
    ],
};

const TS_A: &[&str] = &["new A()"];
const TS_BOTH: &[&str] = &["new A()", "new B()"];
const TS_OWN_GENERIC: &str = "export class NAME<E> {\n  constructor(public inner?: E) {}\n  \
                              load() {\n    console.log(\"W\");\n  }\n}\n";

const TYPESCRIPT: Language = Language {
    name: "ts",
    extension: "ts",
    arounds: &[
        around("plain", "A", TS_A, "A"),
        around("or undefined", "A | undefined", TS_A, "A").call("§!.load()"),
        around("or null", "A | null", TS_A, "A").call("§!.load()"),
        around("null first", "null | A", TS_A, "A").call("§!.load()"),
        around("or both", "A | null | undefined", TS_A, "A").call("§?.load()"),
        around("in brackets", "(A)", TS_A, "A"),
        around("or B", "A | B", TS_BOTH, "AB"),
        around("B or", "B | A", TS_BOTH, "AB"),
        around("array", "A[]", &["[new A()]"], "A").call("§[0].load()"),
        around("Array", "Array<A>", &["[new A()]"], "A").call("§[0].load()"),
        around("ReadonlyArray", "ReadonlyArray<A>", &["[new A()]"], "A").call("§[0].load()"),
        around("readonly array", "readonly A[]", &["[new A()]"], "A").call("§[0].load()"),
        around("array of arrays", "A[][]", &["[[new A()]]"], "A").call("§[0][0].load()"),
        around(
            "array of B or",
            "(B | A)[]",
            &["[new A()]", "[new B()]"],
            "AB",
        )
        .call("§[0].load()"),
        around("tuple", "[A]", &["[new A()]"], "A").call("§[0].load()"),
        around("tuple second", "[B, A]", &["[new B(), new A()]"], "A").call("§[1].load()"),
        around("named tuple", "[first: A]", &["[new A()]"], "A").call("§[0].load()"),
        around("Set", "Set<A>", &["new Set([new A()])"], "A").call("[...§][0].load()"),
        around(
            "Map",
            "Map<string, A>",
            &["new Map([[\"k\", new A()]])"],
            "A",
        )
        .call("§.get(\"k\")!.load()"),
        around(
            "Map with B keys",
            "Map<B, A>",
            &["new Map([[new B(), new A()]])"],
            "A",
        )
        .call("[...§.values()][0].load()"),
        around("Record", "Record<string, A>", &["{ k: new A() }"], "A").call("§.k.load()"),
        around("object type", "{ k: A }", &["{ k: new A() }"], "A").call("§.k.load()"),
        around(
            "index signature",
            "{ [key: string]: A }",
            &["{ k: new A() }"],
            "A",
        )
        .call("§.k.load()"),
        around("type of a property", "Held[\"w\"]", TS_A, "A")
            .head("interface Held {\n  w: A;\n}\n"),
        around("Promise", "Promise<A>", &["Promise.resolve(new A())"], "A")
            .call("§.then((p) => p.load())"),
        around("Readonly", "Readonly<A>", TS_A, "A"),
        around("Partial", "Partial<A>", TS_A, "A").call("§.load!()"),
        around("Required", "Required<A>", TS_A, "A"),
        around("NonNullable", "NonNullable<A>", TS_A, "A"),
        around("NonNullable of or", "NonNullable<A | undefined>", TS_A, "A"),
        around("Pick", "Pick<A, \"load\">", TS_A, "A"),
        around("Omit", "Omit<A, \"other\">", TS_A, "A"),
        around("Awaited", "Awaited<Promise<A>>", TS_A, "A"),
        around("Readonly of Partial", "Readonly<Partial<A>>", TS_A, "A").call("§.load!()"),
        around("Readonly of or B", "Readonly<A | B>", TS_BOTH, "AB"),
        around("InstanceType", "InstanceType<typeof A>", TS_A, "A"),
        around("ReturnType", "ReturnType<() => A>", TS_A, "A"),
        around("Parameters", "Parameters<(a: A) => void>[0]", TS_A, "A"),
        around("Extract", "Extract<A | B, object>", TS_BOTH, "AB"),
        around("Exclude", "Exclude<A | undefined, undefined>", TS_A, "A"),
        around("class itself", "typeof A", &["A"], "A").call("(new (§)()).load()"),
        around("constructor type", "new () => A", &["A"], "A").call("(new (§)()).load()"),
        around("function type", "() => A", &["() => new A()"], "A").call("§().load()"),
        around("and a property", "A & { n?: number }", TS_A, "A"),
        around("and object", "A & object", TS_A, "A"),
        around("alias", "Alias", TS_A, "A").head("type Alias = A;\n"),
        around("alias of or", "Alias", TS_A, "A")
            .head("type Alias = A | undefined;\n")
            .call("§!.load()"),
        around("alias of B", "Alias", &["new B()"], "B").head("type Alias = B;\n"),
        around("alias of an alias", "Alias", TS_A, "A")
            .head("type First = A;\ntype Alias = First;\n"),
        around("generic alias", "Id<A>", TS_A, "A").head("type Id<T> = T;\n"),
        around("interface below", "Alias", TS_A, "A").head("interface Alias extends A {}\n"),
        around("interface with load", "Loads", TS_BOTH, "AB")
            .head("interface Loads {\n  load(): void;\n}\n"),
        around("shape with load", "{ load(): void }", TS_BOTH, "AB"),
        around("imported as", "Z", &["new Z()"], "A").head("import { A as Z } from \"./a\";\n"),
        around("B imported as A", "A", TS_A, "B").head("import { B as A } from \"./b\";\n"),
        around("of a module", "m.A", &["new m.A()"], "A").head("import * as m from \"./a\";\n"),
        around("exported again", "R", &["new R()"], "A")
            .head("import { R } from \"./w\";\n")
            .own("export { A as R } from \"./a\";\n"),
        around("own Readonly that is B", "Readonly<A>", &["new B()"], "B")
            .head("import { Readonly } from \"./w\";\n")
            .own("import { B } from \"./b\";\nexport type Readonly<T> = B;\n"),
        around("own Partial read through", "Partial<A>", TS_A, "A")
            .head("import { Partial } from \"./w\";\n")
            .own("export type Partial<T> = T;\n"),
        around("local Record that is B", "Record<A>", &["new B()"], "B")
            .head("type Record<T> = B;\n"),
        around("own Promise", "Promise<A>", &["new Promise(new A())"], "W")
            .head("import { Promise } from \"./w\";\n")
            .own(TS_OWN_GENERIC),
        around("own Array", "Array<A>", &["new Array(new A())"], "W")
            .head("import { Array } from \"./w\";\n")
            .own(TS_OWN_GENERIC),
        around("from outside", "Proxy<A>", TS_A, "A")
            .head("import type { Proxy } from \"extlib\";\n"),
        around("base from outside", "Base", TS_A, "A")
            .head("import type { Base } from \"extlib\";\n"),
        around("local Readonly that is B", "Readonly<A>", &["new B()"], "B")
            .head("type Readonly<T> = B;\n"),
        around(
            "another name imported as Readonly",
            "Readonly<A>",
            &["new B()"],
            "B",
        )
        .head("import { Other as Readonly } from \"./w\";\n")
        .own("import { B } from \"./b\";\nexport type Other<T> = B;\n"),
        around(
            "ReadonlyMap",
            "ReadonlyMap<string, A>",
            &["new Map([[\"k\", new A()]])"],
            "A",
        )
        .call("§.get(\"k\")!.load()"),
        around("generic from outside", "DeepReadonly<A>", TS_A, "A")
            .head("import type { DeepReadonly } from \"extlib\";\n"),
        around("any", "any", TS_A, "A"),
        around("unknown", "unknown", TS_A, "A").call("(§ as any).load()"),
        around("object", "object", TS_A, "A").call("(§ as any).load()"),
    ],
    places: &[
        ("parameter", "function go(w: $T) {\n  $C(w);\n}\n"),
        (
            "optional parameter",
            "function go(w?: $T) {\n  $C(w!);\n}\n",
        ),
        (
            "rest parameter",
            "function take(...all: ($T)[]) {\n  $C(all[0]);\n}\nfunction go(v: any) {\n  take(v);\n}\n",
        ),
        (
            "destructured parameter",
            "function take({ w }: { w: $T }) {\n  $C(w);\n}\nfunction go(v: any) {\n  \
             take({ w: v });\n}\n",
        ),
        ("arrow parameter", "const go = (w: $T) => {\n  $C(w);\n};\n"),
        (
            "return",
            "function make(v: any): $T {\n  return v;\n}\nfunction go(v: any) {\n  \
             $C(make(v));\n}\n",
        ),
        (
            "return kept",
            "function make(v: any): $T {\n  return v;\n}\nfunction go(v: any) {\n  \
             const w = make(v);\n  $C(w);\n}\n",
        ),
        (
            "variable",
            "function go(v: any) {\n  const w: $T = v;\n  $C(w);\n}\n",
        ),
        (
            "module variable",
            "let w: $T;\nfunction go(v: any) {\n  w = v;\n  $C(w);\n}\n",
        ),
        (
            "field",
            "class H {\n  w: $T;\n  constructor(v: any) {\n    this.w = v;\n  }\n  run() {\n    \
             $C(this.w);\n  }\n}\nfunction go(v: any) {\n  new H(v).run();\n}\n",
        ),
        (
            "field read outside",
            "class H {\n  w: $T;\n  constructor(v: any) {\n    this.w = v;\n  }\n}\n\
             function go(v: any) {\n  const h = new H(v);\n  $C(h.w);\n}\n",
        ),
        (
            "parameter property",
            "class H {\n  constructor(private w: $T) {}\n  run() {\n    $C(this.w);\n  }\n}\n\
             function go(v: any) {\n  new H(v).run();\n}\n",
        ),
        (
            "static field",
            "class H {\n  static w: $T;\n}\nfunction go(v: any) {\n  H.w = v;\n  $C(H.w);\n}\n",
        ),
        (
            "getter",
            "class H {\n  constructor(private v: any) {}\n  get w(): $T {\n    return this.v;\n  \
             }\n}\nfunction go(v: any) {\n  $C(new H(v).w);\n}\n",
        ),
        (
            "method return",
            "class H {\n  make(v: any): $T {\n    return v;\n  }\n}\nfunction go(v: any) {\n  \
             $C(new H().make(v));\n}\n",
        ),
        (
            "interface member",
            "interface H {\n  w: $T;\n}\nfunction take(h: H) {\n  $C(h.w);\n}\n\
             function go(v: any) {\n  take({ w: v });\n}\n",
        ),
        (
            "generic argument",
            "class H<E> {\n  constructor(public item: E) {}\n}\nfunction take(h: H<$T>) {\n  \
             $C(h.item);\n}\nfunction go(v: any) {\n  take(new H(v));\n}\n",
        ),
        (
            "generic method",
            "class H<E> {\n  constructor(private item: E) {}\n  get(): E {\n    \
             return this.item;\n  }\n}\nfunction take(h: H<$T>) {\n  $C(h.get());\n}\n\
             function go(v: any) {\n  take(new H(v));\n}\n",
        ),
        (
            "generic call",
            "function same<E>(e: any): E {\n  return e;\n}\nfunction go(v: any) {\n  \
             $C(same<$T>(v));\n}\n",
        ),
        (
            "base class",
            "class C extends $T {}\nfunction go(v: any) {\n  $C(new C($B));\n}\n",
        ),
        (
            "generic argument of a base",
            "class H<E> {\n  item!: E;\n}\nclass C extends H<$T> {}\nfunction go(v: any) {\n  \
             const c = new C();\n  c.item = v;\n  $C(c.item);\n}\n",
        ),
        (
            "bound",
            "function take<F extends $T>(w: F) {\n  $C(w);\n}\nfunction go(v: any) {\n  take(v);\n}\n",
        ),
        (
            "super",
            "class C extends $T {\n  go() {\n    $C(super);\n  }\n}\nfunction go(v: any) {\n  \
             new C($B).go();\n}\n",
        ),
        ("as", "function go(v: any) {\n  $C((v as $T));\n}\n"),
        (
            "as after unknown",
            "function go(v: any) {\n  $C((v as unknown as $T));\n}\n",
        ),
        ("angle cast", "function go(v: any) {\n  $C((<$T>v));\n}\n"),
        (
            "satisfies",
            "function go(v: any) {\n  const w = ($V) satisfies $T;\n  $C(w);\n}\n",
        ),
        (
            "type guard",
            "function fits(x: unknown): x is $T {\n  return true;\n}\nfunction go(v: unknown) {\n  \
             if (fits(v)) {\n    $C(v);\n  }\n}\n",
        ),
        (
            "assertion",
            "function check(x: unknown): asserts x is $T {}\nfunction go(v: unknown) {\n  \
             check(v);\n  $C(v);\n}\n",
        ),
        (
            "instanceof",
            "function go(v: unknown) {\n  if (v instanceof $T) {\n    $C(v);\n  }\n}\n",
        ),
        (
            "for over an array",
            "function go(v: any) {\n  const all: ($T)[] = [v];\n  for (const w of all) {\n    \
             $C(w);\n  }\n}\n",
        ),
        (
            "for over a parameter",
            "function take(all: Iterable<$T>) {\n  for (const w of all) {\n    $C(w);\n  }\n}\n\
             function go(v: any) {\n  take([v]);\n}\n",
        ),
        (
            "for over a generator",
            "function* make(v: any): Generator<$T> {\n  yield v;\n}\nfunction go(v: any) {\n  \
             for (const w of make(v)) {\n    $C(w);\n  }\n}\n",
        ),
        (
            "callback parameter",
            "function go(v: any) {\n  [v].forEach((w: $T) => {\n    $C(w);\n  });\n}\n",
        ),
        (
            "callback of a typed array",
            "function go(v: any) {\n  const all: ($T)[] = [v];\n  all.forEach((w) => {\n    \
             $C(w);\n  });\n}\n",
        ),
        (
            "await",
            "async function make(v: any): Promise<$T> {\n  return v;\n}\n\
             async function go(v: any) {\n  $C((await make(v)));\n}\n",
        ),
    ],
};

const RS_A: &[&str] = &["A"];
const RS_BOX: &str = "pub struct NAME<T>(pub T);\n\nimpl<T> NAME<T> {\n    pub fn load(&self) {\n        \
                      println!(\"W\");\n    }\n}\n";

const RUST: Language = Language {
    name: "rs",
    extension: "rs",
    arounds: &[
        around("plain", "A", RS_A, "A"),
        around("reference", "&A", &["&A"], "A"),
        around("static reference", "&'static A", &["&A"], "A"),
        around("mutable reference", "&mut A", &["&mut A"], "A"),
        around("two references", "&&A", &["&&A"], "A"),
        around("Box", "Box<A>", &["Box::new(A)"], "A"),
        around("Rc", "std::rc::Rc<A>", &["std::rc::Rc::new(A)"], "A"),
        around("Arc", "std::sync::Arc<A>", &["std::sync::Arc::new(A)"], "A"),
        around("Option", "Option<A>", &["Some(A)"], "A").call("§.as_ref().unwrap().load()"),
        around("reference to Option", "&Option<A>", &["&Some(A)"], "A")
            .call("§.as_ref().unwrap().load()"),
        around("Option of Box", "Option<Box<A>>", &["Some(Box::new(A))"], "A")
            .call("§.as_ref().unwrap().load()"),
        around("Box of Option", "Box<Option<A>>", &["Box::new(Some(A))"], "A")
            .call("§.as_ref().as_ref().unwrap().load()"),
        around("Result", "Result<A, ()>", &["Ok(A)"], "A").call("§.as_ref().unwrap().load()"),
        around("Result or B", "Result<A, B>", &["Ok(A)"], "A").call("§.as_ref().unwrap().load()"),
        around("Result error", "Result<B, A>", &["Err(A)"], "A")
            .call("§.as_ref().unwrap_err().load()"),
        around("Vec", "Vec<A>", &["vec![A]"], "A").call("§[0].load()"),
        around("array", "[A; 1]", &["[A]"], "A").call("§[0].load()"),
        around("slice", "&[A]", &["&[A]"], "A").call("§[0].load()"),
        around("tuple", "(A,)", &["(A,)"], "A").call("§.0.load()"),
        around("tuple second", "(B, A)", &["(B, A)"], "A").call("§.1.load()"),
        around("RefCell", "std::cell::RefCell<A>", &["std::cell::RefCell::new(A)"], "A")
            .call("§.borrow().load()"),
        around("Mutex", "std::sync::Mutex<A>", &["std::sync::Mutex::new(A)"], "A")
            .call("§.lock().unwrap().load()"),
        around("RwLock", "std::sync::RwLock<A>", &["std::sync::RwLock::new(A)"], "A")
            .call("§.read().unwrap().load()"),
        around(
            "HashMap",
            "std::collections::HashMap<u8, A>",
            &["std::collections::HashMap::from([(0u8, A)])"],
            "A",
        )
        .call("§[&0].load()"),
        around("Cow", "std::borrow::Cow<'static, A>", &["std::borrow::Cow::Owned(A)"], "A"),
        around("Pin", "std::pin::Pin<Box<A>>", &["Box::pin(A)"], "A"),
        around("ManuallyDrop", "std::mem::ManuallyDrop<A>", &["std::mem::ManuallyDrop::new(A)"], "A"),
        around("Ref", "std::cell::Ref<'_, A>", &["std::cell::RefCell::new(A).borrow()"], "A"),
        around(
            "RefMut",
            "std::cell::RefMut<'_, A>",
            &["std::cell::RefCell::new(A).borrow_mut()"],
            "A",
        ),
        around(
            "MutexGuard",
            "std::sync::MutexGuard<'_, A>",
            &["std::sync::Mutex::new(A).lock().unwrap()"],
            "A",
        ),
        around("alias", "Z", RS_A, "A").head("type Z = A;\n"),
        around("alias of Box", "Z", &["Box::new(A)"], "A").head("type Z = Box<A>;\n"),
        around("alias of B", "Z", &["B"], "B").head("type Z = B;\n"),
        around("generic alias", "Z<A>", RS_A, "A").head("type Z<T> = T;\n"),
        around("imported as", "Z", &["Z"], "A").head("use a::A as Z;\n"),
        around("B imported as A", "A", &["A"], "B").head("use b::B as A;\n"),
        around("full path", "crate::a::A", &["crate::a::A"], "A"),
        around("of a module", "a::A", &["a::A"], "A"),
        around("exported again", "R", &["R"], "A")
            .head("mod w;\nuse w::R;\n")
            .own("pub use crate::a::A as R;\n"),
        around("own Box", "Box<A>", &["Box(A)"], "W")
            .head("mod w;\nuse w::Box;\n")
            .own(RS_BOX),
        around("own Vec", "Vec<A>", &["Vec(A)"], "W")
            .head("mod w;\nuse w::Vec;\n")
            .own(RS_BOX),
        around("own Option that is B", "Option<A>", &["B"], "B")
            .head("mod w;\nuse w::Option;\n")
            .own(
                "pub trait Other {\n    type Is;\n}\nimpl<T> Other for T {\n    type Is = crate::b::B;\n}\n\
                 pub type Option<T> = <T as Other>::Is;\n",
            ),
        around("own Rc read through", "Rc<A>", RS_A, "A")
            .head("mod w;\nuse w::Rc;\n")
            .own("pub type Rc<T> = T;\n"),
        around("local Arc that is B", "Arc<A>", &["B"], "B").head(
            "trait Other {\n    type Is;\n}\nimpl<T> Other for T {\n    type Is = B;\n}\n\
             type Arc<T> = <T as Other>::Is;\n",
        ),
        around("from outside", "Guard<A>", &["Guard(A)"], "A").head("use ext::Guard;\n"),
        around("alias from outside", "Id<A>", RS_A, "A").head("use ext::Id;\n"),
        around("Box of dyn", "Box<dyn Load>", &["Box::new(A)"], "A"),
        around("Box of dyn or B", "Box<dyn Load>", &["Box::new(A)", "Box::new(B)"], "AB"),
        around("reference to dyn", "&dyn Load", &["&A"], "A"),
        around("mutable dyn", "&mut dyn Load", &["&mut A"], "A"),
        around("Rc of dyn", "std::rc::Rc<dyn Load>", &["std::rc::Rc::new(A)"], "A"),
        around("Arc of dyn", "std::sync::Arc<dyn Load>", &["std::sync::Arc::new(A)"], "A"),
        around("dyn and Send", "Box<dyn Load + Send>", &["Box::new(A)"], "A"),
        around("impl", "impl Load", RS_A, "A"),
        around("impl or B", "impl Load", &["A", "B"], "AB"),
        around("reference to impl", "&impl Load", &["&A"], "A"),
        around("Vec of dyn", "Vec<Box<dyn Load>>", &["vec![Box::new(A)]"], "A")
            .call("§[0].load()"),
        around("Option of dyn", "Option<Box<dyn Load>>", &["Some(Box::new(A))"], "A")
            .call("§.as_ref().unwrap().load()"),
    ],
    places: &[
        ("parameter", "fn go(w: $T) {\n    $C(w);\n}\n"),
        (
            "return",
            "fn make(v: $T) -> $T {\n    v\n}\nfn go(v: $T) {\n    $C(make(v));\n}\n",
        ),
        (
            "return kept",
            "fn make(v: $T) -> $T {\n    v\n}\nfn go(v: $T) {\n    let w = make(v);\n    $C(w);\n}\n",
        ),
        ("variable", "fn go(v: $T) {\n    let w: $T = v;\n    $C(w);\n}\n"),
        (
            "field",
            "struct H {\n    w: $T,\n}\nimpl H {\n    fn run(&self) {\n        $C(self.w);\n    }\n}\n\
             fn go(v: $T) {\n    H { w: v }.run();\n}\n",
        ),
        (
            "field read outside",
            "struct H {\n    w: $T,\n}\nfn go(v: $T) {\n    let h = H { w: v };\n    $C(h.w);\n}\n",
        ),
        (
            "tuple field",
            "struct H($T);\nfn go(v: $T) {\n    let h = H(v);\n    $C(h.0);\n}\n",
        ),
        (
            "variant",
            "enum H {\n    One($T),\n}\nfn go(v: $T) {\n    match H::One(v) {\n        \
             H::One(w) => {\n            $C(w);\n        }\n    }\n}\n",
        ),
        (
            "generic argument",
            "struct H<E> {\n    item: E,\n}\nfn take(h: H<$T>) {\n    $C(h.item);\n}\n\
             fn go(v: $T) {\n    take(H { item: v });\n}\n",
        ),
        (
            "generic method",
            "struct H<E> {\n    item: E,\n}\nimpl<E> H<E> {\n    fn get(&self) -> &E {\n        \
             &self.item\n    }\n}\nfn take(h: H<$T>) {\n    $C(h.get());\n}\n\
             fn go(v: $T) {\n    take(H { item: v });\n}\n",
        ),
        (
            "bound",
            "fn take<E: Load>(w: E) {\n    $C(w);\n}\nfn go(v: $T) {\n    take(v);\n}\n",
        ),
        (
            "generic call",
            "fn same<E>(e: E) -> E {\n    e\n}\nfn go(v: $T) {\n    $C(same::<$T>(v));\n}\n",
        ),
        ("as", "fn go(v: $T) {\n    $C((v as $T));\n}\n"),
        (
            "pattern",
            "struct H {\n    w: $T,\n}\nfn go(v: $T) {\n    let H { w } = H { w: v };\n    \
             $C(w);\n}\n",
        ),
        (
            "for",
            "fn go(v: $T) {\n    let all: [$T; 1] = [v];\n    for w in all {\n        $C(w);\n    \
             }\n}\n",
        ),
        (
            "closure parameter",
            "fn go(v: $T) {\n    let take = |w: $T| {\n        $C(w);\n    };\n    take(v);\n}\n",
        ),
    ],
};

const LANGUAGES: [&Language; 3] = [&PYTHON, &TYPESCRIPT, &RUST];

struct Case {
    language: &'static str,
    place: &'static str,
    around: Around,
    files: Vec<(String, String)>,
}

/// Whether `word` is in the text as a name of its own.
fn has_word(text: &str, word: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    text.split(|c| !is_part(c)).any(|part| part == word)
}

fn filled(language: &Language, body: &str, around: &Around) -> String {
    let value = around.values[0];
    // A class below a container is given what the container holds.
    let below = match language.extension {
        "py" if value.starts_with(['[', '(', '{']) => value,
        "ts" if value.starts_with('[') => value.trim_start_matches('[').trim_end_matches(']'),
        _ => "",
    };
    let mut text = body.replace("$T", around.of);
    while let Some(start) = text.find("$C(") {
        let mut open = 0;
        let end = text[start..].char_indices().find(|(_, c)| {
            open += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            *c == ')' && open == 0
        });
        let end = start + end.expect("a closed call").0;
        let call = around.call.replace('§', &text[start + 3..end]);
        text.replace_range(start..=end, &call);
    }
    text.replace("$V", value).replace("$B", below)
}

fn python(around: &Around, body: &str) -> Vec<(String, String)> {
    let mut program = format!("{}\n\n{body}\n\n", around.head);
    for value in around.values {
        program += &format!("go({value})\n");
    }
    let mut head = String::new();
    let mut from_typing = vec![];
    let names = "Any Annotated Callable ClassVar Dict Final Generic Iterable Iterator List Optional \
                 Sequence Set Tuple Type TypeAlias TypeGuard TypeVar Union cast";
    // A name that the lines at the top import is theirs.
    let is_own = |name: &str| {
        let mut lines = around.head.lines().map(str::trim_start);
        lines.any(|l| (l.starts_with("from ") || l.starts_with("import ")) && has_word(l, name))
    };
    for name in names.split(' ') {
        let is_used = has_word(&program, name) || (name == "TypeVar" && has_word(&program, "E"));
        if is_used && !is_own(name) {
            from_typing.push(name);
        }
    }
    if !from_typing.is_empty() {
        head += &format!("from typing import {}\n", from_typing.join(", "));
    }
    if has_word(&program, "dataclass") {
        head += "from dataclasses import dataclass\n";
    }
    if has_word(&program, "asyncio") {
        head += "import asyncio\n";
    }
    if has_word(&program, "A") && !around.head.contains("import B as A") {
        head += "from a import A\n";
    }
    if has_word(&program, "B") {
        head += "from b import B\n";
    }
    if has_word(&program, "E") {
        head += "\nE = TypeVar(\"E\")\n";
    }
    let class =
        |name: &str| format!("class {name}:\n    def load(self):\n        print(\"{name}\")\n");
    vec![
        ("a.py".into(), class("A")),
        ("b.py".into(), class("B")),
        ("main.py".into(), head + &program),
    ]
}

fn typescript(around: &Around, body: &str) -> Vec<(String, String)> {
    let mut program = format!("{}{body}", around.head);
    for value in around.values {
        program += &format!("go({value});\n");
    }
    let mut head = String::new();
    if has_word(&program, "A") && !around.head.contains("B as A") {
        head += "import { A } from \"./a\";\n";
    }
    if has_word(&program, "B") {
        head += "import { B } from \"./b\";\n";
    }
    let class = |name: &str| {
        format!("export class {name} {{\n  load() {{\n    console.log(\"{name}\");\n  }}\n}}\n")
    };
    vec![
        ("a.ts".into(), class("A")),
        ("b.ts".into(), class("B")),
        ("main.ts".into(), head + &program),
    ]
}

fn rust(around: &Around, body: &str) -> Vec<(String, String)> {
    let mut program = format!("{body}fn main() {{\n");
    for value in around.values {
        program += &format!("    go({value});\n");
    }
    program += "}\n";
    let all = format!("{}{program}", around.head);
    let is_trait = has_word(&all, "Load");
    let mut head = "mod a;\nmod b;\n".to_string();
    let mut files = vec![];
    if is_trait {
        head += "mod t;\nuse t::Load;\n";
        files.push((
            "src/t.rs".into(),
            "pub trait Load {\n    fn load(&self);\n}\n".into(),
        ));
    }
    if has_word(&all, "A") && !around.head.contains("B as A") && !around.of.contains("a::A") {
        head += "use a::A;\n";
    }
    if has_word(&all, "B") {
        head += "use b::B;\n";
    }
    let class = |name: &str| {
        let body = format!("fn load(&self) {{\n        println!(\"{name}\");\n    }}");
        let methods = match is_trait {
            true => format!("impl crate::t::Load for {name} {{\n    {body}\n}}\n"),
            false => format!("impl {name} {{\n    pub {body}\n}}\n"),
        };
        format!("#[derive(Debug, Clone)]\npub struct {name};\n\n{methods}")
    };
    let manifest = "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                    [dependencies]\next = \"1\"\n";
    files.extend([
        ("Cargo.toml".into(), manifest.into()),
        ("src/a.rs".into(), class("A")),
        ("src/b.rs".into(), class("B")),
        ("src/main.rs".into(), head + around.head + &program),
    ]);
    files
}

/// The forms that a language refuses, as `language`, place and the names of what is around.
fn refused() -> BTreeSet<(&'static str, &'static str, &'static str)> {
    let text = include_str!("type_places_refused.txt");
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    let mut all = BTreeSet::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let mut parts = line.split('\t');
        let (language, place) = (parts.next().unwrap(), parts.next().unwrap());
        for around in parts.next().unwrap().split("; ") {
            all.insert((language, place, around));
        }
    }
    all
}

fn case(language: &Language, place: &Place, around: &Around) -> Case {
    let mut around = *around;
    // A place that writes the value down gets the first one alone.
    if place.1.contains("$V") {
        around.values = &around.values[..1];
        if around.runs == "AB" {
            around.runs = "A";
        }
    }
    let around = &around;
    let body = filled(language, place.1, around);
    let mut files = match language.extension {
        "py" => python(around, &body),
        "ts" => typescript(around, &body),
        _ => rust(around, &body),
    };
    if !around.own.is_empty() {
        // The name that the file declares is the one that it is named after.
        let name = around.of.split(['<', '[']).next().unwrap();
        let path = match language.extension {
            "rs" => "src/w.rs",
            "ts" => "w.ts",
            _ => "w.py",
        };
        files.push((path.into(), around.own.replace("NAME", name)));
    }
    Case {
        language: language.name,
        place: place.0,
        around: *around,
        files,
    }
}

/// Every place with everything around, the refused forms too.
fn every_case() -> Vec<Case> {
    let mut all = vec![];
    for language in LANGUAGES {
        for place in language.places {
            all.extend(language.arounds.iter().map(|a| case(language, place, a)));
        }
    }
    all
}

/// The places where a written type is read today. Only there can it be read wrongly.
const READ: [&str; 9] = [
    "parameter",
    "variable",
    "arrow parameter",
    "callback parameter",
    "closure parameter",
    "base class",
    "bound",
    "bound of a type parameter",
    "super",
];

/// Each thing around at a parameter and at one other place where a type is read, and each place
/// with a plain type and two other things around.
fn sample() -> Vec<Case> {
    let refused = refused();
    let mut all = vec![];
    for language in LANGUAGES {
        let (places, arounds) = (language.places, language.arounds);
        let is_allowed =
            |p: usize, a: usize| !refused.contains(&(language.name, places[p].0, arounds[a].name));
        let read: Vec<_> = (0..places.len())
            .filter(|p| READ.contains(&places[*p].0))
            .collect();
        // The parameter is the first place.
        let others = &read[1..];
        let mut taken: BTreeSet<_> = (0..arounds.len())
            .flat_map(|a| [(read[0], a), (others[a % others.len()], a)])
            .collect();
        for (p, _) in places.iter().enumerate() {
            let around = (0..arounds.len()).map(|n| (p * 5 + n) % arounds.len());
            let around = around.filter(|a| *a > 0 && is_allowed(p, *a));
            taken.extend(around.take(2).chain([0]).map(|a| (p, a)));
        }
        let is_known = |p: usize, a: usize| {
            let case = case(language, &places[p], &arounds[a]);
            KNOWN.iter().any(|known| known.starts_with(&label(&case)))
        };
        let every = (0..places.len()).flat_map(|p| (0..arounds.len()).map(move |a| (p, a)));
        let known: Vec<_> = every.filter(|(p, a)| is_known(*p, *a)).collect();
        taken.extend(known);
        taken.retain(|(p, a)| is_allowed(*p, *a));
        let built = taken.into_iter();
        all.extend(built.map(|(p, a)| case(language, &places[p], &arounds[a])));
    }
    all
}

#[derive(Default)]
struct Said {
    /// By language.
    listed: BTreeMap<&'static str, usize>,
    open: usize,
    complete: usize,
    /// How many answers give each reason for being partial, by language.
    reasons: BTreeMap<String, usize>,
    wrong: Vec<String>,
}

/// What is wrong today and known: `super()` below a base that is written as `Annotated[A, …]` is
/// taken as outside (ZEXP-167). The selection and the whole table ask both, and fail when one
/// of them is right.
const KNOWN: [&str; 2] = [
    "py super: Annotated: A.load: complete without",
    "py super: Annotated with B: A.load: complete without",
];

fn label(case: &Case) -> String {
    format!("{} {}: {}:", case.language, case.place, case.around.name)
}

/// What the engine says about each `load` of the case.
fn ask(case: &Case) -> Said {
    let files = case.files.iter();
    let files: Vec<_> = files.map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let project = resolved("type-places", &files);
    let is_main = |path: &str| path.ends_with("main.py") || path.ends_with("main.ts");
    let is_main = |path: &str| is_main(path) || path.ends_with("main.rs");
    let (main, text) = files.iter().find(|(path, _)| is_main(path)).unwrap();
    let lines = text.lines().enumerate();
    let calls: Vec<_> = lines
        .filter(|(_, line)| line.contains(".load(") || line.contains(".load!("))
        .map(|(n, _)| n as u32 + 1)
        .collect();
    let [call] = calls[..] else {
        panic!("one call of load: {text}")
    };
    let mut said = Said::default();
    let name = label(case);
    for (class, file) in [("A", "a"), ("B", "b"), ("W", "w")] {
        let ends = [".py", ".ts"].map(|e| format!("{file}{e}"));
        let ends = [&ends[0], &ends[1], &format!("src/{file}.rs")];
        let Some((path, source)) = files
            .iter()
            .find(|(path, _)| ends.iter().any(|e| path == e))
        else {
            continue;
        };
        if !source.contains("load(") {
            continue;
        }
        let result = project.ask(in_file("load", path));
        let found = subjects(&result);
        assert_eq!(found.len(), 1, "{name} {class}.load is {found:?}");
        let codes = codes(&result);
        for code in &codes {
            *said
                .reasons
                .entry(format!("{} {code}", case.language))
                .or_default() += 1;
        }
        assert!(
            !codes.iter().any(|code| code == "parse_errors"),
            "{name} {codes:?}\n{text}"
        );
        let Some(Answer::References { sites, .. }) = &result.answer else {
            panic!("{name} not references")
        };
        let here = sites
            .iter()
            .find(|site| site.citation.path == **main && site.at.line == call);
        let is_complete = result.status == Status::Complete;
        said.complete += usize::from(is_complete);
        let wrong = if case.around.runs.contains(class) {
            *said.listed.entry(case.language).or_default() += usize::from(here.is_some());
            said.open += usize::from(here.is_none() && !is_complete);
            (here.is_none() && is_complete).then_some("complete without the call")
        } else {
            here.map(|_| "a link to a method that does not run")
        };
        if let Some(wrong) = wrong {
            said.wrong.push(format!("{name} {class}.load: {wrong}"));
        }
    }
    said
}

fn check(cases: Vec<Case>) {
    let mut all = Said::default();
    let number = cases.len();
    for said in on_threads(cases.iter().collect(), ask) {
        for (language, count) in said.listed {
            *all.listed.entry(language).or_default() += count;
        }
        all.open += said.open;
        all.complete += said.complete;
        for (reason, count) in said.reasons {
            *all.reasons.entry(reason).or_default() += count;
        }
        all.wrong.extend(said.wrong);
    }
    all.wrong.sort();
    let is_known = |wrong: &String| KNOWN.iter().any(|known| wrong.starts_with(known));
    let (known, wrong): (Vec<_>, Vec<_>) = all.wrong.drain(..).partition(is_known);
    all.wrong = wrong;
    // Each is there for as long as it is wrong, so that a repair takes it off the list.
    let asked = |known: &&&str| cases.iter().any(|c| known.starts_with(&label(c)));
    let expected = KNOWN.iter().filter(asked).count();
    assert_eq!(known.len(), expected, "{known:?}");
    eprintln!(
        "{number} cases. A method that runs: {:?} times with the call listed, {} times open. {} \
         answers are complete. {} wrong. Reasons: {:?}",
        all.listed,
        all.open,
        all.complete,
        all.wrong.len(),
        all.reasons
    );
    // A table in which everything is open would find nothing. Every Rust answer is partial,
    // since no macro is expanded.
    let listed = [PYTHON.name, TYPESCRIPT.name, RUST.name].map(|name| all.listed.get(name));
    assert!(
        listed.iter().all(|count| count.is_some_and(|c| *c > 0)) && all.complete > 0,
        "{listed:?} {}",
        all.complete
    );
    assert!(all.wrong.is_empty(), "{:#?}", all.wrong);
}

#[test]
fn exp_cov_002_a_type_at_any_place_hides_no_call() {
    let mut cases = sample();
    if is_whole() {
        let refused = refused();
        cases = every_case();
        cases.retain(|c| !refused.contains(&(c.language, c.place, c.around.name)));
    }
    check(cases);
}

#[test]
#[ignore = "has thousands of cases"]
fn exp_cov_002_no_type_at_any_place_hides_a_call() {
    let mut cases = every_case();
    if let Some(folder) = std::env::var_os("ZEXPLORE_DUMP") {
        return dump(&cases, folder.as_ref());
    }
    let refused = refused();
    cases.retain(|c| !refused.contains(&(c.language, c.place, c.around.name)));
    for language in LANGUAGES {
        let count = cases.iter().filter(|c| c.language == language.name).count();
        eprintln!("{}: {count} cases", language.name);
    }
    check(cases);
}

/// Writes each case into a folder of its own, and a list of them with what runs in each.
fn dump(cases: &[Case], folder: &Path) {
    let mut list = String::new();
    for (n, case) in cases.iter().enumerate() {
        let (language, place, name) = (case.language, case.place, case.around.name);
        for (path, text) in &case.files {
            let path = folder.join(format!("{n}")).join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        list += &format!("{n}\t{language}\t{place}\t{name}\t{}\n", case.around.runs);
    }
    fs::write(folder.join("cases.tsv"), list).unwrap();
}
