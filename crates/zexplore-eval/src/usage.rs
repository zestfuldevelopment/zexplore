//! Usage accounting (EXP-COST-001).
//!
//! `None` means unknown and serialises as `null`. An absent field is never
//! read as zero, and a sum with an unknown part is unknown.
//!
//! Observed with Claude Code 2.1.356 and codex-cli 0.179.0:
//!
//! - Claude `input_tokens` excludes cache reads and writes. Codex
//!   `input_tokens` includes both. `uncached_input` is comparable.
//! - Claude `result.usage` covers the parent only and `modelUsage` covers the
//!   whole tree. Delegate usage is the difference.
//! - Codex `turn.completed` leaves out subagent tokens, and no other event
//!   reports them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cli {
    Claude,
    Codex,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Tokens {
    pub uncached_input: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    /// The three input classes together.
    pub total_input: Option<u64>,
    pub output: Option<u64>,
    /// Part of `output`, where the CLI reports it.
    pub reasoning_output: Option<u64>,
}

const ZERO: Tokens = Tokens {
    uncached_input: Some(0),
    cache_read: Some(0),
    cache_write: Some(0),
    total_input: Some(0),
    output: Some(0),
    reasoning_output: Some(0),
};

impl Tokens {
    fn combine(self, other: Self, f: impl Fn(u64, u64) -> Option<u64>) -> Self {
        let g = |a: Option<u64>, b: Option<u64>| f(a?, b?);
        Self {
            uncached_input: g(self.uncached_input, other.uncached_input),
            cache_read: g(self.cache_read, other.cache_read),
            cache_write: g(self.cache_write, other.cache_write),
            total_input: g(self.total_input, other.total_input),
            output: g(self.output, other.output),
            reasoning_output: g(self.reasoning_output, other.reasoning_output),
        }
    }

    fn plus(self, other: Self) -> Self {
        self.combine(other, u64::checked_add)
    }

    fn minus(self, other: Self) -> Self {
        self.combine(other, u64::checked_sub)
    }

    fn from_claude(uncached: Option<u64>, read: Option<u64>, write: Option<u64>) -> Self {
        Self {
            uncached_input: uncached,
            cache_read: read,
            cache_write: write,
            total_input: (|| uncached?.checked_add(read?)?.checked_add(write?))(),
            ..Self::default()
        }
    }

