//! The fixed query list for EXP-PERF-001. The rule is stated in
//! `corpus/perf/README.md`. It reads names with a plain lexical scan, so it
//! does not depend on any indexer that the list is used to time.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::{contains, hex, is_binary, language, lines, text, Result, Tree};

const SEED: &str = "zexp-36-queries-1";
const LIST: &str = "corpus/perf/queries.json";
const DIGEST: &str = "corpus/perf/queries.sha256";

#[derive(Default)]
struct Names {
    /// Defined name to the files that define it, one entry per defining line.
    defined: BTreeMap<String, Vec<String>>,
    /// Identifier to the number of source lines that hold it.
    lines: BTreeMap<String, u64>,
}

fn identifiers(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if !word(bytes[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && word(bytes[at]) {
            at += 1;
        }
        if !bytes[start].is_ascii_digit() {
            out.push((start, at));
        }
    }
    out
}

fn keywords(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &[
            "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "union",
        ],
        "typescript" => &[
            "function",
            "class",
            "interface",
            "type",
            "enum",
            "namespace",
            "const",
            "let",
            "var",
        ],
        _ => &["def", "class"],
    }
}

/// Words the language reserves, so a definition can never have them as a name.
fn reserved(language: &str) -> &'static str {
    match language {
        "rust" => {
            "as async await break const continue crate dyn else enum extern false fn for if \
             impl in let loop match mod move mut pub ref return self Self static struct super \
             trait true type unsafe use where while"
        }
        "typescript" => {
            "as break case catch class const continue debugger default delete do else enum export \
             extends false finally for function if import in instanceof new null return super \
             switch this throw true try typeof var void while with"
        }
        _ => {
            "False None True and as assert async await break class continue def del elif else \
             except finally for from global if import in is lambda nonlocal not or pass raise \
             return try while with yield"
        }
    }
}

/// How many bytes of `rest` open a string, and what closes it. A Rust character
/// literal is told from a lifetime by its closing quote.
fn string_opening(language: &str, rest: &[u8]) -> Option<(usize, Vec<u8>, bool)> {
    let quote = rest[0];
    match (language, quote) {
        ("python", b'"' | b'\'') if rest.starts_with(&[quote; 3]) => {
            Some((3, vec![quote; 3], true))
        }
        ("python" | "typescript", b'"' | b'\'') => Some((1, vec![quote], false)),
        ("typescript", b'`') => Some((1, vec![quote], true)),
        ("rust", b'"') => Some((1, vec![quote], true)),
        ("rust", b'r') => {
            let hashes = rest[1..].iter().take_while(|b| **b == b'#').count();
            (rest.get(1 + hashes) == Some(&b'"')).then(|| {
                let mut close = vec![b'"'];
                close.resize(1 + hashes, b'#');
                (2 + hashes, close, true)
            })
        }
        ("rust", b'\'') => {
            let escaped = rest.get(1) == Some(&b'\\');
            let short = rest.iter().skip(2).take(4).any(|b| *b == b'\'');
            (escaped || short).then(|| (1, vec![b'\''], false))
        }
        _ => None,
    }
}

