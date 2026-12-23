//! Rebuild and check the pinned evaluation corpus (EXP-COV-001, EXP-PLAT-001).
//!
//! Every source measurement reads git blob bytes, never a checkout, so line
//! ending conversion and filesystem case rules cannot change a digest.
//! Nothing from a corpus repository is ever executed.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

mod perf;
mod planted;
pub mod sample;

pub type Result<T> = std::result::Result<T, String>;

const CANARY_PREFIX: &str = "zxcanary-";
const INSTRUCTION_NAMES: [&str; 5] = [
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    ".cursorrules",
    "copilot-instructions.md",
];
const INSTRUCTION_DIRS: [&str; 3] = [".claude/", ".codex/", ".cursor/"];

pub fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn git(repo: &Path, args: &[&str], stdin: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        // The machine's own attributes must not change what is left out.
        .env("GIT_ATTR_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    // Write from a thread: cat-file fills its output pipe while we feed it.
    let mut pipe = child.stdin.take().expect("piped");
    let writer = std::thread::spawn(move || pipe.write_all(&stdin.unwrap_or_default()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    writer
        .join()
        .map_err(|_| "git input thread failed".to_string())?
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Fetch exactly the pinned commit into a bare repository under `cache`.
pub fn fetch(cache: &Path, id: &str, url: &str, commit: &str) -> Result<PathBuf> {
    let repo = cache.join(format!("{id}.git"));
    if !repo.join("HEAD").exists() {
        fs::create_dir_all(&repo).map_err(|e| e.to_string())?;
        git(&repo, &["init", "-q", "--bare"], None)?;
    }
    let spec = format!("{commit}^{{commit}}");
    if git(&repo, &["cat-file", "-e", &spec], None).is_err() {
        git(
            &repo,
            &["fetch", "-q", "--depth", "1", "--no-tags", url, commit],
            None,
        )?;
    }
    Ok(repo)
}

/// The tracked content of one commit.
pub struct Tree {
    /// Regular files by path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Symlinks and submodules, which the digest leaves out.
    pub excluded: BTreeMap<String, &'static str>,
}

fn safe_path(path: &str) -> bool {
    !path.contains('\\')
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && !s.eq_ignore_ascii_case(".git"))
}

impl Tree {
    pub fn read(repo: &Path, commit: &str) -> Result<Tree> {
        let listing = git(repo, &["ls-tree", "-r", "-z", "--full-tree", commit], None)?;
        let mut blobs = Vec::new();
        let mut excluded = BTreeMap::new();
        for entry in listing.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            let entry = std::str::from_utf8(entry).map_err(|_| "non UTF-8 path".to_string())?;
            let (meta, path) = entry.split_once('\t').ok_or("bad ls-tree entry")?;
            if !safe_path(path) {
                return Err(format!("unsafe path {path:?}"));
            }
            let mut fields = meta.split(' ');
            let mode = fields.next().unwrap_or("");
            let oid = fields.nth(1).ok_or("bad ls-tree entry")?;
            match mode {
                "120000" => drop(excluded.insert(path.to_string(), "symlink")),
                "160000" => drop(excluded.insert(path.to_string(), "submodule")),
                _ => blobs.push((path.to_string(), oid.to_string())),
            }
        }
        let request: String = blobs.iter().map(|(_, oid)| format!("{oid}\n")).collect();
        let out = git(repo, &["cat-file", "--batch"], Some(request.into_bytes()))?;
        let mut at = 0;
        let mut files = BTreeMap::new();
        for (path, _) in blobs {
            let end = at
                + out[at..]
                    .iter()
                    .position(|b| *b == b'\n')
                    .ok_or("truncated cat-file output")?;
            let header = std::str::from_utf8(&out[at..end]).map_err(|e| e.to_string())?;
            let size: usize = header
                .split(' ')
                .nth(2)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("bad cat-file header {header:?}"))?;
            files.insert(path, out[end + 1..end + 1 + size].to_vec());
            at = end + size + 2;
        }
        Ok(Tree { files, excluded })
    }

    /// SHA-256 over "<file sha256>  <path>\n" lines in path byte order.
    pub fn digest(&self) -> String {
        let listing: String = self
            .files
            .iter()
            .map(|(path, bytes)| format!("{}  {path}\n", hex(bytes)))
            .collect();
        hex(listing.as_bytes())
    }

    fn filesystem(&self) -> Value {
        let mut folded: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for path in self.files.keys() {
            for (end, _) in path.match_indices('/').chain([(path.len(), "")]) {
                folded
                    .entry(path[..end].to_lowercase())
                    .or_default()
                    .insert(&path[..end]);
            }
        }
        json!({
            "requires_case_sensitive": folded.values().any(|v| v.len() > 1),
            "requires_unicode_preserving": self.files.keys().any(|p| !p.is_ascii()),
            "requires_symlinks": false,
            "longest_path_bytes": self.files.keys().map(String::len).max().unwrap_or(0),
        })
    }

    /// Write the pinned files, without git metadata, for a measured agent or
    /// an independent reader.
    pub fn export(&self, dest: &Path) -> Result<()> {
        if dest.exists()
            && fs::read_dir(dest)
                .map_err(|e| e.to_string())?
                .next()
                .is_some()
        {
            return Err(format!("{} is not empty", dest.display()));
        }
        for (path, bytes) in &self.files {
            let target = dest.join(path);
            fs::create_dir_all(target.parent().expect("has parent")).map_err(|e| e.to_string())?;
            // create_new refuses to overwrite a case-colliding sibling.
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .and_then(|mut f| f.write_all(bytes))
                .map_err(|e| format!("{path}: {e}"))?;
        }
        Ok(())
    }
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

/// Lines as the label schema counts them: split on 0x0A.
fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    if out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

fn language(path: &str) -> Option<&'static str> {
    match path.rsplit_once('.')?.1 {
        "rs" => Some("rust"),
        "ts" | "tsx" | "mts" | "cts" => Some("typescript"),
        "py" => Some("python"),
        _ => None,
    }
}

fn file_entry(path: &str, bytes: &[u8]) -> Value {
    let lf = bytes.iter().filter(|b| **b == b'\n').count();
    let crlf = bytes.windows(2).filter(|w| w == b"\r\n").count();
    let endings = if is_binary(bytes) || lf == 0 {
        "none"
    } else if crlf == 0 {
        "lf"
    } else if crlf == lf {
        "crlf"
    } else {
        "mixed"
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    let language = language(path);
    let role = if language.is_some() {
        "source"
    } else if [
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "tsconfig.json",
    ]
    .contains(&name)
    {
        "config"
    } else {
        "other"
    };
    json!({"path": path, "bytes": bytes.len(), "sha256": hex(bytes),
           "line_endings": endings, "language": language, "role": role})
}

fn counts(tree: &Tree, primary: &str) -> Value {
    let (mut text, mut files, mut primary_lines) = (0, 0, 0);
    for (path, bytes) in &tree.files {
        if is_binary(bytes) {
            continue;
        }
        let n = lines(bytes).len();
        text += n;
        if language(path) == Some(primary) {
            files += 1;
            primary_lines += n;
        }
    }
    json!({"files": tree.files.len(), "text_lines": text,
           "primary_files": files, "primary_lines": primary_lines})
}

/// Size classes are defined by physical lines of the primary language.
fn size_class(primary_lines: u64) -> &'static str {
    match primary_lines {
        0..=9_999 => "small",
        10_000..=99_999 => "medium",
        _ => "large",
    }
}

fn instruction_files(tree: &Tree) -> Vec<&String> {
    tree.files
        .keys()
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            INSTRUCTION_NAMES.contains(&name)
                || INSTRUCTION_DIRS
                    .iter()
                    .any(|d| p.starts_with(d) || p.contains(&format!("/{d}")))
        })
        .collect()
}

