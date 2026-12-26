use serde::Serialize;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use zexplore::result::Status;
use zexplore::supervise::{Launch, LaunchError, MAX_REQUEST_BYTES, query};
use zexplore_index::worktree::Scope;

const EVENT_VERSION: u32 = 1;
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
    std::panic::set_hook(Box::new(|_| diagnostic("internal_error", None)));
    ExitCode::from(run(std::env::args_os().skip(1)))
}

fn run(args: impl Iterator<Item = OsString>) -> u8 {
    let Some(launch) = launch_args(args) else {
        diagnostic("usage", Some(USAGE));
        return 2;
    };
    let mut input = Vec::new();
    if io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .is_err()
    {
        diagnostic("request_input", None);
        return 2;
    }

    let result = match query(&input, launch, |request_id, correlation_id| {
        event(Event::Start {
            version: EVENT_VERSION,
            request_id,
            correlation_id,
        });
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

fn launch_args(mut args: impl Iterator<Item = OsString>) -> Option<Launch> {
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
    Some(Launch {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        index_dir,
        grant: Scope::whole(),
        max_results,
        max_wall_ms,
    })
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
