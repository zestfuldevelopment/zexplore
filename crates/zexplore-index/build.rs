//! Gives the library a digest of the code that decides what an index holds. The index's name has
//! it, so facts that other rules took from a file are never used again, also where the version
//! number stayed the same. An answer names it too, as part of its producers' versions.
use sha2::{Digest, Sha256};
use std::path::Path;

pub const SOURCES: [&str; 3] = ["src", "../zexplore-syntax/src", "../../Cargo.lock"];

fn add(path: &Path, hasher: &mut Sha256) {
    if path.is_dir() {
        let entries = std::fs::read_dir(path).expect("the sources can be listed");
        let mut below: Vec<_> = entries.map(|e| e.expect("an entry").path()).collect();
        below.sort();
        for path in below {
            add(&path, hasher);
        }
    } else {
        let bytes = std::fs::read(path).expect("a source can be read");
        // The length first, so that no two lists of files give the same input.
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
}

/// The same on every host and with every compiler, for the same bytes.
pub fn digest(paths: &[impl AsRef<Path>]) -> String {
    let mut hasher = Sha256::new();
    for path in paths {
        add(path.as_ref(), &mut hasher);
    }
    format!("{:x}", hasher.finalize())
}

fn main() {
    for path in SOURCES {
        println!("cargo::rerun-if-changed={path}");
    }
    println!("cargo::rustc-env=ZEXPLORE_RULES={}", digest(&SOURCES));
}
