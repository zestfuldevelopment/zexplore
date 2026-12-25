//! The rows and the text of the report for one repository.
use crate::figures::{FEWEST, median, p95};
use crate::group::{Against, Group, Seen, codes, group, seen};
use crate::leftout::Hit;
use crate::request::{Operation, Request};
use crate::scan::Place;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// One timed answer.
#[derive(Clone, Debug)]
pub struct Timed {
    pub ms: f64,
    pub answer: Value,
}

/// Reads the lines `id <tab> ms <tab> answer`.
pub fn answers(tsv: &str) -> Result<BTreeMap<String, Timed>, String> {
    let mut answers = BTreeMap::new();
    for line in tsv.lines() {
        let mut fields = line.splitn(3, '\t');
        let (Some(id), Some(ms), Some(answer)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("not an answer line: {line:.80}"));
        };
        let ms = ms.parse().map_err(|e| format!("{id}: {e}"))?;
        let answer = serde_json::from_str(answer).map_err(|e| format!("{id}: {e}"))?;
        if answers.insert(id.into(), Timed { ms, answer }).is_some() {
            return Err(format!("{id} has two answers"));
        }
    }
    Ok(answers)
}

#[derive(Clone, Debug)]
pub struct Row {
    pub request: Request,
    /// The time it counts with. `None` for a failed, wrong or cut answer.
    pub ms: Option<f64>,
    /// The time as it was measured.
    pub measured: Option<f64>,
    pub group: Group,
    pub why_wrong: Option<String>,
    pub codes: Vec<String>,
    pub seen: Seen,
    /// Counted by the list and not left out.
    pub counted: bool,
}

