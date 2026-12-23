//! Turns the metrics into Markdown. The same metrics give the same bytes.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;

use super::starts::{Reading, Start};
use super::{Attempt, Grading, MAX_ATTEMPTS, Metrics, Stage, Window, began_anew};
use crate::cost::{Cost, Figure, Used};
use crate::ledger::{EXTRA_STARTS, Kind, MAX_TOKENS, PLANNED_RUNS};
use crate::usage::{Cli, PerSuccess, per_success};
use crate::{Result, schedule};

/// Stage 2 of the protocol: 72 questions, once in each of four arms.
const BROAD: f64 = 48.0;
const NARROW: f64 = 24.0;
const STAGE_2_RUNS: u64 = 288;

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
    /// Blocks an early stop left incomplete. Nothing in them is analysed
    /// (protocol section 7), but the budget counts them.
    cut: Vec<&'a str>,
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
        let cut = match stage.stopped_early {
            true => {
                let unmade = stage.unmade().into_iter();
                let blocks = unmade.map(|run| stage.parts(run).map(|(block, _)| block));
                blocks.collect::<Result<_>>()?
            }
            false => Vec::new(),
        };
        Ok(Self { stage, runs, cut })
    }

    /// Arms in the order the protocol lists them.
    fn arms(&self) -> Vec<&'a str> {
        self.stage.plan.arms.keys().map(String::as_str).collect()
    }

    /// The attempts in blocks that are analysed.
    fn eligible(&self) -> impl Iterator<Item = &Run<'a>> {
        self.runs.iter().filter(|r| !self.cut.contains(&r.block))
    }

    /// The runs of `arm` that are analysed.
    fn counted(&self, arm: &str) -> Vec<&Run<'a>> {
        self.eligible()
            .filter(|r| r.arm == arm && r.attempt.counted())
            .collect()
    }

    /// Points of the CLI's weekly limit that went by during the stage.
    fn weekly_rise(&self, cli: Cli) -> Option<Rise> {
        let mine: Vec<&Run> = self.runs.iter().filter(|r| r.cli == cli).collect();
        let weekly = |r: &Run<'a>| -> Vec<&'a Window> {
            let all = r.attempt.windows.iter();
            all.filter(|w| w.name == "weekly").collect()
        };
        let readings: Vec<&Window> = mine.iter().flat_map(|r| weekly(r)).collect();
        let (first, last) = (readings.first()?, readings.last()?);
        let mut rise = 0.0;
        let mut resets = 0;
        let mut fell = false;
        let mut before = (first.first, first.resets_at_unix_s);
        for window in &readings {
            let reset = began_anew(before.1, window.resets_at_unix_s);
            // A new window counts from zero.
            rise += window.last - if reset { 0.0 } else { before.0 };
            resets += u32::from(reset);
            fell |= (!reset && window.first < before.0) || window.last < window.first;
            before = (window.last, window.resets_at_unix_s);
        }
        // Claude Code gives its reading near the start of a run, so what the
        // last run used is not in the rise.
        let within = match cli {
            Cli::Claude => &mine[..mine.len() - 1],
            Cli::Codex => &mine[..],
        };
        let used = Sum::of(within.iter().map(|r| r.cost.tokens));
        let covered = mine.iter().all(|r| !weekly(r).is_empty());
        Some(Rise {
            from: first.first,
            to: last.last,
            points: (!fell).then_some(rise * 100.0),
            resets,
            tokens: used
                .exact()
                .filter(|t| *t > 0.0 && covered && resets == 0 && !fell),
        })
    }
}

struct Rise {
    from: f64,
    to: f64,
    /// None if a reading was lower than the one before without a reset. After
    /// a reset it is a lower bound: use just before the reset was not seen.
    points: Option<f64>,
    resets: u32,
    /// The stage's own use in that time, if the rise can be set against it:
    /// all of it is known exactly, every run gave a reading, and none was
    /// lost to a reset.
    tokens: Option<f64>,
}

