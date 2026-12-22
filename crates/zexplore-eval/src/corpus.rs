//! Offline fixture reader (EXP-COV-001, EXP-PLAT-001).
//!
//! Reads a corpus manifest, checks every byte it pins, and checks that each
//! labelled identity is where the labels say it is. It never parses source
//! and never uses the network.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
    pub language: Option<String>,
    pub role: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excluded {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    pub requires_case_sensitive: bool,
    pub requires_unicode_preserving: bool,
    pub requires_symlinks: bool,
    pub longest_path_bytes: usize,
}

/// The parts of a label file the reader checks. The schema owner's validator
/// covers the rest, so other fields are ignored here.
#[derive(Debug, Deserialize)]
struct Labels {
    schema_version: u32,
    corpus: String,
    tree_sha256: String,
    symbols: Vec<Symbol>,
    edges: Vec<Edge>,
    text_matches: Vec<TextMatch>,
    queries: Vec<Query>,
}

#[derive(Debug, Deserialize)]
struct Symbol {
    id: String,
    name: String,
    kind: String,
    file: String,
    line: usize,
    column: usize,
    extent: (usize, usize),
    container: Option<String>,
    #[serde(default)]
    declarations: Vec<Site>,
}

#[derive(Debug, Deserialize)]
struct Site {
    file: String,
    line: usize,
    column: usize,
    text: String,
}

#[derive(Debug, Deserialize)]
struct Edge {
    id: String,
    kind: String,
    from: String,
    site: Site,
    resolution: String,
    to: Option<String>,
    #[serde(default)]
    candidates: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct TextMatch {
    site: Site,
}

#[derive(Debug, Deserialize)]
struct Query {
    id: String,
    operation: String,
    name: Option<String>,
    subject: Option<String>,
    depth: Option<u32>,
    expected: Expected,
}

#[derive(Debug, Deserialize)]
struct Expected {
    completeness: String,
    results: Vec<Hit>,
    blockers: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Hit {
    symbol: Option<String>,
    edge: Option<String>,
    depth: Option<u32>,
    certainty: Option<String>,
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
    Ok(manifest)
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
        check_labels(&manifest, &labels, &files, &mut problems);
        report.labels_sha256 = Some(labels_digest(&labels));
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
            walk(&dir.join(root), "", &mut files, &mut excluded)?;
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
    let mut files = Files::new();
    walk(dir, "", &mut files, &mut BTreeSet::new())?;
    files.retain(|path, _| !path.starts_with(".git/"));
    let shas: Vec<_> = files
        .iter()
        .map(|(p, f)| (p.as_str(), digest::sha256(&f.bytes)))
        .collect();
    Ok(digest::tree(shas.iter().map(|(p, s)| (*p, s.as_str()))))
}

fn walk(
    dir: &Path,
    prefix: &str,
    files: &mut Files,
    excluded: &mut BTreeSet<(String, String)>,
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
            walk(&entry.path(), &format!("{path}/"), files, excluded)?;
        } else {
            let bytes = std::fs::read(entry.path()).map_err(|e| format!("{path}: {e}"))?;
            files.insert(
                path,
                Loaded {
                    bytes,
                    executable: false,
                },
            );
        }
    }
    Ok(())
}

