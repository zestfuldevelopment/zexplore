//! Usage accounting (EXP-COST-001).
//!
//! `None` means unknown and serialises as `null`. An absent field is never
//! read as zero, and a sum with an unknown part is unknown.
//!
//! Observed with Claude Code 2.1.356 and codex-cli 0.179.0:
//!
//! - Claude `input_tokens` excludes cache reads and writes. Codex
//!   `input_tokens` includes both. `uncached` is comparable.
//! - Claude `result.usage` covers the parent only and `modelUsage` covers the
//!   whole tree. Delegate usage is the difference.
//! - Codex `turn.completed` leaves out subagent tokens. Each thread's session
//!   record has them, one `token_usage_record` per response. Its model is the
//!   requested one, so the model that served a Codex request is unknown.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cli {
    Claude,
    Codex,
}

impl Cli {
    pub fn name(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub uncached: Option<u64>,
    pub cache_read: Option<u64>,
    /// All cache writes. The two lifetimes below split it where reported.
    pub cache_write: Option<u64>,
    pub cache_write_short: Option<u64>,
    pub cache_write_long: Option<u64>,
    /// `uncached + cache_read + cache_write`
    pub input_total: Option<u64>,
    pub output: Option<u64>,
    /// Part of `output`.
    pub reasoning_output: Option<u64>,
}

impl Tokens {
    pub const ZERO: Self = Self::from_fields([Some(0); 8]);

    /// Values in declaration order.
    pub const fn from_fields(v: [Option<u64>; 8]) -> Self {
        Self {
            uncached: v[0],
            cache_read: v[1],
            cache_write: v[2],
            cache_write_short: v[3],
            cache_write_long: v[4],
            input_total: v[5],
            output: v[6],
            reasoning_output: v[7],
        }
    }

