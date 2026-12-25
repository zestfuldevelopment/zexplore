//! The one count of runs and tokens across the screen and the pilot
//! (EXP-COST-001).
//!
//! An append-only file of JSON lines. A session is recorded before it starts,
//! so a runner that dies cannot lose it. Token use that is unknown stays
//! unknown and stops the schedule until a person records a figure.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::Result;
use crate::limits::Limits;
use crate::usage::Cli;

/// Approved by the project owner for the screen and the pilot together.
/// Changing any of these needs a new decision, not a configuration change.
/// One first start for each planned run: 168 and 32.
pub const PLANNED_RUNS: u64 = 200;
/// Later starts of a planned run: to repeat an invalid one, or to make an
/// abandoned block again. They are never used for another run.
pub const EXTRA_STARTS: u64 = 30;
pub const MAX_RUNS: u64 = PLANNED_RUNS + EXTRA_STARTS;
pub const MAX_TOKENS: u64 = 25_000_000;

/// What a session is, for the run count and for what to set aside before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Screen,
    Broad,
    Narrow,
    /// A grading request. It uses tokens but is not one of the runs.
    Grading,
}

impl Kind {
    pub fn is_run(self) -> bool {
        self != Kind::Grading
    }

    /// The protocol's planning figure, used until something larger is seen.
    pub fn planned_tokens(self) -> u64 {
        match self {
            Kind::Screen => 24_000,
            Kind::Broad => 500_000,
            Kind::Narrow => 100_000,
            Kind::Grading => 60_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Entry {
    /// The first line. A ledger of test sessions never takes real ones.
    Open { real: bool },
    /// A stage's schedule, fixed when its first session starts.
    Plan {
        stage: String,
        digest: String,
        seed: u64,
    },
    /// A block is begun, or begun again. What an earlier attempt at these
    /// runs gave is no longer counted: it stays here and in the totals, and is
    /// not analysed (protocol section 10).
    Block { runs: Vec<String> },
    Start {
        /// The attempt, and the name of its output directory.
        id: String,
        /// The planned run this attempts. Its id for a grading request.
        run: String,
        kind: Kind,
        cli: Cli,
        at_ms: u64,
    },
    End {
        id: String,
        /// The protocol's class for the run.
        class: String,
        tokens: Option<u64>,
        /// A lower bound, for when `tokens` is unknown.
        at_least: u64,
        /// Added for responses the CLI says it lost and reports nothing for.
        /// Kept apart from what was measured.
        #[serde(default)]
        estimate: u64,
        limits: Limits,
        problems: Vec<String>,
        /// A stop this session calls for. It is part of the line that holds
        /// its evidence, so one cannot be saved without the other.
        #[serde(default)]
        halt: Option<Halt>,
    },
    /// What Codex said of its limits just before or after the session `id`.
    Reading {
        id: String,
        after: bool,
        /// "unchanged", "fell" or "lost", against the balance seen before.
        /// The figure itself is kept out of the ledger.
        credit: Option<String>,
        /// The largest change of any window since the reading before the
        /// session, for a reading after one.
        moved: Option<f64>,
        limits: Limits,
        /// A stop this reading calls for.
        #[serde(default)]
        halt: Option<Halt>,
    },
    /// The added tool failed its check, so no session started.
    Unhealthy {
        id: String,
        run: String,
        why: String,
    },
    /// A person's figure for a session whose use is unknown.
    Resolve {
        id: String,
        tokens: u64,
        why: String,
    },
    /// Use outside the runner, such as a third review done by an agent.
    External {
        id: String,
        tokens: u64,
        why: String,
        /// None if nobody said what it was for.
        #[serde(default)]
        kind: Option<Charge>,
    },
    /// A run needed more starts than are approved. Nothing more starts, not
    /// even a run never made, until a person has asked.
    Exhausted { why: String },
    /// A person has looked, and every stop before this is lifted.
    Resume { why: String },
}

/// What a charge from outside the runner was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Charge {
    /// It helped to grade this study's answers.
    Grading,
    /// It stands in for responses that Codex lost in an isolation control.
    Estimate,
    /// Earlier sessions, isolation controls and anything else.
    Other,
}

/// Why nothing more may start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Halt {
    pub why: String,
    /// No session before this time. With none, a person has to say why it is
    /// safe to go on.
    pub until_unix_s: Option<u64>,
}

/// Which of the two counts of starts would be passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Short {
    Planned(String),
    Extra(String),
}

/// Holds the file's lock, so one runner works on a study at a time.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    file: File,
    entries: Vec<Entry>,
}

pub const FILE: &str = "ledger.jsonl";

