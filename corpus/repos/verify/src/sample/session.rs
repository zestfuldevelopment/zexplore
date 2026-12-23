//! Hands out the units of one repository, reads the labels, and says whether
//! more are needed (EXP-ACC-001, EXP-ACC-005).
//!
//! Everything is computed again from the files in the sealed folder, so the
//! folder is the only state. Nothing here says which draw a unit came from or
//! what the engine reported, except the sealed result.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::draw::{self, Place};
use super::labels::{self, Cause, Defined, Fault, Index, Role, Use, Whole};
use crate::{hex, Result};

/// The quotas for one repository, from the plan.
const PAIRS: usize = 77;
const MOST_DRAWS: usize = 5 * PAIRS;
const NAMES: usize = 50;
const LINES: usize = 20;
pub const SYMBOLS: usize = 10;
/// A symbol whose name appears more often is passed over in D.
pub const MOST_USES: usize = 60;
/// Fewer complete claims that are a test, in one repository, show nothing about the others.
pub const TESTS: usize = 5;

/// Labels to check in each repository, at least.
pub const CHECKED: usize = 20;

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

pub(super) fn place(value: &Value) -> Option<Place> {
    let number = |key: &str| usize::try_from(value[key].as_u64()?).ok();
    Some(Place {
        path: value["path"].as_str()?.to_string(),
        line: number("line")?,
        column: number("column")?,
    })
}

pub(super) fn shown(place: &Place) -> Value {
    json!({"path": place.path, "line": place.line, "column": place.column})
}

pub(super) fn shown_roles(roles: &[Role]) -> Value {
    let places = |places: &[Place]| places.iter().map(shown).collect::<Vec<_>>();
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
            also,
            requires,
        } => json!({
            "role": "reference", "kind": kind, "dispatch": dispatch,
            "target": shown(target), "also": places(also), "requires": requires}),
        Role::Alias { target, also } => json!({
            "role": "alias", "target": shown(target), "also": places(also)}),
    };
    roles.iter().map(role).collect()
}

pub(super) fn shown_definitions(found: &[Defined]) -> Value {
    let found = found.iter().map(|defined| {
        let needs = ["syntax", "expansion"][usize::from(defined.expansion)];
        let mut value = shown(&defined.place);
        value["requires"] = json!(needs);
        value
    });
    found.collect()
}

pub(super) fn shown_uses(uses: &[Use]) -> Value {
    let uses = uses.iter().map(|u| {
        let mut value = shown(&u.place);
        value["kind"] = json!(u.kind);
        value["via"] = json!(u.via);
        value
    });
    uses.collect()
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
    /// By reading, in the order of `READINGS`. None once a reading has all its draws.
    verdicts: [Option<Verdict>; 3],
}

/// Every result is worked out three times: strictly, where the engine has to match both readers,
/// and with the decisions of each reader alone. The worst of them is the result, so that a
/// disagreement never improves it.
const READINGS: [&str; 3] = ["strict", "reader_1", "reader_2"];

pub type Roles = BTreeMap<usize, Vec<Role>>;
pub type Definitions = BTreeMap<usize, Vec<Defined>>;

/// The decisions of the second reader where the two readers do not agree. The settled labels hold
/// those of the first. See `READINGS` for how both count.
#[derive(Default)]
pub struct Disputed {
    pub roles: Roles,
    pub definitions: Definitions,
}