/// One row for every timed request of the list. A request without an answer has failed.
pub fn rows(
    requests: &[Request],
    answers: &BTreeMap<String, Timed>,
    searched: &BTreeMap<String, Vec<Place>>,
    left_out: &BTreeMap<String, String>,
    reference: Option<&BTreeMap<String, Timed>>,
) -> Result<Vec<Row>, String> {
    let ids: BTreeSet<&str> = requests.iter().map(|r| r.id.as_str()).collect();
    if let Some(id) = answers.keys().find(|id| !ids.contains(id.as_str())) {
        return Err(format!("{id} is an answer to no request of the list"));
    }
    requests
        .iter()
        .map(|request| {
            let counted = request.counted && !left_out.contains_key(&request.id);
            let was = match reference {
                None => None,
                Some(reference) => {
                    let missing = || format!("the reference has no answer to {}", request.id);
                    Some(seen(
                        &reference.get(&request.id).ok_or_else(missing)?.answer,
                    ))
                }
            };
            let timed = answers.get(&request.id);
            let (group, why_wrong) = match timed {
                None => (Group::Failed, None),
                Some(timed) => {
                    let against = Against {
                        operation: request.operation,
                        counted,
                        places: searched.get(&request.id).map(Vec::as_slice),
                        reference: was,
                    };
                    group(&timed.answer, &against)
                }
            };
            let measured = timed.map(|t| t.ms);
            Ok(Row {
                request: request.clone(),
                ms: measured.filter(|_| group.is_timed()),
                measured,
                group,
                why_wrong,
                codes: timed.map_or_else(Vec::new, |t| codes(&t.answer)),
                seen: timed.map_or_else(Seen::default, |t| seen(&t.answer)),
                counted,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figures {
    pub count: usize,
    pub median: Option<f64>,
    pub p95: Option<f64>,
    /// The slowest answer as it was measured, whatever its group.
    pub max: Option<f64>,
}

pub fn figures<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Figures {
    let rows: Vec<&Row> = rows.into_iter().collect();
    let times: Vec<Option<f64>> = rows.iter().map(|r| r.ms).collect();
    Figures {
        count: rows.len(),
        median: median(&times),
        p95: p95(&times),
        max: rows.iter().filter_map(|r| r.measured).reduce(f64::max),
    }
}

/// The figures of the whole list, or the number that count if it is too small.
pub fn result(rows: &[Row]) -> Result<Figures, usize> {
    let figures = figures(rows.iter().filter(|r| r.counted));
    if figures.count < FEWEST {
        return Err(figures.count);
    }
    Ok(figures)
}

/// What differs between the answers of two runs of one repository, whatever the timing.
pub fn differences(one: &BTreeMap<String, Timed>, other: &BTreeMap<String, Timed>) -> Vec<String> {
    let ids: BTreeSet<&String> = one.keys().chain(other.keys()).collect();
    ids.into_iter()
        .filter_map(|id| {
            let (Some(one), Some(other)) = (one.get(id), other.get(id)) else {
                return Some(format!("{id}: only one run has an answer"));
            };
            // Not `usage`, `request_id` or `snapshot`, which may differ between equal answers.
            let parts = ["status", "failure", "answer", "completeness", "notes"];
            let parts: Vec<&str> = parts
                .into_iter()
                .filter(|part| one.answer[part] != other.answer[part])
                .collect();
            (!parts.is_empty()).then(|| format!("{id}: {}", parts.join(", ")))
        })
        .collect()
}

pub const OPERATIONS: [(&str, Operation); 3] = [
    ("references", Operation::References),
    ("definitions", Operation::Definitions),
    ("search", Operation::Search),
];

fn of(rows: &[Row], operation: Operation) -> impl Iterator<Item = &Row> {
    rows.iter()
        .filter(move |r| r.counted && r.request.operation == operation)
}

/// A figure to one place, or `none`.
pub fn shown(figure: Option<f64>) -> String {
    figure.map_or_else(|| "none".into(), |ms| format!("{ms:.1}"))
}

/// The section of one repository, in Markdown.
pub fn section(
    repository: &str,
    rows: &[Row],
    left_out: &BTreeMap<String, String>,
    lines: &BTreeMap<String, Vec<Hit>>,
) -> String {
    let mut text = format!("## {repository}\n\n");
    let out = &mut text;
    // Writing to a `String` cannot fail.
    macro_rules! line {
        ($($of:tt)*) => {
            let _ = writeln!(out, $($of)*);
        };
    }
    let names: Vec<&Row> = rows
        .iter()
        .filter(|r| left_out.contains_key(&r.request.id))
        .collect();
    let left = |out: &mut String| {
        let _ = writeln!(out, "Left out as no symbol: {}.\n", names.len());
        for row in &names {
            let id = &row.request.id;
            let found = lines.get(id).map_or(&[][..], Vec::as_slice);
            let found: Vec<String> = found
                .iter()
                .map(|h| format!("{}:{} `{}`", h.path, h.line, h.text))
                .collect();
            let found = found.join(", ");
            let _ = writeln!(out, "- {id}: {}. {found}", left_out[id]);
        }
    };
    let whole = match result(rows) {
        Ok(whole) => whole,
        Err(count) => {
            line!("**No result: {count} requests count, at least {FEWEST} must.**\n");
            left(out);
            return text;
        }
    };
    let below = whole.median.is_some_and(|ms| ms < 100.0);
    let below = if below { "yes" } else { "no" };
    line!("Median below 100 ms: **{below}**.\n");
    line!("| Requests | count | median ms | 95th ms | slowest ms |\n|---|---|---|---|---|");
    let references = || of(rows, Operation::References);
    let mut table = vec![("all", figures(rows.iter().filter(|r| r.counted)))];
    table.extend(OPERATIONS.map(|(name, operation)| (name, figures(of(rows, operation)))));
    let folder = |r: &&Row| r.request.body.get("scope").is_some();
    table.push((
        "references with a folder",
        figures(references().filter(folder)),
    ));
    let whole_of_it = references().filter(|r| !folder(r));
    table.push(("references without a folder", figures(whole_of_it)));
    for (name, f) in table {
        let (median, p95, max) = (shown(f.median), shown(f.p95), shown(f.max));
        line!("| {name} | {} | {median} | {p95} | {max} |", f.count);
    }

    line!(
        "\n| Group | failed | wrong | cut short | partial | complete |\n|---|---|---|---|---|---|"
    );
    let groups = [
        Group::Failed,
        Group::Wrong,
        Group::Cut,
        Group::Partial,
        Group::Complete,
    ];
    let mut of_group = vec![("all", rows.iter().filter(|r| r.counted).collect::<Vec<_>>())];
    of_group.extend(OPERATIONS.map(|(name, operation)| (name, of(rows, operation).collect())));
    for (name, rows) in of_group {
        let counts = groups.map(|g| rows.iter().filter(|r| r.group == g).count().to_string());
        line!("| {name} | {} |", counts.join(" | "));
    }

    let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
    for code in rows.iter().filter(|r| r.counted).flat_map(|r| &r.codes) {
        *reasons.entry(code).or_default() += 1;
    }
    let reasons: Vec<String> = reasons.iter().map(|(c, n)| format!("{c} {n}")).collect();
    line!(
        "\nReasons, in answers that count: {}.\n",
        reasons.join(", ")
    );
    let unresolved: u64 = rows.iter().map(|r| r.seen.unresolved).sum();
    let failures: u64 = rows.iter().map(|r| r.seen.parse_failures).sum();
    let most = rows
        .iter()
        .map(|r| r.seen.parse_failures)
        .max()
        .unwrap_or(0);
    line!(
        "Over all answers: {unresolved} unresolved references; {failures} parse failures, at most {most} in one answer.\n"
    );

    for (name, operation) in OPERATIONS {
        let absent: Vec<String> = rows
            .iter()
            .filter(|r| r.request.operation == operation)
            .filter(|r| r.request.stratum.ends_with("absent"))
            .map(|r| format!("{} {} ms", r.request.id, shown(r.measured)))
            .collect();
        line!("Absent names, {name}: {}.\n", absent.join(", "));
    }
    let complete: Vec<String> = rows
        .iter()
        .filter(|r| r.request.operation == Operation::References && r.group == Group::Complete)
        .map(|r| format!("{} {} ms", r.request.id, shown(r.measured)))
        .collect();
    line!(
        "Complete answers to `references`: {}. {}\n",
        complete.len(),
        complete.join(", ")
    );
    let unfound = rows.iter().filter(|r| {
        r.request.operation == Operation::References
            && r.request.body["target"].get("path").is_some()
            && !r.request.stratum.ends_with("absent")
            && r.codes.iter().any(|c| c == "subject_not_found")
    });
    line!(
        "`references` with a path that found no symbol of that name there: {}.\n",
        unfound.count()
    );

    for row in rows.iter().filter(|r| r.counted) {
        let (id, target) = (&row.request.id, &row.request.body["target"]);
        match (row.group, &row.why_wrong) {
            (Group::Wrong, Some(why)) => {
                line!("- Wrong: {id} {target}: {why}");
            }
            (Group::Failed | Group::Cut, _) => {
                line!("- {:?}: {id} {target}: {}", row.group, row.codes.join(","));
            }
            _ => {}
        }
    }
    line!("");
    left(out);
    text
}

/// The operations whose own median is over 100 ms while that of the whole list is not.
pub fn slow_operations(rows: &[Row]) -> Vec<(&'static str, f64)> {
    let whole = figures(rows.iter().filter(|r| r.counted)).median;
    if !whole.is_some_and(|ms| ms < 100.0) {
        return vec![];
    }
    OPERATIONS
        .into_iter()
        .filter_map(|(name, operation)| {
            let figures = figures(of(rows, operation));
            let median = figures.median.unwrap_or(f64::INFINITY);
            (figures.count > 0 && median > 100.0).then_some((name, median))
        })
        .collect()
}
