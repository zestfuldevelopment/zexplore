use std::path::Path;
use std::process::ExitCode;

use zexplore_eval::corpus::{self, Status};
use zexplore_eval::session::Class;
use zexplore_eval::usage::{self, Cli};
use zexplore_eval::{Result, session};

const HELP: &str = "\
zexplore-eval: evaluation runner

  verify <manifest.json>... [--git-dir <clone>]
      Check fixture bytes, digests and labelled identities offline.
  usage <claude|codex> <stream.jsonl> [<codex-session.jsonl>...]
      Print normalised usage from a recorded event stream. Unknown is null.
  session <config.json> --out <dir> [--go-ahead <json>]
      Run one isolated agent session. <dir> must be outside any git repository.
      A session with a login needs a recorded go-ahead.

control <claude|codex> --binary <path> --model <name> --run-id <id> --out <dir>
        --go-ahead <json>
      Run one labelled smoke session that tries to break its own isolation
      from a shell, a subagent and an MCP server. Uses a subscription login.

Exit status: 0 passed, 1 failed, 2 could not run, 3 blocked by this host.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("zexplore-eval: {e}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(args: &[String]) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["verify", rest @ ..] => verify(rest),
        #[cfg(target_os = "linux")]
        ["study", rest @ ..] => zexplore_eval::study_cli::command(rest),
        #[cfg(target_os = "linux")]
        ["report", rest @ ..] => zexplore_eval::report::command(rest),
        ["usage", cli, file, sessions @ ..] => {
            let cli = parse_cli(cli)?;
            let read =
                |file: &str| std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"));
            let sessions = sessions
                .iter()
                .map(|f| read(f))
                .collect::<Result<Vec<_>>>()?;
            let (usage, reported) = usage::parse(cli, &read(file)?, &sessions);
            print(&serde_json::json!({ "reported": reported, "usage": usage }))?;
            Ok(0)
        }
        ["session", config, "--out", out, rest @ ..] => {
            let config = session::read_config(Path::new(config))?;
            #[cfg(target_os = "linux")]
            if config.login != session::LoginKind::None {
                allow(rest, config.cli, &config.binary, &config.run_id)?;
            } else if !rest.is_empty() {
                return Err("a session without a login needs no go-ahead".into());
            }
            #[cfg(not(target_os = "linux"))]
            let _ = rest;
            let record = session::run(&config, Path::new(out))?;
            print(&record)?;
            Ok(u8::from(record.class != Class::Completed))
        }
        #[cfg(target_os = "linux")]
        [
            "control",
            cli,
            "--binary",
            binary,
            "--model",
            model,
            "--run-id",
            id,
            "--out",
            out,
            rest @ ..,
        ] => {
            let (binary, out) = (Path::new(binary), Path::new(out));
            allow(rest, parse_cli(cli)?, binary, id)?;
            let (record, failures) =
                zexplore_eval::control::run(parse_cli(cli)?, binary, model, id, out)?;
            print(&serde_json::json!({ "failures": failures, "record": record }))?;
            Ok(u8::from(
                !failures.is_empty() || record.class != Class::Completed,
            ))
        }
        #[cfg(target_os = "linux")]
        ["probe", "--mcp", script] => zexplore_eval::control::serve(script).map(|()| 0),
        #[cfg(target_os = "linux")]
        ["probe", origin, script] => {
            let script = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
            print!("{}", zexplore_eval::control::probe(origin, &script));
            Ok(0)
        }
        #[cfg(target_os = "linux")]
        ["sandbox-init", limit, channel, "--", ..] => {
            use std::os::fd::{FromRawFd, OwnedFd};
            let limit = limit.parse().map_err(|_| "bad time limit")?;
            let channel = channel.parse().map_err(|_| "bad channel")?;
            // SAFETY: the runner passed this descriptor on for this use alone.
            let channel = unsafe { OwnedFd::from_raw_fd(channel) };
            let code = zexplore_eval::sandbox::init(limit, channel, &args[4..])?;
            Ok(u8::try_from(code).unwrap_or(1))
        }
        ["score", rest @ ..] => zexplore_eval::score::command(rest),
        ["grade", rest @ ..] => zexplore_eval::grading::command(rest),
        [] | ["help" | "--help" | "-h"] => {
            println!(
                "{HELP}\n\nBlind grading (private folder, no requests sent):\n{}",
                zexplore_eval::grading::HELP
            );
            println!("\n{}", zexplore_eval::score::HELP);
            #[cfg(target_os = "linux")]
            println!("\n{}", zexplore_eval::study_cli::HELP);
            #[cfg(target_os = "linux")]
            println!("\n{}", zexplore_eval::report::HELP);
            Ok(0)
        }
        _ => Err(format!("unrecognised arguments\n\n{HELP}")),
    }
}

/// Refuses a session with a login unless a recorded go-ahead still covers it.
#[cfg(target_os = "linux")]
fn allow(rest: &[&str], cli: Cli, binary: &Path, run_id: &str) -> Result<()> {
    let path = match rest {
        [] => None,
        ["--go-ahead", path] => Some(Path::new(path)),
        _ => return Err(format!("unrecognised arguments\n\n{HELP}")),
    };
    zexplore_eval::go_ahead::use_one(path, cli, session::version(binary).as_deref(), run_id)
}

fn parse_cli(name: &str) -> Result<Cli> {
    match name {
        "claude" => Ok(Cli::Claude),
        "codex" => Ok(Cli::Codex),
        other => Err(format!("unknown CLI {other:?}")),
    }
}

fn verify(args: &[&str]) -> Result<u8> {
    let (manifests, clone) = match args {
        [manifests @ .., "--git-dir", clone] => (manifests, Some(Path::new(clone))),
        manifests => (manifests, None),
    };
    if manifests.is_empty() {
        return Err("verify needs at least one manifest".into());
    }
    let mut code = 0;
    let mut reports = Vec::new();
    for manifest in manifests {
        let report = corpus::verify(Path::new(manifest), clone)?;
        code = match (report.status, code) {
            (Status::Fail, _) | (_, 1) => 1,
            (Status::Blocked, _) => 3,
            (Status::Pass, code) => code,
        };
        reports.push(report);
    }
    print(&reports)?;
    Ok(code)
}

fn print(value: &impl serde::Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}