/// What one label says about a draw of A.
#[derive(Clone, Copy)]
struct Verdict {
    counts: bool,
    /// Set if the draw is wrong whatever the target is.
    wrong: Option<&'static str>,
    /// Whether explore-review has to look at the target first.
    ask: bool,
}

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

    /// The place of the name itself, behind an opening quote, `r#` or `#`.
    pub fn normal(&self, place: &Place) -> Place {
        self.index.normal(place)
    }

    pub fn word(&self, place: &Place) -> &str {
        self.index.word(place)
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

    /// Reads the labels of every unit that is not `unsure`.
    pub fn read(
        &self,
        units: &BTreeMap<usize, Unit>,
        facts: &labels::Facts,
        unsure: &BTreeSet<usize>,
    ) -> (Roles, Definitions, Vec<Fault>) {
        let of = |line: bool| -> BTreeMap<usize, &Place> {
            let units = units.iter();
            let units =
                units.filter(|(number, unit)| unit.line == line && !unsure.contains(number));
            units.map(|(number, unit)| (*number, &unit.place)).collect()
        };
        let (roles, mut faults) = labels::read(facts, &of(false), |place, e| {
            labels::roles(
                &self.index,
                place,
                &labels::repeated(&self.index, place, e)?,
            )
        });
        let (definitions, more) = labels::read(facts, &of(true), |place, e| {
            labels::definitions(&self.index, place, e)
        });
        faults.extend(more);
        faults.extend(labels::unknown(facts, units));
        (roles, definitions, faults)
    }

    /// The units that a labeller could not decide. An entry for a name repeats it here too.
    pub fn unsure(&self, units: &BTreeMap<usize, Unit>, facts: &labels::Facts) -> BTreeSet<usize> {
        let is = |number: &usize, unit: &Unit| match facts.get(number).map(Vec::as_slice) {
            Some([words]) if unit.line => words.as_slice() == ["unsure"],
            Some([words]) => words.as_slice() == [self.index.word(&unit.place), "unsure"],
            _ => false,
        };
        let units = units.iter().filter(|(number, unit)| is(number, unit));
        units.map(|(number, _)| *number).collect()
    }

    /// Counts what qualifies, from the start of every order.
    pub fn progress(
        &self,
        units: &BTreeMap<usize, Unit>,
        roles: &Roles,
        definitions: &Definitions,
        disputed: &Disputed,
        answers: &BTreeMap<Place, Holds>,
    ) -> Progress<'_> {
        let numbers: BTreeMap<&Place, usize> = units
            .iter()
            .map(|(number, unit)| (&unit.place, *number))
            .collect();
        let batches = self.batches.len();
        let mut unanswered = BTreeSet::new();
        let (mut draws, mut counted) = (Vec::new(), [0; READINGS.len()]);
        for (number, (pair, report)) in self.draws(batches) {
            if counted.iter().all(|n| *n == PAIRS) {
                break;
            }
            // A site is a name, so a unit that is a whole line is never its unit.
            let unit = numbers.get(&pair.site).copied();
            let unit = unit.filter(|unit| !units[unit].line);
            let mut verdict = Verdict {
                counts: true,
                wrong: None,
                ask: false,
            };
            let mut verdicts = [verdict; READINGS.len()];
            let whole_file = report.module && (pair.target.line, pair.target.column) == (1, 1);
            if !self.index.exists(&pair.site)
                || !(whole_file && self.index.files.contains_key(&pair.target.path)
                    || self.index.exists(&pair.target))
            {
                verdict.wrong = Some("a place that does not exist");
                verdicts = [verdict; READINGS.len()];
            } else if self.index.word(&pair.site).is_empty() {
                // No name starts there, so the site can name no measured symbol.
                verdict.counts = !whole_file;
                verdict.wrong = (!whole_file).then_some("a site where no name starts");
                verdicts = [verdict; READINGS.len()];
            } else {
                let label = |roles: &Roles| {
                    let own = unit.and_then(|unit| roles.get(&unit));
                    own.map(|roles| judged(roles, pair, whole_file, answers))
                };
                let (one, two) = (label(roles), label(&disputed.roles));
                if one.iter().chain(&two).any(|verdict| verdict.ask) {
                    unanswered.insert(pair.target.clone());
                }
                if let Some(one) = one {
                    verdicts = [one; READINGS.len()];
                }
                if let (Some(one), Some(two)) = (one, two) {
                    let strict = &mut verdicts[0];
                    strict.counts = one.counts || two.counts;
                    strict.wrong = one.wrong.or(two.wrong);
                    if one.counts != two.counts {
                        strict.wrong = Some("a site where the readers do not agree that it counts");
                    }
                    verdicts[2] = two;
                }
            }
            let mut draw = Draw {
                number,
                pair,
                report,
                unit,
                verdicts: verdicts.map(Some),
            };
            for (verdict, counted) in draw.verdicts.iter_mut().zip(&mut counted) {
                verdict.take_if(|_| *counted == PAIRS);
                *counted += usize::from(verdict.is_some_and(|v| v.counts));
            }
            draws.push(draw);
        }
        let all_drawn = self.pairs.is_empty() || self.draws(batches).len() == MOST_DRAWS;

        let mut names = Vec::new();
        for place in self.drawn_names(batches) {
            let is = |role: &Role| matches!(role, Role::Reference { .. });
            let number = numbers[place];
            let labels = [roles.get(&number), disputed.roles.get(&number)];
            if names.len() < NAMES && labels.into_iter().flatten().flatten().any(is) {
                names.push(number);
            }
        }
        let (mut lines, mut symbols) = (Vec::new(), Vec::new());
        for place in self.drawn_lines(batches) {
            let number = numbers[place];
            let labels = [definitions.get(&number), disputed.definitions.get(&number)];
            let Some(Defined { place: symbol, .. }) = labels.into_iter().flatten().flatten().next()
            else {
                continue;
            };
            if lines.len() < LINES {
                lines.push(number);
            }
            // D asks only about a symbol that is not in doubt.
            if labels[1].is_none() && self.named(symbol) <= MOST_USES {
                symbols.push((number, symbol.clone()));
            }
        }
        let names_left = self.drawn_names(batches).len() < self.names.len();
        let lines_left = self.drawn_lines(batches).len() < self.lines.len();
        Progress {
            more_names: counted.iter().any(|n| *n < PAIRS) && !all_drawn
                || names.len() < NAMES && names_left,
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

    /// How often each name of `names` appears, for those that D can ask about and that something
    /// else names. An answer about any other name can leave nothing out, or is not asked for.
    pub fn testable<'n>(&self, names: impl Iterator<Item = &'n str>) -> BTreeSet<&'n str> {
        let named = |name: &&str| self.counts.get(name).copied().unwrap_or(0);
        names
            .filter(|n| (2..=MOST_USES).contains(&named(n)))
            .collect()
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
        disputed: &Disputed,
        whole: &BTreeMap<usize, Whole>,
        whole_disputed: &BTreeMap<usize, Whole>,
    ) -> Value {
        let units = self.units();
        let draws = progress.draws.iter().map(|draw| {
            let mut value = json!({
                "number": draw.number, "site": shown(&draw.pair.site),
                "target": shown(&draw.pair.target), "evidence": draw.report.evidence,
                "unit": draw.unit});
            for (name, verdict) in READINGS.iter().zip(&draw.verdicts) {
                value[name] = verdict.map_or(
                    Value::Null,
                    |v| json!({"counts": v.counts, "wrong": v.wrong}),
                );
            }
            value
        });
        let mut a = json!({"draws": draws.collect::<Value>()});
        let mut undetermined = false;
        for (at, name) in READINGS.iter().enumerate() {
            let own: Vec<Verdict> = progress
                .draws
                .iter()
                .filter_map(|d| d.verdicts[at])
                .collect();
            let counted = own.iter().filter(|v| v.counts).count();
            a[name] = json!({"counted": counted, "left_out": own.len() - counted,
                "undetermined": counted < PAIRS});
            undetermined |= counted < PAIRS;
        }
        a["undetermined"] = json!(undetermined);
        let labels: BTreeMap<String, Value> = units
            .iter()
            .map(|(number, unit)| {
                let mut value = shown(&unit.place);
                // The second reader's decision, if it is another one.
                let other = [
                    disputed
                        .definitions
                        .get(number)
                        .map(|d| shown_definitions(d)),
                    disputed.roles.get(number).map(|r| shown_roles(r)),
                ];
                value["disputed"] = other.into_iter().flatten().next().unwrap_or(Value::Null);
                if unit.line {
                    value["defines"] = definitions
                        .get(number)
                        .map_or(json!([]), |d| shown_definitions(d));
                } else {
                    value["roles"] = roles.get(number).map_or(json!([]), |r| shown_roles(r));
                }
                (format!("{number:06}"), value)
            })
            .collect();
        let answers: Vec<Value> = progress
            .symbols
            .iter()
            .filter_map(|(number, symbol)| {
                let list = |whole: &BTreeMap<usize, Whole>| {
                    let Whole::Uses(uses) = whole.get(number)? else {
                        return None;
                    };
                    Some(shown_uses(uses))
                };
                Some(json!({"unit": number, "symbol": shown(symbol),
                    "name": self.index.word(symbol), "uses": list(whole)?,
                    "disputed": list(whole_disputed)}))
            })
            .collect();
        json!({
            "schema_version": 1, "url": self.url, "seed": self.seed,
            "reported_pairs": self.pairs.len(),
            "a": a,
            "b": progress.names, "c": progress.lines, "d": answers,
            "units": labels,
        })
    }

    /// Whether the readers see the second labeller's answer first, so that the order does not say
    /// whose it is.
    pub fn swapped(&self, unit: usize) -> bool {
        let text = format!("{}:readers:{}:{unit}", self.seed, self.url);
        hex(text.as_bytes()).as_bytes()[0] % 2 == 1
    }

    /// The places that explore-review looks at, in an order of their own.
    pub fn targets(&self, progress: &Progress) -> Vec<Place> {
        let places = progress.unanswered.iter().cloned().collect();
        draw::ordered(&self.seed, "targets", &self.url, places)
    }

    /// Two lines for a worksheet: the number and place, and the source with the
    /// place marked. A unit that is a whole line says so. The engine can also give a place that
    /// does not exist, and then the second line says that.
    pub fn show(&self, number: Option<usize>, place: &Place) -> String {
        self.printed(number, place, "")
    }

    /// The same for a unit to label. A name stands beside its place, because its entry repeats it.
    pub fn show_unit(&self, number: usize, place: &Place) -> String {
        let name = match place.column {
            0 => String::new(),
            _ => format!(" {}", self.index.word(place)),
        };
        self.printed(Some(number), place, &name)
    }

    fn printed(&self, number: Option<usize>, place: &Place, name: &str) -> String {
        let text = self.index.line(&place.path, place.line).unwrap_or("");
        // Only a unit can be a whole line, and it has a number.
        let line = place.column == 0 && number.is_some();
        let (at, marked) = if line {
            (" (whole line)".to_string(), window(text, 0, 0))
        } else if !self.index.exists(place) {
            let nothing = "(this place does not exist in the source)".to_string();
            (format!(":{}", place.column), nothing)
        } else {
            let start = place.column - 1;
            let word = self.index.word(place).len();
            (
                format!(":{}", place.column),
                window(text, start, start + word),
            )
        };
        let number = number.map_or(String::new(), |number| format!("{number} "));
        format!(
            "{number}{}:{}{at}{name}\n    {marked}\n",
            place.path, place.line
        )
    }
}

