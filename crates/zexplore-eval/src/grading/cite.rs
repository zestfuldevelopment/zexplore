//! Finds citations in an answer and the claims they belong to (protocol 4.6).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::LazyLock;

/// The pattern in protocol section 4.6, character for character.
static CITATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([^\s`"'(),;:<>\[\]*]*[A-Za-z][^\s`"'(),;:<>\[\]*]*):([0-9]+)(?:[-–]([0-9]+))?"#)
        .expect("a valid pattern")
});
static LIST_ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|[0-9]+[.)])\s").expect("a valid pattern"));

/// The line under a table's header. Outer pipes are optional in Markdown.
static TABLE_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)+\|?\s*$").expect("a valid pattern")
});

/// Brackets directly after a sentence.
static ASIDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[(\[][^()\[\]]*[)\]][.*_]*").expect("a valid pattern"));

/// Lines shown on each side of the cited ones.
const CONTEXT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Citation {
    pub path: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pair {
    pub claim: String,
    pub citation: Citation,
}

/// Distinct citations in one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub all: usize,
    pub valid: usize,
}

/// Files of the pinned source, by exact path.
#[derive(Debug, Default)]
pub struct Snapshot(pub BTreeMap<String, Vec<u8>>);

impl Snapshot {
    /// Line feeds, plus one if the file is not empty and does not end in one.
    fn line_count(bytes: &[u8]) -> usize {
        let feeds = bytes.iter().filter(|b| **b == b'\n').count();
        feeds + usize::from(bytes.last().is_some_and(|b| *b != b'\n'))
    }

    pub fn is_valid(&self, c: &Citation) -> bool {
        self.0.get(&c.path).is_some_and(|bytes| {
            1 <= c.start && c.start <= c.end && c.end <= Self::line_count(bytes)
        })
    }

    /// Whether a path or the text of a file contains `word` exactly.
    pub fn mentions(&self, word: &str) -> bool {
        let word = word.strip_prefix("./").unwrap_or(word);
        let exact = regex::bytes::Regex::new(&regex::escape(word)).expect("an escaped word");
        let mut files = self.0.iter();
        files.any(|(path, bytes)| path.contains(word) || exact.is_match(bytes))
    }

    /// The cited lines, marked with `>`, and their context.
    pub fn excerpt(&self, c: &Citation) -> Option<String> {
        let bytes = self.is_valid(c).then(|| &self.0[&c.path])?;
        let first = c.start.saturating_sub(CONTEXT).max(1);
        let last = c.end.saturating_add(CONTEXT).min(Self::line_count(bytes));
        let lines = bytes.split(|b| *b == b'\n').enumerate();
        let shown = lines.skip(first - 1).take(last - first + 1);
        Some(shown.fold(String::new(), |out, (i, line)| {
            let line = String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line));
            let mark = if (c.start..=c.end).contains(&(i + 1)) {
                '>'
            } else {
                ' '
            };
            out + &format!("{mark}{:>6}  {line}\n", i + 1)
        }))
    }
}

/// Every citation from left to right, with its place in the text.
pub fn find(text: &str) -> Vec<(Range<usize>, Citation)> {
    let number = |s: &str| s.parse().unwrap_or(usize::MAX);
    CITATION
        .captures_iter(text)
        .filter(|m| !m[1].starts_with("//"))
        .map(|m| {
            let start = number(&m[2]);
            let citation = Citation {
                path: m[1].strip_prefix("./").unwrap_or(&m[1]).into(),
                start,
                end: m.get(3).map_or(start, |end| number(end.as_str())),
            };
            (m.get(0).expect("the whole match").range(), citation)
        })
        .collect()
}

/// Counts distinct citations and pairs each claim with its valid ones.
pub fn read(answer: &str, source: &Snapshot) -> (Counts, BTreeSet<Pair>) {
    let found = find(answer);
    let units = claims(answer);
    let distinct: BTreeSet<_> = found.iter().map(|(_, c)| c).collect();
    let counts = Counts {
        all: distinct.len(),
        valid: distinct.iter().filter(|c| source.is_valid(c)).count(),
    };
    let pairs = found
        .iter()
        .filter(|(_, c)| source.is_valid(c))
        .map(|(at, citation)| {
            let unit = units.iter().find(|u| u.contains(&at.start));
            let text = &answer[unit.unwrap_or(at).clone()];
            Pair {
                claim: text.split_whitespace().collect::<Vec<_>>().join(" "),
                citation: citation.clone(),
            }
        })
        .collect();
    (counts, pairs)
}

