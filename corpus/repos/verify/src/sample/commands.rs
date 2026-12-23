//! The commands of the accuracy sample (EXP-ACC-001, EXP-ACC-005).
//!
//! The sealed folder of one repository holds these files:
//!
//! | File | Content |
//! | --- | --- |
//! | `draw.json` | `seed`, `url`, `commit`, `language` and `batches`, a list of `{pairs, names, lines}`. With `"trial": true` there are no quotas and only two whole answers. Rust has no whole answers, and `whole_left_out` gives the reason if another repository has none |
//! | `tokens.txt` | The tokens of every session, see `cost.rs`. The limits are in `draw.json`, as `"limits": {"claude": <tokens>, "gemini": <tokens>}` |
//! | `reported.jsonl` | One reference that the engine reported on each line: `{"site": {"path", "line", "column"}, "target": {...}, "module": false, "evidence": "syntactic"}` |
//! | `first.txt`, `second.txt`, `settled.txt` | Labels of the units |
//! | `reader-1.txt`, `reader-2.txt` | How each reader settles the units on `sheets/differences.txt` |
//! | `complete.jsonl` | Whether the engine called its answer complete, for each name that the repository defines, in the whole repository and in the copy: `{"name", "scope": "whole" or "copy", "complete"}` on each line |
//! | `folders.jsonl` | The answers to the questions in a folder: `{"file", "name", "operation": "references", "symbols", "complete"}` on each line, where `file` defines `symbols` symbols of that name. A complete one also has the `definition` and the `uses` that the engine gave, as places |
//! | `targets.txt` | `<path>:<line>:<column> symbol`, `nothing` or `unsure` on each line |
//! | `whole-first.txt`, `whole-second.txt`, `whole-settled.txt` | Whole answers |
//! | `whole-reader-1.txt`, `whole-reader-2.txt` | How each reader settles `sheets/whole-differences.txt` |
//! | `folder-first.txt`, `folder-second.txt`, `folder-reader-1.txt`, `folder-reader-2.txt`, `folder-settled.txt` | The same for the questions in a folder |
//! | `definitions.jsonl` | Every definition that the engine gave: `{"name", "definition", "kind", "evidence"}` on each line. Only `score` reads it, and the `reasons` and `unresolved` places in `complete.jsonl` |
//! | `run.json` | Which engine wrote these files, and the digest of each |
//! | `failed.txt` | If the engine failed on the repository: why. Then `reported.jsonl` and `folders.jsonl` are empty |
//! | `sheets/again.txt`, `sheets/again-whole.txt`, `sheets/again-folder.txt` | From `again`, which comes after the first `score`: the answers that are read again, with what the labels and the engine say and not whose it is. Only explore-review opens them. If a label behind a right answer was wrong, `again <folder> all` adds the rest of A |
//! | `corrected.txt`, `whole-corrected.txt`, `folder-corrected.txt` | What the check after scoring changed, in the form of the settled files, with only the changed entries |
//! | `fixed.txt`, `sealed.json`, `sheets/` | Written by these commands |
//!
//! Use a release build. On a large repository a debug build is ten times slower.
//!
//! The steps, and who may open which file, are in
//! `docs/evaluation/unseen-code.md` under "Steps with the tool".
//!
//! What a command prints never says what the engine reported or which draw a
//! unit came from.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::cost;
use super::draw::Place;
use super::folder::Folders;
use super::labels::{self, Cause, Fault, Role, Whole};
use super::readable;
use super::score;
use super::session::{
    Batch, Definitions, Disputed, Holds, Roles, Sample, Setup, Unit, SYMBOLS, TESTS,
};
use crate::{fetch, git, hex, is_binary, Result, Tree};

const TRIAL_SYMBOLS: usize = 2;
/// Why Rust has no whole answers. See "No whole answers for Rust" in the plan.
const NO_WHOLE: &str = "the engine never calls a Rust answer complete";

struct Config {
    seed: String,
    url: String,
    commit: String,
    language: String,
    trial: bool,
    /// Why this repository has no whole answers, if it has none.
    no_whole: Option<String>,
    batches: Vec<Batch>,
}

impl Config {
    /// Whether the plan draws from files like this one.
    fn reads(&self, path: &str) -> bool {
        readable::grammar(path).map(|(language, _)| language) == Some(self.language.as_str())
    }
}

pub(super) fn load(folder: &Path, name: &str) -> Result<String> {
    fs::read_to_string(folder.join(name)).map_err(|e| format!("{name}: {e}"))
}

/// An empty text if there is no such file yet.
fn load_if_any(folder: &Path, name: &str) -> Result<String> {
    if folder.join(name).exists() {
        load(folder, name)
    } else {
        Ok(String::new())
    }
}

pub(super) fn save(folder: &Path, name: &str, text: &str) -> Result<()> {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().expect("has parent")).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| format!("{name}: {e}"))
}

fn config(folder: &Path) -> Result<Config> {
    let bad = |what: &str| format!("draw.json: {what} is missing or wrong");
    let value: Value =
        serde_json::from_str(&load(folder, "draw.json")?).map_err(|e| format!("draw.json: {e}"))?;
    let text = |key: &str| {
        let text = value[key].as_str().filter(|text| !text.is_empty());
        text.map(str::to_string).ok_or_else(|| bad(key))
    };
    let batch = |batch: &Value| {
        let size = |key: &str| usize::try_from(batch[key].as_u64()?).ok();
        Some(Batch {
            pairs: size("pairs")?,
            names: size("names")?,
            lines: size("lines")?,
        })
    };
    let batches = value["batches"].as_array().filter(|list| !list.is_empty());
    let batches = batches.and_then(|list| list.iter().map(batch).collect::<Option<Vec<_>>>());
    let language = text("language")?;
    if !["rust", "typescript", "python"].contains(&language.as_str()) {
        return Err(bad("language"));
    }
    // A branch would name another tree later.
    let commit = text("commit")?;
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad("commit"));
    }
    let no_whole = match &value["whole_left_out"] {
        _ if language == "rust" => Some(NO_WHOLE.to_string()),
        Value::Null => None,
        Value::String(reason) if !reason.trim().is_empty() => Some(reason.clone()),
        _ => return Err(bad("whole_left_out")),
    };
    Ok(Config {
        no_whole,
        seed: text("seed")?,
        url: text("url")?,
        commit,
        language,
        trial: value["trial"].as_bool().unwrap_or(false),
        batches: batches.ok_or_else(|| bad("batches"))?,
    })
}

