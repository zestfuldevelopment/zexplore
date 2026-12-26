//! A call by a computed name whose receiver shows all that it can run (ZEXP-116, EXP-COV-003,
//! EXP-ACC-002). `parseConfig` and `parseConfigLine` are similarly named. A call that is not
//! closed leaves the answer about every symbol partial.
//!
//! Each case that has to stay open changes one thing in a project where the call is closed. The
//! subject there is `unrelated`, which nothing gives to anybody, so that only the rule itself can
//! keep the answer open.

use super::records::resolved;
use super::*;

type Files = &'static [(&'static str, &'static str)];

const OTHER: (&str, &str) = ("other.ts", "export function unrelated() {}\nunrelated();\n");
const CONFIG: &str = "export function parseConfig(t: string) { return t; }\n\
                      export function parseConfigLine(t: string) { return parseConfig(t); }\n";
const NAMESPACE: &str = "import * as all from './index';\n\
     export function run(n: keyof typeof all, t: string) { return all[n](t); }\n";

/// `all[name](..)` for `import * as all`.
const MODULE: Files = &[
    ("config.ts", CONFIG),
    ("index.ts", "export * from './config';\n"),
    ("loader.ts", NAMESPACE),
    OTHER,
];

/// `handlers[name](..)` for an object that the file writes out. Such a call stays open: an object
/// can be changed, and what it can hold is not proved (ZEXP-156).
const OBJECT: Files = &[
    ("config.ts", CONFIG),
    (
        "loader.ts",
        "import { parseConfig } from './config';\n\
         const handlers = { current: parseConfig, old: (t: string) => t };\n\
         export function run(n: keyof typeof handlers, t: string) { return handlers[n](t); }\n",
    ),
    OTHER,
];

/// Whether the answer about the name in the file stays open, with the files changed.
fn is_open(base: Files, changed: &[(&str, &str)], name: &str, path: &str) -> bool {
    let mut files: BTreeMap<&str, &str> = base.iter().copied().collect();
    files.extend(changed.iter().copied());
    let files: Vec<_> = files.into_iter().collect();
    let result = resolved("closed", &files).ask(in_file(name, path));
    result.status != Status::Complete
}

#[test]
fn exp_cov_003_a_call_by_a_computed_name_is_open_only_to_what_the_receiver_holds() {
    // The controls. Without them a case below could be open for another reason.
    assert!(!is_open(MODULE, &[], "unrelated", "other.ts"));
    // What the receiver holds stays open, and the similarly named function beside it does not.
    assert!(is_open(MODULE, &[], "parseConfig", "config.ts"));
    assert!(is_open(MODULE, &[], "parseConfigLine", "config.ts"));
    // Only the call itself. A value that is kept first stays open as before.
    let kept = "import * as all from './index';\n\
                export function run(n: keyof typeof all, t: string) { const f = all[n]; f(t); }\n";
    let changed = [("loader.ts", kept)];
    assert!(is_open(MODULE, &changed, "parseConfigLine", "config.ts"));
}

#[test]
fn exp_cov_003_an_export_of_the_module_itself_hides_what_a_star_brings() {
    let legacy = "export function parseConfig(t: string) { return t + 1; }\n";
    let own = "export * from './config';\nexport * from './legacy';\n\
               export { parseConfig } from './config';\n";
    let changed = [("legacy.ts", legacy), ("index.ts", own)];
    assert!(!is_open(MODULE, &changed, "parseConfig", "legacy.ts"));
    assert!(is_open(MODULE, &changed, "parseConfig", "config.ts"));
    // A type of the module's own is gone when the code runs, and the star brings the function.
    for erased in [
        "export * from './legacy';\nexport type parseConfig = string;\n",
        "export * from './legacy';\nimport type { T } from './types';\n\
         export { T as parseConfig };\n",
        "export * from './legacy';\nexport type { parseConfig } from './types';\n",
    ] {
        let types = "export type T = string;\nexport type parseConfig = string;\n";
        let changed = [
            ("legacy.ts", legacy),
            ("types.ts", types),
            ("index.ts", erased),
        ];
        assert!(
            is_open(MODULE, &changed, "parseConfig", "legacy.ts"),
            "{erased}"
        );
    }
    // What the compiler drops does not hide, also where the name leads to a function.
    for dropped in [
        "export * from './legacy';\nexport type { parseConfig } from './types';\n",
        "export * from './legacy';\nimport type { parseConfig } from './types';\n\
         export { parseConfig };\n",
        "export * from './legacy';\nexport namespace parseConfig { export type T = string; }\n",
    ] {
        let types = "export function parseConfig(t: string) { return t; }\n";
        let changed = [
            ("legacy.ts", legacy),
            ("types.ts", types),
            ("index.ts", dropped),
        ];
        assert!(
            is_open(MODULE, &changed, "parseConfig", "legacy.ts"),
            "{dropped}"
        );
    }
    // Two stars with one name count as offered.
    let both = "export * from './config';\nexport * from './legacy';\n";
    let changed = [("legacy.ts", legacy), ("index.ts", both)];
    assert!(is_open(MODULE, &changed, "parseConfig", "legacy.ts"));
    assert!(is_open(MODULE, &changed, "parseConfig", "config.ts"));
}

