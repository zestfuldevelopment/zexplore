//! Hands out the units of one repository, reads the labels, and says whether
//! more are needed (EXP-ACC-001, EXP-ACC-005).
//!
//! Everything is computed again from the files in the sealed folder, so the
//! folder is the only state. Nothing here says which draw a unit came from or
//! what the engine reported, except the sealed result.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::draw::{self, Place};
use super::labels::{self, Cause, Fault, Index, Role, Whole};
use crate::{hex, Result};

/// The quotas for one repository, from the plan.
const PAIRS: usize = 77;
const MOST_DRAWS: usize = 5 * PAIRS;
const NAMES: usize = 50;
const LINES: usize = 20;
pub const SYMBOLS: usize = 10;
/// A symbol whose name appears more often is passed over in D.
const MOST_USES: usize = 60;

/// Labels to check in each repository, at least.
const CHECKED: usize = 20;

/// How many more draws of A, names of B and lines of C one batch brings.
#[derive(Debug, Clone, Copy)]
pub struct Batch {
    pub pairs: usize,
    pub names: usize,
    pub lines: usize,
}

/// One reference that the engine reported.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Pair {
    site: Place,
    target: Place,
}

#[derive(Debug, Clone)]
struct Report {
    evidence: String,
    module: bool,
}

pub struct Unit {
    pub place: Place,
    /// Whether it is a whole line of C.
    pub line: bool,
    pub batch: usize,
}

/// Whether a place that an unmeasured site points to holds a measured symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Symbol,
    Nothing,
    Unsure,
}

pub struct Sample<'a> {
    pub index: Index<'a>,
    seed: String,
    url: String,
    pairs: Vec<(Pair, Report)>,
    names: Vec<Place>,
    lines: Vec<Place>,
    /// Words that are no names, for a few units that count for nothing.
    words: Vec<Place>,
    batches: Vec<Batch>,
    /// How often each name appears in the language's files.
    counts: BTreeMap<&'a str, usize>,
}

fn place(value: &Value) -> Option<Place> {
    let number = |key: &str| usize::try_from(value[key].as_u64()?).ok();
    Some(Place {
        path: value["path"].as_str()?.to_string(),
        line: number("line")?,
        column: number("column")?,
    })
}

fn shown(place: &Place) -> Value {
    json!({"path": place.path, "line": place.line, "column": place.column})
}

const EVIDENCE: [&str; 3] = ["inferred", "syntactic", "compiler_confirmed"];

/// Adds a reference. A pair that is reported twice keeps its strongest evidence.
fn merge(pairs: &mut BTreeMap<Pair, Report>, pair: Pair, report: Report) {
    let rank = |r: &Report| EVIDENCE.iter().position(|e| *e == r.evidence);
    let known = pairs.entry(pair).or_insert_with(|| report.clone());
    // If the engine also names a symbol there, that claim has to be looked at.
    known.module &= report.module;
    if rank(&report) > rank(known) {
        known.evidence = report.evidence;
    }
}

/// Reads the references that the engine reported, one JSON object on a line.
/// A message gives the line only, because the content is sealed.
fn reported(text: &str) -> Result<BTreeMap<Pair, Report>> {
    let mut pairs: BTreeMap<Pair, Report> = BTreeMap::new();
    for (at, line) in text.lines().enumerate() {
        let read = || -> Option<(Pair, Report)> {
            let value: Value = serde_json::from_str(line).ok()?;
            let keys: BTreeSet<&str> = value.as_object()?.keys().map(String::as_str).collect();
            if keys != BTreeSet::from(["evidence", "module", "site", "target"]) {
                return None;
            }
            let evidence = value["evidence"].as_str()?;
            let pair = Pair {
                site: place(&value["site"])?,
                target: place(&value["target"])?,
            };
            let module = value["module"].as_bool()?;
            EVIDENCE.contains(&evidence).then(|| {
                let evidence = evidence.to_string();
                (pair, Report { evidence, module })
            })
        };
        let (pair, report) =
            read().ok_or_else(|| format!("reported.jsonl: line {}: not a valid entry", at + 1))?;
        merge(&mut pairs, pair, report);
    }
    Ok(pairs)
}

/// Everything that decides which units are drawn.
pub struct Setup<'a, 't> {
    pub seed: &'t str,
    pub url: &'t str,
    pub language: &'t str,
    pub left_out: &'t BTreeSet<String>,
    pub missing: &'a BTreeSet<String>,
    pub reported: &'t str,
    pub batches: Vec<Batch>,
}

