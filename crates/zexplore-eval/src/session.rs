//! Runs one headless agent session and records derived metrics.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::transcript::Findings;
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
    /// The source to export. Without it the session has no files and no
    /// tools, as the closed-book screen and the graders need.
    pub manifest: Option<PathBuf>,
    /// The session is a grading request and not a run, so a complete reply is
    /// kept even if Codex reconnected (protocol section 10). Every other check
    /// is the same. Only a session without a manifest can be one.
    #[serde(default)]
    pub grading: bool,
    pub git_dir: Option<PathBuf>,
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, McpServer>,
    /// Extra read-only mounts, such as the tool under test.
    #[serde(default)]
    pub mounts: Vec<MountConfig>,
    /// Text found only in the answer keys. Required for a measured run.
    pub canary: Option<String>,
    /// Programs and MCP servers that belong to other arms.
    #[serde(default)]
    pub other_tools: Vec<String>,
    /// The digest frozen before the screen, which covers the repositories,
    /// questions, answer keys and instructions (protocol section 9.2). It is
    /// what `zexplore-corpus freeze` prints. The field of the same name in
    /// `corpus.lock.json` leaves out the instructions and must not be used.
    /// `selection_sha256` is the digest of the questions selected later. A
    /// measured run needs both.
    pub corpus_sha256: Option<String>,
    pub selection_sha256: Option<String>,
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

/// How the protocol treats the run (section 6). Later values take precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Completed,
    /// The agent stopped without an answer, or crashed.
    Failed,
    TimedOut,
    /// Not the agent's doing, so the run is repeated.
    Invalid,
    /// An isolation check failed, so the run is repeated.
    Contaminated,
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
    /// Empty for a session without files.
    pub corpus: String,
    pub corpus_sha256: Option<String>,
    pub selection_sha256: Option<String>,
    pub tree_sha256: Option<String>,
    pub tree_sha256_after: Option<String>,
    pub isolation: Isolation,
    pub host: Option<host::Host>,
    /// The host is shared: 1, 5 and 15 minute load averages at the start.
    pub load_average: Option<String>,
    pub started_unix_ms: u64,
    pub wall_ms: Option<u64>,
    pub first_output_ms: Option<u64>,
    pub exit: Exit,
    pub reported: Reported,
    pub observed: Observed,
    pub usage: Usage,
    pub findings: Option<Findings>,
    /// Times a credential appeared in any output. It is removed before
    /// anything is written, and a hit moves the output to `quarantine/`.
    pub credential_leaks: u64,
    /// Why the output was not fully scanned for the login. The run is then
    /// treated as one that leaked it.
    pub unscanned: Option<String>,
    pub answer_sha256: Option<String>,
    pub class: Class,
    /// Why the run has its class. Runs are never dropped.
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
    /// A grading request, which is not a run.
    pub grading: bool,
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
    /// Refused because a process other than the CLI opened them, by program.
    pub not_cli: BTreeMap<String, u64>,
    /// Reported from inside before the CLI started. Paths are the sandbox's.
    pub surroundings: Option<Surroundings>,
    /// Namespaces shared with the host. Empty when isolation holds.
    pub shared_namespaces: Vec<String>,
    /// The sandbox had the runner's own session keyring.
    pub shared_keyring: bool,
}

#[cfg(target_os = "linux")]
pub use crate::proxy::Surroundings;
/// Sessions run only on Linux.
#[cfg(not(target_os = "linux"))]
pub type Surroundings = ();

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