/// Files that the repository's `.gitattributes` marks as generated or vendored.
fn marked(
    repo: &Path,
    commit: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeSet<String>> {
    let paths: String = files.keys().map(|path| format!("{path}\0")).collect();
    let source = format!("--source={commit}");
    let args = [
        "-c",
        "core.attributesFile=no-attributes",
        "check-attr",
        &source,
        "-z",
        "--stdin",
        "linguist-generated",
        "linguist-vendored",
    ];
    let out = String::from_utf8(git(repo, &args, Some(paths.into_bytes()))?)
        .map_err(|e| e.to_string())?;
    let fields: Vec<&str> = out.split('\0').collect();
    Ok(fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|entry| ["set", "true"].contains(&entry[2]))
        .map(|entry| entry[0].to_string())
        .collect())
}

/// The text of a file, with a `?` for every byte that is not valid UTF-8. So
/// every column stays where it is. Also says if there was such a byte.
fn text_of(bytes: &[u8]) -> (String, bool) {
    let mut text = String::with_capacity(bytes.len());
    let mut replaced = false;
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|_| '?'));
        replaced |= !chunk.invalid().is_empty();
    }
    (text, replaced)
}

fn outside_worktrees(path: &Path) -> Result<()> {
    let full = std::path::absolute(path).map_err(|e| e.to_string())?;
    // What does not exist yet cannot be a link, so resolve the part that does.
    let existing = full.ancestors().find_map(|dir| dir.canonicalize().ok());
    let full = existing.ok_or_else(|| format!("{} cannot be resolved", path.display()))?;
    // A linked worktree has a file there. Git takes a folder without `HEAD` for no repository.
    let is_worktree = |dir: &Path| {
        let git = dir.join(".git");
        git.is_file() || git.join("HEAD").exists()
    };
    if full.ancestors().any(is_worktree) {
        return Err(format!("{} is inside a Git worktree", path.display()));
    }
    Ok(())
}

pub(super) fn told(name: &str, faults: Vec<Fault>) -> Result<()> {
    if faults.is_empty() {
        return Ok(());
    }
    let lines = faults.iter().map(|f| format!("\n  {}: {}", f.at, f.cause));
    Err(format!("{name}:{}", lines.collect::<String>()))
}

pub(super) fn facts<'t>(name: &str, text: &'t str) -> Result<labels::Facts<'t>> {
    labels::facts(text).or_else(|faults| told(name, faults).map(|()| BTreeMap::new()))
}

pub(super) fn not_decided(unit: usize) -> Fault {
    Fault {
        at: format!("unit {unit}"),
        cause: Cause::NotDecided,
    }
}

/// The entries of one unit as written, with their notes.
pub(super) fn written(text: &str, unit: usize) -> String {
    let number = unit.to_string();
    let own = |line: &&str| line.split_whitespace().next() == Some(&number);
    text.lines()
        .filter(own)
        .map(|line| format!("    {}\n", line.trim()))
        .collect()
}

/// The entries of `from`, as if they were those of `to`.
fn renumbered(text: &str, from: usize, to: usize) -> String {
    let from = from.to_string();
    let own = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(&from));
    own.filter(|rest| rest.starts_with(char::is_whitespace))
        .map(|rest| format!("{to}{rest}\n"))
        .collect()
}

const SCOPES: [&str; 2] = ["whole", "copy"];

/// Makes a folder a Git repository with one commit, because the engine calls no answer complete
/// without Git. Files that `.gitignore` names are in it too, as in the original.
fn commit(folder: &Path) -> Result<()> {
    let settings = [
        "user.name=copy",
        "user.email=copy@example.invalid",
        "commit.gpgsign=false",
        "core.autocrlf=false",
        "core.hooksPath=no-hooks",
    ];
    let settings: Vec<&str> = settings.into_iter().flat_map(|s| ["-c", s]).collect();
    let steps: [&[&str]; 3] = [
        &["init", "-q", "--template="],
        &["add", "-A", "-f"],
        &["commit", "-q", "--allow-empty", "-m", "Copy"],
    ];
    for step in steps {
        git(folder, &[settings.as_slice(), step].concat(), None)?;
    }
    Ok(())
}

/// By name and scope, and only for the question that D asks. An answer about definitions says
/// nothing about it. A message gives the line only, because the content is sealed.
fn claims(text: &str) -> Result<BTreeMap<(String, &'static str), bool>> {
    let mut claims = BTreeMap::new();
    for (at, line) in text.lines().enumerate() {
        let read = || {
            let value: Value = serde_json::from_str(line).ok()?;
            let scope = SCOPES.into_iter().find(|s| value["scope"] == *s)?;
            (value["operation"] == "references").then_some(())?;
            let name = value["name"].as_str()?.to_string();
            Some(((name, scope), value["complete"].as_bool()?))
        };
        let known = read().map(|(key, complete)| claims.insert(key, complete));
        if known != Some(None) {
            return Err(format!(
                "complete.jsonl: line {}: not a valid entry",
                at + 1
            ));
        }
    }
    Ok(claims)
}

/// Takes the mark from whole answers that end with `end unsure`, and says which they were.
pub(super) fn unsure_ends(entries: &mut labels::Facts) -> BTreeSet<usize> {
    let mut unsure = BTreeSet::new();
    for (unit, entries) in entries {
        let last = entries
            .last_mut()
            .filter(|last| last.as_slice() == ["end", "unsure"]);
        if let Some(last) = last {
            last.pop();
            unsure.insert(*unit);
        }
    }
    unsure
}

fn answers(text: &str) -> Result<BTreeMap<Place, Holds>> {
    let mut answers = BTreeMap::new();
    for (at, line) in text.lines().enumerate() {
        let line = line.split(" #").next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let read = || {
            let (place, holds) = line.rsplit_once(' ')?;
            let mut parts = place.trim().rsplitn(3, ':');
            let column = parts.next()?.parse().ok()?;
            let line = parts.next()?.parse().ok()?;
            let path = parts.next()?.to_string();
            let holds = match holds {
                "symbol" => Holds::Symbol,
                "nothing" => Holds::Nothing,
                "unsure" => Holds::Unsure,
                _ => return None,
            };
            Some((Place { path, line, column }, holds))
        };
        let answer = read().filter(|(place, _)| !answers.contains_key(place));
        let (place, holds) =
            answer.ok_or_else(|| format!("targets.txt: line {}: not a valid entry", at + 1))?;
        answers.insert(place, holds);
    }
    Ok(answers)
}

/// The labels of every unit in one file.
struct Labels {
    text: String,
    roles: Roles,
    definitions: Definitions,
    /// What the labeller could not decide. The two readers settle it.
    unsure: BTreeSet<usize>,
}

