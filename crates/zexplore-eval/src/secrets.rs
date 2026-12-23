//! Lends an existing subscription login to a sandboxed CLI.
//!
//! The login is read from the user's file, reduced in memory and passed
//! through a file descriptor. It is never written to disk. The refresh token
//! is removed: a refresh inside a sandbox would rotate it and sign the user
//! out. API keys are never passed on.

use serde_json::{Value, json};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Result;
#[cfg(target_os = "linux")]
use crate::seal;
use crate::usage::Cli;

pub struct Login {
    /// Contents of the credential file inside the sandbox.
    pub file: Vec<u8>,
    pub secrets: Secrets,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Reads the login below `home`. It must stay valid for `needed_ms`.
pub fn lend(cli: Cli, home: &Path, needed_ms: u64) -> Result<Login> {
    let path = home.join(match cli {
        Cli::Claude => ".claude/.credentials.json",
        Cli::Codex => ".codex/auth.json",
    });
    // Errors name the file and never its contents.
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the {cli:?} login: {e}"))?;
    let original: Value =
        serde_json::from_slice(&bytes).map_err(|_| format!("the {cli:?} login is not JSON"))?;
    let (reduced, expires) = match cli {
        Cli::Claude => reduce_claude(&original)?,
        Cli::Codex => reduce_codex(&original)?,
    };
    if expires < now_ms() + needed_ms {
        return Err(format!(
            "the {cli:?} login expires before this run could finish. Start {cli:?} once normally to renew it"
        ));
    }
    let mut secrets = Secrets::default();
    collect(&original, false, &mut secrets);
    Ok(Login {
        file: reduced.to_string().into_bytes(),
        secrets,
    })
}

fn reduce_claude(login: &Value) -> Result<(Value, u64)> {
    let mut oauth = login["claudeAiOauth"].clone();
    let expires = oauth["expiresAt"].as_u64();
    let fields = oauth
        .as_object_mut()
        .ok_or("no Claude subscription login")?;
    if !fields.get("subscriptionType").is_some_and(Value::is_string) {
        return Err("the Claude login is not a subscription".into());
    }
    fields.remove("refreshToken");
    fields.remove("refreshTokenExpiresAt");
    // Other entries, such as MCP server logins, are left behind.
    Ok((
        json!({ "claudeAiOauth": oauth }),
        expires.ok_or("the Claude login has no expiry")?,
    ))
}

fn reduce_codex(login: &Value) -> Result<(Value, u64)> {
    if login["auth_mode"] != "chatgpt" {
        return Err("the Codex login is not a ChatGPT subscription".into());
    }
    let mut reduced = login.clone();
    reduced["OPENAI_API_KEY"] = Value::Null;
    reduced["tokens"]["refresh_token"] = json!("");
    let expires = login["tokens"]["access_token"]
        .as_str()
        .and_then(|t| t.split('.').nth(1))
        .and_then(base64url)
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|claims| claims["exp"].as_u64())
        .ok_or("the Codex login has no expiry")?;
    Ok((reduced, expires * 1000))
}

