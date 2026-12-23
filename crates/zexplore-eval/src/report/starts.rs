//! Which limit reading each start relied on (EXP-COST-001).
//!
//! Codex is read directly before every request. Claude Code reports its limits
//! only while it runs, so the runner relies on the last session that did, and
//! other work on the account may have used more since.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::{captured_windows, read_json};
use crate::ledger::{Entry, Kind, Ledger};
use crate::study::DIED;
use crate::usage::Cli;

/// With no session for this long, a reading is from before a pause. A stop by
/// hand between two blocks, or while grading, leaves nothing else in the ledger. It is also how long the protocol lets a
/// Codex reading be used.
const PAUSE_MS: u64 = 5 * 60 * 1000;

/// One session of the screen, the pilot or their grading, as it started.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    pub id: String,
    pub cli: Cli,
    pub reading: Reading,
    /// The fraction used of each limit. One that was reset before the start
    /// is left out.
    pub limits: BTreeMap<String, f64>,
    pub reset_since: Vec<String>,
    /// The most the reading can be old. None if there is no reading, and for
    /// Codex, where the ledger holds the order but no time.
    pub age_at_most_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reading {
    /// Taken for this start, directly before it.
    Own,
    /// From an earlier session, with no pause since.
    Earlier,
    BeforePause,
    /// Every limit in it was reset before the start.
    BeforeReset,
    None,
}

/// What the last Claude session with a report said.
struct Held {
    /// Each limit, with the time of its next reset.
    limits: BTreeMap<String, (f64, Option<u64>)>,
    /// The session's start. It reported later than that.
    since_ms: u64,
    paused: bool,
}

pub(super) fn starts(dir: &Path, ledger: &Ledger) -> Vec<Start> {
    let mut found = Vec::new();
    let mut held: Option<Held> = None;
    let mut own: Option<(&str, BTreeMap<String, f64>)> = None;
    let mut began: BTreeMap<&str, (Cli, u64)> = BTreeMap::new();
    let mut blocks: BTreeSet<&str> = BTreeSet::new();
    let mut last_stage: Option<&str> = None;
    let mut last_end: Option<u64> = None;
    for entry in ledger.entries() {
        // Every entry that shows that the runner stopped, or was started again.
        let mut paused = match entry {
            Entry::End { halt: Some(_), .. }
            // Nothing starts until a person has given a figure.
            | Entry::End { tokens: None, .. }
            | Entry::Reading { halt: Some(_), .. }
            | Entry::Unhealthy { .. }
            | Entry::Exhausted { .. }
            // A person's commands, which the runner's lock keeps out while it runs.
            | Entry::Resolve { .. }
            | Entry::External { .. }
            | Entry::Resume { .. } => true,
            Entry::End { problems, .. } => problems.iter().any(|p| p == DIED),
            // Only a runner that is started again begins a block again.
            Entry::Block { runs } => {
                let new = runs.iter().filter(|run| blocks.insert(run)).count();
                new < runs.len()
            }
            // Each stage, and its grading, is a command of its own.
            Entry::Start { kind, at_ms, .. } => {
                let stage = last_stage.replace(stage(*kind));
                stage.is_some_and(|was| Some(was) != last_stage)
                    || last_end.is_some_and(|end| at_ms.saturating_sub(end) > PAUSE_MS)
            }
            Entry::Open { .. } | Entry::Plan { .. } | Entry::Reading { .. } => false,
        };
        // A reading is only a start's own if nothing at all came in between.
        let before = own.take();
        if let Some((of, _)) = &before {
            // It is followed by its start, or by the block it was taken for.
            // Anything else means that it was refused, which leaves no halt.
            paused |= !matches!(entry, Entry::Block { .. })
                && !matches!(entry, Entry::Start { id, .. } if id == of);
        }
        if let Entry::End { id, limits, .. } = entry
            && let Some((cli, at_ms)) = began.get(id.as_str()).copied()
        {
            let from = dir.join("runs").join(id);
            // Without a record, only the start is known.
            last_end = Some(ended(&from).unwrap_or(at_ms));
            if let (Cli::Claude, Some(highest)) = (cli, limits.highest) {
                held = Some(Held {
                    limits: claude_limits(&from, highest),
                    since_ms: at_ms,
                    paused: false,
                });
            }
        }
        if let Some(held) = &mut held {
            held.paused |= paused;
        }
        match entry {
            Entry::Start { id, cli, at_ms, .. } => {
                found.push(match cli {
                    Cli::Codex => codex(id, before),
                    Cli::Claude => claude(id, *at_ms, held.as_ref()),
                });
                began.insert(id, (*cli, *at_ms));
            }
            Entry::Reading {
                id,
                after: false,
                limits,
                halt: None,
                ..
            } => own = Some((id, codex_limits(&limits.windows))),
            _ => {}
        }
    }
    found
}

fn stage(kind: Kind) -> &'static str {
    match kind {
        Kind::Screen => "screen",
        Kind::Grading => "grading",
        Kind::Broad | Kind::Narrow => "pilot",
    }
}

fn ended(from: &Path) -> Option<u64> {
    let record = read_json(&from.join("record.json")).ok()?;
    Some(record["started_unix_ms"].as_u64()? + record["wall_ms"].as_u64()?)
}

fn codex(id: &str, own: Option<(&str, BTreeMap<String, f64>)>) -> Start {
    let limits = own
        .filter(|(of, limits)| *of == id && !limits.is_empty())
        .map(|(_, limits)| limits);
    Start {
        id: id.into(),
        cli: Cli::Codex,
        reading: if limits.is_some() {
            Reading::Own
        } else {
            Reading::None
        },
        limits: limits.unwrap_or_default(),
        reset_since: Vec::new(),
        age_at_most_ms: None,
    }
}

fn claude(id: &str, at_ms: u64, held: Option<&Held>) -> Start {
    let mut start = Start {
        id: id.into(),
        cli: Cli::Claude,
        reading: Reading::None,
        limits: BTreeMap::new(),
        reset_since: Vec::new(),
        age_at_most_ms: None,
    };
    let Some(held) = held else {
        return start;
    };
    for (name, (used, resets)) in &held.limits {
        if resets.is_some_and(|at| at <= at_ms / 1000) {
            start.reset_since.push(name.clone());
        } else {
            start.limits.insert(name.clone(), *used);
        }
    }
    start.age_at_most_ms = Some(at_ms.saturating_sub(held.since_ms));
    start.reading = match held.paused {
        _ if start.limits.is_empty() => Reading::BeforeReset,
        true => Reading::BeforePause,
        false => Reading::Earlier,
    };
    start
}

/// The ledger's names are `<limit>/<window>`. Those of limits other than the
/// main one are opaque, so only the highest of them is kept.
fn codex_limits(windows: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
    let mut limits = BTreeMap::new();
    for (name, used) in windows {
        let name = name.strip_prefix("codex/").unwrap_or("another limit");
        let highest = limits.entry(name.to_string()).or_insert(*used);
        *highest = highest.max(*used);
    }
    limits
}

/// The limits by name, from the raw output. The runner went by the highest
/// figure in the ledger, so that one is added if no named limit accounts for it.
fn claude_limits(from: &Path, highest: f64) -> BTreeMap<String, (f64, Option<u64>)> {
    let mut limits = BTreeMap::new();
    let mut named = f64::MIN;
    for window in captured_windows(Cli::Claude, from) {
        named = named.max(window.first).max(window.last);
        limits.insert(window.name, (window.last, window.resets_at_unix_s));
    }
    if highest > named {
        limits.insert("another limit".into(), (highest, None));
    }
    limits
}
