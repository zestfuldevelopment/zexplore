//! Blind grading of recorded answers (EXP-COV-001, protocol 4.6 and 9.3).
//!
//! `stage` freezes the answers into a private table, `run` sends them to two
//! graders in batches, and `report` handles reviews and the final grades.
//! Nothing here starts a session: the caller supplies the `Sender`.

pub mod batch;
pub mod cite;
pub mod hide;
pub mod numpy;
pub mod report;
pub mod run;
pub mod stage;
pub mod verdict;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::send::Sender;
use crate::{Result, git};
use report::{Draw, Review};
use run::{Done, Offline, Progress};
use stage::{Frozen, Inputs, Table};

pub const HELP: &str = "\
  grade prepare <stage> --answers <json> --planted <dir> --corpus <dir>
        --clones <dir> --label <pilot|measured|smoke>
        --protocol <commit> --key <sha256>
        [--selection <sha256>] [--hide <name>]... --out <dir>
      Freeze recorded answers into a private table. Sends nothing. Every
      stage except the screen needs --selection.
  grade status <dir>
      Show progress. When both graders are done, write a page for each item
      that needs a reviewer.
  grade decide <dir> <third|check> <submission.json>
      Record a reviewer's verdicts.
  grade report <dir>
      Write grades.json once every review is in.";

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn to_json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

/// Writes a file that must not exist yet. It appears whole or not at all.
fn save_new(path: &Path, value: &impl Serialize) -> Result<()> {
    write_new(path, &to_json(value)?)
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(at)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, text).map_err(at)?;
    // Unlike a rename, a hard link never replaces an existing file.
    let linked = std::fs::hard_link(&part, path).map_err(at);
    std::fs::remove_file(&part).map_err(at)?;
    linked
}

/// A stage's folder. `private/` links items to arms and must not reach a
/// reviewer. `sheets/` holds the pages that may.
#[derive(Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// Freezes a new stage. The folder must be outside every repository,
    /// because it holds raw answers.
    pub fn create(dir: &Path, table: &Table) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if git::inside_repository(dir)? {
            return Err(format!("{} is inside a git repository", dir.display()));
        }
        let folder = Self(dir.into());
        save_new(&folder.table(), table)?;
        Ok(folder)
    }

    pub fn open(dir: &Path) -> Self {
        Self(dir.into())
    }

    fn private(&self) -> PathBuf {
        self.0.join("private")
    }

    fn table(&self) -> PathBuf {
        self.private().join("table.json")
    }

    /// Sends what is still to be sent, and saves each reply as it arrives.
    pub fn run(&self, sender: &mut dyn Sender) -> Result<Progress> {
        let table: Table = read_json(&self.table())?;
        run::run(&table, &self.private().join("batches"), sender)
    }

    fn done(&self) -> Result<(Table, Box<Done>, Draw)> {
        let table: Table = read_json(&self.table())?;
        let done = match self.run(&mut Offline)? {
            Progress::Done(done) => done,
            Progress::Stopped(why) => return Err(why),
            Progress::Refused(scores) => {
                return Err(format!(
                    "a grader was refused. Planted answers right: {scores:?}"
                ));
            }
        };
        let (path, draw) = (
            self.private().join("check.json"),
            report::draw(&table, &done)?,
        );
        if !path.exists() {
            save_new(&path, &draw)?;
        } else if read_json::<Draw>(&path)? != draw {
            return Err(format!("{} does not match the grades", path.display()));
        }
        Ok((table, done, draw))
    }

    /// Writes the pages for reviewers and returns how many of each there are.
    pub fn sheets(&self) -> Result<[usize; 2]> {
        let (table, done, draw) = self.done()?;
        let mut counts = [0; 2];
        for (count, review) in counts.iter_mut().zip([Review::Third, Review::Check]) {
            for item in report::wanted(&table, &done, &draw, review) {
                let folder = self.0.join("sheets").join(review.folder());
                let path = folder.join(format!("{}.md", item.id));
                if !path.exists() {
                    write_new(&path, &report::sheet(&table, item)?)?;
                }
                *count += 1;
            }
        }
        Ok(counts)
    }

    pub fn decide(&self, review: Review, submission: &str) -> Result<usize> {
        let (table, done, draw) = self.done()?;
        let wanted = report::wanted(&table, &done, &draw, review);
        let dir = self.private().join("decisions");
        report::decide(&table, &wanted, &dir, review, submission)
    }

    pub fn report(&self) -> Result<report::Report> {
        let (table, done, draw) = self.done()?;
        report::report(&table, &done, &draw, &self.private().join("decisions"))
    }
}