    pub fn fields(&self) -> [(&'static str, Option<u64>); 8] {
        [
            ("uncached", self.uncached),
            ("cache_read", self.cache_read),
            ("cache_write", self.cache_write),
            ("cache_write_short", self.cache_write_short),
            ("cache_write_long", self.cache_write_long),
            ("input_total", self.input_total),
            ("output", self.output),
            ("reasoning_output", self.reasoning_output),
        ]
    }

    fn combine(self, other: Self, f: impl Fn(u64, u64) -> Option<u64>) -> Self {
        let (a, b) = (self.fields(), other.fields());
        Self::from_fields(std::array::from_fn(|i| f(a[i].1?, b[i].1?)))
    }

    fn plus(self, other: Self) -> Self {
        self.combine(other, u64::checked_add)
    }

    fn minus(self, other: Self) -> Self {
        self.combine(other, u64::checked_sub)
    }

    fn sum(items: impl IntoIterator<Item = Self>) -> Self {
        items.into_iter().fold(Self::ZERO, Self::plus)
    }

    /// `usage` of a Claude message or result.
    fn claude(u: &Value) -> Self {
        let split = |key: &str| u.get("cache_creation").and_then(|c| num(c, key));
        let details = |key: &str| u.get("output_tokens_details").and_then(|d| num(d, key));
        Self {
            cache_write_short: split("ephemeral_5m_input_tokens"),
            cache_write_long: split("ephemeral_1h_input_tokens"),
            output: num(u, "output_tokens"),
            reasoning_output: details("thinking_tokens"),
            ..Self::disjoint(
                num(u, "input_tokens"),
                num(u, "cache_read_input_tokens"),
                num(u, "cache_creation_input_tokens"),
            )
        }
    }

    /// One `modelUsage` entry.
    fn claude_model(m: &Value) -> Self {
        Self {
            cache_write_short: num(m, "cacheCreationEphemeral5mInputTokens"),
            cache_write_long: num(m, "cacheCreationEphemeral1hInputTokens"),
            output: num(m, "outputTokens"),
            reasoning_output: num(m, "thinkingTokens"),
            ..Self::disjoint(
                num(m, "inputTokens"),
                num(m, "cacheReadInputTokens"),
                num(m, "cacheCreationInputTokens"),
            )
        }
    }

    fn disjoint(uncached: Option<u64>, read: Option<u64>, write: Option<u64>) -> Self {
        Self {
            uncached,
            cache_read: read,
            cache_write: write,
            input_total: (|| uncached?.checked_add(read?)?.checked_add(write?))(),
            ..Self::default()
        }
    }

    /// Codex counts cached tokens inside `input_tokens`.
    fn codex(u: &Value) -> Self {
        let (input, read, write) = (
            num(u, "input_tokens"),
            num(u, "cached_input_tokens"),
            num(u, "cache_write_input_tokens"),
        );
        Self {
            uncached: (|| input?.checked_sub(read?)?.checked_sub(write?))(),
            cache_read: read,
            cache_write: write,
            input_total: input,
            output: num(u, "output_tokens"),
            reasoning_output: num(u, "reasoning_output_tokens"),
            ..Self::default()
        }
    }

    fn input(&self) -> [Option<u64>; 3] {
        [self.uncached, self.cache_read, self.cache_write]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Parent,
    Delegate,
}

/// One model response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub scope: Scope,
    /// Served model for Claude, requested model for Codex.
    pub model: Option<String>,
    pub tokens: Tokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The CLI finished and printed its usage.
    Final,
    /// The CLI printed usage after an interrupt. The request in flight is
    /// missing from it, so every total is a lower bound.
    Aborted,
    /// No final usage. Totals are unknown.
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
    /// Calls the CLI made for itself. Known only for Claude without subagents.
    pub auxiliary: Tokens,
    /// Everything the CLI accounts for, whichever agent used it.
    pub tree: Tokens,
    pub tree_by_model: Option<BTreeMap<String, Tokens>>,
    pub subagents_started: Option<u64>,
    /// Responses in stream order. Claude lists the parent's only, and its
    /// per-response output is a placeholder and so left unknown.
    pub requests: Vec<Request>,
    /// Input seen before an interruption. The true value is at least this.
    pub parent_input_at_least: Option<u64>,
    /// Input side of the parent's last response.
    pub final_context_input: Option<u64>,
    /// Whether the responses add up to the CLI's own totals. None if the run
    /// did not finish or a needed count is missing.
    pub reconciles: Option<bool>,
    pub served_models: Option<BTreeSet<String>>,
    pub model_fallbacks: Option<u64>,
    /// Retries the CLI mentioned. Codex does not mention one after an HTTP
    /// error, so its true number can be higher.
    pub retries_seen: u64,
    /// The CLI's own estimate at list prices. Not a bill.
    pub cost_estimate_usd: Option<f64>,
    /// The session records contradict each other or do not say whose they are.
    #[serde(skip)]
    ambiguous: bool,
    /// Names of the values above that are unknown.
    pub unknown: Vec<String>,
    /// Token fields this CLI never reports. They are null too, but not unknown.
    pub not_applicable: Vec<&'static str>,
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
            tree_by_model: None,
            subagents_started: None,
            requests: Vec::new(),
            parent_input_at_least: None,
            final_context_input: None,
            reconciles: None,
            served_models: None,
            model_fallbacks: None,
            retries_seen: 0,
            cost_estimate_usd: None,
            ambiguous: false,
            unknown: Vec::new(),
            not_applicable: match cli {
                Cli::Claude => vec![],
                Cli::Codex => vec!["cache_write_short", "cache_write_long"],
            },
            notes: Vec::new(),
        }
    }

    fn parent_requests(&self) -> impl DoubleEndedIterator<Item = &Request> {
        self.requests.iter().filter(|r| r.scope == Scope::Parent)
    }

    /// Whether the parent's responses add up to its total and, for Claude, the
    /// whole run covers the parent. None if a count this needs is missing.
    /// Codex has no separate total for the whole run, but its records have to
    /// match every field that it reports for the parent.
    fn add_up(&self) -> Option<bool> {
        let seen = Tokens::sum(self.parent_requests().map(|r| r.tokens));
        let adds_up = seen.input_total? == self.parent.input_total?;
        if self.cli == Cli::Codex {
            let mut fields = seen.fields().into_iter().zip(self.parent.fields());
            return Some(fields.all(|((_, seen), (_, total))| total.is_none() || seen == total));
        }
        let mut covers = true;
        for ((name, tree), (_, parent)) in self.tree.fields().into_iter().zip(self.parent.fields())
        {
            // The CLI may leave these splits out. The totals stand without them.
            let optional = ["cache_write_short", "cache_write_long", "reasoning_output"];
            match (tree, parent) {
                (Some(tree), Some(parent)) => covers &= tree >= parent,
                _ if optional.contains(&name) => {}
                _ => return None,
            }
        }
        Some(adds_up && covers)
    }

