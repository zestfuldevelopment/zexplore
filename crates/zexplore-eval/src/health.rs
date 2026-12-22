//! Shows that an arm's added tool answers about this repository, in the same
//! sandbox and mounts the session will use (EXP-COV-001).
//!
//! A server that starts is not enough: an empty index still answers, and some
//! replies repeat the words of the query. The reply has to hold a line of the
//! source.
#![cfg(target_os = "linux")]

use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::arms::{Probe, Query};
use crate::corpus::{Manifest, Role};
use crate::sandbox::{Mount, Sandbox};
use crate::{Result, host, proxy};

/// A definition in the source, which a working tool can find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub line: String,
    pub name: String,
}

/// A server that takes longer than this to start would miss the CLI's own
/// limit for connecting to it.
const STARTUP: Duration = Duration::from_secs(25);
const REPLY: Duration = Duration::from_secs(60);

/// What the tool said about itself. Its instructions are the guidance the
/// protocol has the run record keep.
#[derive(Debug, Clone, Serialize)]
pub struct Health {
    pub server_version: Option<String>,
    pub instructions: Option<String>,
    pub tools: Value,
    pub probed: String,
    pub startup_ms: u64,
}

/// Up to three definitions whose names occur once, from files outside tests
/// where there are any.
pub fn candidates(manifest: &Manifest, workspace: &Path) -> Vec<Candidate> {
    let mut files: Vec<_> = manifest
        .files
        .iter()
        .filter(|f| matches!(f.role, Role::Source))
        .map(|f| f.path.as_str())
        .collect();
    files.sort_by_key(|p| (p.contains("test"), *p));
    let mut found: BTreeMap<String, (usize, Candidate)> = BTreeMap::new();
    let mut twice = std::collections::BTreeSet::new();
    let mut order = 0;
    for path in files {
        let Ok(text) = std::fs::read_to_string(workspace.join(path)) else {
            continue;
        };
        for line in text.lines().map(str::trim) {
            let Some(name) = defines(line) else { continue };
            let candidate = Candidate {
                line: line.into(),
                name: name.into(),
            };
            if found.insert(name.into(), (order, candidate)).is_some() {
                twice.insert(name.to_string());
            }
            order += 1;
        }
    }
    let mut unique: Vec<_> = found
        .into_iter()
        .filter(|(name, _)| !twice.contains(name))
        .map(|(_, found)| found)
        .collect();
    unique.sort_by_key(|(order, _)| *order);
    unique.into_iter().take(3).map(|(_, c)| c).collect()
}

/// The name a line defines, for a Rust, TypeScript or Python function.
fn defines(line: &str) -> Option<&str> {
    let mut rest = line;
    for prefix in ["export ", "default ", "pub ", "async "] {
        rest = rest.strip_prefix(prefix).unwrap_or(rest);
    }
    let rest = ["fn ", "function ", "def "]
        .iter()
        .find_map(|word| rest.strip_prefix(word))?;
    let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_')?;
    let name = &rest[..end];
    (name.len() >= 8 && line.len() <= 200 && !rest[end..].is_empty()).then_some(name)
}

/// What a sandboxed command may see and reach.
#[derive(Default)]
pub struct Access<'a> {
    pub writable: bool,
    pub env: &'a [(&'a str, &'a str)],
    /// Hosts the command itself may reach. None by default.
    pub hosts: &'a [String],
    pub login: Option<(&'static str, Vec<u8>)>,
}

