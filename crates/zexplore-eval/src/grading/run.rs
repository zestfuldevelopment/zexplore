//! Sends the batches and keeps every reply, so that a stopped stage goes on
//! where it left off.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use super::batch::{self, Entry, LIMIT};
use super::stage::{GRADERS, Origin, PLANTED, Set, Table};
use super::verdict::{self, Failure, Verdict};
use super::{read_json, save_new};
use crate::send::{Reply, Request, Sender, Stop};
use crate::{Result, digest};

/// A grader needs this many of the planted answers right.
pub const PASS: usize = 18;
/// The first try and two retries.
const ATTEMPTS: usize = 3;
const EFFORT: &str = "medium";

/// One grading request and its reply. Private: it holds the grader's words.
#[derive(Debug, Serialize, Deserialize)]
pub struct Batch {
    pub request: String,
    pub set: Set,
    pub grader: String,
    /// 0 for the first try.
    pub attempt: usize,
    /// In the order the grader saw them.
    pub items: Vec<String>,
    pub prompt_sha256: String,
    pub reply: Option<String>,
    pub tokens: Option<u64>,
}

/// One grader's work on one set.
#[derive(Debug, Default)]
pub struct Graded {
    pub verdicts: BTreeMap<String, Verdict>,
    /// Still without a verdict after two retries.
    pub failed: BTreeMap<String, Failure>,
    pub requests: usize,
    /// `None` when any request's use is unknown.
    pub tokens: Option<u64>,
    /// Verdicts for items that were not in the batch.
    pub extra: usize,
}

#[derive(Debug)]
pub enum Progress {
    /// Sending stopped. Run again to go on.
    Stopped(String),
    /// Planted answers each grader got right. One is below the pass mark, so
    /// no real answer was sent.
    Refused([usize; 2]),
    Done(Box<Done>),
}

#[derive(Debug)]
pub struct Done {
    /// Planted answers right, by grader.
    pub scores: [usize; 2],
    pub planted: [Graded; 2],
    pub quality: [Graded; 2],
    pub support: [Graded; 2],
}

/// Reads what was saved and sends nothing.
pub struct Offline;

impl Sender for Offline {
    fn send(&mut self, _: &Request) -> std::result::Result<Reply, Stop> {
        Err(Stop::Refused("some batches have not been sent".into()))
    }
}

/// Grades a stage, or goes on with it. `dir` holds the saved batches.
pub fn run(table: &Table, dir: &Path, sender: &mut dyn Sender) -> Result<Progress> {
    if table.instructions_sha256 != super::stage::instructions() {
        return Err("the grading instructions changed after this stage was frozen".into());
    }
    let planted = match both(table, dir, Set::Planted, sender)? {
        Ok(planted) => planted,
        Err(stop) => return Ok(Progress::Stopped(stop.to_string())),
    };
    let mut scores = [0; 2];
    for (score, graded) in scores.iter_mut().zip(&planted) {
        *score = planted_right(table, graded)?;
    }
    if scores.iter().any(|s| *s < PASS) {
        return Ok(Progress::Refused(scores));
    }
    let mut sets = Vec::new();
    for set in [Set::Quality, Set::Support] {
        match both(table, dir, set, sender)? {
            Ok(graded) => sets.push(graded),
            Err(stop) => return Ok(Progress::Stopped(stop.to_string())),
        }
    }
    let support = sets.pop().expect("two sets");
    let quality = sets.pop().expect("two sets");
    Ok(Progress::Done(Box::new(Done {
        scores,
        planted,
        quality,
        support,
    })))
}

/// Planted answers marked as they should be. One without a verdict counts
/// against the grader.
fn planted_right(table: &Table, graded: &Graded) -> Result<usize> {
    let mut score = 0;
    for item in table.items(Set::Planted) {
        let Origin::Planted { right, .. } = table.answer(&item.answer)?.origin else {
            return Err(format!("item {} is not a planted answer", item.id));
        };
        let verdict = graded.verdicts.get(&item.id);
        score += usize::from(verdict.is_some_and(|v| (v.outcome() == "success") == right));
    }
    debug_assert!(score <= PLANTED);
    Ok(score)
}

