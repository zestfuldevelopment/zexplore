//! Adds up the tokens of every labelling session (EXP-ACC-001), so that the total is known after
//! each one and not only at the end. The limits come from the project owner.
//!
//! `tokens.txt` has one line for each session, also for one that failed or was started again:
//!
//! ```text
//! claude first-1 32 90605 1014266 18357      # fresh input, cache writes, cache reads, output
//! gemini second-1 planned 400000             # before it starts, replaced by what it took
//! gemini second-2 estimated 400000           # after it, if its program gives no count
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value;

use crate::Result;

const MODELS: [&str; 2] = ["claude", "gemini"];

pub type Limits = BTreeMap<&'static str, u64>;

/// The limits in a `draw.json`, which hold for all repositories of the language together.
pub fn limits(draw: &Value) -> Result<Limits> {
    let limit = |model: &'static str| {
        let limit = draw["limits"][model].as_u64();
        let limit =
            limit.ok_or_else(|| format!("draw.json: limits.{model} is missing or wrong"))?;
        Ok((model, limit))
    };
    MODELS.into_iter().map(limit).collect()
}

struct Session<'t> {
    model: &'static str,
    name: &'t str,
    /// If this is no real count, what it is.
    note: Option<&'t str>,
    tokens: u64,
}

fn session(line: &str) -> Option<Session<'_>> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [model, name, counts @ ..] = words.as_slice() else {
        return None;
    };
    let model = MODELS.into_iter().find(|known| known == model)?;
    let (note, counts) = match counts {
        [note @ ("planned" | "estimated"), count] => (Some(*note), vec![*count]),
        [_, _, _, _] => (None, counts.to_vec()),
        _ => return None,
    };
    let mut tokens: u64 = 0;
    for count in counts {
        tokens = tokens.checked_add(count.parse().ok()?)?;
    }
    Some(Session {
        model,
        name,
        note,
        tokens,
    })
}

/// The running total over the `tokens.txt` of each folder. It is an error if a limit is passed,
/// also if only a planned session would pass it.
pub fn total(ledgers: &[(String, String)], limits: &Limits) -> Result<String> {
    let mut sums: BTreeMap<&str, u64> = MODELS.map(|model| (model, 0)).into();
    let mut out = String::new();
    for (folder, text) in ledgers {
        let mut names = BTreeSet::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let bad = |what: &str| format!("{folder}/tokens.txt: line {}: {what}", at + 1);
            let session = session(line).ok_or_else(|| bad("not a valid entry"))?;
            if !names.insert(session.name) {
                return Err(bad("this session is listed already"));
            }
            let sum = sums.get_mut(session.model).expect("a known model");
            *sum = sum
                .checked_add(session.tokens)
                .ok_or_else(|| bad("too large"))?;
            let note = session
                .note
                .map_or(String::new(), |note| format!(" {note}"));
            let _ = writeln!(
                out,
                "{folder} {} {}{note}: {}, {} so far",
                session.model, session.name, session.tokens, sum
            );
        }
    }
    let mut passed = false;
    for (model, sum) in &sums {
        let limit = limits[model];
        passed |= *sum > limit;
        let left = match limit.checked_sub(*sum) {
            Some(left) => format!("{left} left"),
            None => format!("{} TOO MANY", sum - limit),
        };
        let _ = writeln!(out, "{model}: {sum} of {limit}, {left}");
    }
    if passed {
        return Err(format!("{out}A limit is passed. Labelling stops here."));
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(texts: &[&str]) -> Result<String> {
        let limits = limits(&json!({"limits": {"claude": 1000, "gemini": 100}})).unwrap();
        let names = ["small", "large"].map(str::to_string).into_iter();
        let ledgers: Vec<_> = names.zip(texts.iter().map(|t| t.to_string())).collect();
        total(&ledgers, &limits)
    }

    #[test]
    fn exp_acc_001_tokens_are_added_up_over_sessions_and_repositories() {
        let small = "# TypeScript\nclaude first-1 1 20 300 4 # a restart follows\nclaude first-1b 0 0 75 0\n";
        let large =
            "claude first-1 0 0 600 0\ngemini second-1 estimated 60\ngemini second-2 planned 40\n";
        let said = of(&[small, large]).unwrap();
        let expected = "small claude first-1: 325, 325 so far\n\
                        small claude first-1b: 75, 400 so far\n\
                        large claude first-1: 600, 1000 so far\n\
                        large gemini second-1 estimated: 60, 60 so far\n\
                        large gemini second-2 planned: 40, 100 so far\n\
                        claude: 1000 of 1000, 0 left\n\
                        gemini: 100 of 100, 0 left";
        assert_eq!(said, expected);
    }

    #[test]
    fn exp_acc_001_labelling_stops_at_either_limit() {
        for (text, model) in [
            ("claude a 0 0 1001 0", "claude: 1001 of 1000, 1 TOO MANY"),
            ("gemini a planned 101", "gemini: 101 of 100, 1 TOO MANY"),
        ] {
            let refused = of(&[text]).unwrap_err();
            assert!(refused.contains(model), "{refused}");
            assert!(refused.ends_with("Labelling stops here."), "{refused}");
        }
        // Each folder alone is within the limit.
        assert!(of(&["claude a 0 0 600 0", "claude a 0 0 600 0"]).is_err());
    }

    #[test]
    fn exp_acc_001_an_entry_that_cannot_be_counted_is_refused() {
        for wrong in [
            "claude a 1 2 3",
            "claude a 1 2 3 4 5",
            "claude a planned",
            "claude a 1 2 x 4",
            "claude a 1 2 -3 4",
            "other a 1 2 3 4",
            "claude",
            "claude a 18446744073709551615 1 0 0",
            "claude a 0 0 1 0\nclaude a 0 0 1 0",
        ] {
            let refused = of(&[wrong]).unwrap_err();
            assert!(refused.starts_with("small/tokens.txt: line"), "{refused}");
        }
        assert!(limits(&json!({"limits": {"claude": 1}})).is_err());
    }
}
