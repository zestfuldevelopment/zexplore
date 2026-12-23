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
    /// Every other word: in a comment or string, or a keyword. A few of them go
    /// on every list, so that a place like that does not show where it came from.
    pub words: Vec<Place>,
}

/// The units in the files of one language, without those in `left_out`, the
/// files that the repository marks as generated or vendored.
pub fn units(
    files: &BTreeMap<String, String>,
    wanted: &str,
    left_out: &BTreeSet<String>,
) -> Result<Units> {
    if let Some(path) = left_out.iter().find(|path| !files.contains_key(*path)) {
        return Err(format!("{path:?} is to be left out but does not exist"));
    }
    let mut units = Units::default();
    for (path, source) in files {
        let Some((_, jsx)) = readable::grammar(path).filter(|(language, _)| *language == wanted)
        else {
            continue;
        };
        if left_out.contains(path) {
            continue;
        }
        let place = |line, column| Place {
            path: path.clone(),
            line,
            column,
        };
        let names = lex::names(wanted, jsx, source);
        let mut known = names.iter().map(|(from, _)| *from).peekable();
        let (mut line, mut start) = (1, 0);
        let mut at = 0;
        while at < source.len() {
            if source.as_bytes()[at] == b'\n' {
                at += 1;
                (line, start) = (line + 1, at);
                continue;
            }
            if known.next_if_eq(&at).is_some() {
                units.names.push(place(line, at - start + 1));
                let whole = place(line, 0);
                if units.lines.last() != Some(&whole) {
                    units.lines.push(whole);
                }
            } else if lex::text_name(wanted, source, at).is_some() {
                units.words.push(place(line, at - start + 1));
            }
            at += source[at..].chars().next().map_or(1, char::len_utf8);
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

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter()
            .map(|(path, source)| (path.to_string(), source.to_string()))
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
    fn exp_acc_001_lines_and_other_words_in_each_language() {
        let of = |path: &str, language: &str, source: &str| {
            let units = units(&files(&[(path, source)]), language, &BTreeSet::new()).unwrap();
            let lines: Vec<usize> = units.lines.iter().map(|p| p.line).collect();
            let words: Vec<_> = units.words.iter().map(|p| (p.line, p.column)).collect();
            (units.names.len(), lines, words)
        };
        let rust =
            "// parse\nfn parse() {\n    let s = \"a\";\n}\n\nfn parse_config() { parse() }\n";
        let words = vec![(1, 4), (2, 1), (3, 5), (3, 14), (6, 1)];
        assert_eq!(of("a.rs", "rust", rust), (4, vec![2, 3, 6], words));
        let typescript = "/* a\nparse */\nexport const parse = `${parse_config(\n  x)} b`;\n}\n";
        let words = vec![(1, 4), (2, 1), (3, 1), (3, 8), (4, 7)];
        assert_eq!(of("a.ts", "typescript", typescript), (3, vec![3, 4], words));
        let python = "import parse\n\nx = f'a {parse!r:>{width}} b'\n'my-key'\n";
        let words = vec![(1, 1), (3, 5), (3, 7), (3, 16), (3, 28), (4, 2), (4, 5)];
        assert_eq!(of("a.py", "python", python), (4, vec![1, 3], words));
    }

    #[test]
    fn exp_acc_001_a_missing_file_cannot_be_left_out() {
        let files = files(&[("a.py", "parse")]);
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
