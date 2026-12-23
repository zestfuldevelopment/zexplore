//! Which runs a stage makes, and in what order (EXP-COV-001).
//!
//! A block is one question at one repetition with one run of each arm. Blocks,
//! and the arms inside a block, are ordered by the SHA-256 of the seed and
//! their names, so anyone can reproduce the order from the recorded seed.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::ledger::Kind;
use crate::{Result, arms, digest};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Screen,
    Pilot,
}

impl Stage {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "screen" => Ok(Self::Screen),
            "pilot" => Ok(Self::Pilot),
            other => Err(format!(
                "stage {other:?} is refused: the project owner approved the screen and the \
                 pilot only. Stage 2 and later need a new answer"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Pilot => "pilot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    CrossFile,
    Ambiguous,
    DirectLookup,
    Absent,
}

impl Class {
    pub fn is_broad(self) -> bool {
        matches!(self, Class::CrossFile | Class::Ambiguous)
    }
}

/// The parts of a question that scheduling needs. The expected answer is
/// never loaded here, so it cannot reach a prompt.
#[derive(Debug, Clone)]
pub struct Question {
    pub id: String,
    pub corpus: String,
    pub class: Class,
    /// `study`, `pilot` or `session`.
    pub set: String,
    pub rank: Option<u32>,
    pub prompt: String,
    /// Found only in the answer keys.
    pub canary: String,
}

/// Every question below `corpus/questions`, ordered by id.
pub fn questions(corpus: &Path) -> Result<Vec<Question>> {
    #[derive(Deserialize)]
    struct File {
        canary: String,
        corpus: String,
        questions: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        class: Class,
        set: String,
        rank: Option<u32>,
        prompt: String,
    }
    let dir = corpus.join("questions");
    let at = |e: std::io::Error| format!("{}: {e}", dir.display());
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(at)? {
        let path = entry.map_err(at)?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file: File =
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        found.extend(file.questions.into_iter().map(|q| Question {
            id: q.id,
            corpus: file.corpus.clone(),
            class: q.class,
            set: q.set,
            rank: q.rank,
            prompt: q.prompt,
            canary: file.canary.clone(),
        }));
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(found)
}

/// The closed-book arms of the screen: one for each parent model.
pub const SCREEN: [(&str, &str); 2] = [("closed-claude", "CC-0"), ("closed-codex", "CX-0")];
pub const PILOT_REPETITIONS: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Planned {
    /// Names the run, and with an attempt number its output directory.
    pub run: String,
    pub block: usize,
    pub question: String,
    pub repetition: u32,
    /// An arm of the pilot, or a closed-book arm of the screen.
    pub arm: String,
    pub kind: Kind,
}

/// The stage's runs in the order they are made.
pub fn plan(stage: Stage, questions: &[Question], seed: u64) -> Result<Vec<Planned>> {
    let key = |parts: &[&str]| {
        let text = format!("{seed}\n{}\n{}", stage.name(), parts.join("\n"));
        digest::sha256(text.as_bytes())
    };
    let chosen = questions.iter().filter(|q| match stage {
        // Absent symbols are not screened: "it does not exist" can be guessed.
        Stage::Screen => q.set == "study" && q.class != Class::Absent,
        Stage::Pilot => q.set == "pilot",
    });
    let (arms, repetitions): (Vec<&str>, u32) = match stage {
        Stage::Screen => (SCREEN.iter().map(|(arm, _)| *arm).collect(), 1),
        Stage::Pilot => (arms::PILOT.to_vec(), PILOT_REPETITIONS),
    };
    let mut blocks: Vec<(&Question, u32)> = chosen
        .flat_map(|q| (1..=repetitions).map(move |r| (q, r)))
        .collect();
    if blocks.is_empty() {
        return Err(format!("the corpus has no {} questions", stage.name()));
    }
    blocks.sort_by_cached_key(|(q, r)| key(&[&q.id, &r.to_string()]));

    let mut runs = Vec::new();
    for (block, (question, repetition)) in blocks.into_iter().enumerate() {
        let mut order = arms.clone();
        order.sort_by_cached_key(|arm| key(&[&question.id, &repetition.to_string(), arm]));
        for arm in order {
            runs.push(Planned {
                run: format!("{}-{}-r{repetition}-{arm}", stage.name(), question.id),
                block,
                question: question.id.clone(),
                repetition,
                arm: arm.into(),
                kind: match stage {
                    Stage::Screen => Kind::Screen,
                    Stage::Pilot if question.class.is_broad() => Kind::Broad,
                    Stage::Pilot => Kind::Narrow,
                },
            });
        }
    }
    Ok(runs)
}

/// The arm behind a planned arm name: itself, or the parent agent of a
/// closed-book arm.
pub fn parent_arm(arm: &str) -> Result<arms::Arm> {
    let id = SCREEN.iter().find(|(closed, _)| *closed == arm);
    arms::get(id.map_or(arm, |(_, id)| id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn corpus() -> Vec<Question> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        questions(&dir).unwrap()
    }

    #[test]
    fn exp_cov_001_the_corpus_gives_168_screen_and_32_pilot_runs() {
        let corpus = corpus();
        let screen = plan(Stage::Screen, &corpus, 1).unwrap();
        let pilot = plan(Stage::Pilot, &corpus, 1).unwrap();
        assert_eq!((screen.len(), pilot.len()), (168, 32));
        let ids: BTreeSet<_> = screen.iter().chain(&pilot).map(|p| &p.run).collect();
        assert_eq!(ids.len(), 200);
        for (runs, size) in [(&screen, 2), (&pilot, 4)] {
            let mut blocks: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
            for (at, run) in runs.iter().enumerate() {
                // Runs of a block follow one another.
                assert_eq!(run.block, at / size);
                blocks.entry(run.block).or_default().insert(&run.arm);
            }
            assert!(blocks.values().all(|arms| arms.len() == size));
        }
    }

    #[test]
    fn exp_cov_001_every_arm_is_asked_in_the_protocols_words() {
        let protocol = include_str!("../../../docs/evaluation/protocol.md").replace("\r\n", "\n");
        let prompt = include_str!("../prompts/question.txt").replace("\r\n", "\n");
        let block = format!("```text\n{}\n```", prompt.trim_end());
        assert!(protocol.contains(&block), "{block}");
    }

    #[test]
    fn exp_cov_001_the_seed_fixes_the_order_and_nothing_else_does() {
        let corpus = corpus();
        let mut reversed = corpus.clone();
        reversed.reverse();
        for stage in [Stage::Screen, Stage::Pilot] {
            let first = plan(stage, &corpus, 7).unwrap();
            assert_eq!(first, plan(stage, &reversed, 7).unwrap());
            assert_ne!(first, plan(stage, &corpus, 8).unwrap());
        }
        // Arm order varies between blocks.
        let pilot = plan(Stage::Pilot, &corpus, 7).unwrap();
        let orders: BTreeSet<Vec<&str>> = pilot
            .chunks(4)
            .map(|block| block.iter().map(|r| r.arm.as_str()).collect())
            .collect();
        assert!(orders.len() > 1);
    }

    #[test]
    fn exp_cost_001_only_the_approved_stages_exist() {
        for name in ["stage2", "baseline", "confirmation", "2"] {
            assert!(
                Stage::parse(name).unwrap_err().contains("new answer"),
                "{name}"
            );
        }
        assert_eq!(Stage::parse("pilot"), Ok(Stage::Pilot));
    }
}