/// What is known once every unit so far has a label.
pub struct Progress<'s> {
    draws: Vec<Draw<'s>>,
    names: Vec<usize>,
    lines: Vec<usize>,
    /// Lines with a definition that D can ask about, in order.
    symbols: Vec<(usize, Place)>,
    /// Places that explore-review still has to look at.
    pub unanswered: BTreeSet<Place>,
    pub more_names: bool,
    pub more_lines: bool,
    lines_left: bool,
}

struct Draw<'s> {
    number: u64,
    pair: &'s Pair,
    report: &'s Report,
    unit: Option<usize>,
    counts: bool,
    /// Set if the draw is wrong whatever the label says.
    wrong: Option<&'static str>,
}

pub type Roles = BTreeMap<usize, Vec<Role>>;
pub type Definitions = BTreeMap<usize, Vec<Place>>;

impl<'a> Sample<'a> {
    pub fn new(files: &'a BTreeMap<String, String>, setup: Setup<'a, '_>) -> Result<Sample<'a>> {
        let units = draw::units(files, setup.language, setup.left_out)?;
        let index = Index::new(files, setup.missing);
        let mut counts = BTreeMap::new();
        for (_, word) in index.all(setup.language) {
            *counts.entry(word).or_default() += 1;
        }
        // A site elsewhere is outside the files that the plan draws from.
        let drawn_from = |path: &str| {
            let language = super::readable::grammar(path).map(|(language, _)| language);
            language == Some(setup.language) && !setup.left_out.contains(path)
        };
        let mut pairs: BTreeMap<Pair, Report> = BTreeMap::new();
        for (mut pair, report) in reported(setup.reported)? {
            if !drawn_from(&pair.site.path) {
                continue;
            }
            pair.site = index.normal(&pair.site);
            if !report.module {
                pair.target = index.normal(&pair.target);
            }
            merge(&mut pairs, pair, report);
        }
        Ok(Sample {
            index,
            pairs: pairs.into_iter().collect(),
            words: draw::ordered(setup.seed, "words", setup.url, units.words),
            names: draw::ordered(setup.seed, "B", setup.url, units.names),
            lines: draw::ordered(setup.seed, "C", setup.url, units.lines),
            seed: setup.seed.to_string(),
            url: setup.url.to_string(),
            batches: setup.batches,
            counts,
        })
    }

    /// The draws of A in the first `batches` batches.
    fn draws(&self, batches: usize) -> Vec<(u64, &(Pair, Report))> {
        let count: usize = self.batches[..batches].iter().map(|b| b.pairs).sum();
        (1..=count.min(MOST_DRAWS) as u64)
            .filter_map(|number| {
                let at = draw::position(&self.seed, &self.url, number, self.pairs.len())?;
                Some((number, &self.pairs[at]))
            })
            .collect()
    }

    /// The names of B or the lines of C in the first `batches` batches.
    fn first(all: &[Place], sizes: impl Iterator<Item = usize>) -> &[Place] {
        &all[..sizes.sum::<usize>().min(all.len())]
    }

    fn drawn_names(&self, batches: usize) -> &[Place] {
        Self::first(&self.names, self.batches[..batches].iter().map(|b| b.names))
    }

    /// One word for every ten draws of A and B.
    fn drawn_words(&self, batches: usize) -> &[Place] {
        let sizes = self.batches[..batches].iter();
        Self::first(&self.words, sizes.map(|b| (b.pairs + b.names).div_ceil(10)))
    }

    fn drawn_lines(&self, batches: usize) -> &[Place] {
        Self::first(&self.lines, self.batches[..batches].iter().map(|b| b.lines))
    }

    /// Every unit handed out so far, by its number. A later batch only adds
    /// numbers at the end.
    pub fn units(&self) -> BTreeMap<usize, Unit> {
        let mut units = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for batch in 1..=self.batches.len() {
            let sites = self
                .draws(batch)
                .into_iter()
                .map(|(_, (pair, _))| &pair.site);
            let names: BTreeSet<Place> = sites
                .filter(|site| !self.index.word(site).is_empty())
                .chain(self.drawn_names(batch))
                .chain(self.drawn_words(batch))
                .filter(|place| !seen.contains(*place))
                .cloned()
                .collect();
            let lines = self.drawn_lines(batch).iter();
            let lines: Vec<Place> = lines.filter(|p| !seen.contains(*p)).cloned().collect();
            // In an order of their own, so that nothing shows where a name came from.
            let names = draw::ordered(&self.seed, "names", &self.url, names.into_iter().collect());
            for (places, line) in [(names, false), (lines, true)] {
                for place in places {
                    seen.insert(place.clone());
                    units.insert(units.len() + 1, Unit { place, line, batch });
                }
            }
        }
        units
    }

    /// Some units in an order of their own.
    fn shuffled(&self, draw: &str, numbers: impl Iterator<Item = usize>) -> Vec<usize> {
        let key =
            |number: usize| hex(format!("{}:{draw}:{}:{number}", self.seed, self.url).as_bytes());
        let mut keyed: Vec<(String, usize)> = numbers.map(|n| (key(n), n)).collect();
        keyed.sort();
        keyed.into_iter().map(|(_, number)| number).collect()
    }

    /// One unit in five of each batch, for the second labeller.
    pub fn second(&self, units: &BTreeMap<usize, Unit>) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for batch in 1..=self.batches.len() {
            let numbers = units.iter().filter(|(_, unit)| unit.batch == batch);
            let order = self.shuffled("second", numbers.map(|(number, _)| *number));
            let count = order.len().div_ceil(5);
            out.extend(order.into_iter().take(count));
        }
        out
    }

