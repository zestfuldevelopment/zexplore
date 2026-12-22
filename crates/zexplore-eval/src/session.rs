//! Runs one headless agent session and records derived metrics.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::usage::{Cli, Reported, Usage};
use crate::{Result, host};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// Proves the driver works. Never a result.
    Smoke,
    /// Sizes the study. Never a result.
    Pilot,
    Measured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginKind {
    Subscription,
    /// No login and no network. For test doubles.
    None,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub label: Label,
    /// Commit of the merged protocol. Required for a measured run.
    pub protocol_commit: Option<String>,
    /// Names the output directory.
    pub run_id: String,
    pub cli: Cli,
    /// Native executable of the CLI, not a script wrapper.
    pub binary: PathBuf,
    pub model: String,
    pub effort: String,
    pub prompt: String,
    /// Claude Code built-in tools. Codex has no such list.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Codex's own shell sandbox: read-only or workspace-write.
    pub codex_sandbox: Option<String>,
    pub subagents: bool,
    /// Whether the agent may change its copy of the source.
    pub writable: bool,
    /// The CLI is interrupted at this time and stopped 15 seconds later.
    pub timeout_secs: u64,
    pub manifest: PathBuf,
    pub git_dir: Option<PathBuf>,
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, McpServer>,
    /// Extra read-only mounts, such as the tool under test.
    #[serde(default)]
    pub mounts: Vec<MountConfig>,
    /// Text that must not appear in the transcript, by name: the corpus
    /// canary, or the name of another arm's tool.
    #[serde(default)]
    pub forbidden: BTreeMap<String, String>,
    pub login: LoginKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    /// Path inside the sandbox.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountConfig {
    pub host: PathBuf,
    /// Below /opt/tools.
    pub guest: String,
}

/// Safe to publish: no prompt, transcript, credential or host path.
#[derive(Debug, Serialize)]
pub struct Record {
    pub schema_version: u32,
    pub label: Label,
    pub protocol_commit: Option<String>,
    pub run_id: String,
    pub cli: Cli,
    pub cli_version: Option<String>,
    pub cli_sha256: Option<String>,
    pub requested: Requested,
    pub corpus: String,
    pub tree_sha256: Option<String>,
    pub tree_sha256_after: Option<String>,
    pub isolation: Isolation,
    pub host: Option<host::Host>,
    pub started_unix_ms: u64,
    pub wall_ms: Option<u64>,
    pub first_output_ms: Option<u64>,
    pub exit: Exit,
    pub reported: Reported,
    pub observed: Observed,
    pub usage: Usage,
    /// Times each forbidden text appeared, by name.
    pub forbidden_hits: BTreeMap<String, u64>,
    /// Reasons to look at this run before using it. Runs are never dropped.
    pub problems: Vec<String>,
    pub stdout_sha256: Option<String>,
    pub stderr_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Requested {
    pub model: String,
    pub effort: String,
    pub tools: Vec<String>,
    pub codex_sandbox: Option<String>,
    pub subagents: bool,
    pub writable: bool,
    pub timeout_secs: u64,
    pub prompt_sha256: String,
    pub mcp_servers: BTreeMap<String, McpServer>,
    pub mounts: Vec<String>,
    /// Command line inside the sandbox. The prompt goes through stdin.
    pub argv: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Isolation {
    pub sandbox: Option<String>,
    pub login: Option<LoginKind>,
    pub allowed_hosts: Vec<String>,
    pub connections: BTreeMap<String, u64>,
    pub denied: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Exit {
    Exited {
        code: i32,
    },
    Signalled {
        signal: i32,
    },
    /// `interrupt` when the CLI ended by itself after being interrupted.
    TimedOut {
        stopped_by: &'static str,
    },
    NotStarted {
        reason: String,
    },
}

/// What the CLI said about its own configuration. Codex says nothing.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Observed {
    pub tools: Option<Vec<String>>,
    /// Name to connection status.
    pub mcp_servers: Option<BTreeMap<String, String>>,
    pub skills: Option<Vec<String>>,
    pub permission_mode: Option<String>,
    pub api_key_source: Option<String>,
    pub memory: Option<bool>,
}

pub fn read_config(path: &Path) -> Result<Config> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let config: Config =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    config.check()?;
    Ok(config)
}

impl Config {
    fn check(&self) -> Result<()> {
        let id = &self.run_id;
        if id.is_empty()
            || id.starts_with('.')
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(format!(
                "run_id {id:?} may use only letters, digits, '-', '_' and '.'"
            ));
        }
        if self.label == Label::Measured && self.protocol_commit.is_none() {
            return Err(
                "a measured run needs protocol_commit, the merged protocol it follows".into(),
            );
        }
        if self.timeout_secs == 0 {
            return Err("timeout_secs must be positive".into());
        }
        let delegates = self.tools.iter().any(|t| t == "Agent" || t == "Task");
        match self.cli {
            Cli::Claude if delegates != self.subagents => {
                return Err("subagents must match whether tools lists Agent".into());
            }
            Cli::Claude if self.codex_sandbox.is_some() => {
                return Err("codex_sandbox applies only to Codex".into());
            }
            Cli::Codex if !self.tools.is_empty() => {
                return Err("Codex has no tool list. Use codex_sandbox".into());
            }
            Cli::Codex
                if !matches!(
                    self.codex_sandbox.as_deref(),
                    Some("read-only" | "workspace-write")
                ) =>
            {
                return Err("codex_sandbox must be read-only or workspace-write".into());
            }
            _ => {}
        }
        for mount in &self.mounts {
            let rest = mount.guest.strip_prefix("/opt/tools/").unwrap_or("");
            if rest.is_empty() || rest.split('/').any(|s| matches!(s, "" | "." | "..")) {
                return Err(format!("mount {:?} must be below /opt/tools", mount.guest));
            }
        }
        Ok(())
    }

