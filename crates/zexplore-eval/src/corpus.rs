//! Offline fixture reader (EXP-COV-001, EXP-PLAT-001).
//!
//! Reads a corpus manifest, checks every byte it pins, and checks that each
//! labelled identity is where the labels say it is. It never parses source
//! and never uses the network.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

use crate::labels::{self, Labels};
use crate::{Result, digest, git, host};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub description: String,
    pub requirements: Vec<String>,
    pub languages: Vec<String>,
    pub source: Source,
    pub file_count: usize,
    pub tree_sha256: String,
    pub files: Vec<FileEntry>,
    pub excluded: Vec<Excluded>,
    pub filesystem: Needs,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Embedded {
        root: String,
    },
    Git {
        url: String,
        commit: String,
        licence: String,
        subdir: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
    pub line_endings: String,
    #[serde(deserialize_with = "labels::nullable")]
    pub language: Option<String>,
    pub role: Role,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Source,
    Generated,
    Config,
    Other,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excluded {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    pub requires_case_sensitive: bool,
    pub requires_unicode_preserving: bool,
    pub requires_symlinks: bool,
    pub longest_path_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    /// The host lacks something the fixture needs, so nothing was decided.
    Blocked,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub fixture: String,
    pub status: Status,
    pub tree_sha256: String,
    pub files: usize,
    /// Digest of the ordered labelled facts. Equal on every host for one fixture.
    pub labels_sha256: Option<String>,
    pub symbols: usize,
    pub edges: usize,
    pub queries: usize,
    pub symbol_ids: Vec<String>,
    pub problems: Vec<String>,
    pub host: host::Host,
}

pub fn read_manifest(path: &Path) -> Result<Manifest> {
    let manifest: Manifest = read_json(path)?;
    if manifest.schema_version != 1 {
        return Err(format!(
            "{}: unsupported schema_version {}",
            path.display(),
            manifest.schema_version
        ));
    }
    match manifest.malformed() {
        Some(what) => Err(format!("{}: {what} is malformed", path.display())),
        None => Ok(manifest),
    }
}

/// Lowercase words of letters and digits joined by single hyphens.
pub fn is_slug(s: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    s.split('-').all(word)
}

fn is_language(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+#-".contains(&b))
}

fn is_requirement(s: &str) -> bool {
    let parts: Vec<_> = s.split('-').collect();
    matches!(parts.as_slice(), ["EXP", area, number]
        if !area.is_empty() && area.bytes().all(|b| b.is_ascii_uppercase())
            && number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit()))
}

