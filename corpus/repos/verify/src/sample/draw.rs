//! The order in which units are drawn (EXP-ACC-001). Anyone with the seed and
//! the source gets the same order. The rule is in
//! `docs/evaluation/unseen-code.md`, under "What is drawn".

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

use super::{lex, readable};
use crate::{hex, Result};

/// A place in a repository. Lines and columns start at 1, and columns count
/// bytes. A whole line has column 0.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: String,
    pub line: usize,
    pub column: usize,
}

/// Every name and every line with a name, in the order of the source.
#[derive(Debug, Default)]
pub struct Units {
    pub names: Vec<Place>,
    pub lines: Vec<Place>,
    /// Files of the language that are not UTF-8, so nothing is drawn from them.
    pub unreadable: Vec<String>,
}

/// The units in the files of one language, without those in `left_out`, the
/// files that the repository marks as generated or vendored.
pub fn units(
    files: &BTreeMap<String, Vec<u8>>,
    wanted: &str,
    left_out: &BTreeSet<String>,
) -> Result<Units> {
    if let Some(path) = left_out.iter().find(|path| !files.contains_key(*path)) {
        return Err(format!("{path:?} is to be left out but does not exist"));
    }
    let mut units = Units::default();
    for (path, bytes) in files {
        let Some((_, jsx)) = readable::grammar(path).filter(|(language, _)| *language == wanted)
        else {
            continue;
        };
        if left_out.contains(path) {
            continue;
        }
        let Ok(source) = std::str::from_utf8(bytes) else {
            units.unreadable.push(path.clone());
            continue;
        };
        let place = |line, column| Place {
            path: path.clone(),
            line,
            column,
        };
        let (mut line, mut start) = (1, 0);
        for (from, _) in lex::names(wanted, jsx, source) {
            while let Some(end) = source[start..from].find('\n') {
                line += 1;
                start += end + 1;
            }
            units.names.push(place(line, from - start + 1));
            let whole = place(line, 0);
            if units.lines.last() != Some(&whole) {
                units.lines.push(whole);
            }
        }
    }
    Ok(units)
}

/// Puts B or C in its order: by the digest of seed, draw, URL and place, then
/// by place.
pub fn ordered(seed: &str, draw: &str, url: &str, places: Vec<Place>) -> Vec<Place> {
    let mut keyed: Vec<(String, Place)> = places
        .into_iter()
        .map(|p| {
            let Place { path, line, column } = &p;
            let key = format!("{seed}:{draw}:{url}:{path}:{line}:{column}");
            (hex(key.as_bytes()), p)
        })
        .collect();
    keyed.sort();
    keyed.into_iter().map(|(_, place)| place).collect()
}

/// The position, from 0, that draw number `number` of A takes in a list of
/// `count` pairs. It is drawn with replacement, so numbers can share one.
pub fn position(seed: &str, url: &str, number: u64, count: usize) -> Option<usize> {
    let digest = Sha256::digest(format!("{seed}:A:{url}:{number}").as_bytes());
    let count = u128::try_from(count).ok().filter(|count| *count > 0)?;
    // The whole digest as one big-endian number, reduced byte by byte.
    let rest = digest.iter().fold(0, |rest: u128, byte| {
        (rest * 256 + u128::from(*byte)) % count
    });
    usize::try_from(rest).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://github.com/example/demo";

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        list.iter()
            .map(|(path, source)| (path.to_string(), source.as_bytes().to_vec()))
            .collect()
    }

    fn shown(places: &[Place]) -> Vec<String> {
        places
            .iter()
            .map(|p| format!("{}:{}:{}", p.path, p.line, p.column))
            .collect()
    }

    #[test]
    fn exp_acc_001_units_have_byte_columns_and_keep_carriage_returns() {
        let files = files(&[
            (
                "a.py",
                "# no\r\ndef parse(x):\r\n\r\n    'é'; return parse_config(x)\r\n",
            ),
            ("b.py", "parse = 1"),
            ("c.rs", "fn parse() {}"),
            ("vendor/d.py", "parse()"),
        ]);
        let left_out = BTreeSet::from(["vendor/d.py".to_string()]);
        let units = units(&files, "python", &left_out).unwrap();
        assert_eq!(
            shown(&units.names),
            [
                "a.py:2:5",
                "a.py:2:11",
                "a.py:4:18",
                "a.py:4:31",
                "b.py:1:1"
            ]
        );
        assert_eq!(shown(&units.lines), ["a.py:2:0", "a.py:4:0", "b.py:1:0"]);
    }

    #[test]
    fn exp_acc_001_what_is_not_drawn_from_is_said() {
        let mut files = files(&[("a.py", "parse")]);
        files.insert("b.py".into(), vec![0xff]);
        let units = units(&files, "python", &BTreeSet::new()).unwrap();
        assert_eq!(units.unreadable, ["b.py"]);
        assert_eq!(units.names.len(), 1);
        let missing = BTreeSet::from(["gone.py".to_string()]);
        assert!(super::units(&files, "python", &missing).is_err());
    }

    /// The digests were computed with `sha256sum`, not with this code.
    #[test]
    fn exp_acc_001_the_order_is_the_documented_one() {
        let source: String = (0..6).map(|i| format!("parse_{i}\n")).collect();
        let names = units(&files(&[("a.py", &source)]), "python", &BTreeSet::new())
            .unwrap()
            .names;
        let order = ordered("seed", "B", URL, names.clone());
        let lines: Vec<usize> = order.iter().map(|p| p.line).collect();
        assert_eq!(lines, EXPECTED_B);
        let mut reversed = names.clone();
        reversed.reverse();
        assert_eq!(ordered("seed", "B", URL, reversed), order);
        // Another draw, seed or repository gives another order.
        for (seed, draw, url) in [("seed", "C", URL), ("other", "B", URL), ("seed", "B", "u")] {
            assert_ne!(ordered(seed, draw, url, names.clone()), order);
        }
        let first: Vec<_> = (1..=6).map(|i| position("seed", URL, i, 1000)).collect();
        assert_eq!(first, EXPECTED_A.map(Some));
    }

    #[test]
    fn exp_acc_001_a_is_drawn_with_replacement_and_evenly() {
        assert_eq!(position("seed", URL, 1, 0), None);
        assert_eq!(position("seed", URL, 1, 1), Some(0));
        let mut counts = [0; 7];
        for number in 1..=7000 {
            counts[position("seed", URL, number, 7).unwrap()] += 1;
        }
        // Each is expected 1,000 times, with a standard deviation of 29.
        assert!(counts.iter().all(|n| (850..1150).contains(n)), "{counts:?}");
    }

    const EXPECTED_B: [usize; 6] = [5, 4, 2, 3, 6, 1];
    const EXPECTED_A: [usize; 6] = [14, 189, 693, 954, 30, 412];
}
