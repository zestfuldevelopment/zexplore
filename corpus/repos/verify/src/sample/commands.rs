//! The commands of the accuracy sample (EXP-ACC-001, EXP-ACC-005).
//!
//! The sealed folder of one repository holds these files:
//!
//! | File | Content |
//! | --- | --- |
//! | `draw.json` | `seed`, `url`, `commit`, `language` and `batches`, a list of `{pairs, names, lines}`. With `"trial": true` there are no quotas and only two whole answers. Rust has no whole answers |
//! | `reported.jsonl` | One reference that the engine reported on each line: `{"site": {"path", "line", "column"}, "target": {...}, "module": false, "evidence": "syntactic"}` |
//! | `first.txt`, `second.txt`, `settled.txt` | Labels of the units |
//! | `targets.txt` | `<path>:<line>:<column> symbol`, `nothing` or `unsure` on each line |
//! | `whole-first.txt`, `whole-second.txt`, `whole-settled.txt` | Whole answers |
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
use std::path::Path;

use serde_json::{json, Value};

use super::draw::Place;
use super::labels::{self, Fault, Role, Whole};
use super::readable;
use super::session::{Batch, Definitions, Holds, Roles, Sample, Setup, Unit, SYMBOLS};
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
    batches: Vec<Batch>,
}