/// Runs `argv` in the sessions' sandbox and hands its pipes to `talk`. Gives
/// its answer with the connections the command made.
pub fn sandboxed<T>(
    workspace: &Path,
    mounts: Vec<Mount>,
    access: Access,
    argv: &[String],
    limit_secs: u64,
    talk: impl FnOnce(ChildStdin, ChildStdout) -> Result<T>,
) -> Result<(T, proxy::Log)> {
    let run_dir = host::TempDir::new()?;
    let (ours, theirs) = proxy::channel()?;
    let gate = proxy::Proxy::start(ours, access.hosts);
    let (mut command, inherited) = Sandbox {
        workspace,
        writable: access.writable,
        sessions: None,
        run_dir: run_dir.path(),
        channel: theirs,
        mounts,
        login: access.login,
        env: access
            .env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
    .command(argv, limit_secs)?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start bubblewrap: {e}"))?;
    drop(inherited);
    let mut errors = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = errors.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let result = talk(stdin, stdout);
    // The sandbox's process namespace dies with bwrap.
    let _ = child.kill();
    let _ = child.wait();
    let log = gate.finish();
    let errors = errors.join().unwrap_or_default();
    result.map(|value| (value, log.clone())).map_err(|why| {
        let why = if log.denied.is_empty() {
            why
        } else {
            let hosts: Vec<_> = log.denied.keys().collect();
            format!("{why} (refused connections to {hosts:?})")
        };
        let last: Vec<_> = errors.lines().rev().take(3).collect();
        if last.is_empty() {
            why
        } else {
            let last: Vec<_> = last.into_iter().rev().collect();
            format!("{why}: {}", last.join(" / "))
        }
    })
}

/// Waits for `argv` to finish and requires that it succeeded.
pub fn build(
    workspace: &Path,
    mounts: Vec<Mount>,
    env: &[(&str, &str)],
    argv: &[String],
    limit_secs: u64,
) -> Result<()> {
    // The shell reports the status, as the sandbox's own is not passed up here.
    let mut wrapped: Vec<String> = ["/bin/sh", "-c", "\"$@\" >&2; echo \"status $?\"", "sh"]
        .map(String::from)
        .into();
    wrapped.extend_from_slice(argv);
    let access = Access {
        writable: true,
        env,
        ..Access::default()
    };
    sandboxed(
        workspace,
        mounts,
        access,
        &wrapped,
        limit_secs,
        |stdin, stdout| {
            drop(stdin);
            let mut text = String::new();
            BufReader::new(stdout)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            match text.trim() {
                "status 0" => Ok(()),
                other => Err(format!("the index command ended with {other:?}")),
            }
        },
    )
    .map(|((), _)| ())
}

/// Starts the server as the session will, and asks it for one of `candidates`.
pub fn check(
    workspace: &Path,
    mounts: Vec<Mount>,
    argv: &[String],
    probe: &Probe,
    version: Option<&str>,
    candidates: &[Candidate],
) -> Result<Health> {
    if candidates.is_empty() {
        return Err("the repository has no definition to probe for".into());
    }
    sandboxed(
        workspace,
        mounts,
        Access::default(),
        argv,
        300,
        |stdin, stdout| converse(stdin, stdout, probe, version, candidates),
    )
    .map(|(health, _)| health)
}

fn converse(
    mut stdin: ChildStdin,
    stdout: ChildStdout,
    probe: &Probe,
    version: Option<&str>,
    candidates: &[Candidate],
) -> Result<Health> {
    let (send, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut ask = |id: u64, method: &str, params: Value, within| -> Result<Value> {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(stdin, "{request}").map_err(|e| format!("{method}: {e}"))?;
        if method == "initialize" {
            let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
            let reply = receive(&lines, id, method, within)?;
            writeln!(stdin, "{ready}").map_err(|e| format!("{method}: {e}"))?;
            return Ok(reply);
        }
        receive(&lines, id, method, within)
    };
    let started = Instant::now();
    let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "claude-code", "version": "2.1.356"}});
    let server = ask(1, "initialize", hello, STARTUP)?;
    let startup_ms = started.elapsed().as_millis() as u64;
    let server_version = server["serverInfo"]["version"].as_str().map(String::from);
    if let Some(wanted) = version.filter(|v| server_version.as_deref() != Some(v)) {
        return Err(format!(
            "the tool is version {server_version:?} and the arm pins {wanted}"
        ));
    }
    let tools = ask(2, "tools/list", json!({}), REPLY)?["tools"].clone();
    if !tools
        .as_array()
        .is_some_and(|t| t.iter().any(|t| t["name"] == probe.tool.as_str()))
    {
        return Err(format!("the server does not offer {}", probe.tool));
    }
    for (n, candidate) in candidates.iter().enumerate() {
        let value = match probe.send {
            Query::Line => &candidate.line,
            Query::Name => &candidate.name,
        };
        let call = json!({"name": probe.tool, "arguments": {probe.argument.as_str(): value}});
        let reply = ask(3 + n as u64, "tools/call", call, REPLY)?;
        if answers(&reply, &candidate.line) {
            return Ok(Health {
                server_version,
                instructions: server["instructions"].as_str().map(String::from),
                tools,
                probed: candidate.name.clone(),
                startup_ms,
            });
        }
    }
    let names: Vec<_> = candidates.iter().map(|c| c.name.as_str()).collect();
    Err(format!(
        "{} did not return the source of {}",
        probe.tool,
        names.join(" or ")
    ))
}

fn receive(lines: &Receiver<String>, id: u64, method: &str, within: Duration) -> Result<Value> {
    let until = Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let line = lines
            .recv_timeout(left)
            .map_err(|_| format!("no reply to {method}"))?;
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["id"] != id || message.get("method").is_some() {
            continue;
        }
        if let Some(error) = message.get("error") {
            return Err(format!("{method} failed: {}", error["message"]));
        }
        return Ok(message["result"].take());
    }
}

/// Whether a tool result holds `line` of the source and is not an error.
fn answers(result: &Value, line: &str) -> bool {
    let text: String = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect();
    result["isError"] != true && !text.contains("Not in the index") && text.contains(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cov_001_only_a_reply_holding_the_source_line_counts() {
        let line = "fn search_parallel(args: &Args) -> bool {";
        let reply = |text: &str, failed: bool| json!({"content": [{"type": "text", "text": text}], "isError": failed});
        assert!(answers(&reply(&format!("12\t{line}"), false), line));
        assert!(!answers(&reply(&format!("12\t{line}"), true), line));
        assert!(!answers(
            &reply("Not in the index: search_parallel", false),
            line
        ));
        assert!(!answers(
            &reply("0 results for search_parallel", false),
            line
        ));
        assert_eq!(defines(line), Some("search_parallel"));
        assert_eq!(
            defines("export async function loadConfig(path) {"),
            Some("loadConfig")
        );
        assert_eq!(defines("def reads_nothing(self):"), Some("reads_nothing"));
        for short_or_not in [
            "fn main() {",
            "let function_name = 1;",
            "// def commented_out():",
        ] {
            assert_eq!(defines(short_or_not), None, "{short_or_not}");
        }
    }
}