impl Rise {
    fn shown(&self) -> String {
        match self.points {
            None => "unknown: a reading fell".into(),
            Some(points) if self.resets > 0 => format!("at least {points:.0} points"),
            Some(points) => format!("{points:.0} points"),
        }
    }
}

/// A sum that keeps apart what is known and how much is not.
#[derive(Default)]
struct Sum {
    known: f64,
    at_least: bool,
    unknown: usize,
}

impl Sum {
    fn of(parts: impl Iterator<Item = Option<Figure>>) -> Self {
        let mut sum = Self::default();
        for part in parts {
            sum.known += part.map_or(0.0, |p| p.value);
            sum.at_least |= part.is_some_and(|p| p.at_least);
            sum.unknown += usize::from(part.is_none());
        }
        sum
    }

    /// Unknown as soon as one part is.
    fn total(&self) -> Option<Figure> {
        (self.unknown == 0).then_some(Figure {
            value: self.known,
            at_least: self.at_least,
        })
    }

    /// The total if it is no bound, as a denominator has to be.
    fn exact(&self) -> Option<f64> {
        self.total().filter(|t| !t.at_least).map(|t| t.value)
    }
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
            (figure.map(|f| f.value), figure.is_some_and(|f| f.at_least))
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

/// What an arm would use in stage 2.
struct Projected {
    range: Range,
    at_least: bool,
    broad: usize,
    narrow: usize,
}

/// The mean of the question means of each kind, with the smallest and the
/// largest question as the range.
fn stage_2(view: &View, arm: &str) -> Option<Projected> {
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
    let count = |kind: Kind| questions.keys().filter(|(k, _)| *k == kind).count();
    Some(Projected {
        range: of(Kind::Broad, BROAD)?.plus(of(Kind::Narrow, NARROW)?),
        at_least,
        broad: count(Kind::Broad),
        narrow: count(Kind::Narrow),
    })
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
    readings(out, &metrics.starts)?;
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
    every_start(out, &metrics.starts)
}

/// Which limit readings the starts relied on, for each CLI, and every start
/// that had no current one.
fn readings(out: &mut String, starts: &[Start]) -> std::fmt::Result {
    writeln!(
        out,
        "## Limit readings before the starts\n\n\
         Codex's limits are read directly before each request. The time of that reading was not \
         recorded, and the runner sets no limit on the time between the two. It only saves the \
         reading in between. Claude Code reports its own limits only \
         while it runs, so a start relies on the last session that did, and other work on the \
         account may have used more since. An age is the most it can be. Grading is included. \
         A person who stops the runner between two blocks, or while it grades, leaves no line in \
         the ledger. If it went on within 5 minutes, that pause is not shown.\n\n\
         | CLI | Starts | Current reading | From before a pause | From before a reset | None | \
         Oldest relied on | Highest relied on |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- |"
    )?;
    for cli in [Cli::Claude, Cli::Codex] {
        let mine: Vec<_> = starts.iter().filter(|s| s.cli == cli).collect();
        let of = |kinds: &[Reading]| mine.iter().filter(|s| kinds.contains(&s.reading)).count();
        // Nothing relies on a limit that was reset since.
        let relied = || mine.iter().filter(|s| !s.limits.is_empty());
        let oldest = match relied().filter_map(|s| s.age_at_most_ms).max() {
            Some(ms) => age(ms),
            None if relied().next().is_some() => {
                "directly before the start, time not recorded".into()
            }
            None => String::new(),
        };
        let highest = relied().flat_map(|s| s.limits.values()).copied();
        let highest = highest.reduce(f64::max);
        writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {oldest} | {} |",
            cli.name(),
            mine.len(),
            of(&[Reading::Own, Reading::Earlier]),
            of(&[Reading::BeforePause]),
            of(&[Reading::BeforeReset]),
            of(&[Reading::None]),
            highest.map_or(String::new(), |h| format!("{:.0}%", h * 100.0)),
        )?;
    }
    let old: Vec<_> = starts
        .iter()
        .filter(|s| !matches!(s.reading, Reading::Own | Reading::Earlier))
        .collect();
    if !old.is_empty() {
        writeln!(
            out,
            "\nThese started without a current reading, so whether the limits allowed it is not \
             known from the ledger. A reading that a person took by hand is not in it.\n"
        )?;
        for start in old {
            writeln!(out, "- {}: {}", start.id, relied_on(start))?;
        }
    }
    writeln!(out)
}