fn load(folder: &Path, name: &str) -> Result<String> {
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

fn save(folder: &Path, name: &str, text: &str) -> Result<()> {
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
    Ok(Config {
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

fn told(name: &str, faults: Vec<Fault>) -> Result<()> {
    if faults.is_empty() {
        return Ok(());
    }
    let lines = faults.iter().map(|f| format!("\n  {}: {}", f.at, f.cause));
    Err(format!("{name}:{}", lines.collect::<String>()))
}

fn facts<'t>(name: &str, text: &'t str) -> Result<labels::Facts<'t>> {
    labels::facts(text).or_else(|faults| told(name, faults).map(|()| BTreeMap::new()))
}

/// The entries of one unit as written, with their notes.
fn written(text: &str, unit: usize) -> String {
    let number = unit.to_string();
    let own = |line: &&str| line.split_whitespace().next() == Some(&number);
    text.lines()
        .filter(own)
        .map(|line| format!("    {}\n", line.trim()))
        .collect()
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
}

impl Labels {
    fn read(
        sample: &Sample,
        units: &BTreeMap<usize, Unit>,
        folder: &Path,
        name: &str,
    ) -> Result<Labels> {
        let text = load(folder, name)?;
        let (roles, definitions, faults) = sample.read(units, &facts(name, &text)?);
        told(name, faults)?;
        Ok(Labels {
            text,
            roles,
            definitions,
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
    let positive = |(number, unit): (&usize, &Unit)| {
        (!one.symbols(*number, &unit.place).is_empty()).then_some(*number)
    };
    let positive = units.iter().filter_map(positive).collect();
    let (checked, asked) = sample.check(units, &differences, &positive);
    let counts = json!({
        "labelled_twice": twice.len(), "agree_on_kind": kind,
        "symbol_for_either": either, "agree_on_target": target,
        "reference_with_same_target": references, "agree_on_needs": needs,
        "differences": differences.len(), "check_asked_for": asked, "checked": checked.len()});
    Compared {
        differences,
        checked,
        counts,
    }
}

/// What has to happen next.
enum Step {
    Targets(usize),
    More(&'static str),
    Whole,
    Done(Value),
}

struct Session<'a> {
    folder: &'a Path,
    trial: bool,
    /// Whether the plan asks for whole answers in this language.
    asks_whole: bool,
    sample: Sample<'a>,
    units: BTreeMap<usize, Unit>,
}

impl Session<'_> {
    fn sheet(&self, name: &str, text: &str) -> Result<()> {
        save(self.folder, &format!("sheets/{name}.txt"), text)
    }

    fn show<'p>(&self, places: impl Iterator<Item = (usize, &'p Place)>) -> String {
        places
            .map(|(number, place)| self.sample.show(Some(number), place))
            .collect()
    }

    fn labels(&self, name: &str) -> Result<Labels> {
        Labels::read(&self.sample, &self.units, self.folder, name)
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
        )
    }

    fn write_units(&self) -> Result<String> {
        let second = self.second_units();
        let batches: BTreeSet<usize> = self.units.values().map(|unit| unit.batch).collect();
        for batch in &batches {
            for (name, units) in [("units", &self.units), ("second", &second)] {
                let units = units.iter().filter(|(_, unit)| unit.batch == *batch);
                let text = self.show(units.map(|(number, unit)| (*number, &unit.place)));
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
            differences += &self.sample.show(Some(*unit), &self.units[unit].place);
            differences += &written(&one.text, *unit);
            differences += "  or\n";
            differences += &written(&two.text, *unit);
        }
        for unit in &compared.checked {
            check += &self.sample.show(Some(*unit), &self.units[unit].place);
            check += &written(&one.text, *unit);
        }
        self.sheet("differences", &differences)?;
        self.sheet("check", &check)?;
        Ok(format!("{:#}", compared.counts))
    }

    /// The symbols of D by the answers in `text`, and whether it needs more lines.
    fn symbols(&self, name: &str, text: &str) -> Result<(BTreeMap<usize, Place>, bool)> {
        let settled = self.labels("settled.txt")?;
        let answers = answers(&load_if_any(self.folder, "targets.txt")?)?;
        let progress =
            self.sample
                .progress(&self.units, &settled.roles, &settled.definitions, &answers);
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
        let entries = facts(name, &text)?;
        let (first, _) = self.symbols("", "")?;
        let (all, _) = self.symbols(name, &text)?;
        let mut known = all.clone();
        known.retain(|number, _| first.contains_key(number) || entries.contains_key(number));
        let (found, faults) = self.sample.whole(&known, &entries, true);
        told(name, faults)?;
        if known.len() < all.len() {
            self.write_whole(&all)?;
            return Err(format!(
                "{name}: the answers so far are fine, but {} more are needed in place of \
                 those that are the same. See sheets/whole.txt.",
                all.len() - known.len()
            ));
        }
        Ok(found)
    }

    fn whole_of_second(&self) -> Result<BTreeMap<usize, Whole>> {
        let name = "whole-second.txt";
        let text = load(self.folder, name)?;
        let entries = facts(name, &text)?;
        let (found, faults) = self.sample.whole(&self.whole_second()?, &entries, false);
        told(name, faults)?;
        Ok(found)
    }

    fn compare_whole(&self) -> Result<(Value, String)> {
        let (one, two) = (self.whole("whole-first.txt")?, self.whole_of_second()?);
        let texts = ["whole-first.txt", "whole-second.txt"].map(|name| load(self.folder, name));
        let [first, second] = texts;
        let (first, second) = (first?, second?);
        let (symbols, _) = self.symbols("whole-first.txt", &first)?;
        let (mut agree, mut sheet) = (0, String::new());
        for (unit, answer) in &two {
            // `same` stands for the answer of the unit that it names.
            let own = match one.get(unit) {
                Some(Whole::Same(other)) => one.get(other),
                own => own,
            };
            if own == Some(answer) {
                agree += 1;
                continue;
            }
            sheet += &self.sample.show(Some(*unit), &symbols[unit]);
            sheet += &written(&first, *unit);
            sheet += "  or\n";
            sheet += &written(&second, *unit);
        }
        // One answer in ten that only the first labeller gave.
        let single = one.keys().filter(|unit| !two.contains_key(unit));
        let checked: Vec<&usize> = single.step_by(10).collect();
        for unit in &checked {
            sheet += "To check:\n";
            sheet += &self.sample.show(Some(**unit), &symbols[*unit]);
            sheet += &written(&first, **unit);
        }
        let counts = json!({"labelled_twice": two.len(), "agree": agree, "checked": checked.len()});
        Ok((counts, sheet))
    }

    fn step(&self) -> Result<Step> {
        let settled = self.labels("settled.txt")?;
        let entries = facts("settled.txt", &settled.text)?;
        let fixed = load_if_any(self.folder, "fixed.txt")?;
        told(
            "settled.txt",
            labels::changed(&entries, &facts("fixed.txt", &fixed)?),
        )?;

        let answers = answers(&load_if_any(self.folder, "targets.txt")?)?;
        let progress =
            self.sample
                .progress(&self.units, &settled.roles, &settled.definitions, &answers);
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
        let (mut whole, mut agreement) = (BTreeMap::new(), Value::Null);
        if self.asks_whole {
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
        }

        let (one, two) = (self.labels("first.txt")?, self.second_labels()?);
        let compared = compare_units(&self.sample, &self.units, &one, &two);
        let corrected = compared.checked.iter().filter(|n| !one.same(&settled, **n));
        let mut counts = compared.counts;
        counts["check_corrected"] = json!(corrected.count());
        // Only the check and the settling can change a label.
        let looked_at =
            |n: &usize| compared.checked.contains(n) || compared.differences.contains(n);
        let elsewhere = self
            .units
            .keys()
            .filter(|n| !looked_at(n) && !one.same(&settled, **n));
        counts["changed_elsewhere"] = json!(elsewhere.count());
        let mut sealed =
            self.sample
                .sealed(&progress, &settled.roles, &settled.definitions, &whole);
        sealed["agreement"] = json!({"units": counts, "whole": agreement});
        if !self.asks_whole {
            // Not an empty list: nobody was asked.
            sealed["d"] = Value::Null;
            sealed["d_not_asked"] = json!(NO_WHOLE);
        }
        Ok(Step::Done(sealed))
    }

    fn check(&self, name: &str) -> Result<String> {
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
            _ => return Err("check first, second or settled, or one of them after whole-".into()),
        };
        Ok(format!("ok: {count} units"))
    }
}

pub fn run(cache: &Path, folder: &Path, command: &[&str]) -> Result<String> {
    outside_worktrees(folder)?;
    outside_worktrees(cache)?;
    let config = config(folder)?;
    let id = format!("sample-{}", &hex(config.url.as_bytes())[..16]);
    let repo = fetch(cache, &id, &config.url, &config.commit)?;
    let mut tree = Tree::read(&repo, &config.commit)?;
    // Everything that the copy lacks, and what it is.
    let unreadable = tree.files.keys().filter(|path| !readable::readable(path));
    let mut missing: BTreeMap<String, &str> = unreadable.map(|p| (p.clone(), "file")).collect();
    missing.extend(
        tree.excluded
            .iter()
            .map(|(path, kind)| (path.clone(), *kind)),
    );

    if let ["copy", dest] = command {
        let dest = Path::new(dest);
        outside_worktrees(dest)?;
        tree.files.retain(|path, _| !missing.contains_key(path));
        tree.export(dest)?;
        let mut text = format!("{} files copied. Left out:", tree.files.len());
        for (path, kind) in &missing {
            let _ = write!(text, "\n  {path} ({kind})");
        }
        return Ok(text);
    }

    let marked = marked(&repo, &config.commit, &tree.files)?;
    let own = |path: &str| {
        let language = readable::grammar(path).map(|(language, _)| language);
        language == Some(config.language.as_str())
    };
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
    let sample = Sample::new(
        &texts,
        Setup {
            missing: &missing_paths,
            seed: &config.seed,
            url: &config.url,
            language: &config.language,
            left_out: &left_out,
            reported: &reported,
            batches: config.batches,
        },
    )?;
    let session = Session {
        folder,
        trial: config.trial,
        asks_whole: config.language != "rust",
        units: sample.units(),
        sample,
    };
    match command {
        ["compare", "whole"] | ["check", "whole-first" | "whole-second" | "whole-settled"]
            if !session.asks_whole =>
        {
            Err(format!("there are no whole answers here: {NO_WHOLE}"))
        }
        ["units"] => session.write_units(),
        ["check", name] => session.check(name),
        ["compare", "units"] => session.compare(),
        ["compare", "whole"] => {
            let (counts, sheet) = session.compare_whole()?;
            session.sheet("whole-differences", &sheet)?;
            Ok(format!("{counts:#}"))
        }
        ["next"] => Ok(match session.step()? {
            Step::Targets(count) => format!(
                "{count} places are for explore-review only, in sheets/targets.txt. \
                 Labellers must not open that file or targets.txt. \
                 The labels of all units so far are now fixed."
            ),
            Step::More(what) => format!("More {what} are needed. Add a batch to draw.json."),
            Step::Whole => "Whole answers are needed, see sheets/whole.txt.".into(),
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
            sealed["generated_or_vendored"] = json!(marked);
            sealed["binary"] = json!(binary);
            sealed["not_utf8"] = json!(not_utf8);
            sealed["not_in_the_copy"] = json!(missing);
            let text = format!("{sealed:#}\n");
            save(folder, "sealed.json", &text)?;
            Ok(format!("sealed.json {}", hex(text.as_bytes())))
        }
        _ => Err("unknown command of sample".into()),
    }
}
