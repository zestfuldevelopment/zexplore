//! EXP-COV-003, EXP-ACC-002: no open call reaches a TypeScript interface, type alias or enum
//! member, because none of them can be called. Everything else that is passed on may be reached.
//!
//! `run.ts` calls an unknown `f` on line 3 and uses each symbol of `kinds.ts` as a type or value:
//!
//! | Symbol | Uses | Can `f(…)` reach it? |
//! | --- | --- | --- |
//! | `Turn`, an interface | 1:22, 2:35 | No |
//! | `Step`, a type alias | 1:16, 2:47 | No |
//! | `Side.Left`, an enum member | 3:22 | No |
//! | `Side`, an enum | 1:10, 3:17 | The rule leaves it out, so it counts |
//! | `TurnLine`, `Side.LeftEdge` | None. Only their names are similar | No |
use super::*;

const KINDS: &str = "export interface Turn { size: number }\n\
                     export interface TurnLine { size: number }\n\
                     export type Step = \"a\" | \"b\";\n\
                     export enum Side { Left = \"l\", LeftEdge = \"e\" }\n";
const RUN: &str = "import { Side, Step, Turn } from \"./kinds\";\n\
                   export function run(f: any, turn: Turn, step: Step) {\n  \
                   f(turn, step, Side.Left);\n}\n";

/// A site of `run.ts` whose target the source shows.
fn known(kind: &str, line: u32, column: u32, to: &str) -> Value {
    let name = to.rsplit(['.', '#']).next().unwrap();
    edge(
        kind,
        "run.ts#run",
        ("run.ts", line, column, name),
        exact(to),
    )
}

/// A call in `run.ts` whose target the source does not show.
fn open(line: u32, column: u32, name: &str, reason: &str) -> Value {
    let site = ("run.ts", line, column, name);
    edge("calls", "run.ts#run", site, unknown(reason))
}

fn uses_of_kinds() -> Vec<Value> {
    vec![
        known("imports", 1, 10, "kinds.ts#Side"),
        known("imports", 1, 16, "kinds.ts#Step"),
        known("imports", 1, 22, "kinds.ts#Turn"),
        known("references", 2, 35, "kinds.ts#Turn"),
        known("references", 2, 47, "kinds.ts#Step"),
        open(3, 3, "f", "function_value"),
        known("references", 3, 17, "kinds.ts#Side"),
        known("references", 3, 22, "kinds.ts#Side.Left"),
    ]
}

#[test]
fn exp_cov_003_no_open_call_reaches_a_type_or_an_enum_member() {
    let files = [("kinds.ts", KINDS), ("run.ts", RUN)];
    let project = Project::new("types", &files, &uses_of_kinds());
    for (name, uses) in [
        ("Turn", &["run.ts:1:22", "run.ts:2:35"][..]),
        ("Step", &["run.ts:1:16", "run.ts:2:47"]),
        ("Left", &["run.ts:3:22"]),
        ("TurnLine", &[]),
        ("LeftEdge", &[]),
    ] {
        let result = project.ask(references(name));
        assert_eq!(
            result.status,
            Status::Complete,
            "{name}: {:?}",
            gaps(&result)
        );
        let found: Vec<String> = sites(&result);
        assert_eq!(found.len(), uses.len(), "{name}: {found:?}");
        for (site, at) in found.iter().zip(uses) {
            assert!(site.contains(at), "{name}: {found:?}");
        }
    }
    let result = project.ask(references("Side"));
    assert_eq!(unresolved(&result), (vec!["run.ts:3:3".into()], 1));
}

/// A site that may name the symbol, or anything, is still in the way. `f` on line 3 is not.
#[test]
fn exp_cov_003_an_open_site_with_the_name_of_a_type_counts() {
    for (line, column, name, reason) in [
        ("  f.NAME(1);\n", 5, "", "untyped_receiver"),
        ("  f[turn](1);\n", 3, "f", "computed_name"),
        ("  eval(\"1\");\n", 3, "eval", "evaluated_code"),
    ] {
        for asked in ["Turn", "Step", "Left"] {
            let line = line.replace("NAME", asked);
            let run = RUN.replace("Left);\n", &format!("Left);\n{line}"));
            let files = [("kinds.ts", KINDS), ("run.ts", &run)];
            let mut edges = uses_of_kinds();
            let name = if name.is_empty() { asked } else { name };
            edges.push(open(4, column, name, reason));
            let project = Project::new("types-open", &files, &edges);
            let result = project.ask(references(asked));
            let place = format!("run.ts:4:{column}");
            assert_eq!(unresolved(&result), (vec![place], 1), "{asked}: {reason}");
        }
    }
}