/// The reading behind a start, in words.
fn relied_on(start: &Start) -> String {
    let what = match start.reading {
        Reading::Own => "taken directly before it, time not recorded",
        Reading::Earlier => "from an earlier session",
        Reading::BeforePause => "from before a pause",
        Reading::BeforeReset => "from before a reset, so not used",
        Reading::None => "no reading",
    };
    let aged = start.age_at_most_ms.map(|ms| format!("{} old", age(ms)));
    let reset = start.reset_since.iter();
    let reset = reset.map(|name| format!("the {name} limit was reset since"));
    let all: Vec<_> = [what.to_string()]
        .into_iter()
        .chain(aged)
        .chain(
            start
                .limits
                .iter()
                .map(|(name, used)| format!("{name} {:.0}%", used * 100.0)),
        )
        .chain(reset)
        .collect();
    all.join(", ")
}

/// An upper bound, so it is rounded up.
fn age(ms: u64) -> String {
    match ms.div_ceil(60_000) {
        0 | 1 => "at most 1 minute".into(),
        minutes if minutes < 120 => format!("at most {minutes} minutes"),
        _ => format!("at most {:.1} hours", ms.div_ceil(360_000) as f64 / 10.0),
    }
}

fn every_start(out: &mut String, starts: &[Start]) -> std::fmt::Result {
    writeln!(
        out,
        "## The limit reading of every start\n\n\
         | Start | CLI | Reading |\n| --- | --- | --- |"
    )?;
    for start in starts {
        writeln!(
            out,
            "| {} | {} | {} |",
            start.id,
            start.cli.name(),
            cell(&relied_on(start))
        )?;
    }
    writeln!(out)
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
        "| Planned runs started | {} | {PLANNED_RUNS} |\n\
         | Extra starts, listed below | {extra} | {EXTRA_STARTS} |",
        metrics.runs_started.saturating_sub(extra)
    )?;
    let (runs, graders) = (&metrics.unknown_runs, &metrics.unknown_grading);
    let approved = count(MAX_TOKENS as f64);
    if runs.is_empty() && graders.is_empty() {
        let used = count(metrics.tokens as f64);
        writeln!(out, "| Tokens, grading included | {used} | {approved} |")?;
    } else {
        let bounds: u64 = runs.values().chain(graders.values()).sum();
        writeln!(
            out,
            "| Tokens, grading included | unknown | {approved} |\n\
             | The known part, without all of {} runs and {} grading requests | {} | |",
            runs.len(),
            graders.len(),
            count((metrics.tokens + bounds) as f64)
        )?;
    }
    let grading = match graders.is_empty() {
        true => count(metrics.grading_tokens as f64),
        false => "unknown".into(),
    };
    writeln!(
        out,
        "| Of those, grading by the two graders | {grading} | |"
    )?;
    writeln!(
        out,
        "| Of those, reviews of the grades outside the runner | {} | |\n\
         | Of those, earlier sessions and isolation controls | {} | |",
        count(metrics.review_tokens as f64),
        count(metrics.other_tokens as f64)
    )?;
    if metrics.unclassified > 0 {
        writeln!(
            out,
            "| Of those, charged without saying for what | {} | |",
            count(metrics.unclassified_tokens as f64)
        )?;
    }
    writeln!(
        out,
        "| Of all tokens, estimated for responses that Codex lost | {}{} | |\n",
        if metrics.maybe_estimated > 0 {
            "at least "
        } else {
            ""
        },
        count(metrics.estimated_tokens as f64)
    )?;
    if metrics.maybe_estimated > 0 {
        writeln!(
            out,
            "{} charges from outside the runner do not say whether they were such an estimate.\n",
            metrics.maybe_estimated
        )?;
    }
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
    writeln!(
        out,
        "Stage 2 has {STAGE_2_RUNS} runs: 48 broad and 24 narrow questions, once in each arm.\n\n\
         | Arm | Questions measured | Lowest | Middle | Highest |\n\
         | --- | --- | --- | --- | --- |"
    )?;
    // What the CLI's arms would use, and whether that is a lower bound.
    let mut by_cli: BTreeMap<&str, (Range, bool)> = BTreeMap::new();
    let mut complete = true;
    let mut bounds = false;
    for arm in pilot.arms() {
        let Some(projected) = stage_2(pilot, arm) else {
            complete = false;
            writeln!(out, "| {arm} | | unknown | unknown | unknown |")?;
            continue;
        };
        let Projected {
            range,
            at_least,
            broad,
            narrow,
        } = projected;
        bounds |= at_least;
        let cli = pilot.stage.plan.arms[arm].cli.name();
        let (sum, bound) = by_cli.entry(cli).or_insert((Range([0.0; 3]), false));
        *sum = sum.plus(range);
        *bound |= at_least;
        let mark = if at_least { " or more" } else { "" };
        let [low, middle, high] = range.0.map(|v| millions(v) + mark);
        let from = format!("{broad} broad, {narrow} narrow");
        writeln!(out, "| {arm} | {from} | {low} | {middle} | {high} |")?;
    }
    let runs = by_cli.values().fold(Range([0.0; 3]), |a, b| a.plus(b.0));
    let row = |out: &mut String, name: &str, range: Option<Range>, more: bool| match range {
        Some(range) => {
            let mark = if more { " or more" } else { "" };
            let [low, middle, high] = range.0.map(|v| millions(v) + mark);
            writeln!(out, "| {name} | | {low} | {middle} | {high} |")
        }
        None => writeln!(out, "| {name} | | unknown | unknown | unknown |"),
    };
    if !complete {
        row(out, "Known part: the other arms", Some(runs), bounds)?;
        writeln!(
            out,
            "\nThere is no total, because at least one arm is unknown.\n"
        )?;
        return Ok(());
    }

    // Attempts that had to be repeated, as a share of what counted, in the
    // blocks that the arms' figures are from.
    let tokens = |counted: bool| {
        let some = pilot
            .eligible()
            .filter(move |r| r.attempt.counted() == counted);
        Sum::of(some.map(|r| r.cost.tokens))
    };
    let void = tokens(false);
    let rate = match (void.total(), tokens(true).exact()) {
        // None were repeated, so no denominator is needed.
        (Some(void), _) if void.value == 0.0 && !void.at_least => Some(0.0),
        (Some(void), Some(counted)) if counted > 0.0 => Some(void.value / counted),
        _ => None,
    };
    let again = rate.map(|rate| runs.times(rate));
    row(
        out,
        "Repeats and blocks started again, at the pilot's rate",
        again,
        void.at_least,
    )?;
    // Every graded answer, those of incomplete blocks included: the graders'
    // use covers them too and cannot be split.
    let answers = views
        .iter()
        .flat_map(|v| &v.runs)
        .filter(|r| r.attempt.class == "completed" && r.attempt.success.is_some())
        .count();
    let all_graded = views.iter().all(|v| v.stage.grading == Grading::Graded);
    let graded = metrics.grading_tokens + metrics.review_tokens;
    let all_known = metrics.unknown_grading.is_empty() && metrics.unclassified == 0;
    let usable = all_graded && answers > 0 && graded > 0 && all_known;
    let grading = usable.then(|| {
        let each = graded as f64 / answers as f64;
        Range([each; 3]).times(STAGE_2_RUNS as f64)
    });
    row(out, "Grading, at this rate for each answer", grading, false)?;
    let more = bounds || void.at_least;
    match again.zip(grading) {
        Some((again, grading)) => {
            row(out, "**Total**", Some(runs.plus(again).plus(grading)), more)?;
        }
        None => {
            let parts = [again, grading].into_iter().flatten();
            let known = parts.fold(runs, Range::plus);
            row(out, "**Total**", None, false)?;
            let more = bounds || (again.is_some() && void.at_least);
            row(out, "Known part of the total", Some(known), more)?;
        }
    }

    writeln!(out, "\nWhat this rests on:\n")?;
    if again.is_none() {
        writeln!(
            out,
            "- **Repeats are unknown.** The attempts that did not count used at least {} tokens, \
             and {} of them recorded nothing. A rate also needs the exact use of the runs that \
             counted.",
            count(void.known),
            void.unknown
        )?;
    }
    if !all_known {
        writeln!(
            out,
            "- **Grading is unknown.** {} grading requests did not record their use, and {} \
             charges do not say whether they were for grading. The rest took {} tokens for \
             {answers} answers.",
            metrics.unknown_grading.len(),
            metrics.unclassified,
            count(graded as f64)
        )?;
    }
    writeln!(
        out,
        "- **Few questions.** The range runs from the cheapest question of each kind to the \
         dearest. It is not a confidence interval, and stage 2 can fall outside it."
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
    for (cli, (range, bound)) in by_cli {
        let of = if cli == "claude" {
            Cli::Claude
        } else {
            Cli::Codex
        };
        let rise = pilot.weekly_rise(of);
        let share = match &rise {
            Some(Rise {
                points: Some(points),
                tokens: Some(tokens),
                ..
            }) => {
                let at = |points: f64, needs: f64| points.max(0.0) / tokens * needs;
                let low = at(points - 1.0, range.0[0]);
                match bound {
                    // The last run is not in the rise, but it is in what the
                    // arms need.
                    true => format!("at least {low:.0}% of one week"),
                    false => format!(
                        "{low:.0}% to {:.0}% of one week",
                        at(points + 1.0, range.0[2])
                    ),
                }
            }
            _ => "unknown".into(),
        };
        let seen = rise.map_or("not reported".into(), |r| r.shown());
        writeln!(out, "| {cli} | {seen} | {share} |")?;
    }
    writeln!(
        out,
        "\nEach reading is in whole points, so the range allows for one point either way. The \
         share is unknown if a run gave no reading or no exact use, or if the limit was reset \
         in between. Claude Code's last run is an exception: its reading comes before its use, so \
         without exact use it leaves a share of \"at least\" so much.\n"
    )
}

