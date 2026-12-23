//! Which answers explore-review reads again after scoring, and the sheets for that.
//!
//! These are all answers in A, D and E that are wrong or overclaimed in one of the three results,
//! every label that proves a complete answer false, and as many right answers, but at least 20 for
//! the language. See "After scoring" in the plan.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{
    array, at, of, text, Drawn, Graded, Kind, Repository, Use, BAD, DECIDE, READINGS, SCOPES,
};
use crate::sample::draw::Place;
use crate::sample::session::{Sample, CHECKED};
use crate::{hex, Result};

/// An answer that can be read again. The number is that of its unit, or of its question in E.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Answer {
    pub part: Kind,
    pub number: usize,
    /// Wrong or overclaimed in one of the three results.
    pub bad: bool,
}

/// What is read again in each repository.
pub struct Chosen {
    pub answers: [Vec<Answer>; 2],
    /// Right ones that the plan asks for. There can be fewer.
    pub asked: usize,
}

impl Repository {
    /// Every answer that has a grade, by the sealed labels.
    fn graded(&self) -> Result<Vec<Answer>> {
        let mut found: Vec<Answer> = Vec::new();
        let mut add = |part: Kind, number: usize, bad: bool| {
            let known = found
                .iter_mut()
                .find(|a| (a.part, a.number) == (part, number));
            match known {
                Some(answer) => answer.bad |= bad,
                None => found.push(Answer { part, number, bad }),
            }
        };
        for reading in 0..DECIDE {
            for (part, number) in self.proven(reading, false)?.by {
                add(part, number, true);
            }
            for draw in array(&self.sealed["a"], "draws")? {
                // Without a unit the place does not exist, and there is nothing to read.
                let Some(unit) = draw["unit"].as_u64() else {
                    continue;
                };
                if let Some(Graded::As(grade)) = self.grade(draw, reading, false)? {
                    add(Kind::Unit, unit as usize, grade != Drawn::Right);
                }
            }
            for (claim, value) in self.whole.iter().zip(self.asked("d")) {
                for scope in SCOPES {
                    let Some(given) = self.claimed(scope, value)? else {
                        continue;
                    };
                    let expected =
                        self.expected(scope, &claim.by(reading, false, &self.whole_corrected));
                    let bad = expected.iter().any(|uses| !uses.is_subset(given));
                    add(Kind::Whole, claim.number, bad);
                }
            }
            for (claim, value) in self.folders.iter().zip(self.asked("e")) {
                let given = places(&value["reported"])?;
                let expected =
                    self.expected("whole", &claim.by(reading, false, &self.folders_corrected));
                let bad = expected.iter().any(|uses| !uses.is_subset(&given));
                add(Kind::Folder, claim.number, bad);
            }
        }
        Ok(found)
    }

    /// The symbols of D or the questions of E, as sealed.
    pub(super) fn asked(&self, part: &str) -> impl Iterator<Item = &Value> {
        let all = if part == "d" {
            &self.sealed["d"]
        } else {
            &self.sealed["e"]["answers"]
        };
        all.as_array().into_iter().flatten()
    }

    /// The uses in an answer of D that claims to be complete.
    fn claimed(&self, scope: &str, asked: &Value) -> Result<Option<&BTreeSet<Place>>> {
        let key = (scope.to_string(), text(asked, "name")?.to_string());
        let answer = self.answers.get(&key).filter(|answer| answer.complete);
        Ok(answer.map(|answer| &answer.uses))
    }

    /// The sites that each reader lists and that the scope holds.
    fn expected(&self, scope: &str, labels: &[&Option<Vec<Use>>]) -> Vec<BTreeSet<Place>> {
        let there = |label: &&Option<Vec<Use>>| {
            let uses = label.iter().flatten().filter(|u| self.there(scope, u));
            uses.map(|u| u.place.clone()).collect()
        };
        labels.iter().map(there).collect()
    }

    /// An order of its own, which says nothing about the grade.
    fn key(&self, what: &str) -> String {
        let sealed = &self.sealed;
        let word = |key: &str| sealed[key].as_str().unwrap_or_default();
        hex(format!("{}:again:{}:{what}", word("seed"), word("url")).as_bytes())
    }

    /// In an order that does not say whose each one is.
    fn mixed(&self, number: usize, lines: BTreeSet<String>) -> String {
        let mut lines: Vec<String> = lines.into_iter().collect();
        lines.sort_by_key(|line| self.key(&format!("{number}:{line}")));
        lines.join("  or\n")
    }

