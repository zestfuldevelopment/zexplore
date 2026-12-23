//! Runs the screen and the pilot as the protocol describes them, and stops at
//! the approved limits (EXP-COV-001, EXP-COST-001).
//!
//! Everything a study does is under one directory outside any repository,
//! with one ledger. Using a second directory would count from zero again, so
//! the screen, the pilot and their grading share one.
#![cfg(target_os = "linux")]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::account;
use crate::arms::{self, Arm, Tool};
use crate::corpus::{self, Source};
use crate::health::{self, Health};
use crate::ledger::{EXTRA_STARTS, Entry, Halt, Kind, Ledger, MAX_RUNS, MAX_TOKENS, Short};
use crate::limits::{self, CODEX_ALARM, Limits};
use crate::sandbox::Mount;
use crate::schedule::{self, Planned, Question, Stage};
use crate::select;
use crate::send::{Reply, Request, Sender, Stop};
use crate::session::{self, Config, Label, LoginKind, McpServer, MountConfig};
use crate::usage::{self, Cli};
use crate::{Result, digest, freeze, git, host, secrets};

/// A run is made once and repeated at most twice (protocol section 6).
const MAX_ATTEMPTS: u32 = 3;
const QUESTION_PROMPT: &str = include_str!("../prompts/question.txt");
const SCREEN_PROMPT: &str = include_str!("../prompts/screen.txt");
const CLOSED_BOOK_SECS: u64 = 600;
const INDEX_SECS: u64 = 1800;
/// Requests in a row over which an unmoving Codex window is taken for stale.
const STILL_LIMIT: usize = 10;
/// CodeGraph reports usage and starts a daemon unless told not to.
const INDEX_ENV: [(&str, &str); 3] = [
    ("CODEGRAPH_TELEMETRY", "0"),
    ("DO_NOT_TRACK", "1"),
    ("CODEGRAPH_NO_DAEMON", "1"),
];

/// What one study runs on this host. Relative paths are from its own file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Study {
    /// Commit of the merged protocol the runs are made under.
    pub protocol_commit: String,
    /// Fixes the order of blocks and of arms. It is published.
    pub seed: u64,
    /// The `corpus` directory.
    pub corpus: PathBuf,
    /// The recorded digest of the frozen corpus (protocol section 9.2, step 1).
    pub corpus_sha256: Option<String>,
    /// The digest of the selection made after the screen (step 2).
    pub selection_sha256: Option<String>,
    /// `subscription` for real sessions, `none` for test doubles.
    pub login: LoginKind,
    /// Native executables, not script wrappers.
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// Package directory of each added tool, by the name its arm gives it.
    #[serde(default)]
    pub tools: BTreeMap<String, PathBuf>,
    /// Manifest and clone by corpus id, where the corpus's own are not enough.
    #[serde(default)]
    pub repositories: BTreeMap<String, Repository>,
    /// For each CLI, the report `control` printed for this binary.
    #[serde(default)]
    pub controls: BTreeMap<String, PathBuf>,
    /// The tokens of each session before this study that the approved limit
    /// covers, by the ID it is charged under. The protocol lists them. The
    /// controls above are not among them. Real sessions need it.
    pub earlier: Option<BTreeMap<String, u64>>,
}

/// What the report of an isolation control says that it used.
pub struct ControlUse {
    /// From the report's own bytes: another control can have the same run ID.
    pub id: String,
    pub run_id: String,
    /// None if the report does not give all of it.
    pub tokens: Option<u64>,
    pub at_least: u64,
}

impl ControlUse {
    pub fn read(path: &Path) -> Result<Self> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let bytes = std::fs::read(path).map_err(|e| at(&e))?;
        let report: Value = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
        let record = &report["record"];
        let run_id = record["run_id"]
            .as_str()
            .ok_or_else(|| at(&"it is not the report of a control"))?;
        let usage = &record["usage"];
        let field = |name: &str| usage["tree"][name].as_u64();
        let (input, output) = (field("input_total"), field("output"));
        let at_least = input.unwrap_or(0).saturating_add(output.unwrap_or(0));
        // Codex leaves out a response that it lost.
        let whole = usage["basis"] == "final"
            && usage["retries_seen"].as_u64().unwrap_or(0) == 0
            && input.is_some()
            && output.is_some();
        Ok(Self {
            id: format!("control-{}", digest::sha256(&bytes)),
            run_id: run_id.into(),
            tokens: whole.then_some(at_least),
            at_least,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub manifest: Option<PathBuf>,
    pub git_dir: Option<PathBuf>,
}

impl Study {
    pub fn read(path: &Path) -> Result<Self> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let bytes = std::fs::read(path).map_err(|e| at(&e))?;
        let mut study: Self = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
        let base = path.parent().unwrap_or(Path::new("."));
        let resolve = |p: &mut PathBuf| *p = base.join(&p);
        resolve(&mut study.corpus);
        resolve(&mut study.claude);
        resolve(&mut study.codex);
        study.tools.values_mut().for_each(resolve);
        study.controls.values_mut().for_each(resolve);
        for repository in study.repositories.values_mut() {
            repository.manifest.iter_mut().for_each(resolve);
            repository.git_dir.iter_mut().for_each(resolve);
        }
        // Grading takes a whole commit, and only the records can be checked
        // against it.
        let commit = &study.protocol_commit;
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if ![40, 64].contains(&commit.len()) || !commit.bytes().all(hex) {
            return Err(at(
                &"protocol_commit is not a whole commit in lowercase hex",
            ));
        }
        Ok(study)
    }

    fn real(&self) -> bool {
        self.login == LoginKind::Subscription
    }

    fn binary(&self, cli: Cli) -> &Path {
        match cli {
            Cli::Claude => &self.claude,
            Cli::Codex => &self.codex,
        }
    }

    fn manifest(&self, id: &str) -> PathBuf {
        let given = self.repositories.get(id).and_then(|r| r.manifest.clone());
        given.unwrap_or_else(|| self.corpus.join("repos").join(id).join("manifest.json"))
    }

    fn git_dir(&self, id: &str) -> Option<PathBuf> {
        self.repositories.get(id)?.git_dir.clone()
    }
}

/// How a stage's run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Every run of the stage is counted or missing.
    Complete { answers: PathBuf },
    /// Nothing more starts until this is dealt with.
    Stopped { why: String },
}