impl Labels {
    fn read(
        sample: &Sample,
        units: &BTreeMap<usize, Unit>,
        folder: &Path,
        name: &str,
        may_be_unsure: bool,
    ) -> Result<Labels> {
        let text = load(folder, name)?;
        let facts = facts(name, &text)?;
        // Only a labeller can be unsure, not a reader. A trial has no readers.
        let unsure = if may_be_unsure {
            sample.unsure(units, &facts)
        } else {
            BTreeSet::new()
        };
        let (roles, definitions, faults) = sample.read(units, &facts, &unsure);
        told(name, faults)?;
        Ok(Labels {
            text,
            roles,
            definitions,
            unsure,
        })
    }

    /// The symbols that a unit refers to or defines.
    fn symbols(&self, unit: usize, place: &Place) -> BTreeSet<Place> {
        let roles = self.roles.get(&unit).into_iter().flatten();
        let named = roles.filter_map(|role| match role {
            Role::Reference { target, .. } => Some(target),
            Role::Definition => Some(place),
            _ => None,
        });
        let defined = self.definitions.get(&unit).into_iter().flatten();
        let defined = defined.map(|defined| &defined.place);
        named.chain(defined).cloned().collect()
    }

    /// What a tool needs to establish each reference of a unit, by its target.
    fn needs(&self, unit: usize) -> BTreeSet<(&Place, &str)> {
        let roles = self.roles.get(&unit).into_iter().flatten();
        let needs = roles.filter_map(|role| match role {
            Role::Reference {
                target, requires, ..
            } => Some((target, requires.as_str())),
            _ => None,
        });
        needs.collect()
    }

    /// Whether this is an answer that differs from `right`. No answer is no error.
    fn wrong(&self, right: &Labels, unit: usize) -> bool {
        let answered = self.roles.contains_key(&unit) || self.definitions.contains_key(&unit);
        answered && !self.same(right, unit)
    }

    fn same(&self, other: &Labels, unit: usize) -> bool {
        let roles = |labels: &Labels| labels.roles.get(&unit).cloned().unwrap_or_default();
        let (one, two) = (roles(self), roles(other));
        one.len() == two.len()
            && one.iter().all(|role| two.contains(role))
            && self.definitions.get(&unit) == other.definitions.get(&unit)
    }
}

/// What the two labellers and the check found, for the units.
struct Compared {
    differences: BTreeSet<usize>,
    checked: BTreeSet<usize>,
    counts: Value,
}

/// The unit whose answer stands for this one: itself, or the one that `same` names.
fn meant(whole: &BTreeMap<usize, Whole>, unit: usize) -> usize {
    match whole.get(&unit) {
        Some(Whole::Same(other)) => *other,
        _ => unit,
    }
}

/// One whole answer in ten that only the first labeller gave.
fn whole_checked(
    one: &BTreeMap<usize, Whole>,
    two: &BTreeMap<usize, Whole>,
    differences: &BTreeMap<usize, Option<Whole>>,
) -> BTreeSet<usize> {
    let single = one
        .keys()
        .filter(|unit| !two.contains_key(unit) && !differences.contains_key(unit));
    single.copied().step_by(10).collect()
}

fn compare_units(
    sample: &Sample,
    units: &BTreeMap<usize, Unit>,
    one: &Labels,
    two: &Labels,
) -> Compared {
    let (mut differences, mut kind, mut either, mut target) = (BTreeSet::new(), 0, 0, 0);
    // What is needed decides whether the engine's evidence is overclaimed, so it has its own count.
    let (mut references, mut needs) = (0, 0);
    let twice = sample.second(units);
    for unit in &twice {
        let place = &units[unit].place;
        let (a, b) = (one.symbols(*unit, place), two.symbols(*unit, place));
        if one.unsure.contains(unit) || two.unsure.contains(unit) {
            either += usize::from(!a.is_empty() || !b.is_empty());
            // Not agreed in any part, so that a doubt cannot raise a share.
            let named = [one, two].map(|labels| !labels.needs(*unit).is_empty());
            references += usize::from(named.contains(&true));
            continue;
        }
        kind += usize::from(a.is_empty() == b.is_empty());
        if !a.is_empty() || !b.is_empty() {
            either += 1;
            target += usize::from(a == b);
        }
        let (c, d) = (one.needs(*unit), two.needs(*unit));
        if a == b && !(c.is_empty() && d.is_empty()) {
            references += 1;
            needs += usize::from(c == d);
        }
        if !one.same(two, *unit) {
            differences.insert(*unit);
        }
    }
    // Also the units that only the first labeller had.
    differences.extend(one.unsure.union(&two.unsure));
    let positive = |(number, unit): (&usize, &Unit)| {
        (!one.symbols(*number, &unit.place).is_empty()).then_some(*number)
    };
    let positive = units.iter().filter_map(positive).collect();
    let (checked, asked) = sample.check(units, &differences, &positive);
    let counts = json!({
        "labelled_twice": twice.len(), "agree_on_kind": kind,
        "symbol_for_either": either, "agree_on_target": target,
        "references_compared": references, "agree_on_needs": needs,
        "first_unsure": one.unsure.len(), "second_unsure": two.unsure.len(),
        "differences": differences.len(), "check_asked_for": asked, "checked": checked.len()});
    Compared {
        differences,
        checked,
        counts,
    }
}

/// What the two readers decided about the answers that differ. Neither sees the other's file, or
/// whose answer is whose.
struct Readers {
    disputed: Disputed,
    counts: Value,
}

/// The same for whole answers.
struct WholeReaders {
    disputed: BTreeMap<usize, Whole>,
    counts: Value,
}

/// How often the readers agreed, and how often they then rejected each labeller's answer. The two
/// labellers run on different models, so this shows errors that one model alone does not see.
pub(super) fn decided(readers: &[[bool; 3]]) -> Value {
    let count = |at: usize| readers.iter().filter(|r| r[0] && r[at]).count();
    json!({
        "differences": readers.len(), "readers_agree": count(0),
        "readers_disagree": readers.len() - count(0),
        "first_was_wrong": count(1), "second_was_wrong": count(2)})
}

/// The two answers to one unit, without saying whose they are.
pub(super) fn either(sample: &Sample, unit: usize, first: &str, second: &str) -> String {
    let (mut one, mut two) = (written(first, unit), written(second, unit));
    if sample.swapped(unit) {
        std::mem::swap(&mut one, &mut two);
    }
    // Only one of them had this unit.
    let or = if one.is_empty() || two.is_empty() {
        ""
    } else {
        "  or\n"
    };
    format!("{one}{or}{two}")
}