    /// Fills in what the parent's responses establish.
    fn finish(mut self) -> Self {
        if self.basis == Basis::Interrupted {
            self.parent_input_at_least = self.parent_requests().map(|r| r.tokens.input_total).sum();
        } else {
            let last = self.parent_requests().next_back().map(|r| r.tokens);
            self.final_context_input = last.and_then(|t| t.input_total);
        }
        if self.basis == Basis::Final {
            self.reconciles = if self.ambiguous {
                Some(false)
            } else {
                self.add_up()
            };
        }
        let mut unknown = Vec::new();
        for (scope, tokens) in [
            ("parent", &self.parent),
            ("delegate", &self.delegate),
            ("auxiliary", &self.auxiliary),
            ("tree", &self.tree),
        ] {
            for (field, value) in tokens.fields() {
                if value.is_none() && !self.not_applicable.contains(&field) {
                    unknown.push(format!("{scope}.{field}"));
                }
            }
        }
        for (name, missing) in [
            ("tree_by_model", self.tree_by_model.is_none()),
            ("subagents_started", self.subagents_started.is_none()),
            ("final_context_input", self.final_context_input.is_none()),
            ("served_models", self.served_models.is_none()),
            ("model_fallbacks", self.model_fallbacks.is_none()),
            ("cost_estimate_usd", self.cost_estimate_usd.is_none()),
        ] {
            if missing {
                unknown.push(name.into());
            }
        }
        self.unknown = unknown;
        self
    }
}

/// How the CLI itself described the end of the session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Reported {
    /// Claude's result subtype, or the last Codex turn event.
    pub outcome: Option<String>,
    pub is_error: Option<bool>,
    /// The CLI's own name for the last error.
    pub error: Option<String>,
    pub tool_calls: BTreeMap<String, u64>,
}

