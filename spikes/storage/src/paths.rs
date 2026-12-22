//! File identity (EXP-PLAT-002). The identity is the spelling the directory listing or Git gave.
//! The collision key only finds spellings that some file systems treat as one file. It never
//! becomes an identity.
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

/// Approximates case folding with lowercase, so it is a diagnostic and not a file system rule.
pub fn collision_key(path: &str) -> String {
    path.nfd()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// Groups of distinct paths that a case-insensitive or normalizing file system could merge.
pub fn collisions<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<Vec<&'a str>> {
    let mut by: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for p in paths {
        by.entry(collision_key(p)).or_default().push(p);
    }
    by.into_values()
        .filter(|v| v.len() > 1)
        .map(|mut v| {
            v.sort();
            v
        })
        .collect()
}
