//! The usage report over a made-up study: the numbers it gives, and the
//! records it refuses (EXP-COST-001, EXP-EVAL-001). No session is started.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use zexplore_eval::arms::{self, Arm};
use zexplore_eval::digest;
use zexplore_eval::host::TempDir;
use zexplore_eval::ledger::{self, Charge, Entry, Halt, Kind, Ledger};
use zexplore_eval::limits::{self, Limits};
use zexplore_eval::usage::Cli;

const COMMIT: &str = "1111111";
/// When the first run starts, and when the weekly limit is reset.
const BEGAN_MS: u64 = 1_797_975_853_457;
const RESETS: u64 = 1_798_113_600;
/// Three broad questions and a narrow one, as in the real pilot.
const QUESTIONS: [(&str, Kind); 4] = [
    ("b1", Kind::Broad),
    ("b2", Kind::Broad),
    ("b3", Kind::Broad),
    ("n1", Kind::Narrow),
];

fn tree() -> String {
    digest::sha256(b"tree")
}

fn binary(cli: Cli) -> String {
    digest::sha256(cli.name().as_bytes())
}

/// Input tokens of the made-up runs, in thousands.
fn thousands(question: &str) -> u64 {
    BTreeMap::from([("b1", 100), ("b2", 200), ("b3", 600), ("n1", 50)])[question]
}

