//! Removes what would show a grader or a reviewer which arm wrote an answer
//! (protocol 9.3).

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::LazyLock;

use super::cite::Snapshot;
use crate::Result;

const MARK: &str = "[removed]";

/// Arms and their tools (protocol section 2). They always go: no question,
/// label or pinned source uses them. Run IDs and models come from the runs.
const STUDY: [&str; 9] = [
    r"\bC[CX]-(?:0|[LGS]|Z[0-9])\b",
    r"literal[ -]search (?:control|tool|server)",
    "literal-search",
    "search_literal",
    r"code[ -]?graph",
    r"spanner ?cg",
    r"spanner omni",
    "zexplore",
    r"\bmcp__",
];

/// Vendors and models, which some of the pinned sources also mention.
const VENDORS: &str = "claude|anthropic|codex|openai|gpt";
const MODELS: &str = r"\b(?:claude (?:code|opus|sonnet|haiku|fable)|gpt[ -]?[0-9]|codex cli|(?:opus|sonnet|haiku|fable) [0-9])(?:[ .-]?(?:[0-9]+|astra\b))*";

/// A word with whatever is attached to it, such as a path or a full name.
const BEFORE: &str = r"[\w./@-]*";

const NUMBER: &str = r"[~$]?[0-9]+(?:[.,][0-9]+)*";
const TIME: &str = r"\s?(?:ms|s|secs?|seconds?|m|mins?|minutes?|h|hours?)\b";
const START: &str = r"(?:^|[.!?;|(]\s*)[\s*_`>-]*";
/// Built-in tools. `Read` and `Task` are also ordinary names in code, so
/// they go only where an answer says it used them.
const TOOL: &str = r"[`*]*\b(?:Task|Agent|Bash|Read|Grep|Glob|Edit|Write|shell|exec_command|ripgrep|rg|sed|cat)\b[`*]*";

/// Text before a name that says the answer's author is, or used, the name.
static CLAIMS_IT: LazyLock<Regex> = LazyLock::new(|| {
    let article = r"(?:the |an? )?[`*_]*$";
    let first_person = r"\b(?:i|i'm|i've|we|we've|my|me)\b";
    let verb = "used|using|ran|running|called|calling|queried|asked|tried|with|via|through|as|am";
    let opening = "using|used|ran|via|as|called|queried|asked|(?:searched|found|traced) (?:with|via|using|by)|according to|(?:generated|written|answered) (?:by|with)|(?:model|tool|agent|assistant) ?:";
    pattern(&format!(
        r"(?:{first_person}(?:[^.!?\n]*\b(?:{verb}))?|{START}(?:{opening}))\s+{article}"
    ))
    .expect("a valid pattern")
});

fn pattern(text: &str) -> std::result::Result<Regex, regex::Error> {
    RegexBuilder::new(text)
        .case_insensitive(true)
        .multi_line(true)
        .build()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub text: String,
    /// False when it was left in as evidence about the source.
    pub removed: bool,
}

/// What an answer is about, which decides whether a name is evidence.
pub struct Subject<'a> {
    /// The question and its label.
    pub known: &'a str,
    pub source: &'a Snapshot,
}

pub struct Hider {
    study: Regex,
    vendors: Regex,
    /// The first group is what goes.
    phrases: Vec<Regex>,
}

