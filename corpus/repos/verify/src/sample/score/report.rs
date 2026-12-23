//! The figures and the sentences of the report. See "Floors" and "What is reported" in the plan.
//! It names no file and no symbol, except in the list of corrections.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use super::again::{choose, Answer};
use super::stats::{figure, upper, Count};
use super::{
    counted, Claims, Grades, Kind, Outcome, Repository, Search, BAD, DECIDE, LINES, MOST_WRONG,
    NAMES, PAIRS, READINGS, SYMBOLS, TESTS,
};
use crate::Result;

const NOT_WORSE: &str = "not shown to be under 5%, which is not the same as shown to be worse";
const RUST: &str =
    "Complete answers about references: not tested, because the engine never gives one.";
const COPY: &str = "a copy with only the files zexplore can read";

/// What a part comes to. A later one is worse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Met,
    NotShown,
    Undetermined,
    NotMet,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Status::Met => "met",
            Status::NotShown => "not shown",
            Status::Undetermined => "undetermined",
            Status::NotMet => "not met",
        }
    }
}

/// A share as a percentage. A bound is rounded up, so that it never looks better than it is.
fn percent(share: f64) -> String {
    format!("{:.1}%", (share * 1000.0 - 1e-9).ceil() / 10.0)
}

/// One part of the report: its result, and each reading.
struct Part {
    status: Status,
    value: Value,
    /// For the headline.
    says: String,
}

/// A result, how bad it is among others with the same one, its figures and its sentence.
type Reading = ((Status, i64), Value, String);

/// Works a part out in every reading. The worst of the first three is the result.
fn worst(read: impl Fn(usize) -> Result<Reading>) -> Result<Part> {
    let mut readings = Map::new();
    let mut result: Option<((Status, i64), String)> = None;
    for (at, name) in READINGS.iter().enumerate() {
        let (status, mut value, says) = read(at)?;
        if at < DECIDE {
            value["result"] = json!(status.0.text());
            if result.as_ref().is_none_or(|(worst, _)| status > *worst) {
                result = Some((status, says));
            }
        }
        readings.insert(name.to_string(), value);
    }
    let ((status, _), says) = result.ok_or(BAD)?;
    let value = json!({"result": status.text(), "says": says, "readings": readings});
    Ok(Part {
        status,
        value,
        says,
    })
}

fn draws(both: &[Repository; 2], corrected: bool) -> Result<Part> {
    worst(|reading| {
        let [one, two] = both;
        let found = [
            one.draws(reading, corrected)?,
            two.draws(reading, corrected)?,
        ];
        let bad = found.each_ref().map(|f| f.bad());
        let all = |count: [usize; 2]| -> [Count; 2] {
            [0, 1].map(|at| (count[at].min(found[at].all.sum()), found[at].all.sum()))
        };
        let of = |grade: fn(&Grades) -> usize| found.each_ref().map(|f| grade(&f.all));
        let classes: BTreeSet<&String> = found.iter().flat_map(|f| f.by_evidence.keys()).collect();
        let classes = classes.into_iter().map(|class| {
            let own = found
                .each_ref()
                .map(|f| f.by_evidence.get(class).copied().unwrap_or_default());
            let share = |grade: fn(&Grades) -> usize| {
                figure(own.each_ref().map(|g| (grade(g), g.sum())), None)
            };
            let value =
                json!({"wrong": share(|g| g.wrong), "overclaimed": share(|g| g.overclaimed)});
            (class.clone(), value)
        });
        let undetermined = found.iter().any(|f| f.undetermined);
        let total = bad[0] + bad[1];
        let status = if undetermined {
            Status::Undetermined
        } else if total > MOST_WRONG {
            Status::NotMet
        } else {
            Status::Met
        };
        let repositories = [0, 1].map(|at| {
            let of = found[at].all.sum();
            // Without draws nothing is ruled out.
            let bound = if of == 0 { 1.0 } else { upper(bad[at], of, 0.05) };
            let mut value = json!({"wrong": found[at].all.wrong, "overclaimed": found[at].all.overclaimed,
                "right": found[at].all.right, "added_by_corrections": found[at].added,
                "left_out": found[at].left_out, "under_with_95_percent": percent(bound)});
            if bound >= 0.05 {
                value["says"] = json!(NOT_WORSE);
            }
            if found[at].undetermined {
                value["undetermined"] = json!(true);
            }
            value
        });
        let value = json!({"wrong_or_overclaimed": figure(all(bad), Some(PAIRS)),
            "wrong": figure(all(of(|g| g.wrong)), Some(PAIRS)),
            "overclaimed": figure(all(of(|g| g.overclaimed)), Some(PAIRS)),
            "by_evidence": classes.collect::<Map<_, _>>(), "repositories": repositories.to_vec()});
        let drawn = found[0].all.sum() + found[1].all.sum();
        let mut says = format!(
            "Wrong or overclaimed references: {}, {total} of {drawn}, at most {MOST_WRONG} allowed.",
            status.text()
        );
        if undetermined {
            says = format!(
                "Wrong or overclaimed references: undetermined, because a repository has fewer \
                 than {PAIRS} draws that count, or the engine failed there. {total} of {drawn} \
                 were wrong or overclaimed."
            );
        }
        Ok(((status, total as i64), value, says))
    })
}