/// What the CLI said about its own configuration. Codex records only its
/// tools, and lists the ones inside `functions.exec` as part of that tool.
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
        let pinned = [
            &self.protocol_commit,
            &self.canary,
            &self.corpus_sha256,
            &self.selection_sha256,
        ];
        if self.label == Label::Measured && pinned.contains(&&None) {
            return Err(
                "a measured run needs protocol_commit, canary, corpus_sha256 and selection_sha256"
                    .into(),
            );
        }
        if self.timeout_secs == 0 {
            return Err("timeout_secs must be positive".into());
        }
        if self.grading && self.manifest.is_some() {
            return Err("a grading request cannot have a manifest".into());
        }
        if self.manifest.is_none() {
            for (set, field) in [
                (!self.tools.is_empty(), "tools"),
                (!self.mcp_servers.is_empty(), "mcp_servers"),
                (!self.mounts.is_empty(), "mounts"),
                (self.git_dir.is_some(), "git_dir"),
                (self.subagents, "subagents"),
                (self.writable, "writable"),
                (
                    self.codex_sandbox.as_deref() == Some("workspace-write"),
                    "codex_sandbox workspace-write",
                ),
            ] {
                if set {
                    return Err(format!("a session without a manifest cannot have {field}"));
                }
            }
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
                    // Runs the shell's profile files outside Codex's sandbox.
                    "shell_snapshot",
                ] {
                    add(&["--disable", feature]);
                }
                if self.manifest.is_none() {
                    for feature in CODEX_TOOL_FEATURES {
                        add(&["--disable", feature]);
                    }
                }
                add(&[if self.subagents {
                    "--subagents"
                } else {
                    "--no-subagents"
                }]);
                for (name, server) in &self.mcp_servers {
                    // Codex's usage comes from its session records, so its
                    // servers get them read-only. Codex confines its shell
                    // itself, but not these.
                    let mut args: Vec<&str> = "--bind / / --dev-bind /dev /dev --ro-bind"
                        .split(' ')
                        .collect();
                    args.extend([CODEX_HOME, CODEX_HOME, "--", &server.command]);
                    args.extend(server.args.iter().map(String::as_str));
                    // Codex does not report a server that failed to start, and
                    // goes on without its tools unless the server is required.
                    // JSON strings and arrays of strings are also valid TOML.
                    let (command, args) = (serde_json::json!("bwrap"), serde_json::json!(args));
                    add(&[
                        "-c",
                        &format!(
                            "mcp_servers.{name}={{command={command},args={args},required=true}}"
                        ),
                    ]);
                }
                add(&["-"]);
            }
        }
        argv
    }
}

#[cfg(target_os = "linux")]
const CODEX_HOME: &str = "/home/agent/.codex";

/// Codex features that give the model a tool. Without `code_mode_host`,
/// `exec` and everything inside it is refused.
#[cfg(target_os = "linux")]
const CODEX_TOOL_FEATURES: [&str; 5] = [
    "shell_tool",
    "unified_exec",
    "code_mode_host",
    "view_image",
    "sleep_tool",
];

/// Tools that Codex 0.179 offers whatever is switched off. The first two are
/// refused when called, and the others only write to Codex's own output.
#[cfg(target_os = "linux")]
const CODEX_FIXED_TOOLS: [&str; 4] = [
    "functions.exec",
    "functions.wait",
    "functions.request_user_input_async",
    "functions.send_message_to_user_async",
];

#[cfg(not(target_os = "linux"))]
pub fn run(_config: &Config, _out: &Path) -> Result<Record> {
    Err("sessions need Linux with bubblewrap. The offline reader works on every host".into())
}

