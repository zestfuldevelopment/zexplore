//! One bubblewrap sandbox for every CLI.
//!
//! Visible inside: system programs under /usr, the exported source at
//! /workspace, the CLI, any declared tool mounts and an empty home holding
//! only the lent login. The host's home, checkouts and /tmp do not exist.
#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;

pub const HOME: &str = "/home/agent";
pub const WORKSPACE: &str = "/workspace";
pub const RUNNER: &str = "/opt/runner";
pub const SOCKET: &str = "/run/zexplore/proxy.sock";
pub const PROXY_PORT: u16 = 3128;

pub struct Mount {
    pub host: PathBuf,
    pub guest: String,
}

pub struct Sandbox<'a> {
    pub workspace: &'a Path,
    pub writable: bool,
    /// Host directory that receives the CLI's session records, and where the
    /// CLI writes them below the sandbox home.
    pub sessions: Option<(&'a Path, &'static str)>,
    /// Holds `proxy.sock`.
    pub run_dir: &'a Path,
    pub mounts: Vec<Mount>,
    /// Path below the sandbox home and the contents to place there.
    pub login: Option<(&'static str, Vec<u8>)>,
    pub env: Vec<(String, String)>,
}

impl Sandbox<'_> {
    /// Builds the command. The returned descriptor must live until it is spawned.
    pub fn command(self, argv: &[String], limit_secs: u64) -> Result<(Command, Option<OwnedFd>)> {
        let runner = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
        let passwd = self.run_dir.join("passwd");
        // SAFETY: getuid cannot fail and touches no memory.
        let uid = unsafe { libc::getuid() };
        std::fs::write(&passwd, format!("agent:x:{uid}:{uid}::{HOME}:/bin/bash\n"))
            .map_err(|e| format!("{}: {e}", passwd.display()))?;

        let mut args: Vec<OsString> = Vec::new();
        let mut add = |parts: &[&dyn AsRef<std::ffi::OsStr>]| {
            args.extend(parts.iter().map(|p| p.as_ref().to_os_string()));
        };
        add(&[
            &"--unshare-all",
            &"--die-with-parent",
            &"--new-session",
            &"--clearenv",
        ]);
        add(&[&"--hostname", &"sandbox", &"--ro-bind", &"/usr", &"/usr"]);
        for dir in ["/bin", "/sbin", "/lib", "/lib64"] {
            match std::fs::read_link(dir) {
                Ok(target) => add(&[&"--symlink", &target, &dir]),
                Err(_) => add(&[&"--ro-bind-try", &dir, &dir]),
            }
        }
        for path in [
            "/etc/ssl",
            "/etc/ca-certificates",
            "/etc/alternatives",
            "/etc/ld.so.cache",
        ] {
            add(&[&"--ro-bind-try", &path, &path]);
        }
        add(&[&"--ro-bind", &passwd, &"/etc/passwd"]);
        add(&[
            &"--proc", &"/proc", &"--dev", &"/dev", &"--tmpfs", &"/tmp", &"--tmpfs", &HOME,
        ]);
        add(&[&"--ro-bind", &self.run_dir.join("proxy.sock"), &SOCKET]);
        add(&[&"--ro-bind", &runner, &RUNNER]);
        for mount in &self.mounts {
            add(&[&"--ro-bind", &mount.host, &mount.guest]);
        }
        let bind = if self.writable { "--bind" } else { "--ro-bind" };
        add(&[&bind, &self.workspace, &WORKSPACE, &"--chdir", &WORKSPACE]);
        if let Some((host, guest)) = self.sessions {
            add(&[&"--bind", &host, &format!("{HOME}/{guest}")]);
        }
        let proxy = format!("http://127.0.0.1:{PROXY_PORT}");
        for (key, value) in [
            ("HOME", HOME),
            ("USER", "agent"),
            ("PATH", "/opt/agent/bin:/usr/bin:/bin"),
            ("SHELL", "/bin/bash"),
            ("LANG", "C.UTF-8"),
            ("TERM", "dumb"),
            ("TZ", "UTC"),
            ("HTTPS_PROXY", &proxy),
            ("https_proxy", &proxy),
            ("HTTP_PROXY", &proxy),
            ("http_proxy", &proxy),
        ] {
            add(&[&"--setenv", &key, &value]);
        }
        for (key, value) in &self.env {
            add(&[&"--setenv", key, value]);
        }

        let mut inherited = None;
        if let Some((path, contents)) = self.login {
            let (reader, mut writer) = std::io::pipe().map_err(|e| format!("pipe: {e}"))?;
            // bwrap reads this only after it starts, so it must fit in the pipe.
            if contents.len() > 60_000 {
                return Err("the login is larger than expected".into());
            }
            writer
                .write_all(&contents)
                .map_err(|e| format!("pipe: {e}"))?;
            let fd = OwnedFd::from(reader);
            add(&[
                &"--perms",
                &"0600",
                &"--ro-bind-data",
                &fd.as_raw_fd().to_string(),
            ]);
            add(&[&format!("{HOME}/{path}")]);
            inherited = Some(fd);
        }
        add(&[
            &"--",
            &RUNNER,
            &"sandbox-init",
            &limit_secs.to_string(),
            &"--",
        ]);

        let mut command = Command::new("bwrap");
        command.args(args).args(argv).env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        if let Some(fd) = inherited.as_ref().map(AsRawFd::as_raw_fd) {
            // SAFETY: fcntl is async-signal-safe and `fd` stays open until spawn.
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        Ok((command, inherited))
    }
}

/// Time the CLI has to report its usage after an interrupt.
pub const GRACE_SECS: u64 = 15;
/// Exit code when the CLI ignored the interrupt.
pub const KILLED: i32 = 137;

/// Runs inside the sandbox: opens the proxy port, then runs the CLI and
/// interrupts it at the time limit.
pub fn init(limit_secs: u64, argv: &[String]) -> Result<i32> {
    use std::time::{Duration, Instant};
    crate::proxy::forward(PROXY_PORT, SOCKET)?;
    let (program, args) = argv.split_first().ok_or("nothing to run")?;
    let mut child = Command::new(program)
        .args(args)
        .spawn()
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    let start = Instant::now();
    let limit = Duration::from_secs(limit_secs);
    let mut interrupted = false;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("wait: {e}"))? {
            break status;
        }
        if !interrupted && start.elapsed() >= limit {
            interrupted = true;
            // SAFETY: the child has not been waited for, so its id is still its own.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
        }
        if start.elapsed() >= limit + Duration::from_secs(GRACE_SECS) {
            return Ok(KILLED); // Leaving ends every process in the sandbox.
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    use std::os::unix::process::ExitStatusExt;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

pub fn version() -> Result<String> {
    let out = Command::new("bwrap")
        .arg("--version")
        .output()
        .map_err(|e| format!("bubblewrap is required for sessions: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().into())
}