/// Splits an answer into sentences, list items and table rows. A heading and
/// a line of a code block each count as one sentence.
fn claims(text: &str) -> Vec<Range<usize>> {
    let mut units = Vec::new();
    let mut open: Option<(Range<usize>, bool)> = None;
    let (mut fenced, mut table) = (false, false);
    let mut at = 0;
    let close = |open: &mut Option<(Range<usize>, bool)>, units: &mut Vec<_>| match open.take() {
        Some((block, true)) => units.push(block),
        Some((block, false)) => units.extend(sentences(text, block)),
        None => {}
    };
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let here = at..at + line.len();
        at = here.end;
        let bare = line.trim();
        let fence = bare.starts_with("```") || bare.starts_with("~~~");
        let heading = bare.starts_with('#');
        // A table without outer pipes begins at the line above its rule and
        // ends at a blank line or another kind of block.
        let ruled = lines.peek().is_some_and(|next| TABLE_RULE.is_match(next));
        let row = TABLE_RULE.is_match(line) || !LIST_ITEM.is_match(line);
        let part = table && row || ruled && bare.contains('|');
        table = part && !fenced && !fence && !heading && !bare.is_empty();
        let alone = fenced || table || bare.starts_with('|') || heading;
        if fence || alone || bare.is_empty() {
            close(&mut open, &mut units);
            fenced ^= fence;
            if alone && !fence && !bare.is_empty() {
                units.push(here);
            }
        } else if LIST_ITEM.is_match(line) {
            close(&mut open, &mut units);
            open = Some((here, true));
        } else if let Some((block, _)) = &mut open {
            block.end = here.end;
        } else {
            open = Some((here, false));
        }
    }
    close(&mut open, &mut units);
    units
}

fn sentences(text: &str, block: Range<usize>) -> Vec<Range<usize>> {
    let part = &text[block.clone()];
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    let mut in_code = false;
    let mut chars = part.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        // An unclosed backtick is punctuation, not the start of code.
        in_code = c == '`' && !in_code && part[at + 1..].contains('`') || in_code && c != '`';
        if in_code || !matches!(c, '.' | '!' | '?') {
            continue;
        }
        while chars
            .next_if(|(_, c)| ")]\"'*_`\u{201d}\u{2019}".contains(*c))
            .is_some()
        {}
        let mut end = chars.peek().map_or(part.len(), |(at, _)| *at);
        let rest = &part[end..];
        let next = rest.trim_start().chars().next();
        let ends = rest.is_empty()
            || rest.starts_with(char::is_whitespace)
                && !next.is_some_and(char::is_lowercase)
                && !abbreviated(&part[from..at]);
        if ends {
            // "It retries. (src/a.rs:10) Then it stops."
            if let Some(aside) = ASIDE.find(rest).filter(|m| only_cites(m.as_str())) {
                end += aside.end();
                while chars.next_if(|(at, _)| *at < end).is_some() {}
            }
            push(part, &mut found, from..end);
            from = end;
        }
    }
    push(part, &mut found, from..part.len());
    let shift = |r: Range<usize>| block.start + r.start..block.start + r.end;
    found.into_iter().map(shift).collect()
}

fn abbreviated(before: &str) -> bool {
    let word = before.rsplit([' ', '(', '\n']).next().unwrap_or("");
    ["e.g", "i.e", "etc", "vs", "cf", "approx"].contains(&word.to_lowercase().as_str())
}

/// Adds a sentence, or extends the last one if this holds only citations.
fn push(part: &str, found: &mut Vec<Range<usize>>, sentence: Range<usize>) {
    let text = &part[sentence.clone()];
    match found.last_mut() {
        _ if text.trim().is_empty() => {}
        Some(last) if only_cites(text) => last.end = sentence.end,
        _ => found.push(sentence),
    }
}

