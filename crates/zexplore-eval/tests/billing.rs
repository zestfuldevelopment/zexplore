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

/// Repeated input must not change any count.
#[test]
fn exp_cost_001_codex_a_repeated_session_record_counts_once() {
    let stream = read("codex-delegate");
    let main = read("codex-delegate.parent.session");
    let child = read("codex-delegate.child.session");
    let once = parse(Cli::Codex, &stream, &[main.clone(), child.clone()]).0;
    assert_eq!(
        (once.tree.input_total, once.reconciles),
        (Some(73_500), Some(true))
    );
    // Real child files repeat the parent's metadata, and can repeat its history.
    let forked = format!("{child}{main}");
    for files in [
        vec![main.clone(), child.clone(), child.clone()],
        vec![child.clone(), main.clone(), main.clone()],
        vec![main.clone(), forked],
    ] {
        let again = parse(Cli::Codex, &stream, &files).0;
        assert_eq!(
            (again.parent, again.delegate, again.tree),
            (once.parent, once.delegate, once.tree)
        );
        assert_eq!(again.requests.len(), once.requests.len());
        assert_eq!(again.subagents_started, once.subagents_started);
        assert_eq!(again.reconciles, Some(true));
    }
}

#[test]
fn exp_cost_001_codex_records_have_to_match_every_total_it_reports() {
    let stream = read("codex-delegate");
    let main = read("codex-delegate.parent.session");
    let child = read("codex-delegate.child.session");
    let whole = parse(Cli::Codex, &stream, &[main.clone(), child.clone()]).0;
    assert_eq!(whole.reconciles, Some(true));
    // The same input, but other prices apply to its parts.
    for field in ["cached_input_tokens", "output_tokens"] {
        let mut changed = false;
        let edited: Vec<String> = main
            .lines()
            .map(|line| {
                let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
                if !changed && entry["type"] == "token_usage_record" {
                    let count = &mut entry["payload"]["usage"][field];
                    *count = (count.as_u64().unwrap() + 1).into();
                    changed = true;
                }
                entry.to_string()
            })
            .collect();
        assert!(changed);
        let usage = parse(Cli::Codex, &stream, &[edited.join("\n"), child.clone()]).0;
        assert_eq!(usage.reconciles, Some(false), "{field}");
    }
}