/// What has to happen next.
enum Step {
    Targets(usize),
    More(&'static str),
    Folders,
    Whole,
    Done(Value),
}

struct Session<'a> {
    folder: &'a Path,
    trial: bool,
    no_whole: Option<String>,
    /// Not in Rust, where no answer is complete, and not in a trial.
    folders: Option<Folders>,
    sample: Sample<'a>,
    units: BTreeMap<usize, Unit>,
}

impl Session<'_> {
    /// The questions in a folder, if any are labelled here.
    fn folders(&self) -> Result<&Folders> {
        let none = "there are no questions in a folder here";
        self.folders.as_ref().ok_or_else(|| none.into())
    }

    fn sheet(&self, name: &str, text: &str) -> Result<()> {
        save(self.folder, &format!("sheets/{name}.txt"), text)
    }

    fn show<'p>(&self, places: impl Iterator<Item = (usize, &'p Place)>) -> String {
        places
            .map(|(number, place)| self.sample.show(Some(number), place))
            .collect()
    }

    fn labels(&self, name: &str) -> Result<Labels> {
        let may_be_unsure = name == "first.txt" || self.trial;
        Labels::read(&self.sample, &self.units, self.folder, name, may_be_unsure)
    }

    fn second_units(&self) -> BTreeMap<usize, Unit> {
        let chosen = self.sample.second(&self.units);
        let mut units = self.sample.units();
        units.retain(|number, _| chosen.contains(number));
        units
    }

    fn second_labels(&self) -> Result<Labels> {
        Labels::read(
            &self.sample,
            &self.second_units(),
            self.folder,
            "second.txt",
            true,
        )
    }

    fn write_units(&self) -> Result<String> {
        let second = self.second_units();
        let batches: BTreeSet<usize> = self.units.values().map(|unit| unit.batch).collect();
        for batch in &batches {
            for (name, units) in [("units", &self.units), ("second", &second)] {
                let units = units.iter().filter(|(_, unit)| unit.batch == *batch);
                let text = units.map(|(number, unit)| self.sample.show_unit(*number, &unit.place));
                let text: String = text.collect();
                self.sheet(&format!("{name}-{batch}"), &text)?;
            }
        }
        Ok(format!(
            "{} units in {} batches, {} of them for the second labeller. See sheets/.",
            self.units.len(),
            batches.len(),
            second.len()
        ))
    }

    fn compare(&self) -> Result<String> {
        let (one, two) = (self.labels("first.txt")?, self.second_labels()?);
        let compared = compare_units(&self.sample, &self.units, &one, &two);
        let (mut differences, mut check) = (String::new(), String::new());
        for unit in &compared.differences {
            differences += &self.sample.show_unit(*unit, &self.units[unit].place);
            differences += &either(&self.sample, *unit, &one.text, &two.text);
        }
        for unit in &compared.checked {
            check += &self.sample.show_unit(*unit, &self.units[unit].place);
            check += &written(&one.text, *unit);
        }
        self.sheet("differences", &differences)?;
        self.sheet("check", &check)?;
        Ok(format!("{:#}", compared.counts))
    }

    /// One reader's decisions about the units that differ.
    fn reader(&self, number: usize, differences: &BTreeSet<usize>) -> Result<Labels> {
        let mut units = self.sample.units();
        units.retain(|number, _| differences.contains(number));
        let name = format!("reader-{number}.txt");
        Labels::read(&self.sample, &units, self.folder, &name, false)
    }

    /// Without differences there is nothing to read.
    fn readers(&self, compared: &Compared, one: &Labels, two: &Labels) -> Result<Readers> {
        let mut disputed = Disputed::default();
        let mut said = Vec::new();
        if !compared.differences.is_empty() {
            let own = self.reader(1, &compared.differences)?;
            let mut other = self.reader(2, &compared.differences)?;
            for unit in &compared.differences {
                let agree = own.same(&other, *unit);
                said.push([agree, one.wrong(&own, *unit), two.wrong(&own, *unit)]);
                if !agree {
                    disputed.roles.extend(other.roles.remove_entry(unit));
                    disputed
                        .definitions
                        .extend(other.definitions.remove_entry(unit));
                }
            }
        }
        let counts = decided(&said);
        Ok(Readers { disputed, counts })
    }

    /// The first labels, what differs from them, and how the readers settled it. A trial has no
    /// readers. In a sample nothing goes on without them, because `next` can fix the labels, and
    /// then a later decision could not change them.
    fn decisions(&self) -> Result<Option<(Labels, Compared, Readers)>> {
        if self.trial {
            return Ok(None);
        }
        let (one, two) = (self.labels("first.txt")?, self.second_labels()?);
        let compared = compare_units(&self.sample, &self.units, &one, &two);
        let readers = self.readers(&compared, &one, &two)?;
        Ok(Some((one, compared, readers)))
    }

    /// Whether the settled labels hold what the first reader decided. Where the second one agrees,
    /// that is the label. Where not, `disputed` holds the other decision.
    fn follows(&self, settled: &Labels, differences: &BTreeSet<usize>) -> Result<()> {
        if differences.is_empty() {
            return Ok(());
        }
        let own = self.reader(1, differences)?;
        let other = differences.iter().filter(|n| !own.same(settled, **n));
        told("settled.txt", other.map(|n| not_decided(*n)).collect())
    }

    /// The symbols of D by the answers in `text`, and whether it needs more lines.
    fn symbols(&self, name: &str, text: &str) -> Result<(BTreeMap<usize, Place>, bool)> {
        let settled = self.labels("settled.txt")?;
        let answers = answers(&load_if_any(self.folder, "targets.txt")?)?;
        let disputed = match self.decisions()? {
            Some((.., readers)) => readers.disputed,
            None => Disputed::default(),
        };
        let progress = self.sample.progress(
            &self.units,
            &settled.roles,
            &settled.definitions,
            &disputed,
            &answers,
        );
        let most = if self.trial { TRIAL_SYMBOLS } else { SYMBOLS };
        Ok(self.sample.symbols(&progress, &facts(name, text)?, most))
    }

    /// The first and the sixth symbol in the order of D, which is random already.
    fn whole_second(&self) -> Result<BTreeMap<usize, Place>> {
        let (first, _) = self.symbols("", "")?;
        let fifth = first.into_iter().step_by(5);
        Ok(fifth.collect())
    }

    fn write_whole(&self, symbols: &BTreeMap<usize, Place>) -> Result<()> {
        let sheet = |symbols: &BTreeMap<usize, Place>| {
            self.show(symbols.iter().map(|(number, place)| (*number, place)))
        };
        self.sheet("whole", &sheet(symbols))?;
        self.sheet("whole-second", &sheet(&self.whole_second()?))
    }

    /// Reads the answers of someone who sees every symbol. Each `same` makes room
    /// for a symbol that was on no sheet yet, so that one is asked for and no fault.
    fn whole(&self, name: &str) -> Result<BTreeMap<usize, Whole>> {
        let text = load(self.folder, name)?;
        let mut entries = facts(name, &text)?;
        if name == "whole-first.txt" || self.trial {
            unsure_ends(&mut entries);
        }
        let (first, _) = self.symbols("", "")?;
        let (all, _) = self.symbols(name, &text)?;
        let mut known = all.clone();
        if name == "whole-settled.txt" && !self.trial {
            // A symbol that took the place of a `same` stays in the file if the readers undo that.
            let first = "whole-first.txt";
            known.extend(self.symbols(first, &load(self.folder, first)?)?.0);
        }
        known.retain(|number, _| first.contains_key(number) || entries.contains_key(number));
        let (found, faults) = self.sample.whole(&known, &entries, true);
        told(name, faults)?;
        let lacking = all
            .keys()
            .filter(|number| !known.contains_key(number))
            .count();
        if lacking > 0 {
            self.write_whole(&all)?;
            return Err(format!(
                "{name}: the answers so far are fine, but {} more are needed in place of \
                 those that are the same. See sheets/whole.txt.",
                lacking
            ));
        }
        Ok(found)
    }

    fn whole_of_second(&self) -> Result<BTreeMap<usize, Whole>> {
        let name = "whole-second.txt";
        let text = load(self.folder, name)?;
        let mut entries = facts(name, &text)?;
        unsure_ends(&mut entries);
        let (found, faults) = self.sample.whole(&self.whole_second()?, &entries, false);
        told(name, faults)?;
        Ok(found)
    }

    /// The whole answers that each labeller was not sure of.
    fn whole_unsure(&self) -> Result<[BTreeSet<usize>; 2]> {
        let unsure = |name: &str| {
            let text = load(self.folder, name)?;
            Ok::<_, String>(unsure_ends(&mut facts(name, &text)?))
        };
        Ok([unsure("whole-first.txt")?, unsure("whole-second.txt")?])
    }

    /// The answers that differ or that a labeller was not sure of, with the first one's.
    fn whole_differences(
        &self,
        one: &BTreeMap<usize, Whole>,
        two: &BTreeMap<usize, Whole>,
        unsure: &[BTreeSet<usize>; 2],
    ) -> BTreeMap<usize, Option<Whole>> {
        let mut differences = BTreeMap::new();
        let doubted = unsure[0].union(&unsure[1]);
        for unit in two.keys().chain(doubted) {
            // `same` stands for the answer of the unit that it names.
            let own = match one.get(unit) {
                Some(Whole::Same(other)) => one.get(other),
                own => own,
            };
            let in_doubt = unsure.iter().any(|units| units.contains(unit));
            if in_doubt || own != two.get(unit) {
                differences.insert(*unit, own.cloned());
            }
        }
        // The readers can change the answer that `same` stands for.
        for unit in two.keys() {
            let meant = meant(one, *unit);
            if differences.contains_key(&meant) && !differences.contains_key(unit) {
                differences.insert(*unit, one.get(&meant).cloned());
            }
        }
        differences
    }

    /// The counts, the sheet for both readers, and the sheet that only explore-review checks.
    fn compare_whole(&self) -> Result<(Value, String, String)> {
        let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
        let texts = ["whole-first.txt", "whole-second.txt"].map(|name| load(self.folder, name));
        let [first, second] = texts;
        let (first, second) = (first?, second?);
        let (symbols, _) = self.symbols("whole-first.txt", &first)?;
        let differences = self.whole_differences(&one, &two, &self.whole_unsure()?);
        let (mut sheet, mut check) = (String::new(), String::new());
        for unit in differences.keys() {
            sheet += &self.sample.show(Some(*unit), &symbols[unit]);
            // Only the first labeller can write `same`, so the readers see the answer it means.
            let first = match one.get(unit) {
                Some(Whole::Same(other)) => renumbered(&first, *other, *unit),
                _ => first.clone(),
            };
            sheet += &either(&self.sample, *unit, &first, &second);
        }
        let checked = whole_checked(&one, &two, &differences);
        for unit in &checked {
            check += &self.sample.show(Some(*unit), &symbols[unit]);
            check += &written(&first, *unit);
        }
        let counts = json!({"labelled_twice": two.len(), "agree": two.keys().filter(|unit| !differences.contains_key(unit)).count(),
            "differences": differences.len(),
            "checked": checked.len()});
        Ok((counts, sheet, check))
    }

    /// How many whole answers the check changed, and how many changed although nobody disagreed
    /// or checked them. An answer that the first labeller never gave is among the latter.
    fn whole_changed(&self, settled: &BTreeMap<usize, Whole>) -> Result<[usize; 2]> {
        let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
        let differences = self.whole_differences(&one, &two, &self.whole_unsure()?);
        let checked = whole_checked(&one, &two, &differences);
        let changed = settled
            .iter()
            .filter(|(n, answer)| !differences.contains_key(n) && one.get(n) != Some(*answer));
        let (corrected, elsewhere): (Vec<_>, Vec<_>) =
            changed.partition(|(n, _)| checked.contains(n));
        Ok([corrected.len(), elsewhere.len()])
    }

    /// One reader's decisions about the whole answers that differ.
    fn whole_reader(
        &self,
        number: usize,
        differences: &BTreeMap<usize, Option<Whole>>,
    ) -> Result<BTreeMap<usize, Whole>> {
        let name = format!("whole-reader-{number}.txt");
        let text = load(self.folder, &name)?;
        let first = load(self.folder, "whole-first.txt")?;
        let (mut symbols, _) = self.symbols("whole-first.txt", &first)?;
        symbols.retain(|unit, _| differences.contains_key(unit));
        let (found, faults) = self.sample.whole(&symbols, &facts(&name, &text)?, false);
        told(&name, faults)?;
        Ok(found)
    }

    fn whole_readers(&self) -> Result<WholeReaders> {
        let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
        let unsure = self.whole_unsure()?;
        let differences = self.whole_differences(&one, &two, &unsure);
        let (mut disputed, mut said) = (BTreeMap::new(), Vec::new());
        if !differences.is_empty() {
            let own = self.whole_reader(1, &differences)?;
            let mut other = self.whole_reader(2, &differences)?;
            for (unit, first) in &differences {
                let agree = own[unit] == other[unit];
                // No answer, or one in doubt, is no error.
                let wrong = |at: usize, answer: Option<&Whole>| {
                    let given = if at == 0 { meant(&one, *unit) } else { *unit };
                    let sure = answer.filter(|_| !unsure[at].contains(&given));
                    sure.is_some_and(|answer| *answer != own[unit])
                };
                said.push([agree, wrong(0, first.as_ref()), wrong(1, two.get(unit))]);
                if !agree {
                    disputed.extend(other.remove_entry(unit));
                }
            }
        }
        let counts = decided(&said);
        Ok(WholeReaders { disputed, counts })
    }

    /// As `follows`, for whole answers. `same` can stay if it names an answer like the readers'
    /// and both of them agree. In doubt the answer has to be there, so that it counts.
    fn whole_follows(
        &self,
        settled: &BTreeMap<usize, Whole>,
        disputed: &BTreeMap<usize, Whole>,
    ) -> Result<()> {
        let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
        let differences = self.whole_differences(&one, &two, &self.whole_unsure()?);
        if differences.is_empty() {
            return Ok(());
        }
        let own = self.whole_reader(1, &differences)?;
        let holds = |n: &usize| match settled.get(n) {
            Some(Whole::Same(other)) if !disputed.contains_key(n) => settled.get(other),
            // Written out although it is still the same, one symbol would count twice.
            answer if !disputed.contains_key(n) => {
                let other = meant(&one, *n);
                answer.filter(|answer| other == *n || settled.get(&other) != Some(*answer))
            }
            answer => answer,
        };
        let other = own.iter().filter(|(n, answer)| holds(n) != Some(*answer));
        told(
            "whole-settled.txt",
            other.map(|(n, _)| not_decided(*n)).collect(),
        )
    }

    fn step(&self) -> Result<Step> {
        let settled = self.labels("settled.txt")?;
        let entries = facts("settled.txt", &settled.text)?;
        let fixed = load_if_any(self.folder, "fixed.txt")?;
        told(
            "settled.txt",
            labels::changed(&entries, &facts("fixed.txt", &fixed)?),
        )?;

        let compared = self.decisions()?;
        if let Some((_, compared, _)) = &compared {
            self.follows(&settled, &compared.differences)?;
        }
        let sure = Disputed::default();
        let disputed = compared.as_ref().map_or(&sure, |(.., r)| &r.disputed);

        let answers = answers(&load_if_any(self.folder, "targets.txt")?)?;
        let progress = self.sample.progress(
            &self.units,
            &settled.roles,
            &settled.definitions,
            disputed,
            &answers,
        );
        if !progress.unanswered.is_empty() || !answers.is_empty() {
            // From here on, someone has seen part of the engine's output.
            save(self.folder, "fixed.txt", &settled.text)?;
        }
        if !progress.unanswered.is_empty() {
            let places = self.sample.targets(&progress);
            let text: String = places.iter().map(|p| self.sample.show(None, p)).collect();
            self.sheet("targets", &text)?;
            return Ok(Step::Targets(places.len()));
        }
        if !self.trial && progress.more_names {
            return Ok(Step::More("names"));
        }
        if !self.trial && progress.more_lines {
            return Ok(Step::More("lines"));
        }
        // Before the whole answers, which are labelled only if the tokens are enough for them.
        let mut folders = Value::Null;
        if let Some(asked) = &self.folders {
            let Some(answers) = asked.sealed(&self.sample, self.folder)? else {
                return Ok(Step::Folders);
            };
            folders = answers;
        }
        let (mut whole, mut agreement) = (BTreeMap::new(), Value::Null);
        let mut whole_disputed = BTreeMap::new();
        if self.no_whole.is_none() {
            let files = ["whole-settled.txt", "whole-first.txt"];
            let known = files
                .into_iter()
                .find(|name| self.folder.join(name).exists());
            let text = known.map_or(Ok(String::new()), |name| load(self.folder, name))?;
            let (symbols, more) = self.symbols(known.unwrap_or(""), &text)?;
            if more && !self.trial {
                return Ok(Step::More("lines"));
            }
            self.write_whole(&symbols)?;
            if known != Some("whole-settled.txt") {
                return Ok(Step::Whole);
            }
            whole = self.whole("whole-settled.txt")?;
            agreement = self.compare_whole()?.0;
            if !self.trial {
                let readers = self.whole_readers()?;
                self.whole_follows(&whole, &readers.disputed)?;
                agreement["readers"] = readers.counts;
                whole_disputed = readers.disputed;
            }
            // The ten symbols of D, and none that is no longer needed.
            whole.retain(|number, _| symbols.contains_key(number));
            if !self.trial {
                let [corrected, elsewhere] = self.whole_changed(&whole)?;
                agreement["check_corrected"] = json!(corrected);
                agreement["changed_elsewhere"] = json!(elsewhere);
            }
        }

        // A trial has no readers, and is never sealed.
        let Some((one, compared, readers)) = &compared else {
            self.labels("first.txt")?;
            self.second_labels()?;
            return Ok(Step::Done(Value::Null));
        };
        let corrected = compared.checked.iter().filter(|n| !one.same(&settled, **n));
        let mut counts = compared.counts.clone();
        counts["readers"] = readers.counts.clone();
        counts["check_corrected"] = json!(corrected.count());
        // Only the check and the settling can change a label.
        let looked_at =
            |n: &usize| compared.checked.contains(n) || compared.differences.contains(n);
        let elsewhere = self
            .units
            .keys()
            .filter(|n| !looked_at(n) && !one.same(&settled, **n));
        counts["changed_elsewhere"] = json!(elsewhere.count());
        let mut sealed = self.sample.sealed(
            &progress,
            &settled.roles,
            &settled.definitions,
            disputed,
            &whole,
            &whole_disputed,
        );
        sealed["agreement"] = json!({"units": counts, "whole": agreement});
        sealed["e"] = folders;
        if let Some(reason) = &self.no_whole {
            // Not an empty list: nobody was asked.
            sealed["d"] = Value::Null;
            sealed["d_not_asked"] = json!(reason);
        }
        Ok(Step::Done(sealed))
    }

    /// What the readers agree on is the label. For the rest, the settled file takes the first
    /// reader's decision, and the tool keeps the other one beside it.
    fn compare_readers(&self) -> Result<String> {
        let (one, two) = (self.labels("first.txt")?, self.second_labels()?);
        let compared = compare_units(&self.sample, &self.units, &one, &two);
        let readers = self.readers(&compared, &one, &two)?;
        Ok(format!("{:#}", readers.counts))
    }

    /// A reader's file with its digest, which they publish before they see the other's.
    fn check_reader(&self, name: &str) -> Result<String> {
        let count = match name {
            "reader-1" | "reader-2" => {
                let (one, two) = (self.labels("first.txt")?, self.second_labels()?);
                let compared = compare_units(&self.sample, &self.units, &one, &two);
                self.reader(
                    if name == "reader-1" { 1 } else { 2 },
                    &compared.differences,
                )?;
                compared.differences.len()
            }
            _ => {
                let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
                let differences = self.whole_differences(&one, &two, &self.whole_unsure()?);
                self.whole_reader(if name == "whole-reader-1" { 1 } else { 2 }, &differences)?;
                differences.len()
            }
        };
        let text = load(self.folder, &format!("{name}.txt"))?;
        Ok(format!("ok: {count} units, {}", hex(text.as_bytes())))
    }

    /// Whether D can show anything here, from the engine's output and the source alone. Before the
    /// lines have labels it speaks of all names, and afterwards of the symbols that D asks about.
    /// It says no more than needed, because the labellers may hear it.
    fn claims(&self) -> Result<String> {
        let text = load(self.folder, "complete.jsonl")?;
        let claims = claims(&text)?;
        let names = claims.keys().map(|(name, _)| name.as_str());
        let testable = self.sample.testable(names);
        // The symbols, once `next` asks for whole answers.
        let sheet = self.folder.join("sheets/whole.txt").exists();
        let symbols = if sheet {
            self.symbols("", "")?.0
        } else {
            BTreeMap::new()
        };
        let mut out = Vec::new();
        for scope in SCOPES {
            let claim = |name: &str| claims.get(&(name.to_string(), scope)).copied();
            let (enough, few) = if sheet {
                let mut count = 0;
                for place in symbols.values() {
                    let name = self.sample.index.word(place);
                    let complete = claim(name)
                        .ok_or("complete.jsonl: the answer for a symbol of D is missing")?;
                    count += usize::from(complete && testable.contains(name));
                }
                (count >= TESTS, format!("{count} of {}", symbols.len()))
            } else {
                let count = testable.iter().filter(|n| claim(n) == Some(true)).count();
                let all = testable.len();
                // As many as in the 10 symbols, if they are like the rest.
                let enough = all > 0 && count * SYMBOLS >= TESTS * all;
                (enough, format!("{count} of {all}"))
            };
            out.push(if enough {
                format!("{scope}: enough complete answers about references")
            } else {
                format!("{scope}: too few complete answers about references, {few}")
            });
        }
        Ok(out.join("\n"))
    }

    fn check(&self, name: &str) -> Result<String> {
        let readers = ["reader-1", "reader-2", "whole-reader-1", "whole-reader-2"];
        if readers.contains(&name) {
            return self.check_reader(name);
        }
        let file = format!("{name}.txt");
        let count = match name {
            "first" | "settled" => {
                self.labels(&file)?;
                self.units.len()
            }
            "second" => {
                self.second_labels()?;
                self.second_units().len()
            }
            "whole-first" | "whole-settled" => self.whole(&file)?.len(),
            "whole-second" => self.whole_of_second()?.len(),
            _ => return Err(
                "check first, second, reader-1, reader-2 or settled, or one of them after whole-"
                    .into(),
            ),
        };
        Ok(format!("ok: {count} units"))
    }
}