/// What the operator may see while a stage is under way (protocol section 7):
/// run status and limits, never an answer or a run's usage.
#[derive(Debug, Serialize)]
pub struct Status {
    pub stage: Stage,
    pub planned: usize,
    pub counted: usize,
    /// Runs that failed every attempt the protocol allows.
    pub missing: Vec<String>,
    pub runs_started: u64,
    pub runs_allowed: u64,
    /// The runs started more than once account for these.
    pub extra_starts_used: u64,
    pub extra_starts_allowed: u64,
    pub tokens_used: u64,
    /// The part of `tokens_used` added for lost responses.
    pub tokens_estimated: u64,
    pub tokens_allowed: u64,
    /// Sessions whose use has to be recorded with `resolve`.
    pub unknown: Vec<String>,
    /// Codex does not say what a request cost in credits, so never zero.
    pub codex_credit_use: &'static str,
    pub stopped: Option<String>,
}

/// What a finished session left behind.
struct Done {
    class: String,
    tokens: Option<u64>,
    at_least: u64,
    estimate: u64,
    limits: Limits,
    problems: Vec<String>,
}

/// The added tool, placed for a session.
struct Prepared {
    mounts: Vec<(PathBuf, String)>,
    server: (String, McpServer),
}

pub struct Runner {
    study: Study,
    dir: PathBuf,
    questions: BTreeMap<String, Question>,
    ledger: Ledger,
    /// CLIs whose version and isolation control have been checked.
    checked: BTreeSet<&'static str>,
}

fn now_s() -> u64 {
    secrets::now_ms() / 1000
}

/// Whether a run of this class is counted, and so not repeated.
fn counted_class(class: &str) -> bool {
    matches!(class, "completed" | "failed" | "timed_out")
}

impl Runner {
    pub fn open(study: &Path, dir: &Path) -> Result<Self> {
        let study = Study::read(study)?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if git::inside_repository(&dir)? {
            return Err(format!("{} is inside a git repository", dir.display()));
        }
        let ledger = Ledger::open(&dir, study.real())?;
        let questions = schedule::questions(&study.corpus)?
            .into_iter()
            .map(|q| (q.id.clone(), q))
            .collect();
        let mut runner = Self {
            study,
            dir,
            questions,
            ledger,
            checked: BTreeSet::new(),
        };
        runner.recover()?;
        Ok(runner)
    }

    pub fn plan(&self, stage: Stage) -> Result<Vec<Planned>> {
        let questions: Vec<_> = self.questions.values().cloned().collect();
        schedule::plan(stage, &questions, self.study.seed)
    }

    /// Makes the stage's remaining blocks, in order. A block that was begun
    /// and not finished is abandoned, and all of it is made again.
    pub fn run(&mut self, stage: Stage, mut progress: impl FnMut(&str)) -> Result<Outcome> {
        let plan = self.plan(stage)?;
        self.require(stage, &plan)?;
        self.fix_plan(stage, &plan)?;
        let mut n = 0;
        for block in plan.chunk_by(|a, b| a.block == b.block) {
            if block.iter().all(|p| self.settled(&p.run)) {
                n += block.len();
                continue;
            }
            if let Err(why) = self.may_open(block)? {
                return Ok(Outcome::Stopped { why });
            }
            let runs = block.iter().map(|p| p.run.clone()).collect();
            self.ledger.append(Entry::Block { runs })?;
            for planned in block {
                n += 1;
                while !self.settled(&planned.run) {
                    if let Err(why) = self.ledger.may_start(planned.kind, now_s()) {
                        return Ok(Outcome::Stopped { why });
                    }
                    if let Err(why) = self.room(&[&planned.run])? {
                        return Ok(Outcome::Stopped { why });
                    }
                    match self.attempt(planned)? {
                        Ok((id, class)) => progress(&format!("{n}/{} {id}: {class}", plan.len())),
                        Err(why) => return Ok(Outcome::Stopped { why }),
                    }
                }
            }
        }
        let answers = self.write_answers(stage, &plan)?;
        // A pause raised by the last session still has to be heard.
        if let Err(why) = self.ledger.held(now_s()) {
            return Ok(Outcome::Stopped { why });
        }
        Ok(Outcome::Complete { answers })
    }

    /// Whether the approved starts cover `runs`. Running out of extra starts
    /// is recorded, and stops everything.
    fn room(&mut self, runs: &[&str]) -> Result<std::result::Result<(), String>> {
        match self.ledger.room(runs) {
            Ok(()) => Ok(Ok(())),
            Err(Short::Planned(why)) => Ok(Err(why)),
            Err(Short::Extra(why)) => {
                self.ledger.append(Entry::Exhausted { why: why.clone() })?;
                Ok(Err(why))
            }
        }
    }

    /// Whether a block may be begun: all of it has to fit in the approved
    /// starts, and both vendors' rules have to allow it. The inner error stops the
    /// stage.
    fn may_open(&mut self, block: &[Planned]) -> Result<std::result::Result<(), String>> {
        let due: Vec<_> = block
            .iter()
            .filter(|p| self.voids(&p.run) < MAX_ATTEMPTS)
            .collect();
        let Some(first) = due.first() else {
            return Ok(Ok(()));
        };
        if let Err(why) = self.ledger.may_start(first.kind, now_s()) {
            return Ok(Err(why));
        }
        let runs: Vec<_> = due.iter().map(|p| p.run.as_str()).collect();
        if let Err(why) = self.room(&runs)? {
            return Ok(Err(why));
        }
        // A block that goes on to Codex needs a reading before its first run.
        if schedule::parent_arm(&first.arm)?.cli == Cli::Claude {
            for planned in due {
                if schedule::parent_arm(&planned.arm)?.cli == Cli::Codex {
                    let id = format!("{}.a{}", planned.run, self.attempts(&planned.run) + 1);
                    return self.codex_reading(&id, false);
                }
            }
        }
        Ok(Ok(()))
    }

