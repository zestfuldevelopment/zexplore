//! What a call by a computed name can run, where its receiver shows it (ZEXP-116): EXP-ACC-002 and
//! EXP-COV-003.
//!
//! These read the candidates of the call. An answer does not show what a mistake here leaves out:
//! where a symbol is passed on and is not offered, the engine lists every open call anyway.

mod common;

use common::Memory;
use zexplore_syntax::edges::Outcome;
use zexplore_syntax::resolve::resolve;

const FUNCTION: &str = "export function parseConfig(t: string) { return t; }\n";
const CALL: &str = "import * as all from './index';\n\
     export function run(n: keyof typeof all, t: string) { return all[n](t); }\n";

/// The files of the functions that the call in `loader.ts` can run, where `index.ts` also has a
/// function of the same name behind `export *`.
fn offered(index: &str) -> Vec<String> {
    offered_through(index, FUNCTION)
}

fn offered_through(index: &str, types: &str) -> Vec<String> {
    let project = Memory::of(&[
        ("legacy.ts", FUNCTION),
        ("types.ts", types),
        ("index.ts", index),
        ("loader.ts", CALL),
    ]);
    let resolved = resolve(&project);
    let calls: Vec<_> = resolved["loader.ts"]
        .edges
        .iter()
        .filter(|edge| edge.only_offered)
        .collect();
    assert_eq!(calls.len(), 1, "{index}");
    let Outcome::Unresolved { candidates, .. } = &calls[0].outcome else {
        panic!("{index}");
    };
    candidates
        .iter()
        .map(|target| target.path.clone())
        .collect()
}

#[test]
fn exp_cov_003_only_a_value_that_the_code_has_when_it_runs_hides_a_candidate() {
    // A function of the module's own hides the one behind the star.
    let value = "export * from './legacy';\nexport { parseConfig } from './types';\n";
    assert_eq!(offered(value), ["types.ts"]);
    // The compiler drops this export, so the star brings the other function too.
    let erased = "export * from './legacy';\nexport type { parseConfig } from './types';\n";
    assert_eq!(offered(erased), ["legacy.ts", "types.ts"]);
    // A namespace that holds only types is not there when the code runs.
    let namespace =
        "export * from './legacy';\nexport namespace parseConfig { export type T = string; }\n";
    assert!(offered(namespace).contains(&"legacy.ts".to_owned()));
}

/// EXP-COV-003. The first name sorts before the named re-export. Discovering
/// erasure through the latter must also undo the decision about the first.
#[test]
fn exp_cov_003_a_later_erasure_restores_an_earlier_star_candidate() {
    let index = "export * from './legacy'; export function parseConfig() {}\n\
                 export { z } from './types';";
    let plain = "export function z() {}";
    assert_eq!(offered_through(index, plain), ["index.ts", "types.ts"]);
    // The import has no other effect on what the file offers.
    let with_type = "import type { parseConfig } from './legacy'; export function z() {}";
    assert_eq!(
        offered_through(index, with_type),
        ["index.ts", "legacy.ts", "types.ts"]
    );
}

#[test]
fn exp_cov_003_a_comment_before_a_type_specifier_does_not_make_it_a_value() {
    let index = "export * from './legacy'; import { parseConfig } from './types';\n\
                 export /* API */ { type parseConfig };";
    assert_eq!(offered(index), ["legacy.ts", "types.ts"]);
}