/// Waits until nobody holds the lock of the ledger in `dir`. Until it runs, a program that another
/// test is just starting has a copy of every open file, and with it the lock of a ledger that is
/// closed here meanwhile.
fn unlocked(dir: &Path, limit: Duration) -> Result<(), String> {
    let path = dir.join(ledger::FILE);
    let file = File::options().read(true).write(true).open(path).unwrap();
    let start = Instant::now();
    while let Err(why) = file.try_lock() {
        if start.elapsed() >= limit {
            return Err(format!("the ledger stays locked: {why}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // Closing it would leave the lock to such a copy. This takes it from every one.
    file.unlock().map_err(|e| e.to_string())
}

struct Made {
    dir: TempDir,
    ledger: Ledger,
    weekly: f64,
    /// When the next session starts.
    now_ms: u64,
}

impl Made {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let mut ledger = Ledger::open(dir.path(), true).unwrap();
        let arms: BTreeMap<&str, Arm> = arms::PILOT
            .iter()
            .map(|id| (*id, arms::get(id).unwrap()))
            .collect();
        let mut runs = Vec::new();
        for repetition in 1..=2 {
            for (question, _) in QUESTIONS {
                for arm in arms::PILOT {
                    runs.push(format!("pilot-{question}-r{repetition}-{arm}"));
                }
            }
        }
        let plan = json!({
            "seed": 7, "protocol_commit": COMMIT, "corpus_sha256": "c", "selection_sha256": "s",
            "runs": runs, "arms": arms,
            "binaries": {"claude": binary(Cli::Claude), "codex": binary(Cli::Codex)},
            "tools": {}, "sources": {"tiny": tree()}, "prompts": {},
            "templates": ["a prompt that is not kept"],
        });
        let text = serde_json::to_vec_pretty(&plan).unwrap();
        std::fs::write(dir.path().join("pilot-plan.json"), text).unwrap();
        let digest = digest::sha256(plan.to_string().as_bytes());
        ledger
            .append(Entry::Plan {
                stage: "pilot".into(),
                digest,
                seed: 7,
            })
            .unwrap();
        Self {
            dir,
            ledger,
            weekly: 0.10,
            now_ms: BEGAN_MS,
        }
    }

    /// One attempt that used `input` thousand input tokens and 1000 output.
    fn attempt(&mut self, id: &str, class: &str, change: impl FnOnce(&mut Value)) {
        let run = id.rsplit_once(".a").unwrap().0;
        let (question, kind) = QUESTIONS
            .into_iter()
            .find(|(q, _)| run.contains(&format!("-{q}-")))
            .unwrap();
        let name = arms::PILOT.iter().find(|a| run.ends_with(*a)).unwrap();
        let arm = arms::get(name).unwrap();
        let input = thousands(question) * 1000;
        let split = (arm.cli == Cli::Claude).then_some(0);
        let tokens = json!({"uncached": input, "cache_read": 0, "cache_write": 0,
            "cache_write_short": split, "cache_write_long": split, "input_total": input,
            "output": 1000});
        let mut record = json!({
            "schema_version": 1, "label": "pilot", "protocol_commit": COMMIT, "run_id": id,
            "cli": arm.cli, "cli_version": arm.cli_version, "cli_sha256": binary(arm.cli),
            "corpus": "tiny", "corpus_sha256": "c", "selection_sha256": "s",
            "tree_sha256": tree(), "class": class, "started_unix_ms": self.now_ms,
            "wall_ms": 61_000, "host": {"os": "linux", "arch": "aarch64"},
            "requested": {"model": arm.model, "effort": arm.effort, "tools": arm.tools,
                "argv": ["/home/someone/secret"]},
            "exit": {"kind": "exited", "code": 0},
            "usage": {"cli": arm.cli, "basis": "final", "parent": tokens, "tree": tokens,
                "tree_by_model": {arm.model.clone(): tokens}, "retries_seen": 0,
                "requests": [{"scope": "parent", "model": arm.model, "tokens": tokens}]},
        });
        change(&mut record);
        let at = self.dir.path().join("runs").join(id);
        std::fs::create_dir_all(at.join("sessions")).unwrap();
        std::fs::write(at.join("record.json"), record.to_string()).unwrap();
        self.weekly += 0.01;
        let stream = json!({"type": "rate_limit_event", "rate_limit_info": {"unifiedWindows":
            {"seven_day": {"utilization": self.weekly, "resetsAt": RESETS}}}});
        std::fs::write(at.join("stdout.jsonl"), format!("{stream}\n")).unwrap();
        if arm.cli == Cli::Codex {
            self.codex_reading(id);
        }
        for entry in [
            Entry::Start {
                id: id.into(),
                run: run.into(),
                kind,
                cli: arm.cli,
                at_ms: self.now_ms,
            },
            Entry::End {
                id: id.into(),
                class: class.into(),
                tokens: Some(input + 1000),
                at_least: 0,
                estimate: 0,
                limits: limits::read(arm.cli, &stream.to_string(), &[]),
                halt: None,
                problems: match class {
                    "completed" => vec![],
                    _ => vec!["could not open /home/someone/x: gone".into()],
                },
            },
        ] {
            self.ledger.append(entry).unwrap();
        }
        // Each takes 61 seconds, and the next starts a second later.
        self.now_ms += 62_000;
    }

    /// What the scheduler records right before a Codex request.
    fn codex_reading(&mut self, id: &str) {
        let used = |id: &str, percent: u32| {
            json!({"limitId": id, "primary":
            {"usedPercent": percent, "windowDurationMins": 10080, "resetsAt": RESETS}})
        };
        let reply = json!({"ordinaryUsageAllowed": true, "rateLimits": used("codex", 20),
            "rateLimitsByLimitId": {"opaque-name": used("opaque-name", 30)}});
        let (limits, refusal) = limits::account(&reply, BEGAN_MS / 1000);
        assert_eq!((limits.windows.len(), refusal), (2, None));
        let reading = Entry::Reading {
            id: id.into(),
            after: false,
            credit: None,
            moved: None,
            limits,
            halt: None,
        };
        self.ledger.append(reading).unwrap();
    }

    /// Replaces the weekly limit's readings in a run's output. Each is the
    /// share used and the time of the next reset.
    fn weekly(&self, id: &str, readings: &[(f64, u64)]) {
        let lines: String = readings
            .iter()
            .map(|(used, resets)| {
                let event = json!({"type": "rate_limit_event", "rate_limit_info": {
                    "unifiedWindows": {"seven_day": {"utilization": used, "resetsAt": resets}}}});
                format!("{event}\n")
            })
            .collect();
        let at = self.dir.path().join("runs").join(id).join("stdout.jsonl");
        std::fs::write(at, lines).unwrap();
    }

    /// Records that a session ended without saying what it used.
    fn unrecorded(&mut self, id: &str, run: &str, kind: Kind, at_least: u64) {
        for entry in [
            Entry::Start {
                id: id.into(),
                run: run.into(),
                kind,
                cli: Cli::Claude,
                at_ms: self.now_ms,
            },
            Entry::End {
                id: id.into(),
                class: "invalid".into(),
                tokens: None,
                at_least,
                estimate: 0,
                limits: Limits::default(),
                halt: None,
                problems: vec!["the runner died".into()],
            },
        ] {
            self.ledger.append(entry).unwrap();
        }
    }

    /// Begins the block of `question`, or begins it again.
    fn block(&mut self, question: &str) {
        let runs = arms::PILOT.map(|arm| format!("pilot-{question}-{arm}"));
        let runs = runs.to_vec();
        self.ledger.append(Entry::Block { runs }).unwrap();
    }

    /// One attempt at each of `arms` in the block of `question`.
    fn attempts(&mut self, question: &str, arms: &[(&str, u32, &str)]) {
        for (arm, n, class) in arms {
            self.attempt(&format!("pilot-{question}-{arm}.a{n}"), class, |_| {});
        }
    }

    fn runs(&self) -> Vec<String> {
        let plan = std::fs::read(self.dir.path().join("pilot-plan.json")).unwrap();
        let plan: Value = serde_json::from_slice(&plan).unwrap();
        serde_json::from_value(plan["runs"].clone()).unwrap()
    }

    /// Every run completed, except the ones named.
    fn complete_but(&mut self, except: &[&str]) {
        for run in self.runs() {
            if !except.contains(&run.as_str()) {
                self.attempt(&format!("{run}.a1"), "completed", |_| {});
            }
        }
    }

    fn report(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_zexplore-eval"))
            .arg("report")
            .args(args)
            .output()
            .unwrap()
    }

    fn metrics(&self) -> String {
        self.dir.path().join("metrics.json").display().to_string()
    }

    /// `collect`, giving what it said when it refused.
    fn collect(self, more: &[&str]) -> (Self, Result<(), String>) {
        let Self {
            dir,
            ledger,
            weekly,
            now_ms,
        } = self;
        // The ledger is locked while it is open.
        drop(ledger);
        unlocked(dir.path(), Duration::from_secs(10)).unwrap();
        let ledger = Ledger::open(TempDir::new().unwrap().path(), false).unwrap();
        let made = Self {
            dir,
            ledger,
            weekly,
            now_ms,
        };
        let from = made.dir.path().display().to_string();
        let out = made.report(&[&["collect", &from, &made.metrics()], more].concat());
        let said = String::from_utf8(out.stderr).unwrap();
        let result = if out.status.success() {
            Ok(())
        } else {
            Err(said)
        };
        (made, result)
    }

    fn rendered(&self) -> String {
        let out = self.report(&["render", &self.metrics()]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// Collects with these successes as grades and renders.
    fn graded(self, change: impl FnOnce(&mut Value)) -> (Self, Result<String, String>) {
        let mut runs = Vec::new();
        for run in self.runs() {
            // Only broad questions of CC-0 and all of CX-0 fail.
            let ok = !run.ends_with("CX-0") && !(run.ends_with("CC-0") && run.contains("-b"));
            runs.push(json!({"run_id": format!("{run}.a1"), "success": ok}));
        }
        let mut grades = json!({"stage": "pilot", "check": {"regrade": false}, "runs": runs,
            "frozen": {"label": "pilot", "protocol_commit": COMMIT, "corpus_sha256": "c",
                "selection_sha256": "s"}});
        change(&mut grades);
        let file = self.dir.path().join("grades.json");
        std::fs::write(&file, grades.to_string()).unwrap();
        let (made, result) = self.collect(&[&format!("pilot={}", file.display())]);
        let text = result.map(|()| made.rendered());
        (made, text)
    }
}

fn row<'a>(text: &'a str, start: &str) -> &'a str {
    let line = text.lines().find(|l| l.starts_with(start));
    line.unwrap_or_else(|| panic!("no row {start:?} in\n{text}"))
}

#[test]
fn exp_cost_001_the_report_gives_use_by_arm_and_an_estimate() {
    let mut made = Made::new();
    made.complete_but(&[]);
    made.ledger
        .append(Entry::External {
            id: "review-1".into(),
            tokens: 32_000,
            why: "third review".into(),
            kind: Some(Charge::Grading),
        })
        .unwrap();
    let (made, text) = made.graded(|_| {});
    let text = text.unwrap();

    // Questions used 101, 201, 601 and 51 thousand tokens, twice each.
    let used = row(&text, "| CC-0 | 8 |");
    assert!(used.contains("| 151,000 (51,000 to 601,000) |"), "{used}");
    assert!(used.contains("| 150,000 (50,000 to 600,000) |"), "{used}");
    // 48 broad at 101 to 601 thousand, with a mean of 301, and 24 at 51.
    let estimate = row(&text, "| CC-0 | 3 broad");
    assert_eq!(
        estimate,
        "| CC-0 | 3 broad, 1 narrow | 6.1 million | 15.7 million | 30.1 million |"
    );
    // 32 answers cost 1000 tokens each to grade.
    assert!(row(&text, "| Grading").contains("| 0.3 million | 0.3 million | 0.3 million |"));
    assert!(row(&text, "| **Total**").contains("| 24.6 million | 63.0 million | 120.6 million |"));
    assert!(row(&text, "| Repeats").contains("| 0.0 million |"));

    // Success: CC-0 on the narrow question only, CX-0 on none.
    // CC-0 used 2 x (100 + 200 + 600 + 50) thousand input tokens.
    assert!(row(&text, "| CC-0 | 2 of 8 |").contains("| 950,000 | $3.880 |"));
    let none = "| undefined: nothing succeeded | undefined: nothing succeeded |";
    assert!(row(&text, "| CX-0 | 0 of 8 |").contains(none));

    // Each run moves the limit by a point. The first is Claude's, at 11%, and
    // the 32nd and last is Codex's, so Claude's last reading is 41%.
    assert!(
        row(&text, "| claude | 11%").contains("| 41% | 30 points | 0 |"),
        "{text}"
    );
    assert!(text.contains("| codex | not reported |"));
    // The three Claude arms used 3 x 2 x 954 thousand tokens, but the last run,
    // 51 thousand, came after the last reading. They need 18.2 to 90.2 million.
    assert_eq!(
        row(&text, "| claude | 30 points"),
        "| claude | 30 points | 93% to 493% of one week |"
    );
    // All input was uncached and the parent's.
    let parts = "| CC-0 | 1,900,000 | 0 | 0 | 1,900,000 | 0 | 0 |";
    assert!(text.lines().any(|l| l == parts), "{text}");

    // The committed file holds nothing private, and gives the same bytes.
    let kept = std::fs::read_to_string(made.metrics()).unwrap();
    for private in ["/home/", "secret", "a prompt that is not kept", "argv"] {
        assert!(!kept.contains(private), "{private}");
    }
    assert_eq!(made.rendered(), text);
}

#[test]
fn exp_eval_001_a_record_from_another_stage_is_refused() {
    let id = "pilot-b1-r1-CC-0.a1";
    for (field, value) in [
        ("/protocol_commit", json!("2222222")),
        ("/corpus_sha256", json!("other")),
        ("/selection_sha256", Value::Null),
        ("/cli_sha256", json!("other")),
        ("/tree_sha256", json!("other")),
        ("/label", json!("smoke")),
        ("/run_id", json!("pilot-b1-r2-CC-0.a1")),
        ("/requested/model", json!("other")),
        ("/requested/effort", json!("high")),
        ("/requested/tools", json!([])),
        ("/corpus", json!("unplanned")),
        ("/usage/cli", json!("codex")),
    ] {
        let mut made = Made::new();
        made.complete_but(&["pilot-b1-r1-CC-0"]);
        made.attempt(id, "completed", |r| *r.pointer_mut(field).unwrap() = value);
        let (made, result) = made.collect(&[]);
        let said = result.expect_err(field);
        assert!(said.contains(id), "{field}: {said}");
        assert_eq!(said.matches("\n  ").count(), 1, "only this one: {said}");
        assert!(!std::path::Path::new(&made.metrics()).exists());
    }

    // A committed file that was changed later is refused too.
    let mut made = Made::new();
    made.complete_but(&[]);
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let kept = std::fs::read_to_string(made.metrics()).unwrap();
    let mut changed: Value = serde_json::from_str(&kept).unwrap();
    changed["stages"][0]["attempts"][3]["record"]["protocol_commit"] = json!("2222222");
    std::fs::write(made.metrics(), changed.to_string()).unwrap();
    let out = made.report(&["render", &made.metrics()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());

    // So is a plan that is not the one the ledger recorded.
    let mut made = Made::new();
    made.complete_but(&[]);
    let plan = made.dir.path().join("pilot-plan.json");
    let text = std::fs::read_to_string(&plan).unwrap();
    std::fs::write(&plan, text.replace(COMMIT, "2222222")).unwrap();
    let (_, result) = made.collect(&[]);
    assert!(result.unwrap_err().contains("not the plan"));
}

#[test]
fn exp_cost_001_grades_have_to_belong_to_the_stage_and_cover_it() {
    let refused = |change: fn(&mut Value), why: &str| {
        let mut made = Made::new();
        made.complete_but(&[]);
        let (_, text) = made.graded(change);
        let said = text.expect_err(why);
        assert!(said.contains(why), "{said}");
    };
    refused(
        |g| g["frozen"]["corpus_sha256"] = json!("other"),
        "corpus_sha256 is",
    );
    refused(|g| g["frozen"]["label"] = json!("smoke"), "label is");
    refused(|g| g["frozen"] = Value::Null, "label is null");
    refused(|g| g["runs"] = json!([]), "has none");
    refused(
        |g| g["runs"][0]["run_id"] = json!("pilot-zz-r1-CC-0.a1"),
        "has none",
    );

    refused(
        |g| {
            let mut again = g["runs"][0].clone();
            again["success"] = json!(!again["success"].as_bool().unwrap());
            g["runs"].as_array_mut().unwrap().push(again);
        },
        "has more than one",
    );

    // A failed check is "not graded". It is not zero successes.
    let mut made = Made::new();
    made.complete_but(&[]);
    let (_, text) = made.graded(|g| {
        g["check"]["regrade"] = json!(true);
        g["runs"] = json!([]);
    });
    let text = text.unwrap();
    let ungraded = "| CC-0 | not graded | not graded | not graded |";
    assert!(text.contains(ungraded), "{text}");
    assert!(text.contains("The 10% check of the grades failed"));
    assert!(row(&text, "| **Total**").contains("unknown"));
}

#[test]
fn exp_cost_001_repeats_and_stopped_runs_are_shown_as_what_they_are() {
    let mut made = Made::new();
    let odd = ["pilot-n1-r1-CC-0", "pilot-n1-r1-CX-0", "pilot-n1-r2-CC-L"];
    made.complete_but(&odd);
    // Invalid once, then completed.
    made.attempt("pilot-n1-r1-CC-0.a1", "invalid", |_| {});
    made.attempt("pilot-n1-r1-CC-0.a2", "completed", |_| {});
    // Stopped before Codex gave a total.
    made.attempt("pilot-n1-r1-CX-0.a1", "timed_out", |r| {
        r["usage"]["basis"] = json!("interrupted");
        for field in ["parent", "tree", "tree_by_model"] {
            r["usage"][field] = match field {
                "tree_by_model" => Value::Null,
                _ => json!({}),
            };
        }
    });
    // Counted, with nothing recorded.
    made.attempt("pilot-n1-r2-CC-L.a1", "failed", |r| {
        r["usage"]["basis"] = json!("interrupted");
        r["usage"]["tree"] = json!({});
        r["usage"]["tree_by_model"] = Value::Null;
        r["usage"]["requests"] = json!([]);
    });
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    let void = row(&text, "| pilot-n1-r1-CC-0.a1 | CC-0 | invalid |");
    assert!(void.contains("could not open <path>: gone"), "{void}");
    assert!(void.contains("| 51,000 |"), "{void}");
    assert!(row(&text, "| CX-0 | 8 |").contains("; 1 at least"));
    assert!(row(&text, "| CX-0 | 3 broad").contains("6.1 million or more"));
    // One run of CC-L is unknown, so the arm is, and so is the total.
    assert!(row(&text, "| CC-L | 8 |").contains("; 1 unknown"));
    assert!(text.contains("| CC-L | | unknown | unknown | unknown |"));
    assert!(text.contains("There is no total"));
    // What is known is not called a total.
    assert!(row(&text, "| Known part: the other arms").contains("| 18.2 million or more |"));
}

/// Protocol section 10: every start of a planned run after its first is an
/// extra start, and each is listed with its reason.
#[test]
fn exp_cost_001_extra_starts_are_listed_with_the_reason_for_each() {
    let mut made = Made::new();
    let blocks = ["b1-r1", "b2-r1", "n1-r1", "n1-r2"];
    let except: Vec<String> = blocks
        .iter()
        .flat_map(|b| arms::PILOT.map(|arm| format!("pilot-{b}-{arm}")))
        .collect();
    made.complete_but(&except.iter().map(String::as_str).collect::<Vec<_>>());

    // A pause after two of the four runs.
    made.block("b1-r1");
    made.attempts(
        "b1-r1",
        &[("CC-0", 1, "completed"), ("CC-L", 1, "completed")],
    );
    made.ledger
        .append(Entry::Reading {
            id: "pilot-b1-r1-CC-L.a1".into(),
            after: true,
            credit: Some("fell".into()),
            moved: None,
            limits: Limits::default(),
            halt: Some(Halt {
                why: "a limit | seen in /home/someone/x".into(),
                until_unix_s: None,
            }),
        })
        .unwrap();
    made.block("b1-r1");
    let all = |first: u32| arms::PILOT.map(|a| (a, first, "completed"));
    let mut again = all(1);
    (again[0].1, again[1].1) = (2, 2);
    assert_eq!((again[0].0, again[1].0), ("CC-0", "CC-L"));
    made.attempts("b1-r1", &again);

    // Stopped by hand, which leaves no line.
    made.block("n1-r1");
    made.attempts("n1-r1", &[("CC-0", 1, "completed")]);
    made.block("n1-r1");
    let mut again = all(1);
    again[0].1 = 2;
    made.attempts("n1-r1", &again);

    // Repeated because it was contaminated.
    made.block("n1-r2");
    made.attempts("n1-r2", &[("CC-0", 1, "contaminated")]);
    made.attempts("n1-r2", &again);

    // Invalid three times. The first was in a block that was abandoned, which
    // does not wipe the count (section 6), so the run is missing.
    made.block("b2-r1");
    made.attempts("b2-r1", &[("CX-0", 1, "invalid")]);
    made.block("b2-r1");
    made.attempts("b2-r1", &[("CX-0", 2, "invalid"), ("CX-0", 3, "invalid")]);
    let others: Vec<_> = all(1).into_iter().filter(|a| a.0 != "CX-0").collect();
    made.attempts("b2-r1", &others);

    // Grading that lost a response: 7 of its 17 tokens are an estimate.
    let id = "grade-1".to_string();
    for entry in [
        Entry::Start {
            id: id.clone(),
            run: id.clone(),
            kind: Kind::Grading,
            cli: Cli::Codex,
            at_ms: 0,
        },
        Entry::End {
            id,
            class: "completed".into(),
            tokens: Some(10),
            at_least: 0,
            estimate: 7,
            limits: Limits::default(),
            problems: vec![],
            halt: None,
        },
    ] {
        made.ledger.append(entry).unwrap();
    }

    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    for line in [
        "| Planned runs started | 32 | 200 |",
        "| Extra starts, listed below | 6 | 30 |",
        "| Of those, grading by the two graders | 17 | |",
        "| Of all tokens, estimated for responses that Codex lost | 7 | |",
        "| The run was invalid | 2 |",
        "| The run was contaminated | 1 |",
        "| Its block was started again | 3 |",
        "| pilot-b1-r1-CC-0.a2 | pilot-b1-r1-CC-0.a1 | block started again | a limit \\| seen in <path> |",
        "| pilot-b1-r1-CC-L.a2 | pilot-b1-r1-CC-L.a1 | block started again | a limit \\| seen in <path> |",
        "| pilot-n1-r1-CC-0.a2 | pilot-n1-r1-CC-0.a1 | block started again | not recorded |",
        "| pilot-n1-r2-CC-0.a2 | pilot-n1-r2-CC-0.a1 | contaminated | could not open <path>: gone |",
        "| pilot-b2-r1-CX-0.a3 | pilot-b2-r1-CX-0.a2 | invalid | could not open <path>: gone |",
        "- **Missing after 3 attempts:** pilot-b2-r1-CX-0.",
    ] {
        assert!(text.lines().any(|l| l == line), "no {line:?} in\n{text}");
    }
    assert!(text.contains("credit balance fell between readings (1 seen)"));
    // A stop by hand shows in the block that was begun again.
    let every = text.split("## The limit reading of every start").nth(1);
    for (id, reading) in [
        ("pilot-n1-r1-CC-0.a2", "from before a pause"),
        ("pilot-n1-r1-CC-L.a1", "from an earlier session"),
    ] {
        let line = row(every.unwrap(), &format!("| {id} |"));
        assert!(line.contains(reading), "{line}");
    }
    // An abandoned run is listed with its use, and is not one of the eight.
    let left = row(&text, "| pilot-b1-r1-CC-0.a1 | CC-0 | completed |");
    assert!(left.contains("its block was started again"), "{left}");
    assert!(left.contains("| 101,000 |"), "{left}");
    assert!(text.contains("| CC-0 | 8 |") && text.contains("| CX-0 | 7 |"));

    // Nothing is made again once it counts, unless its block is.
    for class in ["completed", "invalid"] {
        let mut made = Made::new();
        made.complete_but(&[]);
        made.attempts("b1-r1", &[("CC-0", 2, class)]);
        let (_, result) = made.collect(&[]);
        let said = result.unwrap_err();
        assert!(
            said.contains("CC-0.a2: pilot-b1-r1-CC-0 was already counted"),
            "{said}"
        );
    }
}

#[test]
fn exp_eval_001_a_stage_is_reported_only_when_it_is_over() {
    let mut made = Made::new();
    made.complete_but(&["pilot-n1-r2-CX-0"]);
    let (made, result) = made.collect(&[]);
    assert!(result.unwrap_err().contains("still has 1 runs to make"));
    let (made, result) = made.collect(&["--stopped-early"]);
    result.unwrap();
    let text = made.rendered();
    assert!(text.contains("**The pilot was stopped early**, with 1 of 32 runs not made."));
    // The whole block of the missing run is left out, in every arm.
    for arm in arms::PILOT {
        assert!(row(&text, &format!("| {arm} | 7 |")).contains("601,000"));
    }
}

/// Protocol section 4: what is unknown stays unknown in every sum and rate.
#[test]
fn exp_cost_001_unknown_use_is_never_a_number() {
    let run = "pilot-n1-r1-CC-0";
    let grades = |g: &mut Value| {
        for r in g["runs"].as_array_mut().unwrap() {
            if r["run_id"] == format!("{run}.a1") {
                r["run_id"] = json!(format!("{run}.a2"));
            }
        }
    };
    let review = || Entry::External {
        id: "review-1".into(),
        tokens: 32_000,
        why: "third review".into(),
        kind: Some(Charge::Grading),
    };
    // A run left nothing behind and was made again.
    let mut made = Made::new();
    made.complete_but(&[run]);
    made.unrecorded(&format!("{run}.a1"), run, Kind::Narrow, 5000);
    made.attempt(&format!("{run}.a2"), "completed", |_| {});
    made.ledger.append(review()).unwrap();
    let (_, text) = made.graded(grades);
    let text = text.unwrap();
    // 32 runs used 2 x 4 x 954 thousand, the review 32, and the lost run 5.
    for line in [
        "| Tokens, grading included | unknown | 25,000,000 |",
        "| The known part, without all of 1 runs and 0 grading requests | 7,669,000 | |",
        "| Of those, grading by the two graders | 0 | |",
        "| Repeats and blocks started again, at the pilot's rate | | unknown | unknown | unknown |",
        "| Grading, at this rate for each answer | | 0.3 million | 0.3 million | 0.3 million |",
        "| **Total** | | unknown | unknown | unknown |",
        "| Known part of the total | | 24.6 million | 63.0 million | 120.6 million |",
        // The lost run gave no reading and no use.
        "| claude | 31 points | unknown |",
    ] {
        assert!(text.lines().any(|l| l == line), "no {line:?} in\n{text}");
    }
    assert!(text.contains("used at least 0 tokens, and 1 of them recorded nothing"));

    // A grading request did, which says nothing about the runs.
    let mut made = Made::new();
    made.complete_but(&[]);
    made.unrecorded("grade-1", "grade-1", Kind::Grading, 0);
    made.ledger.append(review()).unwrap();
    let (_, text) = made.graded(|_| {});
    let text = text.unwrap();
    for line in [
        "| The known part, without all of 0 runs and 1 grading requests | 7,664,000 | |",
        "| Of those, grading by the two graders | unknown | |",
        "| Repeats and blocks started again, at the pilot's rate | | 0.0 million | 0.0 million | 0.0 million |",
        "| Grading, at this rate for each answer | | unknown | unknown | unknown |",
        "| **Total** | | unknown | unknown | unknown |",
        "| Known part of the total | | 24.3 million | 62.7 million | 120.3 million |",
        "| claude | 30 points | 93% to 493% of one week |",
    ] {
        assert!(text.lines().any(|l| l == line), "no {line:?} in\n{text}");
    }

    // A run that timed out has a lower bound. Nothing is divided by it.
    let mut made = Made::new();
    let stopped = "pilot-n1-r2-CX-0";
    made.complete_but(&[run, stopped]);
    made.attempt(&format!("{run}.a1"), "invalid", |_| {});
    made.attempt(&format!("{run}.a2"), "completed", |_| {});
    // It gave a total, and had reconnected.
    made.attempt(&format!("{stopped}.a1"), "timed_out", |r| {
        r["usage"]["retries_seen"] = json!(1);
    });
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    let attempt = row(&text, &format!("| {stopped}.a1 | timed_out |"));
    for bound in ["at least 50,000", "at least 51,000", "at least $0.440"] {
        assert!(attempt.contains(bound), "{attempt}");
    }
    assert!(row(&text, "| CX-0 | 3 broad").contains("6.1 million or more"));
    assert!(row(&text, "| Repeats").contains("| unknown | unknown | unknown |"));
    assert!(text.contains("used at least 51,000 tokens, and 0 of them recorded nothing"));
}

/// Protocol section 10 has earlier sessions, controls and reviews on one
/// ledger. All of them use the budget, and only reviews are grading.
#[test]
fn exp_cost_001_only_grading_charges_enter_the_estimate() {
    let charge = |id: &str, tokens, kind| Entry::External {
        id: id.into(),
        tokens,
        why: "a review, it says".into(),
        kind,
    };
    let other = Some(Charge::Other);
    let report = |before: Option<Charge>, later: &[Entry]| {
        let mut made = Made::new();
        made.ledger
            .append(charge("private-session-1", 598_649, before))
            .unwrap();
        made.complete_but(&[]);
        let mut entries = vec![
            charge("a-control", 49_160, other),
            charge("review-1", 32_000, Some(Charge::Grading)),
        ];
        entries.extend_from_slice(later);
        for entry in entries {
            made.ledger.append(entry).unwrap();
        }
        let (made, text) = made.graded(|_| {});
        let metrics = std::fs::read_to_string(made.metrics()).unwrap();
        (text.unwrap(), metrics)
    };
    let has = |text: &str, lines: &[&str]| {
        for line in lines {
            assert!(text.lines().any(|l| l == *line), "no {line:?} in\n{text}");
        }
    };
    // As without the earlier use: 1000 tokens for each of 288 answers.
    let same = [
        "| Of those, reviews of the grades outside the runner | 32,000 | |",
        "| Grading, at this rate for each answer | | 0.3 million | 0.3 million | 0.3 million |",
        "| **Total** | | 24.6 million | 63.0 million | 120.6 million |",
    ];
    let (text, _) = report(other, &[]);
    has(&text, &same);
    has(
        &text,
        &[
            // The runs used 2 x 4 x 954 thousand.
            "| Tokens, grading included | 8,311,809 | 25,000,000 |",
            "| Of those, earlier sessions and isolation controls | 647,809 | |",
            "| Of all tokens, estimated for responses that Codex lost | 0 | |",
        ],
    );

    // Before the first session nothing can have been graded, whatever a ledger
    // says. Not saying leaves it open whether it was an estimate.
    let (text, _) = report(Some(Charge::Grading), &[]);
    has(&text, &same);
    let (text, _) = report(None, &[]);
    has(&text, &same);
    let row = "| Of all tokens, estimated for responses that Codex lost | at least 0 | |";
    has(&text, &[row]);

    // A control's estimate is counted once, and shown as an estimate.
    let lost = charge("a-control-lost", 300, Some(Charge::Estimate));
    let (text, _) = report(other, &[lost]);
    has(&text, &same);
    has(
        &text,
        &[
            "| Tokens, grading included | 8,312,109 | 25,000,000 |",
            "| Of those, earlier sessions and isolation controls | 648,109 | |",
            "| Of all tokens, estimated for responses that Codex lost | 300 | |",
        ],
    );

    let (text, metrics) = report(other, &[charge("private-session-2", 7000, None)]);
    has(
        &text,
        &[
            "| Tokens, grading included | 8,318,809 | 25,000,000 |",
            "| Of those, charged without saying for what | 7,000 | |",
            "| Of all tokens, estimated for responses that Codex lost | at least 0 | |",
            "| Grading, at this rate for each answer | | unknown | unknown | unknown |",
            "| **Total** | | unknown | unknown | unknown |",
        ],
    );
    // The metrics can be committed, and an id can name a session.
    for private in ["private-session", "a-control", "review-1", "it says"] {
        assert!(!metrics.contains(private), "{private} in {metrics}");
        assert!(!text.contains(private), "{private} in {text}");
    }
}

/// The last Claude run is after the last reading, so it is not in the rise,
/// but its use is in what the arms need.
#[test]
fn exp_cost_001_a_last_run_that_timed_out_leaves_no_upper_end() {
    let mut made = Made::new();
    let last = "pilot-n1-r2-CC-L";
    made.complete_but(&[last]);
    made.attempt(&format!("{last}.a1"), "timed_out", |_| {});
    // Codex reports its limits in its session records.
    for (n, run) in made
        .runs()
        .iter()
        .filter(|r| r.contains("-CX-"))
        .enumerate()
    {
        let limits = json!({"payload": {"rate_limits": {"limit_id": "codex", "primary":
            {"used_percent": 10 + n, "window_minutes": 10080, "resets_at": 5}}}});
        let to = made.dir.path().join("runs").join(format!("{run}.a1"));
        std::fs::write(to.join("sessions/a.jsonl"), limits.to_string()).unwrap();
    }
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    let claude = row(&text, "| claude | 31 points |");
    assert_eq!(claude, "| claude | 31 points | at least 96% of one week |");
    // 7 points for 1908 thousand tokens, and 6.1 to 30.1 million needed.
    let codex = row(&text, "| codex | 7 points |");
    assert_eq!(codex, "| codex | 7 points | 19% to 126% of one week |");
}

#[test]
fn exp_cost_001_a_weekly_reset_is_counted_and_a_fall_is_not_a_rise() {
    let first = "pilot-b1-r1-CC-0.a1";
    let mut made = Made::new();
    made.complete_but(&[]);
    // The limit was reset during the first run. The others read 12% to 34%.
    made.weekly(first, &[(0.78, 0), (0.001, 604_800)]);
    let ids: Vec<String> = made.runs().iter().map(|r| format!("{r}.a1")).collect();
    let later = ids.iter().filter(|id| id.contains("-CC-") && *id != first);
    for (n, id) in later.enumerate() {
        made.weekly(id, &[(0.12 + 0.01 * n as f64, 604_800)]);
    }
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    // 0.1 points, then up to 34%, and unseen use before the reset.
    assert_eq!(
        row(&text, "| claude | 78%"),
        "| claude | 78% | 34% | at least 34 points | 1 |"
    );
    assert!(text.contains("| claude | at least 34 points | unknown |"));

    // The same without the times of the resets is not a rise of any size.
    let mut made = Made::new();
    made.complete_but(&[]);
    made.weekly(first, &[(0.78, RESETS), (0.001, RESETS)]);
    let (made, result) = made.collect(&[]);
    result.unwrap();
    let text = made.rendered();
    assert!(text.contains("| claude | unknown: a reading fell | unknown |"));
}

#[test]
fn exp_cost_001_after_an_early_stop_only_whole_blocks_are_analysed() {
    let mut made = Made::new();
    let unmade: Vec<String> = arms::PILOT
        .iter()
        .map(|arm| format!("pilot-b3-r1-{arm}"))
        .chain(["pilot-b3-r2-CX-0".into()])
        .collect();
    let except: Vec<&str> = unmade.iter().map(String::as_str).collect();
    // An invalid attempt in a block that was never finished.
    made.complete_but(&[&except[..], &["pilot-b3-r2-CC-0"]].concat());
    made.attempt("pilot-b3-r2-CC-0.a1", "invalid", |_| {});
    made.attempt("pilot-b3-r2-CC-0.a2", "completed", |_| {});
    let (made, result) = made.collect(&["--stopped-early"]);
    result.unwrap();
    let text = made.rendered();
    for arm in arms::PILOT {
        assert!(row(&text, &format!("| {arm} | 6 |")).contains("201,000)"));
        assert!(text.contains(&format!("| {arm} | 2 broad, 1 narrow |")));
    }
    assert!(row(&text, "| Repeats").contains("| 0.0 million |"));
    // Its starts and use still count.
    assert!(text.contains("| Extra starts, listed below | 1 | 30 |"));
    assert!(text.contains("| Tokens, grading included | 5,228,000 |"));
}

/// Claude Code says how full its limits are only while it runs, so a start can
/// rest on an old figure. It is then not shown as one that was checked.
#[test]
fn exp_cost_001_each_start_names_the_limit_reading_it_relied_on() {
    let mut made = Made::new();
    made.attempts(
        "b1-r1",
        &[
            ("CC-0", 1, "completed"),
            ("CX-0", 1, "completed"),
            ("CC-L", 1, "completed"),
        ],
    );
    // That one also reported a limit that is reset within the hour.
    let two = json!({"type": "rate_limit_event", "rate_limit_info": {"unifiedWindows": {
        "seven_day": {"utilization": made.weekly, "resetsAt": RESETS},
        "five_hour": {"utilization": 0.05, "resetsAt": BEGAN_MS / 1000 + 3600}}}});
    let runs = made.dir.path().join("runs");
    std::fs::write(
        runs.join("pilot-b1-r1-CC-L.a1/stdout.jsonl"),
        two.to_string(),
    )
    .unwrap();
    // Nothing ran for three hours, and the ledger does not say why.
    made.now_ms += 3 * 3_600_000;
    made.attempts("b1-r1", &[("CC-G", 1, "completed")]);
    let resume = Entry::Resume { why: "ok".into() };
    made.ledger.append(resume).unwrap();
    made.attempts("b2-r1", &[("CC-0", 1, "completed")]);
    // The weekly limit is reset, and the next reading is from after that.
    made.now_ms = RESETS * 1000;
    made.attempts("b2-r1", &[("CC-L", 1, "completed")]);
    made.weekly("pilot-b2-r1-CC-L.a1", &[(0.02, RESETS + 604_800)]);
    // Graders use the same accounts. This Codex one has no reading of its own.
    for (id, cli) in [("grade-1.a1", Cli::Claude), ("grade-2.a1", Cli::Codex)] {
        let start = Entry::Start {
            id: id.into(),
            run: id.into(),
            kind: Kind::Grading,
            cli,
            at_ms: made.now_ms,
        };
        let end = Entry::End {
            id: id.into(),
            class: "completed".into(),
            tokens: Some(1),
            at_least: 0,
            estimate: 0,
            limits: Limits::default(),
            halt: None,
            problems: vec![],
        };
        made.ledger.append(start).unwrap();
        made.ledger.append(end).unwrap();
    }
    let (made, result) = made.collect(&["--stopped-early"]);
    result.unwrap();
    let text = made.rendered();
    let every = text.split("## The limit reading of every start").nth(1);
    for (id, cli, reading) in [
        ("pilot-b1-r1-CC-0.a1", "claude", "no reading"),
        (
            "pilot-b1-r1-CX-0.a1",
            "codex",
            "taken directly before it, time not recorded, another limit 30%, primary 20%",
        ),
        (
            "pilot-b1-r1-CC-L.a1",
            "claude",
            "from an earlier session, at most 3 minutes old, weekly 11%",
        ),
        (
            "pilot-b1-r1-CC-G.a1",
            "claude",
            "from before a pause, at most 3.1 hours old, weekly 13%, \
             the 5-hour limit was reset since",
        ),
        (
            "pilot-b2-r1-CC-0.a1",
            "claude",
            "from before a pause, at most 2 minutes old, weekly 14%",
        ),
        (
            "pilot-b2-r1-CC-L.a1",
            "claude",
            "from before a reset, so not used, at most 35.2 hours old, \
             the weekly limit was reset since",
        ),
        (
            // The ledger has a higher figure than any limit named in the output.
            // Grading is another command, so the runner stopped in between.
            "grade-1.a1",
            "claude",
            "from before a pause, at most 2 minutes old, another limit 16%, weekly 2%",
        ),
        ("grade-2.a1", "codex", "no reading"),
    ] {
        let line = row(every.unwrap(), &format!("| {id} |"));
        assert_eq!(line, format!("| {id} | {cli} | {reading} |"));
        // Those without a current reading are also listed at the top.
        let current = reading.starts_with("taken") || reading.starts_with("from an earlier");
        assert_eq!(text.contains(&format!("- {id}: {reading}")), !current);
    }
    let summary = text.split("## Limit readings before the starts").nth(1);
    let summary = summary.unwrap();
    // The reading from before the reset is neither the oldest nor the highest.
    assert_eq!(
        row(summary, "| claude |"),
        "| claude | 6 | 1 | 3 | 1 | 1 | at most 3.1 hours | 16% |"
    );
    assert_eq!(
        row(summary, "| codex |"),
        "| codex | 2 | 1 | 0 | 0 | 1 | directly before the start, time not recorded | 30% |"
    );
    let kept = std::fs::read_to_string(made.metrics()).unwrap();
    assert!(!kept.contains("opaque-name"));
}

/// The tests wait only for a lock that is held for a moment. The command does not wait at all.
#[test]
fn exp_cov_001_a_ledger_that_stays_locked_is_refused() {
    let made = Made::new();
    let why = unlocked(made.dir.path(), Duration::from_millis(100)).unwrap_err();
    assert!(why.contains("stays locked"), "{why}");
    let from = made.dir.path().display().to_string();
    let out = made.report(&["collect", &from, &made.metrics()]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("is in use by another runner"), "{said}");
}

/// Whatever stops the runner makes the last Claude reading an old one, however
/// soon the next session starts.
#[test]
fn exp_cost_001_a_reading_from_before_any_stop_is_not_current() {
    let halt = || {
        Some(Halt {
            why: "a stop".into(),
            until_unix_s: None,
        })
    };
    let id = "pilot-b1-r1-CX-0.a1";
    let session = |kind, tokens, halt, problems: &[&str]| {
        let start = Entry::Start {
            id: id.into(),
            run: "pilot-b1-r1-CX-0".into(),
            kind,
            cli: Cli::Codex,
            at_ms: BEGAN_MS + 62_000,
        };
        let end = Entry::End {
            id: id.into(),
            class: "invalid".into(),
            tokens,
            at_least: 0,
            estimate: 0,
            limits: Limits::default(),
            halt,
            problems: problems.iter().map(|p| p.to_string()).collect(),
        };
        vec![start, end]
    };
    let ended = |halt, problems: &[&str]| session(Kind::Broad, Some(1), halt, problems);
    let reading = |after, halt| Entry::Reading {
        id: id.into(),
        after,
        credit: None,
        moved: None,
        limits: Limits::default(),
        halt,
    };
    let read = || reading(false, None);
    let block = |question: &str| Entry::Block {
        runs: arms::PILOT
            .map(|arm| format!("pilot-{question}-{arm}"))
            .to_vec(),
    };
    let charge = Entry::External {
        id: "elsewhere".into(),
        tokens: 5,
        why: "a control".into(),
        kind: Some(Charge::Other),
    };
    let resolve = Entry::Resolve {
        id: id.into(),
        tokens: 1,
        why: "ok".into(),
    };
    let unknown = session(Kind::Broad, None, None, &[]);
    let mut started = vec![read()];
    started.extend(ended(None, &[]));
    let unhealthy = Entry::Unhealthy {
        id: "pilot-b1-r1-CC-G.a1".into(),
        run: "pilot-b1-r1-CC-G".into(),
        why: "no answer".into(),
    };
    let exhausted = Entry::Exhausted { why: "all".into() };
    for (what, between, paused) in [
        ("a session that ended well", ended(None, &[]), false),
        ("a stop after a session", ended(halt(), &[]), true),
        (
            "a runner that died",
            ended(None, &["the runner stopped during the session"]),
            true,
        ),
        ("a stop after a reading", vec![reading(true, halt())], true),
        // The ledger always has both. Each is enough.
        ("a session of unknown use", unknown, true),
        ("a figure for unknown use", vec![resolve], true),
        ("a figure entered by a person", vec![charge], true),
        ("a new block", vec![block("b1-r1")], false),
        (
            "a block begun again",
            vec![block("b1-r1"), block("b1-r1")],
            true,
        ),
        ("two blocks", vec![block("b1-r1"), block("b2-r1")], false),
        ("a reading and its start", started, false),
        (
            "a reading and its block",
            vec![read(), block("b1-r1")],
            false,
        ),
        ("a refused reading", vec![read()], true),
        (
            "a refused reading before a block",
            vec![read(), read(), block("b1-r1")],
            true,
        ),
        (
            "another stage",
            session(Kind::Grading, Some(1), None, &[]),
            true,
        ),
        ("a tool that failed its check", vec![unhealthy], true),
        ("no extra starts left", vec![exhausted], true),
    ] {
        let mut made = Made::new();
        made.attempts("b1-r1", &[("CC-0", 1, "completed")]);
        for entry in between {
            made.ledger.append(entry).unwrap();
        }
        made.attempts("b1-r1", &[("CC-L", 1, "completed")]);
        let (made, result) = made.collect(&["--stopped-early"]);
        result.unwrap();
        let text = made.rendered();
        let every = text.split("## The limit reading of every start").nth(1);
        let line = row(every.unwrap(), "| pilot-b1-r1-CC-L.a1 |");
        assert_eq!(
            line.contains("from before a pause"),
            paused,
            "{what}: {line}"
        );
        assert_eq!(
            line.contains("from an earlier session"),
            !paused,
            "{what}: {line}"
        );
    }
}

/// The estimate says that no absent-symbol question was measured.
/// A Codex reading belongs to a start only if nothing came in between.
#[test]
fn exp_cost_001_an_older_codex_reading_is_not_the_starts_own() {
    let id = "pilot-b1-r1-CX-0.a1";
    for (what, own) in [
        ("nothing", true),
        ("a block", false),
        ("a claude session", false),
        ("a resume", false),
        ("a halt", false),
    ] {
        let mut made = Made::new();
        made.codex_reading(id);
        let entry = match what {
            "a block" => Some(Entry::Block {
                runs: vec!["pilot-b1-r1-CX-0".into()],
            }),
            "a resume" => Some(Entry::Resume { why: "ok".into() }),
            // It holds figures, but calls for a stop.
            "a halt" => {
                let Some(Entry::Reading { limits, .. }) = made.ledger.entries().last() else {
                    unreachable!()
                };
                Some(Entry::Reading {
                    id: id.into(),
                    after: false,
                    credit: Some("fell".into()),
                    moved: None,
                    limits: limits.clone(),
                    halt: Some(Halt {
                        why: "a stop".into(),
                        until_unix_s: None,
                    }),
                })
            }
            _ => None,
        };
        if let Some(entry) = entry {
            made.ledger.append(entry).unwrap();
        }
        if what == "a claude session" {
            made.attempts("b1-r1", &[("CC-0", 1, "completed")]);
        }
        let (run, kind, cli) = ("pilot-b1-r1-CX-0".into(), Kind::Broad, Cli::Codex);
        let at_ms = made.now_ms;
        let start = Entry::Start {
            id: id.into(),
            run,
            kind,
            cli,
            at_ms,
        };
        let end = Entry::End {
            id: id.into(),
            class: "invalid".into(),
            tokens: Some(1),
            at_least: 0,
            estimate: 0,
            limits: Limits::default(),
            halt: None,
            problems: vec![],
        };
        made.ledger.append(start).unwrap();
        made.ledger.append(end).unwrap();
        let (made, result) = made.collect(&["--stopped-early"]);
        result.unwrap();
        let text = made.rendered();
        let every = text.split("## The limit reading of every start").nth(1);
        let line = row(every.unwrap(), &format!("| {id} |"));
        assert_eq!(line.contains("taken directly before it"), own, "{what}");
        assert_eq!(line.contains("no reading"), !own, "{what}: {line}");
    }
}

#[test]
fn exp_cost_001_the_pilots_questions_are_as_the_report_says() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let questions = zexplore_eval::schedule::questions(&corpus).unwrap();
    let pilot: Vec<_> = questions.iter().filter(|q| q.set == "pilot").collect();
    assert_eq!(pilot.len(), 4);
    let absent = zexplore_eval::schedule::Class::Absent;
    assert!(pilot.iter().all(|q| q.class != absent));
}
