//! What a written type says about a receiver (EXP-COV-002, EXP-COV-003). `A.load` and
//! `B.loads` are similarly named. A call of `load` on a value that can be an `A` is listed or
//! leaves the answer open.

use super::records::resolved;
use super::*;

#[derive(Debug, PartialEq, Clone, Copy)]
enum Found {
    /// The call is a use of `A.load`.
    Listed,
    /// The source does not say, and the answer is partial.
    Open,
    /// The call is of something else, and the answer is complete without it.
    Else,
}

/// Either of the first two: the call must not be taken for something else.
const KEPT: Option<Found> = None;

const PYTHON: &str =
    "class A:\n    def load(self):\n        pass\n\nclass B:\n    def loads(self):\n        pass\n";
const TYPESCRIPT: &str = "export class A { load() {} }\nexport class B { loads() {} }\n";

fn found(extension: &str, module: &str, main: &str) -> Found {
    let (first, last) = (format!("a.{extension}"), format!("main.{extension}"));
    let project = resolved("typed", &[(&first, module), (&last, main)]);
    let result = project.ask(in_file("load", &first));
    let answer = serde_json::to_value(&result).unwrap();
    let mut sites = answer["answer"]["sites"].as_array().into_iter().flatten();
    if sites.any(|site| site["citation"]["path"] == last.as_str()) {
        Found::Listed
    } else if result.status == Status::Complete {
        Found::Else
    } else {
        Found::Open
    }
}

fn wrong_of(
    extension: &str,
    module: &str,
    head: &str,
    cases: &[(Option<Found>, &str)],
) -> Vec<String> {
    let mut wrong = vec![];
    for (expected, body) in cases {
        let got = found(extension, module, &format!("{head}{body}"));
        let is_right = match expected {
            Some(expected) => got == *expected,
            None => got != Found::Else,
        };
        if !is_right {
            wrong.push(format!("{body:?}: {got:?}, expected {expected:?}"));
        }
    }
    wrong
}