    /// The labels that explore-review checks although nobody disagreed: a tenth
    /// of each batch and at least 20 in all, which makes 40 for a language. Half of
    /// them are in `positive`, and either half fills a gap in the other. Also
    /// returns how many were asked for.
    pub fn check(
        &self,
        units: &BTreeMap<usize, Unit>,
        disagreed: &BTreeSet<usize>,
        positive: &BTreeSet<usize>,
    ) -> (BTreeSet<usize>, usize) {
        let (mut out, mut asked) = (BTreeSet::new(), 0);
        for batch in 1..=self.batches.len() {
            let numbers = units.iter().filter(|(_, unit)| unit.batch == batch);
            let agreed = numbers
                .map(|(number, _)| *number)
                .filter(|number| !disagreed.contains(number));
            let (yes, no): (Vec<usize>, Vec<usize>) = self
                .shuffled("check", agreed)
                .into_iter()
                .partition(|number| positive.contains(number));
            let tenth = (yes.len() + no.len()).div_ceil(10);
            let want = tenth.max(CHECKED.saturating_sub(out.len()));
            let from_no = (want / 2).min(no.len());
            let from_yes = (want - from_no).min(yes.len());
            let from_no = (want - from_yes).min(no.len());
            asked = out.len() + want;
            out.extend(yes.into_iter().take(from_yes));
            out.extend(no.into_iter().take(from_no));
        }
        (out, asked)
    }

    /// Reads the labels of every unit.
    pub fn read(
        &self,
        units: &BTreeMap<usize, Unit>,
        facts: &labels::Facts,
    ) -> (Roles, Definitions, Vec<Fault>) {
        let of = |line: bool| -> BTreeMap<usize, &Place> {
            let units = units.iter().filter(|(_, unit)| unit.line == line);
            units.map(|(number, unit)| (*number, &unit.place)).collect()
        };
        let (roles, mut faults) = labels::read(facts, &of(false), |place, e| {
            labels::roles(&self.index, place, e)
        });
        let (definitions, more) = labels::read(facts, &of(true), |place, e| {
            labels::definitions(&self.index, place, e)
        });
        faults.extend(more);
        faults.extend(labels::unknown(facts, units));
        (roles, definitions, faults)
    }