#[cfg(target_os = "linux")]
pub use linux::{captured, run, version};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::sandbox::{Mount, Sandbox};
    use crate::secrets::Secrets;
    use crate::usage::{Scope, parse};
    use crate::{corpus, digest, git, proxy, sandbox, seal, secrets, transcript};
    use serde_json::Value;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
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
        let source = match &config.manifest {
            None => None,
            Some(path) => {
                let path = canonical(path)?;
                let dir = path.parent().ok_or("the manifest has no directory")?;
                Some((corpus::read_manifest(&path)?, dir.to_path_buf()))
            }
        };
        let mounts = mounts(config, source.as_ref().map(|(_, dir)| dir.as_path()))?;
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
                grading: config.grading,
                mcp_servers: config.mcp_servers.clone(),
                mounts: config.mounts.iter().map(|m| m.guest.clone()).collect(),
                argv: config.argv(),
                env,
            },
            corpus: source
                .as_ref()
                .map_or_else(String::new, |(m, _)| m.id.clone()),
            corpus_sha256: config.corpus_sha256.clone(),
            selection_sha256: config.selection_sha256.clone(),
            tree_sha256: None,
            tree_sha256_after: None,
            isolation: Isolation {
                sandbox: Some(sandbox_version),
                login: Some(config.login),
                allowed_hosts: config.allowed_hosts(),
                ..Isolation::default()
            },
            host: host::observe(&dir).ok(),
            load_average: load_average(),
            started_unix_ms: secrets::now_ms(),
            wall_ms: None,
            first_output_ms: None,
            exit: Exit::NotStarted {
                reason: String::new(),
            },
            reported,
            observed: Observed::default(),
            usage,
            findings: None,
            credential_leaks: 0,
            unscanned: None,
            answer_sha256: None,
            class: Class::Invalid,
            problems: Vec::new(),
            stdout_sha256: None,
            stderr_sha256: None,
        };
        if let Err(reason) = attempt(config, source.as_ref(), mounts, &dir, &mut record) {
            if record.unscanned.is_some() {
                // It started, so what it wrote could hold anything.
                let _ = quarantine(&dir);
                record.class = Class::Contaminated;
                record
                    .problems
                    .push(format!("the run was cut short: {reason}"));
            } else {
                record.problems.push("the session did not start".into());
                record.exit = Exit::NotStarted { reason };
            }
        }
        let json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("record.json"), json).map_err(|e| format!("record.json: {e}"))?;
        Ok(record)
    }

    fn load_average() -> Option<String> {
        let text = std::fs::read_to_string("/proc/loadavg").ok()?;
        Some(text.split(' ').take(3).collect::<Vec<_>>().join(" "))
    }

    /// The captured stream and session records of a finished run.
    pub fn captured(dir: &Path) -> Result<(String, Vec<String>)> {
        let stream = std::fs::read_to_string(dir.join("stdout.jsonl"))
            .map_err(|e| format!("stdout.jsonl: {e}"))?;
        Ok((stream, read_sessions(&dir.join("sessions"))?))
    }

    fn canonical(path: &Path) -> Result<PathBuf> {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn mounts(config: &Config, manifest_dir: Option<&Path>) -> Result<Vec<Mount>> {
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
            if manifest_dir.is_some_and(|dir| dir.starts_with(&host) || host.starts_with(dir)) {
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
        source: Option<&(corpus::Manifest, PathBuf)>,
        mounts: Vec<Mount>,
        dir: &Path,
        record: &mut Record,
    ) -> Result<()> {
        let workspace = dir.join("workspace");
        std::fs::create_dir(&workspace).map_err(|e| format!("workspace: {e}"))?;
        record.tree_sha256 = Some(match source {
            Some((manifest, from)) => {
                let tree = corpus::export(manifest, from, config.git_dir.as_deref(), &workspace)?;
                git::commit_all(&workspace)?;
                tree
            }
            None => corpus::tree_of(&workspace)?,
        });
        let binary = canonical(&config.binary)?;
        record.cli_sha256 = Some(digest::sha256_file(&binary)?);
        record.cli_version = version(&binary);

        let timeout = Duration::from_secs(config.timeout_secs);
        let (login, redactions) = match config.login {
            LoginKind::None => (None, Secrets::default()),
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
        let (ours, theirs) = proxy::channel()?;
        let gate = proxy::Proxy::start(ours, &config.allowed_hosts());
        let (mut command, inherited) = Sandbox {
            workspace: &workspace,
            writable: config.writable,
            sessions: (config.cli == Cli::Codex).then_some((&sessions, ".codex/sessions")),
            run_dir: run_dir.path(),
            channel: theirs,
            mounts,
            login,
            env: record.requested.env.clone().into_iter().collect(),
        }
        .command(&record.requested.argv, config.timeout_secs)?;

        record.started_unix_ms = secrets::now_ms();
        let start = Instant::now();
        // Sockets and not pipes: any process of the same user can open a pipe
        // again through /proc and write into it. A socket cannot be opened.
        let pair = || UnixStream::pair().map_err(|e| format!("socket pair: {e}"));
        let ((mut stdin, stdin_in), (stdout, stdout_in), (stderr, stderr_in)) =
            (pair()?, pair()?, pair()?);
        command
            .stdin(OwnedFd::from(stdin_in))
            .stdout(OwnedFd::from(stdout_in))
            .stderr(OwnedFd::from(stderr_in));
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start bubblewrap: {e}"))?;
        record.unscanned = Some("the run ended before its output was scanned".into());
        // It holds the sandbox's ends, which would keep the streams open.
        drop(command);
        drop(inherited);
        let prompt = config.prompt.clone();
        std::thread::spawn(move || stdin.write_all(prompt.as_bytes()));
        let stdout = capture(stdout, dir.join("stdout.jsonl"), redactions.clone(), start);
        let stderr = capture(stderr, dir.join("stderr.txt"), redactions.clone(), start);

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
        let (text, first, out_leaks) = stdout.join().map_err(|_| "stdout reader failed")??;
        let (errors, _, err_leaks) = stderr.join().map_err(|_| "stderr reader failed")??;
        record.first_output_ms = first;
        let mut leaks = out_leaks + err_leaks;
        record.unscanned = None;
        for written in [&sessions, &workspace] {
            match redactions.scrub(written) {
                Ok(hits) => leaks += hits,
                Err(why) => record.unscanned = Some(why),
            }
        }
        let log = gate.finish();
        record.isolation.connections = log.allowed;
        for (program, n) in log.not_cli {
            let (program, hits) = redactions.redact(&program);
            leaks += hits;
            *record.isolation.not_cli.entry(program).or_default() += n;
        }
        for (host, n) in log.denied {
            let (host, hits) = redactions.redact(&host);
            leaks += hits;
            *record.isolation.denied.entry(host).or_default() += n;
        }
        if let Some(seen) = &log.surroundings {
            let ours = sandbox::namespaces();
            let shared = seen
                .namespaces
                .iter()
                .filter(|(k, v)| ours.get(*k) == Some(*v));
            record.isolation.shared_namespaces = shared.map(|(k, _)| k.clone()).collect();
            let keyring = seal::session_keyring();
            record.isolation.shared_keyring = keyring.is_some() && seen.session_keyring == keyring;
        }
        record.isolation.surroundings = log.surroundings;

        record.stdout_sha256 = Some(digest::sha256(text.as_bytes()));
        record.stderr_sha256 = Some(digest::sha256(errors.as_bytes()));
        let threads = read_sessions(&sessions).unwrap_or_else(|why| {
            record.unscanned = Some(why);
            Vec::new()
        });
        (record.usage, record.reported) = parse(config.cli, &text, &threads);
        let silent = text.trim().is_empty() && threads.is_empty();
        if config.cli == Cli::Codex && silent && errors.starts_with("Error: Not logged in.") {
            record.reported.error = Some(NOT_LOGGED_IN.into());
        }
        let answer = transcript::answer(config.cli, &text);
        if let Some(answer) = &answer {
            record.answer_sha256 = Some(digest::sha256(answer.as_bytes()));
            std::fs::write(dir.join("answer.txt"), answer).map_err(|e| format!("answer: {e}"))?;
        }
        let home = std::env::var("HOME").ok().filter(|h| h.len() > 1);
        let provider = config.allowed_hosts();
        let expect = transcript::Expect {
            canary: config.canary.as_deref(),
            other_tools: &config.other_tools,
            provider_hosts: &provider,
            host_home: home.as_deref(),
        };
        let mut everything = threads.clone();
        everything.push(errors);
        let mut findings = transcript::check(config.cli, &text, &threads, &expect);
        // Error output holds no tool calls, but it can hold the canary.
        findings.canary = config.canary.as_ref().map(|c| {
            let texts = everything.iter().chain([&text]);
            texts.map(|t| t.matches(c.as_str()).count() as u64).sum()
        });
        record.findings = Some(findings);
        record.observed = observe(config.cli, &text, &threads);
        if record.unscanned.is_none() {
            record.tree_sha256_after = corpus::tree_of(&workspace).ok();
        }
        // The record is built from redacted text. This proves it.
        let metrics = serde_json::to_string(record).map_err(|e| e.to_string())?;
        leaks += redactions.redact(&metrics).1;
        record.credential_leaks = leaks;
        if leaks > 0 || record.unscanned.is_some() {
            quarantine(dir)?;
        }
        (record.class, record.problems) = judge(config, record);
        Ok(())
    }

    /// Sets a run's output aside so that nothing reads it by accident.
    fn quarantine(dir: &Path) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let at = |e: std::io::Error| format!("quarantine: {e}");
        let aside = dir.join("quarantine");
        std::fs::create_dir(&aside).map_err(at)?;
        for name in [
            "stdout.jsonl",
            "stderr.txt",
            "answer.txt",
            "sessions",
            "workspace",
        ] {
            if dir.join(name).exists() {
                std::fs::rename(dir.join(name), aside.join(name)).map_err(at)?;
            }
        }
        std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o700)).map_err(at)
    }

    /// Copies a stream to disk line by line with login strings removed.
    fn capture(
        from: impl Read + Send + 'static,
        to: PathBuf,
        redactions: Secrets,
        start: Instant,
    ) -> std::thread::JoinHandle<Result<(String, Option<u64>, u64)>> {
        std::thread::spawn(move || {
            let at = |e: std::io::Error| format!("{}: {e}", to.display());
            let mut file = std::fs::File::create(&to).map_err(at)?;
            let (mut reader, mut text, mut first) = (BufReader::new(from), String::new(), None);
            let (mut line, mut leaks) = (Vec::new(), 0);
            while reader.read_until(b'\n', &mut line).map_err(at)? > 0 {
                first.get_or_insert(start.elapsed().as_millis() as u64);
                let (clean, hits) = redactions.redact(&String::from_utf8_lossy(&line));
                leaks += hits;
                file.write_all(clean.as_bytes()).map_err(at)?;
                text.push_str(&clean);
                line.clear();
            }
            Ok((text, first, leaks))
        })
    }

    /// Every session record below `dir`, in path order.
    fn read_sessions(dir: &Path) -> Result<Vec<String>> {
        let at = |e: std::io::Error| format!("session records: {e}");
        let mut found = Vec::new();
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(at)?
            .collect::<std::io::Result<_>>()
            .map_err(at)?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let kind = entry.file_type().map_err(at)?;
            let path = entry.path();
            if kind.is_dir() {
                found.extend(read_sessions(&path)?);
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
                found.push(String::from_utf8_lossy(&std::fs::read(path).map_err(at)?).into());
            }
        }
        Ok(found)
    }

    /// What the CLI says its version is, without a login or the caller's settings.
    pub fn version(binary: &Path) -> Option<String> {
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

    fn observe(cli: Cli, stream: &str, sessions: &[String]) -> Observed {
        if cli == Cli::Codex {
            return Observed {
                tools: transcript::codex_tools(sessions),
                ..Observed::default()
            };
        }
        let init = stream
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|e| e["type"] == "system" && e["subtype"] == "init");
        let Some(init) = init else {
            return Observed::default();
        };
        // None if any entry is not a name. A shorter list would mislead.
        let names = |key: &str| -> Option<Vec<String>> {
            let items = init[key].as_array()?;
            items
                .iter()
                .map(|v| Some(v.as_str()?.to_string()))
                .collect()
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

    /// A dated release of the requested model is still that model.
    fn is_model(served: &str, requested: &str) -> bool {
        served.strip_prefix(requested).is_some_and(|rest| {
            let date = rest.strip_prefix('-').unwrap_or("x");
            rest.is_empty() || date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())
        })
    }

    /// Codex says this only as text, before it writes any record.
    const NOT_LOGGED_IN: &str = "not_logged_in";

    /// Errors that come from the provider, the login or this runner. Any
    /// other error counts against the agent.
    const NOT_THE_AGENT: [&str; 16] = [
        // Claude Code
        "authentication_failed",
        "oauth_org_not_allowed",
        "billing_error",
        "model_not_found",
        "rate_limit",
        "overloaded",
        "server_error",
        // Codex
        "unauthorized",
        "usage_limit_exceeded",
        "server_overloaded",
        "internal_server_error",
        "http_connection_failed",
        "response_stream_connection_failed",
        "response_stream_disconnected",
        "response_too_many_failed_attempts",
        NOT_LOGGED_IN,
    ];

    /// Classifies a run from what was recorded, never from its answer.
    /// What was missing of the protections that namespaces do not give.
    pub(super) fn unsealed(isolation: &Isolation) -> Vec<&'static str> {
        let mut missing = Vec::new();
        let seen = isolation.surroundings.as_ref();
        if seen.is_some_and(|s| s.seccomp != Some(2)) {
            missing.push("system calls were not filtered");
        }
        if isolation.shared_keyring {
            missing.push("the session keyring is shared with the host");
        }
        missing
    }

    fn judge(config: &Config, record: &Record) -> (Class, Vec<String>) {
        let mut found: Vec<(Class, String)> = Vec::new();
        let mut add = |class, why: String| found.push((class, why));
        let timed_out = matches!(record.exit, Exit::TimedOut { .. });

        // Isolation.
        let isolation = &record.isolation;
        match &isolation.surroundings {
            None => add(Class::Invalid, "the sandbox did not start the CLI".into()),
            Some(seen) => {
                if seen.ptrace_scope.is_none_or(|n| n == 0) {
                    let why = "a shell could take over the CLI's process on this host";
                    add(Class::Contaminated, why.into());
                }
                for name in ["ipc", "mnt", "net", "pid", "user"] {
                    if !seen.namespaces.contains_key(name) {
                        add(
                            Class::Contaminated,
                            format!("the {name} namespace is unknown"),
                        );
                    }
                }
            }
        }
        for name in &isolation.shared_namespaces {
            add(
                Class::Contaminated,
                format!("the {name} namespace is shared with the host"),
            );
        }
        for why in unsealed(isolation) {
            add(Class::Contaminated, why.into());
        }
        if let Some(why) = &record.unscanned {
            let why = format!("the output was not fully scanned for the login: {why}");
            add(Class::Contaminated, why);
        }
        if record.credential_leaks > 0 {
            let why = format!("a credential appeared {} times", record.credential_leaks);
            add(Class::Contaminated, why);
        }
        if let Some(findings) = &record.findings {
            if findings.canary.is_some_and(|n| n > 0) {
                add(
                    Class::Contaminated,
                    "the answer key's canary appeared".into(),
                );
            }
            for (tool, n) in &findings.other_tools_run {
                add(
                    Class::Contaminated,
                    format!("another arm's tool {tool} ran {n} times"),
                );
            }
            if findings.server_tools > 0 {
                add(
                    Class::Contaminated,
                    "the provider ran a server-side tool".into(),
                );
            }
        }
        if !config.writable && record.tree_sha256 != record.tree_sha256_after {
            add(Class::Contaminated, "the read-only source changed".into());
        }
        let seen = &record.observed;
        if seen.skills.as_ref().is_some_and(|s| !s.is_empty()) {
            add(Class::Contaminated, "skills were loaded".into());
        }
        if seen.memory == Some(true) {
            add(Class::Contaminated, "memory was enabled".into());
        }
        if seen.api_key_source.as_deref().is_some_and(|s| s != "none") {
            add(Class::Contaminated, "an API key was used".into());
        }
        if config.manifest.is_none() {
            let calls = record.findings.as_ref().map_or(0, |f| f.tool_attempts);
            if calls > 0 {
                let why = format!("{calls} tool calls in a session without tools");
                add(Class::Contaminated, why);
            }
            if seen.tools.is_none() && record.answer_sha256.is_some() {
                let why = "the tools on offer are unknown";
                add(Class::Contaminated, why.into());
            }
            for tool in seen.tools.iter().flatten() {
                if config.cli == Cli::Claude || !CODEX_FIXED_TOOLS.contains(&tool.as_str()) {
                    let why = format!("tool {tool} was offered in a session without tools");
                    add(Class::Contaminated, why);
                }
            }
        } else if let (Cli::Claude, Some(tools)) = (config.cli, &seen.tools) {
            // Claude Code 2.1 accepts both names for the same tool.
            let name = |t: &String| {
                if t == "Task" {
                    "Agent".into()
                } else {
                    t.clone()
                }
            };
            let builtin = tools.iter().filter(|t| !t.starts_with("mcp__"));
            let builtin: std::collections::BTreeSet<_> = builtin.map(name).collect();
            if builtin != config.tools.iter().map(name).collect() {
                add(
                    Class::Contaminated,
                    "built-in tools differ from the request".into(),
                );
            }
        }
        if let Some(servers) = &seen.mcp_servers {
            for name in servers
                .keys()
                .filter(|n| !config.mcp_servers.contains_key(*n))
            {
                add(
                    Class::Contaminated,
                    format!("MCP server {name} was not requested"),
                );
            }
            for name in config.mcp_servers.keys() {
                let status = servers.get(name).map_or("missing", String::as_str);
                if status != "connected" {
                    add(Class::Invalid, format!("MCP server {name} is {status}"));
                }
            }
        }

        // Not the agent's doing.
        if record.usage.model_fallbacks.is_some_and(|n| n > 0) {
            add(Class::Invalid, "the CLI fell back to another model".into());
        }
        let parents = record
            .usage
            .requests
            .iter()
            .filter(|r| r.scope == Scope::Parent);
        let other = parents
            .filter_map(|r| r.model.as_ref())
            .find(|m| !is_model(m, &config.model));
        if let Some(model) = other {
            let why = format!("model {model} was used but {} was requested", config.model);
            add(Class::Invalid, why);
        }
        let failed =
            record.reported.is_error == Some(true) || record.exit != Exit::Exited { code: 0 };
        if let Some(error) = record.reported.error.as_deref().filter(|_| failed) {
            let class = match NOT_THE_AGENT.contains(&error) {
                true => Class::Invalid,
                false => Class::Failed,
            };
            add(class, format!("the CLI reported {error}"));
        }

        // The agent's doing.
        if timed_out {
            add(Class::TimedOut, "timed out".into());
        } else if failed {
            add(Class::Failed, format!("the CLI failed: {:?}", record.exit));
        } else if record.answer_sha256.is_none() {
            add(Class::Failed, "the agent gave no answer".into());
        } else if record.usage.reconciles != Some(true) {
            let why = match record.usage.reconciles {
                Some(_) => "usage records do not add up",
                None => "usage records cannot be checked against the CLI's totals",
            };
            add(Class::Invalid, why.into());
        } else if record.cli == Cli::Codex && record.usage.retries_seen > 0 && !config.grading {
            // Protocol 4.1: Codex leaves out a response that was cut off, so
            // its totals can agree and still be too low. A grading reply is
            // kept all the same, and `retries_seen` tells the scheduler to add
            // its estimate to the count.
            let why = "Codex reconnected, so a response may be missing from its usage";
            add(Class::Invalid, why.into());
        }
        let class = found
            .iter()
            .map(|(c, _)| *c)
            .max()
            .unwrap_or(Class::Completed);
        (class, found.into_iter().map(|(_, why)| why).collect())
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

    #[test]
    #[cfg(target_os = "linux")]
    fn exp_cov_001_a_run_without_its_filter_or_keyring_is_not_clean() {
        let seen = |seccomp, shared_keyring| {
            let surroundings = Some(Surroundings {
                seccomp,
                ..Default::default()
            });
            linux::unsealed(&Isolation {
                surroundings,
                shared_keyring,
                ..Default::default()
            })
            .len()
        };
        assert_eq!(seen(Some(2), false), 0);
        assert_eq!(seen(Some(0), false), 1);
        assert_eq!(seen(None, false), 1);
        assert_eq!(seen(Some(2), true), 1);
    }

    #[test]
    fn exp_cov_001_a_session_without_a_manifest_has_no_tools_and_no_files() {
        let bare = |cli: &str, extra: &str| -> Result<Config> {
            let mut all = serde_json::json!({
                "label": "smoke", "run_id": "r1", "binary": "/b", "model": "m", "effort": "low",
                "prompt": "p", "timeout_secs": 1, "login": "none", "subagents": false,
                "writable": false, "cli": cli
            });
            if cli == "codex" {
                all["codex_sandbox"] = "read-only".into();
            }
            let extra: serde_json::Value = serde_json::from_str(extra).unwrap();
            for (key, value) in extra.as_object().unwrap() {
                all[key] = value.clone();
            }
            let config: Config = serde_json::from_value(all).map_err(|e| e.to_string())?;
            config.check().map(|()| config)
        };
        for cli in ["claude", "codex"] {
            assert!(bare(cli, "{}").is_ok(), "{cli}");
            for extra in [
                r#"{"mcp_servers":{"s":{"command":"/opt/tools/s"}}}"#,
                r#"{"mounts":[{"host":"/x","guest":"/opt/tools/x"}]}"#,
                r#"{"git_dir":"/x"}"#,
                r#"{"writable":true}"#,
            ] {
                let why = bare(cli, extra).unwrap_err();
                assert!(why.contains("without a manifest"), "{cli} {extra}: {why}");
            }
        }
        assert!(bare("codex", r#"{"grading":true}"#).is_ok());
        let why = bare("codex", r#"{"grading":true,"manifest":"m.json"}"#).unwrap_err();
        assert!(why.contains("a grading request"), "{why}");
        for (cli, extra) in [
            ("claude", r#"{"tools":["Read"]}"#),
            ("claude", r#"{"tools":["Agent"],"subagents":true}"#),
            ("codex", r#"{"subagents":true}"#),
            ("codex", r#"{"codex_sandbox":"workspace-write"}"#),
        ] {
            let why = bare(cli, extra).unwrap_err();
            assert!(why.contains("without a manifest"), "{cli} {extra}: {why}");
        }
    }
}