#[test]
fn exp_cov_002_a_python_annotation_says_no_more_than_the_type_does() {
    use Found::{Else, Listed, Open};
    let head = "import copy, typing as t\nfrom typing import Optional, Final, ClassVar, Annotated, Union, Type, Any, List, Callable, Self, cast\nfrom unittest.mock import Mock\nfrom a import A, B\n";
    let cases = [
        (Some(Listed), "def f(w: A):\n    w.load()\n"),
        (Some(Listed), "def f(w: \"A\"):\n    w.load()\n"),
        (Some(Open), "def f(w: Optional[A]):\n    w.load()\n"),
        (
            Some(Open),
            "def f(w: t.Optional[A] = None):\n    if w:\n        w.load()\n",
        ),
        (Some(Open), "def f(w: \"Optional[A]\"):\n    w.load()\n"),
        (Some(Open), "def f(w: Optional[\"A\"]):\n    w.load()\n"),
        (Some(Open), "def f(w: Final[A]):\n    w.load()\n"),
        (Some(Open), "def f(w: ClassVar[A]):\n    w.load()\n"),
        (Some(Open), "def f(w: Annotated[A, 1]):\n    w.load()\n"),
        (Some(Open), "def f(w: Union[A, None]):\n    w.load()\n"),
        (KEPT, "def f(w: Type[A]):\n    w.load()\n"),
        (Some(Listed), "def f(w: A | None):\n    w.load()\n"),
        (Some(Open), "def f(w: None | A):\n    w.load()\n"),
        (Some(Open), "def f(w: Optional[Final[A]]):\n    w.load()\n"),
        (
            KEPT,
            "def make() -> Optional[A]:\n    pass\ndef f():\n    make().load()\n",
        ),
        // One of several, or nothing that the source names.
        (Some(Open), "def f(w: Union[A, B]):\n    w.load()\n"),
        (Some(Open), "def f(w: Any):\n    w.load()\n"),
        (Some(Open), "def f(w: object):\n    w.load()\n"),
        (Some(Open), "def f(w: Optional[object]):\n    w.load()\n"),
        (Some(Open), "def f(w: Mock):\n    w.load()\n"),
        (
            Some(Open),
            "from lib import Lazy\ndef f(w: Lazy):\n    w.load()\n",
        ),
        (
            Some(Open),
            "from lib import Lazy\ndef f(w: Lazy[A]):\n    w.load()\n",
        ),
        (Some(Open), "def f(w: Exception):\n    w.load()\n"),
        (Some(Open), "def f(w: Self):\n    w.load()\n"),
        (Some(Open), "def f(w: Callable[..., A]):\n    w.load()\n"),
        (
            Some(Open),
            "def make() -> Any:\n    pass\ndef f():\n    make().load()\n",
        ),
        // What gives back what it was given.
        (Some(Open), "copy.copy(A()).load()\n"),
        (Some(Open), "copy.deepcopy(A()).load()\n"),
        (Some(Open), "cast(A, x).load()\n"),
        (Some(Open), "next(iter([A()])).load()\n"),
        (Some(Open), "max(A(), A()).load()\n"),
        // No object of the snapshot's classes is one of these.
        (Some(Else), "def f(w: str):\n    w.load()\n"),
        (Some(Open), "def f(w: int | None):\n    w.load()\n"),
        (Some(Open), "def f(w: Optional[bytes]):\n    w.load()\n"),
        (Some(Open), "def f(w: list[A]):\n    w.load()\n"),
        (Some(Else), "def f(w: List[A]):\n    w.load()\n"),
        (Some(Else), "def f(w: t.Dict[str, A]):\n    w.load()\n"),
        (Some(Open), "def f(w: Final[tuple]):\n    w.load()\n"),
    ];
    assert_eq!(wrong_of("py", PYTHON, head, &cases), Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_type_that_keeps_the_members_of_another_is_not_read_through() {
    use Found::{Else, Listed, Open};
    let head = "import { A, B } from \"./a\";\n";
    let typed = |ty: &str| format!("export function f(w: {ty}) {{ w.load(); }}\n");
    let written = [
        (Some(Listed), typed("A")),
        (Some(Open), typed("Readonly<A>")),
        (Some(Open), typed("Partial<A>")),
        (Some(Open), typed("Required<A>")),
        (Some(Open), typed("NonNullable<A>")),
        (Some(Open), typed("Pick<A, \"load\">")),
        (Some(Open), typed("Omit<A, \"other\">")),
        (Some(Open), typed("Awaited<Promise<A>>")),
        (Some(Open), typed("Readonly<Partial<A>>")),
        (Some(Open), typed("Readonly<A | B>")),
        (Some(Open), typed("Readonly<{ load(): void }>")),
        (Some(Open), typed("InstanceType<typeof A>")),
        (Some(Open), typed("Readonly<A[]>")),
        (Some(Else), typed("Promise<A>")),
        (Some(Else), typed("Map<string, A>")),
        (
            Some(Open),
            "const w = new Proxy(new A(), {});\nw.load();\n".to_owned(),
        ),
        (Some(Open), "new Proxy(new A(), {}).load();\n".to_owned()),
    ];
    let cases: Vec<(Option<Found>, &str)> = written.iter().map(|(f, body)| (*f, &**body)).collect();
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );
}

#[test]
fn exp_cov_002_a_python_type_from_outside_is_no_proof_wherever_it_stands() {
    let head = "from typing import Any, Optional, TypeVar, Awaitable, ContextManager, Mapping, cast\nfrom a import A, B\n";
    let kept = [
        "from lib import Thing\nThing().load()\n",
        "from lib import Thing\ndef f():\n    w = Thing()\n    w.load()\n",
        "from typing import Optional as Opt\ndef f(w: Opt[A]):\n    w.load()\n",
        "import typing_extensions as te\ndef f(w: te.Annotated[Optional[A], 1]):\n    w.load()\n",
        "W = Optional[A]\ndef f(w: W):\n    w.load()\n",
        "cast(Optional[A], x).load()\n",
        "w = cast(Optional[A], x)\nw.load()\n",
        "w = cast(Any, x)\nw.load()\n",
        "def f(xs: list[A]):\n    for w in xs:\n        w.load()\n",
        "from lib import Bag\ndef f(xs: Bag[A]):\n    xs[0].load()\n",
        "async def f(p: Awaitable[A]):\n    (await p).load()\n",
        "def f(cm: ContextManager[A]):\n    with cm as w:\n        w.load()\n",
        "from lib import Base\nclass C(Base[A]):\n    def g(self):\n        self.load()\n",
        "T = TypeVar('T', bound=A)\ndef f(w: T):\n    w.load()\n",
        "def f(w):\n    if isinstance(w, Mapping):\n        w.load()\n",
        "def g(e: str | bytes):\n    e.load()\n",
        "def f(w: A | B):\n    assert isinstance(w, Any)\n    w.load()\n",
        "from lib import make\nmake().load()\n",
        "import logging\nlogging.getLogger().load()\n",
        "class C:\n    w: Any\n    def g(self):\n        self.w.load()\n",
    ];
    let other = [
        "str(x).load()\n",
        "dict().load()\n",
        "def f(e):\n    ValueError(e).load()\n",
    ];
    let cases: Vec<(Option<Found>, &str)> = (kept.iter().map(|body| (KEPT, *body)))
        .chain(other.iter().map(|body| (Some(Found::Else), *body)))
        .collect();
    assert_eq!(wrong_of("py", PYTHON, head, &cases), Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_typescript_type_from_outside_is_no_proof_wherever_it_stands() {
    let head = "import { A, B } from \"./a\";\n";
    let typed = |ty: &str| format!("export function f(w: {ty}) {{ w.load(); }}\n");
    let kept = [
        typed("HTMLElement"),
        typed("Object"),
        typed("Function"),
        typed("EventTarget"),
        typed("Record<string, A>"),
        typed("Extract<A, A>"),
        typed("Exclude<A, B>"),
        format!(
            "import type {{ Mocked }} from \"vitest\";\n{}",
            typed("Mocked<A>")
        ),
        format!(
            "import type {{ DeepReadonly }} from \"vue\";\n{}",
            typed("DeepReadonly<A>")
        ),
        format!("import type {{ Base }} from \"lib\";\n{}", typed("Base")),
        "export function f(x: any) { (x as Readonly<A>).load(); }\n".to_owned(),
        "export function f(x: any) { (x as HTMLElement).load(); }\n".to_owned(),
        "export function f(x: any) { const w = x as HTMLElement; w.load(); }\n".to_owned(),
        "export function f(x: any) { (<HTMLElement>x).load(); }\n".to_owned(),
        format!("type H = HTMLElement;\n{}", typed("H")),
        format!("type M = Readonly<A>;\n{}", typed("M")),
        "declare function make(): Readonly<A>;\nmake().load();\n".to_owned(),
        "declare function make(): HTMLElement;\nmake().load();\n".to_owned(),
        "export class C { w!: HTMLElement; g() { this.w.load(); } }\n".to_owned(),
        "export function f<T extends Readonly<A>>(w: T) { w.load(); }\n".to_owned(),
        "export function f<T extends HTMLElement>(w: T) { w.load(); }\n".to_owned(),
        "export function f(xs: A[]) { for (const w of xs) w.load(); }\n".to_owned(),
        "export function f(xs: A[]) { xs[0].load(); }\n".to_owned(),
        "export async function f(p: Promise<A>) { (await p).load(); }\n".to_owned(),
        "export function f(w: unknown) { if (w instanceof Error) w.load(); }\n".to_owned(),
        "import { Base } from \"lib\";\nclass C extends Base<A> { g() { this.load(); } }\n"
            .to_owned(),
    ];
    let other = [
        "export function f() { const w = new Map(); w.load(); }\n".to_owned(),
        "new Error().load();\n".to_owned(),
        typed("Map<string, A>"),
        typed("Array<A>"),
        typed("Set<A>"),
        typed("Date"),
    ];
    let cases: Vec<(Option<Found>, &str)> = (kept.iter().map(|body| (KEPT, &**body)))
        .chain(other.iter().map(|body| (Some(Found::Else), &**body)))
        .collect();
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );
}

#[test]
fn exp_cov_002_a_builtin_type_is_no_proof_where_a_class_derives_from_it() {
    let module = "class M(dict):\n    pass\n\nclass A(M):\n    def load(self):\n        pass\n\nclass B(str):\n    def loads(self):\n        pass\n";
    let cases = [
        (KEPT, "def f(w: dict):\n    w.load()\n"),
        (KEPT, "def f(w: dict[str, int]):\n    w.load()\n"),
        (Some(Found::Else), "def f(w: str):\n    w.load()\n"),
        (Some(Found::Else), "def f(w: list):\n    w.load()\n"),
        (Some(Found::Else), "def f(w: bool):\n    w.load()\n"),
    ];
    assert_eq!(
        wrong_of("py", module, "from a import A\n", &cases),
        Vec::<String>::new()
    );

    let module = "export class M extends Map<string, number> {}\nexport class A extends M { load() {} }\nexport class B extends Set<number> { loads() {} }\n";
    let cases = [
        (
            KEPT,
            "export function f(w: Map<string, number>) { w.load(); }\n",
        ),
        (
            Some(Found::Else),
            "export function f(w: Set<number>) { w.load(); }\n",
        ),
        (
            Some(Found::Else),
            "export function f(w: Date) { w.load(); }\n",
        ),
    ];
    assert_eq!(
        wrong_of("ts", module, "import { A } from \"./a\";\n", &cases),
        Vec::<String>::new()
    );
}

#[test]
fn exp_cov_002_a_rust_pointer_stays_open() {
    let module = "pub struct A;\nimpl A { pub fn load(&self) {} }\npub struct B;\nimpl B { pub fn loads(&self) {} }\n";
    let written = [
        "Box<A>",
        "std::rc::Rc<A>",
        "std::sync::Arc<A>",
        "&Box<A>",
        "std::pin::Pin<Box<A>>",
        "std::cell::Ref<A>",
        "std::sync::MutexGuard<A>",
        "std::borrow::Cow<A>",
    ];
    for ty in written {
        let main = format!("pub mod a;\nuse a::A;\npub fn f(w: {ty}) {{ w.load(); }}\n");
        let files = [("src/a.rs", module), ("src/lib.rs", main.as_str())];
        assert_eq!(not_left_open(&files, "load"), None, "{ty}");
    }

    // A type from outside that no list names may lend the methods of what it is given.
    let written = |head: &str, ty: &str| {
        let main = format!("pub mod a;\nuse a::A;\n{head}pub fn f(w: {ty}) {{ w.load(); }}\n");
        // The manifest names the dependencies, so their types are from outside.
        let manifest = "[package]\nname = \"p\"\n[dependencies]\next = \"1\"\ntokio = \"1\"\n";
        let files = [
            ("src/a.rs", module),
            ("src/lib.rs", main.as_str()),
            ("Cargo.toml", manifest),
        ];
        not_left_open(&files, "load")
    };
    for (head, ty) in [
        ("use ext::Guard;\n", "Guard<A>"),
        ("use ext::Guard;\n", "Guard<crate::a::A>"),
        ("use ext::Guard;\n", "Guard<Vec<A>>"),
        ("use ext::Guard;\n", "&'static Guard<'_, u8, A>"),
        ("use ext::Guard;\n", "Guard<dyn Fn(u8) -> A>"),
        ("use ext::Guard;\nuse a::A as Same;\n", "Guard<Same>"),
        ("use tokio::sync::OwnedMutexGuard;\n", "OwnedMutexGuard<A>"),
    ] {
        assert_eq!(written(head, ty), None, "{ty}");
    }
    // Given none of the project's types, it has none of their methods.
    for ty in ["Guard<u8>", "Guard<'static, String>", "Vec<Option<u8>>"] {
        let got = written("use ext::Guard;\n", ty);
        assert_eq!(got.as_deref(), Some("taken for something else"), "{ty}");
    }

    // Nor is a pointer's own method taken for one of `A`.
    let module = "pub struct A;\nimpl A { pub fn borrow(&self) {} }\n";
    let main = "pub mod a;\nuse a::A;\npub fn f(w: std::sync::Arc<A>) { w.borrow(); }\n";
    let project = resolved("typed-rust", &[("src/a.rs", module), ("src/lib.rs", main)]);
    let result = project.ask(in_file("borrow", "src/a.rs"));
    let answer = serde_json::to_value(&result).unwrap();
    assert_eq!(answer["answer"]["sites"], serde_json::json!([]), "{answer}");
}

#[test]
fn exp_cov_002_a_mixin_and_a_generic_type_from_outside_stay_open() {
    let module = "from lib import Base\n\nclass Mixin(Base):\n    def run(self):\n        super().load()\n\nclass Alone(Base):\n    def run(self):\n        super().save()\n\nclass Last:\n    def load(self):\n        pass\n\nclass Both(Mixin, Last):\n    pass\n\nclass B:\n    def save(self):\n        pass\n";
    let project = resolved("mixin", &[("a.py", module)]);
    // Python runs `Last.load` from `Mixin.run` in an object of `Both`.
    let load = project.ask(in_file("load", "a.py"));
    assert_ne!(load.status, Status::Complete);
    // Nothing is below `Alone`, so its `super().save()` is the base's from outside.
    let save = project.ask(in_file("save", "a.py"));
    assert_eq!(save.status, Status::Complete);

    let head = "import { A } from \"./a\";\nimport type { Mocked, Options } from \"lib\";\n";
    let cases = [
        (KEPT, "export const w: Mocked<A> = { load: () => 1 };\n"),
        (
            KEPT,
            "export const w: Mocked<Readonly<A>> = { load: () => 1 };\n",
        ),
        (
            Some(Found::Else),
            "export const w: Options = { load: () => 1 };\n",
        ),
        (
            Some(Found::Else),
            "export const w: Options<string> = { load: () => 1 };\n",
        ),
    ];
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );
}

#[test]
fn exp_cov_002_a_generic_of_the_language_and_a_union_stay_as_open_as_they_were() {
    let head = "from a import A, B\n";
    let cases = [
        (
            Some(Found::Open),
            "def f(w: dict[int, int]):\n    w.load()\n",
        ),
        (
            Some(Found::Open),
            "def f(w: list[int] | None):\n    w.load()\n",
        ),
    ];
    assert_eq!(wrong_of("py", PYTHON, head, &cases), Vec::<String>::new());
}

#[test]
fn exp_cov_002_an_error_is_outside_unless_a_class_is_one() {
    let head = "import { A } from \"./a\";\n";
    let typed = |ty: &str| format!("export function f(w: {ty}) {{ w.load(); }}\n");
    let written: Vec<String> = ["Error", "RangeError", "String"].map(typed).to_vec();
    let cases: Vec<(Option<Found>, &str)> = (written.iter())
        .map(|body| (Some(Found::Else), &**body))
        .collect();
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );

    // `Object.assign(String.prototype, ..)` gives each string a member, as `main` allows for.
    let written: Vec<String> = ["string", "number", "boolean", "bigint", "symbol"]
        .map(typed)
        .to_vec();
    let cases: Vec<(Option<Found>, &str)> = written.iter().map(|body| (KEPT, &**body)).collect();
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );

    let module = "export class A extends TypeError { load() {} }\n";
    let written = [typed("Error"), typed("TypeError")];
    let cases: Vec<(Option<Found>, &str)> = written.iter().map(|body| (KEPT, &**body)).collect();
    assert_eq!(wrong_of("ts", module, head, &cases), Vec::<String>::new());

    // The source does not say what a class of a library derives from.
    let module =
        "import { HttpError } from \"lib\";\nexport class A extends HttpError { load() {} }\n";
    let written = [typed("Error")];
    let cases: Vec<(Option<Found>, &str)> = written.iter().map(|body| (KEPT, &**body)).collect();
    assert_eq!(wrong_of("ts", module, head, &cases), Vec::<String>::new());

    // A script can give every `String` a member.
    let module = "export class A {}\ndeclare global { interface String { load(): void } }\n";
    let written = [typed("String")];
    let cases: Vec<(Option<Found>, &str)> = written.iter().map(|body| (KEPT, &**body)).collect();
    assert_eq!(wrong_of("ts", module, head, &cases), Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_class_on_a_base_that_is_not_read_may_be_below_any_type() {
    let kept = [
        "D = dict\nclass A(D):\n    def load(self):\n        pass\n",
        "from lib import Settings\nclass A(Settings):\n    def load(self):\n        pass\n",
        "def make():\n    pass\nclass A(make()):\n    def load(self):\n        pass\n",
    ];
    let other = [
        "class A(Exception):\n    def load(self):\n        pass\n",
        "from abc import ABC\nclass A(ABC):\n    def load(self):\n        pass\n",
        "class A(object):\n    def load(self):\n        pass\n",
        "from typing import Generic, TypeVar\nT = TypeVar('T')\nclass A(Generic[T]):\n    def load(self):\n        pass\n",
    ];
    for (expected, modules) in [(KEPT, &kept[..]), (Some(Found::Else), &other[..])] {
        for module in modules {
            let cases = [(expected, "def f(d: dict):\n    d.load()\n")];
            assert_eq!(
                wrong_of("py", module, "from a import A\n", &cases),
                Vec::<String>::new(),
                "{module}"
            );
        }
    }
}

#[test]
fn exp_cov_002_a_typescript_base_that_is_not_read_may_be_below_any_type() {
    let head = "import { A } from \"./a\";\n";
    let cases = |expected| [(expected, "export function f(w: Date) { w.load(); }\n")];
    let kept = [
        "declare function mix(): any;\nexport class A extends mix() { load() {} }\n",
        "import { Base } from \"lib\";\nexport class A extends Base<number> { load() {} }\n",
    ];
    for module in kept {
        assert_eq!(
            wrong_of("ts", module, head, &cases(KEPT)),
            Vec::<String>::new()
        );
    }
    // The type arguments of a base that is read add no base.
    let module = "export class M extends Set<number> {}\nexport class A extends M { load() {} }\n";
    let other = cases(Some(Found::Else));
    assert_eq!(wrong_of("ts", module, head, &other), Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_type_of_the_project_named_like_a_wrapper_is_that_type() {
    use Found::{Listed, Open};
    let head = "import { A } from \"./a\";\n";
    let typed = |declared: &str, ty: &str| {
        format!("{declared}\nexport function f(w: {ty}) {{ w.load(); }}\n")
    };
    // The call is one of the project's own `load`, and not of `A.load`.
    let own = [
        ("Readonly", "class", "Readonly<A>"),
        ("Partial", "class", "Partial<A>"),
        ("Partial", "interface", "Partial<A>"),
        ("Required", "class", "Required<A>"),
        ("NonNullable", "class", "NonNullable<A>"),
        ("Pick", "class", "Pick<A>"),
        ("Omit", "class", "Omit<A>"),
        ("Awaited", "class", "Awaited<A>"),
    ];
    for (name, kind, ty) in own {
        let member = if kind == "class" {
            "load() {}"
        } else {
            "load(): void"
        };
        let declared = format!("export {kind} {name}<T> {{ v?: T; {member} }}");
        let main = format!("{head}{}", typed(&declared, ty));
        let got = found("ts", TYPESCRIPT, &main);
        assert_ne!(got, Listed, "{kind} {ty}");
        let project = resolved("typed", &[("a.ts", TYPESCRIPT), ("main.ts", &main)]);
        let result = project.ask(in_file("load", "main.ts"));
        let answer = serde_json::to_value(&result).unwrap();
        let sites = answer["answer"]["sites"].as_array().unwrap();
        assert_eq!(sites.len(), 1, "{kind} {ty}: {answer}");
    }
    let cases = [
        (
            Open,
            typed("import type { Partial } from \"ext\";", "Partial<A>"),
        ),
        (
            Open,
            typed(
                "import type { Promise } from \"ext\";",
                "Awaited<Promise<A>>",
            ),
        ),
        (Open, typed("", "Awaited<Promise<Promise<A>>>")),
        (Open, typed("", "Partial<Readonly<A>>")),
        // `Lazy.load` runs.
        (
            Open,
            typed(
                "export class Lazy<T> { v?: T; load() {} }",
                "Awaited<Lazy<A>>",
            ),
        ),
    ];
    let cases: Vec<(Option<Found>, &str)> = (cases.iter())
        .map(|(expected, body)| (Some(*expected), &**body))
        .collect();
    assert_eq!(
        wrong_of("ts", TYPESCRIPT, head, &cases),
        Vec::<String>::new()
    );

    let head = "from typing import Union\nfrom a import A\n";
    let cases = [
        (
            Some(Open),
            "Optional = make()\ndef f(w: Optional[A]):\n    w.load()\n",
        ),
        (Some(Open), "list = make()\ndef f(w: list):\n    w.load()\n"),
        // One part is of the project.
        (KEPT, "def f(w: Union[A, str]):\n    w.load()\n"),
    ];
    assert_eq!(wrong_of("py", PYTHON, head, &cases), Vec::<String>::new());
}

#[test]
fn exp_cov_002_a_class_below_a_type_fits_the_types_that_stand_above_it() {
    let load = "    def load(self):\n        pass\n";
    // The class of `a.py`, and the types that a value of it can be given as.
    let python = [
        (format!("class A(int):\n{load}"), &["float", "complex"][..]),
        (format!("class A(float):\n{load}"), &["complex"]),
        (format!("class A(bytearray):\n{load}"), &["bytes"]),
        (
            format!("class A(dict):\n{load}"),
            &["Dict[str, int]", "dict"],
        ),
        (
            format!("from collections import OrderedDict\nclass A(OrderedDict):\n{load}"),
            &["dict"],
        ),
        // `str` is above `J`, and `load` is above it too.
        (
            format!("class A:\n{load}class J(A, str):\n    pass\n"),
            &["str"],
        ),
    ];
    let head = "from typing import Dict\nfrom a import A\n";
    for (module, types) in &python {
        for ty in *types {
            let body = format!("def f(w: {ty}):\n    w.load()\n");
            assert_eq!(
                wrong_of("py", module, head, &[(KEPT, &body)]),
                Vec::<String>::new(),
                "{module}"
            );
        }
    }
    let typescript = [
        (
            "export class A extends Map { load() {} }\n",
            "ReadonlyMap<string, A>",
        ),
        (
            "export class A extends Set { load() {} }\n",
            "ReadonlySet<A>",
        ),
        (
            "export class A extends Array { load() {} }\n",
            "ReadonlyArray<A>",
        ),
    ];
    let head = "import { A } from \"./a\";\n";
    for (module, ty) in typescript {
        let body = format!("export function f(w: {ty}) {{ w.load(); }}\n");
        assert_eq!(
            wrong_of("ts", module, head, &[(KEPT, &body)]),
            Vec::<String>::new(),
            "{module}"
        );
    }
}

#[test]
fn exp_cov_002_a_method_that_a_trait_gives_a_type_of_the_language_is_not_outside() {
    let module = "pub struct A;\nimpl A {\n    pub fn load(&self) {}\n}\n";
    let main = "mod a;\ntrait T {\n    fn load(&self);\n}\nimpl T for Vec<u8> {\n    fn load(&self) {}\n}\nfn f(x: Vec<u8>) {\n    x.load();\n}\n";
    let project = resolved("typed", &[("a.rs", module), ("main.rs", main)]);
    let (places, _) = unresolved(&project.ask(in_file("load", "a.rs")));
    assert_eq!(places, ["main.rs:9:7"]);
}

/// What a call of `subject` in a file after the first is taken for, if not left open: a use of the
/// first file's one, or of something else. A Rust answer is never complete, so only the list of
/// open sites tells the second from an open call.
fn not_left_open(files: &[(&str, &str)], subject: &str) -> Option<String> {
    let project = resolved("typed-open", files);
    let result = project.ask(in_file(subject, files[0].0));
    let answer = serde_json::to_value(&result).unwrap();
    let elsewhere = |site: &serde_json::Value| site["citation"]["path"] != files[0].0;
    let mut sites = answer["answer"]["sites"].as_array().into_iter().flatten();
    if sites.any(elsewhere) {
        return Some("listed".to_owned());
    }
    let reasons = answer["completeness"]["reasons"].as_array();
    let mut open = (reasons.into_iter().flatten())
        .filter(|reason| reason["code"] == "unresolved_sites")
        .flat_map(|reason| reason["sites"].as_array().into_iter().flatten());
    (!open.any(elsewhere)).then(|| "taken for something else".to_owned())
}

/// The examples of the review of PR 127: what only looks like a wrapper of the language.
#[test]
fn exp_cov_002_what_looks_like_a_wrapper_gives_no_link_and_no_complete_answer() {
    let mut wrong = vec![];
    let mut check = |files: &[(&str, &str)], subject: &str| {
        if let Some(got) = not_left_open(files, subject) {
            wrong.push(format!(
                "{got}: {subject} with {:?}",
                files[files.len() - 1].1
            ));
        }
    };

    for head in [
        "from ext import Optional\ndef f(w: Optional[A]):\n",
        "import ext\ndef f(w: ext.Optional[A]):\n",
        "from typing import List as Optional\ndef f(w: Optional[A]):\n",
    ] {
        let main = format!("from a import A\n{head}    w.load()\n");
        check(&[("a.py", PYTHON), ("main.py", &main)], "load");
    }

    // A global type of the project that a module declares.
    let globals = "export {};\ndeclare global { class Partial<T> { v?: T; load() {} } }\n";
    let main = "import { A } from \"./a\";\nexport function f(w: Partial<A>) { w.load(); }\n";
    let files = [
        ("a.ts", TYPESCRIPT),
        ("globals.ts", globals),
        ("main.ts", main),
    ];
    check(&files, "load");
    let files = [
        ("globals.ts", globals),
        ("a.ts", TYPESCRIPT),
        ("main.ts", main),
    ];
    let project = resolved("typed-open", &files);
    let result = project.ask(in_file("load", "globals.ts"));
    let answer = serde_json::to_value(&result).unwrap();
    let is_empty = answer["answer"]["sites"] == serde_json::json!([]);
    // Its one call must not be given to `A` with nothing left open.
    let lost = is_empty && result.status == Status::Complete;

    // A generic type of a dependency may take its keys from its argument.
    for head in [
        "import type { Mocked } from \"lib\";\nexport const w: Readonly<Mocked<A>>",
        "import type { Partial } from \"ext\";\nexport const w: Partial<A>",
    ] {
        let main = format!("import {{ A }} from \"./a\";\n{head} = {{ load: () => 1 }};\n");
        check(&[("a.ts", TYPESCRIPT), ("main.ts", &main)], "load");
    }

    let module = "pub struct A;\nimpl A {\n    pub fn load(&self) {}\n    pub fn is_borrowed(&self) {}\n    \
                  pub fn as_deref(&self) {}\n}\npub struct B;\nimpl B { pub fn loads(&self) {} }\n";
    for (head, ty, method) in [
        ("use ext::Ref;\n", "Ref<A>", "load"),
        ("", "Ref<A>", "load"),
        ("use a::B;\n", "Box<B, A>", "load"),
        ("", "std::borrow::Cow<'_, A>", "is_borrowed"),
        ("", "std::pin::Pin<Box<A>>", "as_deref"),
    ] {
        let main = format!("pub mod a;\nuse a::A;\n{head}pub fn f(w: {ty}) {{ w.{method}(); }}\n");
        check(&[("src/a.rs", module), ("src/lib.rs", &main)], method);
    }
    let main = "pub mod a;\nuse a::A;\npub fn f() { let w = Box::new(A); w.load(); }\n";
    check(&[("src/a.rs", module), ("src/lib.rs", main)], "load");
    wrong.extend(lost.then(|| "complete and empty: the global `Partial.load`".to_owned()));
    assert_eq!(wrong, Vec::<String>::new());
}

/// The keys of an object literal show only where it is the one use in the project.
#[test]
fn exp_cov_002_the_keys_of_a_literal_typed_as_a_wrapper_stay_open() {
    let mut wrong = vec![];
    for head in [
        "export const w: Partial<A>",
        "import type { X } from \"ext\";\nexport const w: Partial<X<A>>",
        "import type * as ext from \"ext\";\nexport const w: Partial<ext.X<A>>",
        "declare global { class Partial<T> { v?: T } }\nexport const w: Partial<A>",
        "export const w: Readonly<A>",
        "export const w: NonNullable<Readonly<A>>",
    ] {
        let main = format!("import {{ A }} from \"./a\";\n{head} = {{ load: () => 1 }};\n");
        if let Some(got) = not_left_open(&[("a.ts", TYPESCRIPT), ("main.ts", &main)], "load") {
            wrong.push(format!("{got}: {head}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A path that cannot be followed may lead to `A`, whatever it ends in: a macro or `include!` may
/// put it there.
#[test]
fn exp_cov_002_a_rust_path_that_cannot_be_followed_is_judged_as_a_whole() {
    let module = "pub struct A;\nimpl A { pub fn load(&self) {} }\n";
    let manifest = "[package]\nname = \"p\"\n[dependencies]\n";
    let asked = |body: &str| {
        let main = format!("pub mod a;\n{body}\n");
        let files = [
            ("src/a.rs", module),
            ("src/lib.rs", main.as_str()),
            ("Cargo.toml", manifest),
        ];
        not_left_open(&files, "load")
    };
    let mut wrong = vec![];
    for made in [
        "macro_rules! mk { () => { pub mod own { pub use crate::a::A as NAME; } } }\nmk!();",
        "mod own { include!(\"gen.in\"); }",
        "",
    ] {
        for name in ["String", "Vec", "Option", "u8"] {
            for used in [
                "pub fn f(w: own::NAME) { w.load(); }",
                "pub fn f(w: &crate::own::NAME) { w.load(); }",
                "pub fn f(w: own::NAME<u8>) { w.load(); }",
                "pub fn f() { let w = own::NAME::new(); w.load(); }",
                "pub fn f(w: ext::NAME) { w.load(); }",
            ] {
                let body = format!("{made}\n{used}").replace("NAME", name);
                wrong.extend(asked(&body).map(|got| format!("{got}: {body:?}")));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());

    // The standard library by its own path, and a name of the prelude, are still outside.
    for ty in [
        "String",
        "Vec<u8>",
        "std::string::String",
        "::std::vec::Vec<u8>",
        "core::option::Option<u8>",
        "std::collections::HashMap<u8, u8>",
    ] {
        let got = asked(&format!("pub fn f(w: {ty}) {{ w.load(); }}"));
        assert_eq!(got.as_deref(), Some("taken for something else"), "{ty}");
    }
}

/// A macro or a glob may bring in a `Vec` of its own, so a turbofish is judged as on a path.
#[test]
fn exp_cov_002_a_rust_turbofish_does_not_say_which_type_it_is() {
    let module = "pub struct A;\nimpl A { pub fn load(&self) {} }\n";
    let mut wrong = vec![];
    for head in [
        "macro_rules! mk { ($n:ident) => { pub use crate::a::A as $n; } }\nmk!(Vec);",
        "mod own { include!(\"gen.in\"); }\nuse own::*;",
        "",
    ] {
        for used in ["Vec::<u8>::new()", "Vec::<u8>::default()"] {
            let main = format!("pub mod a;\n{head}\nfn f() {{ let w = {used}; w.load(); }}\n");
            let files = [("src/a.rs", module), ("src/lib.rs", main.as_str())];
            wrong.extend(not_left_open(&files, "load").map(|got| format!("{got}: {main:?}")));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A file may give a name of Python's own to a class of its own at run time.
#[test]
fn exp_cov_002_a_python_name_that_may_be_rebound_is_not_pythons_own() {
    let module = "class A:\n    def load(self):\n        pass\n";
    let used = [
        "def f(x: str):\n    x.load()",
        "def f(x: str | None):\n    x.load()",
        "def f(x: 'str'):\n    x.load()",
        "def f(x: list[int]):\n    x.load()",
        "def f():\n    KeyError().load()",
        "def f():\n    list.load()",
    ];
    let asked = |head: &str, used: &str, others: &[(&str, &str)]| {
        let main = format!("from a import A\n{head}\n{used}\n");
        let mut files = vec![("a.py", module), ("main.py", main.as_str())];
        files.extend_from_slice(others);
        not_left_open(&files, "load").map(|got| format!("{got}: {head:?} {used:?}"))
    };
    let binds = "from a import A\nglobals()['str'] = A\nglobals()['list'] = A\n";
    let mut wrong = vec![];
    for used in used {
        for head in [
            "globals()['str'] = A\nglobals()['list'] = A",
            "vars()['str'] = A",
            "locals()['str'] = A",
            "exec('str = list = A')",
            "g = globals\ng()['str'] = A",
            "from builtins import globals as g\ng()['str'] = A",
            "import sys\nsetattr(sys.modules[__name__], name(), A)",
            "import sys\nsys.modules[__name__].__dict__.update(made())",
            "__builtins__['str'] = A",
            "import builtins as b\nb.str = b.list = b.KeyError = A",
        ] {
            wrong.extend(asked(head, used, &[]));
        }
        wrong.extend(asked("from own import *", used, &[("own.py", binds)]));
        let further = [("own.py", "from more import *\n"), ("more.py", binds)];
        wrong.extend(asked("from own import *", used, &further));
        // What one file sets on `builtins` is seen in every other.
        let set = "import builtins\nfrom a import A\nbuiltins.str = builtins.list = builtins.KeyError = A\n";
        wrong.extend(asked("", used, &[("own.py", set)]));
    }
    assert_eq!(wrong, Vec::<String>::new());

    // Where nothing does, the names are Python's own.
    // Writing a member of an object, or calling one of these names on it, binds no name.
    let plain = [(
        "own.py",
        "from a import A\ndef g(o):\n    setattr(o, 'other', A)\n    o.exec()\n    o.vars()\n    o.globals()\n",
    )];
    let mut opened = vec![];
    for used in [used[0], used[4], used[5]] {
        for head in ["", "from own import *"] {
            let got = asked(head, used, &plain).unwrap_or_default();
            if !got.starts_with("taken for something else") {
                opened.push(format!("{head:?} {used:?}"));
            }
        }
    }
    assert_eq!(opened, Vec::<String>::new());
}

/// A written type is outside only where it would be as a whole: these name nothing outside by
/// themselves, so they are as open as before, and no write that goes unseen can matter.
#[test]
fn exp_cov_002_a_type_that_is_not_one_name_is_as_open_as_it_was() {
    let module = "class A:\n    def load(self):\n        pass\n";
    let binds = "import main\nfrom a import A\ndef put(n):\n    setattr(main, n, A)\n";
    let mut wrong = vec![];
    for ty in [
        "str | None",
        "None | str",
        "str | bytes",
        "'str'",
        "\"int\"",
        "list[int]",
        "dict[int, bytes]",
        "str[int]",
        "list[int] | None",
    ] {
        let main = format!("from a import A\ndef f(x: {ty}):\n    x.load()\n");
        for other in ["", binds] {
            let files = [
                ("a.py", module),
                ("main.py", main.as_str()),
                ("own.py", other),
            ];
            wrong.extend(not_left_open(&files, "load").map(|got| format!("{got}: {ty}")));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The two places of the review of 5e117a1: a destructured name of a global type, and a module
/// loader under the name of a type or a builtin of Python's.
#[test]
fn exp_cov_002_a_destructured_global_type_and_a_renamed_loader_stay_open() {
    let mut wrong = vec![];
    let custom = "export class CustomError {\n    get message() { return \"boom\"; }\n}\n";
    for ty in [
        "Error",
        "Map<string, number>",
        "Date",
        "Array<number>",
        "Promise<number>",
        "RegExp",
        "Set<number>",
        "String",
        "Symbol",
        "Number",
    ] {
        for body in [
            format!("export function read({{ message }}: {ty}) {{\n    return message;\n}}\n"),
            format!("export const read = ({{ message: m }}: {ty}) => m;\n"),
            format!("export class R {{\n    read({{ message = 1 }}: {ty}) {{}}\n}}\n"),
            format!("declare const e: any;\nconst {{ message }}: {ty} = e;\n"),
            format!("declare const e: any;\nlet {{ message: m }}: {ty} = e;\n"),
        ] {
            let main = format!("import {{ CustomError }} from \"./a\";\n{body}");
            let files = [("a.ts", custom), ("main.ts", main.as_str())];
            wrong.extend(not_left_open(&files, "message").map(|got| format!("{got}: {body:?}")));
        }
    }
    let module = "def load():\n    return 42\n";
    let asked = |main: &str, own: &str| {
        let files = [("a.py", module), ("main.py", main), ("own.py", own)];
        not_left_open(&files, "load").map(|got| format!("{got}: {main:?} {own:?}"))
    };
    let used = "import a\ndef f(m: NAME):\n    return m.load()\nf(a)\n";
    for name in ["List", "str", "Dict", "int", "ValueError", "open"] {
        let typed = used.replace("NAME", name);
        let from = format!("from types import ModuleType as {name}\n");
        wrong.extend(asked(&format!("{from}{typed}"), ""));
        wrong.extend(asked(&format!("from own import *\n{typed}"), &from));
        wrong.extend(asked(&format!("from own import {name}\n{typed}"), &from));
    }
    for name in ["Dict", "int", "str", "List"] {
        let body = format!(
            "def g():\n    from types import ModuleType as {name}\n    def f(m: {name}):\n        m.load()\n"
        );
        wrong.extend(asked(&body, ""));
    }
    for name in ["open", "str", "list", "ValueError", "len", "map", "object"] {
        let from = format!("from importlib import import_module as {name}\n");
        let call = format!("{name}(\"a\").load()\n");
        wrong.extend(asked(&format!("{from}{call}"), ""));
        wrong.extend(asked(&format!("from own import *\n{call}"), &from));
        let kept = format!("def f():\n    m = {name}(\"a\")\n    m.load()\n");
        wrong.extend(asked(&format!("from own import *\n{kept}"), &from));
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The check before ZEXP-138 links these, however they are spaced, and so does this one.
#[test]
fn exp_cov_002_a_type_stays_linked_however_it_is_written() {
    let mut wrong = vec![];
    let mut listed = |files: &[(&str, &str)], written: &str| {
        let got = not_left_open(files, "load");
        if got.as_deref() != Some("listed") {
            wrong.push(format!("{written:?}: {got:?}"));
        }
    };
    let module = "pub struct Stack<T>(T);\nimpl<T> Stack<T> { pub fn load(&self) {} }\npub struct Other;\nimpl Other { pub fn loads(&self) {} }\n";
    let manifest = "[package]\nname = \"p\"\n";
    let mut types = vec![];
    for between in ["", " ", "\n", "\t", "/*c*/", " /* <> */ ", " // <c>\n"] {
        for head in ["Stack", "&Stack", "&'static mut Stack", "crate::a::Stack"] {
            types.push(format!("{head}{between}<u8>"));
        }
    }
    for arguments in [
        "<\n    u8,\n>",
        "<u8 /* > */>",
        "<std::vec::Vec<u8>>",
        "<Vec::<u8>>",
        "<fn(u8) -> u8>",
        "<{ 1 + 1 }>",
        "<'static, u8>",
    ] {
        types.push(format!("Stack{arguments}"));
        types.push(format!("Stack\n{arguments}"));
    }
    types.push("Stack::<u8>".to_string());
    for ty in &types {
        for body in [
            format!("pub fn f(x: {ty}) {{ x.load(); }}"),
            format!("pub fn f() {{ let x: {ty} = make(); x.load(); }}"),
        ] {
            let main = format!("pub mod a;\nuse crate::a::Stack;\n{body}\n");
            let files = [
                ("src/a.rs", module),
                ("src/lib.rs", main.as_str()),
                ("Cargo.toml", manifest),
            ];
            listed(&files, &body);
        }
    }
    let module = "class Stack:\n    def load(self):\n        pass\n";
    for ty in [
        "Stack",
        "\"Stack\"",
        "Stack[int]",
        "Stack [int]",
        "Stack[\n        int\n    ]",
        "\"Stack [int]\"",
        "Stack[Literal[\"|\"]]",
        "Stack[int | str]",
        "Stack | None",
        "Stack[int] | None",
    ] {
        let main = format!("from a import Stack\ndef f(\n    x: {ty},\n):\n    x.load()\n");
        listed(&[("a.py", module), ("main.py", &main)], ty);
    }
    let module = "export class Stack<T> { load() {} }\n";
    for ty in [
        "Stack",
        "Stack<number>",
        "Stack\n<number>",
        "Stack/*c*/<number>",
        "Stack<\nnumber\n>",
    ] {
        let main = format!(
            "import {{ Stack }} from \"./a\";\nexport function f(x: {ty}) {{ x.load(); }}\n"
        );
        listed(&[("a.ts", module), ("main.ts", &main)], ty);
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A Rust type may go on behind its arguments, and is then judged by the whole of it.
#[test]
fn exp_cov_002_a_rust_type_behind_the_arguments_of_another_is_not_that_one() {
    let module = "pub struct A;\nimpl A { pub fn load(&self) {} }\n";
    let manifest = "[package]\nname = \"p\"\n";
    let mut wrong = vec![];
    for ty in [
        "Vec<u8>::Item",
        "Vec<u8>::Item<u8>",
        "String::<u8>::Item<u8>",
        "Option<u8>::Item\n<u8>",
        "<Vec<u8> as Tr>::Item<u8>",
    ] {
        for body in [
            format!("pub fn f(x: {ty}) {{ x.load(); }}"),
            format!("pub fn f() {{ let x: {ty} = make(); x.load(); }}"),
        ] {
            let main = format!("pub mod a;\nuse crate::a::A;\n{body}\n");
            let files = [
                ("src/a.rs", module),
                ("src/lib.rs", main.as_str()),
                ("Cargo.toml", manifest),
            ];
            wrong.extend(not_left_open(&files, "load").map(|got| format!("{got}: {body:?}")));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A method can be handed around outside the requested folder, through a receiver of a written
/// union. Only the link of its use there says so, and without it the call of a value inside the
/// folder is not named as open.
#[test]
fn exp_cov_002_a_method_handed_around_on_a_union_stays_handed_around() {
    let run = "def run(f):\n    f()\n";
    let mut wrong = vec![];
    for ty in ["A | str", "A | B"] {
        let give = format!(
            "from app.a import A, B\nfrom app.main import run\ndef give(x: {ty}):\n    run(x.load)\n"
        );
        let files = [
            ("app/__init__.py", ""),
            ("app/a.py", PYTHON),
            ("app/main.py", run),
            ("give.py", give.as_str()),
        ];
        let project = resolved("union-handed", &files);
        let asked = with(in_file("load", "app/a.py"), "scope", json!(["app"]));
        let answer = serde_json::to_value(project.ask(asked)).unwrap();
        let reasons = answer["completeness"]["reasons"].as_array();
        let mut open = (reasons.into_iter().flatten())
            .filter(|reason| reason["code"] == "unresolved_sites")
            .flat_map(|reason| reason["sites"].as_array().into_iter().flatten());
        let call = |site: &serde_json::Value| {
            site["citation"]["path"] == "app/main.py" && site["at"]["line"] == 2
        };
        if !open.any(call) {
            wrong.push(format!("{ty}: {}", answer["completeness"]));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The first class of `B | A` lists a use on such a receiver, and neither answer is `complete`:
/// the source does not say which runs (EXP-ACC-002, ZEXP-137). With one class the answer for it
/// is `complete`, and that for the other is not, since the link is `inferred`.
#[test]
fn exp_acc_002_neither_class_of_a_union_is_complete() {
    let a = "class A:\n    def load(self): pass\n";
    let b = "class B:\n    def load(self): pass\n";
    for (ty, want) in [
        ("B | A", [(0, false), (1, false)]),
        ("A | B", [(1, false), (0, false)]),
        ("A | str", [(1, true), (0, false)]),
        ("A", [(1, true), (0, false)]),
    ] {
        let give =
            format!("from app.a import A\nfrom app.b import B\ndef give(x: {ty}):\n    x.load()\n");
        for top in ["", "pkg/"] {
            let at = |path: &str| format!("{top}{path}");
            let paths = [
                at("app/__init__.py"),
                at("app/a.py"),
                at("app/b.py"),
                at("give.py"),
            ];
            let texts = ["", a, b, give.as_str()];
            let files: Vec<(&str, &str)> = paths.iter().map(String::as_str).zip(texts).collect();
            let project = resolved("union-both", &files);
            let got = [1, 2].map(|class| {
                let asked = project.ask(in_file("load", &paths[class]));
                let answer = serde_json::to_value(asked).unwrap();
                let sites = answer["answer"]["sites"].as_array().map_or(0, Vec::len);
                (sites, answer["completeness"]["complete"] == true)
            });
            assert_eq!(got, want, "{ty} {top}");
        }
    }
}