fn only_cites(text: &str) -> bool {
    let left = CITATION.replace_all(text, " ");
    let mut words = left
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    words.all(|w| ["see", "cf", "and"].contains(&w.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Snapshot {
        let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        Snapshot(BTreeMap::from([
            ("a/b.py".into(), long.into_bytes()),
            ("c.rs".into(), b"one\r\ntwo".to_vec()),
            ("empty.py".into(), Vec::new()),
        ]))
    }

    fn cited(text: &str) -> Vec<(String, usize, usize)> {
        let found = find(text).into_iter();
        found.map(|(_, c)| (c.path, c.start, c.end)).collect()
    }

    fn pairs(text: &str) -> Vec<(String, usize)> {
        let (_, pairs) = read(text, &source());
        pairs
            .into_iter()
            .map(|p| (p.claim, p.citation.start))
            .collect()
    }

    #[test]
    fn exp_cov_001_citations_follow_the_protocol_pattern() {
        let one = |p: &str, a, b| vec![(p.to_string(), a, b)];
        assert_eq!(cited("`b.py:4`."), one("b.py", 4, 4));
        assert_eq!(cited("**a/b.py:7**"), one("a/b.py", 7, 7));
        assert_eq!(cited("[a.py:3](a.py)"), one("a.py", 3, 3));
        assert_eq!(cited("a.py:5,9"), one("a.py", 5, 5));
        assert_eq!(cited("Dockerfile:3"), one("Dockerfile", 3, 3));
        assert_eq!(cited("./x/y.ts:3–9"), one("x/y.ts", 3, 9));
        assert_eq!(cited("././y.ts:3-9"), one("./y.ts", 3, 9));
        for none in [
            "at 12:30",
            "std::foo",
            "b.py lines 4-5",
            "http://h.example:80",
        ] {
            assert_eq!(cited(none), [], "{none}");
        }
    }

    #[test]
    fn exp_cov_001_validity_needs_an_exact_path_and_a_real_range() {
        let text = "a/b.py:1 a/b.py:40 ./a/b.py:1 a/b.py:41 a/b.py:0 a/b.py:9-8 A/b.py:1 \
                    c.rs:2 c.rs:3 empty.py:1 a/b.py:99999999999999999999999";
        let (counts, _) = read(text, &source());
        assert_eq!(counts, Counts { all: 10, valid: 3 });
    }

    #[test]
    fn exp_cov_001_a_claim_is_a_sentence_a_list_item_or_a_table_row() {
        let text = "First, e.g. here, `x. Y` runs (a/b.py:1). It then\nstops a/b.py:2. Done.\n\n\
                    - Item one. Still item one\n  wrapped a/b.py:3\n- Item two a/b.py:4\n\n\
                    | f | a/b.py:5 |\n| g | a/b.py:6 |\n\n```\ncall a/b.py:7\nnext a/b.py:8\n```\n";
        let mut found = pairs(text);
        found.sort_by_key(|p| p.1);
        let claims: Vec<_> = found.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(
            claims,
            [
                "First, e.g. here, `x. Y` runs (a/b.py:1).",
                "It then stops a/b.py:2.",
                "- Item one. Still item one wrapped a/b.py:3",
                "- Item two a/b.py:4",
                "| f | a/b.py:5 |",
                "| g | a/b.py:6 |",
                "call a/b.py:7",
                "next a/b.py:8",
            ]
        );
    }

    #[test]
    fn a_trailing_citation_belongs_to_the_sentence_before_it() {
        for (text, claim) in [
            (
                "It retries. (see `a/b.py:3`) Then it stops.",
                "It retries. (see `a/b.py:3`)",
            ),
            (
                "It retries. [a/b.py:3]. Then it stops.",
                "It retries. [a/b.py:3].",
            ),
            ("It retries. a/b.py:3", "It retries. a/b.py:3"),
            (
                "It retries. (Stops at a/b.py:3.) Yes.",
                "(Stops at a/b.py:3.)",
            ),
        ] {
            assert_eq!(pairs(text), [(claim.to_string(), 3)]);
        }
    }

    #[test]
    fn exp_cov_001_rows_of_a_table_without_outer_pipes_are_separate_claims() {
        let table = "Action | Evidence\n--- | ---\nstops | a/b.py:1\nkeeps going | a/b.py:1\n";
        let want = ["keeps going | a/b.py:1", "stops | a/b.py:1"].map(|c| (c.to_string(), 1));
        assert_eq!(pairs(table), want);
        assert_eq!(read(table, &source()).0, Counts { all: 1, valid: 1 });
        // Text above it is not part of it, and it ends at a blank line or list.
        let around = format!(
            "It works a/b.py:2\n{table}\nIt ends. So\nit does a/b.py:3.\n\n{table}- one\n  item a/b.py:4\n"
        );
        let found = pairs(&around);
        for claim in [
            "It works a/b.py:2",
            "So it does a/b.py:3.",
            "- one item a/b.py:4",
        ] {
            assert!(found.iter().any(|(c, _)| c == claim), "{claim}: {found:?}");
        }
        assert_eq!(found.len(), 5);
        // A pipe alone does not make a table.
        assert_eq!(pairs("Use a | b here\nas in a/b.py:1.").len(), 1);
        assert_eq!(
            pairs("Use a | b here\nas in a/b.py:1.")[0].0,
            "Use a | b here as in a/b.py:1."
        );
    }

    #[test]
    fn exp_cov_001_one_span_cited_for_two_claims_is_two_pairs() {
        let text = "One thing a/b.py:3. Another thing a/b.py:3. One thing a/b.py:3.";
        assert_eq!(pairs(text).len(), 2);
        assert_eq!(read(text, &source()).0, Counts { all: 1, valid: 1 });
    }

    #[test]
    fn exp_cov_001_an_excerpt_has_ten_lines_either_side() {
        let cite = |path: &str, start, end| Citation {
            path: path.into(),
            start,
            end,
        };
        let text = source().excerpt(&cite("a/b.py", 15, 16)).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!((lines.len(), lines[0]), (22, "      5  line 5"));
        assert_eq!(lines[10], ">    15  line 15");
        assert_eq!(lines[12], "     17  line 17");
        let text = source().excerpt(&cite("c.rs", 2, 2)).unwrap();
        assert_eq!(text, "      1  one\n>     2  two\n");
        assert_eq!(source().excerpt(&cite("c.rs", 3, 3)), None);
    }
}