/// `sessions` holds Codex session records, one string per thread. Claude has none.
pub fn parse(cli: Cli, stream: &str, sessions: &[String]) -> (Usage, Reported) {
    let mut unreadable = 0;
    let mut read = |text: &str| -> Vec<Value> {
        let lines = text.lines().filter(|l| !l.trim().is_empty());
        lines
            .filter_map(|l| serde_json::from_str(l).map_err(|_| unreadable += 1).ok())
            .collect()
    };
    let events = read(stream);
    let (mut usage, reported) = match cli {
        Cli::Claude => claude(&events),
        Cli::Codex => {
            let threads: Vec<_> = sessions.iter().map(|s| read(s)).collect();
            codex(&events, &threads)
        }
    };
    if unreadable > 0 {
        usage
            .notes
            .push(format!("{unreadable} lines were not JSON"));
    }
    (usage.finish(), reported)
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
    let mut models = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut spawned_seen = 0;

    for event in events
        .iter()
        .filter(|e| text(e, "type") == Some("assistant"))
    {
        reported.error = text(event, "error").map(Into::into).or(reported.error);
        let message = &event["message"];
        let model = text(message, "model");
        if model == Some("<synthetic>") {
            continue; // Written by the CLI, not a model.
        }
        models.extend(model.map(String::from));
        for block in message["content"].as_array().into_iter().flatten() {
            if text(block, "type") == Some("tool_use") {
                let name = text(block, "name").unwrap_or("unknown");
                *reported.tool_calls.entry(name.into()).or_default() += 1;
                spawned_seen += u64::from(name == "Agent" || name == "Task");
            }
        }
        // One response is repeated for each content block with the same usage.
        let parent = event.get("parent_tool_use_id").is_none_or(Value::is_null);
        if parent && ids.insert(text(message, "id").unwrap_or("")) {
            usage.requests.push(Request {
                scope: Scope::Parent,
                model: model.map(String::from),
                tokens: Tokens {
                    output: None,
                    reasoning_output: None,
                    ..Tokens::claude(&message["usage"])
                },
            });
        }
    }

    usage.retries_seen = events
        .iter()
        .filter(|e| text(e, "subtype") == Some("api_retry"))
        .count() as u64;

    let results: Vec<_> = events
        .iter()
        .filter(|e| text(e, "type") == Some("result"))
        .collect();
    let Some(result) = results.last() else {
        usage
            .notes
            .push("no result event: totals are unknown".into());
        return (usage, reported);
    };
    let aborted = text(result, "terminal_reason").is_some_and(|r| r.starts_with("aborted"));
    usage.basis = if aborted {
        Basis::Aborted
    } else {
        Basis::Final
    };
    if aborted {
        usage
            .notes
            .push("the run was interrupted: usage leaves out the request in flight".into());
    }
    reported.outcome = text(result, "subtype").map(Into::into);
    reported.is_error = result["is_error"].as_bool();
    usage.cost_estimate_usd = result["total_cost_usd"].as_f64();
    usage.model_fallbacks = Some(
        events
            .iter()
            .filter(|e| text(e, "subtype") == Some("model_fallback"))
            .count() as u64,
    );
    usage.subagents_started = result
        .get("subagent_stats")
        .and_then(|s| num(s, "spawned"))
        .or((spawned_seen > 0).then_some(spawned_seen));

    // Input counts on responses are exact, so they show whether several
    // results each cover their own part or repeat a running total.
    let seen = Tokens::sum(usage.requests.iter().map(|r| r.tokens)).input();
    let each: Vec<_> = results
        .iter()
        .map(|r| Tokens::claude(&r["usage"]))
        .collect();
    let (last, sum) = (each[each.len() - 1], Tokens::sum(each.iter().copied()));
    if each.len() == 1 {
        usage.parent = last;
        if last
            .input()
            .iter()
            .zip(seen)
            .any(|(r, s)| r.is_some() && s.is_some() && *r != s)
        {
            usage
                .notes
                .push("the result's input differs from the sum over responses".into());
            if usage.retries_seen > 0 {
                // The CLI counts what a response reported before it broke off.
                let why = "a response that was cut off and retried may be in the result only";
                usage.notes.push(why.into());
            }
        }
    } else if sum.input() == seen {
        usage.parent = sum;
    } else if last.input() == seen {
        usage.parent = last;
    } else {
        usage.notes.push(format!(
            "{} result events do not reconcile: parent usage is unknown",
            each.len()
        ));
    }

    if let Some(by_model) = result["modelUsage"].as_object() {
        let by_model: BTreeMap<_, _> = by_model
            .iter()
            .map(|(name, m)| (name.clone(), Tokens::claude_model(m)))
            .collect();
        usage.tree = Tokens::sum(by_model.values().copied());
        models.extend(by_model.keys().cloned());
        usage.tree_by_model = Some(by_model);
    }
    let rest = usage.tree.minus(usage.parent);
    let known = |t: Tokens| t.fields().map(|f| f.1.is_some());
    let (tree, parent, left) = (known(usage.tree), known(usage.parent), known(rest));
    if (0..left.len()).any(|i| tree[i] && parent[i] && !left[i]) {
        usage
            .notes
            .push("the tree total is smaller than the parent's usage".into());
    }
    match usage.subagents_started {
        Some(0) => (usage.delegate, usage.auxiliary) = (Tokens::ZERO, rest),
        Some(_) => usage.delegate = rest,
        None => {}
    }
    usage.served_models = (!models.is_empty()).then_some(models);
    (usage, reported)
}

