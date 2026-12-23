//! The usage report on the screen and the pilot (EXP-COST-001, EXP-EVAL-001).
//!
//! `collect` turns a finished study directory into one file of derived
//! metrics that is safe to commit. `render` turns that file into the report,
//! so anyone can make the report again without the raw transcripts. Both
//! refuse a record that was not made under its stage's plan.
#![cfg(target_os = "linux")]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::arms::Arm;
use crate::ledger::{Charge, Entry, Kind, Ledger};
use crate::study::{DIED, FELL};
use crate::usage::Cli;
use crate::{Result, digest, session};

mod render;
mod starts;

pub const HELP: &str = "\
  report collect <study dir> <out.json> [--stopped-early] [<stage>=<grades.json>...]
      Check every record against its stage's plan and write derived metrics.
      Refuses a stage that still has runs to make, unless --stopped-early.
  report render <metrics.json>
      Print the report as Markdown.";

/// A run is made once and repeated at most twice (protocol section 6).
/// Attempts that ended invalid or contaminated use this up, and no others.
const MAX_ATTEMPTS: usize = 3;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    schema_version: u32,
    /// False when test doubles stood in for the CLIs.
    real: bool,
    runs_started: u64,
    /// Everything the ledger counted, grading and outside use included.
    tokens: u64,
    grading_tokens: u64,
    /// Use outside the runner that helped to grade, such as an agent's review.
    review_tokens: u64,
    /// Earlier sessions and isolation controls, with their estimates. They are
    /// in the budget and say nothing about what grading costs.
    other_tokens: u64,
    /// Charges that may have been for grading, because nobody said. Their ids
    /// can name a session, so only the count is kept.
    unclassified: u64,
    unclassified_tokens: u64,
    /// The part of `tokens` that stands in for responses a CLI lost.
    estimated_tokens: u64,
    /// Charges that may be such an estimate, because nobody said.
    maybe_estimated: u64,
    /// Readings that showed a lower Codex credit balance than the one before.
    credit_falls: u64,
    /// Sessions whose use nobody recorded, with what is known of each as a
    /// lower bound. They are not in `tokens`.
    unknown_runs: BTreeMap<String, u64>,
    unknown_grading: BTreeMap<String, u64>,
    /// Every session, grading included, with the limit reading it relied on.
    starts: Vec<starts::Start>,
    stages: Vec<Stage>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    name: String,
    /// Of the plan as the scheduler made it, prompts included.
    plan_sha256: String,
    plan: Plan,
    stopped_early: bool,
    grading: Grading,
    /// Sessions that did not start because the added tool failed its check.
    unhealthy: Vec<String>,
    attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Grading {
    NotGraded,
    Graded,
    /// The 10% check failed, so there are no grades.
    Regrade,
}

/// What a stage was made from. The scheduler's file also holds the prompt
/// templates, which the plan's digest covers.
#[derive(Debug, Serialize, Deserialize)]
struct Plan {
    seed: u64,
    protocol_commit: String,
    corpus_sha256: Option<String>,
    selection_sha256: Option<String>,
    runs: Vec<String>,
    arms: BTreeMap<String, Arm>,
    binaries: BTreeMap<String, String>,
    tools: BTreeMap<String, String>,
    sources: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    id: String,
    run: String,
    kind: Kind,
    /// Why this attempt's block was started again, if it was. The attempt is
    /// then listed and in the totals, but not graded or analysed.
    abandoned: Option<String>,
    class: String,
    problems: Vec<String>,
    /// None if the run is not counted, or its stage is not graded.
    success: Option<bool>,
    /// The account's limits, which other work shares, in the order seen. One
    /// that began anew is listed again.
    windows: Vec<Window>,
    /// None if the runner died before it wrote one.
    record: Option<Value>,
}

/// One usage limit as a session reported it, first and last until it is reset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    name: String,
    /// Fractions of the limit.
    first: f64,
    last: f64,
    resets_at_unix_s: Option<u64>,
}