/// The declarations of the symbols that a new name in an import stands for, if it is one.
fn new_name(roles: &[Role]) -> Option<Vec<&Place>> {
    let mut named = Vec::new();
    for role in roles {
        let Role::Alias { target, also } = role else {
            return None;
        };
        named.push(target);
        named.extend(also);
    }
    (!named.is_empty()).then_some(named)
}

/// Judges a draw of A by the label of its site.
fn judged(
    roles: &[Role],
    pair: &Pair,
    whole_file: bool,
    answers: &BTreeMap<Place, Holds>,
) -> Verdict {
    let (mut counts, mut wrong, mut ask) = (true, None, false);
    if unmeasured(roles) {
        let holds = if whole_file {
            Some(Holds::Nothing)
        } else {
            answers.get(&pair.target).copied()
        };
        match holds {
            Some(Holds::Nothing) => counts = false,
            Some(Holds::Symbol) => wrong = Some("a symbol that the name does not mean"),
            Some(Holds::Unsure) => wrong = Some("a target that could not be settled"),
            None => ask = true,
        }
    } else if let Some(named) = new_name(roles) {
        // As in the fixtures: the target is ignored here, and anything else is wrong.
        counts = !named.contains(&&pair.target);
        wrong = counts.then_some("another symbol at a new name");
    }
    Verdict { counts, wrong, ask }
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
                    also: vec![],
                    requires: "syntax".into(),
                };
                if unit.line {
                    let place = at(unit.place.line, 5);
                    let expansion = false;
                    definitions.insert(*number, vec![Defined { place, expansion }]);
                } else if unit.place.column == 5 {
                    roles.insert(*number, vec![Role::Definition]);
                } else {
                    roles.insert(*number, vec![use_of]);
                }
            }
            (units, roles, definitions)
        };
        let (none, sure) = (BTreeMap::new(), Disputed::default());
        let none_whole = BTreeMap::new();

        let small = sample(20);
        let (units, mut roles, mut definitions) = labels(&small);
        let before = small.progress(&units, &roles, &definitions, &sure, &none);
        let strict_of = |draw: &Draw| draw.verdicts[0].unwrap();
        let counted = |p: &Progress| p.draws.iter().filter(|draw| strict_of(draw).counts).count();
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
        let after = small.progress(&units, &roles, &definitions, &sure, &nothing);
        assert!(!after.names.contains(&name) && after.names.len() == NAMES);
        assert_eq!(counted(&after), PAIRS);
        assert!(after.draws.len() > PAIRS && !after.more_names);
        // All 20 lines were handed out, so the missing one needs another batch.
        assert!(after.lines.len() == LINES - 1 && after.more_lines);

        // The two readers do not agree on the same three. The first still says what the settled
        // labels say, and the second what they said before. Each one counts, against the engine.
        let place = units[&line].place.clone();
        let use_of = roles[&after.names[0]].clone();
        let doubt = Disputed {
            roles: [(site, use_of.clone()), (name, use_of)].into(),
            definitions: [(
                line,
                vec![Defined {
                    place,
                    expansion: false,
                }],
            )]
            .into(),
        };
        let strict = small.progress(&units, &roles, &definitions, &doubt, &nothing);
        assert_eq!(
            (&strict.names, &strict.lines),
            (&before.names, &before.lines)
        );
        assert!(before.symbols.iter().any(|(number, _)| *number == line));
        assert!(strict.symbols.iter().all(|(number, _)| *number != line));
        // One more draw than the strict result needs, because the first reader leaves one out.
        assert_eq!(strict.draws.len(), PAIRS + 1);
        let last = strict.draws.last().unwrap();
        assert!(last.verdicts[0].is_none() && last.verdicts[1].is_some());
        for draw in &strict.draws[..PAIRS] {
            assert_eq!(strict_of(draw).wrong.is_some(), draw.unit == Some(site));
        }
        let sealed = small.sealed(
            &strict,
            &roles,
            &definitions,
            &doubt,
            &none_whole,
            &none_whole,
        );
        let unit = |number: usize| &sealed["units"][format!("{number:06}")];
        assert_eq!(unit(name)["roles"][0]["role"], "local");
        assert_eq!(unit(name)["disputed"][0]["role"], "reference");
        assert_eq!(unit(line)["disputed"][0]["line"], units[&line].place.line);
        assert_eq!(unit(after.names[0])["disputed"], Value::Null);

        // The first reader's label fits what the engine said, and the second one's does not.
        let site = before.draws[1].unit.unwrap();
        let other = Role::Alias {
            target: at(9, 5),
            also: vec![],
        };
        let doubt = Disputed {
            roles: [(site, vec![other])].into(),
            definitions: Definitions::new(),
        };
        let strict = small.progress(&units, &roles, &definitions, &doubt, &nothing);
        let draw = strict.draws.iter().find(|d| d.unit == Some(site)).unwrap();
        let wrong = Some("another symbol at a new name");
        assert_eq!(
            draw.verdicts.map(|v| v.unwrap().wrong),
            [wrong, None, wrong]
        );

        // The order in which the readers see two answers does not say whose they are.
        let swapped = (1..=40).filter(|unit| small.swapped(*unit)).count();
        assert!((10..=30).contains(&swapped), "{swapped}");

        // With more lines at hand, the next one in order takes the place.
        let large = sample(30);
        let (units, roles, mut definitions) = labels(&large);
        let before = large
            .progress(&units, &roles, &definitions, &sure, &none)
            .lines;
        definitions.insert(before[0], vec![]);
        let after = large.progress(&units, &roles, &definitions, &sure, &none);
        assert_eq!(after.lines[..LINES - 1], before[1..]);
        assert!(after.lines.len() == LINES && !after.more_lines);
    }

    /// What one label alone would give, and what both give together, for labels made at random. A
    /// result is worse with fewer draws than needed, or with more wrong ones.
    #[test]
    fn exp_acc_005_a_disagreement_never_improves_the_result() {
        let files = files();
        let none = BTreeSet::new();
        let index = Index::new(&files, &none);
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
        let setup = Setup {
            seed: "00ff",
            url: "https://example.invalid/demo",
            language: "python",
            left_out: &none,
            missing: &none,
            reported: &reported,
            batches: vec![Batch {
                pairs: 100,
                names: 0,
                lines: 0,
            }],
        };
        let sample = Sample::new(&files, setup).unwrap();
        let units = sample.units();
        let nothing = [(at(1, 5), Holds::Nothing)].into();
        let use_of = |line: usize| Role::Reference {
            kind: "calls".into(),
            dispatch: false,
            target: at(line, 5),
            also: vec![],
            requires: "syntax".into(),
        };
        // Whether too few draws count, and how many are wrong, in one reading.
        let result = |progress: &Progress, labels: &[&Roles], reading: usize| {
            let own = progress.draws.iter();
            let own = own.filter_map(|d| Some((d, d.verdicts[reading]?)));
            let counted = own.filter(|(_, verdict)| verdict.counts);
            let (mut count, mut wrong) = (0, 0);
            for (draw, verdict) in counted {
                let right = |roles: &&Roles| match &roles[&draw.unit.unwrap()][0] {
                    Role::Reference { target, .. } => *target == draw.pair.target,
                    _ => false,
                };
                count += 1;
                wrong += usize::from(verdict.wrong.is_some() || !labels.iter().all(right));
            }
            (count < PAIRS, wrong)
        };
        let mut state: u64 = 7;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % below
        };
        let definitions = Definitions::new();
        let mut undetermined = BTreeMap::new();
        for round in 0..300 {
            let one: Roles = units
                .keys()
                .map(|unit| {
                    let role = match random(20) {
                        0..4 => Role::Unmeasured,
                        4 => use_of(9),
                        _ => use_of(1),
                    };
                    (*unit, vec![role])
                })
                .collect();
            // In the first rounds the second reader changes one label only.
            let mut two = one.clone();
            for unit in units.keys() {
                if round >= 100 && random(8) == 0 || round as usize % units.len() + 1 == *unit {
                    let role = [use_of(1), use_of(9), Role::Unmeasured][random(3) as usize].clone();
                    two.insert(*unit, vec![role]);
                }
            }
            let mut disputed = Disputed {
                roles: two.clone(),
                definitions: Definitions::new(),
            };
            disputed.roles.retain(|unit, roles| one[unit] != *roles);
            let sure = Disputed::default();
            let run = |roles: &Roles, disputed: &Disputed| {
                sample.progress(&units, roles, &definitions, disputed, &nothing)
            };
            let alone = [&one, &two].map(|roles| result(&run(roles, &sure), &[roles], 0));
            let both = run(&one, &disputed);
            let readings = [
                result(&both, &[&one, &two], 0),
                result(&both, &[&one], 1),
                result(&both, &[&two], 2),
            ];
            assert_eq!(readings[1..], alone, "round {round}");
            let sealed = sample.sealed(
                &both,
                &one,
                &definitions,
                &disputed,
                &BTreeMap::new(),
                &BTreeMap::new(),
            );
            let too_few = sealed["a"]["undetermined"].as_bool().unwrap();
            assert_eq!(too_few, readings.iter().any(|r| r.0), "round {round}");
            // The case that the strict reading alone would miss.
            let case = (readings[0].0, alone[0].0 || alone[1].0);
            *undetermined.entry(case).or_insert(0) += 1;
        }
        assert!(
            undetermined.contains_key(&(false, true)),
            "{undetermined:?}"
        );
        assert!(
            undetermined.contains_key(&(false, false)),
            "{undetermined:?}"
        );
    }

    /// `p` is a new name for `parse`, which has two signatures and a body. `parse_config` is a
    /// similar name.
    #[test]
    fn exp_acc_005_a_new_name_in_an_import_counts_for_nothing() {
        let config = "export function parse(a: string): void;\n\
                      export function parse(a: number): void;\n\
                      export function parse(a: any) {}\n\
                      export function parse_config() {}\n";
        let app = "import { parse as p } from './config';\n";
        let files: BTreeMap<String, String> = [("config.ts", config), ("app.ts", app)]
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .into();
        let (site, new_name) = (10, 19);
        // From the new name to the body, a signature, the similar name and the whole file.
        let pairs = [
            (site, 3, 17, false),
            (new_name, 3, 17, false),
            (new_name, 1, 17, false),
            (new_name, 4, 17, false),
            (new_name, 1, 1, true),
        ];
        let reported = pairs.map(|(from, line, column, module)| {
            let site = json!({"path": "app.ts", "line": 1, "column": from});
            let target = json!({"path": "config.ts", "line": line, "column": column});
            let pair = json!({"site": site, "target": target, "module": module,
                "evidence": "syntactic"});
            format!("{pair}\n")
        });
        let none = BTreeSet::new();
        let setup = Setup {
            seed: "00ff",
            url: "https://example.invalid/demo",
            language: "typescript",
            left_out: &none,
            missing: &none,
            reported: &reported.concat(),
            batches: vec![Batch {
                pairs: 60,
                names: 99,
                lines: 0,
            }],
        };
        let sample = Sample::new(&files, setup).unwrap();
        let units = sample.units();
        let label = |unit: &Unit| match (&*unit.place.path, unit.place.column) {
            ("app.ts", 10) => "imports config.ts:3 syntax also config.ts:1 also config.ts:2",
            ("app.ts", 19) => "alias config.ts:3 parse also config.ts:1 also config.ts:2",
            _ => "none",
        };
        let text = units.iter().map(|(n, unit)| {
            let word = sample.index.word(&unit.place);
            format!("{n} {word} {}\n", label(unit))
        });
        let text: String = text.collect();
        let (roles, definitions, faults) = {
            let facts = labels::facts(&text).unwrap();
            sample.read(&units, &facts, &BTreeSet::new())
        };
        assert_eq!(faults, []);
        let sure = Disputed::default();
        let progress = sample.progress(&units, &roles, &definitions, &sure, &BTreeMap::new());

        let mut seen = BTreeMap::new();
        for draw in &progress.draws {
            let (site, target) = (draw.pair.site.column, draw.pair.target.line);
            let key = (site, target, draw.report.module);
            let verdict = draw.verdicts[0].unwrap();
            seen.insert(key, (verdict.counts, verdict.wrong));
        }
        let wrong = (true, Some("another symbol at a new name"));
        let expected = [
            ((site, 3, false), (true, None)),
            ((new_name, 3, false), (false, None)),
            ((new_name, 1, false), (false, None)),
            ((new_name, 4, false), wrong),
            ((new_name, 1, true), wrong),
        ];
        assert_eq!(seen, expected.into());
        // Only the old name is a reference in B.
        let names = progress.names.iter().map(|n| units[n].place.column);
        assert_eq!(names.collect::<Vec<_>>(), [site]);

        let none = BTreeMap::new();
        let sealed = sample.sealed(&progress, &roles, &definitions, &sure, &none, &none);
        let labels = sealed["units"].as_object().unwrap().values();
        let role = |column: usize| {
            let mut labels = labels.clone();
            let here = |l: &&Value| l["path"] == "app.ts" && l["column"] == column;
            labels.find(here).unwrap()["roles"][0].clone()
        };
        assert_eq!(role(new_name)["role"], "alias");
        assert_eq!(role(site)["also"][0]["line"], 1);
        assert_eq!(role(site)["also"][1]["line"], 2);
    }
}
