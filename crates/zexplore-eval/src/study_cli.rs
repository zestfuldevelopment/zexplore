//! The `study` command.
#![cfg(target_os = "linux")]

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

use crate::freeze;
use crate::grading::Folder;
use crate::grading::run::Progress;
use crate::ledger::{Charge, Entry, Ledger};
use crate::schedule::{self, Stage};
use crate::select::{self, Grade, Repository};
use crate::send::{Request, Sender};
use crate::session::LoginKind;
use crate::study::{ControlUse, Outcome, Runner, Study};
use crate::{Result, account, limits, secrets};

pub const HELP: &str = "\
  study plan <study.json> <screen|pilot>
      Print the stage's runs in order. Starts nothing.
  study init <study.json> <dir>
      Start the ledger, so that earlier use can be charged to it.
  study run <study.json> <dir> <screen|pilot>
      Make the stage's remaining runs, until done or stopped by a limit.
      A block that was cut off is made again from its first run.
      <dir> holds the one ledger of the screen, the pilot and their grading.
  study status <study.json> <dir> <screen|pilot>
  study freeze <study.json>
      Print the digest of the corpus and instructions, for corpus_sha256.
  study limits <study.json>
      Read Codex's limits without a model request, and print no account detail.
  study send <study.json> <dir> <request.json>
      Send one request with no tools or files, as grading does.
  study grade <study.json> <dir> <grading dir>
      Send what `grade prepare` froze and has not been sent, within the limits.
  study select <study.json> <dir> <grades.json>
      Apply the protocol's replacement rule to the screen's grade report.
  study resolve <dir> <attempt> <tokens> <why>
      Record the use of a session whose use is unknown.
  study charge <dir> <id> <tokens> <why> [grading|estimate|other]
      Record use outside the runner. `grading` is for an agent's review of the
      grades, which the usage report adds to what grading costs. `estimate` is
      for responses that Codex lost in an isolation control.
  study charge-control <dir> <control report> [<tokens>]
      Record what an isolation control used, passed or not, from its report.
      <tokens> is only for a report that does not say all of it.
  study resume <dir> <why>
      Lift a pause that needs a person.";

