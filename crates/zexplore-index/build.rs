//! Gives the library a digest of the code that decides what an index holds. The index's name has
//! it, so facts that other rules took from a file are never used again, also where the version
//! number stayed the same.
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

fn add(path: &Path, hasher: &mut DefaultHasher) {
    if path.is_dir() {
        let entries = std::fs::read_dir(path).expect("the sources can be listed");
        let mut below: Vec<_> = entries.map(|e| e.expect("an entry").path()).collect();
        below.sort();
        for path in below {
            add(&path, hasher);
        }
    } else {
        std::fs::read(path)
            .expect("a source can be read")
            .hash(hasher);
    }
}

fn main() {
    let mut hasher = DefaultHasher::new();
    for path in ["src", "../zexplore-syntax/src", "../../Cargo.lock"] {
        println!("cargo::rerun-if-changed={path}");
        add(Path::new(path), &mut hasher);
    }
    println!("cargo::rustc-env=ZEXPLORE_RULES={:016x}", hasher.finish());
}