impl Attempt {
    fn counted(&self) -> bool {
        self.abandoned.is_none() && !self.void()
    }

    /// Ended with nothing that could count, whatever became of its block.
    fn void(&self) -> bool {
        !matches!(self.class.as_str(), "completed" | "failed" | "timed_out")
    }

    fn timed_out(&self) -> bool {
        self.class == "timed_out"
    }
}

impl Stage {
    /// Splits a run's name, `<stage>-<question>-r<n>-<arm>`.
    fn parts<'a>(&'a self, run: &'a str) -> Result<(&'a str, &'a str)> {
        let of = |arm: &'a String| {
            let block = run.strip_suffix(arm.as_str())?.strip_suffix('-')?;
            Some((block, arm.as_str()))
        };
        let found = self.plan.arms.keys().find_map(of);
        found.ok_or_else(|| format!("{run} names no arm of the {}", self.name))
    }

    /// How many of the attempts allowed at `run` are used up.
    fn voids(&self, run: &str) -> usize {
        let ended = self.attempts.iter().filter(|a| a.run == run && a.void());
        let of_run = |id: &&String| id.rsplit_once(".a").is_some_and(|(r, _)| r == run);
        ended.count() + self.unhealthy.iter().filter(of_run).count()
    }

    /// Every start after a run's first, with the attempt before it. These are
    /// the extra starts of protocol section 10.
    fn extra_starts(&self) -> Vec<(&Attempt, &Attempt)> {
        let mut last = BTreeMap::new();
        let mut extra = Vec::new();
        for attempt in &self.attempts {
            if let Some(before) = last.insert(&attempt.run, attempt) {
                extra.push((attempt, before));
            }
        }
        extra
    }

    /// Runs with neither a counted attempt nor all the attempts allowed.
    fn unmade(&self) -> Vec<&str> {
        let runs = self.plan.runs.iter().map(String::as_str);
        runs.filter(|run| {
            let mut mine = self.attempts.iter().filter(|a| a.run == *run);
            !mine.any(Attempt::counted) && self.voids(run) < MAX_ATTEMPTS
        })
        .collect()
    }

    /// Refuses records that were not made under this plan (EXP-EVAL-001).
    fn check(&self, real: bool) -> Result<()> {
        let mut wrong = Vec::new();
        let planned: BTreeSet<_> = self.plan.runs.iter().collect();
        let mut counted = BTreeSet::new();
        for attempt in &self.attempts {
            let mut say = |why: String| wrong.push(format!("{}: {why}", attempt.id));
            if !planned.contains(&attempt.run) {
                say(format!("{} is not in the plan", attempt.run));
                continue;
            }
            // Nothing is made again once it counts, whatever came of it.
            if counted.contains(&attempt.run) {
                say(format!("{} was already counted", attempt.run));
            }
            if attempt.counted() {
                counted.insert(&attempt.run);
            }
            let Some(record) = &attempt.record else {
                if attempt.counted() {
                    say("a counted run has no record".into());
                }
                continue;
            };
            let (_, name) = self.parts(&attempt.run)?;
            let arm = &self.plan.arms[name];
            let mut expected = vec![
                ("run_id", json!(attempt.id)),
                ("class", json!(attempt.class)),
                ("label", json!(label(real))),
                ("protocol_commit", json!(self.plan.protocol_commit)),
                ("corpus_sha256", json!(self.plan.corpus_sha256)),
                ("selection_sha256", json!(self.plan.selection_sha256)),
                ("cli", json!(arm.cli)),
                // This one decides how the use is priced.
                ("usage/cli", json!(arm.cli)),
                ("requested/model", json!(arm.model)),
                ("requested/effort", json!(arm.effort)),
            ];
            // The closed-book arms have neither tools nor files.
            let closed = attempt.kind == Kind::Screen;
            let tools = if closed { json!([]) } else { json!(arm.tools) };
            expected.push(("requested/tools", tools));
            if closed && attempt.counted() {
                expected.push(("corpus", json!("")));
                expected.push(("tree_sha256", json!(digest::sha256(b""))));
            }
            // A session that never started may lack these.
            let binary = json!(self.plan.binaries.get(arm.cli.name()));
            if attempt.counted() || !record["cli_sha256"].is_null() {
                expected.push(("cli_sha256", binary));
            }
            for (field, want) in expected {
                let found = record.pointer(&format!("/{field}")).unwrap_or(&Value::Null);
                if *found != want {
                    say(format!("{field} is {found}, and the stage has {want}"));
                }
            }
            let corpus = record["corpus"].as_str().unwrap_or_default();
            let planned = json!(self.plan.sources.get(corpus));
            let same = !planned.is_null() && planned == record["tree_sha256"];
            if !closed && attempt.counted() && !same {
                say("its repository is not one of the stage's".into());
            }
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            let (name, wrong) = (&self.name, wrong.join("\n  "));
            Err(format!(
                "the {name} has records of another stage:\n  {wrong}"
            ))
        }
    }
}