/// B or C. It has no floor.
fn search(both: &[Repository; 2], key: &str, corrected: bool) -> Result<Value> {
    let quota = if key == "b" { NAMES } else { LINES };
    let mut readings = Map::new();
    for (at, name) in READINGS.iter().enumerate() {
        let [one, two] = both;
        let found = [
            one.search(key, at, corrected)?,
            two.search(key, at, corrected)?,
        ];
        let share = |of: fn(&Search) -> &BTreeMap<Outcome, usize>, full| {
            let count = |f: &Search| {
                let all = of(f);
                let own = all.get(&Outcome::Found).copied().unwrap_or_default();
                (own, all.values().sum())
            };
            figure(found.each_ref().map(count), full)
        };
        let repositories = found.each_ref().map(|f| {
            json!({"all": counted(&f.all), "need_only_syntax": counted(&f.syntax),
                "with_several": f.several, "taken_out_by_corrections": f.left})
        });
        let value = json!({"found": share(|f| &f.all, Some(quota)),
            "found_of_those_that_need_only_syntax": share(|f| &f.syntax, None),
            "repositories": repositories.to_vec()});
        readings.insert(name.to_string(), value);
    }
    Ok(json!({"readings": readings}))
}

/// Whether complete claims left something out.
fn claimed(found: &[Claims; 2]) -> Status {
    if found.iter().any(|f| f.incomplete + f.elsewhere > 0) {
        Status::NotMet
    } else if found.iter().any(|f| f.open > 0) {
        Status::Undetermined
    } else if found.iter().all(|f| f.tests >= TESTS) {
        Status::Met
    } else {
        Status::NotShown
    }
}

/// More that left something out is worse, and then fewer tests.
fn badness(found: &[Claims; 2]) -> i64 {
    let each = found
        .iter()
        .map(|f| 1000 * (f.incomplete + f.elsewhere) as i64 - f.tests as i64);
    each.sum()
}

/// The sentence about complete claims, with the bound for the number that was really tested.
fn claims_say(status: Status, found: &[Claims; 2]) -> String {
    let sum = |of: fn(&Claims) -> usize| of(&found[0]) + of(&found[1]);
    let (tests, incomplete) = (sum(|f| f.tests), sum(|f| f.incomplete));
    let complete = sum(|f| f.complete);
    let (elsewhere, open) = (sum(|f| f.elsewhere), sum(|f| f.open));
    let mut says = format!("{}. ", status.text());
    if elsewhere > 0 {
        says += &format!(
            "Complete answers about references that lack a use which another sample labelled: \
             {elsewhere}. "
        );
        if complete == 0 {
            return says.trim_end().to_string();
        }
    }
    if open > 0 {
        says += &format!(
            "Complete answers that lack a use which another sample labelled, perhaps because it \
             is linked through a file that is not there: {open}. "
        );
        if complete == 0 {
            return says.trim_end().to_string();
        }
    }
    says += &match (complete, incomplete) {
        (0, _) => "Not tested: no answer about references claimed to be complete.".to_string(),
        (_, 0) if tests == 0 => format!(
            "None of the {complete} complete claims about references could have left something out."
        ),
        (_, 0) => format!(
            "{tests} complete claims about references were a test: none of {tests} false, up to \
             {:.0}% possible.",
            // Whole percent, rounded up.
            (upper(0, tests, 0.05) * 100.0).ceil()
        ),
        _ => format!(
            "{incomplete} of {complete} complete claims about references left something out."
        ),
    };
    says
}