#[test]
fn exp_cost_001_codex_contradictory_identities_do_not_reconcile() {
    let stream = read("codex-delegate");
    let main = read("codex-delegate.parent.session");
    let child = read("codex-delegate.child.session");
    let changed = |from: &str, to: &str| {
        assert!(child.contains(from));
        child.replace(from, to)
    };
    for bad in [
        format!("{child}{}", changed("70000", "70001")), // One response, two counts.
        changed(
            r#""session_id":"p","response_id""#,
            r#""session_id":"q","response_id""#,
        ),
        changed(r#""response_id":"r3","#, ""),
        changed(
            r#""thread_id":"c","session_id":"p","response_id""#,
            r#""session_id":"p","response_id""#,
        ),
    ] {
        let usage = parse(Cli::Codex, &stream, &[main.clone(), bad]).0;
        assert_eq!(usage.reconciles, Some(false));
        assert_eq!((usage.delegate, usage.tree), (UNKNOWN, UNKNOWN));
    }
}

/// Without the whole run's usage there is nothing to check the parent against.
#[test]
fn exp_cost_001_claude_reconciles_only_with_a_whole_run_total() {
    let stream = read("claude-delegate");
    let without = |keys: &[&str]| {
        let lines = stream.lines().map(|line| {
            let mut event: serde_json::Value = serde_json::from_str(line).unwrap();
            if let Some(models) = event.get_mut("modelUsage").and_then(|m| m.as_object_mut()) {
                for model in models.values_mut() {
                    keys.iter()
                        .for_each(|k| drop(model.as_object_mut().unwrap().remove(*k)));
                }
            }
            if keys.contains(&"modelUsage") {
                event.as_object_mut().unwrap().remove("modelUsage");
            }
            event.to_string() + "\n"
        });
        parse(Cli::Claude, &lines.collect::<String>(), &[]).0
    };
    let whole = without(&[]);
    assert_eq!(whole.reconciles, Some(true));
    for needed in [
        "modelUsage",
        "inputTokens",
        "cacheReadInputTokens",
        "outputTokens",
    ] {
        let usage = without(&[needed]);
        assert_eq!(usage.reconciles, None, "{needed}");
        assert_eq!(usage.parent, whole.parent, "what is known stays known");
    }
    let splits = [
        "cacheCreationEphemeral5mInputTokens",
        "cacheCreationEphemeral1hInputTokens",
        "thinkingTokens",
    ];
    let usage = without(&splits);
    assert_eq!(usage.reconciles, Some(true));
    assert_eq!(usage.tree.input_total, whole.tree.input_total);
    assert_eq!(usage.tree.cache_write_short, None);
}

#[test]
fn exp_cost_001_claude_retries_and_failures_keep_what_was_used() {
    let input = |u: &Usage| (u.parent.input_total, u.tree.input_total);
    let retried = replay("claude-retry");
    assert_eq!(input(&retried), (Some(494), Some(494)));
    assert_eq!(retried.parent.output, Some(9));
    assert_eq!((retried.requests.len(), retried.retries_seen), (2, 1));
    assert_eq!(retried.reconciles, Some(true));

    // The CLI counted 254 tokens for a response that it never showed.
    let lost = replay("claude-retry-lost");
    assert_eq!(input(&lost), (Some(748), Some(748)));
    let shown: u64 = lost
        .requests
        .iter()
        .filter_map(|r| r.tokens.input_total)
        .sum();
    assert_eq!((shown, lost.retries_seen), (494, 1));
    assert_eq!(lost.reconciles, Some(false));
    assert!(lost.notes.iter().any(|n| n.contains("cut off and retried")));

    let (failed, reported) = parse(Cli::Claude, &read("claude-failed"), &[]);
    assert_eq!(input(&failed), (Some(240), Some(240)));
    assert_eq!((failed.requests.len(), failed.retries_seen), (1, 2));
    assert_eq!(reported.is_error, Some(true));
    assert_eq!(reported.error.as_deref(), Some("server_error"));
}

#[test]
fn exp_cost_001_codex_retries_and_failures_keep_what_was_used() {
    let replay = |name: &str| {
        let session = read(&format!("{name}.session"));
        parse(Cli::Codex, &read(name), &[session])
    };
    let (lost, reported) = replay("codex-retry-lost");
    assert_eq!(lost.parent.input_total, Some(540));
    assert_eq!((lost.requests.len(), lost.retries_seen), (2, 1));
    assert_eq!(lost.reconciles, Some(true), "nothing shows what is missing");
    assert!(lost.notes.iter().any(|n| n.contains("may be too low")));
    assert_eq!((reported.is_error, reported.error), (Some(false), None));

    let (failed, reported) = replay("codex-failed");
    assert_eq!(
        failed.parent, UNKNOWN,
        "Codex prints no total for a failed turn"
    );
    assert_eq!(failed.parent_input_at_least, Some(240));
    assert_eq!(failed.requests[0].tokens.output, Some(1));
    assert_eq!(reported.is_error, Some(true));
    assert_eq!(reported.error.as_deref(), Some("internal_server_error"));

    // Other versions give the cause its own event, or as an object.
    let own = read("codex-failed.session").replace(
        r#""type":"task_complete","error":{"message":"synthetic","codex_error_info":"internal_server_error"}"#,
        r#""type":"error","codex_error_info":{"http_connection_failed":{"http_status_code":502}}"#,
    );
    let (_, reported) = parse(Cli::Codex, &read("codex-failed"), &[own]);
    assert_eq!(reported.error.as_deref(), Some("http_connection_failed"));
}
