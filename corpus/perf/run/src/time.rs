//! Timing. One process keeps the engine and asks it directly, so a time goes from the raw request
//! text to the complete result written as JSON, without starting a process or any transport.
use crate::request::Repository;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Known, Scope, Worktree};
use zexplore_syntax::lang::Grammar;

fn worktree(root: &Path) -> Worktree {
    Worktree {
        root: root.to_path_buf(),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    }
}

fn updater(root: &Path, index: &Path) -> Updater {
    Updater {
        worktree: worktree(root),
        index: index.to_path_buf(),
    }
}

fn engine(root: &Path, index: &Path) -> Engine {
    Engine {
        worktree: worktree(root),
        index: index.to_path_buf(),
        configuration: updater(root, index).configuration(),
    }
}

/// The answer and its time in milliseconds.
fn ask(engine: &Engine, request: &str) -> Result<(f64, String), String> {
    let start = Instant::now();
    let refused = |e| format!("the request was refused: {e:?}");
    let accepted = Request::parse(request)
        .map_err(refused)?
        .accept(&engine.worktree.grant)
        .map_err(refused)?;
    let result = engine.answer("speed".into(), accepted);
    let json = serde_json::to_string(&result).map_err(|e| e.to_string())?;
    Ok((start.elapsed().as_secs_f64() * 1000.0, json))
}

/// Builds the index where there is none, and says how long it took and how many files it read.
pub fn build(root: &Path, index: &Path) -> Result<Value, String> {
    let start = Instant::now();
    let updated = updater(root, index)
        .update(Allowed::default())
        .map_err(|e| format!("{e:?}"))?;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(json!({"build_ms": ms, "files_parsed": updated.files_parsed}))
}

/// Opening the index and answering one request, which a command pays every time.
pub fn first(root: &Path, index: &Path, repository: &Repository) -> Result<Value, String> {
    let request = repository.warmup.first().ok_or("no warm-up request")?;
    let request = request.body.to_string();
    let start = Instant::now();
    ask(&engine(root, index), &request)?;
    Ok(json!({"open_and_first_ms": start.elapsed().as_secs_f64() * 1000.0}))
}

/// Reads every file once, asks the warm-up requests and then the timed ones, in the order of the
/// list, and writes `id <tab> ms <tab> answer` for each timed one.
pub fn run(root: &Path, index: &Path, repository: &Repository, out: &Path) -> Result<(), String> {
    let engine = engine(root, index);
    let listed = engine.worktree.check(None, &mut Known::default());
    listed.map_err(|e| format!("{e:?}"))?;
    for request in &repository.warmup {
        ask(&engine, &request.body.to_string())?;
    }
    let failed = |e: std::io::Error| format!("{}: {e}", out.display());
    let mut lines = std::io::BufWriter::new(std::fs::File::create_new(out).map_err(failed)?);
    for request in &repository.timed {
        let (ms, json) = ask(&engine, &request.body.to_string())?;
        writeln!(lines, "{}\t{ms:.2}\t{json}", request.id).map_err(failed)?;
    }
    lines.flush().map_err(failed)
}

/// The load of the host, in its own words. Windows has no load average, so there it is how busy
/// the processors are.
pub fn load() -> String {
    let said = |program: &str, args: &[&str]| {
        let out = std::process::Command::new(program).args(args).output();
        let out = out.ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let found = if cfg!(target_os = "linux") {
        let all = std::fs::read_to_string("/proc/loadavg").ok();
        all.map(|all| {
            let three: Vec<&str> = all.split_whitespace().take(3).collect();
            format!("load {}", three.join(" "))
        })
    } else if cfg!(target_os = "macos") {
        said("sysctl", &["-n", "vm.loadavg"]).map(|load| format!("load {load}"))
    } else {
        let script = "(Get-CimInstance Win32_Processor).LoadPercentage";
        said("powershell", &["-NoProfile", "-Command", script])
            .map(|busy| format!("processors {busy}% busy"))
    };
    found.unwrap_or_else(|| "unknown".into())
}

/// Whether two names that differ only in case are two files where the index is.
fn is_case_sensitive(folder: &Path) -> Result<bool, String> {
    let probe: PathBuf = folder.join("case-probe");
    std::fs::write(&probe, "").map_err(|e| format!("{}: {e}", probe.display()))?;
    let other = folder.join("CASE-PROBE").exists();
    std::fs::remove_file(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
    Ok(!other)
}

/// What has to be known about the build and the host to read a figure.
pub fn facts(index: &Path) -> Result<Value, String> {
    let parsers = [Grammar::Rust, Grammar::TypeScript, Grammar::Python].map(|g| {
        let parser = g.producer();
        format!("{} {}", parser.name, parser.version)
    });
    Ok(json!({
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpus": std::thread::available_parallelism().map_or(0, |n| n.get()),
        "case_sensitive": is_case_sensitive(index)?,
        "rules": zexplore_index::RULES,
        "parsers": parsers,
    }))
}