impl Hider {
    /// `names` are run IDs, models and any further tools, beyond the arms
    /// and tools that the protocol names.
    pub fn new(names: &[String]) -> Result<Self> {
        // A shorter name would match inside too many ordinary words.
        if let Some(short) = names.iter().find(|t| t.trim().len() < 3) {
            return Err(format!("the name {short:?} is too short to hide"));
        }
        let study: Vec<_> = STUDY
            .iter()
            .map(ToString::to_string)
            .chain(names.iter().map(|t| regex::escape(t.trim())))
            .collect();
        let list = format!(r"{TOOL}(?:(?:,? and|,|,? then) (?:the )?{TOOL})*(?: tools?\b)?");
        let subject = "(?:i|this|(?:the |my )?(?:search|searching|exploration|investigation|analysis|session|run))";
        let kind = "(?:total |input |output |overall )?";
        let label = "(?:(?:total|wall|wall[ -]clock|elapsed|input|output|overall|session|run|token|api) )*\
                     (?:tokens?|usage|elapsed|duration|time|runtime|cost)(?: (?:used|usage|count|taken|elapsed|spent))?";
        let phrases = [
            format!(
                r"\b(?:I|we)(?:'ve| have)?(?: \w+ly| also| then| first| just)? (?:used|ran|called|tried|searched (?:with|using)) (?:the |an? )?({list})"
            ),
            format!(r"{START}(?:using|used|ran|via) (?:the )?({list})"),
            format!(r"({TOOL} tools?)\b"),
            format!(r"({NUMBER}(?:\s?[km])? {kind}tokens (?:used|consumed|spent|in total))\b"),
            format!(
                r"\b((?:used|using|consumed|spent) (?:about |around |roughly )?{NUMBER}(?:\s?[km])? {kind}tokens)\b"
            ),
            format!(
                r"{START}({label}[\s*_`]*[:=][\s*_`]*{NUMBER}(?:\s?(?:k|m|tokens?|usd)\b|{TIME})?(?: ?{NUMBER}{TIME})*)"
            ),
            format!(
                r"\b({subject} (?:took|spent|lasted|finished in|completed in) {NUMBER}{TIME}(?: ?{NUMBER}{TIME})*)"
            ),
            format!(
                r"{START}((?:took|elapsed|(?:finished|completed|done) in) {NUMBER}{TIME}(?: ?{NUMBER}{TIME})*)"
            ),
        ];
        let build = |text: &str| pattern(text).map_err(|e| format!("names to hide: {e}"));
        Ok(Self {
            study: build(&format!("{BEFORE}(?:{}){BEFORE}", study.join("|")))?,
            vendors: build(&format!(
                r"{MODELS}|\bmcp tools?\b|{BEFORE}(?:{VENDORS}){BEFORE}"
            ))?,
            phrases: phrases.iter().map(|p| build(p)).collect::<Result<_>>()?,
        })
    }

    /// Returns the text to show and everything that matched. `keep` are
    /// places that stay as they are, such as valid citations.
    pub fn apply(
        &self,
        text: &str,
        about: &Subject,
        keep: &[Range<usize>],
    ) -> (String, Vec<Match>) {
        let known = about.known.to_lowercase();
        let is_known = |word: &str| known.contains(&word.to_lowercase());
        let mut spans: Vec<(Range<usize>, bool)> = Vec::new();
        for m in self.study.find_iter(text) {
            spans.push((trim(text, m.range()), true));
        }
        for m in self.vendors.find_iter(text) {
            let at = trim(text, m.range());
            let word = &text[at.clone()];
            // `OpenAI.Timeout`, `CLAUDE.md` or `MCP tool`, not a bare name.
            let bare = VENDORS.split('|').any(|v| word.eq_ignore_ascii_case(v))
                || word.contains(' ') && !word.to_lowercase().starts_with("mcp");
            let evidence = is_known(word) || !bare && about.source.mentions(word);
            spans.push((
                at.clone(),
                !evidence || CLAIMS_IT.is_match(&text[..at.start]),
            ));
        }
        for phrase in &self.phrases {
            for found in phrase.captures_iter(text) {
                let at = found.get(1).expect("the first group").range();
                let evidence = is_known(&text[at.clone()]);
                spans.push((at, !evidence));
            }
        }
        for (at, removed) in &mut spans {
            *removed &= !keep.iter().any(|k| k.start < at.end && at.start < k.end);
        }
        // Where two rules meet, the longer match that goes decides.
        spans.sort_by_key(|(at, removed)| (at.start, !removed, usize::MAX - at.end));
        let (mut out, mut from, mut found) = (String::new(), 0, Vec::new());
        for (at, removed) in spans {
            if at.end <= from {
                continue;
            }
            found.push(Match {
                text: text[at.clone()].into(),
                removed,
            });
            if removed {
                if at.start >= from {
                    out.push_str(&text[from..at.start]);
                    out.push_str(MARK);
                }
                from = at.end;
            }
        }
        out.push_str(&text[from..]);
        (out, found)
    }
}