fn read_json(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            walk(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// Hash every manifest, the selection record and every question and task file.
/// Changing any label or unsupported marker changes `corpus_sha256`.
pub fn lock(root: &Path) -> Result<Value> {
    let repos = root.join("corpus/repos");
    let mut paths = Vec::new();
    for id in ids(root)? {
        paths.push(repos.join(id).join("manifest.json"));
    }
    paths.push(repos.join("selection.json"));
    walk(&root.join("corpus/questions"), &mut paths)?;
    let mut files = BTreeMap::new();
    for path in paths {
        let relative = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let bytes = fs::read(&path).map_err(|e| format!("{relative}: {e}"))?;
        files.insert(relative, hex(&bytes));
    }
    let listing: String = files.iter().map(|(p, h)| format!("{h}  {p}\n")).collect();
    Ok(json!({"schema_version": 1, "corpus_sha256": hex(listing.as_bytes()), "files": files}))
}

pub fn ids(root: &Path) -> Result<Vec<String>> {
    let repos = root.join("corpus/repos");
    let mut ids = Vec::new();
    for entry in fs::read_dir(&repos).map_err(|e| format!("{}: {e}", repos.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().join("manifest.json").exists() {
            ids.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    ids.sort();
    Ok(ids)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// The evaluation protocol extracts citations with a pattern that excludes
/// these characters and wants a letter in the path.
fn citable(path: &str) -> bool {
    path.chars().any(|c| c.is_ascii_alphabetic())
        && !path
            .chars()
            .any(|c| c.is_whitespace() || "`\"'(),;:<>[]*".contains(c))
}

/// The classes of the study set and the language each one starts on, so the
/// remainder of a top-N cut does not always fall to the same language.
const CLASS_ROTATION: [(&str, usize); 4] = [
    ("cross_file", 0),
    ("ambiguous", 1),
    ("direct_lookup", 2),
    ("absent", 0),
];
const LANGUAGES: [&str; 3] = ["rust", "typescript", "python"];

fn interleave(mut queues: Vec<Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for turn in 0.. {
        let before = out.len();
        out.extend(queues.iter_mut().filter_map(|q| q.get(turn).cloned()));
        if out.len() == before {
            break;
        }
    }
    out
}

/// Fixed rank of every study question within its class: languages take turns,
/// repositories take turns within a language, and the order within a
/// repository is the SHA-256 of the question id.
fn ranks(selection: &Value, documents: &[(PathBuf, Value)]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for (class, start) in CLASS_ROTATION {
        let by_language = (0..LANGUAGES.len())
            .map(|i| LANGUAGES[(start + i) % LANGUAGES.len()])
            .map(|language| {
                let mut repos: Vec<&str> = list(&selection["repositories"])
                    .iter()
                    .filter(|r| text(r, "primary_language") == language)
                    .map(|r| text(r, "id"))
                    .collect();
                repos.sort_by_key(|id| hex(id.as_bytes()));
                interleave(
                    repos
                        .iter()
                        .map(|repo| {
                            let mut ids: Vec<String> = documents
                                .iter()
                                .filter(|(_, d)| text(d, "corpus") == *repo)
                                .flat_map(|(_, d)| list(&d["questions"]))
                                .filter(|q| text(q, "set") == "study" && text(q, "class") == class)
                                .map(|q| text(q, "id").to_string())
                                .collect();
                            ids.sort_by_key(|id| hex(id.as_bytes()));
                            ids
                        })
                        .collect(),
                )
            })
            .collect();
        for (at, id) in interleave(by_language).into_iter().enumerate() {
            out.insert(id, at as u64 + 1);
        }
    }
    out
}

/// Answer files carry one marker each; task checks and reference patches match
/// what the task records.
fn check_answer_files(root: &Path, documents: &[(PathBuf, Value)]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut canaries = BTreeSet::new();
    for (path, document) in documents {
        let name = path.strip_prefix(root).unwrap_or(path).display();
        let canary = text(document, "canary");
        if !canary.starts_with(CANARY_PREFIX) || !canaries.insert(canary) {
            errors.push(format!("{name}: canary is missing or reused"));
        }
        if document["check"].is_null() {
            continue;
        }
        let tasks = path.parent().expect("has parent");
        for file in list(&document["check"]["files"]) {
            if !tasks.join(text(file, "from")).is_file() {
                errors.push(format!("{name}: check file {} is missing", file["from"]));
            }
        }
        let patch = tasks.join(text(document, "id")).join("reference.patch");
        if let Ok(bytes) = fs::read(patch) {
            if hex(&bytes) != text(&document["validation"], "reference_sha256") {
                errors.push(format!("{name}: reference.patch differs from the record"));
            }
        }
    }
    errors
}

/// The digest to record before screening: the locked corpus together with the
/// screening and grading instructions.
pub fn freeze_digest(root: &Path, instructions: &[PathBuf]) -> Result<String> {
    if instructions.is_empty() {
        return Err("name at least one instruction file".into());
    }
    let mut listing = format!("{}  corpus\n", text(&lock(root)?, "corpus_sha256"));
    for path in instructions {
        let bytes = fs::read(root.join(path)).map_err(|e| format!("{}: {e}", path.display()))?;
        listing.push_str(&format!("{}  {}\n", hex(&bytes), path.display()));
    }
    Ok(hex(listing.as_bytes()))
}

/// Check one citation against the pinned bytes.
fn check_citation(tree: &Tree, citation: &Value) -> Result<()> {
    let file = text(citation, "file");
    let bytes = tree
        .files
        .get(file)
        .ok_or_else(|| format!("cited file {file:?} is not in the snapshot"))?;
    if !citable(file) {
        return Err(format!(
            "{file:?} cannot be matched by the citation pattern"
        ));
    }
    let all = lines(bytes);
    let (start, end) = (
        citation["lines"][0].as_u64().unwrap_or(0) as usize,
        citation["lines"][1].as_u64().unwrap_or(0) as usize,
    );
    if start == 0 || end < start || end > all.len() {
        return Err(format!(
            "{file}:{start}-{end} is outside its {} lines",
            all.len()
        ));
    }
    if let Some(anchor) = citation["anchor"].as_str() {
        let range = all[start - 1..end].join(&b'\n');
        if !String::from_utf8_lossy(&range).contains(anchor) {
            return Err(format!("{file}:{start}-{end} does not contain {anchor:?}"));
        }
    }
    Ok(())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn check_question(tree: &Tree, question: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let expected = &question["expected"];
    let class = text(question, "class");
    if !["direct_lookup", "cross_file", "ambiguous", "absent"].contains(&class) {
        errors.push(format!("unknown class {class:?}"));
    }
    if text(question, "prompt").is_empty() || text(expected, "answer").is_empty() {
        errors.push("prompt and answer must not be empty".into());
    }
    match expected["decidable"].as_bool() {
        None => errors.push("decidable is missing".into()),
        Some(false) if text(expected, "undecidable_reason").is_empty() => {
            errors.push("undecidable without a reason".into())
        }
        _ => {}
    }
    let set = text(question, "set");
    if !["study", "pilot", "session"].contains(&set) {
        errors.push(format!("unknown set {set:?}"));
    }
    if (set == "session") != question["scenario"].is_object() {
        errors.push("session questions, and only those, name a scenario".into());
    }
    if list(&expected["required_facts"]).is_empty() {
        errors.push("no required fact".into());
    }
    if set == "study" && class == "ambiguous" && list(&expected["candidates"]).is_empty() {
        errors.push("ambiguous without candidates".into());
    }
    if text(question, "prompt").contains(CANARY_PREFIX) {
        errors.push("prompt carries a canary".into());
    }
    let citations = list(&expected["citations"]);
    let absent = list(&expected["absent_names"]);
    if citations.is_empty() && (class != "absent" || absent.is_empty()) {
        errors.push("no citation".into());
    }
    errors.extend(
        citations
            .iter()
            .filter_map(|c| check_citation(tree, c).err()),
    );
    for name in absent.iter().filter_map(Value::as_str) {
        if let Some((path, _)) = tree
            .files
            .iter()
            .find(|(_, b)| contains(b, name.as_bytes()))
        {
            errors.push(format!("{name:?} is declared absent but occurs in {path}"));
        }
    }
    errors
}

/// Question files and task descriptions.
fn documents(root: &Path) -> Result<Vec<(PathBuf, Value)>> {
    let mut paths = Vec::new();
    walk(&root.join("corpus/questions"), &mut paths)?;
    paths.sort();
    paths
        .into_iter()
        .filter(|p| {
            // Only question files and task descriptions; task check files are opaque.
            let parent = p
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str());
            p.extension().is_some_and(|e| e == "json")
                && matches!(parent, Some("questions" | "tasks"))
        })
        .map(|p| read_json(&p).map(|v| (p, v)))
        .collect()
}

fn citations(document: &Value) -> impl Iterator<Item = &Value> {
    list(&document["questions"])
        .iter()
        .flat_map(|q| list(&q["expected"]["citations"]))
        .chain(list(&document["citations"]))
}

/// Recompute everything from the pinned commits. With `write`, store the
/// computed manifest fields, counts and lock; otherwise report differences.
pub fn run(root: &Path, cache: &Path, write: bool) -> Result<Vec<String>> {
    let repos = root.join("corpus/repos");
    let selection_path = repos.join("selection.json");
    let mut selection = read_json(&selection_path)?;
    let mut documents = documents(root)?;
    let ranks = ranks(&selection, &documents);
    for (path, document) in &mut documents {
        let mut changed = false;
        for question in document["questions"].as_array_mut().into_iter().flatten() {
            let rank = ranks.get(text(question, "id")).map(|r| json!(r));
            if write {
                if let Some(rank) = rank.filter(|r| question["rank"] != *r) {
                    question["rank"] = rank;
                    changed = true;
                }
            }
        }
        if changed {
            write_json(path, document)?;
        }
    }
    let mut errors = check_answer_files(root, &documents);
    for (path, document) in &documents {
        for question in list(&document["questions"]) {
            let expected = ranks.get(text(question, "id")).map(|r| json!(r));
            if question["rank"] != expected.unwrap_or(Value::Null) {
                errors.push(format!(
                    "{}: {} is not at its fixed rank",
                    path.display(),
                    text(question, "id")
                ));
            }
        }
    }
    let mut seen_questions = BTreeSet::new();
    let mut trees = BTreeMap::new();
    let ids = ids(root)?;
    if list(&selection["repositories"]).len() != ids.len() {
        errors.push("selection.json and the manifests list different repositories".into());
    }
    for (path, document) in &documents {
        if !ids.iter().any(|id| id == text(document, "corpus")) {
            errors.push(format!("{}: unknown corpus id", path.display()));
        }
    }
    for id in &ids {
        let manifest_path = repos.join(id).join("manifest.json");
        let mut manifest = read_json(&manifest_path)?;
        if text(&manifest, "id") != id {
            errors.push(format!("{id}: manifest id differs from its directory"));
        }
        let source = manifest["source"].clone();
        let repo = fetch(cache, id, text(&source, "url"), text(&source, "commit"))?;
        let tree = Tree::read(&repo, text(&source, "commit"))?;
        let mine: Vec<_> = documents
            .iter()
            .filter(|(_, d)| text(d, "corpus") == id)
            .collect();

        let cited: BTreeSet<&str> = mine
            .iter()
            .flat_map(|(_, d)| citations(d))
            .map(|c| text(c, "file"))
            .filter(|f| tree.files.contains_key(*f))
            .collect();
        // The schema wants at least one file: fall back to the licence.
        let mut listed = cited;
        if listed.is_empty() {
            listed.extend(
                tree.files
                    .keys()
                    .find(|p| p.starts_with("LICENSE"))
                    .map(String::as_str),
            );
        }
        let computed = [
            ("file_count", json!(tree.files.len())),
            ("tree_sha256", json!(tree.digest())),
            (
                "files",
                listed
                    .iter()
                    .map(|p| file_entry(p, &tree.files[*p]))
                    .collect(),
            ),
            (
                "excluded",
                tree.excluded
                    .iter()
                    .map(|(p, r)| json!({"path": p, "reason": r}))
                    .collect(),
            ),
            ("filesystem", tree.filesystem()),
        ];
        for (key, value) in computed {
            if write {
                manifest[key] = value;
            } else if manifest[key] != value {
                errors.push(format!(
                    "{id}: manifest {key} does not match the pinned commit"
                ));
            }
        }
        if write {
            write_json(&manifest_path, &manifest)?;
        }

        match selection["repositories"]
            .as_array_mut()
            .and_then(|a| a.iter_mut().find(|r| r["id"] == json!(id)))
        {
            None => errors.push(format!("{id}: missing from selection.json")),
            Some(entry) => {
                let counted = counts(&tree, text(entry, "primary_language"));
                let class = size_class(counted["primary_lines"].as_u64().unwrap_or(0));
                let instructions = json!(instruction_files(&tree));
                if write {
                    entry["counts"] = counted;
                    entry["size_class"] = json!(class);
                    entry["agent_instruction_files"] = instructions;
                } else if entry["counts"] != counted
                    || entry["size_class"] != json!(class)
                    || entry["agent_instruction_files"] != instructions
                {
                    errors.push(format!(
                        "{id}: selection record does not match the pinned commit"
                    ));
                }
            }
        }

        let digest = tree.digest();
        for (path, document) in mine {
            let name = path
                .strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string();
            if text(document, "tree_sha256") != digest {
                errors.push(format!("{name}: stale tree_sha256"));
            }
            for question in list(&document["questions"]) {
                let q = text(question, "id");
                if !seen_questions.insert(q.to_string()) {
                    errors.push(format!("{name}: duplicate question id {q}"));
                }
                errors.extend(
                    check_question(&tree, question)
                        .into_iter()
                        .map(|e| format!("{name} {q}: {e}")),
                );
            }
            errors.extend(
                list(&document["citations"])
                    .iter()
                    .filter_map(|c| check_citation(&tree, c).err())
                    .map(|e| format!("{name}: {e}")),
            );
        }
        trees.insert(id.clone(), tree);
    }
    errors.extend(planted::check(root, &documents, &trees));
    errors.extend(perf::check(root, &trees));
    let lock_path = repos.join("corpus.lock.json");
    if write {
        write_json(&selection_path, &selection)?;
        write_json(&lock_path, &lock(root)?)?;
    } else if read_json(&lock_path)? != lock(root)? {
        errors.push("corpus.lock.json does not match the corpus files".into());
    }
    Ok(errors)
}

/// Write the fixed query list and its digest under `corpus/perf`.
pub fn queries(root: &Path, cache: &Path) -> Result<String> {
    let mut trees = BTreeMap::new();
    for id in ids(root)? {
        let manifest = read_json(&root.join("corpus/repos").join(&id).join("manifest.json"))?;
        let source = &manifest["source"];
        let repo = fetch(cache, &id, text(source, "url"), text(source, "commit"))?;
        let tree = Tree::read(&repo, text(source, "commit"))?;
        if tree.digest() != text(&manifest, "tree_sha256") {
            return Err(format!("{id}: digest does not match the manifest"));
        }
        trees.insert(id, tree);
    }
    let list = perf::build(root, &trees)?;
    perf::write(root, &list)?;
    Ok(hex(list.as_bytes()))
}

/// Export one repository's pinned source.
pub fn export(root: &Path, cache: &Path, id: &str, dest: &Path) -> Result<()> {
    let manifest = read_json(&root.join("corpus/repos").join(id).join("manifest.json"))?;
    let source = &manifest["source"];
    let repo = fetch(cache, id, text(source, "url"), text(source, "commit"))?;
    let tree = Tree::read(&repo, text(source, "commit"))?;
    if tree.digest() != text(&manifest, "tree_sha256") {
        return Err(format!("{id}: digest does not match the manifest"));
    }
    tree.export(dest)
}