impl Ledger {
    /// Opens the ledger in `dir`, creating it for `real` or test sessions.
    pub fn open(dir: &Path, real: bool) -> Result<Self> {
        let ledger = Self::load(dir, Some(real))?;
        match ledger.entries.first() {
            Some(Entry::Open { real: was }) if *was == real => Ok(ledger),
            _ => Err(format!(
                "{} belongs to {} sessions",
                ledger.path.display(),
                if real { "test" } else { "real" }
            )),
        }
    }

    /// Opens a ledger that already exists.
    pub fn existing(dir: &Path) -> Result<Self> {
        Self::load(dir, None)
    }

    fn load(dir: &Path, create: Option<bool>) -> Result<Self> {
        let path = dir.join(FILE);
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        if create.is_some() {
            std::fs::create_dir_all(dir).map_err(at)?;
        }
        // Not opened to append: Windows will not shorten such a file.
        let mut file = File::options()
            .read(true)
            .write(true)
            .truncate(false)
            .create(create.is_some())
            .open(&path)
            .map_err(at)?;
        file.try_lock()
            .map_err(|e| format!("{} is in use by another runner: {e}", path.display()))?;
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(at)?;
        // A line cut short was never acted on: it is written before the act.
        let whole = text.rfind('\n').map_or(0, |i| i + 1);
        if whole < text.len() {
            file.set_len(whole as u64).map_err(at)?;
        }
        // The lock keeps others out, so every append goes on from here.
        file.seek(SeekFrom::Start(whole as u64)).map_err(at)?;
        let entries = text[..whole]
            .lines()
            .enumerate()
            .map(|(n, line)| {
                serde_json::from_str(line)
                    .map_err(|e| format!("{} line {}: {e}", path.display(), n + 1))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut ledger = Self {
            path,
            file,
            entries,
        };
        if let (true, Some(real)) = (ledger.entries.is_empty(), create) {
            ledger.append(Entry::Open { real })?;
        }
        Ok(ledger)
    }

    pub fn append(&mut self, entry: Entry) -> Result<()> {
        let mut line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
        line.push('\n');
        self.file
            .write_all(line.as_bytes())
            .and_then(|()| self.file.sync_data())
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.entries.push(entry);
        Ok(())
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn runs_started(&self) -> u64 {
        let (first, extra) = self.starts();
        first + extra
    }

    /// The first starts and the extra starts made so far.
    pub fn starts(&self) -> (u64, u64) {
        let mut runs = BTreeSet::new();
        let (mut first, mut extra) = (0, 0);
        for entry in &self.entries {
            match entry {
                Entry::Start { run, kind, .. } if kind.is_run() => {
                    if runs.insert(run.as_str()) {
                        first += 1;
                    } else {
                        extra += 1;
                    }
                }
                _ => {}
            }
        }
        (first, extra)
    }

    /// Whether the approved starts cover one start of each of `runs`.
    pub fn room(&self, runs: &[&str]) -> std::result::Result<(), Short> {
        let started = |run: &str| {
            let of_run = |e: &Entry| matches!(e, Entry::Start { run: r, .. } if r == run);
            self.entries.iter().any(of_run)
        };
        let again = runs.iter().filter(|r| started(r)).count() as u64;
        let new = runs.len() as u64 - again;
        let (first, extra) = self.starts();
        if extra + again > EXTRA_STARTS {
            return Err(Short::Extra(format!(
                "this needs {again} extra starts and {extra} of the {EXTRA_STARTS} approved are \
                 used: start nothing more and ask explore-lead"
            )));
        }
        if first + new > PLANNED_RUNS {
            return Err(Short::Planned(format!(
                "this needs {new} first starts and {first} of the {PLANNED_RUNS} planned are \
                 made: ask explore-lead"
            )));
        }
        Ok(())
    }

    /// Recorded use. Sessions in `unknown` are not in it.
    pub fn tokens(&self) -> u64 {
        let figures = self.entries.iter().map(|e| match e {
            Entry::End {
                tokens, estimate, ..
            } => tokens.unwrap_or(0).saturating_add(*estimate),
            Entry::Resolve { tokens, .. } | Entry::External { tokens, .. } => *tokens,
            _ => 0,
        });
        figures.fold(0, u64::saturating_add)
    }

    /// The part of [`Ledger::tokens`] that is estimated, not measured.
    pub fn estimated(&self) -> u64 {
        let figures = self.entries.iter().map(|e| match e {
            Entry::End { estimate, .. } => *estimate,
            Entry::External {
                tokens,
                kind: Some(Charge::Estimate),
                ..
            } => *tokens,
            _ => 0,
        });
        figures.fold(0, u64::saturating_add)
    }

    /// Sessions whose use nobody knows yet, with the lower bound of each.
    pub fn unknown(&self) -> BTreeMap<&str, u64> {
        let mut open = BTreeMap::new();
        for entry in &self.entries {
            match entry {
                Entry::Start { id, .. } => {
                    open.insert(id.as_str(), 0);
                }
                Entry::End {
                    id,
                    tokens: Some(_),
                    ..
                }
                | Entry::Resolve { id, .. } => {
                    open.remove(id.as_str());
                }
                Entry::End { id, at_least, .. } => {
                    open.insert(id.as_str(), *at_least);
                }
                _ => {}
            }
        }
        open
    }

    /// Attempts that began and have no end: the runner died during them.
    pub fn unfinished(&self) -> Vec<String> {
        let mut open = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::Start { id, .. } => open.push(id.clone()),
                Entry::End { id, .. } => open.retain(|o| o != id),
                _ => {}
            }
        }
        open
    }

    /// The stops nobody has lifted: the latest that needs a person, and the
    /// one that lasts longest among those that end by themselves. A failed
    /// health check is a stop that needs a person.
    fn halts(&self) -> (Option<&str>, Option<(&str, u64)>) {
        let (mut person, mut timed) = (None, None::<(&str, u64)>);
        for entry in &self.entries {
            let (why, until) = match entry {
                Entry::End { halt: Some(h), .. } | Entry::Reading { halt: Some(h), .. } => {
                    (h.why.as_str(), h.until_unix_s)
                }
                Entry::Unhealthy { why, .. } | Entry::Exhausted { why } => (why.as_str(), None),
                Entry::Resume { .. } => {
                    (person, timed) = (None, None);
                    continue;
                }
                _ => continue,
            };
            match until {
                None => person = Some(why),
                Some(until) if timed.is_none_or(|(_, t)| until > t) => timed = Some((why, until)),
                Some(_) => {}
            }
        }
        (person, timed)
    }

    /// What to set aside before a session of `kind`: the planning figure, or
    /// the largest use seen for that kind if that is more.
    pub fn reserve(&self, kind: Kind) -> u64 {
        let mut kinds = BTreeMap::new();
        let mut largest = kind.planned_tokens();
        for entry in &self.entries {
            match entry {
                Entry::Start { id, kind, .. } => {
                    kinds.insert(id.as_str(), *kind);
                }
                Entry::End {
                    id,
                    tokens,
                    at_least,
                    estimate,
                    ..
                } if kinds.get(id.as_str()) == Some(&kind) => {
                    largest = largest.max(tokens.unwrap_or(*at_least).saturating_add(*estimate));
                }
                _ => {}
            }
        }
        largest
    }

    /// What has to be dealt with before anything at all starts: a pause, or a
    /// session whose use is unknown.
    pub fn held(&self, now_unix_s: u64) -> std::result::Result<(), String> {
        let (person, timed) = self.halts();
        if let Some(why) = person {
            return Err(format!("paused: {why}. Say why it is safe with resume"));
        }
        // A pause for a usage limit lasts until the limit resets.
        if let Some((why, until)) = timed.filter(|(_, until)| *until > now_unix_s) {
            return Err(format!("paused: {why}. It resets at unix time {until}"));
        }
        if let Some((id, at_least)) = self.unknown().first_key_value() {
            return Err(format!(
                "the token use of {id} is unknown (at least {at_least}): record a figure with resolve"
            ));
        }
        Ok(())
    }

    /// Whether a session of `kind` may start now, and if not why. For a run,
    /// [`Ledger::room`] has to agree as well.
    pub fn may_start(&self, kind: Kind, now_unix_s: u64) -> std::result::Result<(), String> {
        self.held(now_unix_s)?;
        let (used, reserve) = (self.tokens(), self.reserve(kind));
        if used.saturating_add(reserve) > MAX_TOKENS {
            return Err(format!(
                "{used} tokens used and {reserve} set aside for the next session would pass \
                 the approved {MAX_TOKENS}: ask explore-lead"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::TempDir;

    fn session(ledger: &mut Ledger, id: &str, kind: Kind, tokens: Option<u64>) {
        let start = Entry::Start {
            id: id.into(),
            run: id.into(),
            kind,
            cli: Cli::Claude,
            at_ms: 0,
        };
        ledger.append(start).unwrap();
        let end = Entry::End {
            id: id.into(),
            class: "completed".into(),
            tokens,
            at_least: 5,
            estimate: 0,
            limits: Limits::default(),
            problems: vec![],
            halt: None,
        };
        ledger.append(end).unwrap();
    }

    /// Closes the ledger, to open it again. Until it runs, a program that another test is just
    /// starting has a copy of the open file, and would keep the lock that dropping it leaves.
    fn close(ledger: Ledger) {
        ledger.file.unlock().unwrap();
    }

    #[test]
    fn exp_cost_001_first_starts_and_extra_starts_are_counted_apart() {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), false).unwrap();
        // A block stopped after two of its four runs: making it again takes
        // two extra starts and two first ones.
        session(&mut ledger, "a", Kind::Broad, Some(1));
        session(&mut ledger, "b", Kind::Broad, Some(1));
        for run in ["a", "b", "c", "d"] {
            session(&mut ledger, run, Kind::Broad, Some(1));
        }
        assert_eq!(ledger.starts(), (4, 2));
        for _ in 2..EXTRA_STARTS {
            assert_eq!(ledger.room(&["a"]), Ok(()));
            session(&mut ledger, "a", Kind::Broad, Some(1));
        }
        // The 31st extra start is refused though planned runs are left, and a
        // run never made still has its first.
        assert!(matches!(ledger.room(&["a"]), Err(Short::Extra(_))));
        assert_eq!(ledger.room(&["new"]), Ok(()));
        // Extra starts are not for other runs, nor first starts for repeats.
        for n in 4..PLANNED_RUNS {
            assert_eq!(ledger.room(&[&format!("r{n}")]), Ok(()));
            session(&mut ledger, &format!("r{n}"), Kind::Screen, Some(1));
        }
        assert_eq!(ledger.starts(), (PLANNED_RUNS, EXTRA_STARTS));
        assert_eq!(ledger.runs_started(), MAX_RUNS);
        assert!(matches!(ledger.room(&["new"]), Err(Short::Planned(_))));
        // Grading is not a run.
        session(&mut ledger, "g", Kind::Grading, Some(1));
        assert_eq!(ledger.starts(), (PLANNED_RUNS, EXTRA_STARTS));
    }

    #[test]
    fn exp_cost_001_a_session_that_could_pass_the_token_limit_does_not_start() {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), false).unwrap();
        session(&mut ledger, "a", Kind::Broad, Some(24_000_000));
        // What was seen is now what gets set aside for a broad question.
        assert_eq!(ledger.reserve(Kind::Broad), 24_000_000);
        assert!(ledger.may_start(Kind::Broad, 0).is_err());
        assert_eq!(ledger.may_start(Kind::Narrow, 0), Ok(()));
        let external = Entry::External {
            id: "review".into(),
            tokens: 950_000,
            why: "third review".into(),
            kind: None,
        };
        ledger.append(external).unwrap();
        let why = ledger.may_start(Kind::Narrow, 0).unwrap_err();
        assert!(why.contains("24950000 tokens used"), "{why}");
    }

    #[test]
    fn exp_cost_001_unknown_use_stops_until_a_person_records_it() {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), false).unwrap();
        session(&mut ledger, "a", Kind::Screen, None);
        let why = ledger.may_start(Kind::Screen, 0).unwrap_err();
        assert!(why.contains("a is unknown (at least 5)"), "{why}");
        assert_eq!(ledger.tokens(), 0);
        let resolve = Entry::Resolve {
            id: "a".into(),
            tokens: 70,
            why: "from the provider".into(),
        };
        ledger.append(resolve).unwrap();
        assert_eq!(ledger.may_start(Kind::Screen, 0), Ok(()));
        assert_eq!(ledger.tokens(), 70);
    }

    #[test]
    fn exp_cost_001_pauses_hold_until_the_reset_or_a_person() {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), false).unwrap();
        let pause = |until_unix_s| Entry::Reading {
            id: "a".into(),
            after: true,
            credit: None,
            moved: None,
            limits: Limits::default(),
            halt: Some(Halt {
                why: "w".into(),
                until_unix_s,
            }),
        };
        ledger.append(pause(Some(100))).unwrap();
        ledger.append(pause(Some(50))).unwrap();
        assert!(ledger.may_start(Kind::Screen, 99).is_err());
        assert_eq!(ledger.may_start(Kind::Screen, 100), Ok(()));
        ledger.append(pause(None)).unwrap();
        // A later stop with an end does not replace one that needs a person.
        ledger.append(pause(Some(100))).unwrap();
        assert!(ledger.may_start(Kind::Screen, u64::MAX).is_err());
        ledger.append(Entry::Resume { why: "ok".into() }).unwrap();
        assert_eq!(ledger.may_start(Kind::Screen, 0), Ok(()));
    }

    #[test]
    fn exp_cov_001_a_ledger_survives_a_cut_line_and_refuses_a_second_runner() {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), false).unwrap();
        session(&mut ledger, "a", Kind::Screen, Some(1));
        assert!(
            Ledger::open(dir.path(), false)
                .unwrap_err()
                .contains("in use")
        );
        close(ledger);
        let path = dir.path().join(FILE);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str(r#"{"event":"start","id":"b"#);
        std::fs::write(&path, text).unwrap();
        let ledger = Ledger::open(dir.path(), false).unwrap();
        assert_eq!((ledger.runs_started(), ledger.entries().len()), (1, 3));
        close(ledger);
        assert!(
            Ledger::open(dir.path(), true)
                .unwrap_err()
                .contains("test sessions")
        );
    }
}