fn is_hex(s: &str, lengths: &[usize]) -> bool {
    lengths.contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn unique(items: &[String]) -> bool {
    items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

impl Manifest {
    /// Names the first field whose text breaks the schema's patterns.
    fn malformed(&self) -> Option<&'static str> {
        let source = match &self.source {
            Source::Embedded { root } => check_path(root).is_ok(),
            Source::Git {
                url,
                commit,
                licence,
                subdir,
            } => {
                url.starts_with("https://")
                    && is_hex(commit, &[40, 64])
                    && !licence.is_empty()
                    && subdir.as_ref().is_none_or(|d| check_path(d).is_ok())
            }
        };
        let languages = self.files.iter().filter_map(|f| f.language.as_ref());
        [
            (is_slug(&self.id), "id"),
            (!self.description.is_empty(), "description"),
            (
                self.requirements.iter().all(|r| is_requirement(r)),
                "requirements",
            ),
            (unique(&self.requirements), "requirements"),
            (
                !self.languages.is_empty() && unique(&self.languages),
                "languages",
            ),
            (
                self.languages
                    .iter()
                    .chain(languages)
                    .all(|l| is_language(l)),
                "a language",
            ),
            (source, "source"),
            (is_hex(&self.tree_sha256, &[64]), "tree_sha256"),
            (!self.files.is_empty(), "files"),
            (
                self.files.iter().all(|f| check_path(&f.path).is_ok()),
                "a file path",
            ),
        ]
        .into_iter()
        .find_map(|(good, what)| (!good).then_some(what))
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Verifies one fixture. `clone` holds the objects of a git source.
pub fn verify(manifest_path: &Path, clone: Option<&Path>) -> Result<Report> {
    let manifest = read_manifest(manifest_path)?;
    let dir = manifest_path.parent().unwrap_or(Path::new("."));
    let host = host::observe(&std::env::temp_dir())?;
    let mut problems = Vec::new();
    let mut blocked = Vec::new();

    let files = match load(&manifest, dir, clone, &host, &mut problems, &mut blocked) {
        Ok(files) => files,
        Err(e) if blocked.is_empty() => return Err(e),
        Err(e) => {
            blocked.push(e);
            BTreeMap::new()
        }
    };
    let tree_sha256 = check_bytes(&manifest, &files, &mut problems);
    let named = dir
        .canonicalize()
        .ok()
        .and_then(|d| Some(d.file_name()?.to_str()? == manifest.id));
    if named == Some(false) {
        problems.push(format!(
            "id {} differs from its directory name",
            manifest.id
        ));
    }

    let mut report = Report {
        fixture: manifest.id.clone(),
        status: Status::Pass,
        tree_sha256,
        files: files.len(),
        labels_sha256: None,
        symbols: 0,
        edges: 0,
        queries: 0,
        symbol_ids: Vec::new(),
        problems: Vec::new(),
        host,
    };
    let labels_path = dir.join("labels.json");
    if labels_path.exists() {
        let labels: Labels = read_json(&labels_path)?;
        let source = labels::Source {
            id: &manifest.id,
            tree_sha256: &manifest.tree_sha256,
            files: files.iter().map(|(p, f)| (p.as_str(), &*f.bytes)).collect(),
            parsed: manifest
                .files
                .iter()
                .filter(|f| f.language.is_some())
                .map(|f| f.path.as_str())
                .collect(),
        };
        problems.extend(labels.check(&source));
        report.labels_sha256 = Some(labels.digest());
        report.symbols = labels.symbols.len();
        report.edges = labels.edges.len();
        report.queries = labels.queries.len();
        report.symbol_ids = labels.symbols.into_iter().map(|s| s.id).collect();
    } else if matches!(manifest.source, Source::Embedded { .. }) {
        problems.push("labels.json is missing".into());
    }
    report.status = match (blocked.is_empty(), problems.is_empty()) {
        (false, _) => Status::Blocked,
        (true, false) => Status::Fail,
        (true, true) => Status::Pass,
    };
    report.problems = blocked.into_iter().chain(problems).collect();
    Ok(report)
}

/// Writes a source into an empty directory and returns its tree digest.
pub fn export(
    manifest: &Manifest,
    dir: &Path,
    clone: Option<&Path>,
    into: &Path,
) -> Result<String> {
    let host = host::observe(into.parent().unwrap_or(into))?;
    let (mut problems, mut blocked) = (Vec::new(), Vec::new());
    let files = load(manifest, dir, clone, &host, &mut problems, &mut blocked)?;
    let tree = check_bytes(manifest, &files, &mut problems);
    problems.extend(blocked);
    if !problems.is_empty() {
        return Err(format!(
            "{} does not match its manifest: {}",
            manifest.id,
            problems.join("; ")
        ));
    }
    for (path, file) in &files {
        let to = into.join(path);
        let parent = to.parent().expect("a file has a parent");
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(parent)?;
            std::fs::write(&to, &file.bytes)?;
            #[cfg(unix)]
            if file.executable {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))?;
            }
            Ok(())
        };
        write().map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(tree)
}

pub struct Loaded {
    pub bytes: Vec<u8>,
    pub executable: bool,
}

type Files = BTreeMap<String, Loaded>;

fn load(
    manifest: &Manifest,
    dir: &Path,
    clone: Option<&Path>,
    host: &host::Host,
    problems: &mut Vec<String>,
    blocked: &mut Vec<String>,
) -> Result<Files> {
    let mut files = Files::new();
    let mut excluded = BTreeSet::new();
    match &manifest.source {
        Source::Embedded { root } => {
            // Only an embedded fixture depends on the host filesystem to hold it.
            let fs = &host.filesystem;
            for (needed, have, what) in [
                (
                    manifest.filesystem.requires_case_sensitive,
                    fs.case_sensitive,
                    "a case-sensitive filesystem",
                ),
                (
                    manifest.filesystem.requires_unicode_preserving,
                    fs.unicode_preserving,
                    "a filesystem that preserves Unicode names",
                ),
                (
                    manifest.filesystem.requires_symlinks,
                    fs.symlinks,
                    "symbolic links",
                ),
            ] {
                if needed && have != Some(true) {
                    blocked.push(format!("this host does not provide {what}"));
                }
            }
            check_path(root)?;
            walk(&dir.join(root), "", &mut excluded, &mut |path, file| {
                let loaded = Loaded {
                    bytes: std::fs::read(file).map_err(|e| format!("{path}: {e}"))?,
                    executable: false,
                };
                files.insert(path, loaded);
                Ok(())
            })?;
        }
        Source::Git { commit, subdir, .. } => {
            let clone = clone.ok_or("a git source needs --git-dir <clone>")?;
            for entry in git::entries(clone, commit, subdir.as_deref())? {
                match entry {
                    git::Entry::File {
                        path,
                        bytes,
                        executable,
                    } => {
                        check_path(&path)?;
                        files.insert(path, Loaded { bytes, executable });
                    }
                    git::Entry::Symlink { path } => {
                        excluded.insert((path, "symlink".to_string()));
                    }
                    git::Entry::Submodule { path } => {
                        excluded.insert((path, "submodule".to_string()));
                    }
                }
            }
        }
    }
    let listed: BTreeSet<_> = manifest
        .excluded
        .iter()
        .map(|e| (e.path.clone(), e.reason.clone()))
        .collect();
    for (path, reason) in excluded.difference(&listed) {
        problems.push(format!("{path}: {reason} is not listed in excluded"));
    }
    for (path, reason) in listed.difference(&excluded) {
        problems.push(format!(
            "{path}: excluded as {reason} but not present as one"
        ));
    }
    Ok(files)
}

/// Tree digest of a workspace as it is now, without symbolic links or `.git`.
pub fn tree_of(dir: &Path) -> Result<String> {
    // Only the digests are kept: a run can leave more than fits in memory.
    let mut shas = Vec::new();
    walk(dir, "", &mut BTreeSet::new(), &mut |path, file| {
        if !path.starts_with(".git/") {
            shas.push((path, digest::sha256_file(file)?));
        }
        Ok(())
    })?;
    Ok(digest::tree(
        shas.iter().map(|(p, s)| (p.as_str(), s.as_str())),
    ))
}

fn walk(
    dir: &Path,
    prefix: &str,
    excluded: &mut BTreeSet<(String, String)>,
    each: &mut dyn FnMut(String, &Path) -> Result<()>,
) -> Result<()> {
    let at = |e: std::io::Error| format!("{}: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(at)? {
        let entry = entry.map_err(at)?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| format!("{}: a file name is not Unicode", dir.display()))?;
        let path = format!("{prefix}{name}");
        let kind = entry.file_type().map_err(at)?;
        if kind.is_symlink() {
            excluded.insert((path, "symlink".into()));
        } else if kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), excluded, each)?;
        } else if !kind.is_file() {
            // Reading a named pipe would wait for a writer that never comes.
            return Err(format!("{path}: not a regular file"));
        } else {
            each(path, &entry.path())?;
        }
    }
    Ok(())
}