/// The tokens so far in this folder and the others of the same language. The limits hold for all
/// of them together, so every folder has to name the same ones.
fn cost(folder: &Path, others: &[&str]) -> Result<String> {
    let folders = std::iter::once(folder).chain(others.iter().map(Path::new));
    let (mut ledgers, mut known, mut seen) = (Vec::new(), None, BTreeSet::new());
    for folder in folders {
        outside_worktrees(folder)?;
        let name = folder.display().to_string();
        let at = |e: String| format!("{name}: {e}");
        if !seen.insert(folder.canonicalize().map_err(|e| at(e.to_string()))?) {
            return Err(at("named twice".into()));
        }
        let draw: Value = serde_json::from_str(&load(folder, "draw.json").map_err(at)?)
            .map_err(|e| at(format!("draw.json: {e}")))?;
        let own = (cost::limits(&draw).map_err(at)?, draw["language"].clone());
        if *known.get_or_insert_with(|| own.clone()) != own {
            return Err(at("another language or other limits".into()));
        }
        ledgers.push((name.clone(), load(folder, "tokens.txt").map_err(at)?));
    }
    let (limits, _) = known.expect("at least one folder");
    cost::total(&ledgers, &limits)
}

/// The repository of a sealed folder, as Git holds it.
struct Pinned {
    config: Config,
    repo: PathBuf,
    tree: Tree,
    /// Everything that the copy lacks, and what it is.
    missing: BTreeMap<String, &'static str>,
}