fn claims_value(found: &[Claims; 2], full: Option<usize>) -> Value {
    let share = |of: fn(&Claims) -> Count, full| figure(found.each_ref().map(of), full);
    let repositories = found.each_ref().map(|f| {
        json!({"asked": f.asked, "complete": f.complete, "a_test": f.tests,
            "complete_but_no_test": f.complete - f.tests, "left_something_out": f.incomplete,
            "proven_false_by_another_sample": f.elsewhere,
            "uses_without_a_label": f.not_labelled, "why_partial": f.reasons})
    });
    json!({
        "complete_of_all_queries": share(|f| (f.complete, f.asked), full),
        "left_something_out_of_all_queries": share(|f| (f.incomplete, f.asked), full),
        "left_something_out_of_complete_claims": share(|f| (f.incomplete, f.complete), None),
        "repositories": repositories.to_vec()})
}

/// D in the whole repositories or in the copies.
fn whole(both: &[Repository; 2], scope: &str, corrected: bool) -> Result<Part> {
    let mut part = worst(|reading| {
        let [one, two] = both;
        let found = [
            one.whole(scope, reading, corrected)?,
            two.whole(scope, reading, corrected)?,
        ];
        let status = claimed(&found);
        let mut says = claims_say(status, &found);
        if found.iter().any(|f| f.complete > 0) {
            says += " This covers only names with one definition in the repository.";
        }
        let mut value = claims_value(&found, Some(SYMBOLS));
        if scope == "copy" {
            let open = found.each_ref().map(|f| f.open);
            value["perhaps_false_by_another_sample"] = json!(open.to_vec());
            let via = found.each_ref().map(|f| f.via);
            value["uses_that_the_copy_cannot_link"] = json!(via.to_vec());
        }
        Ok(((status, badness(&found)), value, says))
    })?;
    let place = if scope == "copy" {
        COPY
    } else {
        "the whole repository"
    };
    part.says = format!(
        "Complete answers about references, in {place}: {}",
        part.says
    );
    if scope == "copy" {
        part.says += " A copy is an easier case than what a user has.";
    }
    part.value["says"] = json!(part.says);
    let reasons = both.each_ref().map(|r| r.sealed["d_not_asked"].clone());
    part.value["not_asked"] = json!(reasons.to_vec());
    Ok(part)
}

fn folder(both: &[Repository; 2], corrected: bool) -> Result<Part> {
    let mut part = worst(|reading| {
        let [one, two] = both;
        let found = [
            one.folder(reading, corrected)?,
            two.folder(reading, corrected)?,
        ];
        let status = claimed(&found);
        let mut value = claims_value(&found, Some(SYMBOLS));
        // Every one was drawn from the complete answers, so there is nothing to say about others.
        value
            .as_object_mut()
            .ok_or(BAD)?
            .remove("complete_of_all_queries");
        for (at, own) in found.iter().enumerate() {
            let own = json!({"asked": own.asked, "a_test": own.tests,
                "complete_but_no_test": own.complete - own.tests,
                "left_something_out": own.incomplete,
                "proven_false_by_another_sample": own.elsewhere, "uses_without_a_label": own.not_labelled,
                "used_outside_its_file": own.outside, "without_a_measured_symbol": own.no_symbol,
                "files_in_the_folder": own.files});
            value["repositories"][at] = own;
        }
        let says = claims_say(status, &found);
        Ok(((status, badness(&found)), value, says))
    })?;
    let says = format!(
        "Complete answers about references, in one folder and never in the repository: {}",
        part.says
    );
    part.says = says;
    part.value["says"] = json!(part.says);
    // These are all questions and not a sample of them, so there is no interval.
    let questions = both.each_ref().map(|r| {
        let e = &r.sealed["e"];
        let share = match (e["complete"].as_u64(), e["asked"].as_u64()) {
            (Some(complete), Some(asked)) if asked > 0 => {
                json!((complete as f64 / asked as f64 * 10_000.0).round() / 10_000.0)
            }
            _ => Value::Null,
        };
        json!({"asked": e["asked"], "can_be_a_test": e["can_be_a_test"], "complete": e["complete"],
            "share_complete": share, "several_symbols": e["several_symbols"],
            "left_out": e["left_out"], "not_labelled": e["not_labelled"]})
    });
    part.value["all_questions"] = json!(questions.to_vec());
    Ok(part)
}

