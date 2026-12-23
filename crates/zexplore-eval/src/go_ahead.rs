//! A recorded go-ahead for sessions with a real login that are not part of a
//! study, such as the isolation control (EXP-COV-001). A study has its ledger.
#![cfg(target_os = "linux")]

use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::usage::Cli;
use crate::{Result, secrets};

/// The commit this program was built from. Says so if files were changed.
pub const COMMIT: &str = env!("ZEXPLORE_COMMIT");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoAhead {
    /// Where it was given, such as a message on the board.
    pub given: String,
    pub commit: String,
    pub claude: Option<Allowed>,
    pub codex: Option<Allowed>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allowed {
    pub version: String,
    pub sessions: usize,
}

/// Checks the go-ahead and counts one start, before anything is started. A
/// session that fails or is killed stays counted.
pub fn use_one(path: Option<&Path>, cli: Cli, version: Option<&str>, run_id: &str) -> Result<()> {
    use_one_at(COMMIT, path, cli, version, run_id)
}

fn use_one_at(
    commit: &str,
    path: Option<&Path>,
    cli: Cli,
    version: Option<&str>,
    run_id: &str,
) -> Result<()> {
    let path = path.ok_or(
        "a session with a login needs --go-ahead <json>, which records who allowed how many",
    )?;
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| at(&e))?;
    let given: GoAhead = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
    if given.given.trim().is_empty() {
        return Err(at(&"it does not say where it was given"));
    }
    if given.commit != commit {
        let why = format!("it is for commit {}, and this is {commit}", given.commit);
        return Err(at(&why));
    }
    let (name, allowed) = match cli {
        Cli::Claude => ("claude", given.claude),
        Cli::Codex => ("codex", given.codex),
    };
    let allowed = allowed.ok_or_else(|| at(&format!("it does not cover {name}")))?;
    let version = version.unwrap_or("unknown");
    if !version
        .split_whitespace()
        .any(|word| word == allowed.version)
    {
        let why = format!(
            "it is for {name} {}, and this is {version}",
            allowed.version
        );
        return Err(at(&why));
    }

    let used = starts(path);
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", used.display());
    let mut file = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(&used)
        .map_err(|e| at(&e))?;
    // Held until the start is written, so two commands cannot share the last one.
    file.lock().map_err(|e| at(&e))?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|e| at(&e))?;
    let mut count = 0;
    for line in text.lines() {
        let start: Value = serde_json::from_str(line).map_err(|e| at(&e))?;
        count += usize::from(start["cli"] == name);
    }
    if count >= allowed.sessions {
        return Err(at(&format!(
            "{count} of the {} allowed {name} sessions were started",
            allowed.sessions
        )));
    }
    let start = json!({ "cli": name, "run_id": run_id, "at_ms": secrets::now_ms() });
    writeln!(file, "{start}").map_err(|e| at(&e))?;
    file.sync_all().map_err(|e| at(&e))
}

/// The starts it was used for, next to the go-ahead itself.
fn starts(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".starts");
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::TempDir;

    fn write(dir: &TempDir, sessions: usize) -> PathBuf {
        let path = dir.path().join("go.json");
        let given = json!({"given": "a message", "commit": "abc",
            "claude": {"version": "2.1", "sessions": sessions}});
        std::fs::write(&path, given.to_string()).unwrap();
        path
    }

    fn start(commit: &str, path: &Path, cli: Cli, version: Option<&str>) -> Result<()> {
        use_one_at(commit, Some(path), cli, version, "r1")
    }

    #[test]
    fn exp_cov_001_a_go_ahead_covers_one_commit_one_version_and_a_number_of_starts() {
        let dir = TempDir::new().unwrap();
        let path = write(&dir, 2);
        let version = Some("2.1 (Claude Code)");
        for (commit, cli, version, why) in [
            ("abc with changes", Cli::Claude, version, "is for commit"),
            ("abd", Cli::Claude, version, "is for commit"),
            ("abc", Cli::Codex, version, "does not cover codex"),
            ("abc", Cli::Claude, Some("2.10"), "is for claude 2.1"),
            ("abc", Cli::Claude, None, "is for claude 2.1"),
        ] {
            let refused = start(commit, &path, cli, version).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        assert!(!starts(&path).exists(), "a refusal is no start");
        assert!(use_one_at("abc", None, Cli::Claude, version, "r1").is_err());
        for _ in 0..2 {
            start("abc", &path, Cli::Claude, version).unwrap();
        }
        let refused = start("abc", &path, Cli::Claude, version).unwrap_err();
        assert!(refused.contains("2 of the 2 allowed"), "{refused}");
        // A line that cannot be read might be a start.
        std::fs::write(starts(&path), "{\"cli\":").unwrap();
        assert!(start("abc", &path, Cli::Claude, version).is_err());
    }

    #[test]
    fn exp_cov_001_the_last_start_is_used_once() {
        let dir = TempDir::new().unwrap();
        let path = write(&dir, 3);
        let allowed = std::thread::scope(|s| {
            let started: Vec<_> = (0..16)
                .map(|_| s.spawn(|| start("abc", &path, Cli::Claude, Some("2.1")).is_ok()))
                .collect();
            started
                .into_iter()
                .map(|t| t.join().unwrap())
                .filter(|ok| *ok)
                .count()
        });
        assert_eq!(allowed, 3);
    }
}
