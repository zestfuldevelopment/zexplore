//! Third reviews, the 10% check and the final grades (protocol 9.3).

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::path::Path;

use super::numpy::{Rng, SEED};
use super::run::{Done, Graded};
use super::stage::{
    Answer, Frozen, GRADERS, Item, Origin, QUALITY, REVIEW, SCREEN, SUPPORT, Set, Table,
};
use super::verdict::{self, Support, Verdict};
use super::{read_json, save_new};
use crate::Result;

/// Which question a reviewer is answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    /// The graders disagreed, or one gave no usable verdict.
    Third,
    /// Part of the 10% sample of answers they agreed on.
    Check,
}

impl Review {
    pub fn folder(self) -> &'static str {
        match self {
            Self::Third => "third",
            Self::Check => "check",
        }
    }
}

/// The recorded 10% sample. Private, because it names the arms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draw {
    pub seed: u32,
    /// By arm: how many answers were agreed on, and the answer IDs drawn.
    pub arms: BTreeMap<String, (usize, Vec<String>)>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Decision {
    reviewer: String,
    verdict: Verdict,
}

/// What a reviewer hands in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    reviewer: String,
    verdicts: Box<RawValue>,
}

fn pair<'a>(graded: &'a [Graded; 2], item: &Item) -> [Option<&'a Verdict>; 2] {
    [0, 1].map(|g| graded[g].verdicts.get(&item.id))
}

fn agreed(graded: &[Graded; 2], item: &Item) -> bool {
    matches!(pair(graded, item), [Some(a), Some(b)] if a.outcome() == b.outcome())
}

fn arm<'a>(table: &Table, answer: &'a Answer) -> Result<&'a str> {
    match &answer.origin {
        // In the screen each model is its own arm.
        Origin::Run { model, .. } if table.stage == SCREEN => Ok(model),
        Origin::Run { arm, .. } => Ok(arm),
        Origin::Planted { .. } => Err("a planted answer has no arm".into()),
    }
}

/// Draws the sample: for each arm, ⌈10%⌉ of its agreed answers by random ID.
pub fn draw(table: &Table, done: &Done) -> Result<Draw> {
    let mut pools: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in table.items(Set::Quality) {
        if agreed(&done.quality, item) {
            let arm = arm(table, table.answer(&item.answer)?)?;
            pools
                .entry(arm.into())
                .or_default()
                .push(item.answer.clone());
        }
    }
    let arms = pools.into_iter().map(|(arm, mut pool)| {
        pool.sort();
        let chosen = Rng::new(SEED).choice(pool.len(), pool.len().div_ceil(10));
        let ids = chosen.into_iter().map(|i| pool[i].clone()).collect();
        (arm, (pool.len(), ids))
    });
    Ok(Draw {
        seed: SEED,
        arms: arms.collect(),
    })
}

/// Items that need a reviewer, sorted by random ID.
pub fn wanted<'a>(table: &'a Table, done: &Done, draw: &Draw, review: Review) -> Vec<&'a Item> {
    let drawn = |i: &Item| {
        i.set == Set::Quality && draw.arms.values().any(|(_, ids)| ids.contains(&i.answer))
    };
    let items = table.items.iter();
    items
        .filter(|i| match (review, i.set) {
            (_, Set::Planted) => false,
            (Review::Check, _) => drawn(i),
            (Review::Third, Set::Quality) => !agreed(&done.quality, i),
            (Review::Third, Set::Support) => !agreed(&done.support, i),
        })
        .collect()
}

/// The page a reviewer gets for one item. It shows no arm, model or run.
pub fn sheet(table: &Table, item: &Item) -> Result<String> {
    let rules = if item.set == Set::Support {
        SUPPORT
    } else {
        QUALITY
    };
    let repository = &table.questions[&item.question].corpus;
    let shown = table.show(item)?;
    Ok(format!(
        "{REVIEW}\nRepository: {repository}\n\n{rules}\n{shown}"
    ))
}