fn codex(events: &[Value], threads: &[Vec<Value>]) -> (Usage, Reported) {
    let mut usage = Usage::new(Cli::Codex);
    let mut reported = Reported::default();
    let mut turns = Vec::new();
    let mut spawned = BTreeSet::new();
    let mut delegated = false;

    for event in events {
        // A started item counts too, in case the run ends before it completes.
        let item = &event["item"];
        let kind = text(item, "type").unwrap_or("unknown");
        if matches!(kind, "collab_tool_call" | "sub_agent_activity") {
            delegated = true;
            if text(item, "tool") == Some("spawn_agent") {
                spawned.insert(text(item, "id").unwrap_or(""));
            }
        }
        match text(event, "type").unwrap_or("") {
            end @ ("turn.completed" | "turn.failed") => {
                reported.outcome = Some(end.into());
                reported.is_error = Some(end == "turn.failed");
                turns.push(event.get("usage"));
            }
            "error" if text(event, "message").is_some_and(|m| m.starts_with("Reconnecting...")) => {
                usage.retries_seen += 1;
            }
            "error" if reported.is_error.is_none() => reported.is_error = Some(true),
            "item.completed"
                if !matches!(
                    kind,
                    "agent_message" | "reasoning" | "sub_agent_activity" | "error"
                ) =>
            {
                let name = match (kind, text(item, "tool")) {
                    ("mcp_tool_call", Some(tool)) => {
                        format!("mcp__{}__{tool}", text(item, "server").unwrap_or("unknown"))
                    }
                    (_, Some(tool)) => format!("{kind}:{tool}"),
                    _ => kind.into(),
                };
                *reported.tool_calls.entry(name).or_default() += 1;
            }
            _ => {}
        }
    }

    // A child's file can repeat its parent's history, and a file can be given
    // twice. Each usage record names its own thread, so that decides whose it
    // is, and a response counts once however often it appears.
    let mut seen: BTreeMap<(&str, &str), Tokens> = BTreeMap::new();
    let mut runs = BTreeSet::new();
    let mut children: BTreeMap<&str, bool> = BTreeMap::new(); // Whether each one ended.
    let mut recorded = BTreeSet::new();
    for thread in threads {
        let of_kind = |kind: &'static str| {
            thread
                .iter()
                .filter(move |e| text(e, "type") == Some(kind))
                .map(|e| &e["payload"])
        };
        // The first entry describes the file itself.
        let meta = of_kind("session_meta").next().unwrap_or(&Value::Null);
        if text(meta, "parent_thread_id").is_some() {
            let ended = of_kind("event_msg").any(|m| text(m, "type") == Some("task_complete"));
            *children.entry(text(meta, "id").unwrap_or("")).or_default() |= ended;
        } else {
            // An error can have its own event. Codex 0.179 puts the one that
            // ended the turn on `task_complete`.
            let mut causes = of_kind("event_msg").filter_map(|m| {
                let info = match text(m, "type")? {
                    "error" => &m["codex_error_info"],
                    "task_complete" => &m["error"]["codex_error_info"],
                    _ => return None,
                };
                // A plain name, or an object with the name as its only key.
                let name = info
                    .as_str()
                    .or_else(|| Some(info.as_object()?.keys().next()?.as_str()));
                name.map(String::from)
            });
            reported.error = causes.next_back();
        }
        for record in of_kind("token_usage_record") {
            let id = |key: &str| text(record, key).filter(|id| !id.is_empty());
            let (Some(thread), Some(run), Some(response)) =
                (id("thread_id"), id("session_id"), id("response_id"))
            else {
                usage.ambiguous = true;
                continue;
            };
            runs.insert(run);
            let tokens = Tokens::codex(&record["usage"]);
            if let Some(before) = seen.insert((thread, response), tokens) {
                usage.ambiguous |= before != tokens;
                continue;
            }
            if thread != run {
                recorded.insert(thread);
                children.entry(thread).or_default();
            }
            usage.requests.push(Request {
                scope: if thread == run {
                    Scope::Parent
                } else {
                    Scope::Delegate
                },
                model: text(record, "model").map(String::from),
                tokens,
            });
        }
    }
    usage.ambiguous |= runs.len() > 1;
    if usage.ambiguous {
        let why = "the session records contradict each other or lack an identity";
        usage.notes.push(why.into());
    }
    let children_complete = children
        .iter()
        .all(|(id, ended)| *ended && recorded.contains(id));
    let children = children.len();
    let total = |scope: Scope| {
        let of_scope = usage.requests.iter().filter(|r| r.scope == scope);
        Tokens::sum(of_scope.map(|r| r.tokens))
    };
    let (parent, delegate) = (total(Scope::Parent), total(Scope::Delegate));

    if usage.retries_seen > 0 {
        let why = "a response was retried: Codex does not report the tokens of a lost attempt, so totals may be too low";
        usage.notes.push(why.into());
    }
    match turns.as_slice() {
        [] => usage
            .notes
            .push("no turn.completed event: totals are unknown".into()),
        [Some(u)] => {
            usage.basis = Basis::Final;
            usage.parent = Tokens::codex(u);
            if !threads.is_empty() && parent != usage.parent {
                usage
                    .notes
                    .push("the session record does not add up to turn.completed".into());
            }
        }
        [None] => usage.notes.push("the turn ended without usage".into()),
        many => usage
            .notes
            .push(format!("{} turns: parent usage is ambiguous", many.len())),
    }
    let started = spawned.len().max(children) as u64;
    if usage.basis == Basis::Final {
        if usage.ambiguous {
            // Whose tokens they are is unclear, so the rest stays unknown.
        } else if children > 0 && children as u64 == started && children_complete {
            usage.delegate = delegate;
        } else if !delegated && children == 0 {
            usage.delegate = Tokens::ZERO;
        } else {
            usage
                .notes
                .push("a subagent ran without a complete session record".into());
        }
        usage.tree = usage.parent.plus(usage.delegate);
        // Splitting by model needs a record for every response.
        if !threads.is_empty() && parent == usage.parent && usage.delegate.input_total.is_some() {
            let mut by_model = BTreeMap::new();
            for r in &usage.requests {
                let model = r.model.clone().unwrap_or_else(|| "unknown".into());
                let sum = by_model.entry(model).or_insert(Tokens::ZERO);
                *sum = sum.plus(r.tokens);
            }
            usage.tree_by_model = Some(by_model);
        }
    }
    if usage.basis == Basis::Final || started > 0 {
        usage.subagents_started = Some(started);
    }
    (usage, reported)
}