/// Accepts only relative paths that stay below their root on every host.
fn check_path(path: &str) -> Result<()> {
    let bad = path.contains(['\\', '\0'])
        || path.split('/').any(|s| matches!(s, "" | "." | ".."))
        || (cfg!(windows) && path.contains(':'));
    if bad {
        Err(format!("{path:?} is not a safe relative path"))
    } else {
        Ok(())
    }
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
    let longest = files.keys().map(String::len).max().unwrap_or(0);
    if longest != manifest.filesystem.longest_path_bytes {
        problems.push(format!(
            "longest path is {longest} bytes, expected {}",
            manifest.filesystem.longest_path_bytes
        ));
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

/// Bytes from a 1-based line and byte column to the end of that line.
fn at(bytes: &[u8], line: usize, column: usize) -> Option<&[u8]> {
    bytes
        .split_inclusive(|b| *b == b'\n')
        .nth(line.checked_sub(1)?)?
        .get(column.checked_sub(1)?..)
}

fn check_labels(manifest: &Manifest, labels: &Labels, files: &Files, problems: &mut Vec<String>) {
    if labels.schema_version != 1 {
        problems.push(format!(
            "labels: unsupported schema_version {}",
            labels.schema_version
        ));
    }
    if labels.corpus != manifest.id {
        problems.push(format!(
            "labels are for {}, not {}",
            labels.corpus, manifest.id
        ));
    }
    if labels.tree_sha256 != manifest.tree_sha256 {
        problems.push("labels are stale: tree_sha256 differs from the manifest".into());
    }

    let mut ids = BTreeSet::new();
    for s in &labels.symbols {
        if !ids.insert(s.id.as_str()) {
            problems.push(format!("{}: duplicate symbol id", s.id));
        }
    }
    let mut edge_ids = BTreeSet::new();
    for e in &labels.edges {
        if !edge_ids.insert(e.id.as_str()) {
            problems.push(format!("{}: duplicate edge id", e.id));
        }
    }

    let mut check = |who: &str, file: &str, line: usize, column: usize, text: &str| {
        let found = files.get(file).and_then(|f| at(&f.bytes, line, column));
        if !found.is_some_and(|b| b.starts_with(text.as_bytes())) {
            problems.push(format!("{who}: {text:?} is not at {file}:{line}:{column}"));
        }
    };
    for s in &labels.symbols {
        // A module is its file, so no token names it.
        let text = if s.kind == "module" { "" } else { &s.name };
        check(&s.id, &s.file, s.line, s.column, text);
        for d in &s.declarations {
            check(&s.id, &d.file, d.line, d.column, &d.text);
        }
    }
    for e in &labels.edges {
        check(
            &e.id,
            &e.site.file,
            e.site.line,
            e.site.column,
            &e.site.text,
        );
    }
    for t in &labels.text_matches {
        check(
            "text match",
            &t.site.file,
            t.site.line,
            t.site.column,
            &t.site.text,
        );
    }

    for s in &labels.symbols {
        let lines = files
            .get(&s.file)
            .map_or(0, |f| f.bytes.split_inclusive(|b| *b == b'\n').count());
        let (first, last) = s.extent;
        if first < 1 || first > last || last > lines {
            problems.push(format!(
                "{}: extent {first}-{last} is outside {} lines",
                s.id, lines
            ));
        }
    }
    let mut known = |who: &str, id: &str, set: &BTreeSet<&str>| {
        if !set.contains(id) {
            problems.push(format!("{who}: {id} is not labelled"));
        }
    };
    for s in &labels.symbols {
        s.container.iter().for_each(|c| known(&s.id, c, &ids));
    }
    for e in &labels.edges {
        known(&e.id, &e.from, &ids);
        e.to.iter()
            .chain(&e.candidates)
            .for_each(|s| known(&e.id, s, &ids));
    }
    for q in &labels.queries {
        q.subject.iter().for_each(|s| known(&q.id, s, &ids));
        q.expected
            .blockers
            .iter()
            .for_each(|e| known(&q.id, e, &edge_ids));
        for hit in &q.expected.results {
            hit.symbol.iter().for_each(|s| known(&q.id, s, &ids));
            hit.edge.iter().for_each(|e| known(&q.id, e, &edge_ids));
        }
    }
}

/// One line per labelled fact in file order, so that reordering expected
/// results changes the digest.
fn labels_digest(labels: &Labels) -> String {
    let mut out = String::new();
    let mut line = |parts: &[&str]| {
        out.push_str(&parts.join("\t"));
        out.push('\n');
    };
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    let num = |v: Option<u32>| v.map_or_else(|| "-".into(), |n| n.to_string());
    for s in &labels.symbols {
        let pos = format!("{}:{}:{}", s.file, s.line, s.column);
        line(&["symbol", &s.id, &s.kind, &pos]);
    }
    for e in &labels.edges {
        let pos = format!("{}:{}:{}", e.site.file, e.site.line, e.site.column);
        line(&[
            "edge",
            &e.id,
            &e.kind,
            &e.from,
            &pos,
            &e.resolution,
            &opt(&e.to),
            &e.candidates.join(","),
        ]);
    }
    for q in &labels.queries {
        line(&[
            "query",
            &q.id,
            &q.operation,
            &opt(&q.name),
            &opt(&q.subject),
            &num(q.depth),
            &q.expected.completeness,
            &q.expected.blockers.join(","),
        ]);
        for h in &q.expected.results {
            line(&[
                "result",
                &opt(&h.symbol),
                &opt(&h.edge),
                &num(h.depth),
                &opt(&h.certainty),
            ]);
        }
    }
    digest::sha256(out.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_plat_001_positions_count_bytes_and_keep_cr() {
        let text = "é x\r\nsecond\n".as_bytes();
        assert_eq!(at(text, 1, 4), Some(&b"x\r\n"[..]));
        assert_eq!(at(text, 2, 1), Some(&b"second\n"[..]));
        assert_eq!(at(text, 3, 1), None);
        assert_eq!(at(text, 0, 1), None);
    }

    #[test]
    fn line_ending_classes() {
        assert_eq!(line_endings(b"a"), "none");
        assert_eq!(line_endings(b"a\n"), "lf");
        assert_eq!(line_endings(b"a\r\n"), "crlf");
        assert_eq!(line_endings(b"a\r\nb\n"), "mixed");
    }

    #[test]
    fn unsafe_paths_are_rejected() {
        for bad in ["/a", "../a", "a/../b", "a//b", "a\\b", "", "./a"] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(check_path("src/a b/é.rs").is_ok());
    }
}
