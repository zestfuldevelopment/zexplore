//! The screen, the pilot and their limits, end to end, with a test double in
//! place of both CLIs and both added tools. Every session runs in the real
//! sandbox with no login and no network. Needs Linux and bubblewrap.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use zexplore_eval::digest;
use zexplore_eval::grading::Folder;
use zexplore_eval::grading::cite::Snapshot;
use zexplore_eval::grading::stage::{self, Inputs, Recorded};
use zexplore_eval::host::TempDir;

const CORPORA: [&str; 9] = [
    "cargo-codesign-rs",
    "chibi-yomi",
    "django",
    "glm-acp-agent",
    "s7commplus",
    "tellus",
    "tokio",
    "vercel-error",
    "vue-core",
];

/// Programs, a repository to stand in for the pinned ones, and a study
/// directory.
struct World {
    home: TempDir,
    dir: TempDir,
}

fn real_corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

impl World {
    fn new() -> Self {
        let world = Self {
            home: TempDir::new().unwrap(),
            dir: TempDir::new().unwrap(),
        };
        let fake = Path::new(env!("CARGO_BIN_EXE_zexplore-eval"))
            .with_file_name("examples")
            .join("fake_cli");
        for to in [
            "claude",
            "codex/bin/codex",
            "search-control/zexplore-search-control",
            "codegraph/bin/codegraph",
        ] {
            let to = world.at(to);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(&fake, to).unwrap();
        }
        let source = "pub fn search_parallel(x: u8) -> u8 {\n    x\n}\n";
        world.write("repo/files/a.rs", source);
        let sha = digest::sha256(source.as_bytes());
        let manifest = json!({
            "schema_version": 1, "id": "tiny", "description": "d", "requirements": [],
            "languages": ["rust"], "source": {"type": "embedded", "root": "files"},
            "file_count": 1, "tree_sha256": digest::tree([("a.rs", sha.as_str())]),
            "files": [{"path": "a.rs", "bytes": source.len(), "sha256": sha,
                "line_endings": "lf", "language": "rust", "role": "source"}],
            "excluded": [],
            "filesystem": {"requires_case_sensitive": false, "requires_unicode_preserving": false,
                "requires_symlinks": false, "longest_path_bytes": 4}
        });
        world.write("repo/manifest.json", &manifest.to_string());
        world
    }

