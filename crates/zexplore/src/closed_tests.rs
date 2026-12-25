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