    /// Hosts each CLI needs for model calls. Sign-in hosts are left out on purpose.
    #[cfg(target_os = "linux")]
    fn allowed_hosts(&self) -> Vec<String> {
        match (self.login, self.cli) {
            (LoginKind::None, _) => vec![],
            (_, Cli::Claude) => vec!["api.anthropic.com:443".into()],
            (_, Cli::Codex) => vec!["chatgpt.com:443".into()],
        }
    }

    #[cfg(target_os = "linux")]
    fn argv(&self) -> Vec<String> {
        let mut argv: Vec<String> = Vec::new();
        let mut add = |parts: &[&str]| argv.extend(parts.iter().map(ToString::to_string));
        match self.cli {
            Cli::Claude => {
                let servers = serde_json::json!({ "mcpServers": self.mcp_servers });
                let mut allowed = self.tools.clone();
                allowed.extend(self.mcp_servers.keys().map(|name| format!("mcp__{name}")));
                add(&[
                    "/opt/agent/bin/claude",
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                ]);
                add(&["--model", &self.model, "--effort", &self.effort]);
                add(&[
                    "--no-session-persistence",
                    "--setting-sources",
                    "",
                    "--disable-slash-commands",
                ]);
                add(&["--strict-mcp-config", "--mcp-config", &servers.to_string()]);
                add(&[
                    "--permission-mode",
                    "dontAsk",
                    "--permission-prompts",
                    "none",
                ]);
                add(&[
                    "--tools",
                    &self.tools.join(","),
                    "--allowedTools",
                    &allowed.join(","),
                ]);
            }
            Cli::Codex => {
                add(&[
                    "/opt/agent/bin/codex",
                    "exec",
                    "--json",
                    "--skip-git-repo-check",
                ]);
                add(&[
                    "--ignore-user-config",
                    "--ignore-rules",
                    "--model",
                    &self.model,
                ]);
                add(&["-c", &format!("model_reasoning_effort={:?}", self.effort)]);
                add(&[
                    "-c",
                    "approval_policy=\"never\"",
                    "-c",
                    "web_search=\"disabled\"",
                ]);
                add(&[
                    "--sandbox",
                    self.codex_sandbox.as_deref().unwrap_or("read-only"),
                ]);
                add(&[
                    "-c",
                    "project_doc_max_bytes=0",
                    "-c",
                    "skills.bundled.enabled=false",
                ]);
                for feature in [
                    "apps",
                    "plugins",
                    "hooks",
                    "memories",
                    "goals",
                    "browser_use",
                    "browser_use_external",
                    "in_app_browser",
                    "computer_use",
                    "image_generation",
                ] {
                    add(&["--disable", feature]);
                }
                add(&[if self.subagents {
                    "--subagents"
                } else {
                    "--no-subagents"
                }]);
                for (name, server) in &self.mcp_servers {
                    // JSON strings and arrays of strings are also valid TOML.
                    let (command, args) = (
                        serde_json::json!(server.command),
                        serde_json::json!(server.args),
                    );
                    add(&[
                        "-c",
                        &format!("mcp_servers.{name}={{command={command},args={args}}}"),
                    ]);
                }
                add(&["-"]);
            }
        }
        argv
    }
}