/// Tokens or cost of all counted runs for each success (protocol section 6).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PerSuccess {
    Is(f64),
    /// A run stopped early, so its use is a lower bound.
    AtLeast(f64),
    /// A run recorded nothing.
    Unknown,
    /// Nothing succeeded. This is neither zero nor infinity.
    Undefined,
}

/// `used` has one entry for each counted run, failures included: what it used,
/// and whether that is only a lower bound.
pub fn per_success(used: &[(Option<f64>, bool)], successes: u64) -> PerSuccess {
    if successes == 0 {
        return PerSuccess::Undefined;
    }
    let Some(total) = used.iter().map(|(value, _)| *value).sum::<Option<f64>>() else {
        return PerSuccess::Unknown;
    };
    let each = total / successes as f64;
    if used.iter().any(|(_, at_least)| *at_least) {
        PerSuccess::AtLeast(each)
    } else {
        PerSuccess::Is(each)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cost_001_unknown_is_contagious() {
        let partial = Tokens {
            cache_read: None,
            ..Tokens::ZERO
        };
        assert_eq!(Tokens::ZERO.plus(partial).cache_read, None);
        assert_eq!(Tokens::ZERO.plus(partial).output, Some(0));
        assert_eq!(Tokens::disjoint(Some(1), None, Some(2)).input_total, None);
    }

    #[test]
    fn exp_cost_001_cost_per_success_is_undefined_without_a_success() {
        let known = [(Some(3.0), false), (Some(1.0), false)];
        assert_eq!(per_success(&known, 0), PerSuccess::Undefined);
        assert_eq!(per_success(&[], 0), PerSuccess::Undefined);
        // The failed run's use counts towards the one success.
        assert_eq!(per_success(&known, 1), PerSuccess::Is(4.0));
        assert_eq!(per_success(&known, 2), PerSuccess::Is(2.0));
        let timed_out = [(Some(3.0), false), (Some(1.0), true)];
        assert_eq!(per_success(&timed_out, 1), PerSuccess::AtLeast(4.0));
        let missing = [(Some(3.0), false), (None, true)];
        assert_eq!(per_success(&missing, 1), PerSuccess::Unknown);
        assert_eq!(per_success(&missing, 0), PerSuccess::Undefined);
    }

    #[test]
    fn exp_cost_001_empty_stream_is_unknown_not_zero() {
        for cli in [Cli::Claude, Cli::Codex] {
            let (usage, reported) = parse(cli, "", &[]);
            assert_eq!(usage.basis, Basis::Interrupted);
            assert_eq!(usage.parent, Tokens::default());
            assert_eq!(usage.delegate, Tokens::default());
            assert_eq!(usage.subagents_started, None);
            assert_eq!(reported.outcome, None);
            assert!(usage.unknown.contains(&"parent.input_total".to_string()));
        }
    }
}