    fn fields(&self) -> [(&'static str, Option<u64>); 6] {
        [
            ("uncached_input", self.uncached_input),
            ("cache_read", self.cache_read),
            ("cache_write", self.cache_write),
            ("total_input", self.total_input),
            ("output", self.output),
            ("reasoning_output", self.reasoning_output),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The CLI printed its final usage.
    Final,
    /// The stream ended early. Totals are unknown.
    Interrupted,
}

#[derive(Debug, Clone, Serialize)]
pub struct Usage {
    pub cli: Cli,
    pub basis: Basis,
    pub parent: Tokens,
    /// Subagent usage. For Claude it is tree minus parent, so it can include
    /// auxiliary calls when a subagent ran.
    pub delegate: Tokens,
    /// Calls the CLI made for itself. Known only when no subagent ran.
    pub auxiliary: Tokens,
    /// The whole-tree total, only where the CLI reports one.
    pub tree: Tokens,
    pub subagents_started: Option<u64>,
    /// Input seen before an interruption. The true value is at least this.
    pub parent_input_at_least: Option<u64>,
    /// Input side of the parent's last model call.
    pub final_context_input: Option<u64>,
    pub parent_model_calls: Option<u64>,
    pub served_models: Option<BTreeSet<String>>,
    pub model_fallbacks: Option<u64>,
    /// The CLI's own estimate at list prices. Not a bill.
    pub cost_estimate_usd: Option<f64>,
    /// Names of the values above that are unknown.
    pub unknown: Vec<String>,
    pub notes: Vec<String>,
}

impl Usage {
    fn new(cli: Cli) -> Self {
        let none = Tokens::default();
        Self {
            cli,
            basis: Basis::Interrupted,
            parent: none,
            delegate: none,
            auxiliary: none,
            tree: none,
            subagents_started: None,
            parent_input_at_least: None,
            final_context_input: None,
            parent_model_calls: None,
            served_models: None,
            model_fallbacks: None,
            cost_estimate_usd: None,
            unknown: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn list_unknown(mut self) -> Self {
        for (scope, tokens) in [
            ("parent", &self.parent),
            ("delegate", &self.delegate),
            ("auxiliary", &self.auxiliary),
            ("tree", &self.tree),
        ] {
            for (field, value) in tokens.fields() {
                if value.is_none() {
                    self.unknown.push(format!("{scope}.{field}"));
                }
            }
        }
        for (name, missing) in [
            ("subagents_started", self.subagents_started.is_none()),
            ("final_context_input", self.final_context_input.is_none()),
            ("parent_model_calls", self.parent_model_calls.is_none()),
            ("served_models", self.served_models.is_none()),
            ("model_fallbacks", self.model_fallbacks.is_none()),
            ("cost_estimate_usd", self.cost_estimate_usd.is_none()),
        ] {
            if missing {
                self.unknown.push(name.into());
            }
        }
        self
    }
}

/// How the CLI itself described the end of the session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Reported {
    /// Claude's result subtype, or the last Codex turn event.
    pub outcome: Option<String>,
    pub is_error: Option<bool>,
    pub tool_calls: BTreeMap<String, u64>,
}

pub fn parse(cli: Cli, stream: &str) -> (Usage, Reported) {
    let mut events = Vec::new();
    let mut unreadable = 0;
    for line in stream.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => events.push(v),
            Err(_) => unreadable += 1,
        }
    }
    let (mut usage, reported) = match cli {
        Cli::Claude => claude(&events),
        Cli::Codex => codex(&events),
    };
    if unreadable > 0 {
        usage
            .notes
            .push(format!("{unreadable} lines were not JSON"));
    }
    (usage.list_unknown(), reported)
}

fn num(v: &Value, key: &str) -> Option<u64> {
    v.get(key)?.as_u64()
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

fn claude(events: &[Value]) -> (Usage, Reported) {
    let mut usage = Usage::new(Cli::Claude);
    let mut reported = Reported::default();
    let mut calls: Vec<(&str, Option<u64>)> = Vec::new();
    let mut models = BTreeSet::new();
    let mut spawned_seen = 0;

    for event in events
        .iter()
        .filter(|e| text(e, "type") == Some("assistant"))
    {
        let message = &event["message"];
        let model = text(message, "model");
        if model == Some("<synthetic>") {
            continue; // Written by the CLI, not a model.
        }
        models.extend(model.map(String::from));
        let parent = event.get("parent_tool_use_id").is_none_or(Value::is_null);
        for block in message["content"].as_array().into_iter().flatten() {
            if text(block, "type") == Some("tool_use") {
                let name = text(block, "name").unwrap_or("unknown");
                *reported.tool_calls.entry(name.into()).or_default() += 1;
                spawned_seen += u64::from(name == "Agent" || name == "Task");
            }
        }
        // One message is repeated for each content block with the same usage.
        let id = text(message, "id").unwrap_or("");
        if parent && calls.last().is_none_or(|(last, _)| *last != id) {
            let u = &message["usage"];
            let t = Tokens::from_claude(
                num(u, "input_tokens"),
                num(u, "cache_read_input_tokens"),
                num(u, "cache_creation_input_tokens"),
            );
            calls.push((id, t.total_input));
        }
    }
    usage.final_context_input = calls.last().and_then(|c| c.1);
    usage.parent_model_calls = Some(calls.len() as u64);
    usage.model_fallbacks = Some(
        events
            .iter()
            .filter(|e| text(e, "subtype") == Some("model_fallback"))
            .count() as u64,
    );

    let results: Vec<_> = events
        .iter()
        .filter(|e| text(e, "type") == Some("result"))
        .collect();
    let Some(result) = results.last() else {
        // Repeated output counts are placeholders, so only input has a bound.
        usage.parent_input_at_least = calls.iter().map(|c| c.1).sum();
        usage.parent_model_calls = None;
        usage.model_fallbacks = None;
        usage.final_context_input = None;
        usage
            .notes
            .push("no result event: totals are unknown".into());
        return (usage, reported);
    };
    usage.basis = Basis::Final;
    reported.outcome = text(result, "subtype").map(Into::into);
    reported.is_error = result["is_error"].as_bool();
    usage.cost_estimate_usd = result["total_cost_usd"].as_f64();
    usage.subagents_started = result
        .get("subagent_stats")
        .and_then(|s| num(s, "spawned"))
        .or((spawned_seen > 0).then_some(spawned_seen));

    if results.len() == 1 {
        let u = &result["usage"];
        usage.parent = Tokens {
            output: num(u, "output_tokens"),
            reasoning_output: u
                .get("output_tokens_details")
                .and_then(|d| num(d, "thinking_tokens")),
            ..Tokens::from_claude(
                num(u, "input_tokens"),
                num(u, "cache_read_input_tokens"),
                num(u, "cache_creation_input_tokens"),
            )
        };
    } else {
        usage.notes.push(format!(
            "{} result events: parent usage is ambiguous",
            results.len()
        ));
    }

    if let Some(by_model) = result["modelUsage"].as_object() {
        usage.tree = by_model.values().fold(ZERO, |sum, m| {
            sum.plus(Tokens {
                output: num(m, "outputTokens"),
                reasoning_output: num(m, "thinkingTokens"),
                ..Tokens::from_claude(
                    num(m, "inputTokens"),
                    num(m, "cacheReadInputTokens"),
                    num(m, "cacheCreationInputTokens"),
                )
            })
        });
        models.extend(by_model.keys().cloned());
    }
    let rest = usage.tree.minus(usage.parent);
    if rest
        .fields()
        .iter()
        .zip(usage.tree.fields())
        .zip(usage.parent.fields())
        .any(|((r, t), p)| r.1.is_none() && t.1.is_some() && p.1.is_some())
    {
        usage
            .notes
            .push("the tree total is smaller than the parent's usage".into());
    }
    match usage.subagents_started {
        Some(0) => (usage.delegate, usage.auxiliary) = (ZERO, rest),
        Some(_) => usage.delegate = rest,
        None => {}
    }
    usage.served_models = (!models.is_empty()).then_some(models);
    (usage, reported)
}

fn codex(events: &[Value]) -> (Usage, Reported) {
    let mut usage = Usage::new(Cli::Codex);
    let mut reported = Reported::default();
    let mut turns = Vec::new();
    let mut spawned = BTreeSet::new();
    let mut delegated = false;

    for event in events {
        // A started item counts too, in case the run ends before it completes.
        let item = &event["item"];
        if matches!(
            text(item, "type"),
            Some("collab_tool_call" | "sub_agent_activity")
        ) {
            delegated = true;
            if text(item, "tool") == Some("spawn_agent") {
                spawned.insert(text(item, "id").unwrap_or(""));
            }
        }
        match text(event, "type").unwrap_or("") {
            kind @ ("turn.completed" | "turn.failed") => {
                reported.outcome = Some(kind.into());
                reported.is_error = Some(kind == "turn.failed");
                turns.push(event.get("usage"));
            }
            "error" if reported.is_error.is_none() => reported.is_error = Some(true),
            "item.completed" => {
                let kind = text(item, "type").unwrap_or("unknown");
                if !matches!(kind, "agent_message" | "reasoning" | "sub_agent_activity") {
                    let name = match (kind, text(item, "tool")) {
                        ("mcp_tool_call", Some(tool)) => {
                            format!("mcp__{}__{tool}", text(item, "server").unwrap_or("unknown"))
                        }
                        (_, Some(tool)) => format!("{kind}:{tool}"),
                        _ => kind.into(),
                    };
                    *reported.tool_calls.entry(name).or_default() += 1;
                }
            }
            _ => {}
        }
    }

    match turns.as_slice() {
        [] => usage
            .notes
            .push("no turn.completed event: totals are unknown".into()),
        [Some(u)] => {
            usage.basis = Basis::Final;
            let (input, read, write) = (
                num(u, "input_tokens"),
                num(u, "cached_input_tokens"),
                num(u, "cache_write_input_tokens"),
            );
            usage.parent = Tokens {
                uncached_input: (|| input?.checked_sub(read?)?.checked_sub(write?))(),
                cache_read: read,
                cache_write: write,
                total_input: input,
                output: num(u, "output_tokens"),
                reasoning_output: num(u, "reasoning_output_tokens"),
            };
        }
        [None] => usage.notes.push("the turn ended without usage".into()),
        many => usage
            .notes
            .push(format!("{} turns: parent usage is ambiguous", many.len())),
    }
    if delegated {
        usage.subagents_started = Some(spawned.len() as u64);
        usage
            .notes
            .push("a subagent ran and codex exec does not report its tokens".into());
    } else if usage.basis == Basis::Final {
        usage.subagents_started = Some(0);
        usage.delegate = ZERO;
    }
    (usage, reported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cost_001_unknown_is_contagious() {
        let known = Tokens {
            cache_read: Some(5),
            ..ZERO
        };
        let partial = Tokens {
            cache_read: None,
            ..ZERO
        };
        assert_eq!(known.plus(partial).cache_read, None);
        assert_eq!(known.plus(partial).output, Some(0));
        assert_eq!(
            Tokens::from_claude(Some(1), None, Some(2)).total_input,
            None
        );
    }

    #[test]
    fn exp_cost_001_empty_stream_is_unknown_not_zero() {
        for cli in [Cli::Claude, Cli::Codex] {
            let (usage, reported) = parse(cli, "");
            assert_eq!(usage.basis, Basis::Interrupted);
            assert_eq!(usage.parent, Tokens::default());
            assert_eq!(usage.delegate, Tokens::default());
            assert_eq!(usage.subagents_started, None);
            assert_eq!(reported.outcome, None);
            assert!(usage.unknown.contains(&"parent.total_input".to_string()));
        }
    }
}
