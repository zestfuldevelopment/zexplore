//! Removes what would show a grader which arm wrote an answer (protocol 9.3).

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::ops::Range;

use crate::Result;

const MARK: &str = "[removed]";

/// Vendors and models. The arms and their tools come from the caller.
const ALWAYS: [&str; 5] = ["claude", "anthropic", "codex", "openai", "gpt"];

/// Built-in tools share names with ordinary code, so they go only when the
/// answer calls them tools. The rest is how agents report usage and timing.
const PHRASES: [&str; 6] = [
    r"\bmcp__[\w-]+|\bmcp tools?\b",
    r"`?\b(?:Task|Agent|Bash|Read|Grep|Glob|Edit|Write|shell|exec_command)\b`? tools?\b",
    r"\b[0-9][0-9.,]*(?:\s?[km])? tokens (?:used|consumed|spent)\b",
    r"\b(?:used|consumed|spent) [0-9][0-9.,]*(?:\s?[km])? tokens\b",
    r"\b(?:token usage|tokens used): ?[0-9][0-9.,]*(?:\s?[km]\b)?",
    r"\b(?:i|this|search|searching|exploration|investigation|total time:?) (?:took|spent|lasted) [0-9][0-9.,]* ?(?:ms|s|secs?|seconds?|m|mins?|minutes?)\b",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub text: String,
    /// False when it was left in, because the question, the label or a valid
    /// citation contains it.
    pub removed: bool,
}

pub struct Hider(Regex);

impl Hider {
    /// `terms` are arm, model and tool names. Any word containing one goes.
    pub fn new(terms: &[String]) -> Result<Self> {
        // A shorter name would match inside too many ordinary words.
        if let Some(short) = terms.iter().find(|t| t.trim().len() < 3) {
            return Err(format!("the name {short:?} is too short to hide"));
        }
        let names: Vec<_> = ALWAYS
            .iter()
            .map(ToString::to_string)
            .chain(terms.iter().map(|t| regex::escape(t.trim())))
            .collect();
        let word = format!(r"[\w-]*(?:{})(?:[\w-]|\.\w)*", names.join("|"));
        let pattern = format!("{word}|{}", PHRASES.join("|"));
        RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .build()
            .map(Self)
            .map_err(|e| format!("names to hide: {e}"))
    }

    /// Returns the text to show and everything that matched. `known` is the
    /// question and its label. `keep` are places that must stay as they are.
    pub fn apply(&self, text: &str, known: &str, keep: &[Range<usize>]) -> (String, Vec<Match>) {
        let known = known.to_lowercase();
        let (mut out, mut from, mut found) = (String::new(), 0, Vec::new());
        for m in self.0.find_iter(text) {
            let cited = keep.iter().any(|k| k.start < m.end() && m.start() < k.end);
            let removed = !cited && !known.contains(&m.as_str().to_lowercase());
            found.push(Match {
                text: m.as_str().into(),
                removed,
            });
            if removed {
                out.push_str(&text[from..m.start()]);
                out.push_str(MARK);
                from = m.end();
            }
        }
        out.push_str(&text[from..]);
        (out, found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hide(text: &str, known: &str) -> (String, usize) {
        let terms = ["CC-G", "codegraph", "search_literal"].map(String::from);
        let (out, found) = Hider::new(&terms).unwrap().apply(text, known, &[]);
        (out, found.iter().filter(|m| m.removed).count())
    }

    #[test]
    fn exp_cov_001_arm_tool_usage_and_timing_are_removed_and_counted() {
        for (text, want) in [
            (
                "I ran mcp__codegraph__codegraph_explore first.",
                "I ran [removed] first.",
            ),
            (
                "The MCP tool mcp__other__find did it.",
                "The [removed] [removed] did it.",
            ),
            (
                "CodeGraph and `search_literal` agree.",
                "[removed] and `[removed]` agree.",
            ),
            (
                "As claude-opus-5.6, in cc-g.",
                "As [removed], in [removed].",
            ),
            ("Found with the `Grep` tool.", "Found with the [removed]."),
            (
                "I used 12,345 tokens. The search took 4.2 seconds.",
                "I [removed]. The [removed].",
            ),
        ] {
            let (out, removed) = hide(text, "");
            assert_eq!(out, want);
            assert_eq!(removed, want.matches(MARK).count(), "{text}");
        }
    }

    #[test]
    fn ordinary_code_words_stay() {
        for text in [
            "Read and Write are traits; Task is a struct.",
            "The request took 30 seconds before the timeout fired.",
            "The limit is 1000 tokens per request.",
            "The lock is used 3 times.",
            "session-mcp-client.ts connects to an MCP server with callMcpTool.",
        ] {
            assert_eq!(hide(text, ""), (text.to_string(), 0));
        }
    }

    #[test]
    fn a_name_the_question_uses_stays_and_is_recorded() {
        let hider = Hider::new(&[]).unwrap();
        let (out, found) = hider.apply("The codex adapter.", "Where is the Codex adapter?", &[]);
        assert_eq!(out, "The codex adapter.");
        assert_eq!((found.len(), found[0].removed), (1, false));
    }

    #[test]
    fn a_valid_citation_keeps_its_path() {
        let keep = std::iter::once(0..15).collect::<Vec<_>>();
        let hider = Hider::new(&[]).unwrap();
        let (out, _) = hider.apply("src/claude.rs:4 by claude", "", &keep);
        assert_eq!(out, "src/claude.rs:4 by [removed]");
    }
}
