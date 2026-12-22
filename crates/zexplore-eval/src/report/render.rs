//! Turns the metrics into Markdown. The same metrics give the same bytes.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;

use super::{Attempt, Grading, MAX_ATTEMPTS, Metrics, Stage, Window};
use crate::cost::{Cost, Figure, Used};
use crate::ledger::{Kind, MAX_TOKENS};
use crate::usage::{Cli, PerSuccess, per_success};
use crate::{Result, schedule};

/// Stage 2 of the protocol: 72 questions, once in each of four arms.
const BROAD: f64 = 48.0;
const NARROW: f64 = 24.0;
const STAGE_2_RUNS: u64 = 288;

/// Approved for the screen and the pilot together (protocol section 10). The
/// two are counted apart: an unused first start is not one more extra start.
const FIRST_STARTS: u64 = 200;
const EXTRA_STARTS: u64 = 30;

struct Run<'a> {
    attempt: &'a Attempt,
    /// The question and repetition.
    block: &'a str,
    arm: &'a str,
    cli: Cli,
    cost: Cost,
}

struct View<'a> {
    stage: &'a Stage,
    runs: Vec<Run<'a>>,
}

impl<'a> View<'a> {
    fn new(stage: &'a Stage) -> Result<Self> {
        let mut runs = Vec::new();
        for attempt in &stage.attempts {
            let (block, name) = stage.parts(&attempt.run)?;
            let arm = &stage.plan.arms[name];
            let cost = match &attempt.record {
                Some(record) => Used::deserialize(&record["usage"])
                    .map_err(|e| format!("{}: usage: {e}", attempt.id))?
                    .cost(&arm.model, attempt.timed_out()),
                None => Cost::default(),
            };
            runs.push(Run {
                attempt,
                block,
                arm: name,
                cli: arm.cli,
                cost,
            });
        }
        Ok(Self { stage, runs })
    }

    /// Arms in the order the protocol lists them.
    fn arms(&self) -> Vec<&'a str> {
        self.stage.plan.arms.keys().map(String::as_str).collect()
    }

    /// The counted runs of `arm`. After an early stop only blocks with every
    /// run made are used (protocol section 7).
    fn counted(&self, arm: &str) -> Vec<&Run<'a>> {
        let cut: Vec<&str> = match self.stage.stopped_early {
            true => {
                let unmade = self.stage.unmade().into_iter();
                unmade
                    .filter_map(|r| self.stage.parts(r).ok())
                    .map(|(block, _)| block)
                    .collect()
            }
            false => Vec::new(),
        };
        let runs = self.runs.iter();
        runs.filter(|r| r.arm == arm && r.attempt.counted() && !cut.contains(&r.block))
            .collect()
    }

    /// Points of the CLI's weekly limit that went by during the stage.
    fn weekly_rise(&self, cli: Cli) -> Option<Rise> {
        let readings: Vec<&Window> = self
            .runs
            .iter()
            .filter(|r| r.cli == cli)
            .flat_map(|r| r.attempt.windows.iter().filter(|w| w.name == "weekly"))
            .collect();
        let (first, last) = (readings.first()?, readings.last()?);
        let mut rise = 0.0;
        let mut resets = 0;
        let mut before = (first.first, first.resets_at_unix_s);
        for window in &readings {
            let moved = match (before.1, window.resets_at_unix_s) {
                (Some(a), Some(b)) => a.abs_diff(b) > 3600,
                _ => false,
            };
            // A new window counts from zero.
            rise += window.last - if moved { 0.0 } else { before.0 };
            resets += u32::from(moved);
            before = (window.last, window.resets_at_unix_s);
        }
        let mine = self.runs.iter().filter(|r| r.cli == cli);
        Some(Rise {
            from: first.first,
            to: last.last,
            points: rise * 100.0,
            resets,
            tokens: known(mine.map(|r| r.cost.tokens)).value,
        })
    }
}

struct Rise {
    from: f64,
    to: f64,
    points: f64,
    resets: u32,
    /// What is known of the stage's own use in that time.
    tokens: f64,
}