    /// Every target that the labels and the engine name for a site, and what is needed to find it.
    fn unit_sheet(&self, sample: &Sample, number: usize) -> Result<String> {
        let unit = &self.sealed["units"][format!("{number:06}")];
        let (mut targets, mut needs) = (BTreeSet::new(), BTreeSet::new());
        let mut declared = BTreeSet::new();
        let labels = [&unit["roles"], &unit["disputed"]];
        for role in labels.into_iter().filter_map(Value::as_array).flatten() {
            if role["target"].is_null() {
                targets.insert(format!("  no target: {}\n", text(role, "role")?));
                continue;
            }
            let target = at(&role["target"])?;
            let new_name = role["role"] == "alias";
            let what = if new_name {
                "a new name for"
            } else {
                "the target is"
            };
            targets.insert(format!("  {what} {}", sample.show(None, &target)));
            declared.insert(target);
            declared.extend(places(&role["also"])?);
            if let Some(requires) = role["requires"].as_str() {
                needs.insert(format!("  it needs {requires}\n"));
            }
        }
        let mut drawn = false;
        for draw in array(&self.sealed["a"], "draws")? {
            if draw["unit"] != number {
                continue;
            }
            drawn = true;
            let target = at(&draw["target"])?;
            for reading in 0..DECIDE {
                match self.grade(draw, reading, false)? {
                    Some(Graded::As(Drawn::Wrong)) if !declared.contains(&target) => {
                        targets.insert(format!("  the target is {}", sample.show(None, &target)));
                    }
                    // The engine said that the written code is enough.
                    Some(Graded::As(Drawn::Overclaimed)) => {
                        needs.insert("  it needs syntax\n".into());
                    }
                    _ => {}
                }
            }
        }
        let place = at(unit)?;
        if !drawn {
            // Its label proves a complete answer false. The engine may name nothing here.
            let pairs = self.pairs.keys().filter(|(site, _)| *site == place);
            let given: Vec<&Place> = pairs.map(|(_, target)| target).collect();
            if given.is_empty() {
                targets.insert("  no target\n".into());
            }
            for target in given
                .into_iter()
                .filter(|target| !declared.contains(*target))
            {
                targets.insert(format!("  the target is {}", sample.show(None, target)));
            }
        }
        let site = sample.show_unit(number, &place);
        Ok(site + &self.mixed(number, targets) + &self.mixed(number, needs))
    }

    /// The sites that all lists have, and apart from them those that only some have.
    fn claim_sheet(&self, sample: &Sample, answer: &Answer) -> Result<String> {
        let whole = answer.part == Kind::Whole;
        let (claims, part) = if whole {
            (&self.whole, "d")
        } else {
            (&self.folders, "e")
        };
        let mut both = claims.iter().zip(self.asked(part));
        let (claim, asked) = both
            .find(|(claim, _)| claim.number == answer.number)
            .ok_or(BAD)?;
        let (mut all, mut some) = (BTreeSet::new(), BTreeSet::new());
        let labels = of(&claim.own, claim.other.as_ref(), 0);
        for scope in if whole { &SCOPES[..] } else { &SCOPES[..1] } {
            let given = match whole {
                true => self.claimed(scope, asked)?.cloned(),
                false => Some(places(&asked["reported"])?),
            };
            let mut lists = self.expected(scope, &labels);
            lists.extend(given);
            let any: BTreeSet<Place> = lists.iter().flatten().cloned().collect();
            let shared = |site: &&Place| lists.iter().all(|list| list.contains(site));
            let (yes, no): (Vec<&Place>, Vec<&Place>) = any.iter().partition(shared);
            all.extend(yes.into_iter().cloned());
            some.extend(no.into_iter().cloned());
        }
        let mut sheet = sample.show(Some(answer.number), &at(&asked["symbol"])?);
        if !whole {
            sheet += &format!("  in the folder {}\n", text(asked, "folder")?);
        }
        for (title, sites) in [
            (
                "  in every list:\n",
                all.difference(&some).collect::<Vec<_>>(),
            ),
            ("  in some lists only:\n", some.iter().collect()),
        ] {
            if !sites.is_empty() {
                sheet += title;
            }
            for site in sites {
                sheet += &format!("  {}", sample.show(None, site));
            }
        }
        Ok(sheet)
    }

    /// The text of one of the three sheets, in the order of the numbers.
    pub fn sheet(&self, sample: &Sample, answers: &[Answer], part: Kind) -> Result<String> {
        let mut own: Vec<&Answer> = answers.iter().filter(|a| a.part == part).collect();
        own.sort();
        let entries = own.into_iter().map(|answer| match part {
            Kind::Unit => self.unit_sheet(sample, answer.number),
            _ => self.claim_sheet(sample, answer),
        });
        entries.collect()
    }
}

fn places(value: &Value) -> Result<BTreeSet<Place>> {
    value.as_array().ok_or(BAD)?.iter().map(at).collect()
}

/// Chooses what is read again. With `all_of_a`, that is every graded unit of A too.
pub fn choose(both: &[Repository; 2], all_of_a: bool) -> Result<Chosen> {
    debug_assert_eq!(READINGS.len(), DECIDE + 1);
    let mut answers = [Vec::new(), Vec::new()];
    let mut right = Vec::new();
    for (at, repository) in both.iter().enumerate() {
        for answer in repository.graded()? {
            if answer.bad {
                answers[at].push(answer);
            } else {
                let key = repository.key(&format!("{:?}:{}", answer.part, answer.number));
                right.push((key, at, answer));
            }
        }
    }
    right.sort_by(|one, two| one.0.cmp(&two.0));
    let asked = CHECKED.max(answers.iter().map(Vec::len).sum());
    for (place, (_, at, answer)) in right.into_iter().enumerate() {
        if place < asked || all_of_a && answer.part == Kind::Unit {
            answers[at].push(answer);
        }
    }
    Ok(Chosen { answers, asked })
}