/// What can run stays as it was: any open call may reach it once it is passed on.
#[test]
fn exp_cov_003_what_can_be_called_is_still_reached_by_an_open_call() {
    let run = "import { Turn } from \"./kinds\";\nexport function run(f: any, turn: Turn) {\n  \
               f(turn);\n}\n";
    // The use in the annotation means the type, which is the second symbol if it comes later.
    let edges = |of_type: &str| {
        [
            known("imports", 1, 10, "kinds.ts#Turn"),
            edge(
                "references",
                "run.ts#run",
                ("run.ts", 2, 35, "Turn"),
                exact(&format!("kinds.ts#{of_type}")),
            ),
            open(3, 3, "f", "function_value"),
        ]
    };
    // The type has another declaration of its name beside it, before it or after it.
    let another = [
        "export class Turn {}\n",
        "export function Turn() {}\n",
        "export const Turn = 1;\n",
        "export namespace Turn { export const a = 1; }\n",
    ];
    for one in ["export interface Turn {}\n", "export type Turn = 1;\n"] {
        for other in another {
            // A class and an interface are one symbol, whichever comes first (ZEXP-95).
            let is_one = one.contains("interface") && other.contains("class");
            let second = if is_one { "Turn" } else { "Turn~2" };
            let orders = [([one, other], "Turn"), ([other, one], second)];
            for (kinds, of_type) in orders.map(|(kinds, id)| (kinds.concat(), id)) {
                let files = [("kinds.ts", kinds.as_str()), ("run.ts", run)];
                let project = Project::new("types-beside", &files, &edges(of_type));
                let (places, _) = unresolved(&project.ask(references("Turn")));
                assert_eq!(places, ["run.ts:3:3"], "{kinds}");
                let found = project.ask(definitions("Turn"));
                let Some(Answer::Definitions { symbols }) = &found.answer else {
                    panic!("{found:?}");
                };
                let classes = symbols.iter().filter(|s| s.kind == SymbolKind::Class);
                let expected = usize::from(other.contains("class"));
                assert_eq!(classes.count(), expected, "{found:?}");
                let count = if is_one { 1 } else { 2 };
                assert_eq!(symbols.len(), count, "{found:?}");
            }
        }
    }
    // Several interfaces are still only types, and so is one beside a class in another place.
    for kinds in [
        "export interface Turn {}\nexport interface Turn {}\n",
        "export interface Turn {}\nexport function make() { class Turn {} }\n",
    ] {
        let files = [("kinds.ts", kinds), ("run.ts", run)];
        let project = Project::new("types-only", &files, &edges("Turn"));
        let (places, _) = unresolved(&project.ask(references("Turn")));
        assert_eq!(places, [""; 0], "{kinds}");
    }
}

/// Members of an interface, constants and fields stay as they were, and so do Python and Rust.
#[test]
fn exp_cov_003_the_rule_for_types_covers_nothing_else() {
    for (file, line, name, id) in [
        (
            "kinds.ts",
            "export interface Turn { size(): number }",
            "size",
            "Turn.size",
        ),
        (
            "kinds.ts",
            "export interface Turn { size: number }",
            "size",
            "Turn.size",
        ),
        (
            "kinds.ts",
            "export class Turn { size = 1 }",
            "size",
            "Turn.size",
        ),
        ("kinds.ts", "export const size = 1;", "size", "size"),
        ("kinds.py", "class Side:\n    LEFT = 1", "LEFT", "Side.LEFT"),
        (
            "kinds.py",
            "import enum\nclass Side(enum.Enum):\n    LEFT = 1",
            "LEFT",
            "Side.LEFT",
        ),
        (
            "kinds.rs",
            "pub enum Side { Left(u8) }",
            "Left",
            "Side.Left",
        ),
        ("kinds.rs", "pub type Size = u8;", "Size", "Size"),
    ] {
        let run = format!("export function run(f: any, x: any) {{\n  f(x.{name});\n}}\n");
        let files = [(file, line), ("run.ts", run.as_str())];
        let edges = [
            open(2, 3, "f", "function_value"),
            known("references", 2, 7, &format!("{file}#{id}")),
        ];
        let project = Project::new("types-other", &files, &edges);
        let (places, _) = unresolved(&project.ask(references(name)));
        assert_eq!(places, ["run.ts:2:3"], "{line}");
    }
}