pub fn command(args: &[&str]) -> Result<u8> {
    match args {
        ["collect", dir, out, rest @ ..] => {
            let mut early = false;
            let mut grades = BTreeMap::new();
            for arg in rest {
                match arg.split_once('=') {
                    _ if *arg == "--stopped-early" => early = true,
                    Some((stage, file)) => {
                        grades.insert(stage.to_string(), read_json(Path::new(file))?);
                    }
                    None => return Err(format!("unrecognised {arg:?}\n\n{HELP}")),
                }
            }
            let metrics = collect(Path::new(dir), early, &grades)?;
            let mut text = serde_json::to_string_pretty(&metrics).map_err(|e| e.to_string())?;
            text.push('\n');
            refuse_private(&text, Path::new(dir))?;
            std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
            Ok(0)
        }
        ["render", file] => {
            let metrics = Metrics::deserialize(read_json(Path::new(file))?)
                .map_err(|e| format!("{file}: {e}"))?;
            print!("{}", render::report(&metrics)?);
            Ok(0)
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    }
}

/// The label of a study's records. Only test doubles are `smoke`.
fn label(real: bool) -> &'static str {
    if real { "pilot" } else { "smoke" }
}

fn is_real(ledger: &Ledger) -> bool {
    matches!(ledger.entries().first(), Some(Entry::Open { real: true }))
}

fn read_json(path: &Path) -> Result<Value> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| at(&e))?;
    serde_json::from_slice(&bytes).map_err(|e| at(&e))
}

