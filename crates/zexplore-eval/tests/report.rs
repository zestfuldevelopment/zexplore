//! The usage report over a made-up study: the numbers it gives, and the
//! records it refuses (EXP-COST-001, EXP-EVAL-001). No session is started.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::{Command, Output};

use zexplore_eval::arms::{self, Arm};
use zexplore_eval::digest;
use zexplore_eval::host::TempDir;
use zexplore_eval::ledger::{Entry, Halt, Kind, Ledger};
use zexplore_eval::limits::Limits;
use zexplore_eval::usage::Cli;

const COMMIT: &str = "1111111";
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

struct Made {
    dir: TempDir,
    ledger: Ledger,
    weekly: f64,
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
            "tree_sha256": tree(), "class": class, "started_unix_ms": 1_797_975_853_457_u64,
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
            {"seven_day": {"utilization": self.weekly, "resetsAt": 1000}}}});
        std::fs::write(at.join("stdout.jsonl"), format!("{stream}\n")).unwrap();
        for entry in [
            Entry::Start {
                id: id.into(),
                run: run.into(),
                kind,
                cli: arm.cli,
                at_ms: 0,
            },
            Entry::End {
                id: id.into(),
                class: class.into(),
                tokens: Some(input + 1000),
                at_least: 0,
                estimate: 0,
                limits: Limits::default(),
                halt: None,
                problems: match class {
                    "completed" => vec![],
                    _ => vec!["could not open /home/someone/x: gone".into()],
                },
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
        } = self;
        // The ledger is locked while it is open.
        drop(ledger);
        let ledger = Ledger::open(TempDir::new().unwrap().path(), false).unwrap();
        let made = Self {
            dir,
            ledger,
            weekly,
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
        })
        .unwrap();
    let (made, text) = made.graded(|_| {});
    let text = text.unwrap();

    // Questions used 101, 201, 601 and 51 thousand tokens, twice each.
    let used = row(&text, "| CC-0 | 8 |");
    assert!(used.contains("| 151,000 (51,000 to 601,000) |"), "{used}");
    assert!(used.contains("| 150,000 (50,000 to 600,000) |"), "{used}");
    // 48 broad at 101 to 601 thousand, with a mean of 301, and 24 at 51.
    let estimate = row(&text, "| CC-0 | 6.1");
    assert_eq!(
        estimate,
        "| CC-0 | 6.1 million | 15.7 million | 30.1 million |"
    );
    // 32 answers cost 1000 tokens each to grade.
    assert!(row(&text, "| Grading").contains("| 0.3 million | 0.3 million | 0.3 million |"));
    assert!(row(&text, "| **Total**").contains("| 24.6 million | 63.0 million | 120.6 million |"));
    assert!(row(&text, "| Repeats").contains("| 0.0 million |"));
    assert!(text.contains("has 3 broad and 1 narrow"));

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
    assert!(row(&text, "| CX-0 | 6.1").contains("6.1 million or more"));
    // One run of CC-L is unknown, so the arm is, and so is the total.
    assert!(row(&text, "| CC-L | 8 |").contains("; 1 unknown"));
    assert!(text.contains("| CC-L | unknown | unknown | unknown |"));
    assert!(text.contains("There is no total"));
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

/// The estimate says that no absent-symbol question was measured.
#[test]
fn exp_cost_001_the_pilots_questions_are_as_the_report_says() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let questions = zexplore_eval::schedule::questions(&corpus).unwrap();
    let pilot: Vec<_> = questions.iter().filter(|q| q.set == "pilot").collect();
    assert_eq!(pilot.len(), 4);
    let absent = zexplore_eval::schedule::Class::Absent;
    assert!(pilot.iter().all(|q| q.class != absent));
}