/// Accepts only relative paths that stay below their root on every host.
fn check_path(path: &str) -> Result<()> {
    let bad = path.contains(['\\', '\0', '\n'])
        || path.split('/').any(|s| matches!(s, "" | "." | ".."))
        || (cfg!(windows) && path.contains(':'));
    if bad {
        Err(format!("{path:?} is not a safe relative path"))
    } else {
        Ok(())
    }
}

/// What a filesystem must support to hold these paths.
fn needs<'a>(paths: impl Iterator<Item = &'a String> + Clone, excluded: &[Excluded]) -> Needs {
    let folded: BTreeSet<_> = paths.clone().map(|p| p.to_lowercase()).collect();
    Needs {
        requires_case_sensitive: folded.len() != paths.clone().count(),
        requires_unicode_preserving: paths.clone().any(|p| !p.is_ascii()),
        requires_symlinks: excluded.iter().any(|e| e.reason == "symlink"),
        longest_path_bytes: paths.map(String::len).max().unwrap_or(0),
    }
}

fn fits_windows(path: &str) -> bool {
    path.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || port.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        !reserved
            && !part.ends_with(['.', ' '])
            && !part.contains(['<', '>', ':', '"', '|', '?', '*'])
    })
}

fn line_endings(bytes: &[u8]) -> &'static str {
    let lf = bytes.iter().filter(|b| **b == b'\n').count();
    let crlf = bytes.windows(2).filter(|w| w == b"\r\n").count();
    match (lf, crlf) {
        (0, _) => "none",
        (_, 0) => "lf",
        (l, c) if l == c => "crlf",
        _ => "mixed",
    }
}