fn collect(dir: &Path, early: bool, grades: &BTreeMap<String, Value>) -> Result<Metrics> {
    let ledger = Ledger::existing(dir)?;
    let mut stages = Vec::new();
    for entry in ledger.entries() {
        if let Entry::Plan { stage, digest, .. } = entry {
            stages.push(stage_of(dir, &ledger, stage, digest, early, grades)?);
        }
    }
    if let Some(name) = grades
        .keys()
        .find(|g| !stages.iter().any(|s| s.name == **g))
    {
        return Err(format!("there are grades for {name:?}, which did not run"));
    }
    let real = is_real(&ledger);
    for stage in &stages {
        stage.check(real)?;
    }
    let grading: BTreeSet<_> = ledger
        .entries()
        .iter()
        .filter_map(|e| match e {
            Entry::Start { id, kind, .. } if !kind.is_run() => Some(id),
            _ => None,
        })
        .collect();
    let (mut grading_tokens, mut credit_falls) = (0, 0);
    let (mut review_tokens, mut other_tokens) = (0, 0);
    let (mut unclassified, mut unclassified_tokens, mut maybe_estimated) = (0, 0, 0);
    let mut started = false;
    for entry in ledger.entries() {
        match entry {
            Entry::End {
                id,
                tokens,
                estimate,
                ..
            } if grading.contains(id) => {
                grading_tokens += tokens.unwrap_or(0) + estimate;
            }
            Entry::Resolve { id, tokens, .. } if grading.contains(id) => grading_tokens += tokens,
            Entry::Start { .. } => started = true,
            Entry::External { tokens, kind, .. } => {
                maybe_estimated += u64::from(kind.is_none());
                match kind {
                    // There was nothing to grade yet, whatever it says.
                    _ if !started => other_tokens += tokens,
                    Some(Charge::Grading) => review_tokens += tokens,
                    Some(Charge::Estimate | Charge::Other) => other_tokens += tokens,
                    None => {
                        unclassified += 1;
                        unclassified_tokens += tokens;
                    }
                }
            }
            Entry::Reading {
                credit: Some(credit),
                ..
            } if credit == FELL => credit_falls += 1,
            _ => {}
        }
    }
    let unknown = |of_graders: bool| {
        let all = ledger.unknown().into_iter();
        all.map(|(id, at_least)| (id.to_string(), at_least))
            .filter(|(id, _)| grading.contains(id) == of_graders)
            .collect()
    };
    Ok(Metrics {
        schema_version: 1,
        real,
        runs_started: ledger.runs_started(),
        tokens: ledger.tokens(),
        grading_tokens,
        review_tokens,
        other_tokens,
        unclassified,
        unclassified_tokens,
        estimated_tokens: ledger.estimated(),
        maybe_estimated,
        credit_falls,
        unknown_runs: unknown(false),
        unknown_grading: unknown(true),
        starts: starts::starts(dir, &ledger),
        stages,
    })
}

fn stage_of(
    dir: &Path,
    ledger: &Ledger,
    name: &str,
    plan_sha256: &str,
    early: bool,
    grades: &BTreeMap<String, Value>,
) -> Result<Stage> {
    let file = format!("{name}-plan.json");
    let plan = read_json(&dir.join(&file))?;
    if digest::sha256(plan.to_string().as_bytes()) != plan_sha256 {
        return Err(format!("{file} is not the plan that the ledger recorded"));
    }
    let plan = Plan::deserialize(plan).map_err(|e| format!("{file}: {e}"))?;
    let mine = |run: &str| run.starts_with(&format!("{name}-"));
    let mut attempts = Vec::new();
    let mut unhealthy = Vec::new();
    for (n, entry) in ledger.entries().iter().enumerate() {
        match entry {
            Entry::Start {
                id, run, kind, cli, ..
            } if kind.is_run() && mine(run) => {
                let abandoned = abandoned(&ledger.entries()[n..], run);
                attempts.push(attempt(dir, ledger, id, run, *kind, *cli, abandoned)?);
            }
            Entry::Unhealthy { id, run, .. } if mine(run) => unhealthy.push(id.clone()),
            _ => {}
        }
    }
    let mut stage = Stage {
        name: name.into(),
        plan_sha256: plan_sha256.into(),
        plan,
        stopped_early: false,
        grading: Grading::NotGraded,
        unhealthy,
        attempts,
    };
    let unmade = stage.unmade().len();
    if unmade > 0 && !early {
        return Err(format!(
            "the {name} still has {unmade} runs to make. The protocol looks at results only \
             after a stage's last run. If it was stopped for good, say --stopped-early"
        ));
    }
    stage.stopped_early = unmade > 0;
    if let Some(grades) = grades.get(name) {
        let real = is_real(ledger);
        grade(&mut stage, grades, real)?;
    }
    Ok(stage)
}