/// Adds what is known. A lower bound if any part is one or is unknown.
fn known(parts: impl Iterator<Item = Option<Figure>>) -> Figure {
    let mut total = Figure {
        value: 0.0,
        at_least: false,
    };
    for part in parts {
        total.value += part.map_or(0.0, |p| p.value);
        total.at_least |= part.is_none_or(|p| p.at_least);
    }
    total
}

/// Thousands separated by commas.
fn count(value: f64) -> String {
    let digits = format!("{value:.0}");
    let mut text = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(c);
    }
    text
}

fn millions(value: f64) -> String {
    format!("{:.1} million", value / 1e6)
}

fn usd(value: f64) -> String {
    format!("${value:.3}")
}

fn show(figure: Option<Figure>, how: fn(f64) -> String) -> String {
    match figure {
        None => "unknown".into(),
        Some(f) if f.at_least => format!("at least {}", how(f.value)),
        Some(f) => how(f.value),
    }
}

/// Median, smallest and largest of the known figures, and how many are not.
fn spread(figures: Vec<Option<Figure>>, how: fn(f64) -> String) -> String {
    let all = figures.len();
    let mut known: Vec<Figure> = figures.into_iter().flatten().collect();
    if known.is_empty() {
        return if all == 0 { "no runs" } else { "unknown" }.into();
    }
    known.sort_by(|a, b| a.value.total_cmp(&b.value));
    let n = known.len();
    let median = (known[(n - 1) / 2].value + known[n / 2].value) / 2.0;
    let mut text = how(median);
    if n > 1 {
        let _ = write!(
            text,
            " ({} to {})",
            how(known[0].value),
            how(known[n - 1].value)
        );
    }
    let bounds = known.iter().filter(|f| f.at_least).count();
    if bounds > 0 {
        let _ = write!(text, "; {bounds} at least");
    }
    if all > n {
        let _ = write!(text, "; {} unknown", all - n);
    }
    text
}

fn each(runs: &[&Run], of: fn(&Cost) -> Option<Figure>, how: fn(f64) -> String) -> String {
    let Some(successes) = runs
        .iter()
        .map(|r| r.attempt.success.map(u64::from))
        .sum::<Option<u64>>()
    else {
        return "not graded".into();
    };
    let used: Vec<_> = runs
        .iter()
        .map(|r| {
            let figure = of(&r.cost);
            let at_least = figure.is_some_and(|f| f.at_least) || r.attempt.timed_out();
            (figure.map(|f| f.value), at_least)
        })
        .collect();
    match per_success(&used, successes) {
        PerSuccess::Is(value) => how(value),
        PerSuccess::AtLeast(value) => format!("at least {}", how(value)),
        PerSuccess::Unknown => "unknown".into(),
        PerSuccess::Undefined => "undefined: nothing succeeded".into(),
    }
}

/// Low, middle and high.
#[derive(Clone, Copy)]
struct Range([f64; 3]);

impl Range {
    fn plus(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }

    fn times(self, by: f64) -> Self {
        Self(self.0.map(|v| v * by))
    }
}

/// What `arm` would use in stage 2: the mean of the question means of each
/// kind, with the smallest and the largest question as the range.
fn stage_2(view: &View, arm: &str) -> Option<(Range, bool)> {
    let mut questions: BTreeMap<(Kind, &str), Vec<f64>> = BTreeMap::new();
    let mut at_least = false;
    for run in view.counted(arm) {
        let tokens = run.cost.tokens?;
        at_least |= tokens.at_least;
        // Drops the repetition.
        let question = run.block.rsplit_once("-r").map_or(run.block, |(q, _)| q);
        let key = (run.attempt.kind, question);
        questions.entry(key).or_default().push(tokens.value);
    }
    let of = |kind: Kind, runs: f64| {
        let means: Vec<f64> = questions
            .iter()
            .filter(|((k, _), _)| *k == kind)
            .map(|(_, v)| v.iter().sum::<f64>() / v.len() as f64)
            .collect();
        let mean = means.iter().sum::<f64>() / means.len() as f64;
        let low = means.iter().copied().reduce(f64::min)?;
        let high = means.iter().copied().reduce(f64::max)?;
        Some(Range([low, mean, high]).times(runs))
    };
    let total = of(Kind::Broad, BROAD)?.plus(of(Kind::Narrow, NARROW)?);
    Some((total, at_least))
}

