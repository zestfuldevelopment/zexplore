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
use zexplore::supervise::{Launch, LaunchError, MAX_REQUEST_BYTES, QueryEvent, index, query};
use zexplore_index::worktree::Scope;

const EVENT_VERSION: u32 = 1;
const DEFAULT_LAUNCH_WALL_MS: u64 = 60_000;
const DEFAULT_INDEX_WALL_MS: u64 = 600_000;
const USAGE: &str = "zexplore query [--root DIR] [--index-dir DIR] [--max-results N] [--max-wall-ms N]\nzexplore index [--root DIR] [--index-dir DIR] [--max-wall-ms N] [--max-bytes-read N]";

enum Action {
    Query,
    Index { bytes_read: Option<u64> },
}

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
    let Some((action, mut launch, launch_until)) = launch_args(args, entered) else {
        diagnostic("usage", Some(USAGE));
        return 2;
    };
    let input = match action {
        Action::Query => match read_request(launch_until) {
            Ok(input) => Some(input),
            Err(code) => {
                diagnostic(code, None);
                return 2;
            }
        },
        Action::Index { .. } => None,
    };
    if signals::install().is_err() {
        diagnostic("interrupt_handler", None);
        return 2;
    }
    launch.cancelled = Some(Arc::new(signals::interrupted));
    match action {
        Action::Query => match query(
            &input.expect("query reads stdin"),
            launch,
            launch_until,
            notify,
        ) {
            Ok(result) => terminal(
                &result,
                &result.request_id,
                result.correlation_id.as_deref(),
                result.status,
                0,
            ),
            Err(error) => launch_failure(error),
        },
        Action::Index { bytes_read } => {
            match index(launch, entered, launch_until, bytes_read, notify) {
                Ok(result) => terminal(&result, &result.request_id, None, result.status, 1),
                Err(error) => launch_failure(error),
            }
        }
    }
}

fn notify(notice: QueryEvent<'_>) {
    match notice {
        QueryEvent::Start {
            request_id,
            correlation_id,
        } => event(Event::Start {
            version: EVENT_VERSION,
            request_id,
            correlation_id,
        }),
        QueryEvent::LaunchWallLimit => diagnostic("launch_wall_limit", None),
        QueryEvent::IndexNotBuilt => diagnostic("index_not_built", None),
    }
}

fn launch_failure(error: LaunchError) -> u8 {
    let (code, exit) = match error {
        LaunchError::WorktreeRoot => ("worktree_root", 2),
        LaunchError::IndexDirectory => ("index_directory", 2),
        LaunchError::RequestId => ("request_id", 1),
    };
    diagnostic(code, None);
    exit
}

fn terminal(
    result: &impl Serialize,
    request_id: &str,
    correlation_id: Option<&str>,
    status: Status,
    partial_exit: u8,
) -> u8 {
    let written = write_line(io::stdout().lock(), result).is_ok();
    if !written {
        diagnostic("result_output", None);
    }
    event(Event::Terminal {
        version: EVENT_VERSION,
        request_id,
        correlation_id,
        status,
    });
    if !written {
        return 3;
    }
    match status {
        Status::Complete => 0,
        Status::Partial => partial_exit,
        Status::Failed | Status::Denied => 1,
        Status::Cancelled => 130,
    }
}

fn launch_args(
    mut args: impl Iterator<Item = OsString>,
    entered: Instant,
) -> Option<(Action, Launch, Instant)> {
    let is_index = match args.next()?.to_str()? {
        "query" => false,
        "index" => true,
        _ => return None,
    };
    let mut root = None;
    let mut index_dir = None;
    let mut max_results = None;
    let mut max_wall_ms = None;
    let mut bytes_read = None;
    while let Some(flag) = args.next() {
        let value = args.next()?;
        if value.is_empty() || value.as_encoded_bytes().starts_with(b"--") {
            return None;
        }
        match flag.to_str()? {
            "--root" if root.is_none() => root = Some(PathBuf::from(value)),
            "--index-dir" if index_dir.is_none() => index_dir = Some(PathBuf::from(value)),
            "--max-results" if !is_index && max_results.is_none() => {
                max_results = Some(positive(&value)?)
            }
            "--max-bytes-read" if is_index && bytes_read.is_none() => {
                bytes_read = Some(value.to_str()?.parse().ok()?)
            }
            "--max-wall-ms" if max_wall_ms.is_none() => max_wall_ms = Some(positive(&value)?),
            _ => return None,
        }
    }
    let (action, default_wall_ms) = if is_index {
        (Action::Index { bytes_read }, DEFAULT_INDEX_WALL_MS)
    } else {
        (Action::Query, DEFAULT_LAUNCH_WALL_MS)
    };
    let until = entered.checked_add(Duration::from_millis(
        max_wall_ms.unwrap_or(default_wall_ms),
    ))?;
    let launch = Launch {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        index_dir,
        grant: Scope::whole(),
        max_results,
        cancelled: None,
    };
    Some((action, launch, until))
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
