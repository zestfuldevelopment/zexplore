//! EXP-COST-001: replay billing streams with known totals and missing fields.

use zexplore_eval::usage::{Basis, Cli, Scope, Tokens, Usage, parse};

fn read(name: &str) -> String {
    let dir = env!("CARGO_MANIFEST_DIR");
    std::fs::read_to_string(format!("{dir}/tests/fixtures/billing/{name}.jsonl")).unwrap()
}

fn replay(name: &str) -> Usage {
    let cli = if name.starts_with("claude") {
        Cli::Claude
    } else {
        Cli::Codex
    };
    parse(cli, &read(name), &[]).0
}

/// uncached, cache read, cache write, short, long, input total, output, reasoning
fn known(v: [u64; 8]) -> Tokens {
    Tokens::from_fields(v.map(Some))
}

const UNKNOWN: Tokens = Tokens::from_fields([None; 8]);

fn parent() -> Tokens {
    known([17, 4300, 340, 260, 80, 4657, 70, 12])
}

/// Codex does not split cache writes by lifetime.
fn no_split(t: Tokens) -> Tokens {
    Tokens {
        cache_write_short: None,
        cache_write_long: None,
        ..t
    }
}

#[test]
fn exp_cost_001_claude_parent_and_delegate_are_separate() {
    let u = replay("claude-delegate");
    assert_eq!(u.basis, Basis::Final);
    assert_eq!(u.parent, parent());
    assert_eq!(u.delegate, known([5, 100, 900, 900, 0, 1005, 30, 3]));
    assert_eq!(u.tree, known([22, 4400, 1240, 1160, 80, 5662, 100, 15]));
    assert_eq!(u.tree_by_model.as_ref().unwrap()["model-b"], u.delegate);
    assert_eq!(u.subagents_started, Some(1));
    assert_eq!(u.requests.len(), 2, "repeated messages count once");
    assert_eq!(
        u.requests[0].tokens.output, None,
        "the per-message count is a placeholder"
    );
    assert_eq!(u.final_context_input, Some(2347));
    // A subagent ran, so its usage cannot be told from auxiliary calls.
    assert_eq!(u.auxiliary, UNKNOWN);
    assert_eq!(u.notes, Vec::<String>::new());
}

#[test]
fn exp_cost_001_claude_missing_field_stays_unknown() {
    let u = replay("claude-missing-field");
    assert_eq!(u.parent, parent());
    let without = |t: Tokens| Tokens {
        cache_write: None,
        input_total: None,
        ..t
    };
    assert_eq!(u.delegate, without(known([5, 100, 0, 900, 0, 0, 30, 3])));
    assert_eq!(u.tree, without(known([22, 4400, 0, 1160, 80, 0, 100, 15])));
    for name in [
        "delegate.cache_write",
        "delegate.input_total",
        "tree.cache_write",
    ] {
        assert!(u.unknown.iter().any(|n| n == name), "{name} is listed");
    }
    let json = serde_json::to_value(&u).unwrap();
    let field = json["delegate"].as_object().unwrap().get("cache_write");
    assert!(
        field.is_some_and(serde_json::Value::is_null),
        "null, not absent or zero"
    );
}

#[test]
fn exp_cost_001_claude_unfinished_runs_have_only_lower_bounds() {
    let u = replay("claude-interrupted");
    assert_eq!(u.basis, Basis::Interrupted);
    assert_eq!((u.parent, u.delegate, u.tree), (UNKNOWN, UNKNOWN, UNKNOWN));
    assert_eq!(u.parent_input_at_least, Some(2310 + 2347));
    assert_eq!(u.cost_estimate_usd, None);

    let u = replay("claude-aborted");
    assert_eq!(u.basis, Basis::Aborted);
    assert_eq!(u.parent, parent());
}

#[test]
fn exp_cost_001_claude_several_results_are_reconciled() {
    for name in [
        "claude-two-results-cumulative",
        "claude-two-results-separate",
    ] {
        let u = replay(name);
        assert_eq!(u.parent.input_total, parent().input_total, "{name}");
        assert_eq!(u.parent.output, Some(70), "{name}");
    }
}

#[test]
fn exp_cost_001_claude_fallback_and_auxiliary_calls_are_visible() {
    let u = replay("claude-fallback");
    assert_eq!(u.model_fallbacks, Some(1));
    assert_eq!(u.served_models, Some(["model-b".to_string()].into()));
    assert_eq!(u.delegate, Tokens::ZERO);
    assert_eq!(u.auxiliary, no_split(known([3, 0, 0, 0, 0, 3, 2, 0])));
    assert_eq!(
        u.requests.len(),
        1,
        "the CLI's own error message is not a response"
    );
}

#[test]
fn exp_cost_001_codex_input_includes_cache() {
    let u = replay("codex-plain");
    assert_eq!(
        u.parent,
        no_split(known([550, 1600, 50, 0, 0, 2200, 90, 20]))
    );
    assert_eq!(u.delegate, Tokens::ZERO);
    assert_eq!(u.served_models, None);
    assert_eq!(u.final_context_input, None, "needs a session record");
}

#[test]
fn exp_cost_001_codex_missing_field_stays_unknown() {
    let u = replay("codex-missing-field");
    let expected = no_split(known([0, 0, 50, 0, 0, 2200, 90, 20]));
    assert_eq!(
        u.parent,
        Tokens {
            uncached: None,
            cache_read: None,
            ..expected
        }
    );
}

#[test]
fn exp_cost_001_codex_delegate_needs_its_session_record() {
    let parent = no_split(known([725, 2700, 75, 0, 0, 3500, 120, 30]));
    let stream = read("codex-delegate");
    let main = read("codex-delegate.parent.session");
    let child = read("codex-delegate.child.session");
    // The stream alone hides 70,000 tokens, so the delegate is unknown.
    for sessions in [vec![], vec![main.clone()]] {
        let u = parse(Cli::Codex, &stream, &sessions).0;
        assert_eq!(u.parent, parent);
        assert_eq!(u.subagents_started, Some(1));
        assert_eq!((u.delegate, u.tree), (UNKNOWN, UNKNOWN));
    }
    let u = parse(Cli::Codex, &stream, &[child.clone(), main.clone()]).0;
    assert_eq!(u.parent, parent);
    assert_eq!(
        u.delegate,
        no_split(known([69975, 0, 25, 0, 0, 70000, 7000, 10]))
    );
    assert_eq!(u.tree.input_total, Some(73500));
    assert_eq!(u.final_context_input, Some(1300));
    assert_eq!(
        u.requests
            .iter()
            .filter(|r| r.scope == Scope::Delegate)
            .count(),
        1
    );
    assert_eq!(u.notes, Vec::<String>::new());

    // A child that never finished may have used more than it recorded.
    let unfinished = child.lines().take(2).collect::<Vec<_>>().join("\n");
    let u = parse(Cli::Codex, &stream, &[unfinished, main]).0;
    assert_eq!(u.delegate, UNKNOWN);
}