/// ZEXP-116, EXP-COV-002, EXP-COV-003. a.load and c.load share a spelling. With per-file
/// TypeScript emit, go("load") (or go("default")) can call c.load through the star
/// after the type export disappears. The computed key cannot prove a single caller.
#[test]
fn exp_cov_003_erased_export_behind_a_named_import_keeps_the_star_open() {
    let mut missed = Vec::new();
    for erased in ["export type { load }", "export { type load }"] {
        let mid = format!("{erased} from './a';\nexport * from './c';\n");
        let listed = "import { load } from './zmid'; export { load };";
        for (form, pass) in [
            ("minimal", listed),
            ("listed", listed),
            ("from", "export { load } from './zmid';"),
            (
                "alias",
                "import { load as x } from './zmid'; export { x as load };",
            ),
            (
                "default",
                "import { load } from './zmid'; export default load;",
            ),
            (
                "chain",
                "import { read } from './relay'; export { read as load };",
            ),
        ] {
            let mut files = vec![
                ("a.ts", "export function load() {}"),
                ("c.ts", "export function load() {}"),
                ("zmid.ts", mid.as_str()),
                (
                    "use.ts",
                    "import * as all from './m';\nexport function go(k: string) { all[k](); }",
                ),
            ];
            let with_star = format!("{pass}\nexport * from './b';");
            if form == "minimal" {
                files.push(("m.ts", pass));
            } else {
                files.push(("b.ts", "export function load() {}"));
                files.push(("m.ts", &with_star));
            }
            if form == "chain" {
                files.push((
                    "relay.ts",
                    "import { load } from './zmid'; export { load as read };",
                ));
            }
            let result = resolved("erased", &files).ask(in_file("load", "c.ts"));
            let sites = unresolved(&result).0;
            if result.status != Status::Partial || !sites.iter().any(|s| s.starts_with("use.ts:2:"))
            {
                missed.push((erased, form, result.status, sites));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn exp_cov_003_a_module_that_may_hold_more_than_it_shows_stays_open() {
    let config = |more: &str| format!("{CONFIG}{more}");
    let run = |first: &str, last: &str| format!("{first}{NAMESPACE}{last}");
    let cases: &[(&str, &[(&str, String)])] = &[
        (
            "a variable",
            &[("config.ts", config("export let later = () => 1;\n"))],
        ),
        (
            "a constant that a call gives",
            &[("config.ts", config("export const made = make();\n"))],
        ),
        (
            "a function that is assigned",
            &[("config.ts", config("parseConfig = (t) => t;\n"))],
        ),
        (
            "a function with `this`",
            &[("config.ts", config("export function f() { this.g(); }\n"))],
        ),
        (
            "a CommonJS export",
            &[("config.ts", config("exports.more = make();\n"))],
        ),
        (
            "`eval` in the module",
            &[("config.ts", config("eval('parseConfig = make()');\n"))],
        ),
        (
            "`eval` beside the call",
            &[("loader.ts", run("", "eval('x');\n"))],
        ),
        (
            "`Function` beside the call",
            &[("loader.ts", run("", "Function('return 1')();\n"))],
        ),
        (
            "a star from outside",
            &[(
                "index.ts",
                "export * from './config';\nexport * from 'somewhere';\n".into(),
            )],
        ),
        (
            "a name taken from an open module",
            &[
                ("open.ts", "export let current = () => 1;\n".into()),
                ("index.ts", "export { current } from './open';\n".into()),
            ],
        ),
        (
            "an import that is exported",
            &[
                ("open.ts", "export let current = () => 1;\n".into()),
                (
                    "index.ts",
                    "import { current } from './open';\nexport { current };\n".into(),
                ),
            ],
        ),
        (
            "a default import that is exported",
            &[
                ("open.ts", "export default make();\n".into()),
                (
                    "index.ts",
                    "import current from './open';\nexport { current };\n".into(),
                ),
            ],
        ),
        (
            "a namespace of a CommonJS module",
            &[
                ("open.ts", "module.exports = make();\n".into()),
                ("index.ts", "export * as other from './open';\n".into()),
            ],
        ),
        (
            "a default that a call gives",
            &[("index.ts", "export default make();\n".into())],
        ),
        (
            "a declaration without a value",
            &[("config.ts", config("export declare const later: any;\n"))],
        ),
        (
            "a decorator",
            &[("config.ts", config("@swap export class Box {}\n"))],
        ),
        (
            "an export assignment",
            &[(
                "index.ts",
                "export * from './config';\nexport = make();\n".into(),
            )],
        ),
        (
            "a star from a declaration file",
            &[
                ("lib.d.ts", "export function later(): void;\n".into()),
                (
                    "index.ts",
                    "export * from './config';\nexport * from './lib';\n".into(),
                ),
            ],
        ),
        (
            "a module with a parse error",
            &[("config.ts", config("export const = ;\n"))],
        ),
        (
            "a list that exports a variable",
            &[(
                "config.ts",
                config("let later = () => 1;\nexport { later };\n"),
            )],
        ),
        (
            "an export assignment of a constant",
            &[(
                "index.ts",
                "export * from './config';\nconst made = () => 1;\nexport = made;\n".into(),
            )],
        ),
        (
            "nothing but a star from outside",
            &[("index.ts", "export * from 'somewhere';\n".into())],
        ),
        (
            "a star from a package that is found by a guess",
            &[
                (
                    "package.json",
                    "{\"private\":true,\"workspaces\":[\"pkg\"]}".into(),
                ),
                (
                    "pkg/package.json",
                    "{\"name\":\"lib\",\"main\":\"dist/index.js\"}".into(),
                ),
                ("pkg/src/index.ts", "export function later() {}\n".into()),
                (
                    "index.ts",
                    "export * from './config';\nexport * from 'lib';\n".into(),
                ),
            ],
        ),
        (
            "a module that is kept",
            &[("loader.ts", run("", "register(all);\n"))],
        ),
        (
            "a member of the module that is written",
            &[("loader.ts", run("", "all.parseConfig = make();\n"))],
        ),
    ];
    let mut wrong = vec![];
    for (case, changed) in cases {
        let changed: Vec<_> = changed.iter().map(|(p, t)| (*p, t.as_str())).collect();
        if !is_open(MODULE, &changed, "unrelated", "other.ts") {
            wrong.push(*case);
        }
    }
    assert_eq!(wrong, [""; 0]);
}

/// A file that the question's scope leaves out can still change what the call reaches, and
/// nothing in the scope says so.
#[test]
fn exp_iso_001_a_module_outside_the_scope_still_has_to_be_closed() {
    let index = "export * from '../lib/config';\n";
    let other = "export function unrelated() {}\nunrelated();\n";
    let ask = |more: &str| {
        let config = format!("{CONFIG}{more}");
        let files = [
            ("lib/config.ts", config.as_str()),
            ("app/index.ts", index),
            ("app/loader.ts", NAMESPACE),
            ("app/other.ts", other),
        ];
        let question = with(
            in_file("unrelated", "app/other.ts"),
            "scope",
            json!(["app"]),
        );
        resolved("closed", &files).ask(question).status != Status::Complete
    };
    assert!(!ask(""), "the control");
    for more in [
        "eval('parseConfig = make()');\n",
        "Function('return 1')();\n",
        "export const = ;\n",
    ] {
        assert!(ask(more), "{more}");
    }
}

/// The rule is said for functions directly in a module. A method and a nested function stay open
/// to every such call.
#[test]
fn exp_cov_003_only_a_function_directly_in_a_module_is_ruled_out() {
    let box_ = "export class Box {\n  unpack() {}\n}\n\
                export function outer() {\n  function inner() {}\n  inner();\n}\n";
    let changed = [("box.ts", box_)];
    assert!(is_open(MODULE, &changed, "unpack", "box.ts"));
    assert!(is_open(MODULE, &changed, "inner", "box.ts"));
    assert!(!is_open(MODULE, &changed, "outer", "box.ts"));
}

#[test]
fn exp_cov_003_a_call_on_an_object_stays_open() {
    assert!(is_open(OBJECT, &[], "unrelated", "other.ts"));
}

/// A call site is where the callee starts, so a call of what `all[k]` gave back stands where the
/// call of `all[k]` does. What the one can run says nothing about the other.
#[test]
fn exp_cov_003_a_call_of_what_a_closed_call_returns_stays_open() {
    let run = |body: &str| {
        let loader = format!(
            "import * as all from './index';\nexport function run(k: any, j: any) {{ {body} }}\n"
        );
        let changed = [("loader.ts", loader.as_str())];
        is_open(MODULE, &changed, "unrelated", "other.ts")
    };
    assert!(!run("all[k]();"), "the control");
    assert!(
        !run("all[k](); all[j]();"),
        "two calls, each at its own place"
    );
    let mut wrong = vec![];
    for body in [
        "all[k]()[j]();",
        "all[k](j)[j]();",
        "all[k]().x[j]();",
        "all[k]()();",
        "new all[k]()[j]();",
        "new (all[k]())();",
        "all[k]()?.[j]?.();",
        "all[k]()`t`;",
        "all[k]()[j]`t`;",
        "all[k]()!();",
        "(all[k]() as any)();",
        "Reflect.apply(all[k](), null, []);",
        "Reflect.apply(all[k]().x, null, []);",
        "Reflect.construct(all[k](), []);",
    ] {
        if !run(body) {
            wrong.push(body);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a closed call gives back may be the window, and then a member of it is any function of a
/// script, such as `load`, which nobody else names. `loadLine` is similarly named. The control
/// gives back another name, so that nothing but the window keeps the answer open.
#[test]
fn exp_cov_003_what_a_closed_call_gives_back_may_be_the_window() {
    let is_open_after = |given: &str, body: &str| {
        let holder = format!(
            "declare const {given}: any;\nexport function get(): any {{ return {given}; }}\n"
        );
        let loader = format!(
            "import * as all from './holder';\ndeclare function later(f: any): void;\n\
             export function run(k: any, j: any): any {{ {body} }}\n"
        );
        let files: Files = &[
            (
                "script.ts",
                "function load() {}\nfunction loadLine() { load(); }\n",
            ),
            OTHER,
        ];
        let changed = [("holder.ts", &*holder), ("loader.ts", &*loader)];
        is_open(files, &changed, "load", "script.ts")
    };
    let mut wrong = vec![];
    for body in [
        "const f = all[k]()[j]; f();",
        "all[k]()[j].call(null);",
        "later(all[k]()[j]);",
        "return all[k](); } export function next(k: any, j: any) { const f = run(k, j)[j]; f();",
    ] {
        for given in ["window", "frames", "parent", "top"] {
            if !is_open_after(given, body) {
                wrong.push((given, body, "complete"));
            }
        }
        if is_open_after("other", body) {
            wrong.push(("other", body, "the control is open"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Only what is declared or imported at the top of a module is what its names mean there.
#[test]
fn exp_cov_003_only_a_name_bound_at_the_top_of_a_module_makes_an_export_closed() {
    let is_open_with = |body: &str| {
        let index = format!("export * from './config';\ndeclare function ext(): any;\n{body}\n");
        is_open(MODULE, &[("index.ts", &index)], "unrelated", "other.ts")
    };
    let mut wrong = vec![];
    for body in [
        "function helper() { function target() {} }\nexport const target = ext();",
        "function helper() { function target() {} }\nexport let target = ext();",
        "function helper() { function target() {} }\nlet target = ext();\nexport { target };",
        "function helper() { function* target() {} }\nexport const target = ext();",
        "function helper() { const target = 1; }\nexport const target = ext();",
        "function helper() { class target {} }\nexport const target = ext();",
        "{ const target = 1; }\nexport let target = ext();",
        "import { parseConfig as kept } from './config';\nexport const parseConfig = ext();",
        "declare module 'far' { import { target } from 'x'; }\nexport const target = ext();",
    ] {
        if !is_open_with(body) {
            wrong.push((body, "complete"));
        }
    }
    for body in [
        "export const target = 1;",
        "function target() {}\nexport { target };",
        "export class Target {}\nconst other = 1;\nexport default other;",
        "import { parseConfig as kept } from './config';\nexport { kept };",
        "import { parseConfig } from './config';\nexport { parseConfig };",
    ] {
        if is_open_with(body) {
            wrong.push((body, "the control is open"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A name that a module exports is good only if each of its bindings is. A type is no binding, so
/// it neither makes a name good nor speaks against it.
#[test]
fn exp_cov_003_one_bad_binding_keeps_an_exported_name_open() {
    let is_open_with = |body: &str| {
        let index = format!("export * from './config';\ndeclare function ext(): any;\n{body}\n");
        let changed = [
            ("index.ts", &*index),
            (
                "types.ts",
                "export type target = () => number;\nexport interface Shape {}\n",
            ),
        ];
        is_open(MODULE, &changed, "unrelated", "other.ts")
    };
    let mut wrong = vec![];
    for body in [
        "import type { target } from './types';\nexport const target: target = ext();",
        "import { type target } from './types';\nexport const target: target = ext();",
        "import type target from './types';\nexport const target: target = ext();",
        "let target = 1;\nexport { target };",
        "var target = 1;\nexport { target };",
        "function target() {}\n{ var target = ext(); }\nexport { target };",
        "const target = ext();\nexport { target };",
        "const { target } = ext();\nexport { target };",
        "const [target] = ext();\nexport default target;",
        "import target = Far.away;\nexport { target };",
        "function target() { return this; }\nexport { target };",
        "abstract class target {}\nnamespace target {}\nexport { target };",
        "import { target } from './types';\nexport const target = ext();",
        "enum target { A }\nconst target = ext();\nexport { target };",
        "export enum target { A }\nvar target = ext();",
        "export namespace target { export interface A {} }\nvar target = ext();",
        "import { parseConfig } from './config'; export default (parseConfig);",
        "namespace target { export interface A {} }\nexport const target = ext();",
        "interface target {}\nexport const target = ext();",
        "type target = number;\nexport { target };",
        "declare const target: any;\nexport { target };",
        "function target(): void;\nexport { target };",
    ] {
        if !is_open_with(body) {
            wrong.push((body, "complete"));
        }
    }
    for body in [
        "const target = 1;\nexport { target };",
        "const target = () => 1;\nexport default target;",
        "function target() {}\nexport { target };",
        "function target(a: string): void;\nfunction target(a: any) {}\nexport { target };",
        "export function target(a: string): void;\nexport function target(a: any) {}",
        "class target {}\nexport { target };",
        "enum target { A }\nexport { target };",
        "namespace target { export const a = 1; }\nexport { target };",
        "interface target {}\nexport const target = 1;",
        "import { parseConfig as target } from './config';\nexport { target };",
        "import * as target from './config';\nexport { target };",
        "import type { Shape } from './types';\nimport { parseConfig } from './config';\nexport { parseConfig };",
    ] {
        if is_open_with(body) {
            wrong.push((body, "the control is open"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A build may take another file for a path than the resolver does. The rule holds only where the
/// path is relative and one file can be meant.
#[test]
fn exp_cov_003_a_path_that_may_mean_another_file_stays_open() {
    let loader = |from: &str| NAMESPACE.replace("./index", from);
    let empty = "export function parseConfigLines() {}\n";
    let run = |from: &str, more: &[&str]| {
        let loader = loader(from);
        let mut changed = vec![("loader.ts", loader.as_str())];
        changed.extend(more.iter().map(|path| (*path, empty)));
        is_open(MODULE, &changed, "unrelated", "other.ts")
    };
    for from in ["./index", "./index.js", "./deeper/../index"] {
        assert!(!run(from, &[]), "the control {from}");
    }
    let cases: &[(&str, &[&str])] = &[
        // A folder, also where the file beside it is what the resolver takes.
        ("./sub", &["sub/index.ts"]),
        ("./index/", &["index/index.ts"]),
        ("./index/.", &["index/index.ts"]),
        (".", &["index/index.ts"]),
        ("./", &[]),
        // Another file that a build may take.
        ("./index", &["index.js"]),
        ("./index", &["index.d.ts"]),
        ("./index", &["index.tsx"]),
        ("./index", &["index.web.ts"]),
        ("./index", &["index_web.ts"]),
        ("./index", &["index.mts"]),
        ("./index", &["index.cts"]),
        ("./m", &["m.mts", "m/index.ts"]),
        ("./m", &["m.cts", "m/index.ts"]),
        ("./index.mjs", &["index.mts"]),
        ("./index.cjs", &["index.cts"]),
        ("./index.jsx", &["index.tsx"]),
        ("./index.ts", &[]),
        // A declaration file is not what runs.
        ("./index.d", &["index.d.ts"]),
    ];
    let mut wrong = vec![];
    for (from, more) in cases {
        if !run(from, more) {
            wrong.push(format!("{from} with {more:?}"));
        }
    }
    // A name that is not relative can lead anywhere.
    for (from, settings) in [
        (
            "@app/index",
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"paths":{"@app/*":["./*"]}}}"#,
            ),
        ),
        (
            "index",
            ("tsconfig.json", r#"{"compilerOptions":{"baseUrl":"."}}"#),
        ),
        (
            "@app/lib",
            ("package.json", r#"{"name":"@app/lib","main":"index.ts"}"#),
        ),
    ] {
        let loader = loader(from);
        let changed = [("loader.ts", loader.as_str()), settings];
        if !is_open(MODULE, &changed, "unrelated", "other.ts") {
            wrong.push(from.to_owned());
        }
    }
    // Nor does a folder of that name beside the file make it relative: `paths` says what it means.
    let beside = loader("lib/index");
    let changed = [
        ("loader.ts", beside.as_str()),
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"paths":{"lib/*":["./*"]}}}"#,
        ),
        ("lib/index.ts", empty),
    ];
    if !is_open(MODULE, &changed, "unrelated", "other.ts") {
        wrong.push("lib/index with a folder of that name beside".to_owned());
    }
    // The same one module further in.
    let further = "export * from './config';\nexport * from './more';\n";
    let changed = [("index.ts", further), ("more.ts", empty)];
    assert!(
        !is_open(MODULE, &changed, "unrelated", "other.ts"),
        "the control"
    );
    let changed = [
        ("index.ts", further),
        ("more.ts", empty),
        ("more.web.ts", empty),
    ];
    if !is_open(MODULE, &changed, "unrelated", "other.ts") {
        wrong.push("a star to a file with another beside it".to_owned());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A signature without a body is gone when the code runs, so the star gives the name.
#[test]
fn exp_cov_003_a_signature_alone_does_not_hide_what_a_star_brings() {
    let own = |declaration: &str| {
        let index = format!("export * from './config';\n{declaration}\n");
        let changed = [("index.ts", index.as_str())];
        is_open(MODULE, &changed, "unrelated", "other.ts")
    };
    let overloads = "export function f(x: string): void;\nexport function f(x: any) {}";
    assert!(!own(overloads), "the control");
    assert!(own("export function parseConfig(x: string): void;"));
    assert!(own("export declare function parseConfig(x: string): void;"));
    assert!(own(
        "function parseConfig(x: string): void;\nexport { parseConfig };"
    ));
}

/// Each of these runs `hidden` in Node though the receiver does not name it.
#[test]
fn exp_cov_003_three_ways_to_a_symbol_that_the_receiver_does_not_name() {
    let hidden = ("hidden.ts", "export function hidden() {}\n");
    let cases: &[(Files, &[(&str, &str)])] = &[
        (
            MODULE,
            &[
                (
                    "index.ts",
                    "export * from './current';\nexport * from './config';\n",
                ),
                (
                    "current.ts",
                    "import { hidden } from './hidden';\nexport let current = hidden;\n",
                ),
            ],
        ),
        (
            OBJECT,
            &[(
                "loader.ts",
                "import { hidden } from './hidden';\n\
                 const handlers = { a: function () { this.b = hidden; } };\n\
                 export function run(n: string) { handlers[n](); handlers[n](); }\n",
            )],
        ),
        (
            OBJECT,
            &[(
                "loader.ts",
                "import { hidden } from './hidden';\nconst base = { b: hidden };\n\
                 const handlers = { __proto__: base };\n\
                 export function run(n: string) { handlers[n](); }\n",
            )],
        ),
    ];
    for (base, changed) in cases {
        let mut changed = changed.to_vec();
        changed.push(hidden);
        assert!(
            is_open(base, &changed, "hidden", "hidden.ts"),
            "{changed:?}"
        );
    }
}