/// The source with comments and strings blanked, newlines kept, so that words
/// in prose do not count as definitions.
fn code_only(language: &str, source: &[u8]) -> Vec<u8> {
    let mut out = source.to_vec();
    let mut at = 0;
    let blank = |out: &mut [u8], from: usize, to: usize| {
        for b in &mut out[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    while at < source.len() {
        let rest = &source[at..];
        let start = at;
        let line_comment = if language == "python" {
            rest.starts_with(b"#")
        } else {
            rest.starts_with(b"//")
        };
        let in_word = at > 0 && (source[at - 1].is_ascii_alphanumeric() || source[at - 1] == b'_');
        if line_comment {
            at += rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
        } else if language != "python" && rest.starts_with(b"/*") {
            let mut depth = 1;
            at += 2;
            while at < source.len() && depth > 0 {
                if source[at..].starts_with(b"*/") {
                    depth -= 1;
                    at += 2;
                } else if language == "rust" && source[at..].starts_with(b"/*") {
                    depth += 1;
                    at += 2;
                } else {
                    at += 1;
                }
            }
        } else if let Some((open, close, multiline)) =
            string_opening(language, rest).filter(|_| !(rest[0] == b'r' && in_word))
        {
            let raw = language == "rust" && rest[0] == b'r';
            at += open;
            while at < source.len() && !source[at..].starts_with(&close) {
                if !multiline && source[at] == b'\n' {
                    break;
                }
                at += if source[at] == b'\\' && !raw { 2 } else { 1 };
            }
            at = (at + close.len()).min(source.len());
        } else {
            at += 1;
            continue;
        }
        blank(&mut out, start, at.min(source.len()));
    }
    out
}

fn scan(tree: &Tree) -> Names {
    let mut names = Names::default();
    for (path, bytes) in &tree.files {
        let Some(language) = language(path).filter(|_| !is_binary(bytes)) else {
            continue;
        };
        let keywords = keywords(language);
        let reserved: BTreeSet<&str> = reserved(language).split_whitespace().collect();
        for line in lines(bytes) {
            let line = String::from_utf8_lossy(line);
            let unique: BTreeSet<&str> = identifiers(&line)
                .iter()
                .map(|&(a, b)| &line[a..b])
                .collect();
            for word in unique {
                *names.lines.entry(word.to_string()).or_default() += 1;
            }
        }
        for line in lines(&code_only(language, bytes)) {
            let line = String::from_utf8_lossy(line);
            for pair in identifiers(&line).windows(2) {
                let (keyword, name) = (&line[pair[0].0..pair[0].1], &line[pair[1].0..pair[1].1]);
                let between = line[pair[0].1..pair[1].0].trim();
                // A TypeScript variable inside a body is local, not a symbol.
                let local = language == "typescript"
                    && matches!(keyword, "const" | "let" | "var")
                    && !(line.starts_with(keyword) || line.starts_with("export "));
                // `value.type as Kind` reads a property; it defines nothing.
                let property = line[..pair[0].0].ends_with('.');
                if keywords.contains(&keyword)
                    && !property
                    && (between.is_empty() || between == "*")
                    && !local
                    && name.len() > 1
                    && !reserved.contains(name)
                {
                    names
                        .defined
                        .entry(name.to_string())
                        .or_default()
                        .push(path.clone());
                }
            }
        }
    }
    names
}

/// The seeded order: every random choice sorts by this.
fn key(repo: &str, stratum: &str, value: &str) -> String {
    hex(format!("{SEED}\n{repo}\n{stratum}\n{value}").as_bytes())
}

fn shuffled<'a>(
    repo: &str,
    stratum: &str,
    values: impl Iterator<Item = &'a String>,
) -> Vec<String> {
    let mut out: Vec<(String, String)> =
        values.map(|v| (key(repo, stratum, v), v.clone())).collect();
    out.sort();
    out.into_iter().map(|(_, v)| v).collect()
}

/// The `n` names with the highest count, ties by name bytes.
fn top<'a>(n: usize, counts: impl Iterator<Item = (&'a String, u64)>) -> Vec<String> {
    let mut out: Vec<(&String, u64)> = counts.collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    out.into_iter()
        .take(n)
        .map(|(name, _)| name.clone())
        .collect()
}

fn request(operation: &str, name: &str, path: Option<&str>) -> Value {
    let mut target = match operation {
        "search" => json!({"text": name}),
        _ => json!({"name": name}),
    };
    if let Some(path) = path {
        target["path"] = json!(path);
    }
    json!({"version": 1, "operation": operation, "target": target,
           "limits": {"results": 200, "wall_ms": 5000}})
}

/// The folders that hold a file, from the outermost to its own.
fn folders(path: &str) -> Vec<String> {
    let ends = path.match_indices('/').map(|(at, _)| at);
    ends.map(|at| path[..at].to_string()).collect()
}

/// The files that define a name exactly once, or every defining file if none does. A name that
/// its file defines twice is several symbols, and `references` then answers with candidates only.
fn single_definitions(paths: &[String]) -> Vec<&String> {
    let mut counts: BTreeMap<&String, usize> = BTreeMap::new();
    for path in paths {
        *counts.entry(path).or_default() += 1;
    }
    let once = counts.values().any(|&n| n == 1);
    counts
        .into_iter()
        .filter(|&(_, n)| !once || n == 1)
        .map(|(path, _)| path)
        .collect()
}

