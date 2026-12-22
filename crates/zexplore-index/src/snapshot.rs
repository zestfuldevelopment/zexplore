//! The bytes and settings that an answer describes (EXP-FRESH-002, EXP-FRESH-005).
//! See "Snapshot identity" in docs/architecture.md.
use serde::{Deserialize, Serialize};

/// The rule for a working tree. A digest means nothing without the name of its rule.
pub const WORKTREE_RULE: &str = "zexplore-worktree-1";

/// A SHA-256 digest as 64 lowercase hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256(String);

impl TryFrom<String> for Sha256 {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        let digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if text.len() == 64 && text.bytes().all(digit) {
            Ok(Sha256(text))
        } else {
            Err("a SHA-256 digest is 64 lowercase hexadecimal digits")
        }
    }
}
impl Sha256 {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<Sha256> for String {
    fn from(digest: Sha256) -> String {
        digest.0
    }
}

/// What was on disk in the authorized scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentState {
    ExactCommit,
    CommitPlusChanges,
    NotGit,
    Unknown,
}

/// The commit under the worktree. It describes the whole repository, whatever the scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    pub revision: String,
    pub tree_id: String,
    pub object_format: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub rule: String,
    pub digest: Sha256,
    pub configuration_digest: Sha256,
    /// As Git sees it, in the authorized scope. `None` is unknown and is written as `null`.
    pub uncommitted_changes: Option<bool>,
    pub content_state: ContentState,
    /// Only for a caller granted the whole repository. Setting it under a path-limited grant
    /// would reveal activity in files that the caller may not see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Base>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(base: Option<Base>) -> Snapshot {
        let digest = |c: &str| Sha256::try_from(c.repeat(64)).unwrap();
        Snapshot {
            rule: WORKTREE_RULE.into(),
            digest: digest("a"),
            configuration_digest: digest("0"),
            uncommitted_changes: None,
            content_state: ContentState::CommitPlusChanges,
            base,
        }
    }

    #[test]
    fn exp_fresh_005_a_limited_grant_shows_no_trace_of_the_base() {
        let json = serde_json::to_value(snapshot(None)).unwrap();
        assert!(json.get("base").is_none(), "{json}");
        assert!(json["uncommitted_changes"].is_null(), "{json}");
        assert_eq!(json["content_state"], "commit_plus_changes");
    }

    #[test]
    fn exp_fresh_005_a_snapshot_reads_back_unchanged() {
        let base = Base {
            revision: "1".repeat(40),
            tree_id: "2".repeat(40),
            object_format: "sha1".into(),
        };
        for snapshot in [snapshot(None), snapshot(Some(base))] {
            let json = serde_json::to_string(&snapshot).unwrap();
            assert_eq!(serde_json::from_str::<Snapshot>(&json).unwrap(), snapshot);
        }
    }

    #[test]
    fn exp_fresh_002_a_digest_is_checked_when_it_is_read() {
        for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"a".repeat(65)] {
            assert!(Sha256::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }
}