type Sent<T> = Result<std::result::Result<T, Stop>>;

fn both(table: &Table, dir: &Path, set: Set, sender: &mut dyn Sender) -> Sent<[Graded; 2]> {
    let mut graded = Vec::new();
    for position in 0..GRADERS.len() {
        match grade(table, dir, set, position, sender)? {
            Ok(one) => graded.push(one),
            Err(stop) => return Ok(Err(stop)),
        }
    }
    let [a, b] = graded.try_into().expect("two graders");
    Ok(Ok([a, b]))
}

fn grade(
    table: &Table,
    dir: &Path,
    set: Set,
    position: usize,
    sender: &mut dyn Sender,
) -> Sent<Graded> {
    let (cli, model) = GRADERS[position];
    let limit = match set {
        Set::Support => LIMIT,
        Set::Planted | Set::Quality => table.limit,
    };
    // Tells this table's requests from those of a regraded stage. The set
    // has a letter, so that not even a file name says which items are planted.
    let table_id = &digest::sha256(super::to_json(table)?.as_bytes())[..8];
    let letter = ['a', 'b', 'c'][set as usize];
    let mut graded = Graded {
        tokens: Some(0),
        ..Graded::default()
    };
    let mut pool: Vec<_> = table.items(set).collect();
    for attempt in 0..ATTEMPTS {
        let entries = pool.iter().map(|i| Entry {
            id: &i.id,
            question: &i.question,
            answer: &i.answer,
        });
        // A retry draws from a new generator, whichever grader it is for.
        let place = if attempt == 0 { position } else { 0 };
        graded.failed.clear();
        for (n, ids) in batch::plan(entries.collect(), limit, place)
            .iter()
            .enumerate()
        {
            let request = Request {
                id: format!(
                    "grade-{}-{table_id}-{letter}{position}{attempt}-{n:03}",
                    table.stage
                ),
                cli,
                model: model.into(),
                effort: EFFORT.into(),
                prompt: table.prompt(set, ids)?,
            };
            let batch = match send(dir, set, attempt, ids, &request, sender)? {
                Ok(batch) => batch,
                Err(stop) => return Ok(Err(stop)),
            };
            let mut shapes = BTreeMap::new();
            for id in ids {
                shapes.insert((*id).to_string(), table.shape(table.item(id)?));
            }
            let reading = verdict::read(batch.reply.as_deref(), &shapes);
            graded.verdicts.extend(reading.verdicts);
            graded.failed.extend(reading.failures);
            graded.extra += reading.extra;
            graded.requests += 1;
            graded.tokens = graded.tokens.zip(batch.tokens).map(|(a, b)| a + b);
        }
        pool.retain(|i| graded.failed.contains_key(&i.id));
    }
    Ok(Ok(graded))
}

/// Returns the saved reply to a batch, or sends the batch and saves it.
fn send(
    dir: &Path,
    set: Set,
    attempt: usize,
    ids: &[&str],
    request: &Request,
    sender: &mut dyn Sender,
) -> Sent<Batch> {
    let path = dir.join(format!("{}.json", request.id));
    let prompt_sha256 = digest::sha256(request.prompt.as_bytes());
    if path.exists() {
        let saved: Batch = read_json(&path)?;
        if saved.prompt_sha256 != prompt_sha256 || saved.items != ids {
            return Err(format!(
                "{} does not match the frozen table",
                path.display()
            ));
        }
        return Ok(Ok(saved));
    }
    let reply = match sender.send(request) {
        Ok(reply) => reply,
        Err(stop) => return Ok(Err(stop)),
    };
    let batch = Batch {
        request: request.id.clone(),
        set,
        grader: request.model.clone(),
        attempt,
        items: ids.iter().map(ToString::to_string).collect(),
        prompt_sha256,
        reply: reply.answer,
        tokens: reply.tokens,
    };
    save_new(&path, &batch)?;
    Ok(Ok(batch))
}
