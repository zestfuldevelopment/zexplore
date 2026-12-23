//! Sample E: complete answers to questions in one folder (EXP-ACC-005, EXP-COV-003).
//!
//! It is drawn from the answers that claim to be complete, as A is drawn from the reported
//! references. The rules are in `docs/evaluation/unseen-code.md` under "Questions in a folder".

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{json, Value};

use super::commands::{decided, either, facts, load, not_decided, save, told, written};
use super::draw::Place;
use super::labels::{self, Cause, Use, Whole};
use super::session::{place, shown, shown_uses, Sample, MOST_USES, SYMBOLS, TESTS};
use crate::{hex, Result};

/// One question whose answer is graded.
struct Question {
    folder: String,
    name: String,
    symbol: Place,
    /// The files of the language in the folder. Small folders are an easier case.
    files: usize,
    /// The uses that the engine gave.
    reported: Vec<Place>,
}

#[derive(PartialEq, Eq)]
enum Answer {
    Uses(Vec<Use>),
    /// No measured symbol is defined there, so the question has no right answer.
    NoSymbol,
}

type Answers = BTreeMap<usize, Answer>;

pub struct Folders {
    /// Every question that the engine was asked, those that can be a test, and the complete
    /// answers among these. A question can be one if the name appears often enough in the folder.
    asked: usize,
    testable: usize,
    /// Those that can be a test, but whose file defines several symbols of the name. The engine
    /// says which uses it found for all of them, and never calls that complete.
    several: usize,
    complete: usize,
    /// Complete answers whose symbol is not in a file that the plan draws from, or has another
    /// name there. They are not drawn.
    left_out: usize,
    /// Empty if there are too few to show anything.
    drawn: BTreeMap<usize, Question>,
}

/// The folder that holds a file, or nothing for a file at the top of the repository.
fn folder_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder)
}

struct Line {
    file: String,
    name: String,
    /// How many symbols of the name the file defines, as the engine sees it.
    symbols: u64,
    /// Where the engine says the symbol is defined, and its uses, if the answer is complete.
    complete: Option<(Place, Vec<Place>)>,
}

fn line(text: &str) -> Option<Line> {
    let value: Value = serde_json::from_str(text).ok()?;
    (value["operation"] == "references").then_some(())?;
    let text = |key: &str| value[key].as_str().filter(|t| !t.is_empty());
    let file = text("file")?.to_string();
    let symbols = value["symbols"].as_u64()?;
    let complete = if value["complete"].as_bool()? {
        let symbol = place(&value["definition"])?;
        // It has to be about the one symbol that was asked for.
        (symbol.path == file && symbols == 1).then_some(())?;
        let uses = value["uses"].as_array()?.iter().map(place);
        Some((symbol, uses.collect::<Option<_>>()?))
    } else {
        None
    };
    Some(Line {
        file,
        name: text("name")?.to_string(),
        symbols,
        complete,
    })
}