/// Why the block that holds `run` was started again, if it was. `after` is the
/// ledger from an attempt at the run onwards.
fn abandoned(after: &[Entry], run: &str) -> Option<String> {
    let again = |e: &Entry| matches!(e, Entry::Block { runs } if runs.iter().any(|r| r == run));
    let before = &after[..after.iter().position(again)?];
    let mut causes: Vec<String> = Vec::new();
    for entry in before {
        let why = match entry {
            Entry::End { halt: Some(h), .. } | Entry::Reading { halt: Some(h), .. } => {
                h.why.clone()
            }
            Entry::Exhausted { why } => why.clone(),
            Entry::Unhealthy { why, .. } => format!("the added tool failed its check: {why}"),
            Entry::End { problems, .. } if problems.iter().any(|p| p == DIED) => DIED.into(),
            Entry::End {
                id, tokens: None, ..
            } => format!("the token use of {id} was unknown"),
            _ => continue,
        };
        if !causes.contains(&why) {
            causes.push(why);
        }
    }
    // Some stops leave no line, such as a person stopping the runner.
    Some(match causes.is_empty() {
        true => "not recorded".into(),
        false => without_paths(&causes.join("; ")),
    })
}

fn attempt(
    dir: &Path,
    ledger: &Ledger,
    id: &str,
    run: &str,
    kind: Kind,
    cli: Cli,
    abandoned: Option<String>,
) -> Result<Attempt> {
    let end = ledger.entries().iter().find_map(|e| match e {
        Entry::End {
            id: of,
            class,
            problems,
            ..
        } if of == id => Some((class.clone(), problems)),
        _ => None,
    });
    let (class, problems) =
        end.ok_or_else(|| format!("{id} has no end: run the study again to close it"))?;
    let from = dir.join("runs").join(id);
    let record = from.join("record.json");
    let record = record.exists().then(|| read_json(&record)).transpose()?;
    Ok(Attempt {
        id: id.into(),
        run: run.into(),
        kind,
        abandoned,
        class,
        problems: problems.iter().map(|p| without_paths(p)).collect(),
        success: None,
        windows: captured_windows(cli, &from),
        record: record.as_ref().map(publishable),
    })
}

/// The part of a record that the report needs. Arguments, mounts and anything
/// the sandbox saw stay behind.
fn publishable(record: &Value) -> Value {
    let copy = |from: &Value, names: &[&str]| -> Value {
        names
            .iter()
            .map(|n| (n.to_string(), from[*n].clone()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let mut kept = copy(
        record,
        &[
            "label",
            "protocol_commit",
            "run_id",
            "cli",
            "cli_version",
            "cli_sha256",
            "corpus",
            "corpus_sha256",
            "selection_sha256",
            "tree_sha256",
            "host",
            "load_average",
            "started_unix_ms",
            "wall_ms",
            "usage",
            "credential_leaks",
            "class",
        ],
    );
    let requested = [
        "model",
        "effort",
        "tools",
        "codex_sandbox",
        "subagents",
        "timeout_secs",
        "prompt_sha256",
    ];
    kept["requested"] = copy(&record["requested"], &requested);
    kept["exit"] = copy(&record["exit"], &["kind", "code", "signal", "stopped_by"]);
    kept["reported"] = copy(
        &record["reported"],
        &["outcome", "is_error", "error", "tool_calls"],
    );
    kept
}

/// Replaces absolute paths, which can name a person's home directory.
fn without_paths(text: &str) -> String {
    let mut kept = String::new();
    let mut inside = false;
    let mut before = ' ';
    for c in text.chars() {
        let ends = c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';' | ')' | ':');
        if inside && ends {
            inside = false;
        } else if !inside && c == '/' && !before.is_alphanumeric() {
            inside = true;
            kept.push_str("<path>");
        }
        if !inside {
            kept.push(c);
        }
        before = c;
    }
    kept
}

/// A last look at what is about to be written where it can be committed.
fn refuse_private(text: &str, dir: &Path) -> Result<()> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.into());
    let own = [
        Some(dir.display().to_string()),
        std::env::var("HOME").ok().filter(|h| h.len() > 1),
    ];
    let known = ["/home/", "/Users/", "/tmp/", "zxcanary-"].map(String::from);
    for private in own.into_iter().flatten().chain(known) {
        if let Some(line) = text.lines().position(|l| l.contains(&private)) {
            // The value itself is not repeated.
            return Err(format!(
                "line {} of the metrics would hold a local path or an answer-key marker",
                line + 1
            ));
        }
    }
    Ok(())
}