    pub fn status(&self, stage: Stage) -> Result<Status> {
        let plan = self.plan(stage)?;
        let done = |p: &Planned| self.counted(&p.run).is_some();
        let next = plan.iter().find(|p| !self.settled(&p.run));
        Ok(Status {
            stage,
            planned: plan.len(),
            counted: plan.iter().filter(|p| done(p)).count(),
            missing: plan
                .iter()
                .filter(|p| !done(p) && self.settled(&p.run))
                .map(|p| p.run.clone())
                .collect(),
            runs_started: self.ledger.runs_started(),
            runs_allowed: MAX_RUNS,
            extra_starts_used: self.ledger.starts().1,
            extra_starts_allowed: EXTRA_STARTS,
            tokens_used: self.ledger.tokens(),
            tokens_estimated: self.ledger.estimated(),
            tokens_allowed: MAX_TOKENS,
            unknown: self
                .ledger
                .unknown()
                .keys()
                .map(ToString::to_string)
                .collect(),
            codex_credit_use: "not reported",
            stopped: next.and_then(|p| {
                let room = || match self.ledger.room(&[&p.run]) {
                    Ok(()) => None,
                    Err(Short::Planned(why) | Short::Extra(why)) => Some(why),
                };
                self.ledger.may_start(p.kind, now_s()).err().or_else(room)
            }),
        })
    }

    /// What has to be true before a real session, and what the stage needs.
    fn require(&mut self, stage: Stage, plan: &[Planned]) -> Result<()> {
        self.require_digests(Some(stage))?;
        self.require_charges()?;
        let mut clis = BTreeMap::new();
        for planned in plan {
            let arm = schedule::parent_arm(&planned.arm)?;
            clis.insert(arm.cli.name(), arm);
        }
        for arm in clis.values() {
            self.require_cli(arm)?;
        }
        if stage == Stage::Screen {
            return Ok(());
        }
        for planned in plan {
            let question = self.question(&planned.question)?;
            let path = self.study.manifest(&question.corpus);
            let manifest = corpus::read_manifest(&path)?;
            if matches!(manifest.source, Source::Git { .. })
                && self.study.git_dir(&question.corpus).is_none()
            {
                return Err(format!(
                    "repositories.{} needs a git_dir with its pinned commit",
                    question.corpus
                ));
            }
            if let Some(tool) = &schedule::parent_arm(&planned.arm)?.tool {
                self.package(tool)?;
            }
        }
        Ok(())
    }

    /// A digest the study names has to be the one on disk, and real sessions
    /// have to name it (protocol section 9.2, EXP-EVAL-001).
    fn require_digests(&self, stage: Option<Stage>) -> Result<()> {
        match &self.study.corpus_sha256 {
            Some(given) => {
                let frozen = freeze::frozen(&self.study.corpus)?;
                if *given == frozen.lock_sha256 {
                    return Err("corpus_sha256 is the lock file's value, which leaves out \
                                the instructions: `study freeze` prints the one to use"
                        .into());
                }
                if *given != frozen.corpus_sha256 {
                    return Err("corpus_sha256 is not the digest of this corpus and these \
                                instructions: see `study freeze`"
                        .into());
                }
            }
            None if self.study.real() => {
                return Err("real sessions need corpus_sha256, from `study freeze`".into());
            }
            None => {}
        }
        if stage != Some(Stage::Pilot) {
            return Ok(());
        }
        match &self.study.selection_sha256 {
            Some(given) => {
                let path = self.dir.join("selection.json");
                let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
                let bytes = std::fs::read(&path).map_err(|e| at(&e))?;
                let report: select::Report = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
                let selection = &report.selection;
                // The digest is worked out again from what the file holds.
                let questions: usize = select::WANTED.iter().map(|(_, n)| n).sum();
                if selection.sha256() != *given
                    || report.selection_sha256 != *given
                    || self.study.corpus_sha256.as_ref() != Some(&selection.corpus_sha256)
                    || selection.selected.len() != questions
                {
                    return Err(at(&"it is not the selection the study names"));
                }
            }
            None if self.study.real() => {
                return Err("the pilot needs selection_sha256, made by `study select`".into());
            }
            None => {}
        }
        Ok(())
    }

    /// A ledger starts at zero, so real sessions wait until the use before
    /// them is in it: each earlier session the study lists, and each control
    /// it names (protocol section 10, EXP-COST-001).
    fn require_charges(&self) -> Result<()> {
        if !self.study.real() {
            return Ok(());
        }
        let charges = self.ledger.entries().iter().filter_map(|e| match e {
            Entry::External { id, tokens, .. } => Some((id.as_str(), *tokens)),
            _ => None,
        });
        let charged: BTreeMap<&str, u64> = charges.collect();
        let covers = |id: &str, name: &str, used: u64| match charged.get(id) {
            None => Err(format!("{name} is not charged to the ledger")),
            Some(given) if *given < used => Err(format!(
                "{name} is charged with {given} tokens and used {used}"
            )),
            Some(_) => Ok(()),
        };
        let earlier = self.study.earlier.as_ref().filter(|e| !e.is_empty());
        let earlier = earlier.ok_or(
            "real sessions need `earlier`: each session before this study and its tokens, \
             from the protocol",
        )?;
        for (id, used) in earlier {
            covers(id, &format!("the earlier session {id}"), *used)?;
        }
        for path in self.study.controls.values() {
            let control = ControlUse::read(path)?;
            let name = format!("the control in {}", path.display());
            covers(&control.id, &name, control.at_least.max(1))?;
        }
        Ok(())
    }

    /// A real session needs the pinned version and a passed negative control
    /// made with the same binary (protocol sections 3.3, 5 and 10).
    fn require_cli(&mut self, arm: &Arm) -> Result<()> {
        let name = arm.cli.name();
        if !self.study.real() || self.checked.contains(name) {
            return Ok(());
        }
        let binary = self.study.binary(arm.cli);
        let version = version_of(binary)?;
        if !version.split_whitespace().any(|w| w == arm.cli_version) {
            return Err(format!(
                "{name} reports {version:?} and the protocol pins {}",
                arm.cli_version
            ));
        }
        let path = self.study.controls.get(name).ok_or_else(|| {
            format!("controls.{name} is needed: the report of a passed negative control")
        })?;
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let bytes = std::fs::read(path).map_err(|e| at(&e))?;
        let report: Value = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
        if report["failures"].as_array().is_none_or(|f| !f.is_empty())
            || report["record"]["class"] != "completed"
        {
            return Err(at(&"the negative control did not pass"));
        }
        if report["record"]["cli_sha256"] != digest::sha256_file(binary)?.as_str() {
            return Err(at(&"the negative control was made with another binary"));
        }
        self.checked.insert(name);
        Ok(())
    }

