mod signals;

use serde::Serialize;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use zexplore::result::Status;
use zexplore::supervise::{Launch, LaunchError, MAX_REQUEST_BYTES, QueryEvent, query};
use zexplore_index::worktree::Scope;

const EVENT_VERSION: u32 = 1;
const DEFAULT_LAUNCH_WALL_MS: u64 = 60_000;
const USAGE: &str =
    "zexplore query [--root DIR] [--index-dir DIR] [--max-results N] [--max-wall-ms N]";

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event<'a> {
    Start {
        version: u32,
        request_id: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        correlation_id: Option<&'a str>,
    },
    Terminal {
        version: u32,
        request_id: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        correlation_id: Option<&'a str>,
        status: Status,
    },
    Diagnostic {
        version: u32,
        code: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<&'static str>,
    },
}

fn main() -> ExitCode {
    let entered = Instant::now();
    std::panic::set_hook(Box::new(|_| diagnostic("internal_error", None)));
    ExitCode::from(run(std::env::args_os().skip(1), entered))
}

fn run(args: impl Iterator<Item = OsString>, entered: Instant) -> u8 {
    let Some((mut launch, launch_until)) = launch_args(args, entered) else {
        diagnostic("usage", Some(USAGE));
        return 2;
    };
    let input = match read_request(launch_until) {
        Ok(input) => input,
        Err(code) => {
            diagnostic(code, None);
            return 2;
        }
    };
    if signals::install().is_err() {
        diagnostic("interrupt_handler", None);
        return 2;
    }
    launch.cancelled = Some(Arc::new(signals::interrupted));
    let result = match query(&input, launch, launch_until, |notice| match notice {
        QueryEvent::Start {
            request_id,
            correlation_id,
        } => {
            event(Event::Start {
                version: EVENT_VERSION,
                request_id,
                correlation_id,
            });
        }
        QueryEvent::LaunchWallLimit => diagnostic("launch_wall_limit", None),
        QueryEvent::IndexNotBuilt => diagnostic("index_not_built", None),
    }) {
        Ok(result) => result,
        Err(LaunchError::WorktreeRoot) => {
            diagnostic("worktree_root", None);
            return 2;
        }
        Err(LaunchError::IndexDirectory) => {
            diagnostic("index_directory", None);
            return 2;
        }
        Err(LaunchError::RequestId) => {
            diagnostic("request_id", None);
            return 1;
        }
    };
    let written = write_line(io::stdout().lock(), &result).is_ok();
    if !written {
        diagnostic("result_output", None);
    }
    event(Event::Terminal {
        version: EVENT_VERSION,
        request_id: &result.request_id,
        correlation_id: result.correlation_id.as_deref(),
        status: result.status,
    });
    if !written {
        return 3;
    }
    match result.status {
        Status::Complete | Status::Partial => 0,
        Status::Failed | Status::Denied => 1,
        Status::Cancelled => 130,
    }
}

fn launch_args(
    mut args: impl Iterator<Item = OsString>,
    entered: Instant,
) -> Option<(Launch, Instant)> {
    if args.next()?.as_os_str() != "query" {
        return None;
    }
    let mut root = None;
    let mut index_dir = None;
    let mut max_results = None;
    let mut max_wall_ms = None;
    while let Some(flag) = args.next() {
        let value = args.next()?;
        if value.is_empty() || value.as_encoded_bytes().starts_with(b"--") {
            return None;
        }
        match flag.to_str()? {
            "--root" if root.is_none() => root = Some(PathBuf::from(value)),
            "--index-dir" if index_dir.is_none() => index_dir = Some(PathBuf::from(value)),
            "--max-results" if max_results.is_none() => max_results = Some(positive(&value)?),
            "--max-wall-ms" if max_wall_ms.is_none() => max_wall_ms = Some(positive(&value)?),
            _ => return None,
        }
    }
    let wall_ms = max_wall_ms.unwrap_or(DEFAULT_LAUNCH_WALL_MS);
    let until = entered.checked_add(Duration::from_millis(wall_ms))?;
    let launch = Launch {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        index_dir,
        grant: Scope::whole(),
        max_results,
        cancelled: None,
    };
    Some((launch, until))
}

fn read_request(until: Instant) -> Result<Vec<u8>, &'static str> {
    let (send, receive) = mpsc::sync_channel(1);
    // The process can exit while the stdin thread is blocked. This keeps an open pipe
    // from preventing the transport from writing its diagnostic.
    std::thread::Builder::new()
        .spawn(move || {
            let mut input = Vec::new();
            let result = io::stdin()
                .take(MAX_REQUEST_BYTES as u64 + 1)
                .read_to_end(&mut input)
                .map(|_| input);
            let _ = send.send((Instant::now(), result));
        })
        .map_err(|_| "request_input")?;
    match receive.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok((finished, _)) if finished >= until => Err("request_input_timeout"),
        Ok((_, result)) => result.map_err(|_| "request_input"),
        Err(RecvTimeoutError::Timeout) => Err("request_input_timeout"),
        Err(RecvTimeoutError::Disconnected) => Err("request_input"),
    }
}

fn positive(value: &std::ffi::OsStr) -> Option<u64> {
    value.to_str()?.parse().ok().filter(|&n| n > 0)
}

fn write_line(mut output: impl Write, json: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut output, json)?;
    output.write_all(b"\n")?;
    output.flush()
}

fn event(record: Event<'_>) {
    let _ = write_line(io::stderr().lock(), &record);
}

fn diagnostic(code: &'static str, usage: Option<&'static str>) {
    event(Event::Diagnostic {
        version: EVENT_VERSION,
        code,
        usage,
    });
}