fn repository(id: &str, tree: &Tree) -> Result<(Vec<Value>, Vec<Value>)> {
    let names = scan(tree);
    let defined: Vec<&String> = names.defined.keys().collect();
    let path_of = |name: &str, stratum: &str| -> Option<String> {
        let paths = single_definitions(names.defined.get(name)?);
        shuffled(id, stratum, paths.into_iter()).into_iter().next()
    };
    let sample = |n: usize, stratum: &str, used: &BTreeSet<String>| -> Result<Vec<String>> {
        let pool = defined.iter().copied().filter(|name| !used.contains(*name));
        let mut out = shuffled(id, stratum, pool);
        if out.len() < n {
            return Err(format!("{id}: too few names for {stratum}"));
        }
        out.truncate(n);
        Ok(out)
    };
    let absent = |n: usize, stratum: &str| -> Result<Vec<String>> {
        let found: Vec<String> = shuffled(id, stratum, defined.iter().copied())
            .into_iter()
            .map(|base| format!("{base}_{}", &key(id, stratum, &base)[..6]))
            .filter(|name| {
                !tree
                    .files
                    .values()
                    .any(|bytes| contains(bytes, name.as_bytes()))
            })
            .take(n)
            .collect();
        if found.len() < n {
            return Err(format!("{id}: too few names for {stratum}"));
        }
        Ok(found)
    };

    let mut timed: Vec<(&str, &str, String, Option<String>)> = Vec::new();
    let mut used = BTreeSet::new();
    let mut add =
        |operation, stratum: &'static str, chosen: Vec<String>, used: &mut BTreeSet<_>| {
            for name in chosen {
                // An absent name has no defining file to point at.
                let path = path_of(&name, stratum).filter(|_| operation == "references");
                used.insert(name.clone());
                timed.push((operation, stratum, name, path));
            }
        };

    // Names shared by many definitions, asked of every operation.
    let common = top(5, names.defined.iter().map(|(n, p)| (n, p.len() as u64)));
    for (operation, stratum) in [
        ("definitions", "definitions-common"),
        ("references", "references-common"),
        ("search", "search-common"),
    ] {
        add(operation, stratum, common.clone(), &mut used);
    }
    // Names on many lines, so an answer is large. References need a definition.
    let occurrences = |name: &String| names.lines.get(name).copied().unwrap_or(0);
    let rest = |name: &&String| !common.contains(*name);
    add(
        "references",
        "references-many",
        top(
            5,
            defined
                .iter()
                .copied()
                .filter(rest)
                .map(|n| (n, occurrences(n))),
        ),
        &mut used,
    );
    add(
        "search",
        "search-many",
        top(
            5,
            names
                .lines
                .iter()
                .filter(|(n, _)| rest(n))
                .map(|(n, c)| (n, *c)),
        ),
        &mut used,
    );
    for (operation, stratum, count) in [
        ("definitions", "definitions-random", 15),
        ("references", "references-random", 10),
        ("search", "search-random", 10),
    ] {
        let chosen = sample(count, stratum, &used)?;
        add(operation, stratum, chosen, &mut used);
    }
    for (operation, stratum) in [
        ("definitions", "definitions-absent"),
        ("references", "references-absent"),
        ("search", "search-absent"),
    ] {
        add(operation, stratum, absent(5, stratum)?, &mut used);
    }

    // Every second reference that has a file asks in one folder around that file.
    let mut scopes = BTreeMap::new();
    let with_path = timed.iter().filter_map(|(_, stratum, name, path)| {
        let folders = folders(path.as_ref()?);
        (!folders.is_empty()).then_some((*stratum, name, folders))
    });
    for (stratum, name, folders) in with_path.skip(1).step_by(2) {
        let chosen = shuffled(id, &format!("{stratum} {name}"), folders.iter());
        scopes.insert((stratum, name.clone()), chosen[0].clone());
    }

    let mut warmup = Vec::new();
    for (operation, count) in [("definitions", 4), ("references", 3), ("search", 3)] {
        let stratum = format!("warmup-{operation}");
        for name in sample(count, &stratum, &used)? {
            let path = path_of(&name, &stratum).filter(|_| operation == "references");
            used.insert(name.clone());
            warmup.push(request(operation, &name, path.as_deref()));
        }
    }

    timed.sort_by_key(|(_, stratum, name, _)| key(id, "order", &format!("{stratum} {name}")));
    let number = |prefix: &str, at: usize| format!("{id}-{prefix}{:02}", at + 1);
    Ok((
        warmup
            .into_iter()
            .enumerate()
            .map(|(at, request)| json!({"id": number("w", at), "request": request}))
            .collect(),
        timed
            .iter()
            .enumerate()
            .map(|(at, (operation, stratum, name, path))| {
                let mut request = request(operation, name, path.as_deref());
                if let Some(folder) = scopes.get(&(*stratum, name.clone())) {
                    request["scope"] = json!([folder]);
                }
                json!({"id": number("q", at), "stratum": stratum,
                "counted": !stratum.ends_with("-absent"),
                "request": request,
                "scan": {
                    "defining_lines": names.defined.get(name).map_or(0, Vec::len),
                    "identifier_lines": names.lines.get(name).copied().unwrap_or(0),
                }})
            })
            .collect(),
    ))
}