impl Pinned {
    fn open(cache: &Path, folder: &Path) -> Result<Pinned> {
        outside_worktrees(folder)?;
        outside_worktrees(cache)?;
        let config = config(folder)?;
        let id = format!("sample-{}", &hex(config.url.as_bytes())[..16]);
        let repo = fetch(cache, &id, &config.url, &config.commit)?;
        let tree = Tree::read(&repo, &config.commit)?;
        let unreadable = tree
            .files
            .iter()
            .filter_map(|(path, bytes)| Some((path.clone(), readable::left_out(path, bytes)?)));
        let mut missing: BTreeMap<String, &str> = unreadable.collect();
        missing.extend(
            tree.excluded
                .iter()
                .map(|(path, kind)| (path.clone(), *kind)),
        );
        Ok(Pinned {
            config,
            repo,
            tree,
            missing,
        })
    }
}

/// The text of a repository, and what the plan does not draw from.
pub(super) struct Opened {
    config: Config,
    texts: BTreeMap<String, String>,
    missing: BTreeMap<String, &'static str>,
    missing_paths: BTreeSet<String>,
    marked: BTreeSet<String>,
    binary: BTreeSet<String>,
    left_out: BTreeSet<String>,
    not_utf8: Vec<String>,
    reported: String,
}

impl Opened {
    pub(super) fn open(cache: &Path, folder: &Path) -> Result<Opened> {
        Opened::read(folder, Pinned::open(cache, folder)?)
    }