/// Exit status 1 when a stage stopped before it was complete.
pub fn command(args: &[&str]) -> Result<u8> {
    match args {
        ["plan", study, stage] => {
            let study = Study::read(Path::new(study))?;
            let stage = Stage::parse(stage)?;
            let questions = schedule::questions(&study.corpus)?;
            print(&schedule::plan(stage, &questions, study.seed)?)
        }
        ["init", study, dir] => {
            Runner::open(Path::new(study), Path::new(dir))?;
            Ok(0)
        }
        ["run", study, dir, stage] => {
            // Refused before anything is opened.
            let stage = Stage::parse(stage)?;
            let mut runner = Runner::open(Path::new(study), Path::new(dir))?;
            let outcome = runner.run(stage, |line| eprintln!("{line}"))?;
            print(&json!({ "end": outcome, "status": runner.status(stage)? }))?;
            Ok(u8::from(matches!(outcome, Outcome::Stopped { .. })))
        }
        ["status", study, dir, stage] => {
            let stage = Stage::parse(stage)?;
            let runner = Runner::open(Path::new(study), Path::new(dir))?;
            print(&runner.status(stage)?)
        }
        ["freeze", study] => {
            let study = Study::read(Path::new(study))?;
            let frozen = freeze::frozen(&study.corpus)?;
            let files = freeze::INSTRUCTIONS.map(|(path, _)| path);
            print(&json!({ "corpus_sha256": frozen.corpus_sha256, "instructions": files }))
        }
        ["limits", study] => limits_now(&Study::read(Path::new(study))?),
        ["send", study, dir, request] => {
            let at = |e: &dyn std::fmt::Display| format!("{request}: {e}");
            let bytes = std::fs::read(request).map_err(|e| at(&e))?;
            let request: Request = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
            let mut runner = Runner::open(Path::new(study), Path::new(dir))?;
            match runner.send(&request) {
                Ok(reply) => print(&json!({ "answer": reply.answer, "tokens": reply.tokens })),
                Err(stop) => {
                    print(&json!({ "stopped": stop.to_string() }))?;
                    Ok(1)
                }
            }
        }
        ["grade", study, dir, folder] => {
            let mut runner = Runner::open(Path::new(study), Path::new(dir))?;
            let progress = Folder::open(Path::new(folder)).run(&mut runner)?;
            let (code, said) = match progress {
                Progress::Done(_) => (0, json!({ "graded": "done" })),
                Progress::Stopped(why) => (1, json!({ "graded": "stopped", "why": why })),
                Progress::Refused(scores) => {
                    (1, json!({ "graded": "refused", "planted_right": scores }))
                }
            };
            print(&said)?;
            Ok(code)
        }
        ["select", study, dir, grades] => selection(Path::new(study), Path::new(dir), grades),
        ["resolve", dir, id, tokens, why] => {
            let mut ledger = Ledger::existing(Path::new(dir))?;
            if !ledger.unknown().contains_key(id) {
                return Err(format!("the use of {id} is not unknown"));
            }
            let at_least = ledger.unknown()[id];
            let tokens = number(tokens)?;
            if tokens < at_least {
                return Err(format!("{id} used at least {at_least}"));
            }
            record(
                &mut ledger,
                Entry::Resolve {
                    id: (*id).into(),
                    tokens,
                    why: (*why).into(),
                },
            )
        }
        ["charge", dir, id, tokens, why, of @ ..] => {
            let kind = match of {
                [] => None,
                ["grading"] => Some(Charge::Grading),
                ["estimate"] => Some(Charge::Estimate),
                ["other"] => Some(Charge::Other),
                _ => return Err(format!("{of:?} is no kind of charge\n\n{HELP}")),
            };
            charge(dir, id, number(tokens)?, why, kind)
        }
        ["charge-control", dir, report, given @ ..] => {
            let control = ControlUse::read(Path::new(report))?;
            let tokens = match (control.tokens, given) {
                (Some(tokens), []) => tokens,
                (Some(tokens), _) => {
                    return Err(format!(
                        "{report} says that it used {tokens}: give no figure"
                    ));
                }
                (None, [tokens]) => number(tokens)?,
                (None, _) => {
                    return Err(format!(
                        "{report} does not say all that it used: give the tokens, at least {}",
                        control.at_least
                    ));
                }
            };
            if tokens < control.at_least {
                return Err(format!("{report} used at least {}", control.at_least));
            }
            let why = format!("isolation control {}", control.run_id);
            charge(dir, &control.id, tokens, &why, Some(Charge::Other))
        }
        ["resume", dir, why] => {
            let mut ledger = Ledger::existing(Path::new(dir))?;
            record(&mut ledger, Entry::Resume { why: (*why).into() })
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    }
}

/// Records use from outside the runner, once for each `id`.
fn charge(dir: &str, id: &str, tokens: u64, why: &str, kind: Option<Charge>) -> Result<u8> {
    let mut ledger = Ledger::existing(Path::new(dir))?;
    let seen = |e: &Entry| matches!(e, Entry::External { id: seen, .. } if seen == id);
    if ledger.entries().iter().any(seen) {
        return Err(format!("{id} is already charged"));
    }
    if tokens == 0 {
        return Err(format!("{id}: unknown use is not zero, so give a figure"));
    }
    let started = |e: &Entry| matches!(e, Entry::Start { .. });
    if kind == Some(Charge::Grading) && !ledger.entries().iter().any(started) {
        return Err(format!(
            "{id}: no session has started, so there is nothing to grade"
        ));
    }
    let entry = Entry::External {
        id: id.into(),
        tokens,
        why: why.into(),
        kind,
    };
    record(&mut ledger, entry)
}

/// What a reading holds, without the account's id, plan or balance.
fn limits_now(study: &Study) -> Result<u8> {
    let (reply, log) = account::rate_limits(&study.codex, study.login)?;
    let (read, refusal) = limits::account(&reply, secrets::now_ms() / 1000);
    let windows: Vec<_> = limits::snapshots(&reply)
        .into_iter()
        .flat_map(|snapshot| {
            ["primary", "secondary"].map(|name| {
                let window = &snapshot[name];
                json!({"limit": snapshot["limitId"], "window": name,
                    "used_percent": window["usedPercent"], "resets_at": window["resetsAt"],
                    "minutes": window["windowDurationMins"]})
            })
        })
        .filter(|w| !w["used_percent"].is_null())
        .collect();
    // The single view repeats one of the views by id.
    let mut once: Vec<Value> = Vec::new();
    for window in windows {
        if !once.contains(&window) {
            once.push(window);
        }
    }
    print(&json!({
        "windows": once,
        "ordinary_usage_allowed": reply["ordinaryUsageAllowed"],
        "credit_balance_reported": read.credits.is_some(),
        "connections": log.allowed,
        "refused_connections": log.denied,
        "nothing_may_start": refusal,
    }))?;
    Ok(u8::from(refusal.is_some()))
}

fn selection(study: &Path, dir: &Path, grades: &str) -> Result<u8> {
    let study = Study::read(study)?;
    let corpus_sha256 = study
        .corpus_sha256
        .as_deref()
        .ok_or("the study has no corpus_sha256")?;
    let questions = schedule::questions(&study.corpus)?;
    let read = |path: &Path| -> Result<Value> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let bytes = std::fs::read(path).map_err(|e| at(&e))?;
        serde_json::from_slice(&bytes).map_err(|e| at(&e))
    };
    let graded = read(Path::new(grades))?;
    if graded["check"]["regrade"] != false {
        return Err(format!(
            "{grades}: it does not say that the 10% check passed, so it holds no grades"
        ));
    }
    // The report has to be of this study's own screen. A report of a
    // rehearsal must not choose the real questions.
    let label = if study.login == LoginKind::None {
        "smoke"
    } else {
        "pilot"
    };
    for (field, expected) in [
        ("label", json!(label)),
        ("protocol_commit", json!(study.protocol_commit)),
        ("corpus_sha256", json!(corpus_sha256)),
        ("selection_sha256", Value::Null),
    ] {
        if graded["stage"] != "screen" || graded["frozen"].get(field) != Some(&expected) {
            return Err(format!(
                "{grades}: it is not a report of this study's screen: see frozen.{field}"
            ));
        }
    }
    let grades =
        Vec::<Grade>::deserialize(&graded["runs"]).map_err(|e| format!("{grades}: {e}"))?;
    let listed = read(&study.corpus.join("repos/selection.json"))?;
    let mut repositories = BTreeMap::new();
    for repository in listed["repositories"].as_array().into_iter().flatten() {
        let (Some(id), Some(language), Some(well_known)) = (
            repository["id"].as_str(),
            repository["primary_language"].as_str(),
            repository["well_known"].as_bool(),
        ) else {
            return Err("repos/selection.json is missing a field".into());
        };
        let described = Repository {
            language: language.into(),
            well_known,
        };
        repositories.insert(id.to_string(), described);
    }
    let selection = select::select(&questions, &repositories, &grades, corpus_sha256)?;
    let report = select::Report {
        selection_sha256: selection.sha256(),
        selection,
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("selection.json");
    let text = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    print(&report)
}

fn record(ledger: &mut Ledger, entry: Entry) -> Result<u8> {
    ledger.append(entry)?;
    print(&json!({ "tokens_used": ledger.tokens(), "runs_started": ledger.runs_started() }))
}

fn number(text: &str) -> Result<u64> {
    text.parse()
        .map_err(|_| format!("{text:?} is not a number of tokens"))
}

fn print(value: &impl serde::Serialize) -> Result<u8> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    println!("{text}");
    Ok(0)
}