/// The list file, byte for byte, from the pinned trees.
pub(crate) fn build(root: &Path, trees: &BTreeMap<String, Tree>) -> Result<String> {
    let mut repositories = Vec::new();
    for (id, tree) in trees {
        let manifest = crate::read_json(&root.join("corpus/repos").join(id).join("manifest.json"))?;
        let (warmup, timed) = repository(id, tree)?;
        repositories.push(json!({
            "id": id,
            "commit": text(&manifest["source"], "commit"),
            "tree_sha256": tree.digest(),
            "warmup": warmup,
            "timed": timed,
        }));
    }
    let list = json!({"schema_version": 1, "seed": SEED, "repositories": repositories});
    let mut out = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(out)
}

fn digest_line(list: &[u8]) -> String {
    format!("{}  queries.json\n", hex(list))
}

/// Write the list and its digest.
pub(crate) fn write(root: &Path, list: &str) -> Result<()> {
    for (path, content) in [
        (LIST, list.to_string()),
        (DIGEST, digest_line(list.as_bytes())),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?).map_err(|e| e.to_string())?;
        fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Compare the committed list and digest with what the pinned trees give.
/// A corpus without `corpus/perf` has no list to check.
pub(crate) fn check(root: &Path, trees: &BTreeMap<String, Tree>) -> Vec<String> {
    if !root.join("corpus/perf").is_dir() {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let list = fs::read(root.join(LIST)).unwrap_or_default();
    match build(root, trees) {
        Ok(built) if built.as_bytes() == list => {}
        Ok(_) => errors.push(format!("{LIST} is not what the pinned corpus gives")),
        Err(error) => errors.push(error),
    }
    if fs::read(root.join(DIGEST)).unwrap_or_default() != digest_line(&list).into_bytes() {
        errors.push(format!("{DIGEST} does not match {LIST}"));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-repository corpus with enough names to fill every stratum.
    fn synthetic(name: &str) -> (std::path::PathBuf, BTreeMap<String, Tree>) {
        let root = std::env::temp_dir().join(format!("zx-perf-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("corpus/repos/demo")).unwrap();
        fs::write(
            root.join("corpus/repos/demo/manifest.json"),
            r#"{"source": {"commit": "0"}}"#,
        )
        .unwrap();
        let source: String = (0..80)
            .map(|i| format!("def thing_{i}():\n    return thing_{}\n", i % 7))
            .collect();
        let files = BTreeMap::from([("src/inner/lib.py".to_string(), source.into_bytes())]);
        let tree = Tree {
            files,
            excluded: BTreeMap::new(),
        };
        (root, BTreeMap::from([("demo".to_string(), tree)]))
    }

    #[test]
    fn exp_perf_001_the_list_is_the_same_each_time_and_complete() {
        let (root, trees) = synthetic("build");
        let list = build(&root, &trees).unwrap();
        assert_eq!(list, build(&root, &trees).unwrap());
        let list: Value = serde_json::from_str(&list).unwrap();
        let repository = &list["repositories"][0];
        assert_eq!(repository["warmup"].as_array().unwrap().len(), 10);
        let timed = repository["timed"].as_array().unwrap();
        assert_eq!(timed.len(), 75);
        for operation in ["definitions", "references", "search"] {
            let of = |q: &&Value| q["request"]["operation"] == operation;
            assert_eq!(timed.iter().filter(of).count(), 25, "{operation}");
            let counted = timed.iter().filter(of).filter(|q| q["counted"] == true);
            assert_eq!(counted.count(), 20, "{operation}");
        }
        let in_folder = timed.iter().filter(|q| q["request"]["scope"].is_array());
        assert_eq!(in_folder.count(), 10);
        for query in timed {
            let (request, stratum) = (&query["request"], query["stratum"].as_str().unwrap());
            let target = &request["target"];
            let name = target["name"].as_str().or(target["text"].as_str()).unwrap();
            let present = contains(&trees["demo"].files["src/inner/lib.py"], name.as_bytes());
            assert_eq!(present, !stratum.ends_with("-absent"), "{stratum} {name}");
            assert_eq!(query["counted"], present);
            if let Some(folder) = request["scope"][0].as_str() {
                assert!(["src", "src/inner"].contains(&folder), "{folder}");
            }
            let defined_reference =
                request["operation"] == "references" && !stratum.ends_with("-absent");
            assert_eq!(target["path"].is_string(), defined_reference);
            assert_eq!(request["limits"]["results"], 200);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exp_perf_001_a_path_prefers_a_file_that_defines_the_name_once() {
        let paths = ["a.rs", "a.rs", "b.rs"].map(String::from);
        assert_eq!(single_definitions(&paths), ["b.rs"]);
        let paths = ["a.rs", "a.rs", "b.rs", "b.rs"].map(String::from);
        assert_eq!(single_definitions(&paths), ["a.rs", "b.rs"]);
    }

    #[test]
    fn exp_perf_001_changing_one_query_changes_the_digest_and_fails() {
        let (root, trees) = synthetic("edit");
        let list = build(&root, &trees).unwrap();
        write(&root, &list).unwrap();
        assert_eq!(check(&root, &trees), Vec::<String>::new());
        let edited = list.replacen("\"results\": 200", "\"results\": 1", 1);
        assert_ne!(digest_line(list.as_bytes()), digest_line(edited.as_bytes()));
        fs::write(root.join(LIST), edited).unwrap();
        assert_eq!(check(&root, &trees).len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    /// The ZE-M1 forms in the request contract of `docs/architecture.md`.
    #[test]
    fn exp_perf_001_every_committed_request_has_a_documented_form() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let list: Value = serde_json::from_slice(&fs::read(root.join(LIST)).unwrap()).unwrap();
        let keys = |v: &Value| {
            let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys.join(" ")
        };
        let (mut checked, mut in_folder) = (0, 0);
        for repository in list["repositories"].as_array().unwrap() {
            let queries = ["warmup", "timed"]
                .iter()
                .flat_map(|k| repository[k].as_array().unwrap());
            for query in queries {
                let request = &query["request"];
                let folder = request["scope"][0].as_str();
                let form = match folder {
                    Some(_) => "limits operation scope target version",
                    None => "limits operation target version",
                };
                assert_eq!(keys(request), form, "{query}");
                assert_eq!(request["version"], 1);
                assert_eq!(keys(&request["limits"]), "results wall_ms");
                let target = &request["target"];
                let (field, forms) = match request["operation"].as_str().unwrap() {
                    "definitions" | "references" => ("name", ["name", "name path"]),
                    "search" => ("text", ["text", "text"]),
                    other => panic!("{other}"),
                };
                assert!(forms.contains(&keys(target).as_str()), "{query}");
                // The symbol that is asked about is defined in the folder.
                if let Some(folder) = folder {
                    let path = target["path"].as_str().unwrap();
                    assert!(path.starts_with(&format!("{folder}/")), "{query}");
                    in_folder += 1;
                }
                let value = target[field].as_str().unwrap();
                assert!(
                    !value.is_empty() && !value.contains(['\n', '\r']),
                    "{query}"
                );
                checked += 1;
            }
        }
        assert_eq!((checked, in_folder), (9 * 85, 9 * 10));
    }

    #[test]
    fn exp_perf_001_the_committed_list_matches_its_digest() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let list = fs::read(root.join(LIST)).unwrap();
        assert_eq!(
            fs::read(root.join(DIGEST)).unwrap(),
            digest_line(&list).into_bytes()
        );
    }

    #[test]
    fn exp_perf_001_prose_is_not_a_definition() {
        for (language, source, kept, gone) in [
            (
                "rust",
                "fn real<'a>(x: &'a str) { '\\''; \"fn text\"; r#\"fn raw \" \"#; }\n// fn line\n/* /* fn nested */ */ struct After;",
                ["real", "After"].as_slice(),
                ["text", "raw", "line", "nested"].as_slice(),
            ),
            (
                "python",
                "def real():\n    \"\"\"\n    class Prose\n    \"\"\"\n    s = 'def quoted'  # def noted\nclass After: pass",
                ["real", "After"].as_slice(),
                ["Prose", "quoted", "noted"].as_slice(),
            ),
            (
                "typescript",
                "function real() { `type Template`; 'class Single' } // enum Line\n/* const Block */ class After {}",
                ["real", "After"].as_slice(),
                ["Template", "Single", "Line", "Block"].as_slice(),
            ),
        ] {
            let code = String::from_utf8(code_only(language, source.as_bytes())).unwrap();
            assert_eq!(code.len(), source.len());
            for word in kept {
                assert!(code.contains(word), "{language}: {word}: {code}");
            }
            for word in gone {
                assert!(!code.contains(word), "{language}: {word}: {code}");
            }
        }
    }
}