    fn read(folder: &Path, pinned: Pinned) -> Result<Opened> {
        let Pinned {
            config,
            repo,
            tree,
            missing,
        } = pinned;
        let marked = marked(&repo, &config.commit, &tree.files)?;
        let own = |path: &str| config.reads(path);
        // By Git's rule for a binary file.
        let binary = tree
            .files
            .iter()
            .filter(|(p, bytes)| own(p) && is_binary(bytes));
        let binary: BTreeSet<String> = binary.map(|(path, _)| path.clone()).collect();
        let left_out: BTreeSet<String> = marked.union(&binary).cloned().collect();
        let (mut texts, mut not_utf8) = (BTreeMap::new(), Vec::new());
        for (path, bytes) in &tree.files {
            let (text, replaced) = text_of(bytes);
            if replaced && own(path) && !left_out.contains(path) {
                not_utf8.push(path.clone());
            }
            texts.insert(path.clone(), text);
        }
        let missing_paths: BTreeSet<String> = missing.keys().cloned().collect();
        let reported = if config.trial {
            load_if_any(folder, "reported.jsonl")?
        } else {
            load(folder, "reported.jsonl")?
        };
        Ok(Opened {
            config,
            texts,
            missing,
            missing_paths,
            marked,
            binary,
            left_out,
            not_utf8,
            reported,
        })
    }