/// The usage limits in the raw output of the session kept in `from`.
fn captured_windows(cli: Cli, from: &Path) -> Vec<Window> {
    let aside = from.join("quarantine");
    let captured = session::captured(if aside.is_dir() { &aside } else { from });
    captured.map_or_else(|_| Vec::new(), |(s, more)| windows(cli, &s, &more))
}

/// Whether a limit was reset between two readings. Its time of reset is not
/// always given to the same second.
fn began_anew(before: Option<u64>, after: Option<u64>) -> bool {
    matches!((before, after), (Some(a), Some(b)) if a.abs_diff(b) > 3600)
}

/// The usage limits a session reported. The names of limits other than the
/// main ones are opaque, so they are not kept.
fn windows(cli: Cli, stream: &str, sessions: &[String]) -> Vec<Window> {
    let mut found: Vec<Window> = Vec::new();
    let mut see = |name: String, used: Option<f64>, resets: Option<u64>| {
        let Some(used) = used else { return };
        match found.iter_mut().rfind(|w| w.name == name) {
            Some(window) if !began_anew(window.resets_at_unix_s, resets) => {
                (window.last, window.resets_at_unix_s) = (used, resets);
            }
            _ => found.push(Window {
                name,
                first: used,
                last: used,
                resets_at_unix_s: resets,
            }),
        }
    };
    let texts = sessions.iter().map(String::as_str).chain([stream]);
    let mut events: Vec<Value> = texts
        .flat_map(str::lines)
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    // Codex writes a file for each delegate, and they overlap in time.
    events.sort_by_cached_key(|e| e["timestamp"].as_str().unwrap_or_default().to_string());
    for event in events {
        match cli {
            Cli::Claude if event["type"] == "rate_limit_event" => {
                let windows = &event["rate_limit_info"]["unifiedWindows"];
                for (name, w) in windows.as_object().into_iter().flatten() {
                    let name = match name.as_str() {
                        "seven_day" => "weekly".into(),
                        "five_hour" => "5-hour".into(),
                        other => other.replace('_', " "),
                    };
                    see(name, w["utilization"].as_f64(), w["resetsAt"].as_u64());
                }
            }
            Cli::Claude => {}
            Cli::Codex => {
                let limits = &event["payload"]["rate_limits"];
                if limits["limit_id"].as_str().is_some_and(|id| id != "codex") {
                    continue;
                }
                for w in [&limits["primary"], &limits["secondary"]] {
                    let name = match w["window_minutes"].as_u64() {
                        Some(10_080) => "weekly".into(),
                        Some(300) => "5-hour".into(),
                        Some(minutes) => format!("{minutes}-minute"),
                        None => "unnamed".into(),
                    };
                    let used = w["used_percent"].as_f64().map(|p| p / 100.0);
                    see(name, used, w["resets_at"].as_u64());
                }
            }
        }
    }
    found
}