fn base64url(text: &str) -> Option<Vec<u8>> {
    let (mut acc, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Strings from the login file that must not reach any output.
#[derive(Debug, Clone, Default)]
pub struct Secrets {
    /// Credentials. Any appearance contaminates a run.
    tokens: Vec<String>,
    /// Account and organisation identifiers. Removed without comment.
    ids: Vec<String>,
}

/// Long strings only: short values such as plan names are not secret.
fn collect(value: &Value, token: bool, out: &mut Secrets) {
    match value {
        Value::String(s) if s.len() >= 20 => match token {
            true => out.tokens.push(s.clone()),
            false => out.ids.push(s.clone()),
        },
        Value::Array(items) => items.iter().for_each(|v| collect(v, token, out)),
        Value::Object(map) => {
            for (key, v) in map {
                let key = key.to_ascii_lowercase();
                let named = ["token", "key", "secret"].iter().any(|w| key.contains(w));
                // A group such as Codex's `tokens` also holds plain identifiers.
                collect(v, named && !key.ends_with('s'), out);
            }
        }
        _ => {}
    }
}

impl Secrets {
    /// Removes every secret and counts the credentials found. A credential is
    /// recognised by its first characters, so a cut-off copy counts too.
    /// An encoded or split copy is not recognised.
    pub fn redact(&self, text: &str) -> (String, u64) {
        let (mut text, mut found) = (text.to_string(), 0);
        for token in &self.tokens {
            // Signed tokens share their opening characters with each other.
            let length = if token.starts_with("eyJ") { 64 } else { 24 };
            let prefix = token.get(..length).unwrap_or(token);
            let mut clean = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find(prefix) {
                found += 1;
                clean.push_str(&rest[..at]);
                clean.push_str("[redacted]");
                let tail = &rest[at..];
                let part = |c: char| c.is_ascii_alphanumeric() || "-_.~+/=".contains(c);
                rest = tail.trim_start_matches(part);
            }
            if !clean.is_empty() {
                clean.push_str(rest);
                text = clean;
            }
        }
        for id in &self.ids {
            text = text.replace(id.as_str(), "[redacted]");
        }
        (text, found)
    }

    #[cfg(target_os = "linux")]
    fn redact_bytes(&self, bytes: &[u8]) -> u64 {
        self.redact(&String::from_utf8_lossy(bytes)).1
    }

    /// Redacts every file below `dir` in place, by raw bytes for the check so
    /// that ordinary files are never rewritten. Links are not followed, but
    /// where they point is read. Restores permissions a run took away. An error
    /// means that something was not scanned.
    #[cfg(target_os = "linux")]
    pub fn scrub(&self, dir: &Path) -> Result<u64> {
        self.scrub_within(dir, &mut { MAX_SCANNED })
    }

    #[cfg(target_os = "linux")]
    fn scrub_within(&self, dir: &Path, left: &mut u64) -> Result<u64> {
        let at = |e: std::io::Error| format!("leak scan: {e}");
        let mut found = self.redact_bytes(&seal::attributes(dir).map_err(at)?);
        allow(dir, 0o700).map_err(at)?;
        for entry in std::fs::read_dir(dir).map_err(at)? {
            let entry = entry.map_err(at)?;
            let kind = entry.file_type().map_err(at)?;
            // A name is only counted. The caller sets the whole directory aside.
            found += self.redact(&entry.file_name().to_string_lossy()).1;
            if kind.is_dir() {
                found += self.scrub_within(&entry.path(), left)?;
                continue;
            }
            found += self.redact_bytes(&seal::attributes(&entry.path()).map_err(at)?);
            if kind.is_symlink() {
                let target = std::fs::read_link(entry.path()).map_err(at)?;
                let (clean, hits) = self.redact(&target.to_string_lossy());
                if hits > 0 {
                    std::fs::remove_file(entry.path()).map_err(at)?;
                    std::os::unix::fs::symlink(clean, entry.path()).map_err(at)?;
                }
                found += hits;
            } else if kind.is_file() {
                let size = entry.metadata().map_err(at)?.len();
                if size > MAX_FILE {
                    return Err("leak scan: a file is too large".into());
                }
                *left = left.checked_sub(size).ok_or("leak scan: too much output")?;
                allow(&entry.path(), 0o600).map_err(at)?;
                let bytes = std::fs::read(entry.path()).map_err(at)?;
                let text = String::from_utf8_lossy(&bytes);
                let (clean, hits) = self.redact(&text);
                if clean != text {
                    std::fs::write(entry.path(), clean).map_err(at)?;
                }
                found += hits;
            }
        }
        Ok(found)
    }
}

/// Limits for one file, which is read whole, and for one folder. Beyond them the
/// run is set aside. A run can make files of any length without filling the disk.
#[cfg(target_os = "linux")]
const MAX_FILE: u64 = 256 << 20;
#[cfg(target_os = "linux")]
const MAX_SCANNED: u64 = 1 << 30;

/// Gives the owner these permissions if some are missing.
#[cfg(target_os = "linux")]
fn allow(path: &Path, needed: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::symlink_metadata(path)?.permissions().mode();
    if mode & needed == needed {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | needed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::TempDir;

    fn home(file: &str, body: &Value) -> TempDir {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body.to_string()).unwrap();
        dir
    }

    #[test]
    fn claude_refresh_token_and_other_logins_stay_behind() {
        let dir = home(
            ".claude/.credentials.json",
            &json!({
                "claudeAiOauth": {
                    "accessToken": "synthetic-access-token-0001", "refreshToken": "synthetic-refresh-token-01",
                    "expiresAt": now_ms() + 3_600_000, "subscriptionType": "max"
                },
                "mcpOAuth": { "x": "synthetic-mcp-token-000001" }
            }),
        );
        let login = lend(Cli::Claude, dir.path(), 60_000).unwrap();
        let file = String::from_utf8(login.file).unwrap();
        assert!(file.contains("synthetic-access-token"));
        assert!(!file.contains("refresh") && !file.contains("mcp"));
        let secrets = &login.secrets;
        let clean = |s: &str| secrets.redact(s);
        assert_eq!(
            clean("a synthetic-refresh-token-01 b"),
            ("a [redacted] b".into(), 1)
        );
        assert_eq!(
            clean("cut synthetic-access-token-00"),
            ("cut [redacted]".into(), 1)
        );
        assert_eq!(clean("synthetic-access"), ("synthetic-access".into(), 0));
        assert!(
            lend(Cli::Claude, dir.path(), 7_200_000).is_err(),
            "expires too soon"
        );
    }

    #[test]
    fn codex_api_key_and_refresh_token_stay_behind() {
        // The payload is {"exp":4102444800}.
        let jwt = "e30.eyJleHAiOjQxMDI0NDQ4MDB9.sig";
        let mut body = json!({
            "auth_mode": "chatgpt", "OPENAI_API_KEY": "synthetic-api-key-0000001",
            "tokens": { "access_token": jwt, "refresh_token": "synthetic-refresh-token-02" }
        });
        let dir = home(".codex/auth.json", &body);
        let file = String::from_utf8(lend(Cli::Codex, dir.path(), 1).unwrap().file).unwrap();
        assert!(file.contains(jwt));
        assert!(!file.contains("synthetic-refresh") && !file.contains("synthetic-api"));
        body["auth_mode"] = json!("apikey");
        assert!(lend(Cli::Codex, home(".codex/auth.json", &body).path(), 1).is_err());
    }
}
