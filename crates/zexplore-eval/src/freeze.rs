//! The digest frozen before the screen (protocol section 9.2, step 1): the
//! locked corpus together with the screening and grading instructions.
//!
//! It is what `zexplore-corpus freeze` prints for [`INSTRUCTIONS`], in that
//! order. `corpus.lock.json` has a digest of the same name that leaves the
//! instructions out, so the two are easy to mistake for each other.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

use crate::{Result, digest};

/// Each instruction file from the repository root, with the text this binary
/// sends. A file changed since the freeze therefore changes the digest.
pub const INSTRUCTIONS: [(&str, &str); 5] = [
    (
        "crates/zexplore-eval/prompts/grade-quality.md",
        include_str!("../prompts/grade-quality.md"),
    ),
    (
        "crates/zexplore-eval/prompts/grade-review.md",
        include_str!("../prompts/grade-review.md"),
    ),
    (
        "crates/zexplore-eval/prompts/grade-support.md",
        include_str!("../prompts/grade-support.md"),
    ),
    (
        "crates/zexplore-eval/prompts/question.txt",
        include_str!("../prompts/question.txt"),
    ),
    (
        "crates/zexplore-eval/prompts/screen.txt",
        include_str!("../prompts/screen.txt"),
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    /// The digest every run of a stage carries.
    pub corpus_sha256: String,
    /// The lock file's own digest, which a run must not carry.
    pub lock_sha256: String,
}

/// Recomputes the digest from the corpus on disk. A corpus that differs from
/// its lock, or holds a question file the lock does not, is an error.
pub fn frozen(corpus: &Path) -> Result<Frozen> {
    let root = corpus.join("..");
    let path = corpus.join("repos/corpus.lock.json");
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let bytes = std::fs::read(&path).map_err(|e| at(&e))?;
    let lock: Value = serde_json::from_slice(&bytes).map_err(|e| at(&e))?;
    let files = lock["files"].as_object().ok_or_else(|| at(&"no files"))?;
    let mut listing = String::new();
    let mut locked = BTreeSet::new();
    for (file, sha) in files {
        let sha = sha.as_str().ok_or_else(|| at(&"a digest is not text"))?;
        if digest::sha256_file(&root.join(file))? != sha {
            return Err(format!("{file} differs from corpus.lock.json"));
        }
        listing.push_str(&format!("{sha}  {file}\n"));
        locked.insert(file.as_str());
    }
    let lock_sha256 = digest::sha256(listing.as_bytes());
    if lock["corpus_sha256"] != lock_sha256.as_str() {
        return Err(at(&"its digest does not match its own list"));
    }
    let questions = corpus.join("questions");
    let entries = std::fs::read_dir(&questions).map_err(|e| at(&e))?;
    for entry in entries {
        let name = entry.map_err(|e| at(&e))?.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".json") && !locked.contains(&*format!("corpus/questions/{name}")) {
            return Err(format!(
                "corpus/questions/{name} is not in corpus.lock.json"
            ));
        }
    }
    let mut listing = format!("{lock_sha256}  corpus\n");
    for (path, text) in INSTRUCTIONS {
        listing.push_str(&format!("{}  {path}\n", digest::sha256(text.as_bytes())));
    }
    Ok(Frozen {
        corpus_sha256: digest::sha256(listing.as_bytes()),
        lock_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cov_001_the_frozen_digest_covers_more_than_the_lock() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let frozen = frozen(&corpus).unwrap();
        assert_ne!(frozen.corpus_sha256, frozen.lock_sha256);
    }
}