/// A civil date from Unix milliseconds, in UTC.
fn date(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{:02}", of_year - (153 * m + 2) / 5 + 1)
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn title(name: &str) -> &str {
    match name {
        "screen" => "Closed-book screen",
        "pilot" => "Pilot",
        other => other,
    }
}

pub(super) fn report(metrics: &Metrics) -> Result<String> {
    if metrics.schema_version != 1 {
        return Err(format!("unknown schema_version {}", metrics.schema_version));
    }
    let mut views = Vec::new();
    for stage in &metrics.stages {
        // The file could have been changed since it was collected.
        stage.check(metrics.real)?;
        views.push(View::new(stage)?);
    }
    let mut out = String::new();
    write_all(&mut out, metrics, &views).map_err(|e| e.to_string())?;
    Ok(out)
}

fn write_all(out: &mut String, metrics: &Metrics, views: &[View]) -> std::fmt::Result {
    writeln!(out, "# Usage of the screen and the pilot\n")?;
    if !metrics.real {
        writeln!(
            out,
            "**Test doubles stood in for both CLIs. Nothing here is evidence.**\n"
        )?;
    }
    writeln!(
        out,
        "These runs are not baselines and prove nothing about any tool. The protocol excludes \
         them from results. They show what a run uses, so that the project owner can decide on \
         stage 2.\n"
    )?;
    summary(out, metrics, views)?;
    extra_starts(out, views)?;
    estimate(out, metrics, views)?;
    for view in views {
        stage_section(out, view)?;
    }
    // Rule 4 of the Codex limits: no field showing it is not evidence of none.
    let credits = match metrics.credit_falls {
        0 => "Codex does not say whether a run used purchased credits. Credit use is not \
              reported, which does not mean zero."
            .to_string(),
        n => format!(
            "**Codex's credit balance fell between readings ({n} seen).** Whether these runs or \
             other work on the account spent it is unknown."
        ),
    };
    writeln!(
        out,
        "## Limits of these figures\n\n\
         - Cost is at list prices, for comparison. The runs used subscriptions and were not \
         billed this way.\n\
         - {credits}\n\
         - The model that served a Codex run cannot be verified.\n\
         - Weekly limits are shared with other work on the same accounts and are reported in \
         whole points, so a rise can include use that is not ours. Claude Code reports near the \
         start of a run, so its rise leaves out the stage's last run.\n\
         - One host, one effort level and one model for each vendor.\n"
    )?;
    for view in views {
        conditions(out, view)?;
    }
    for view in views {
        every_attempt(out, view)?;
    }
    Ok(())
}

fn summary(out: &mut String, metrics: &Metrics, views: &[View]) -> std::fmt::Result {
    writeln!(out, "| | Used | Approved |\n| --- | --- | --- |")?;
    let extra: u64 = metrics
        .stages
        .iter()
        .map(|s| s.extra_starts().len() as u64)
        .sum();
    writeln!(
        out,
        "| Planned runs started | {} | {FIRST_STARTS} |\n\
         | Extra starts, listed below | {extra} | {EXTRA_STARTS} |",
        metrics.runs_started.saturating_sub(extra)
    )?;
    let bound = match metrics.unknown_use.len() {
        0 => String::new(),
        n => format!(" and {n} sessions of unknown use"),
    };
    writeln!(
        out,
        "| Tokens, grading included | {}{bound} | {} |",
        count(metrics.tokens as f64),
        count(MAX_TOKENS as f64)
    )?;
    writeln!(
        out,
        "| Of those, grading by the two graders | {} | |",
        count(metrics.grading_tokens as f64)
    )?;
    writeln!(
        out,
        "| Of those, use outside the runner, such as reviews | {} | |",
        count(metrics.external_tokens as f64)
    )?;
    writeln!(
        out,
        "| Of all tokens, estimated for responses that Codex lost | {} | |\n",
        count(metrics.estimated_tokens as f64)
    )?;
    for view in views.iter().filter(|v| v.stage.stopped_early) {
        writeln!(
            out,
            "**The {} was stopped early**, with {} of {} runs not made. Its figures use only \
             blocks in which every run was made.\n",
            view.stage.name,
            view.stage.unmade().len(),
            view.stage.plan.runs.len()
        )?;
    }
    Ok(())
}

/// Why `before` did not settle its run, so that it was started again.
fn why_again(before: &Attempt) -> (&'static str, String) {
    if before.class == "contaminated" {
        ("contaminated", before.problems.join("; "))
    } else if before.void() {
        ("invalid", before.problems.join("; "))
    } else {
        let why = before.abandoned.clone().unwrap_or_default();
        ("block started again", why)
    }
}

fn extra_starts(out: &mut String, views: &[View]) -> std::fmt::Result {
    writeln!(out, "## Extra starts\n")?;
    let all: Vec<_> = views.iter().flat_map(|v| v.stage.extra_starts()).collect();
    if all.is_empty() {
        return writeln!(out, "None: no planned run was started twice.\n");
    }
    writeln!(
        out,
        "Every start of a planned run after its first. A block is started again in full after \
         a stop, so runs that had ended well are made again too.\n"
    )?;
    let of = |kind: &str| all.iter().filter(|(_, b)| why_again(b).0 == kind).count();
    writeln!(
        out,
        "| Reason | Extra starts |\n| --- | --- |\n\
         | The run was invalid | {} |\n\
         | The run was contaminated | {} |\n\
         | Its block was started again | {} |\n",
        of("invalid"),
        of("contaminated"),
        of("block started again")
    )?;
    writeln!(
        out,
        "| Extra start | Instead of | Reason | Detail |\n| --- | --- | --- | --- |"
    )?;
    for (attempt, before) in all {
        let (reason, detail) = why_again(before);
        let detail = cell(&detail);
        writeln!(
            out,
            "| {} | {} | {reason} | {detail} |",
            attempt.id, before.id
        )?;
    }
    writeln!(out)
}

fn estimate(out: &mut String, metrics: &Metrics, views: &[View]) -> std::fmt::Result {
    writeln!(out, "## Estimate for stage 2\n")?;
    let Some(pilot) = views.iter().find(|v| v.stage.name == "pilot") else {
        return writeln!(out, "None: the pilot has not run.\n");
    };
    let questions = |kind: Kind| {
        let runs = pilot.runs.iter().filter(|r| r.attempt.kind == kind);
        let mut names: Vec<_> = runs
            .map(|r| r.block.rsplit_once("-r").map_or(r.block, |(q, _)| q))
            .collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    };
    writeln!(
        out,
        "Stage 2 has {STAGE_2_RUNS} runs: 48 broad and 24 narrow questions, once in each arm.\n\n\
         | Arm | Lowest | Middle | Highest |\n| --- | --- | --- | --- |"
    )?;
    let mut by_cli: BTreeMap<&str, Range> = BTreeMap::new();
    let mut complete = true;
    let mut bounds = false;
    for arm in pilot.arms() {
        let Some((range, at_least)) = stage_2(pilot, arm) else {
            complete = false;
            writeln!(out, "| {arm} | unknown | unknown | unknown |")?;
            continue;
        };
        bounds |= at_least;
        let cli = pilot.stage.plan.arms[arm].cli.name();
        let sum = by_cli.entry(cli).or_insert(Range([0.0; 3]));
        *sum = sum.plus(range);
        let mark = if at_least { " or more" } else { "" };
        let [low, middle, high] = range.0.map(|v| millions(v) + mark);
        writeln!(out, "| {arm} | {low} | {middle} | {high} |")?;
    }
    if !complete {
        writeln!(
            out,
            "\nThere is no total, because at least one arm is unknown.\n"
        )?;
        return Ok(());
    }
    let runs = by_cli.values().fold(Range([0.0; 3]), |a, b| a.plus(*b));

    // Attempts that had to be repeated, as a share of what counted.
    let tokens = |counted: bool| {
        let some = pilot
            .runs
            .iter()
            .filter(move |r| r.attempt.counted() == counted);
        known(some.map(|r| r.cost.tokens))
    };
    let (void, counted) = (tokens(false), tokens(true));
    let again = runs.times(void.value / counted.value.max(1.0));
    let row = |out: &mut String, name: &str, range: Option<Range>, more: bool| match range {
        Some(range) => {
            let mark = if more { " or more" } else { "" };
            let [low, middle, high] = range.0.map(|v| millions(v) + mark);
            writeln!(out, "| {name} | {low} | {middle} | {high} |")
        }
        None => writeln!(out, "| {name} | unknown | unknown | unknown |"),
    };
    row(
        out,
        "Repeats and blocks started again, at the pilot's rate",
        Some(again),
        void.at_least,
    )?;
    let answers = views
        .iter()
        .flat_map(|v| &v.runs)
        .filter(|r| r.attempt.class == "completed" && r.attempt.success.is_some())
        .count();
    let graded = metrics.grading_tokens + metrics.external_tokens;
    let grading = (answers > 0 && graded > 0).then(|| {
        let each = graded as f64 / answers as f64;
        Range([each; 3]).times(STAGE_2_RUNS as f64)
    });
    let ungraded = !metrics.unknown_use.is_empty();
    row(
        out,
        "Grading, at this rate for each answer",
        grading,
        ungraded,
    )?;
    let total = grading.map(|g| runs.plus(again).plus(g));
    row(out, "**Total**", total, bounds || void.at_least || ungraded)?;

    writeln!(out, "\nWhat this rests on:\n")?;
    let (broad, narrow) = (questions(Kind::Broad), questions(Kind::Narrow));
    writeln!(
        out,
        "- **Few questions.** The pilot has {broad} broad and {narrow} narrow. The range runs \
         from the cheapest question of each kind to the dearest. It is not a confidence \
         interval, and stage 2 can fall outside it."
    )?;
    writeln!(
        out,
        "- **No absent-symbol question.** Stage 2 has 12, counted here like the other narrow \
         questions."
    )?;
    if bounds {
        writeln!(
            out,
            "- **Stopped runs.** An arm marked \"or more\" has a run that was stopped, so its \
             recorded use is a lower bound."
        )?;
    }
    writeln!(
        out,
        "\nShare of a weekly limit, if the limit moves with tokens as it did in the pilot:\n\n\
         | CLI | Pilot's rise | Stage 2, grading left out |\n| --- | --- | --- |"
    )?;
    for (cli, range) in by_cli {
        let of = if cli == "claude" {
            Cli::Claude
        } else {
            Cli::Codex
        };
        let rise = pilot.weekly_rise(of);
        let share = match &rise {
            Some(Rise { points, tokens, .. }) if *tokens > 0.0 => {
                let at = |points: f64, needs: f64| points.max(0.0) / tokens * needs;
                format!(
                    "{:.0}% to {:.0}% of one week",
                    at(points - 1.0, range.0[0]),
                    at(points + 1.0, range.0[2])
                )
            }
            _ => "unknown".into(),
        };
        let seen = rise.map_or("not reported".into(), |r| format!("{:.0} points", r.points));
        writeln!(out, "| {cli} | {seen} | {share} |")?;
    }
    writeln!(out)
}

fn stage_section(out: &mut String, view: &View) -> std::fmt::Result {
    let stage = view.stage;
    writeln!(out, "## {}\n", title(&stage.name))?;
    writeln!(
        out,
        "Median for each run, with the smallest and largest.\n\n\
         | Arm | Counted runs | Tokens | Frontier input tokens | Normalized cost |\n\
         | --- | --- | --- | --- | --- |"
    )?;
    for arm in view.arms() {
        let runs = view.counted(arm);
        let of = |f: fn(&Cost) -> Option<Figure>| runs.iter().map(|r| f(&r.cost)).collect();
        writeln!(
            out,
            "| {arm} | {} | {} | {} | {} |",
            runs.len(),
            spread(of(|c| c.tokens), count),
            spread(of(|c| c.fit), count),
            spread(of(|c| c.normalized_usd), usd),
        )?;
    }
    writeln!(
        out,
        "\n| Arm | Successes | Frontier input tokens for each success | Normalized cost for \
         each success |\n| --- | --- | --- | --- |"
    )?;
    for arm in view.arms() {
        let runs = view.counted(arm);
        let successes: Option<usize> = runs
            .iter()
            .map(|r| r.attempt.success.map(usize::from))
            .sum();
        let successes = match (stage.grading, successes) {
            (Grading::Graded, Some(n)) => format!("{n} of {}", runs.len()),
            _ => "not graded".into(),
        };
        writeln!(
            out,
            "| {arm} | {successes} | {} | {} |",
            each(&runs, |c| c.fit, count),
            each(&runs, |c| c.normalized_usd, usd)
        )?;
    }
    if stage.grading == Grading::Regrade {
        writeln!(
            out,
            "\nThe 10% check of the grades failed, so this stage has none until it is graded again."
        )?;
    }

    writeln!(
        out,
        "\n| Weekly limit | First reading | Last reading | Rise | Resets between |\n\
         | --- | --- | --- | --- | --- |"
    )?;
    for cli in [Cli::Claude, Cli::Codex] {
        match view.weekly_rise(cli) {
            Some(rise) => writeln!(
                out,
                "| {} | {:.0}% | {:.0}% | {:.0} points | {} |",
                cli.name(),
                rise.from * 100.0,
                rise.to * 100.0,
                rise.points,
                rise.resets
            )?,
            None => writeln!(out, "| {} | not reported | | | |", cli.name())?,
        }
    }

    writeln!(out, "\n### Attempts that do not count\n")?;
    let void: Vec<_> = view.runs.iter().filter(|r| !r.attempt.counted()).collect();
    if void.is_empty() && stage.unhealthy.is_empty() {
        writeln!(out, "None.\n")?;
    } else {
        writeln!(
            out,
            "| Attempt | Arm | Class | Cause | Tokens |\n| --- | --- | --- | --- | --- |"
        )?;
        for run in void {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                run.attempt.id,
                run.arm,
                run.attempt.class,
                cell(&causes(run.attempt)),
                show(run.cost.tokens, count)
            )?;
        }
        for id in &stage.unhealthy {
            writeln!(
                out,
                "| {id} | | did not start | the added tool failed its check | 0 |"
            )?;
        }
        writeln!(out)?;
    }
    deviations(out, view)
}