    /// Counts what qualifies, from the start of every order.
    pub fn progress(
        &self,
        units: &BTreeMap<usize, Unit>,
        roles: &Roles,
        definitions: &Definitions,
        answers: &BTreeMap<Place, Holds>,
    ) -> Progress<'_> {
        let numbers: BTreeMap<&Place, usize> = units
            .iter()
            .map(|(number, unit)| (&unit.place, *number))
            .collect();
        let batches = self.batches.len();
        let mut unanswered = BTreeSet::new();
        let (mut draws, mut counted) = (Vec::new(), 0);
        for (number, (pair, report)) in self.draws(batches) {
            if counted == PAIRS {
                break;
            }
            let mut draw = Draw {
                number,
                pair,
                report,
                unit: numbers.get(&pair.site).copied(),
                counts: true,
                wrong: None,
            };
            let own = draw.unit.and_then(|unit| roles.get(&unit));
            let whole_file = report.module && (pair.target.line, pair.target.column) == (1, 1);
            if !self.index.exists(&pair.site)
                || !(whole_file && self.index.files.contains_key(&pair.target.path)
                    || self.index.exists(&pair.target))
            {
                draw.wrong = Some("a place that does not exist");
            } else if self.index.word(&pair.site).is_empty() {
                // No name starts there, so the site can name no measured symbol.
                draw.counts = !whole_file;
                draw.wrong = (!whole_file).then_some("a site where no name starts");
            } else if own.is_some_and(|roles| unmeasured(roles)) {
                let holds = if whole_file {
                    Some(Holds::Nothing)
                } else {
                    answers.get(&pair.target).copied()
                };
                match holds {
                    Some(Holds::Nothing) => draw.counts = false,
                    Some(Holds::Symbol) => {
                        draw.wrong = Some("a symbol that the name does not mean")
                    }
                    Some(Holds::Unsure) => draw.wrong = Some("a target that could not be settled"),
                    None => drop(unanswered.insert(pair.target.clone())),
                }
            }
            counted += usize::from(draw.counts);
            draws.push(draw);
        }
        let all_drawn = self.pairs.is_empty() || self.draws(batches).len() == MOST_DRAWS;