/// A type gets another name only where its own is written, or through `default` and `export =`.
/// Each of these can hide a use that is no call, so the rule must not make them complete.
#[test]
fn exp_cov_003_a_type_with_another_name_is_not_ruled_out() {
    let own = ("app/turn.ts", "export interface Turn { size: number }\n");
    let name = "import { Turn } from \"../app/turn\";\n";
    let all = "import * as t from \"../app/turn\";\n";
    for (gives, takes) in [
        (
            format!("{name}export = Turn;\n"),
            "import Any = require(\"../lib/b\");",
        ),
        (
            format!("{name}export default Turn;\n"),
            "import Any from \"../lib/missing\";",
        ),
        (
            "export { Turn as Any } from \"../app/turn\";\n".into(),
            "import { Any } from \"../lib/missing\";",
        ),
        (
            format!("{all}export import Any = t.Turn;\n"),
            "import { Any } from \"../lib/b\";",
        ),
    ] {
        let takes = format!("{takes}\nexport const run = (f: any, o: Any) => f(o);\n");
        let files = [own, ("lib/b.ts", gives.as_str()), ("app/use.ts", &takes)];
        let project = records::resolved("types-renamed", &files);
        for scope in [json!(["app"]), json!(["app", "lib"])] {
            let result = project.ask(with(references("Turn"), "scope", scope));
            assert_eq!(result.status, Status::Partial, "{gives}{takes}");
        }
    }
}

/// No call reaches an enum member, but a computed name can still read it (ZEXP-113). A module that
/// is passed on or loaded by a computed name changes nothing for a type.
#[test]
fn exp_cov_003_a_computed_name_can_read_an_enum_member() {
    let run = "export function run(f: any) { f(); }\n";
    let kinds = "import { Side } from \"./kinds\";\n";
    let mut wrong = vec![];
    for (code, is_left_open) in [
        (
            format!("{kinds}export const a = (key: any) => Side[key];\n"),
            true,
        ),
        (format!("{kinds}Object.values(Side);\n"), true),
        (format!("{kinds}export const a = Side.LeftEdge;\n"), false),
        (
            "import * as all from \"./kinds\";\nregister(all);\n".into(),
            false,
        ),
        ("register(require(name));\n".into(), false),
    ] {
        let files = [
            ("kinds.ts", KINDS),
            ("run.ts", run),
            ("main.ts", code.as_str()),
        ];
        let project = super::records::resolved("types-read", &files);
        for (name, is_open) in [("Left", is_left_open), ("Turn", false), ("Step", false)] {
            let result = project.ask(references(name));
            let is_read = codes(&result).contains(&"computed_member".to_owned());
            if (result.status != Status::Complete, is_read) != (is_open, is_open) {
                wrong.push(format!("{name} with {code:?}: {:?}", codes(&result)));
            }
        }
    }
    // Outside the requested folder it is no use there, and nothing can call the value.
    let read = format!("{}register(Side[key]);\n", kinds.replace("./", "../app/"));
    let files = [
        ("app/kinds.ts", KINDS),
        ("app/run.ts", run),
        ("lib/main.ts", read.as_str()),
    ];
    let project = super::records::resolved("types-read-outside", &files);
    let result = project.ask(with(references("Left"), "scope", json!(["app"])));
    if result.status != Status::Complete {
        wrong.push(format!("read outside: {:?}", codes(&result)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