fn decision(dir: &Path, review: Review, item: &Item) -> Result<Option<Decision>> {
    let path = dir.join(review.folder()).join(format!("{}.json", item.id));
    path.exists().then(|| read_json(&path)).transpose()
}

/// Records a reviewer's verdicts. All of them are taken or none.
pub fn decide(
    table: &Table,
    wanted: &[&Item],
    dir: &Path,
    review: Review,
    submission: &str,
) -> Result<usize> {
    let given: Submission =
        serde_json::from_str(submission).map_err(|e| format!("the submission: {e}"))?;
    if given.reviewer.trim().is_empty() {
        return Err("the submission names no reviewer".into());
    }
    let shapes = wanted.iter().map(|i| (i.id.clone(), table.shape(i)));
    let reading = verdict::read(
        Some(&format!("{{\"verdicts\":{}}}", given.verdicts)),
        &shapes.collect(),
    );
    let failures = reading.failures.iter();
    let bad: Vec<_> = failures
        .filter(|(_, f)| **f != verdict::Failure::Missing)
        .map(|(id, f)| format!("{id}: {f:?}"))
        .collect();
    if !bad.is_empty() || reading.extra > 0 || reading.verdicts.is_empty() {
        return Err(format!(
            "nothing was recorded. {} usable, {} for items that need no review. {}",
            reading.verdicts.len(),
            reading.extra,
            bad.join(", ")
        ));
    }
    let dir = dir.join(review.folder());
    let path = |id: &str| dir.join(format!("{id}.json"));
    if let Some(id) = reading.verdicts.keys().find(|id| path(id).exists()) {
        return Err(format!("nothing was recorded. {id} is already decided"));
    }
    let count = reading.verdicts.len();
    for (id, verdict) in reading.verdicts {
        let reviewer = given.reviewer.clone();
        save_new(&path(&id), &Decision { reviewer, verdict })?;
    }
    Ok(count)
}

/// Safe to publish: numbers and IDs, and none of anyone's words.
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub stage: String,
    pub frozen: Frozen,
    pub instructions_sha256: [String; 3],
    pub graders: [GraderReport; 2],
    pub quality: Agreement,
    pub support: Agreement,
    pub check: Check,
    pub third_reviews: usize,
    /// Everyone who decided or checked an item.
    pub reviewers: Vec<String>,
    /// Empty when the stage must be regraded.
    pub arms: BTreeMap<String, Arm>,
    pub runs: Vec<Run>,
}

#[derive(Debug, Serialize)]
pub struct GraderReport {
    pub model: &'static str,
    pub planted_right: usize,
    pub requests: usize,
    /// Evaluation overhead, never charged to an arm. `null` is unknown.
    pub tokens: Option<u64>,
    /// Items without a usable verdict after two retries.
    pub failed: usize,
    pub extra_verdicts: usize,
}

