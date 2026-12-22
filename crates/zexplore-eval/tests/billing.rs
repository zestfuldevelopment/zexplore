//! EXP-COST-001: replay billing streams with known totals and missing fields.

use zexplore_eval::usage::{Basis, Cli, Tokens, Usage, parse};

fn replay(name: &str) -> Usage {
    let path = format!(
        "{}/tests/fixtures/billing/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let cli = if name.starts_with("claude") {
        Cli::Claude
    } else {
        Cli::Codex
    };
    parse(cli, &std::fs::read_to_string(path).unwrap()).0
}

/// uncached, cache read, cache write, total input, output, reasoning
fn tokens(v: [Option<u64>; 6]) -> Tokens {
    Tokens {
        uncached_input: v[0],
        cache_read: v[1],
        cache_write: v[2],
        total_input: v[3],
        output: v[4],
        reasoning_output: v[5],
    }
}

fn known(v: [u64; 6]) -> Tokens {
    tokens(v.map(Some))
}

#[test]
fn exp_cost_001_claude_parent_and_delegate_are_separate() {
    let u = replay("claude-delegate");
    assert_eq!(u.basis, Basis::Final);
    assert_eq!(u.parent, known([17, 4300, 340, 4657, 70, 12]));
    assert_eq!(u.delegate, known([5, 100, 900, 1005, 30, 3]));
    assert_eq!(u.tree, known([22, 4400, 1240, 5662, 100, 15]));
    assert_eq!(u.subagents_started, Some(1));
    assert_eq!(
        u.parent_model_calls,
        Some(2),
        "repeated messages count once"
    );
    assert_eq!(u.final_context_input, Some(2347));
    // A subagent ran, so its usage cannot be told from auxiliary calls.
    assert_eq!(u.auxiliary, Tokens::default());
}

#[test]
fn exp_cost_001_claude_missing_field_stays_unknown() {
    let u = replay("claude-missing-field");
    assert_eq!(u.parent, known([17, 4300, 340, 4657, 70, 12]));
    assert_eq!(
        u.delegate,
        tokens([Some(5), Some(100), None, None, Some(30), Some(3)])
    );
    assert_eq!(
        u.tree,
        tokens([Some(22), Some(4400), None, None, Some(100), Some(15)])
    );
    for name in [
        "delegate.cache_write",
        "delegate.total_input",
        "tree.cache_write",
    ] {
        assert!(u.unknown.iter().any(|n| n == name), "{name} is listed");
    }
    let json = serde_json::to_value(&u).unwrap();
    assert!(
        json["delegate"]["cache_write"].is_null(),
        "null, not absent or zero"
    );
    assert!(
        json["delegate"]
            .as_object()
            .unwrap()
            .contains_key("cache_write")
    );
}

#[test]
fn exp_cost_001_claude_interrupted_run_has_only_a_lower_bound() {
    let u = replay("claude-interrupted");
    assert_eq!(u.basis, Basis::Interrupted);
    assert_eq!((u.parent, u.delegate, u.tree), Default::default());
    assert_eq!(u.parent_input_at_least, Some(2310 + 2347));
    assert_eq!(u.cost_estimate_usd, None);
}

#[test]
fn exp_cost_001_claude_fallback_and_auxiliary_calls_are_visible() {
    let u = replay("claude-fallback");
    assert_eq!(u.model_fallbacks, Some(1));
    assert_eq!(u.served_models, Some(["model-b".to_string()].into()));
    assert_eq!(u.delegate, known([0; 6]));
    assert_eq!(u.auxiliary, known([3, 0, 0, 3, 2, 0]));
    assert_eq!(
        u.parent_model_calls,
        Some(1),
        "the CLI's own error message is not a call"
    );
}

#[test]
fn exp_cost_001_codex_input_includes_cache() {
    let u = replay("codex-plain");
    assert_eq!(u.parent, known([550, 1600, 50, 2200, 90, 20]));
    assert_eq!(u.delegate, known([0; 6]));
    assert_eq!(u.tree, Tokens::default(), "Codex reports no tree total");
    assert_eq!(u.served_models, None);
}

#[test]
fn exp_cost_001_codex_missing_field_stays_unknown() {
    let u = replay("codex-missing-field");
    let expected = tokens([None, None, Some(50), Some(2200), Some(90), Some(20)]);
    assert_eq!(u.parent, expected);
}

#[test]
fn exp_cost_001_codex_delegate_usage_is_unknown() {
    let u = replay("codex-delegate");
    assert_eq!(u.parent, known([725, 2700, 75, 3500, 120, 30]));
    assert_eq!(u.subagents_started, Some(1));
    assert_eq!(u.delegate, Tokens::default());
}