/// Everything that kept an attempt from counting.
fn causes(attempt: &Attempt) -> String {
    let block = attempt.abandoned.iter();
    let block = block.map(|why| format!("its block was started again: {why}"));
    let all: Vec<_> = attempt.problems.iter().cloned().chain(block).collect();
    all.join("; ")
}

fn deviations(out: &mut String, view: &View) -> std::fmt::Result {
    let mut notes = Vec::new();
    let names = |of: &dyn Fn(&Run) -> bool| -> Vec<&str> {
        let some = view.runs.iter().filter(|r| of(r));
        some.map(|r| r.attempt.id.as_str()).collect()
    };
    let missing: Vec<&str> = view
        .stage
        .plan
        .runs
        .iter()
        .map(String::as_str)
        .filter(|run| {
            let mut mine = view.stage.attempts.iter().filter(|a| a.run == *run);
            view.stage.voids(run) >= MAX_ATTEMPTS && !mine.any(Attempt::counted)
        })
        .collect();
    if !missing.is_empty() {
        notes.push(format!(
            "**Missing after {MAX_ATTEMPTS} attempts:** {}.",
            missing.join(", ")
        ));
    }
    let unsplit = names(&|r| r.attempt.counted() && r.cost.split_missing);
    if !unsplit.is_empty() {
        notes.push(format!(
            "**Cache writes without their kind, priced at the higher rate:** {}.",
            unsplit.join(", ")
        ));
    }
    if notes.is_empty() {
        return Ok(());
    }
    writeln!(out, "### Deviations and gaps\n")?;
    for note in notes {
        writeln!(out, "- {note}")?;
    }
    writeln!(out)
}