    /// Records what the stage's schedule is made from, and refuses to go on
    /// under anything else.
    fn fix_plan(&mut self, stage: Stage, plan: &[Planned]) -> Result<()> {
        let mut arms = BTreeMap::new();
        let mut binaries = BTreeMap::new();
        let mut tools = BTreeMap::new();
        let mut sources = BTreeMap::new();
        let mut prompts = BTreeMap::new();
        for planned in plan {
            let arm = schedule::parent_arm(&planned.arm)?;
            let binary = self.study.binary(arm.cli);
            binaries.insert(arm.cli.name(), digest::sha256_file(binary)?);
            let question = self.question(&planned.question)?;
            prompts.insert(
                question.id.clone(),
                digest::sha256(question.prompt.as_bytes()),
            );
            if stage == Stage::Pilot {
                let manifest = corpus::read_manifest(&self.study.manifest(&question.corpus))?;
                sources.insert(question.corpus.clone(), manifest.tree_sha256);
                if let Some(tool) = &arm.tool {
                    let program = self.package(tool)?.join(&tool.program);
                    tools.insert(tool.package.clone(), digest::sha256_file(&program)?);
                }
            }
            arms.insert(planned.arm.clone(), arm);
        }
        let made_from = json!({
            "seed": self.study.seed,
            "protocol_commit": self.study.protocol_commit,
            "corpus_sha256": self.study.corpus_sha256,
            "selection_sha256": (stage == Stage::Pilot).then_some(&self.study.selection_sha256),
            "runs": plan.iter().map(|p| &p.run).collect::<Vec<_>>(),
            "arms": arms,
            "binaries": binaries,
            "tools": tools,
            "sources": sources,
            "prompts": prompts,
            "templates": [QUESTION_PROMPT, SCREEN_PROMPT],
        });
        let digest = digest::sha256(made_from.to_string().as_bytes());
        let recorded = self.ledger.entries().iter().find_map(|e| match e {
            Entry::Plan {
                stage: of, digest, ..
            } if of == stage.name() => Some(digest.clone()),
            _ => None,
        });
        match recorded {
            Some(was) if was == digest => Ok(()),
            Some(_) => Err(format!(
                "the {} was started with another seed, protocol, corpus, arm, binary or \
                 prompt. Runs made under different conditions are not combined",
                stage.name()
            )),
            None => {
                let file = self.dir.join(format!("{}-plan.json", stage.name()));
                let text = serde_json::to_vec_pretty(&made_from).map_err(|e| e.to_string())?;
                std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
                self.ledger.append(Entry::Plan {
                    stage: stage.name().into(),
                    digest,
                    seed: self.study.seed,
                })
            }
        }
    }

    fn question(&self, id: &str) -> Result<&Question> {
        self.questions
            .get(id)
            .ok_or_else(|| format!("no question {id}"))
    }