        let mut names = Vec::new();
        for place in self.drawn_names(batches) {
            let is = |role: &Role| matches!(role, Role::Reference { .. });
            let number = numbers[place];
            if names.len() < NAMES && roles.get(&number).is_some_and(|r| r.iter().any(is)) {
                names.push(number);
            }
        }
        let (mut lines, mut symbols) = (Vec::new(), Vec::new());
        for place in self.drawn_lines(batches) {
            let number = numbers[place];
            let Some(symbol) = definitions.get(&number).and_then(|found| found.first()) else {
                continue;
            };
            if lines.len() < LINES {
                lines.push(number);
            }
            if self.named(symbol) <= MOST_USES {
                symbols.push((number, symbol.clone()));
            }
        }
        let names_left = self.drawn_names(batches).len() < self.names.len();
        let lines_left = self.drawn_lines(batches).len() < self.lines.len();
        Progress {
            more_names: counted < PAIRS && !all_drawn || names.len() < NAMES && names_left,
            more_lines: lines.len() < LINES && lines_left,
            lines_left,
            draws,
            names,
            lines,
            symbols,
            unanswered,
        }
    }

    /// How often the name of a symbol appears, its definition included.
    fn named(&self, symbol: &Place) -> usize {
        let word = self.index.word(symbol);
        self.counts.get(word).copied().unwrap_or(0)
    }

    /// The symbols of D by the number of their line, which is also the order
    /// in which they were drawn. At most one in five has a name that appears nowhere
    /// else: an answer about it can leave nothing out. One that `facts` calls the same as another
    /// makes room for the next. Also says if more lines are needed for that.
    pub fn symbols(
        &self,
        progress: &Progress,
        facts: &labels::Facts,
        most: usize,
    ) -> (BTreeMap<usize, Place>, bool) {
        let same = |number: &usize| {
            let entries = facts.get(number).map(Vec::as_slice);
            matches!(entries, Some([words]) if words[0] == "same")
        };
        let (mut out, mut own, mut unused) = (BTreeMap::new(), 0, 0);
        for (number, place) in &progress.symbols {
            if own == most {
                break;
            }
            // None at all if the lexer takes the name for a keyword, as in a method `catch`.
            if self.named(place) <= 1 {
                if unused == most / 5 {
                    continue;
                }
                unused += usize::from(!same(number));
            }
            own += usize::from(!same(number));
            out.insert(*number, place.clone());
        }
        (out, own < most && progress.lines_left)
    }

    /// Reads the whole answers.
    pub fn whole(
        &self,
        symbols: &BTreeMap<usize, Place>,
        facts: &labels::Facts,
        sees_all: bool,
    ) -> (BTreeMap<usize, Whole>, Vec<Fault>) {
        let (found, mut faults) = labels::read(facts, symbols, |place, e| {
            labels::whole(&self.index, place, e, sees_all)
        });
        for (number, answer) in &found {
            // It must name another unit that has an answer of its own.
            if let Whole::Same(other) = answer {
                if !matches!(found.get(other), Some(Whole::Uses(_))) {
                    let at = format!("unit {number}");
                    faults.push(Fault {
                        at,
                        cause: Cause::Invalid,
                    });
                }
            }
        }
        faults.extend(labels::unknown(facts, symbols));
        (found, faults)
    }

    /// The result that the scorer reads. It holds engine output.
    pub fn sealed(
        &self,
        progress: &Progress,
        roles: &Roles,
        definitions: &Definitions,
        whole: &BTreeMap<usize, Whole>,
    ) -> Value {
        let role = |role: &Role| match role {
            Role::Local => json!({"role": "local"}),
            Role::External => json!({"role": "external"}),
            Role::Keyword => json!({"role": "none"}),
            Role::Unmeasured => json!({"role": "unmeasured"}),
            Role::Definition => json!({"role": "definition"}),
            Role::Unresolvable => json!({"role": "unresolvable"}),
            Role::Reference {
                kind,
                dispatch,
                target,
                requires,
            } => json!({
                "role": "reference", "kind": kind, "dispatch": dispatch,
                "target": shown(target), "requires": requires}),
        };
        let units = self.units();
        let counted = progress.draws.iter().filter(|draw| draw.counts).count();
        let draws: Vec<Value> = progress
            .draws
            .iter()
            .map(|draw| {
                json!({
            "number": draw.number, "site": shown(&draw.pair.site),
            "target": shown(&draw.pair.target), "evidence": draw.report.evidence,
            "unit": draw.unit, "counts": draw.counts, "wrong": draw.wrong})
            })
            .collect();
        let labels: BTreeMap<String, Value> = units
            .iter()
            .map(|(number, unit)| {
                let mut value = shown(&unit.place);
                if unit.line {
                    let found = definitions.get(number).into_iter().flatten();
                    value["defines"] = found.map(shown).collect();
                } else {
                    value["roles"] = roles.get(number).into_iter().flatten().map(role).collect();
                }
                (format!("{number:06}"), value)
            })
            .collect();
        let answers: Vec<Value> = progress
            .symbols
            .iter()
            .filter_map(|(number, symbol)| {
                let Whole::Uses(uses) = whole.get(number)? else {
                    return None;
                };
                let uses: Vec<Value> = uses
                    .iter()
                    .map(|u| {
                        let mut value = shown(&u.place);
                        value["kind"] = json!(u.kind);
                        value["via"] = json!(u.via);
                        value
                    })
                    .collect();
                Some(json!({"unit": number, "symbol": shown(symbol),
                "name": self.index.word(symbol), "uses": uses}))
            })
            .collect();
        json!({
            "schema_version": 1, "url": self.url, "seed": self.seed,
            "reported_pairs": self.pairs.len(),
            "a": {"counted": counted, "left_out": progress.draws.len() - counted,
                  "undetermined": counted < PAIRS, "draws": draws},
            "b": progress.names, "c": progress.lines, "d": answers,
            "units": labels,
        })
    }

    /// The places that explore-review looks at, in an order of their own.
    pub fn targets(&self, progress: &Progress) -> Vec<Place> {
        let places = progress.unanswered.iter().cloned().collect();
        draw::ordered(&self.seed, "targets", &self.url, places)
    }

    /// Two lines for a worksheet: the number and place, and the source with the
    /// place marked. A unit that is a whole line says so.
    pub fn show(&self, number: Option<usize>, place: &Place) -> String {
        let text = self.index.line(&place.path, place.line).unwrap_or("");
        let (at, marked) = if place.column == 0 {
            (" (whole line)".to_string(), window(text, 0, 0))
        } else {
            let start = place.column - 1;
            let word = self.index.word(place).len();
            (
                format!(":{}", place.column),
                window(text, start, start + word),
            )
        };
        let number = number.map_or(String::new(), |number| format!("{number} "));
        format!("{number}{}:{}{at}\n    {marked}\n", place.path, place.line)
    }
}

fn unmeasured(roles: &[Role]) -> bool {
    let reference = |role: &Role| matches!(role, Role::Reference { .. });
    roles.contains(&Role::Unmeasured) && !roles.iter().any(reference)
}