fn conditions(out: &mut String, view: &View) -> std::fmt::Result {
    let stage = view.stage;
    let plan = &stage.plan;
    let none = || "none".to_string();
    writeln!(out, "## Conditions of the {}\n", stage.name)?;
    writeln!(out, "| | |\n| --- | --- |")?;
    writeln!(out, "| Protocol commit | `{}` |", plan.protocol_commit)?;
    let digest = |d: &Option<String>| d.clone().map_or_else(none, |d| format!("`{d}`"));
    writeln!(out, "| Corpus digest | {} |", digest(&plan.corpus_sha256))?;
    let selection = digest(&plan.selection_sha256);
    writeln!(out, "| Selection digest | {selection} |")?;
    writeln!(out, "| Plan digest | `{}` |", stage.plan_sha256)?;
    writeln!(out, "| Order seed | {} |", plan.seed)?;
    let records = || view.runs.iter().filter_map(|r| r.attempt.record.as_ref());
    let mut hosts: Vec<String> = records()
        .filter(|r| r["host"].is_object())
        .map(|r| {
            let of = |f: &str| r["host"][f].as_str().unwrap_or("unknown").to_string();
            format!("{} {}", of("os"), of("arch"))
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    writeln!(out, "| Host | {} |", hosts.join(", "))?;
    let started = || records().filter_map(|r| r["started_unix_ms"].as_u64());
    if let (Some(first), Some(last)) = (started().min(), started().max()) {
        writeln!(out, "| Dates, UTC | {} to {} |", date(first), date(last))?;
    }
    writeln!(
        out,
        "\n| Arm | CLI | Program digest | Model | Effort | Added tool |\n\
         | --- | --- | --- | --- | --- | --- |"
    )?;
    for (name, arm) in &plan.arms {
        let tool = arm.tool.as_ref().map_or_else(none, |t| {
            let version = t.version.as_deref().unwrap_or("version not stated");
            let digest = plan.tools.get(&t.package).map_or("unknown", String::as_str);
            format!("{} {version}, `{digest}`", t.package)
        });
        let tool = match schedule::SCREEN.iter().any(|(closed, _)| closed == name) {
            true => "no tools and no files".into(),
            false => tool,
        };
        let binary = plan.binaries.get(arm.cli.name());
        writeln!(
            out,
            "| {name} | {} {} | `{}` | {} | {} | {tool} |",
            arm.cli.name(),
            arm.cli_version,
            binary.map_or("unknown", String::as_str),
            arm.model,
            arm.effort
        )?;
    }
    writeln!(out)
}

fn every_attempt(out: &mut String, view: &View) -> std::fmt::Result {
    writeln!(
        out,
        "## Every attempt of the {}\n\n\
         | Attempt | Class | Success | Frontier input tokens | Tokens | Observed cost | Normalized cost | Seconds |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- |",
        view.stage.name
    )?;
    for run in &view.runs {
        let success = match run.attempt.success {
            Some(true) => "yes",
            Some(false) => "no",
            None => "",
        };
        let wall = run.attempt.record.as_ref();
        let wall = wall.and_then(|r| r["wall_ms"].as_u64());
        writeln!(
            out,
            "| {} | {} | {success} | {} | {} | {} | {} | {} |",
            run.attempt.id,
            match run.attempt.abandoned {
                Some(_) => format!("{}, block started again", run.attempt.class),
                None => run.attempt.class.clone(),
            },
            show(run.cost.fit, count),
            show(run.cost.tokens, count),
            show(run.cost.observed_usd, usd),
            show(run.cost.normalized_usd, usd),
            wall.map_or("unknown".into(), |ms| format!("{:.0}", ms as f64 / 1000.0)),
        )?;
    }
    writeln!(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cost_001_numbers_and_dates_read_as_written() {
        assert_eq!(count(0.0), "0");
        assert_eq!(count(999.0), "999");
        assert_eq!(count(1_234_567.0), "1,234,567");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_797_975_853_457), "2026-12-22");
        assert_eq!(date(1_835_395_200_000), "2028-02-29");
        assert_eq!(cell("a|b\nc"), "a\\|b c");
    }
}