    fn package(&self, tool: &Tool) -> Result<PathBuf> {
        let dir = self
            .study
            .tools
            .get(&tool.package)
            .ok_or_else(|| format!("tools.{} is needed", tool.package))?;
        dir.canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))
    }

    /// The attempts made at a planned run, including ones that never started
    /// because the tool was unhealthy.
    fn attempts(&self, run: &str) -> u32 {
        let of_run = self.ledger.entries().iter().filter(|e| {
            matches!(e, Entry::Start { run: r, .. } | Entry::Unhealthy { run: r, .. } if r == run)
        });
        of_run.count() as u32
    }

    /// The attempts at `run` that gave nothing that counts, ever. Only these
    /// use up its repeats: an abandoned block is not the run's doing.
    fn voids(&self, run: &str) -> u32 {
        let mut ours = BTreeSet::new();
        let void = self.ledger.entries().iter().filter(|e| match e {
            Entry::Start { id, run: r, .. } if r == run => {
                ours.insert(id.as_str());
                false
            }
            Entry::Unhealthy { run: r, .. } => r == run,
            Entry::End { id, class, .. } => !counted_class(class) && ours.contains(id.as_str()),
            _ => false,
        });
        void.count() as u32
    }

    /// The attempt at `run` that counts, if one does: one made since its block
    /// was last begun.
    fn counted(&self, run: &str) -> Option<&str> {
        let (mut ours, mut found) = (BTreeSet::new(), None);
        for entry in self.ledger.entries() {
            match entry {
                Entry::Block { runs } if runs.iter().any(|r| r == run) => {
                    (ours, found) = (BTreeSet::new(), None);
                }
                Entry::Start { id, run: r, .. } if r == run => {
                    ours.insert(id.as_str());
                }
                Entry::End { id, class, .. }
                    if counted_class(class) && ours.contains(id.as_str()) =>
                {
                    found = Some(id.as_str());
                }
                _ => {}
            }
        }
        found
    }

    /// Whether nothing more is to be made of `run`: it counts, or it is
    /// missing.
    fn settled(&self, run: &str) -> bool {
        self.counted(run).is_some() || self.voids(run) >= MAX_ATTEMPTS
    }

    /// One attempt at a planned run. The inner error stops the stage.
    fn attempt(
        &mut self,
        planned: &Planned,
    ) -> Result<std::result::Result<(String, String), String>> {
        let arm = schedule::parent_arm(&planned.arm)?;
        let question = self.question(&planned.question)?.clone();
        let id = format!("{}.a{}", planned.run, self.attempts(&planned.run) + 1);
        let (config, health) = if planned.kind == Kind::Screen {
            let manifest = corpus::read_manifest(&self.study.manifest(&question.corpus))?;
            let repository = match &manifest.source {
                Source::Git { url, .. } => {
                    url.trim_start_matches("https://github.com/").to_string()
                }
                Source::Embedded { .. } => manifest.id.clone(),
            };
            let prompt = SCREEN_PROMPT
                .trim_end()
                .replace("{repository}", &repository)
                .replace("{question}", &question.prompt);
            let mut config = self.closed_book(&id, arm.cli, &arm.model, &arm.effort, prompt);
            config.canary = Some(question.canary.clone());
            // There is no selection until the screen is over.
            config.selection_sha256 = None;
            (config, None)
        } else {
            let prepared = match &arm.tool {
                None => None,
                Some(tool) => match self.healthy(tool, &question.corpus) {
                    Ok(ready) => Some(ready),
                    Err(why) => {
                        let why = format!("the {} tool failed its check: {why}", arm.id);
                        // This line is itself the stop.
                        self.ledger.append(Entry::Unhealthy {
                            id,
                            run: planned.run.clone(),
                            why: why.clone(),
                        })?;
                        return Ok(Err(why));
                    }
                },
            };
            let (prepared, health) = prepared.unzip();
            (self.question_config(&id, &arm, &question, prepared), health)
        };
        if arm.cli == Cli::Codex
            && let Err(why) = self.codex_reading(&id, false)?
        {
            return Ok(Err(why));
        }
        self.ledger.append(Entry::Start {
            id: id.clone(),
            run: planned.run.clone(),
            kind: planned.kind,
            cli: arm.cli,
            at_ms: secrets::now_ms(),
        })?;
        let done = self.execute(&config);
        if let Some(health) = health {
            // The guidance the tool gave, kept with the run it guided.
            let file = self.runs().join(&id).join("guidance.json");
            let text = serde_json::to_vec_pretty(&health).map_err(|e| e.to_string())?;
            std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        let class = done.class.clone();
        self.end(&id, arm.cli, done)?;
        if arm.cli == Cli::Codex {
            // A doubt about this one pauses the stage, and is heard next.
            let _ = self.codex_reading(&id, true)?;
        }
        Ok(Ok((id, class)))
    }

    fn runs(&self) -> PathBuf {
        self.dir.join("runs")
    }

    fn label(&self) -> Label {
        // The screen and the pilot are excluded from results.
        if self.study.real() {
            Label::Pilot
        } else {
            Label::Smoke
        }
    }

    /// A session with no tools and no files.
    fn closed_book(&self, id: &str, cli: Cli, model: &str, effort: &str, prompt: String) -> Config {
        Config {
            grading: false,
            label: self.label(),
            protocol_commit: Some(self.study.protocol_commit.clone()),
            run_id: id.into(),
            cli,
            binary: self.study.binary(cli).into(),
            model: model.into(),
            effort: effort.into(),
            prompt,
            tools: Vec::new(),
            codex_sandbox: (cli == Cli::Codex).then(|| "read-only".into()),
            subagents: false,
            writable: false,
            timeout_secs: CLOSED_BOOK_SECS,
            manifest: None,
            git_dir: None,
            mcp_servers: BTreeMap::new(),
            mounts: Vec::new(),
            canary: None,
            other_tools: arms::Arm::all_tools(),
            corpus_sha256: self.study.corpus_sha256.clone(),
            selection_sha256: self.study.selection_sha256.clone(),
            login: self.study.login,
        }
    }

    fn question_config(
        &self,
        id: &str,
        arm: &Arm,
        question: &Question,
        tool: Option<Prepared>,
    ) -> Config {
        let prompt = QUESTION_PROMPT
            .trim_end()
            .replace("{question}", &question.prompt);
        let mut config = self.closed_book(id, arm.cli, &arm.model, &arm.effort, prompt);
        config.tools = arm.tools.clone();
        config.codex_sandbox = arm.codex_sandbox.clone();
        config.subagents = arm.subagents;
        config.timeout_secs = arm.timeout_secs;
        config.manifest = Some(self.study.manifest(&question.corpus));
        config.git_dir = self.study.git_dir(&question.corpus);
        config.canary = Some(question.canary.clone());
        config.other_tools = arm.other_tools();
        if let Some(tool) = tool {
            config.mcp_servers.insert(tool.server.0, tool.server.1);
            config.mounts = tool
                .mounts
                .into_iter()
                .map(|(host, guest)| MountConfig { host, guest })
                .collect();
        }
        config
    }

    /// Places the arm's tool and shows that it answers about the repository.
    fn healthy(&mut self, tool: &Tool, corpus_id: &str) -> Result<(Prepared, Health)> {
        let package = self.package(tool)?;
        let guest = format!("/opt/tools/{}", tool.package);
        let mut mounts = vec![(package.clone(), guest.clone())];
        let (command, args) = if tool.wrapper {
            let dir = self.dir.join("wrapper").join(&tool.package);
            write_wrapper(&dir)?;
            let at = format!("{guest}-wrapper");
            mounts.push((dir, at.clone()));
            (format!("{at}/serve.sh"), Vec::new())
        } else {
            (format!("{guest}/{}", tool.program), tool.args.clone())
        };
        let manifest_path = self.study.manifest(corpus_id);
        let manifest = corpus::read_manifest(&manifest_path)?;
        let export = |into: &Path| -> Result<()> {
            std::fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
            let from = manifest_path
                .parent()
                .ok_or("the manifest has no directory")?;
            let git_dir = self.study.git_dir(corpus_id);
            corpus::export(&manifest, from, git_dir.as_deref(), into)?;
            git::commit_all(into)
        };
        if let Some(index) = &tool.index {
            let at = self.dir.join("index").join(&tool.package).join(corpus_id);
            let built = at.join("built.json");
            if !built.exists() {
                let io = |e: std::io::Error| format!("{}: {e}", at.display());
                if at.exists() {
                    std::fs::remove_dir_all(&at).map_err(io)?;
                }
                let workspace = at.join("workspace");
                export(&workspace)?;
                let mut argv = vec![format!("{guest}/{}", tool.program)];
                argv.extend(index.args.iter().cloned());
                let started = std::time::Instant::now();
                let tools = vec![mount(&package, &guest)];
                health::build(&workspace, tools, &INDEX_ENV, &argv, INDEX_SECS)?;
                // The protocol's cold build time.
                let wall_ms = started.elapsed().as_millis() as u64;
                std::fs::rename(workspace.join(&index.dir), at.join("index")).map_err(io)?;
                std::fs::remove_dir_all(&workspace).map_err(io)?;
                std::fs::write(&built, json!({ "wall_ms": wall_ms }).to_string()).map_err(io)?;
            }
            mounts.push((at.join("index"), format!("{guest}-index")));
        }
        let workspace = host::TempDir::new()?;
        export(workspace.path())?;
        let candidates = health::candidates(&manifest, workspace.path());
        let mut argv = vec![command.clone()];
        argv.extend(args.iter().cloned());
        let health = health::check(
            workspace.path(),
            mounts.iter().map(|(h, g)| mount(h, g)).collect(),
            &argv,
            &tool.probe,
            tool.version.as_deref(),
            &candidates,
        )?;
        let server = (tool.server.clone(), McpServer { command, args });
        Ok((Prepared { mounts, server }, health))
    }

    fn execute(&self, config: &Config) -> Done {
        let dir = self.runs().join(&config.run_id);
        match session::run(config, &self.runs()) {
            Ok(record) => {
                let value = serde_json::to_value(&record).unwrap_or_default();
                done_from(config.cli, &dir, &value)
            }
            Err(why) => Done {
                class: "invalid".into(),
                // Only a session that wrote output can have used anything.
                tokens: (!dir.join("stdout.jsonl").exists()).then_some(0),
                at_least: 0,
                estimate: 0,
                limits: Limits::default(),
                problems: vec![why],
            },
        }
    }

    /// Reads Codex's limits and records them. Before a request, the inner
    /// error refuses it. After one, a doubt stops the study.
    fn codex_reading(&mut self, id: &str, after: bool) -> Result<std::result::Result<(), String>> {
        let read = account::rate_limits(&self.study.codex, self.study.login);
        let (limits, mut refusal) = match read {
            Ok((reply, _)) => limits::account(&reply, now_s()),
            Err(why) => (
                Limits::default(),
                Some(format!("Codex's limits could not be read: {why}")),
            ),
        };
        if !limits.denied && !limits.clears && self.denied() {
            refusal.get_or_insert_with(|| {
                "Codex denied use earlier and has not said that it is allowed again".into()
            });
        }
        let balance = limits.credits;
        let credit = self.compare_balance(balance);
        let moved = after.then(|| self.moved(id, &limits)).flatten();
        let stop = credit.and_then(balance_stop);
        let why = if let Some(stop) = stop {
            Some(stop.into())
        } else if after {
            self.doubt(id, &limits, refusal.as_deref())
        } else {
            None
        };
        self.ledger.append(Entry::Reading {
            id: id.into(),
            after,
            credit: credit.map(String::from),
            moved,
            limits,
            halt: why.map(needs_person),
        })?;
        // The new balance is kept only once the stop it may call for is saved.
        self.keep_balance(balance)?;
        if let Some(stop) = stop {
            return Ok(Err(stop.into()));
        }
        Ok(refusal.filter(|_| !after).map_or(Ok(()), Err))
    }

    /// What the reading after the session `id` calls for.
    fn doubt(&self, id: &str, limits: &Limits, refusal: Option<&str>) -> Option<String> {
        let why = refusal.unwrap_or_default();
        match limits.highest {
            _ if limits.denied => Some(format!("Codex denies use after {id}: {why}")),
            None => Some(format!("no reading of Codex's limits after {id}: {why}")),
            Some(used) if used > CODEX_ALARM => Some(alarm(id)),
            // This reading is one of the requests counted.
            Some(_) if self.still(&limits.windows) + 1 >= STILL_LIMIT => Some(format!(
                "the Codex windows have not moved over {STILL_LIMIT} requests: the reading \
                 may be stale. Nobody resumes without explore-lead's word on ZEXP-17"
            )),
            Some(_) => None,
        }
    }

    /// Whether Codex has denied use and not since said it is allowed.
    fn denied(&self) -> bool {
        self.ledger
            .entries()
            .iter()
            .fold(false, |denied, e| match e {
                Entry::Reading { limits, .. } | Entry::End { limits, .. } => {
                    limits.denied || (denied && !limits.clears)
                }
                _ => denied,
            })
    }

    /// Where the last balance seen is kept: apart from every record.
    fn balance_file(&self) -> PathBuf {
        self.dir.join("codex-balance.private")
    }

    /// How `now` stands against the last balance seen: "unchanged", "fell",
    /// or "lost" when one was seen and cannot be read back. None when there is
    /// nothing to compare.
    fn compare_balance(&self, now: Option<f64>) -> Option<&'static str> {
        let now = now?;
        let kept = match std::fs::read_to_string(self.balance_file()) {
            Ok(text) => text.trim().parse::<f64>().ok().filter(|b| b.is_finite()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let seen = self.ledger.entries().iter().any(|e| {
                    matches!(e, Entry::Reading { limits, .. } | Entry::End { limits, .. }
                        if limits.balance_reported)
                });
                if !seen {
                    return None;
                }
                None
            }
            Err(_) => None,
        };
        Some(match kept {
            None => LOST,
            Some(before) if now < before => FELL,
            Some(_) => "unchanged",
        })
    }

    /// Replaces the kept balance in one step, so that the old one stays whole
    /// until the new one is.
    fn keep_balance(&self, now: Option<f64>) -> Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let Some(now) = now else {
            return Ok(());
        };
        let path = self.balance_file();
        let next = path.with_extension("new");
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&next)
            .map_err(at)?;
        std::io::Write::write_all(&mut file, now.to_string().as_bytes()).map_err(at)?;
        file.sync_all().map_err(at)?;
        std::fs::rename(&next, &path).map_err(at)
    }

    /// How far any window moved since the reading before the session `id`.
    fn moved(&self, id: &str, now: &Limits) -> Option<f64> {
        let before = self.ledger.entries().iter().rev().find_map(|e| match e {
            Entry::Reading {
                id: of,
                after: false,
                limits,
                ..
            } if of == id => Some(&limits.windows),
            _ => None,
        })?;
        now.windows
            .iter()
            .filter_map(|(name, used)| Some((used - before.get(name)?).abs()))
            .reduce(f64::max)
    }

    /// Requests in a row, since a person last looked, whose readings all say
    /// the same as `windows`.
    fn still(&self, windows: &BTreeMap<String, f64>) -> usize {
        let since = self.ledger.entries().iter().rev();
        since
            .take_while(|e| match e {
                Entry::Resume { .. } => false,
                Entry::Reading { limits, .. } => limits.windows == *windows,
                _ => true,
            })
            .filter(|e| matches!(e, Entry::Reading { after: true, .. }))
            .count()
    }

    /// Records the end of a session, with the stop it calls for.
    fn end(&mut self, id: &str, cli: Cli, done: Done) -> Result<()> {
        let last_was_void = self.ledger.entries().iter().rev().find_map(|e| match e {
            Entry::End { class, .. } => Some(!counted_class(class)),
            _ => None,
        });
        let void = !counted_class(&done.class);
        let limits = &done.limits;
        let codex = cli == Cli::Codex;
        let balance = limits.credits.filter(|_| codex);
        let spent = self
            .compare_balance(balance)
            .and_then(balance_stop)
            .map(String::from);
        let halt = if let Some(why) = limits.overage.clone().or(spent) {
            Some(needs_person(why))
        } else if codex && limits.highest.is_some_and(|used| used > CODEX_ALARM) {
            Some(needs_person(alarm(id)))
        } else if let Some(why) = limits.pause.clone() {
            let until_unix_s = limits.resets_at_unix_s;
            Some(Halt { why, until_unix_s })
        } else if done.class == "contaminated" {
            Some(needs_person(format!("{id} failed an isolation check")))
        } else if void && last_was_void == Some(true) {
            Some(needs_person("two attempts in a row were invalid".into()))
        } else {
            None
        };
        self.ledger.append(Entry::End {
            id: id.into(),
            class: done.class,
            tokens: done.tokens,
            at_least: done.at_least,
            estimate: done.estimate,
            limits: done.limits,
            problems: done.problems,
            halt,
        })?;
        self.keep_balance(balance)
    }

    /// Closes sessions that were under way when an earlier runner died.
    fn recover(&mut self) -> Result<()> {
        for open in self.ledger.unfinished() {
            let cli = self.ledger.entries().iter().find_map(|e| match e {
                Entry::Start { id, cli, .. } if *id == open => Some(*cli),
                _ => None,
            });
            let cli = cli.ok_or("a session has no start")?;
            let dir = self.runs().join(&open);
            let record = std::fs::read(dir.join("record.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            let done = match record {
                Some(record) => done_from(cli, &dir, &record),
                None => {
                    let stream =
                        std::fs::read_to_string(dir.join("stdout.jsonl")).unwrap_or_default();
                    let (partial, _) = usage::parse(cli, &stream, &[]);
                    Done {
                        class: "invalid".into(),
                        // The workspace is made before the CLI starts.
                        tokens: (!dir.join("workspace").exists()).then_some(0),
                        at_least: partial.parent_input_at_least.unwrap_or(0),
                        estimate: 0,
                        limits: limits::read(cli, &stream, &[]),
                        problems: vec![DIED.into()],
                    }
                }
            };
            self.end(&open, cli, done)?;
        }
        self.close_unread()
    }

    /// Every Codex session is followed by a reading. One that is missing, as
    /// when the runner died in between, stops the study.
    fn close_unread(&mut self) -> Result<()> {
        let mut unread = Vec::new();
        for entry in self.ledger.entries() {
            match entry {
                Entry::Start {
                    id,
                    cli: Cli::Codex,
                    ..
                } => unread.push(id.clone()),
                Entry::Reading {
                    id, after: true, ..
                } => unread.retain(|u| u != id),
                _ => {}
            }
        }
        for id in unread {
            let why = format!("no reading of Codex's limits after {id}: the runner stopped");
            self.ledger.append(Entry::Reading {
                id,
                after: true,
                credit: None,
                moved: None,
                limits: Limits::default(),
                halt: Some(needs_person(why)),
            })?;
        }
        Ok(())
    }

    /// The answers of the counted runs, for grading. Written when the stage is
    /// complete, so nobody reads them before.
    fn write_answers(&self, stage: Stage, plan: &[Planned]) -> Result<PathBuf> {
        let mut answers = Vec::new();
        for planned in plan {
            let Some(id) = self.counted(&planned.run) else {
                continue;
            };
            // The answer exactly as written, so that its digest matches the
            // record's.
            let answer = std::fs::read_to_string(self.runs().join(id).join("answer.txt")).ok();
            let class = self.ledger.entries().iter().find_map(|e| match e {
                Entry::End { id: of, class, .. } if of == id => Some(class),
                _ => None,
            });
            // The fields `grading::stage::Recorded` reads, and no others.
            answers.push(json!({
                "class": class,
                "run_id": id,
                "question_id": planned.question,
                "arm": planned.arm,
                "model": schedule::parent_arm(&planned.arm)?.model,
                "answer": answer,
                // From this file, so that grading can check the run.
                "record": format!("runs/{id}/record.json"),
            }));
        }
        let path = self.dir.join(format!("{}-answers.json", stage.name()));
        let text = serde_json::to_vec_pretty(&answers).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

impl Sender for Runner {
    fn send(&mut self, request: &Request) -> std::result::Result<Reply, Stop> {
        let good = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        if request.id.is_empty() || !request.id.bytes().all(good) {
            return Err(Stop::Refused(format!(
                "request id {:?} may use only letters, digits, '-', '_' and '.'",
                request.id
            )));
        }
        let asked = json!([request.cli, request.model, request.effort, request.prompt]);
        let asked = digest::sha256(asked.to_string().as_bytes());
        let run = format!("grading-{}", request.id);
        if let Some(id) = self.counted(&run) {
            let path = self.runs().join(id).join("reply.json");
            let stored: StoredReply = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .ok_or_else(|| Stop::Refused(format!("{id} finished and its reply is lost")))?;
            if stored.request_sha256 != asked {
                return Err(Stop::Refused(format!(
                    "request id {} was used for another request",
                    request.id
                )));
            }
            return Ok(Reply {
                answer: stored.answer,
                tokens: stored.tokens,
            });
        }
        // Only the pins of the two parent agents exist.
        let arm = match request.cli {
            Cli::Claude => arms::get("CC-0"),
            Cli::Codex => arms::get("CX-0"),
        };
        let arm = arm.map_err(Stop::Refused)?;
        self.require_digests(None)
            .and_then(|()| self.require_charges())
            .and_then(|()| self.require_cli(&arm))
            .map_err(Stop::Refused)?;
        self.ledger
            .may_start(Kind::Grading, now_s())
            .map_err(Stop::Limit)?;
        let attempt = self.attempts(&run) + 1;
        if attempt > MAX_ATTEMPTS {
            return Err(Stop::Session(format!(
                "request {} failed {MAX_ATTEMPTS} times",
                request.id
            )));
        }
        let id = format!("{run}.a{attempt}");
        if request.cli == Cli::Codex {
            self.codex_reading(&id, false)
                .map_err(Stop::Refused)?
                .map_err(Stop::Limit)?;
        }
        let mut config = self.closed_book(
            &id,
            request.cli,
            &request.model,
            &request.effort,
            request.prompt.clone(),
        );
        // A complete reply is kept though Codex reconnected (protocol 10).
        config.grading = true;
        self.ledger
            .append(Entry::Start {
                id: id.clone(),
                run,
                kind: Kind::Grading,
                cli: request.cli,
                at_ms: secrets::now_ms(),
            })
            .map_err(Stop::Refused)?;
        let done = self.execute(&config);
        let dir = self.runs().join(&id);
        let reply = Reply {
            answer: std::fs::read_to_string(dir.join("answer.txt")).ok(),
            tokens: done.tokens,
        };
        let (class, problems) = (done.class.clone(), done.problems.join("; "));
        if counted_class(&class) {
            let stored = StoredReply {
                request_sha256: asked,
                answer: reply.answer.clone(),
                tokens: reply.tokens,
            };
            let text =
                serde_json::to_vec_pretty(&stored).map_err(|e| Stop::Refused(e.to_string()))?;
            std::fs::write(dir.join("reply.json"), text)
                .map_err(|e| Stop::Refused(format!("reply.json: {e}")))?;
        }
        self.end(&id, request.cli, done).map_err(Stop::Refused)?;
        if request.cli == Cli::Codex {
            let _ = self.codex_reading(&id, true).map_err(Stop::Refused)?;
        }
        if counted_class(&class) {
            Ok(reply)
        } else {
            Err(Stop::Session(format!("{id} was {class}: {problems}")))
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredReply {
    request_sha256: String,
    answer: Option<String>,
    tokens: Option<u64>,
}

pub(crate) const DIED: &str = "the runner stopped during the session";
pub(crate) const FELL: &str = "fell";
const LOST: &str = "lost";
/// Other work uses the account too, so a fall may not be the study's.
const CREDITS_FELL: &str = "the Codex credit balance fell, cause unknown: tell explore-lead";

/// The stop a comparison of balances calls for, if any.
fn balance_stop(credit: &str) -> Option<&'static str> {
    match credit {
        FELL => Some(CREDITS_FELL),
        LOST => Some(
            "the last Codex credit balance seen cannot be read back, so a fall would not \
             show: tell explore-lead",
        ),
        _ => None,
    }
}

fn alarm(id: &str) -> String {
    format!("a Codex limit passed 90% during {id}: tell explore-lead")
}

/// A stop that only a person lifts.
fn needs_person(why: String) -> Halt {
    Halt {
        why,
        until_unix_s: None,
    }
}

fn mount(host: &Path, guest: &str) -> Mount {
    Mount {
        host: host.into(),
        guest: guest.into(),
    }
}

/// Takes what a record says, whether it was just made or read back.
fn done_from(cli: Cli, dir: &Path, record: &Value) -> Done {
    let usage = &record["usage"];
    let total = |field: &str| usage["tree"][field].as_u64();
    let total = total("input_total")
        .zip(total("output"))
        .and_then(|(i, o)| i.checked_add(o));
    let never_started = record["exit"]["kind"] == "not_started" && record["wall_ms"].is_null();
    // An interrupted session's totals leave out the request in flight.
    let tokens = if never_started {
        Some(0)
    } else {
        total.filter(|_| usage["basis"] == "final")
    };
    // A failed or timed-out run has no total. The responses that finished are
    // a floor under what it used.
    let finished: u64 = usage["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| [&r["tokens"]["input_total"], &r["tokens"]["output"]])
        .filter_map(Value::as_u64)
        .sum();
    let at_least = total
        .into_iter()
        .chain(usage["parent_input_at_least"].as_u64())
        .chain([finished])
        .max()
        .unwrap_or(0);
    // Codex reports nothing for a response that was cut off. Each time it
    // says it reconnects, count its largest request's input once more.
    let lost = match cli {
        Cli::Codex => usage["retries_seen"].as_u64().unwrap_or(0),
        Cli::Claude => 0,
    };
    let largest = usage["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["tokens"]["input_total"].as_u64())
        .max();
    let (tokens, estimate) = match (lost, largest) {
        (0, _) => (tokens, 0),
        (lost, Some(largest)) => (tokens, largest.saturating_mul(lost)),
        // Nothing to estimate from: unknown, never zero.
        (_, None) => (None, 0),
    };
    let aside = dir.join("quarantine");
    let from = if aside.is_dir() { &aside } else { dir };
    let limits = session::captured(from)
        .map(|(stream, sessions)| limits::read(cli, &stream, &sessions))
        .unwrap_or_default();
    let mut problems: Vec<String> = record["problems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(String::from))
        .collect();
    if let Some(reason) = record["exit"]["reason"].as_str() {
        problems.push(reason.into());
    }
    Done {
        class: record["class"].as_str().unwrap_or("invalid").into(),
        tokens,
        at_least,
        estimate,
        limits,
        problems,
    }
}

fn version_of(binary: &Path) -> Result<String> {
    let home = host::TempDir::new()?;
    let out = Command::new(binary)
        .arg("--version")
        .env_clear()
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}

fn write_wrapper(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let at = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(at)?;
    let script = dir.join("serve.sh");
    std::fs::write(&script, arms::CODEGRAPH_SERVE).map_err(at)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).map_err(at)
}