/// Everything with a result, and the lines of the headline.
struct Results {
    value: Value,
    floors: Vec<(&'static str, Status)>,
    headline: Vec<String>,
}

fn results(both: &[Repository; 2], corrected: bool) -> Result<Results> {
    let a = draws(both, corrected)?;
    let mut headline = vec![a.says];
    let b = search(both, "b", corrected)?;
    let mut floors = vec![("wrong references", a.status)];
    let mut value = json!({"a": a.value, "b": b,
        "c": search(both, "c", corrected)?});
    if both[0].sealed["language"] == "rust" {
        let mut says = RUST.to_string();
        let mut most = 0;
        for reading in 0..DECIDE {
            for repository in both {
                let proven = repository.proven(reading, corrected)?;
                let all = [&proven.whole, &proven.copy, &proven.open, &proven.folders];
                most = most.max(all.iter().map(|all| all.len()).sum());
            }
        }
        if most > 0 {
            // Even one breaks the reason for leaving D and E out.
            says = format!(
                "Complete answers about references: not met. The engine gave complete answers, \
                 and at least {most} of them lack a labelled use."
            );
            floors.push(("complete answers", Status::NotMet));
        }
        headline.push(says.clone());
        value["d"] = json!(says);
        value["e"] = json!(says);
        return Ok(Results {
            value,
            floors,
            headline,
        });
    }
    let own = whole(both, "whole", corrected)?;
    let copy = whole(both, "copy", corrected)?;
    let folder = folder(both, corrected)?;
    headline.extend([own.says, copy.says, folder.says]);
    if own.status == Status::NotShown && copy.status == Status::Met {
        headline.push(
            "Complete answers about references: shown only where every file can be read.".into(),
        );
    }
    let parts = [own.status, copy.status, folder.status];
    if parts.contains(&Status::NotMet) {
        headline.push("The floor for false completeness is not met.".into());
    }
    floors.extend([
        ("complete answers in whole repositories", own.status),
        ("complete answers in copies", copy.status),
        ("complete answers in folders", folder.status),
    ]);
    value["d"] = json!({"whole": own.value, "copy": copy.value});
    value["e"] = folder.value;
    Ok(Results {
        value,
        floors,
        headline,
    })
}

/// How many files are left out, by reason.
fn files(repository: &Repository) -> Value {
    let sealed = &repository.sealed;
    let count = |key: &str| sealed[key].as_array().map_or(0, Vec::len);
    let mut lacks: BTreeMap<&str, usize> = BTreeMap::new();
    for kind in sealed["not_in_the_copy"].as_object().into_iter().flatten() {
        *lacks
            .entry(kind.1.as_str().unwrap_or_default())
            .or_default() += 1;
    }
    json!({"generated_or_vendored": count("generated_or_vendored"), "binary": count("binary"),
        "read_as_question_marks_where_not_utf8": count("not_utf8"), "not_in_the_copy": lacks})
}

/// Each corrected label beside the sealed one.
fn corrections(repository: &Repository) -> Value {
    let sealed = &repository.sealed;
    let given = &repository.given;
    let mut all = Vec::new();
    for (number, new) in &given.units {
        let unit = &sealed["units"][format!("{number:06}")];
        let was = unit.get("roles").or(unit.get("defines"));
        all.push(json!({"part": "unit", "number": number, "was": was,
            "second_reader": unit["disputed"], "is": new}));
    }
    let of = |unit: &&Value, number: usize| unit["unit"].as_u64() == Some(number as u64);
    for (number, new) in &given.whole {
        let answers = sealed["d"].as_array().into_iter().flatten();
        let was = answers.clone().find(|answer| of(answer, *number));
        all.push(json!({"part": "whole answer", "number": number,
            "was": was.map(|w| &w["uses"]), "second_reader": was.map(|w| &w["disputed"]), "is": new}));
    }
    for (number, new) in &given.folders {
        let was = &sealed["e"]["answers"][number - 1];
        all.push(
            json!({"part": "folder answer", "number": number, "was": was["uses"],
            "second_reader": was["disputed"], "is": new}),
        );
    }
    json!(all)
}

/// How many answers are read again after scoring, and how many of their labels were wrong.
fn read_again(both: &[Repository; 2]) -> Result<Value> {
    let chosen = choose(both, false)?;
    let count = |bad: bool, only_corrected: bool| {
        let own = |(at, answers): (usize, &Vec<Answer>)| {
            let given = &both[at].given;
            let corrected = |answer: &&Answer| {
                let corrected = match answer.part {
                    Kind::Unit => &given.units,
                    Kind::Whole => &given.whole,
                    Kind::Folder => &given.folders,
                };
                !only_corrected || corrected.contains_key(&answer.number)
            };
            let own = answers.iter().filter(|answer| answer.bad == bad);
            own.filter(corrected).count()
        };
        chosen.answers.iter().enumerate().map(own).sum::<usize>()
    };
    Ok(
        json!({"wrong_or_overclaimed": count(true, false), "right": count(false, false),
        "right_asked_for": chosen.asked, "wrong_labels_behind_bad_answers": count(true, true),
        "wrong_labels_behind_right_answers": count(false, true)}),
    )
}

pub fn report(both: &[Repository; 2]) -> Result<Value> {
    let before = results(both, false)?;
    let mut headline = before.headline;
    let mut after = Value::Null;
    if both.iter().any(|r| !r.given.is_empty()) {
        let found = results(both, true)?;
        headline = headline
            .into_iter()
            .map(|line| format!("Before corrections: {line}"))
            .chain(
                found
                    .headline
                    .iter()
                    .map(|l| format!("After corrections: {l}")),
            )
            .collect();
        for ((name, was), (_, now)) in before.floors.iter().zip(&found.floors) {
            if *was != Status::Met && *now == Status::Met {
                headline.push(format!("Met only because of corrections: {name}."));
            }
        }
        after = found.value;
    }
    for (at, repository) in both.iter().enumerate() {
        if let Some(reason) = &repository.failed {
            headline.push(format!(
                "The engine failed on repository {}: {reason}",
                at + 1
            ));
        }
    }
    let again = read_again(both)?;
    if again["wrong_labels_behind_right_answers"] != 0 {
        headline.push(
            "A label behind a right answer was wrong, so all of A is read again in this language."
                .into(),
        );
    }
    let disputed = both.each_ref().map(|r| {
        json!({"units": r.labels.values().filter(|(_, other)| other.is_some()).count(),
            "whole_answers": r.whole.iter().filter(|c| c.other.is_some()).count(),
            "folder_answers": r.folders.iter().filter(|c| c.other.is_some()).count()})
    });
    Ok(json!({
        "language": both[0].sealed["language"], "headline": headline,
        "result": before.value, "result_after_corrections": after,
        "corrections": both.each_ref().map(corrections).to_vec(),
        "read_again": again,
        "readers_did_not_agree": disputed.to_vec(),
        "agreement": both.each_ref().map(|r| json!({"labels": r.sealed["agreement"],
            "folders": r.sealed["e"]["agreement"]})).to_vec(),
        "files_left_out": both.each_ref().map(files).to_vec(),
    }))
}

#[cfg(test)]
mod tests {
    use super::super::Drawn;
    use super::*;

    #[test]
    fn exp_acc_001_a_bound_is_never_rounded_down() {
        assert_eq!(percent(0.04957605), "5.0%");
        assert_eq!(percent(0.0501), "5.1%");
        assert_eq!(percent(0.05), "5.0%");
    }

    #[test]
    fn exp_acc_001_not_met_is_the_worst_result() {
        let mut all = [
            Status::NotMet,
            Status::Met,
            Status::Undetermined,
            Status::NotShown,
        ];
        all.sort();
        assert_eq!(all[0], Status::Met);
        assert_eq!(all[3], Status::NotMet);
        assert!(Drawn::Wrong > Drawn::Overclaimed && Drawn::Overclaimed > Drawn::Right);
    }
}