fn check_bytes(manifest: &Manifest, files: &Files, problems: &mut Vec<String>) -> String {
    let mut seen = BTreeSet::new();
    let mut last: Option<&str> = None;
    for entry in &manifest.files {
        let path = entry.path.as_str();
        if last.is_some_and(|l| l.as_bytes() >= path.as_bytes()) {
            problems.push(format!("{path}: files are not in unique path order"));
        }
        last = Some(path);
        seen.insert(path);
        let Some(file) = files.get(path) else {
            problems.push(format!("{path}: missing"));
            continue;
        };
        let actual = digest::sha256(&file.bytes);
        if actual != entry.sha256 {
            problems.push(format!(
                "{path}: sha256 is {actual}, expected {}",
                entry.sha256
            ));
        }
        if file.bytes.len() != entry.bytes {
            problems.push(format!(
                "{path}: {} bytes, expected {}",
                file.bytes.len(),
                entry.bytes
            ));
        }
        let endings = line_endings(&file.bytes);
        if endings != entry.line_endings {
            problems.push(format!(
                "{path}: line endings are {endings}, expected {}",
                entry.line_endings
            ));
        }
    }
    if matches!(manifest.source, Source::Embedded { .. }) {
        for path in files.keys().filter(|p| !seen.contains(p.as_str())) {
            problems.push(format!("{path}: not listed in the manifest"));
        }
    }
    if files.len() != manifest.file_count {
        problems.push(format!(
            "{} files, expected {}",
            files.len(),
            manifest.file_count
        ));
    }
    let needs = needs(files.keys(), &manifest.excluded);
    if needs != manifest.filesystem {
        problems.push(format!("filesystem needs are {needs:?}"));
    }
    let composed: BTreeSet<String> = files.keys().map(|p| p.nfc().collect()).collect();
    if composed.len() != files.len() {
        problems.push("two paths differ only by Unicode normalization".into());
    }
    if matches!(manifest.source, Source::Embedded { .. }) {
        for path in files.keys().filter(|p| !fits_windows(p)) {
            problems.push(format!("{path}: cannot exist on Windows"));
        }
    }
    let shas: Vec<_> = files
        .iter()
        .map(|(p, f)| (p.as_str(), digest::sha256(&f.bytes)))
        .collect();
    let tree = digest::tree(shas.iter().map(|(p, s)| (*p, s.as_str())));
    if tree != manifest.tree_sha256 {
        problems.push(format!(
            "tree_sha256 is {tree}, expected {}",
            manifest.tree_sha256
        ));
    }
    tree
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ending_classes() {
        assert_eq!(line_endings(b"a"), "none");
        assert_eq!(line_endings(b"a\n"), "lf");
        assert_eq!(line_endings(b"a\r\n"), "crlf");
        assert_eq!(line_endings(b"a\r\nb\n"), "mixed");
    }

    #[test]
    fn paths_that_windows_cannot_hold() {
        assert!(fits_windows("src/console.rs") && fits_windows("a b/com10.x"));
        for bad in ["aux.rs", "a/NUL", "com1.txt", "a./b", "a:b"] {
            assert!(!fits_windows(bad), "{bad}");
        }
    }

    #[test]
    fn unsafe_paths_are_rejected() {
        for bad in ["/a", "../a", "a/../b", "a//b", "a\\b", "", "./a"] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(check_path("src/a b/é.rs").is_ok());
    }
}