/// The names of the parts of FIT, and of what is left out of it.
const PARTS: [&str; 6] = [
    "Uncached",
    "Cache read",
    "Cache write",
    "Parent",
    "Delegates",
    "Cheaper delegates, not in FIT",
];

fn parts(cost: &Cost) -> [Option<Figure>; 6] {
    [
        cost.fit_uncached,
        cost.fit_read,
        cost.fit_write,
        cost.fit_parent,
        cost.fit_delegates,
        cost.delegate_input,
    ]
}

/// A row of figures for the parts of FIT.
fn parts_row(out: &mut String, name: &str, figures: [Option<Figure>; 6]) -> std::fmt::Result {
    let shown = figures.map(|f| show(f, count)).join(" | ");
    writeln!(out, "| {name} | {shown} |")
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
    writeln!(
        out,
        "\nWhere the frontier input tokens (FIT) came from, added up over the counted runs. The \
         first three parts add up to FIT, and so do the parent's and the delegates'.\n\n\
         | Arm | {} |\n| ---{} |",
        PARTS.join(" | "),
        " | ---".repeat(PARTS.len())
    )?;
    for arm in view.arms() {
        let runs = view.counted(arm);
        let sums = std::array::from_fn(|i| Sum::of(runs.iter().map(|r| parts(&r.cost)[i])).total());
        parts_row(out, arm, sums)?;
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
                "| {} | {:.0}% | {:.0}% | {} | {} |",
                cli.name(),
                rise.from * 100.0,
                rise.to * 100.0,
                rise.shown(),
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
    writeln!(
        out,
        "\nThe parts of each attempt's frontier input tokens:\n\n| Attempt | {} |\n| ---{} |",
        PARTS.join(" | "),
        " | ---".repeat(PARTS.len())
    )?;
    for run in &view.runs {
        parts_row(out, &run.attempt.id, parts(&run.cost))?;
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