/// Raw agreement and Cohen's kappa over items that both graders decided.
#[derive(Debug, PartialEq, Serialize)]
pub struct Agreement {
    pub items: usize,
    pub both_decided: usize,
    pub agreed: usize,
    pub raw: Option<f64>,
    /// `null` when chance alone would give full agreement.
    pub kappa: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub checked: usize,
    /// Checked answers whose success differs from what the graders agreed.
    /// A difference in single facts does not count.
    pub wrong: usize,
    /// More than 5% were wrong: fix the instructions and regrade the stage.
    pub regrade: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct Arm {
    pub runs: usize,
    pub without_answer: usize,
    pub successes: usize,
    pub without_citation: usize,
    pub citations: usize,
    pub valid_citations: usize,
    pub supports: usize,
    pub partly: usize,
    pub does_not: usize,
    /// Names, usage and timing removed before grading, and matches left in.
    pub removed: usize,
    pub left_in: usize,
}

#[derive(Debug, Serialize)]
pub struct Run {
    pub run_id: String,
    pub question_id: String,
    pub arm: String,
    pub model: String,
    pub success: bool,
    /// Share of the required facts stated. By convention this is the mean of
    /// the two graders' shares where they agreed on success, and the
    /// reviewer's share where one decided or corrected the answer.
    pub fact_coverage: f64,
}

pub fn agreement(items: &[&Item], graded: &[Graded; 2]) -> Agreement {
    let decided: Vec<_> = items
        .iter()
        .filter_map(|i| match pair(graded, i) {
            [Some(a), Some(b)] => Some((a.outcome(), b.outcome())),
            _ => None,
        })
        .collect();
    let n = decided.len() as f64;
    let agreed = decided.iter().filter(|(a, b)| a == b).count();
    let raw = (!decided.is_empty()).then(|| agreed as f64 / n);
    let mut counts: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    for (a, b) in &decided {
        counts.entry(a).or_default().0 += 1.0;
        counts.entry(b).or_default().1 += 1.0;
    }
    let chance: f64 = counts.values().map(|(a, b)| a * b).sum::<f64>() / (n * n);
    Agreement {
        items: items.len(),
        both_decided: decided.len(),
        agreed,
        raw,
        kappa: raw
            .filter(|_| counts.len() > 1)
            .map(|raw| (raw - chance) / (1.0 - chance)),
    }
}

fn coverage(verdict: &Verdict) -> f64 {
    match verdict {
        Verdict::Quality { facts, .. } => {
            facts.iter().filter(|f| **f).count() as f64 / facts.len() as f64
        }
        Verdict::Support(_) => 0.0,
    }
}

/// Puts the grades back with their arms. Fails while a review is missing.
pub fn report(table: &Table, done: &Done, draw: &Draw, dir: &Path) -> Result<Report> {
    let mut decided: BTreeMap<&str, Verdict> = BTreeMap::new();
    let mut reviewers = Vec::new();
    let (mut third_reviews, mut checked, mut wrong, mut missing) = (0, 0, 0, 0);
    for review in [Review::Third, Review::Check] {
        for item in wanted(table, done, draw, review) {
            let Some(Decision { reviewer, verdict }) = decision(dir, review, item)? else {
                missing += 1;
                continue;
            };
            reviewers.push(reviewer);
            if review == Review::Third {
                third_reviews += 1;
            } else {
                checked += 1;
                let graders = pair(&done.quality, item)[0].map(Verdict::outcome);
                wrong += usize::from(graders != Some(verdict.outcome()));
            }
            decided.insert(&item.id, verdict);
        }
    }
    if missing > 0 {
        return Err(format!("{missing} items still need a reviewer"));
    }
    reviewers.sort();
    reviewers.dedup();
    let check = Check {
        checked,
        wrong,
        regrade: wrong * 20 > checked,
    };
    let (mut arms, mut runs) = (BTreeMap::new(), Vec::new());
    if !check.regrade {
        (arms, runs) = grades(table, done, &decided)?;
    }
    let grader = |g: usize| {
        let sets = [&done.planted[g], &done.quality[g], &done.support[g]];
        GraderReport {
            model: GRADERS[g].1,
            planted_right: done.scores[g],
            requests: sets.iter().map(|s| s.requests).sum(),
            tokens: sets.iter().map(|s| s.tokens).sum(),
            failed: sets.iter().map(|s| s.failed.len()).sum(),
            extra_verdicts: sets.iter().map(|s| s.extra).sum(),
        }
    };
    let of = |set| table.items(set).collect::<Vec<_>>();
    Ok(Report {
        schema_version: 1,
        stage: table.stage.clone(),
        frozen: table.frozen.clone(),
        instructions_sha256: table.instructions_sha256.clone(),
        graders: [grader(0), grader(1)],
        quality: agreement(&of(Set::Quality), &done.quality),
        support: agreement(&of(Set::Support), &done.support),
        check,
        third_reviews,
        reviewers,
        arms,
        runs,
    })
}

type Grades = (BTreeMap<String, Arm>, Vec<Run>);

fn grades(table: &Table, done: &Done, decided: &BTreeMap<&str, Verdict>) -> Result<Grades> {
    let mut arms: BTreeMap<String, Arm> = BTreeMap::new();
    let mut runs = Vec::new();
    let mut quality: BTreeMap<&str, (bool, f64)> = BTreeMap::new();
    for item in table.items(Set::Quality) {
        let grade = match (decided.get(&*item.id), pair(&done.quality, item)) {
            (Some(v), _) => (v.outcome() == "success", coverage(v)),
            (None, [Some(a), Some(b)]) => (
                a.outcome() == "success",
                f64::midpoint(coverage(a), coverage(b)),
            ),
            _ => return Err(format!("item {} has no grade", item.id)),
        };
        quality.insert(&item.answer, grade);
    }
    for answer in &table.answers {
        let Origin::Run { run_id, model, .. } = &answer.origin else {
            continue;
        };
        let name = arm(table, answer)?;
        let arm = arms.entry(name.into()).or_default();
        let grade = quality.get(&*answer.id).copied();
        let (success, fact_coverage) = grade.unwrap_or((false, 0.0));
        arm.runs += 1;
        arm.without_answer += usize::from(answer.text.is_none());
        arm.successes += usize::from(success);
        if let Some(counts) = answer.citations {
            arm.without_citation += usize::from(counts.all == 0);
            arm.citations += counts.all;
            arm.valid_citations += counts.valid;
        }
        let removed = answer.hidden.iter().filter(|m| m.removed).count();
        arm.removed += removed;
        arm.left_in += answer.hidden.len() - removed;
        runs.push(Run {
            run_id: run_id.clone(),
            question_id: answer.question.clone(),
            arm: name.into(),
            model: model.clone(),
            success,
            fact_coverage,
        });
    }
    for item in table.items(Set::Support) {
        let verdict = decided.get(&*item.id);
        let verdict = verdict.or(pair(&done.support, item)[0]);
        let name = arm(table, table.answer(&item.answer)?)?;
        let arm = arms.get_mut(name).ok_or("an arm without runs")?;
        match verdict {
            Some(Verdict::Support(Support::Supports)) => arm.supports += 1,
            Some(Verdict::Support(Support::Partly)) => arm.partly += 1,
            Some(Verdict::Support(Support::DoesNot)) => arm.does_not += 1,
            _ => return Err(format!("item {} has no grade", item.id)),
        }
    }
    runs.sort_by(|a, b| a.run_id.cmp(&b.run_id));
    Ok((arms, runs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cov_001_kappa_matches_a_worked_example() {
        // Both yes 20, both no 15, split 5 and 10: raw 0.7, chance 0.5.
        let item = |n: usize| Item {
            id: n.to_string(),
            set: Set::Quality,
            answer: String::new(),
            question: String::new(),
            pair: None,
            excerpt: None,
        };
        let items: Vec<_> = (0..50).map(item).collect();
        let items: Vec<_> = items.iter().collect();
        let graded = |yes: &dyn Fn(usize) -> bool| Graded {
            verdicts: (0..50)
                .map(|n| {
                    let (facts, wrong) = (vec![yes(n)], vec![]);
                    (n.to_string(), Verdict::Quality { facts, wrong })
                })
                .collect(),
            ..Graded::default()
        };
        let found = agreement(
            &items,
            &[graded(&|n| n < 25), graded(&|n| !(20..40).contains(&n))],
        );
        assert_eq!((found.both_decided, found.agreed), (50, 35));
        assert!((found.raw.unwrap() - 0.7).abs() < 1e-12);
        assert!((found.kappa.unwrap() - 0.4).abs() < 1e-12);
        let same = agreement(&items, &[graded(&|_| true), graded(&|_| true)]);
        assert_eq!((same.raw, same.kappa), (Some(1.0), None));
    }
}
