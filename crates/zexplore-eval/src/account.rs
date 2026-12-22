//! Asks codex-cli how full the account's limits are, without asking a model
//! anything (EXP-COST-001).
//!
//! The call is made inside the sessions' sandbox, with the same short-lived
//! access token and proxy rules. No user configuration is loaded, and no
//! refresh token is there to be replaced.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crate::health::{Access, sandboxed};
use crate::sandbox::Mount;
use crate::session::LoginKind;
use crate::usage::Cli;
use crate::{Result, host, proxy, secrets};

const REPLY: Duration = Duration::from_secs(30);

/// The reply to `account/rateLimits/read`, and the connections it took.
pub fn rate_limits(binary: &Path, login: LoginKind) -> Result<(Value, proxy::Log)> {
    let binary = binary
        .canonicalize()
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    // Codex finds helper programs next to its bin directory.
    let package = binary
        .parent()
        .and_then(Path::parent)
        .filter(|root| binary == root.join("bin/codex"))
        .ok_or("binary must be the native bin/codex of the Codex package")?;
    let mounts = vec![Mount {
        host: package.into(),
        guest: "/opt/agent".into(),
    }];
    let mut access = Access::default();
    let hosts = vec!["chatgpt.com:443".to_string()];
    let mut redactions = secrets::Secrets::default();
    if login == LoginKind::Subscription {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        let lent = secrets::lend(Cli::Codex, Path::new(&home), 600_000)?;
        access.login = Some((".codex/auth.json", lent.file));
        access.hosts = &hosts;
        redactions = lent.secrets;
    }
    let workspace = host::TempDir::new()?;
    let mut argv = vec!["/opt/agent/bin/codex".to_string(), "app-server".into()];
    for feature in ["apps", "plugins", "hooks", "memories"] {
        argv.extend(["--disable".into(), feature.into()]);
    }
    sandboxed(workspace.path(), mounts, access, &argv, 60, converse)
        .map_err(|why| redactions.redact(&why).0)
}

fn converse(mut stdin: ChildStdin, stdout: ChildStdout) -> Result<Value> {
    let (send, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut say =
        |message: Value| writeln!(stdin, "{message}").map_err(|e| format!("app-server: {e}"));
    let client = json!({"name": "zexplore-eval", "version": env!("CARGO_PKG_VERSION")});
    say(json!({"id": 0, "method": "initialize", "params": {"clientInfo": client}}))?;
    reply(&lines, 0)?;
    say(json!({"method": "initialized"}))?;
    say(json!({"id": 1, "method": "account/rateLimits/read"}))?;
    reply(&lines, 1)
}

fn reply(lines: &Receiver<String>, id: u64) -> Result<Value> {
    loop {
        let line = lines
            .recv_timeout(REPLY)
            .map_err(|_| "app-server did not reply")?;
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["id"] != id || message.get("method").is_some() {
            continue;
        }
        if let Some(error) = message.get("error") {
            return Err(format!("app-server refused: {}", error["message"]));
        }
        return Ok(message["result"].take());
    }
}