    fn at(&self, path: &str) -> PathBuf {
        self.home.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Writes a study over `corpus`, with every repository replaced.
    fn study(&self, corpus: &Path, change: impl FnOnce(&mut Value)) {
        let repositories: BTreeMap<_, _> = CORPORA
            .iter()
            .chain(&["tiny"])
            .map(|id| (*id, json!({"manifest": "repo/manifest.json"})))
            .collect();
        let mut study = json!({
            "protocol_commit": "0000000", "seed": 20261222, "corpus": corpus,
            "login": "none", "claude": "claude", "codex": "codex/bin/codex",
            "tools": {"search-control": "search-control", "codegraph": "codegraph"},
            "repositories": repositories,
        });
        change(&mut study);
        self.write("study.json", &study.to_string());
    }

    /// A study over made-up questions. Each prompt orders the test double
    /// about. Screen questions come first in the pairs given.
    fn small(&self, screen: &[&str], pilot: &[&str]) {
        let question = |set: &str, n: usize, orders: &str| {
            json!({"id": format!("{set}-{n}"), "class": "cross_file", "set": set, "rank": n + 1,
                "prompt": format!("What calls search_parallel? {orders}")})
        };
        let screen = screen.iter().enumerate();
        let pilot = pilot.iter().enumerate();
        let questions: Vec<_> = screen
            .map(|(n, orders)| question("study", n, orders))
            .chain(pilot.map(|(n, orders)| question("pilot", n, orders)))
            .collect();
        let file = json!({"canary": "zxcanary-test", "corpus": "tiny", "questions": questions});
        self.write("corpus/questions/tiny.json", &file.to_string());
        self.study(&self.at("corpus"), |_| {});
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zexplore-eval"));
        command
            .arg("study")
            .args(args)
            .env("HOME", "/home/operator");
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn study_file(&self) -> String {
        self.at("study.json").display().to_string()
    }

    fn dir(&self) -> String {
        self.dir.path().display().to_string()
    }

    /// `study run`, giving what it printed.
    fn run(&self, stage: &str) -> Value {
        let out = self.output(&["run", &self.study_file(), &self.dir(), stage]);
        let printed: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        let stopped = printed["end"]["outcome"] == "stopped";
        assert_eq!(out.status.code(), Some(i32::from(stopped)), "{printed}");
        printed
    }

    fn complete(&self, stage: &str) {
        let printed = self.run(stage);
        assert_eq!(printed["end"]["outcome"], "complete", "{printed}");
    }

    /// Runs the stage, expecting it to stop for a reason that mentions `why`.
    fn stops(&self, stage: &str, why: &str) -> Value {
        let printed = self.run(stage);
        let said = printed["end"]["why"].as_str().unwrap_or_default();
        assert!(said.contains(why), "expected {why:?}: {printed}");
        printed
    }

    fn tell(&self, args: &[&str]) {
        let out = self.output(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn resume(&self) {
        self.tell(&["resume", &self.dir(), "checked"]);
    }

    fn ledger(&self) -> Vec<Value> {
        let text =
            std::fs::read_to_string(self.dir.path().join("ledger.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        let mut entries = self.ledger();
        entries.retain(|e| e["event"] == kind);
        entries
    }

    /// Counted attempts per planned run.
    fn counted(&self) -> BTreeMap<String, usize> {
        let runs: BTreeMap<_, _> = self
            .events("start")
            .iter()
            .map(|e| (e["id"].clone().to_string(), e["run"].clone()))
            .collect();
        let mut counted = BTreeMap::new();
        for end in self.events("end") {
            if ["completed", "failed", "timed_out"].contains(&end["class"].as_str().unwrap()) {
                let run = runs[&end["id"].to_string()].as_str().unwrap().to_string();
                *counted.entry(run).or_default() += 1;
            }
        }
        counted
    }

    fn wait_for_starts(&self, n: usize) {
        for _ in 0..1200 {
            if self.events("start").len() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the runner never reached session {n}");
    }

    fn record(&self, id: &str) -> Value {
        let path = self.dir.path().join("runs").join(id).join("record.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn planned(&self, stage: &str) -> Vec<String> {
        let out = self.output(&["plan", &self.study_file(), stage]);
        let runs: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        runs.iter()
            .map(|r| r["run"].as_str().unwrap().into())
            .collect()
    }
}

#[test]
fn exp_cov_001_a_dry_run_makes_the_whole_screen_and_pilot_in_the_seeded_order() {
    let world = World::new();
    world.study(&real_corpus(), |_| {});
    let frozen = world.output(&["freeze", &world.study_file()]);
    let frozen: Value = serde_json::from_slice(&frozen.stdout).unwrap();
    let frozen = frozen["corpus_sha256"].clone();
    let with_digest = |s: &mut Value| s["corpus_sha256"] = frozen.clone();
    world.study(&real_corpus(), with_digest);
    let planned: Vec<String> = [world.planned("screen"), world.planned("pilot")].concat();
    assert_eq!(planned.len(), 200);
    world.complete("screen");
    world.complete("pilot");

    let starts = world.events("start");
    let made: Vec<_> = starts.iter().map(|e| e["run"].as_str().unwrap()).collect();
    assert_eq!(made, planned, "the order of the plan, each run once");
    let counted = world.counted();
    assert_eq!(counted.len(), 200);
    assert!(counted.values().all(|n| *n == 1));
    assert!(starts.iter().all(|e| e["split_block"] == false));

    // The same seed gives the same order, and another seed does not.
    assert_eq!(world.planned("pilot"), planned[168..]);
    world.study(&real_corpus(), |s| {
        with_digest(s);
        s["seed"] = json!(1);
    });
    assert_ne!(world.planned("pilot"), planned[168..]);
    let refused = world.output(&["run", &world.study_file(), &world.dir(), "pilot"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("another seed"));

    // Nothing is made twice.
    world.study(&real_corpus(), with_digest);
    world.complete("screen");
    assert_eq!(world.events("start").len(), 200);

    for (stage, runs) in [("screen", 168), ("pilot", 32)] {
        let file = world.dir.path().join(format!("{stage}-answers.json"));
        // Grading reads them as they are.
        let answers: Vec<Recorded> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(answers.len(), runs);
        assert!(
            answers
                .iter()
                .all(|a| a.answer.as_deref() == Some("an answer"))
        );
    }
    // No session reached any host, and each had only its own arm's tool.
    for start in &starts {
        let record = world.record(start["id"].as_str().unwrap());
        assert_eq!(record["isolation"]["connections"], json!({}), "{record}");
        let servers: Vec<_> = record["requested"]["mcp_servers"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let id = record["run_id"].as_str().unwrap();
        let expected: &[&str] = match id {
            id if id.contains("-CC-L.") => &["search"],
            id if id.contains("-CC-G.") => &["codegraph"],
            _ => &[],
        };
        assert_eq!(servers, expected, "{id}");
        if id.starts_with("screen-") {
            assert_eq!(record["corpus"], "", "no files");
            assert_eq!(record["requested"]["tools"], json!([]), "no tools");
            assert_eq!(record["corpus_sha256"], frozen);
            assert_eq!(record["selection_sha256"], Value::Null);
        }
    }
    // The tool's own guidance is kept with the run it guided.
    let guided = starts
        .iter()
        .find(|e| e["run"].as_str().unwrap().ends_with("-CC-G"));
    let guidance = world.dir.path().join("runs");
    let guidance = guidance.join(guided.unwrap()["id"].as_str().unwrap());
    let guidance = std::fs::read_to_string(guidance.join("guidance.json")).unwrap();
    assert!(guidance.contains("Use codegraph_explore first."));
}

#[test]
fn exp_cov_001_a_killed_runner_resumes_with_each_run_counted_once() {
    let world = World::new();
    world.small(&[], &["FAKE:sleep=2"]);
    let mut runner = world
        .command(&["run", &world.study_file(), &world.dir(), "pilot"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    world.wait_for_starts(3);
    // Kill it only once the CLI is running and may have used something.
    let cut = world.events("start")[2]["id"].as_str().unwrap().to_string();
    let output = world
        .dir
        .path()
        .join("runs")
        .join(&cut)
        .join("stdout.jsonl");
    for n in 0.. {
        if std::fs::metadata(&output).is_ok_and(|m| m.len() > 0) {
            break;
        }
        assert!(n < 1200, "the third session never wrote anything");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    runner.kill().unwrap();
    runner.wait().unwrap();
    assert_eq!(world.events("end").len(), 2);

    // What the dead session used is unknown, so nothing more starts.
    world.stops("pilot", "is unknown");
    assert_eq!(world.events("end")[2]["class"], "invalid");
    assert_eq!(world.events("start").len(), 3);
    // A Claude stream says what was read so far; a figure below it is refused.
    let at_least = world.events("end")[2]["at_least"].as_u64().unwrap();
    if at_least > 0 {
        let low = world.output(&["resolve", &world.dir(), &cut, "0", "guess"]);
        assert!(!low.status.success(), "below what it is known to have used");
    }
    world.tell(&[
        "resolve",
        &world.dir(),
        &cut,
        "5000",
        "read from the account",
    ]);

    world.complete("pilot");
    let counted = world.counted();
    let planned = world.planned("pilot");
    assert_eq!(counted.len(), planned.len());
    assert!(counted.values().all(|n| *n == 1), "{counted:?}");
    // The one extra start is the second attempt at the run that was cut off,
    // and the block it belongs to is marked.
    let starts = world.events("start");
    assert_eq!(starts.len(), planned.len() + 1);
    assert_eq!(starts[2]["run"], starts[3]["run"]);
    assert!(starts[3]["id"].as_str().unwrap().ends_with(".a2"));
    assert_eq!(starts[3]["split_block"], true);
}

#[test]
fn exp_cost_001_the_two_hundred_first_run_does_not_start() {
    let world = World::new();
    world.small(&["", ""], &[]);
    let mut lines = vec![json!({"event": "open", "real": false})];
    for n in 0..199 {
        lines.push(
            json!({"event": "start", "id": format!("old{n}"), "run": format!("old{n}"),
            "kind": "screen", "cli": "claude", "split_block": false, "at_ms": 0}),
        );
        lines.push(
            json!({"event": "end", "id": format!("old{n}"), "class": "completed",
            "tokens": 1, "at_least": 1, "limits": {"reports": 0}, "problems": []}),
        );
    }
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(world.dir.path().join("ledger.jsonl"), text).unwrap();
    let printed = world.stops("screen", "200 runs have started");
    assert_eq!(printed["status"]["runs_started"], 200);
    assert_eq!(printed["status"]["counted"], 1);
}

#[test]
fn exp_cost_001_the_token_limit_stops_before_it_is_passed() {
    let world = World::new();
    world.small(&[], &["FAKE:tokens=12000000"]);
    // Two sessions of 12 million fit, and a third like them would not.
    let printed = world.stops("pilot", "would pass the approved 25000000");
    assert_eq!(printed["status"]["tokens_used"], 24_000_000);
    let started = world.events("start").len();
    world.stops("pilot", "would pass");
    assert_eq!(world.events("start").len(), started);
    // Use outside the runner counts against the same figure.
    world.tell(&[
        "charge",
        &world.dir(),
        "third-review",
        "900000",
        "agent review",
    ]);
    let twice = world.output(&["charge", &world.dir(), "third-review", "1", "again"]);
    assert!(!twice.status.success());
}

#[test]
fn exp_cost_001_a_stage_that_ends_near_the_token_limit_is_still_complete() {
    let world = World::new();
    // Two of these fit, and nothing more would.
    world.small(&["FAKE:tokens=12480000"], &[]);
    world.complete("screen");
}

#[test]
fn exp_cost_001_a_limit_past_eighty_percent_pauses_until_it_resets() {
    let world = World::new();
    world.small(&["FAKE:used=81", "FAKE:used=81"], &[]);
    world.stops("screen", "limit is at 81%");
    // The fake's window resets far ahead.
    world.stops("screen", "It resets at unix time 4000000000");
    let started = world.events("start").len();
    assert!(started <= 2, "the first Claude report pauses: {started}");
    let pause = &world.events("pause")[0];
    assert_eq!(pause["needs_person"], false);
}

#[test]
fn exp_cost_001_overage_and_spent_credits_stop_at_once() {
    let claude = World::new();
    claude.small(&["FAKE:overage"], &[]);
    claude.stops("screen", "paid extra usage");
    claude.stops("screen", "Say why it is safe");
    assert_eq!(claude.events("pause")[0]["needs_person"], true);

    // Codex says nothing of spending. A falling balance is the only sign.
    let codex = World::new();
    codex.small(&["FAKE:credits=3"], &[]);
    let printed = codex.stops("screen", "credit balance fell");
    // Use is never given as zero, and the figure is in no record.
    assert!(printed.to_string().contains("cause unknown"));
    let ledger = std::fs::read_to_string(codex.dir.path().join("ledger.jsonl")).unwrap();
    assert!(!ledger.contains("credits"), "{ledger}");
    assert_eq!(printed["status"]["codex_credit_use"], "not reported");
}

#[test]
fn exp_cost_001_codex_does_not_start_without_a_reading_of_its_limits() {
    for (reply, why) in [
        (json!({}).to_string(), "no limit window"),
        (
            json!({"ordinaryUsageAllowed": false, "rateLimits": {"primary": {"usedPercent": 20}}})
                .to_string(),
            "not allowed",
        ),
        (window(80, 7).to_string(), "at 80%"),
        ("not a reply".into(), "could not be read"),
    ] {
        let world = World::new();
        world.small(&[""], &[""]);
        world.write("codex/bin/limits.json", &reply);
        world.stops("screen", why);
        world.stops("pilot", why);
        // Neither CLI starts: a block holds a run of each.
        assert_eq!(world.events("start").len(), 0, "{why}");
    }
    // With readings, each run records one before and one after.
    let world = World::new();
    world.small(&[""], &[]);
    world.complete("screen");
    let readings = world.events("reading");
    assert!(readings.iter().any(|r| r["after"] == false));
    assert_eq!(readings.last().unwrap()["after"], true);
    for reading in &readings {
        assert!(reading["limits"]["highest"].as_f64().unwrap() <= 0.5);
    }
    let after = readings.last().unwrap();
    assert_eq!(after["credit"], "unchanged");
    assert!(after["moved"].is_number(), "{after}");
}

fn window(used: u64, balance: u64) -> Value {
    json!({"ordinaryUsageAllowed": true, "rateLimits": {
        "primary": {"usedPercent": used, "resetsAt": 4_000_000_000u64},
        "credits": {"hasCredits": true, "unlimited": false, "balance": balance.to_string()}}})
}

fn denial() -> Value {
    let mut reply = window(20, 7);
    reply["rateLimits"]["spendControlReached"] = json!(true);
    reply
}

/// Sends a grading request to Codex, giving whether it was let through.
fn ask(world: &World, id: &str) -> (bool, String) {
    let request = json!({"id": id, "cli": "codex", "model": "gpt-6.3-astra",
        "effort": "medium", "prompt": "Grade."});
    world.write("request.json", &request.to_string());
    let path = world.at("request.json").display().to_string();
    let out = world.output(&["send", &world.study_file(), &world.dir(), &path]);
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), said)
}

#[test]
fn exp_cost_001_a_codex_denial_outlasts_restarts_until_use_is_allowed() {
    let world = World::new();
    world.small(&[""], &[]);
    let say = |reply: Value| world.write("codex/bin/limits.json", &reply.to_string());
    let mut unknown = window(20, 7);
    unknown["ordinaryUsageAllowed"] = Value::Null;
    // Never denied: the windows decide.
    say(unknown.clone());
    assert!(ask(&world, "a").0);
    say(denial());
    assert!(!ask(&world, "b").0);
    // Each request is a new process. Low figures and silence are not enough.
    say(unknown);
    let (sent, why) = ask(&world, "c");
    assert!(!sent && why.contains("denied use earlier"), "{why}");
    say(window(20, 7));
    assert!(ask(&world, "d").0, "allowed again in so many words");
}

#[test]
fn exp_cost_001_a_codex_window_that_never_moves_is_taken_for_stale() {
    let world = World::new();
    world.small(&[""], &[]);
    world.write("codex/bin/limits.json", &window(20, 7).to_string());
    for n in 0..10 {
        assert!(ask(&world, &format!("r{n}")).0, "request {n}");
    }
    let (sent, why) = ask(&world, "eleventh");
    assert!(!sent && why.contains("not moved over 10 requests"), "{why}");
    // A person looked, and the count starts again.
    world.resume();
    assert!(ask(&world, "twelfth").0);
}

#[test]
fn exp_cov_001_a_stage_takes_only_the_frozen_digests() {
    let world = World::new();
    let lock = real_corpus().join("repos/corpus.lock.json");
    let lock: Value = serde_json::from_slice(&std::fs::read(lock).unwrap()).unwrap();
    for (given, why) in [
        (lock["corpus_sha256"].clone(), "lock file's value"),
        (json!("0".repeat(64)), "is not the digest"),
    ] {
        world.study(&real_corpus(), |s| s["corpus_sha256"] = given);
        let out = world.output(&["run", &world.study_file(), &world.dir(), "screen"]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(why), "{said}");
    }
    // Real sessions have to name it.
    world.study(&real_corpus(), |s| s["login"] = json!("subscription"));
    let other = TempDir::new().unwrap();
    let other = other.path().display().to_string();
    let out = world.output(&["run", &world.study_file(), &other, "screen", "codex"]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("real sessions need corpus_sha256"), "{said}");
    assert!(world.events("start").is_empty());
}

/// The reading after a request is the one that changes: the reply is replaced
/// while the session runs.
#[test]
fn exp_cost_001_the_reading_after_a_codex_request_can_stop_the_stage() {
    for (after, why) in [
        (window(91, 7).to_string(), "passed 90% during"),
        (window(10, 3).to_string(), "credit balance fell"),
        (denial().to_string(), "denies use after"),
        (json!({}).to_string(), "no reading of Codex's limits after"),
        ("not a reply".into(), "no reading of Codex's limits after"),
    ] {
        let world = World::new();
        world.small(&["FAKE:sleep=2"], &[]);
        world.write("codex/bin/limits.json", &window(10, 7).to_string());
        let runner = world
            .command(&["run", &world.study_file(), &world.dir(), "screen", "codex"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        world.wait_for_starts(1);
        world.write("codex/bin/limits.json", &after);
        let out = runner.wait_with_output().unwrap();
        let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
        let said = printed["end"]["why"].as_str().unwrap();
        assert!(said.contains(why), "expected {why:?}: {printed}");
        assert_eq!(world.events("pause")[0]["needs_person"], true);
    }
}

#[test]
fn exp_cov_001_one_clis_screen_runs_can_be_made_alone() {
    let world = World::new();
    world.small(&["", ""], &[""]);
    let only = |stage: &str, cli: &str| {
        world.output(&["run", &world.study_file(), &world.dir(), stage, cli])
    };
    let out = only("screen", "codex");
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        printed["end"]["why"]
            .as_str()
            .unwrap()
            .contains("2 runs of the other CLI")
    );
    assert!(world.events("start").iter().all(|e| e["cli"] == "codex"));
    assert!(!world.dir.path().join("screen-answers.json").exists());
    world.complete("screen");
    assert_eq!(world.counted().len(), 4);
    let pilot = only("pilot", "codex");
    assert!(String::from_utf8_lossy(&pilot.stderr).contains("a run of each arm"));
}

#[test]
fn exp_cost_001_the_limits_can_be_looked_at_without_account_details() {
    let world = World::new();
    world.small(&[""], &[]);
    let mut reply = window(48, 12345);
    reply["accountId"] = json!("acct-secret");
    reply["rateLimits"]["planType"] = json!("pro");
    world.write("codex/bin/limits.json", &reply.to_string());
    let out = world.output(&["limits", &world.study_file()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(!text.contains("12345") && !text.contains("acct-secret") && !text.contains("pro\""));
    let printed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(printed["windows"][0]["used_percent"], 48);
    assert_eq!(printed["credit_balance_reported"], true);
    assert_eq!(world.events("start").len(), 0);
}

#[test]
fn exp_cost_001_later_stages_and_other_arms_are_refused_before_anything_starts() {
    let world = World::new();
    world.small(&[""], &[""]);
    for stage in ["stage2", "baseline", "confirmation"] {
        let out = world.output(&["run", &world.study_file(), &world.dir(), stage]);
        assert_eq!(out.status.code(), Some(2), "{stage}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("new answer"));
    }
    assert!(!world.dir.path().join("ledger.jsonl").exists());
    // A study has no way to name an arm, so none can add CC-S.
    world.study(&world.at("corpus"), |s| s["arms"] = json!(["CC-S"]));
    let out = world.output(&["run", &world.study_file(), &world.dir(), "pilot"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown field"));
}

#[test]
fn exp_cov_001_a_failed_health_check_starts_no_session() {
    for (tool, arm) in [
        ("codegraph/bin/broken", "CC-G"),
        ("search-control/broken", "CC-L"),
    ] {
        let world = World::new();
        world.small(&[], &[""]);
        world.write(tool, "");
        world.stops("pilot", &format!("the {arm} tool failed its check"));
        let unhealthy = world.events("unhealthy");
        assert_eq!(unhealthy.len(), 1);
        let id = unhealthy[0]["id"].as_str().unwrap();
        assert!(!world.dir.path().join("runs").join(id).exists());
        let runs = world.events("start");
        assert!(runs.iter().all(|e| e["run"] != unhealthy[0]["run"]));
        // Repaired, the run is made as its second attempt.
        std::fs::remove_file(world.at(tool)).unwrap();
        world.resume();
        world.complete("pilot");
        let again = world.events("start");
        let again = again.iter().find(|e| e["run"] == unhealthy[0]["run"]);
        assert!(again.unwrap()["id"].as_str().unwrap().ends_with(".a2"));
    }
}

#[test]
fn exp_cov_001_a_run_is_repeated_twice_and_then_missing() {
    let world = World::new();
    world.small(&["FAKE:toolcall"], &[]);
    // A tool call in the closed book contaminates it, whichever CLI. The fake
    // Codex makes none, so only Claude's run is repeated.
    for _ in 0..3 {
        world.stops("screen", "failed an isolation check");
        world.resume();
    }
    world.complete("screen");
    let status = world.output(&["status", &world.study_file(), &world.dir(), "screen"]);
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["missing"].as_array().unwrap().len(), 1, "{status}");
    assert_eq!(status["counted"], 1);
    assert_eq!(status["runs_started"], 4, "repeats count against the limit");
}

#[test]
fn exp_cost_001_grading_requests_use_the_same_count_and_are_sent_once() {
    let world = World::new();
    world.small(&[""], &[]);
    let send = |id: &str, prompt: &str| {
        let request = json!({"id": id, "cli": "codex", "model": "gpt-6.3-astra",
            "effort": "medium", "prompt": prompt});
        world.write("request.json", &request.to_string());
        let path = world.at("request.json").display().to_string();
        let out = world.output(&["send", &world.study_file(), &world.dir(), &path]);
        let printed: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        (out.status.code(), printed)
    };
    let (code, reply) = send("batch-1", "Grade this. FAKE:tokens=4000");
    assert_eq!(
        (code, &reply),
        (Some(0), &json!({"answer": "an answer", "tokens": 4000}))
    );
    assert_eq!(send("batch-1", "Grade this. FAKE:tokens=4000").1, reply);
    assert_eq!(world.events("start").len(), 1, "sent once");
    let (code, other) = send("batch-1", "Grade that.");
    assert_eq!(code, Some(1));
    assert!(
        other["stopped"]
            .as_str()
            .unwrap()
            .contains("another request")
    );
    assert_eq!(send("../x", "Grade.").0, Some(1));

    // Grading tokens count, and grading requests are not runs.
    let status = world.output(&["status", &world.study_file(), &world.dir(), "screen"]);
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["tokens_used"], 4000);
    assert_eq!(status["runs_started"], 0);

    let (code, stopped) = send("batch-2", "Grade. FAKE:tokens=26000000");
    assert_eq!(code, Some(0), "{stopped}");
    let (code, stopped) = send("batch-3", "Grade.");
    assert_eq!(code, Some(1));
    assert!(
        stopped["stopped"]
            .as_str()
            .unwrap()
            .starts_with("stopped (limit)"),
        "{stopped}"
    );
    let ids: BTreeSet<_> = world
        .events("start")
        .iter()
        .map(|e| e["id"].to_string())
        .collect();
    assert_eq!(ids.len(), 2);
}

#[test]
fn exp_cost_001_grading_sends_through_the_study_and_its_tokens_count() {
    let world = World::new();
    world.small(&[""], &[]);
    let questions = (0..20)
        .map(|n| format!("extra-{n}"))
        .chain(["q1".to_string()])
        .map(|id| {
            let question = json!({"id": id, "class": "cross_file", "corpus": "demo",
                "prompt": "What stops?", "expected": {"decidable": true, "answer": "It.",
                "undecidable_reason": null, "required_facts": ["It stops"]}});
            (id, serde_json::from_value(question).unwrap())
        })
        .collect();
    let planted: Vec<_> = (0..20)
        .map(|n| json!({"id": format!("p{n}"), "question": format!("extra-{n}"), "answer": "No."}))
        .collect();
    let marks: Vec<_> = (0..20)
        .map(|n| json!({"id": format!("p{n}"), "right": n < 10}))
        .collect();
    let planted = json!({"schema_version": 1, "stage": "screen", "answers": planted});
    let marks = json!({"schema_version": 1, "stage": "screen", "marks": marks});
    let answer = json!({"run_id": "screen-q1-r1", "question_id": "q1", "arm": "closed-claude",
        "model": "claude-opus-5-6", "class": "completed", "answer": "It stops."});
    let inputs = Inputs {
        stage: "screen",
        key_sha256: "00",
        answers: &[serde_json::from_value(answer).unwrap()],
        planted: &serde_json::from_value(planted).unwrap(),
        marks: &serde_json::from_value(marks).unwrap(),
        questions: &questions,
        hide: &[],
    };
    let table = stage::freeze(&inputs, |_| Ok(Snapshot(BTreeMap::new()))).unwrap();
    let folder = world.at("grading");
    Folder::create(&folder, &table).unwrap();

    // The double grades nothing, so both graders fail the planted answers.
    let folder = folder.display().to_string();
    let out = world.output(&["grade", &world.study_file(), &world.dir(), &folder]);
    let printed: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(printed["graded"], "refused", "{printed}");
    let starts = world.events("start");
    assert!(!starts.is_empty());
    assert!(starts.iter().all(|e| e["kind"] == "grading"));
    let status = world.output(&["status", &world.study_file(), &world.dir(), "screen"]);
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["tokens_used"], 1000 * starts.len());
    assert_eq!(status["runs_started"], 0);
}

#[test]
fn exp_cov_001_a_screen_is_graded_and_the_selection_made_from_the_grades() {
    let world = World::new();
    world.study(&real_corpus(), |_| {});
    let frozen = world.output(&["freeze", &world.study_file()]);
    let frozen: Value = serde_json::from_slice(&frozen.stdout).unwrap();
    let frozen = frozen["corpus_sha256"].as_str().unwrap().to_string();
    world.study(&real_corpus(), |s| s["corpus_sha256"] = json!(frozen));
    world.complete("screen");

    // Freeze the answers as `grade prepare` does, with no source to cite and
    // with planted answers the fake grader can judge.
    let file = world.dir.path().join("screen-answers.json");
    let answers: Vec<Recorded> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let mut questions = stage::read_questions(&real_corpus().join("questions")).unwrap();
    for n in 0..20 {
        let id = format!("extra-{n}");
        let question = json!({"id": id, "class": "cross_file", "corpus": "demo",
            "prompt": "What stops?", "expected": {"decidable": true, "answer": "It.",
            "undecidable_reason": null, "required_facts": ["It stops"]}});
        questions.insert(id, serde_json::from_value(question).unwrap());
    }
    let planted: Vec<_> = (0..20)
        .map(|n| {
            let word = if n < 10 { "GOOD" } else { "BAD" };
            json!({"id": format!("p{n}"), "question": format!("extra-{n}"), "answer": word})
        })
        .collect();
    let marks: Vec<_> = (0..20)
        .map(|n| json!({"id": format!("p{n}"), "right": n < 10}))
        .collect();
    let planted = json!({"schema_version": 1, "stage": "screen", "answers": planted});
    let marks = json!({"schema_version": 1, "stage": "screen", "marks": marks});
    let inputs = Inputs {
        stage: "screen",
        key_sha256: &frozen,
        answers: &answers,
        planted: &serde_json::from_value(planted).unwrap(),
        marks: &serde_json::from_value(marks).unwrap(),
        questions: &questions,
        hide: &[],
    };
    let table = stage::freeze(&inputs, |_| Ok(Snapshot(BTreeMap::new()))).unwrap();
    let folder = world.at("grading");
    Folder::create(&folder, &table).unwrap();
    let folder = folder.display().to_string();

    let printed = world.output(&["grade", &world.study_file(), &world.dir(), &folder]);
    let printed: Value = serde_json::from_slice(&printed.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&printed.stderr)));
    assert_eq!(printed, json!({"graded": "done"}));
    let grade = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_zexplore-eval"))
            .arg("grade")
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {said}");
    };
    grade(&["status", &folder]);
    // A reviewer agrees that no screen answer states a fact.
    let sheets = world.at("grading").join("sheets/check");
    let verdicts: Vec<_> = std::fs::read_dir(sheets)
        .unwrap()
        .map(|sheet| {
            let path = sheet.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let item = text.rsplit("<<<item ").next().unwrap();
            let no = |letter: char| {
                let numbered = item.lines().filter_map(|line| {
                    let (name, _) = line.split_once(": ")?;
                    let n = name.strip_prefix(letter)?.parse::<u32>().ok()?;
                    Some((format!("{letter}{n}"), json!(false)))
                });
                numbered.collect::<serde_json::Map<_, _>>()
            };
            let id = path.file_stem().unwrap().to_str().unwrap();
            json!({"id": id, "facts": no('F'), "wrong": no('W')})
        })
        .collect();
    let review = json!({"reviewer": "a test", "verdicts": verdicts});
    world.write("review.json", &review.to_string());
    let review = world.at("review.json").display().to_string();
    grade(&["decide", &folder, "check", &review]);
    grade(&["report", &folder]);

    let grades = world.at("grading").join("grades.json");
    let select = |grades: &Path| {
        let grades = grades.display().to_string();
        world.output(&["select", &world.study_file(), &world.dir(), &grades])
    };
    let out = select(&grades);
    let report: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(report["selection_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["selection"]["corpus_sha256"], json!(frozen));

    // A failed check, or a rehearsal's label in a real study, chooses nothing.
    let graded: Value = serde_json::from_slice(&std::fs::read(&grades).unwrap()).unwrap();
    for (change, why) in [
        (json!({"check": {"regrade": true}}), "10% check failed"),
        (json!({"frozen": {"label": "pilot"}}), "not labelled"),
    ] {
        let mut altered = graded.clone();
        for (key, value) in change.as_object().unwrap() {
            altered[key] = value.clone();
        }
        world.write("altered.json", &altered.to_string());
        let out = select(&world.at("altered.json"));
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(why), "{said}");
    }
}

/// A response Codex lost is not reported, so its largest request stands in.
#[test]
fn exp_cost_001_each_codex_reconnect_adds_the_largest_request_again() {
    let world = World::new();
    world.small(&[""], &[]);
    let request = json!({"id": "a", "cli": "codex", "model": "gpt-6.3-astra",
        "effort": "medium", "prompt": "Grade. FAKE:reconnect=2 FAKE:tokens=5000"});
    world.write("request.json", &request.to_string());
    let path = world.at("request.json").display().to_string();
    world.output(&["send", &world.study_file(), &world.dir(), &path]);
    let end = &world.events("end")[0];
    assert_eq!(
        (&end["tokens"], &end["estimate"]),
        (&json!(5000), &json!(2 * 4990)),
        "{end}"
    );
    let status = world.output(&["status", &world.study_file(), &world.dir(), "screen"]);
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["tokens_used"], 5000 + 2 * 4990);
    assert_eq!(status["tokens_estimated"], 2 * 4990);
}