#[cfg(not(target_os = "linux"))]
pub fn run(_config: &Config, _out: &Path) -> Result<Record> {
    Err("sessions need Linux with bubblewrap. The offline reader works on every host".into())
}

#[cfg(target_os = "linux")]
pub use linux::run;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::sandbox::{Mount, Sandbox};
    use crate::usage::parse;
    use crate::{corpus, digest, git, proxy, sandbox, secrets};
    use serde_json::Value;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// Runs the session and always leaves `record.json` once inputs are valid.
    ///
    /// `out/<run_id>/` also gets the raw streams and the workspace. It must be
    /// outside every git repository, so raw transcripts cannot be committed.
    pub fn run(config: &Config, out: &Path) -> Result<Record> {
        config.check()?;
        let sandbox_version = sandbox::version()?;
        std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let out = canonical(out)?;
        if git::inside_repository(&out)? {
            return Err(format!("{} is inside a git repository", out.display()));
        }
        let manifest_path = canonical(&config.manifest)?;
        let manifest = corpus::read_manifest(&manifest_path)?;
        let manifest_dir = manifest_path
            .parent()
            .ok_or("the manifest has no directory")?;
        let mounts = mounts(config, manifest_dir)?;
        let dir = out.join(&config.run_id);
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;

        let env: BTreeMap<String, String> = match config.cli {
            Cli::Claude => [
                ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
                ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
                ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
                ("DISABLE_AUTOUPDATER", "1"),
            ]
            .map(|(k, v)| (k.into(), v.into()))
            .into(),
            Cli::Codex => BTreeMap::new(),
        };
        let (usage, reported) = parse(config.cli, "", &[]);
        let mut record = Record {
            schema_version: 1,
            label: config.label,
            protocol_commit: config.protocol_commit.clone(),
            run_id: config.run_id.clone(),
            cli: config.cli,
            cli_version: None,
            cli_sha256: None,
            requested: Requested {
                model: config.model.clone(),
                effort: config.effort.clone(),
                tools: config.tools.clone(),
                codex_sandbox: config.codex_sandbox.clone(),
                subagents: config.subagents,
                writable: config.writable,
                timeout_secs: config.timeout_secs,
                prompt_sha256: digest::sha256(config.prompt.as_bytes()),
                mcp_servers: config.mcp_servers.clone(),
                mounts: config.mounts.iter().map(|m| m.guest.clone()).collect(),
                argv: config.argv(),
                env,
            },
            corpus: manifest.id.clone(),
            tree_sha256: None,
            tree_sha256_after: None,
            isolation: Isolation {
                sandbox: Some(sandbox_version),
                login: Some(config.login),
                allowed_hosts: config.allowed_hosts(),
                ..Isolation::default()
            },
            host: host::observe(&dir).ok(),
            started_unix_ms: secrets::now_ms(),
            wall_ms: None,
            first_output_ms: None,
            exit: Exit::NotStarted {
                reason: String::new(),
            },
            reported,
            observed: Observed::default(),
            usage,
            forbidden_hits: BTreeMap::new(),
            problems: Vec::new(),
            stdout_sha256: None,
            stderr_sha256: None,
        };
        if let Err(reason) = attempt(config, &manifest, manifest_dir, mounts, &dir, &mut record) {
            record.problems.push("the session did not start".into());
            record.exit = Exit::NotStarted { reason };
        }
        let json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("record.json"), json).map_err(|e| format!("record.json: {e}"))?;
        Ok(record)
    }

    fn canonical(path: &Path) -> Result<PathBuf> {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn mounts(config: &Config, manifest_dir: &Path) -> Result<Vec<Mount>> {
        let binary = canonical(&config.binary)?;
        let mut mounts = vec![match config.cli {
            Cli::Claude => Mount {
                host: binary,
                guest: "/opt/agent/bin/claude".into(),
            },
            // Codex finds helper programs next to its bin directory.
            Cli::Codex => {
                let root = binary
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("binary has no package directory")?;
                if binary != root.join("bin/codex") {
                    return Err("binary must be the native bin/codex of the Codex package".into());
                }
                Mount {
                    host: root.into(),
                    guest: "/opt/agent".into(),
                }
            }
        }];
        for mount in &config.mounts {
            let host = canonical(&mount.host)?;
            // A mount must not bring the answer keys or a checkout back in.
            if manifest_dir.starts_with(&host) || host.starts_with(manifest_dir) {
                return Err(format!("mount {} would expose the corpus", mount.guest));
            }
            if host.join(".git").exists() {
                return Err(format!("mount {} is a git checkout", mount.guest));
            }
            mounts.push(Mount {
                host,
                guest: mount.guest.clone(),
            });
        }
        Ok(mounts)
    }

    fn attempt(
        config: &Config,
        manifest: &corpus::Manifest,
        manifest_dir: &Path,
        mounts: Vec<Mount>,
        dir: &Path,
        record: &mut Record,
    ) -> Result<()> {
        let workspace = dir.join("workspace");
        std::fs::create_dir(&workspace).map_err(|e| format!("workspace: {e}"))?;
        record.tree_sha256 = Some(corpus::export(
            manifest,
            manifest_dir,
            config.git_dir.as_deref(),
            &workspace,
        )?);
        git::commit_all(&workspace)?;
        let binary = canonical(&config.binary)?;
        record.cli_sha256 = Some(digest::sha256_file(&binary)?);
        record.cli_version = version(&binary);

        let timeout = Duration::from_secs(config.timeout_secs);
        let (login, redactions) = match config.login {
            LoginKind::None => (None, Vec::new()),
            LoginKind::Subscription => {
                let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
                let needed = timeout.as_millis() as u64 + 300_000;
                let login = secrets::lend(config.cli, Path::new(&home), needed)?;
                let path = match config.cli {
                    Cli::Claude => ".claude/.credentials.json",
                    Cli::Codex => ".codex/auth.json",
                };
                (Some((path, login.file)), login.secrets)
            }
        };

        let sessions = dir.join("sessions");
        std::fs::create_dir(&sessions).map_err(|e| format!("sessions: {e}"))?;
        let run_dir = host::TempDir::new()?;
        let gate =
            proxy::Proxy::start(&run_dir.path().join("proxy.sock"), &config.allowed_hosts())?;
        let (mut command, inherited) = Sandbox {
            workspace: &workspace,
            writable: config.writable,
            sessions: (config.cli == Cli::Codex).then_some((&sessions, ".codex/sessions")),
            run_dir: run_dir.path(),
            mounts,
            login,
            env: record.requested.env.clone().into_iter().collect(),
        }
        .command(&record.requested.argv, config.timeout_secs)?;

        record.started_unix_ms = secrets::now_ms();
        let start = Instant::now();
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start bubblewrap: {e}"))?;
        drop(inherited);
        let mut stdin = child.stdin.take().expect("piped");
        let prompt = config.prompt.clone();
        std::thread::spawn(move || stdin.write_all(prompt.as_bytes()));
        let stdout = capture(
            child.stdout.take().expect("piped"),
            dir.join("stdout.jsonl"),
            redactions.clone(),
            start,
        );
        let stderr = capture(
            child.stderr.take().expect("piped"),
            dir.join("stderr.txt"),
            redactions.clone(),
            start,
        );

        // The sandbox enforces the limit. This is a backstop if it hangs.
        let backstop = timeout + Duration::from_secs(sandbox::GRACE_SECS + 5);
        let status = loop {
            match child.try_wait().map_err(|e| format!("wait: {e}"))? {
                Some(status) => break Some(status),
                None if start.elapsed() >= backstop => {
                    // The sandbox's process namespace dies with bwrap.
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let elapsed = start.elapsed();
        record.wall_ms = Some(elapsed.as_millis() as u64);
        record.exit = match status {
            None => Exit::TimedOut { stopped_by: "kill" },
            Some(s) if elapsed >= timeout => Exit::TimedOut {
                stopped_by: if s.code() == Some(sandbox::KILLED) {
                    "kill"
                } else {
                    "interrupt"
                },
            },
            Some(s) => match s.code() {
                Some(code) => Exit::Exited { code },
                None => Exit::Signalled {
                    signal: s.signal().unwrap_or(0),
                },
            },
        };
        let log = gate.log();
        record.isolation.connections = log.allowed;
        record.isolation.denied = log
            .denied
            .into_iter()
            .map(|(host, n)| (secrets::redact(&host, &redactions), n))
            .collect();

        let (text, first) = stdout.join().map_err(|_| "stdout reader failed")??;
        let (errors, _) = stderr.join().map_err(|_| "stderr reader failed")??;
        record.first_output_ms = first;
        record.stdout_sha256 = Some(digest::sha256(text.as_bytes()));
        record.stderr_sha256 = Some(digest::sha256(errors.as_bytes()));
        let threads = collect_sessions(&sessions, &redactions)?;
        (record.usage, record.reported) = parse(config.cli, &text, &threads);
        let home = std::env::var("HOME").unwrap_or_default();
        let home = (home.len() > 1).then(|| ("host_home".to_string(), home));
        for (name, needle) in config.forbidden.clone().into_iter().chain(home) {
            let everything = threads.iter().chain([&text, &errors]);
            let hits = everything
                .map(|t| t.matches(needle.as_str()).count() as u64)
                .sum();
            record.forbidden_hits.insert(name, hits);
        }
        record.observed = observe(config.cli, &text);
        record.tree_sha256_after = corpus::tree_of(&workspace).ok();
        record.problems.extend(judge(config, record));
        Ok(())
    }

    /// Copies a stream to disk line by line with login strings removed.
    fn capture(
        from: impl Read + Send + 'static,
        to: PathBuf,
        redactions: Vec<String>,
        start: Instant,
    ) -> std::thread::JoinHandle<Result<(String, Option<u64>)>> {
        std::thread::spawn(move || {
            let at = |e: std::io::Error| format!("{}: {e}", to.display());
            let mut file = std::fs::File::create(&to).map_err(at)?;
            let (mut reader, mut text, mut first) = (BufReader::new(from), String::new(), None);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).map_err(at)? > 0 {
                first.get_or_insert(start.elapsed().as_millis() as u64);
                let clean = secrets::redact(&String::from_utf8_lossy(&line), &redactions);
                file.write_all(clean.as_bytes()).map_err(at)?;
                text.push_str(&clean);
                line.clear();
            }
            Ok((text, first))
        })
    }

    /// Reads every session record, removing login strings from the files too.
    fn collect_sessions(dir: &Path, redactions: &[String]) -> Result<Vec<String>> {
        let at = |e: std::io::Error| format!("session records: {e}");
        let mut found = Vec::new();
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(at)?
            .collect::<std::io::Result<_>>()
            .map_err(at)?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let kind = entry.file_type().map_err(at)?;
            if kind.is_dir() {
                found.extend(collect_sessions(&entry.path(), redactions)?);
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).map_err(at)?;
                let clean = secrets::redact(&String::from_utf8_lossy(&bytes), redactions);
                std::fs::write(entry.path(), &clean).map_err(at)?;
                if entry.path().extension().is_some_and(|e| e == "jsonl") {
                    found.push(clean);
                }
            }
        }
        Ok(found)
    }

    fn version(binary: &Path) -> Option<String> {
        let home = host::TempDir::new().ok()?;
        let out = Command::new(binary)
            .arg("--version")
            .env_clear()
            .env("HOME", home.path())
            .stdin(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn observe(cli: Cli, stream: &str) -> Observed {
        let init = stream
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|e| e["type"] == "system" && e["subtype"] == "init");
        let (Cli::Claude, Some(init)) = (cli, init) else {
            return Observed::default();
        };
        let names = |key: &str| -> Option<Vec<String>> {
            let items = init[key].as_array()?;
            Some(
                items
                    .iter()
                    .filter_map(|v| Some(v.as_str()?.to_string()))
                    .collect(),
            )
        };
        let word = |key: &str| init[key].as_str().map(String::from);
        Observed {
            tools: names("tools"),
            mcp_servers: init["mcp_servers"].as_array().map(|servers| {
                let field = |s: &Value, key: &str| s[key].as_str().unwrap_or("unknown").to_string();
                servers
                    .iter()
                    .map(|s| (field(s, "name"), field(s, "status")))
                    .collect()
            }),
            skills: names("skills"),
            permission_mode: word("permissionMode"),
            api_key_source: word("apiKeySource"),
            memory: Some(init.get("memory_paths").is_some_and(|m| !m.is_null())),
        }
    }

    fn judge(config: &Config, record: &Record) -> Vec<String> {
        let mut problems = Vec::new();
        match &record.exit {
            Exit::Exited { code: 0 } => {}
            Exit::TimedOut { .. } => problems.push("timed out".into()),
            other => problems.push(format!("the CLI failed: {other:?}")),
        }
        if record.reported.is_error == Some(true) {
            problems.push("the CLI reported an error".into());
        }
        for (name, hits) in record.forbidden_hits.iter().filter(|(_, hits)| **hits > 0) {
            problems.push(format!("contaminated: {name} appears {hits} times"));
        }
        if !config.writable && record.tree_sha256 != record.tree_sha256_after {
            problems.push("the read-only source changed".into());
        }
        if record.usage.model_fallbacks.is_some_and(|n| n > 0) {
            problems.push("the CLI fell back to another model".into());
        }
        // A dated release of the requested model is still that model.
        for model in record.usage.served_models.iter().flatten() {
            let dated = model.strip_prefix(&config.model).is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix('-')
                        .is_some_and(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
            });
            if !dated {
                problems.push(format!(
                    "model {model} was used but {} was requested",
                    config.model
                ));
            }
        }
        let seen = &record.observed;
        if seen.skills.as_ref().is_some_and(|s| !s.is_empty()) {
            problems.push("skills were loaded".into());
        }
        if seen.memory == Some(true) {
            problems.push("memory was enabled".into());
        }
        if seen.api_key_source.as_deref().is_some_and(|s| s != "none") {
            problems.push("an API key was used".into());
        }
        if let Some(tools) = &seen.tools {
            let builtin: std::collections::BTreeSet<_> =
                tools.iter().filter(|t| !t.starts_with("mcp__")).collect();
            if builtin != config.tools.iter().collect() {
                problems.push("built-in tools differ from the request".into());
            }
        }
        if let Some(servers) = &seen.mcp_servers {
            for (name, status) in servers {
                if !config.mcp_servers.contains_key(name) {
                    problems.push(format!("MCP server {name} was not requested"));
                } else if status != "connected" {
                    problems.push(format!("MCP server {name} is {status}"));
                }
            }
            for name in config
                .mcp_servers
                .keys()
                .filter(|n| !servers.contains_key(*n))
            {
                problems.push(format!("MCP server {name} is missing"));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(extra: &str) -> Result<Config> {
        let base = r#""run_id":"r1","binary":"/b","model":"m","effort":"low","prompt":"p",
            "timeout_secs":1,"manifest":"m.json","login":"none","writable":false"#;
        let config: Config =
            serde_json::from_str(&format!("{{{base},{extra}}}")).map_err(|e| e.to_string())?;
        config.check().map(|()| config)
    }

    #[test]
    fn configurations_that_would_mislead_are_refused() {
        let claude = r#""cli":"claude","tools":["Read"],"subagents":false"#;
        assert!(config(&format!(r#"{claude},"label":"smoke""#)).is_ok());
        assert!(config(&format!(r#"{claude},"label":"measured""#)).is_err());
        assert!(
            config(r#""label":"smoke","cli":"claude","tools":["Agent"],"subagents":false"#)
                .is_err()
        );
        assert!(config(r#""label":"smoke","cli":"codex","subagents":false"#).is_err());
        let full = r#""label":"smoke","cli":"codex","subagents":false,"codex_sandbox":"danger-full-access""#;
        assert!(config(full).is_err());
        let mount = format!(
            r#"{claude},"label":"smoke","mounts":[{{"host":"/x","guest":"/opt/tools/../../workspace"}}]"#
        );
        assert!(config(&mount).is_err());
    }
}