/// At most 200 bytes on each side of a place, so that a minified line stays short.
fn window(text: &str, from: usize, to: usize) -> String {
    let mut start = from.saturating_sub(200);
    let mut end = (to + 200).min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    while !text.is_char_boundary(end) {
        end += 1;
    }
    let cut = |cut: bool| if cut { "[...]" } else { "" };
    let (before, after) = (cut(start > 0), cut(end < text.len()));
    if to == 0 {
        return format!("{}{after}", &text[..end]);
    }
    format!(
        "{before}{}>>{}<<{}{after}",
        &text[start..from],
        &text[from..to],
        &text[to..end]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 200 lines `def f7(): return g7`, where every `g` is a use of `f0`.
    fn files() -> BTreeMap<String, String> {
        let text: String = (0..200)
            .map(|i| format!("def f{i}(): return g{i}\n"))
            .collect();
        [("m.py".to_string(), text)].into()
    }

    fn at(line: usize, column: usize) -> Place {
        let path = "m.py".to_string();
        Place { path, line, column }
    }

    #[test]
    fn exp_acc_001_quotas_refill_from_the_settled_labels() {
        let files = files();
        let nothing_missing = BTreeSet::new();
        let index = Index::new(&files, &nothing_missing);
        let uses = index
            .all("python")
            .filter(|(_, word)| word.starts_with('g'));
        let reported: String = uses
            .map(|(site, _)| {
                let pair = json!({"site": shown(&site), "target": shown(&at(1, 5)),
                    "module": false, "evidence": "syntactic"});
                format!("{pair}\n")
            })
            .collect();
        let sample = |lines| {
            let batch = Batch {
                pairs: 100,
                names: 150,
                lines,
            };
            let left_out = BTreeSet::new();
            Sample::new(
                &files,
                Setup {
                    seed: "00ff",
                    url: "https://example.invalid/demo",
                    language: "python",
                    left_out: &left_out,
                    missing: &nothing_missing,
                    reported: &reported,
                    batches: vec![batch],
                },
            )
            .unwrap()
        };
        let labels = |sample: &Sample| {
            let units = sample.units();
            let (mut roles, mut definitions) = (Roles::new(), Definitions::new());
            for (number, unit) in &units {
                let use_of = Role::Reference {
                    kind: "calls".into(),
                    dispatch: false,
                    target: at(1, 5),
                    requires: "syntax".into(),
                };
                if unit.line {
                    definitions.insert(*number, vec![at(unit.place.line, 5)]);
                } else if unit.place.column == 5 {
                    roles.insert(*number, vec![Role::Definition]);
                } else {
                    roles.insert(*number, vec![use_of]);
                }
            }
            (units, roles, definitions)
        };
        let none = BTreeMap::new();

        let small = sample(20);
        let (units, mut roles, mut definitions) = labels(&small);
        let before = small.progress(&units, &roles, &definitions, &none);
        let counted = |p: &Progress| p.draws.iter().filter(|draw| draw.counts).count();
        assert_eq!((before.names.len(), before.lines.len()), (NAMES, LINES));
        assert_eq!((counted(&before), before.draws.len()), (PAIRS, PAIRS));
        assert!(!before.more_names && !before.more_lines);

        // Settling says that one name of B is local, one line defines nothing, and one
        // site of A is unmeasured with nothing at its target.
        let (name, line) = (before.names[0], before.lines[0]);
        let site = before.draws[0].unit.unwrap();
        roles.insert(site, vec![Role::Unmeasured]);
        roles.insert(name, vec![Role::Local]);
        definitions.insert(line, vec![]);
        let nothing = [(at(1, 5), Holds::Nothing)].into();
        assert_ne!(site, name);
        let after = small.progress(&units, &roles, &definitions, &nothing);
        assert!(!after.names.contains(&name) && after.names.len() == NAMES);
        assert_eq!(counted(&after), PAIRS);
        assert!(after.draws.len() > PAIRS && !after.more_names);
        // All 20 lines were handed out, so the missing one needs another batch.
        assert!(after.lines.len() == LINES - 1 && after.more_lines);

        // With more lines at hand, the next one in order takes the place.
        let large = sample(30);
        let (units, roles, mut definitions) = labels(&large);
        let before = large.progress(&units, &roles, &definitions, &none).lines;
        definitions.insert(before[0], vec![]);
        let after = large.progress(&units, &roles, &definitions, &none);
        assert_eq!(after.lines[..LINES - 1], before[1..]);
        assert!(after.lines.len() == LINES && !after.more_lines);
    }
}