/// The `grade` command. Returns the exit status.
pub fn command(args: &[&str]) -> Result<u8> {
    match args {
        ["prepare", stage, options @ ..] => prepare(stage, options),
        ["status", dir] => {
            let folder = Folder::open(Path::new(dir));
            match folder.run(&mut Offline)? {
                Progress::Stopped(why) => println!("Not finished: {why}"),
                Progress::Refused(scores) => {
                    println!(
                        "Refused. Planted answers right: {scores:?}. A grader needs {}.",
                        run::PASS
                    );
                    return Ok(1);
                }
                Progress::Done(_) => {
                    let [third, check] = folder.sheets()?;
                    println!(
                        "Both graders are done. Pages in {dir}/sheets: {third} third reviews, {check} checks."
                    );
                }
            }
            Ok(0)
        }
        ["decide", dir, review, file] => {
            let review = match *review {
                "third" => Review::Third,
                "check" => Review::Check,
                other => return Err(format!("{other:?} is neither third nor check")),
            };
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            let count = Folder::open(Path::new(dir)).decide(review, &text)?;
            println!("Recorded {count} verdicts.");
            Ok(0)
        }
        ["report", dir] => {
            let report = Folder::open(Path::new(dir)).report()?;
            let path = Path::new(dir).join("grades.json");
            save_new(&path, &report)?;
            println!("Wrote {}.", path.display());
            if report.check.regrade {
                println!("The 10% check failed. Fix the instructions and regrade the stage.");
            }
            Ok(u8::from(report.check.regrade))
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    }
}

fn prepare(stage: &str, options: &[&str]) -> Result<u8> {
    let (mut single, mut hide) = (std::collections::BTreeMap::new(), Vec::new());
    for option in options.chunks(2) {
        match option {
            ["--hide", name] => hide.push((*name).to_string()),
            [
                name @ ("--answers" | "--planted" | "--corpus" | "--clones" | "--label"
                | "--protocol" | "--key" | "--selection" | "--out"),
                value,
            ] if single.insert(*name, *value).is_none() => {}
            _ => return Err(format!("unrecognised option {option:?}\n\n{HELP}")),
        }
    }
    let get = |name: &str| {
        single
            .get(name)
            .copied()
            .ok_or(format!("{name} is missing"))
    };
    let hex = |name: &str, lengths: &[usize]| {
        let value = get(name)?;
        let digits = value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if digits && lengths.contains(&value.len()) {
            return Ok(value.to_string());
        }
        Err(format!("{name} must be a whole digest in lowercase hex"))
    };
    let label = get("--label")?;
    let frozen = Frozen {
        label: serde_json::from_value(label.into()).map_err(|e| format!("--label: {e}"))?,
        protocol_commit: hex("--protocol", &[40, 64])?,
        corpus_sha256: hex("--key", &[64])?,
        selection_sha256: match single.get("--selection") {
            Some(_) => Some(hex("--selection", &[64])?),
            None => None,
        },
    };
    let (corpus, clones) = (Path::new(get("--corpus")?), Path::new(get("--clones")?));
    let planted = Path::new(get("--planted")?);
    let path = Path::new(get("--answers")?);
    let mut answers: Vec<stage::Recorded> = read_json(path)?;
    // A relative path to a record starts at the answers file.
    for run in &mut answers {
        run.record = path.with_file_name("").join(&run.record);
    }
    let inputs = Inputs {
        stage,
        frozen: &frozen,
        answers: &answers,
        planted: &read_json(&planted.join(format!("{stage}.answers.json")))?,
        marks: &read_json(&planted.join(format!("{stage}.marks.json")))?,
        questions: &stage::read_questions(&corpus.join("questions"))?,
        hide: &hide,
    };
    let table = stage::freeze(&inputs, |id| {
        let manifest = corpus.join("repos").join(id).join("manifest.json");
        stage::read_source(&manifest, Some(&clones.join(format!("{id}.git"))))
    })?;
    let out = Path::new(get("--out")?);
    Folder::create(out, &table)?;
    let count = |set| table.items(set).count();
    println!(
        "Froze {} answers in {}: {} to grade, {} claims to check, {} planted.",
        answers.len(),
        out.display(),
        count(stage::Set::Quality),
        count(stage::Set::Support),
        count(stage::Set::Planted),
    );
    Ok(0)
}