impl Folders {
    /// Draws the questions. `drawn_from` says which files the plan draws from. A message gives
    /// the line only, because the content is sealed.
    pub fn draw(
        text: &str,
        sample: &Sample,
        (seed, url, language): (&str, &str, &str),
        drawn_from: impl Fn(&str) -> bool,
    ) -> Result<Folders> {
        // How often each file has each name.
        let mut counts: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
        for (place, word) in sample.index.all(language) {
            *counts
                .entry(word)
                .or_default()
                .entry(place.path)
                .or_default() += 1;
        }
        let files = sample.index.paths(language);
        let inside = |path: &str, folder: &str| {
            let rest = path.strip_prefix(folder);
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        let (mut seen, mut found) = (BTreeSet::new(), Vec::new());
        let (mut testable, mut several, mut left_out) = (0, 0, 0);
        for (at, text) in text.lines().enumerate() {
            let bad = || format!("folders.jsonl: line {}: not a valid entry", at + 1);
            let line = line(text).ok_or_else(bad)?;
            if !seen.insert((line.file.clone(), line.name.clone())) {
                return Err(bad());
            }
            let folder = folder_of(&line.file).ok_or_else(bad)?;
            let by_file = counts.get(line.name.as_str()).into_iter().flatten();
            let named = by_file.filter(|(path, _)| inside(path, folder));
            let named: usize = named.map(|(_, count)| count).sum();
            if !(2..=MOST_USES).contains(&named) {
                continue;
            }
            testable += 1;
            several += usize::from(line.symbols > 1);
            let Some((symbol, reported)) = line.complete else {
                continue;
            };
            let symbol = sample.index.normal(&symbol);
            // Nobody can say what is meant if the name is not there.
            if !drawn_from(&symbol.path) || sample.index.word(&symbol) != line.name {
                left_out += 1;
                continue;
            }
            let key = format!("{seed}:E:{url}:{}:{}", line.file, line.name);
            let files = files.iter().filter(|p| inside(p, folder)).count();
            let question = Question {
                folder: folder.to_string(),
                name: line.name,
                symbol,
                files,
                reported,
            };
            found.push((hex(key.as_bytes()), question));
        }
        found.sort_by(|a, b| {
            let key = |(digest, q): &(String, Question)| {
                (digest.clone(), q.symbol.path.clone(), q.name.clone())
            };
            key(a).cmp(&key(b))
        });
        let complete = found.len();
        let most = if complete < TESTS { 0 } else { SYMBOLS };
        let drawn = found.into_iter().take(most).map(|(_, question)| question);
        Ok(Folders {
            asked: seen.len(),
            testable,
            several,
            complete,
            left_out,
            drawn: (1..).zip(drawn).collect(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.drawn.is_empty()
    }

    /// The first and the sixth, as in D. The order is random already.
    fn second(&self) -> BTreeSet<usize> {
        self.drawn.keys().copied().step_by(5).collect()
    }

    /// The labellers may hear this, so it says no more than needed. It never says that the
    /// engine called these answers complete.
    pub fn write_sheets(&self, sample: &Sample, sealed: &Path) -> Result<String> {
        if self.is_empty() {
            return Ok(format!(
                "Too few folder questions can be graded, {} of at least {TESTS}. \
                 None is labelled.",
                self.complete
            ));
        }
        let second = self.second();
        let sheet = |wanted: &dyn Fn(&usize) -> bool| -> String {
            let wanted = self.drawn.keys().filter(|number| wanted(number));
            wanted.map(|number| self.show(sample, *number)).collect()
        };
        save(sealed, "sheets/folder.txt", &sheet(&|_| true))?;
        let own = sheet(&|number| second.contains(number));
        save(sealed, "sheets/folder-second.txt", &own)?;
        Ok(format!(
            "{} folder questions, {} of them for the second labeller. See sheets/.",
            self.drawn.len(),
            second.len()
        ))
    }

    fn show(&self, sample: &Sample, number: usize) -> String {
        let question = &self.drawn[&number];
        let shown = sample.show(Some(number), &question.symbol);
        format!("{shown}    every use in {}/\n", question.folder)
    }

    /// The answers in one file to the questions in `wanted`, and those that end with `unsure`.
    fn read(
        &self,
        sample: &Sample,
        sealed: &Path,
        name: &str,
        wanted: &BTreeSet<usize>,
    ) -> Result<(Answers, BTreeSet<usize>)> {
        let text = load(sealed, name)?;
        let mut entries = facts(name, &text)?;
        // Only a labeller can be unsure.
        let unsure = match name {
            "folder-first.txt" | "folder-second.txt" => super::commands::unsure_ends(&mut entries),
            _ => BTreeSet::new(),
        };
        let questions = self.drawn.iter().filter(|(n, _)| wanted.contains(n));
        let questions: BTreeMap<usize, &Question> = questions.map(|(n, q)| (*n, q)).collect();
        let read = |question: &&Question, entries: &[Vec<&str>]| {
            if matches!(entries, [words] if words.as_slice() == ["none"]) {
                return Ok(Answer::NoSymbol);
            }
            let answer = labels::whole(&sample.index, &question.symbol, entries, false)?;
            let Whole::Uses(uses) = answer else {
                return Err(Cause::Invalid);
            };
            let folder = format!("{}/", question.folder);
            if uses.iter().any(|u| !u.place.path.starts_with(&folder)) {
                return Err(Cause::OtherFolder);
            }
            Ok(Answer::Uses(uses))
        };
        let (found, mut faults) = labels::read(&entries, &questions, read);
        faults.extend(labels::unknown(&entries, &questions));
        told(name, faults)?;
        Ok((found, unsure))
    }

    /// The answers that the check after scoring changed, as in the sealed file.
    pub fn corrected(&self, sample: &Sample, sealed: &Path) -> Result<BTreeMap<usize, Value>> {
        let name = "folder-corrected.txt";
        let text = load(sealed, name)?;
        let wanted = facts(name, &text)?.into_keys().collect();
        let (answers, _) = self.read(sample, sealed, name, &wanted)?;
        let shown = |(number, answer)| match answer {
            Answer::NoSymbol => (number, Value::Null),
            Answer::Uses(uses) => (number, shown_uses(&uses)),
        };
        Ok(answers.into_iter().map(shown).collect())
    }

    fn all(&self) -> BTreeSet<usize> {
        self.drawn.keys().copied().collect()
    }

    fn labellers(&self, sample: &Sample, sealed: &Path) -> Result<Labellers> {
        let (first, first_unsure) = self.read(sample, sealed, "folder-first.txt", &self.all())?;
        let (second, second_unsure) =
            self.read(sample, sealed, "folder-second.txt", &self.second())?;
        let doubted = first_unsure.union(&second_unsure);
        let differ = second.iter().filter(|(n, answer)| first[n] != **answer);
        let differences = differ.map(|(n, _)| n).chain(doubted).copied().collect();
        Ok(Labellers {
            first,
            second,
            unsure: [first_unsure, second_unsure],
            differences,
        })
    }

    /// The counts, and the sheets for both readers and for the check by explore-review.
    pub fn compare(&self, sample: &Sample, sealed: &Path) -> Result<String> {
        let found = self.labellers(sample, sealed)?;
        let first = load(sealed, "folder-first.txt")?;
        let second = load(sealed, "folder-second.txt")?;
        let (mut sheet, mut check) = (String::new(), String::new());
        for number in &found.differences {
            sheet += &self.show(sample, *number);
            sheet += &either(sample, *number, &first, &second);
        }
        for number in found.checked() {
            check += &self.show(sample, number);
            check += &written(&first, number);
        }
        save(sealed, "sheets/folder-differences.txt", &sheet)?;
        save(sealed, "sheets/folder-check.txt", &check)?;
        Ok(format!("{:#}", found.counts()))
    }

    /// The first reader's decisions, the second one's where they differ, and the counts.
    fn readers(
        &self,
        sample: &Sample,
        sealed: &Path,
        found: &Labellers,
    ) -> Result<(Answers, Answers, Value)> {
        if found.differences.is_empty() {
            return Ok((Answers::new(), Answers::new(), decided(&[])));
        }
        let read = |name: &str| self.read(sample, sealed, name, &found.differences);
        let (own, _) = read("folder-reader-1.txt")?;
        let (mut other, _) = read("folder-reader-2.txt")?;
        let said = found.differences.iter().map(|n| {
            // No answer, or one in doubt, is no error.
            let wrong = |at: usize, answer: Option<&Answer>| {
                let sure = answer.filter(|_| !found.unsure[at].contains(n));
                sure.is_some_and(|answer| *answer != own[n])
            };
            [
                own[n] == other[n],
                wrong(0, found.first.get(n)),
                wrong(1, found.second.get(n)),
            ]
        });
        let counts = decided(&said.collect::<Vec<_>>());
        other.retain(|n, answer| own[n] != *answer);
        Ok((own, other, counts))
    }

    pub fn compare_readers(&self, sample: &Sample, sealed: &Path) -> Result<String> {
        let found = self.labellers(sample, sealed)?;
        Ok(format!("{:#}", self.readers(sample, sealed, &found)?.2))
    }

    /// Checks one file. The digest of a reader's file is published before they see the other's.
    pub fn check(&self, sample: &Sample, sealed: &Path, name: &str) -> Result<String> {
        let file = format!("{name}.txt");
        let wanted = match name {
            "folder-first" | "folder-settled" => self.all(),
            "folder-second" => self.second(),
            _ => self.labellers(sample, sealed)?.differences,
        };
        let count = self.read(sample, sealed, &file, &wanted)?.0.len();
        let mut said = format!("ok: {count} units");
        if name.starts_with("folder-reader") {
            said += &format!(", {}", hex(load(sealed, &file)?.as_bytes()));
        }
        Ok(said)
    }

    /// What the scorer reads, or nothing if answers are missing.
    pub fn sealed(&self, sample: &Sample, sealed: &Path) -> Result<Option<Value>> {
        let mut value = json!({"asked": self.asked, "can_be_a_test": self.testable,
            "several_symbols": self.several, "complete": self.complete, "left_out": self.left_out, "answers": null, "agreement": null});
        if self.is_empty() {
            value["not_labelled"] = json!("not shown: too few complete answers");
            return Ok(Some(value));
        }
        self.write_sheets(sample, sealed)?;
        if !sealed.join("folder-settled.txt").exists() {
            return Ok(None);
        }
        let name = "folder-settled.txt";
        let (settled, _) = self.read(sample, sealed, name, &self.all())?;
        let found = self.labellers(sample, sealed)?;
        let (own, disputed, readers) = self.readers(sample, sealed, &found)?;
        let other = own.iter().filter(|(n, answer)| settled[n] != **answer);
        told(name, other.map(|(n, _)| not_decided(*n)).collect())?;

        // Null if no measured symbol is defined there.
        let uses = |answer: &Answer| match answer {
            Answer::NoSymbol => Value::Null,
            Answer::Uses(uses) => shown_uses(uses),
        };
        let answers = self.drawn.iter().map(|(number, question)| {
            let mut value = json!({"folder": question.folder, "name": question.name,
                "symbol": shown(&question.symbol), "files": question.files,
                "reported": question.reported.iter().map(shown).collect::<Value>(),
                "uses": uses(&settled[number])});
            // Only there if the second reader decided something else, which can be null.
            if let Some(answer) = disputed.get(number) {
                value["disputed"] = uses(answer);
            }
            value
        });
        value["answers"] = answers.collect();
        value["agreement"] = found.counts();
        value["agreement"]["readers"] = readers;
        let corrected = found.checked();
        let corrected = corrected.filter(|n| found.first[n] != settled[n]);
        value["agreement"]["check_corrected"] = json!(corrected.count());
        // Only the check and the readers can change an answer.
        let checked: BTreeSet<usize> = found.checked().collect();
        let looked_at = |n: &usize| checked.contains(n) || found.differences.contains(n);
        let elsewhere = found.first.iter();
        let elsewhere = elsewhere.filter(|(n, answer)| !looked_at(n) && settled[n] != **answer);
        value["agreement"]["changed_elsewhere"] = json!(elsewhere.count());
        Ok(Some(value))
    }
}

/// What the two labellers wrote, and what the readers have to settle.
struct Labellers {
    first: Answers,
    second: Answers,
    unsure: [BTreeSet<usize>; 2],
    differences: BTreeSet<usize>,
}

impl Labellers {
    /// One answer in ten that only the first labeller gave.
    fn checked(&self) -> impl Iterator<Item = usize> + '_ {
        let single = self
            .first
            .keys()
            .filter(|n| !self.second.contains_key(n) && !self.differences.contains(n));
        single.copied().step_by(10)
    }

    fn counts(&self) -> Value {
        let differ = |n: &&usize| self.differences.contains(n);
        let agree = self.second.len() - self.second.keys().filter(differ).count();
        json!({"labelled_twice": self.second.len(), "agree": agree,
            "differences": self.differences.len(), "checked": self.checked().count(),
            "first_unsure": self.unsure[0].len(), "second_unsure": self.unsure[1].len()})
    }
}