/// Puts the final grades on a stage's counted runs.
fn grade(stage: &mut Stage, grades: &Value, real: bool) -> Result<()> {
    let name = stage.name.clone();
    let wrong = |why: String| format!("the grades for the {name}: {why}");
    let plan = &stage.plan;
    for (field, found, want) in [
        ("stage", &grades["stage"], json!(name)),
        ("label", &grades["frozen"]["label"], json!(label(real))),
        (
            "protocol_commit",
            &grades["frozen"]["protocol_commit"],
            json!(plan.protocol_commit),
        ),
        (
            "corpus_sha256",
            &grades["frozen"]["corpus_sha256"],
            json!(plan.corpus_sha256),
        ),
        (
            "selection_sha256",
            &grades["frozen"]["selection_sha256"],
            json!(plan.selection_sha256),
        ),
    ] {
        if *found != want {
            return Err(wrong(format!(
                "{field} is {found}, and the stage has {want}"
            )));
        }
    }
    if grades["check"]["regrade"] == true {
        stage.grading = Grading::Regrade;
        return Ok(());
    }
    let mut success = BTreeMap::new();
    for run in grades["runs"].as_array().into_iter().flatten() {
        let (Some(id), Some(ok)) = (run["run_id"].as_str(), run["success"].as_bool()) else {
            return Err(wrong("a run lacks run_id or success".into()));
        };
        if success.insert(id, ok).is_some() {
            return Err(wrong(format!("{id} has more than one")));
        }
    }
    for attempt in stage.attempts.iter_mut().filter(|a| a.counted()) {
        let given = success.remove(attempt.id.as_str());
        attempt.success = match (attempt.class.as_str(), given) {
            ("completed", None) => return Err(wrong(format!("{} has none", attempt.id))),
            ("completed", Some(ok)) => Some(ok),
            (class, Some(true)) => {
                return Err(wrong(format!("{} is {class} and a success", attempt.id)));
            }
            _ => Some(false),
        };
    }
    if let Some(id) = success.keys().next() {
        return Err(wrong(format!("{id} is not a counted run")));
    }
    stage.grading = Grading::Graded;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cost_001_local_paths_do_not_reach_the_metrics() {
        let text = "could not read \"/home/someone/x y\": and/or (/opt/a:1), see a/b";
        let masked = without_paths(text);
        assert_eq!(
            masked,
            "could not read \"<path> y\": and/or (<path>:1), see a/b"
        );
        let dir = Path::new("/nonexistent/study");
        assert!(refuse_private("a\nin /nonexistent/study/runs", dir).is_err());
        assert!(refuse_private("zxcanary-1", dir).is_err());
        assert!(refuse_private(&masked, dir).is_ok());
    }

    #[test]
    fn exp_cost_001_limits_are_read_as_both_clis_write_them() {
        let event = |used: f64| {
            json!({"type": "rate_limit_event", "rate_limit_info": {"unifiedWindows": {
                "seven_day": {"utilization": used, "resetsAt": 5}},
                "usageScopes": {"others": {"opaque": {"utilization": 0.9}}}}})
        };
        let stream = format!("{}\n{}\n", event(0.6), event(0.7));
        let weekly = |first, last| Window {
            name: "weekly".into(),
            first,
            last,
            resets_at_unix_s: Some(5),
        };
        assert_eq!(windows(Cli::Claude, &stream, &[]), [weekly(0.6, 0.7)]);

        let saved = json!({"type": "event_msg", "payload": {"type": "token_count", "rate_limits": {
            "limit_id": "codex", "secondary": null,
            "primary": {"used_percent": 49.0, "window_minutes": 10080, "resets_at": 5}}}});
        let found = windows(Cli::Codex, "", &[saved.to_string()]);
        assert_eq!(found, [weekly(0.49, 0.49)]);

        // A reset is kept, and a delegate's file does not look like one.
        let at = |time: &str, used: f64, resets: u64| {
            json!({"timestamp": time, "payload": {"rate_limits": {"limit_id": "codex",
                "primary": {"used_percent": used, "window_minutes": 10080, "resets_at": resets}}}})
            .to_string()
        };
        let parent = [at("T1", 78.0, 5), at("T3", 1.0, 604_805)].join("\n");
        let delegate = [at("T2", 79.0, 5), at("T4", 2.0, 604_805)].join("\n");
        let after = Window {
            resets_at_unix_s: Some(604_805),
            ..weekly(0.01, 0.02)
        };
        let found = windows(Cli::Codex, "", &[parent, delegate]);
        assert_eq!(found, [weekly(0.78, 0.79), after]);
    }
}