/// Leaves out the punctuation that ends a sentence.
fn trim(text: &str, at: Range<usize>) -> Range<usize> {
    let kept = text[at.clone()].trim_end_matches(['.', '/', '-']);
    at.start..at.start + kept.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn hide(text: &str, known: &str) -> (String, usize) {
        let names = [
            "pilot-run-01",
            "pilot-run-02",
            "claude-opus-5-6",
            "gpt-6.3-astra",
        ];
        let source = Snapshot(BTreeMap::from([
            (".claude/commands/ship.md".into(), Vec::new()),
            (
                "a.ts".into(),
                b"throw new OpenAI.Timeout(CLAUDE.md) // every MCP tool".to_vec(),
            ),
        ]));
        let about = Subject {
            known,
            source: &source,
        };
        let hider = Hider::new(&names.map(String::from)).unwrap();
        let (out, found) = hider.apply(text, &about, &[]);
        (out, found.iter().filter(|m| m.removed).count())
    }

    #[test]
    fn exp_cov_001_arm_tool_model_run_usage_and_timing_are_removed_and_counted() {
        for (text, want) in [
            // Both found in the review of PR 16.
            (
                "I used the literal-search control search_literal at a.rs:3 (pilot-run-01).",
                "I used the [removed] [removed] at a.rs:3 ([removed]).",
            ),
            (
                "Using Claude Opus 5.6 I used `Grep` in pilot-run-02. Elapsed: 12s. Total tokens: 4000.",
                "Using [removed] I used [removed] in [removed]. [removed]. [removed].",
            ),
            (
                "I ran mcp__codegraph__codegraph_explore first.",
                "I ran [removed] first.",
            ),
            (
                "The MCP tools mcp__other__find did it.",
                "The [removed] [removed] did it.",
            ),
            (
                "CodeGraph, SpannerCG and .codegraph/index.db.",
                "[removed], [removed] and [removed].",
            ),
            (
                "As claude-opus-5-6, in cc-g.",
                "As [removed], in [removed].",
            ),
            (
                "I am GPT-6.3 Astra. Claude Code is not.",
                "I am [removed]. [removed] is not.",
            ),
            ("Found with the `Grep` tool.", "Found with the [removed]."),
            (
                "I first used Grep, Glob and `Read`.",
                "I first used [removed].",
            ),
            ("Used rg.\nVia shell.", "Used [removed].\nVia [removed]."),
            (
                "I used 12,345 tokens. The search took 4.2 seconds.",
                "I [removed]. [removed].",
            ),
            (
                "**Duration:** 3m 12s\n- Cost: $0.12",
                "**[removed]\n- [removed]",
            ),
            (
                "Took 3 minutes 5 seconds; token usage: 41k",
                "[removed]; [removed]",
            ),
        ] {
            let (out, removed) = hide(text, "");
            assert_eq!(out, want);
            assert_eq!(removed, want.matches(MARK).count(), "{text}");
        }
    }

    #[test]
    fn exp_cov_001_ordinary_code_words_stay() {
        for text in [
            "Read and Write are traits; Task is a struct.",
            "The request took 30 seconds before the timeout fired.",
            "The limit is 1000 tokens per request.",
            "The lock is used 3 times.",
            "session-mcp-client.ts connects to an MCP server with callMcpTool.",
            "I found that a Task can Read and then Write.",
            "It stops at a duration of 30 seconds, and the time is 5.",
        ] {
            assert_eq!(hide(text, ""), (text.to_string(), 0));
        }
    }

    #[test]
    fn exp_cov_001_a_name_stays_as_evidence_but_not_as_self_attribution() {
        let question = "Where is the Codex adapter?";
        for (text, want) in [
            (
                "The Codex adapter is in a.ts.",
                "The Codex adapter is in a.ts.",
            ),
            (
                "I found that the Codex adapter reads it.",
                "I found that the Codex adapter reads it.",
            ),
            (
                "I used Codex to find the Codex adapter.",
                "I used [removed] to find the Codex adapter.",
            ),
            ("As Codex, I looked.", "As [removed], I looked."),
            ("I'm Codex.", "I'm [removed]."),
            ("Model: Codex", "Model: [removed]"),
            // In the source, not in the question.
            ("It throws OpenAI.Timeout.", "It throws OpenAI.Timeout."),
            (
                "See .claude/commands/ship.md.",
                "See .claude/commands/ship.md.",
            ),
            ("It loads CLAUDE.md.", "It loads CLAUDE.md."),
            ("See .claude/other.md.", "See [removed]."),
            (
                "The client calls each MCP tool.",
                "The client calls each MCP tool.",
            ),
            ("I used an MCP tool.", "I used an [removed]."),
            ("Claude found it.", "[removed] found it."),
        ] {
            assert_eq!(hide(text, question).0, want);
        }
    }

    #[test]
    fn a_study_name_goes_even_if_the_question_has_it() {
        assert_eq!(
            hide("Run CodeGraph.", "What is CodeGraph?").0,
            "Run [removed]."
        );
    }

    #[test]
    fn a_valid_citation_keeps_its_path() {
        let keep = std::iter::once(0..15).collect::<Vec<_>>();
        let about = Subject {
            known: "",
            source: &Snapshot::default(),
        };
        let hider = Hider::new(&[]).unwrap();
        let (out, _) = hider.apply("src/claude.rs:4 by claude", &about, &keep);
        assert_eq!(out, "src/claude.rs:4 by [removed]");
    }
}