    pub(super) fn sample(&self) -> Result<Sample<'_>> {
        Sample::new(
            &self.texts,
            Setup {
                missing: &self.missing_paths,
                seed: &self.config.seed,
                url: &self.config.url,
                language: &self.config.language,
                left_out: &self.left_out,
                reported: &self.reported,
                batches: self.config.batches.clone(),
            },
        )
    }

    /// The questions in a folder. There are none in Rust, where no answer is complete, and none
    /// in a trial.
    pub(super) fn folders(&self, folder: &Path, sample: &Sample) -> Result<Option<Folders>> {
        let config = &self.config;
        if config.trial || config.language == "rust" {
            return Ok(None);
        }
        let draw = (&*config.seed, &*config.url, &*config.language);
        let text = load(folder, "folders.jsonl")?;
        let drawn_from = |path: &str| config.reads(path) && !self.left_out.contains(path);
        Folders::draw(&text, sample, draw, drawn_from).map(Some)
    }

    /// Whether a sealed file belongs to this folder.
    pub(super) fn sealed_here(&self, sealed: &Value) -> bool {
        let config = &self.config;
        !config.trial
            && sealed["url"] == *config.url
            && sealed["commit"] == *config.commit
            && sealed["language"] == *config.language
            && sealed["seed"] == *config.seed
    }
}

pub fn run(cache: &Path, folder: &Path, command: &[&str]) -> Result<String> {
    match command {
        ["cost", others @ ..] => return cost(folder, others),
        ["again", other, all @ ..] if matches!(all, [] | ["all"]) => {
            return score::files::again(cache, [folder, Path::new(other)], !all.is_empty())
        }
        ["score", other] => return score::files::score(cache, [folder, Path::new(other)]),
        _ => {}
    }
    let pinned = Pinned::open(cache, folder)?;
    if let ["copy", dest] = command {
        let Pinned {
            mut tree, missing, ..
        } = pinned;
        let dest = Path::new(dest);
        outside_worktrees(dest)?;
        tree.files.retain(|path, _| !missing.contains_key(path));
        tree.export(dest)?;
        commit(dest)?;
        let mut text = format!("{} files copied. Left out:", tree.files.len());
        let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
        for kind in missing.values() {
            *reasons.entry(kind).or_default() += 1;
        }
        for (kind, number) in reasons {
            let _ = write!(text, " {number} {kind},");
        }
        text.pop();
        for (path, kind) in &missing {
            let _ = write!(text, "\n  {path} ({kind})");
        }
        return Ok(text);
    }

    let opened = Opened::read(folder, pinned)?;
    let sample = opened.sample()?;
    let folders = opened.folders(folder, &sample)?;
    let config = &opened.config;
    let session = Session {
        folders,
        folder,
        trial: config.trial,
        no_whole: config.no_whole.clone(),
        units: sample.units(),
        sample,
    };
    match command {
        ["compare", "whole" | "whole-readers"]
        | ["check", "whole-first" | "whole-second" | "whole-settled" | "whole-reader-1" | "whole-reader-2"]
            if session.no_whole.is_some() =>
        {
            let reason = session.no_whole.unwrap_or_default();
            Err(format!("there are no whole answers here: {reason}"))
        }
        ["folders"] | ["compare", "folder" | "folder-readers"] => {
            let folders = session.folders()?;
            match command {
                ["folders"] => folders.write_sheets(&session.sample, folder),
                ["compare", "folder"] => folders.compare(&session.sample, folder),
                _ => folders.compare_readers(&session.sample, folder),
            }
        }
        ["check", name @ ("folder-first" | "folder-second" | "folder-settled" | "folder-reader-1"
        | "folder-reader-2")] => {
            let folders = session.folders()?;
            folders.check(&session.sample, folder, name)
        }
        ["units"] => session.write_units(),
        ["check", name] => session.check(name),
        ["compare", "units"] => session.compare(),
        ["compare", "whole"] => {
            let (counts, sheet, check) = session.compare_whole()?;
            session.sheet("whole-differences", &sheet)?;
            session.sheet("whole-check", &check)?;
            Ok(format!("{counts:#}"))
        }
        ["compare", "readers"] => session.compare_readers(),
        ["claims"] => session.claims(),
        ["compare", "whole-readers"] => Ok(format!("{:#}", session.whole_readers()?.counts)),
        ["next"] => Ok(match session.step()? {
            Step::Targets(count) => format!(
                "{count} places are for explore-review only, in sheets/targets.txt. \
                 Labellers must not open that file or targets.txt. \
                 The labels of all units so far are now fixed."
            ),
            Step::More(what) => format!("More {what} are needed. Add a batch to draw.json."),
            Step::Folders => "Answers in a folder are needed, see sheets/folder.txt.".into(),
            Step::Whole => {
                "Whole answers are needed, see sheets/whole.txt. Run `claims` first.".into()
            }
            Step::Done(_) => "Everything is there. The labels can be sealed.".into(),
        }),
        ["seal"] => {
            if config.trial {
                return Err("a trial is not sealed".into());
            }
            if folder.join("sealed.json").exists() {
                return Err("sealed.json exists already".into());
            }
            let Step::Done(mut sealed) = session.step()? else {
                return Err("something is still missing, see `next`".into());
            };
            sealed["commit"] = json!(config.commit);
            sealed["language"] = json!(config.language);
            sealed["generated_or_vendored"] = json!(opened.marked);
            sealed["binary"] = json!(opened.binary);
            sealed["not_utf8"] = json!(opened.not_utf8);
            sealed["not_in_the_copy"] = json!(opened.missing);
            let text = format!("{sealed:#}\n");
            save(folder, "sealed.json", &text)?;
            Ok(format!("sealed.json {}", hex(text.as_bytes())))
        }
        _ => Err("unknown command of sample".into()),
    }
}
