//! The parts of `tsconfig.json`, `package.json` and `Cargo.toml` that say where modules are.
//!
//! All three are data from the repository. Nothing in them is run, and a part that cannot be
//! read is left out, so that its imports stay unresolved.

use super::patterns::Patterns;
use serde_json::Value;

#[cfg(test)]
thread_local! {
    pub(super) static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn probe() {
    PROBES.set(PROBES.get() + 1);
}

/// How many `extends` a `tsconfig.json` is followed through.
const MAX_EXTENDS: u32 = 16;

/// JSON with the comments and trailing commas that `tsconfig.json` allows.
pub(super) fn jsonc(bytes: &[u8]) -> Option<Value> {
    #[cfg(test)]
    PROBES.set(PROBES.get() + bytes.len());
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1 + usize::from(bytes[i] == b'\\');
                }
                i = (i + 1).min(bytes.len());
                out.extend_from_slice(&bytes[start..i]);
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
                    i += 1;
                }
                i += 2;
                out.push(b' ');
            }
            // A comma before a closing bracket is dropped when the bracket comes.
            byte @ (b'}' | b']') => {
                if let Some(last) = out.iter().rposition(|b: &u8| !b.is_ascii_whitespace())
                    && out[last] == b','
                {
                    out[last] = b' ';
                }
                out.push(byte);
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    let text = out.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&out);
    serde_json::from_slice(text).ok()
}

/// `dir` and `rest` as one relative path with no `.` or `..`, or `None` if it leaves the root.
pub(super) fn join(dir: &str, rest: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether the written path ends in `.`, `..` or `/`, which only a folder can be.
pub(super) fn names_a_folder(written: &str) -> bool {
    matches!(written.rsplit('/').next(), Some("" | "." | ".."))
}

/// [`join`], keeping a `/` at the end where the written path names a folder.
pub(super) fn joined(dir: &str, written: &str) -> Option<String> {
    let mut path = join(dir, written)?;
    if names_a_folder(written) {
        path.push('/');
    }
    Some(path)
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `dir` and every directory above it, the root (`""`) last.
pub(super) fn ancestors(dir: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(dir), |d| (!d.is_empty()).then(|| parent(d)))
}

/// What a `tsconfig.json` and the files it extends say about module names.
#[derive(Clone, Debug, Default)]
pub(super) struct TsConfig {
    /// The directory that `baseUrl` names.
    pub base_url: Option<String>,
    /// The suffixes to try before a source extension, in compiler order.
    pub suffixes: Vec<String>,
    /// The `paths` patterns with their targets, each target relative to the root.
    pub paths: Patterns,
}

/// Reads the `tsconfig.json` at `path`. `read` gives the bytes of a configuration file.
pub(super) fn tsconfig<'a>(
    path: &str,
    read: &mut dyn FnMut(&str) -> Option<&'a [u8]>,
) -> Option<TsConfig> {
    let mut chain = Vec::new();
    let mut queue = vec![(path.to_string(), 0)];
    while let Some((path, depth)) = queue.pop() {
        let Some(json) = read(&path).and_then(jsonc) else {
            continue;
        };
        if depth < MAX_EXTENDS && chain.len() < MAX_EXTENDS as usize {
            let bases = match &json["extends"] {
                Value::String(one) => vec![one.clone()],
                Value::Array(many) => {
                    let names = many.iter().filter_map(|v| v.as_str());
                    names.map(str::to_string).collect()
                }
                _ => Vec::new(),
            };
            // Later bases override earlier ones, so they are read first here.
            for base in bases {
                if let Some(found) = extended(parent(&path), &base, read) {
                    queue.push((found, depth + 1));
                }
            }
        }
        chain.push((path, json));
    }
    if chain.is_empty() {
        return None;
    }
    // The first that sets a value wins: the file itself, then what it extends.
    let mut base_url = None;
    let mut paths = None;
    let mut suffixes = None;
    for (path, json) in &chain {
        let options = &json["compilerOptions"];
        let dir = parent(path);
        if base_url.is_none()
            && let Some(url) = options["baseUrl"].as_str()
        {
            base_url = join(dir, url);
        }
        if suffixes.is_none()
            && let Some(list) = options["moduleSuffixes"].as_array()
        {
            suffixes = Some(
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            );
        }
        if paths.is_none()
            && let Some(map) = options["paths"].as_object()
        {
            // Relative to `baseUrl` if the same file sets one, and to the file otherwise.
            let own = options["baseUrl"].as_str().and_then(|url| join(dir, url));
            paths = Some((own, dir.to_string(), map.clone()));
        }
    }
    let mut indexed = Patterns::default();
    if let Some((own, dir, map)) = paths {
        let from = own.or_else(|| base_url.clone()).unwrap_or(dir);
        for (pattern, targets) in map {
            let targets = targets
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|t| joined(&from, t))
                .collect();
            indexed.add(&pattern, targets);
        }
    }
    Some(TsConfig {
        base_url,
        paths: indexed,
        suffixes: suffixes.unwrap_or_default(),
    })
}

/// The file that `extends` names. A package outside the repository is not found.
fn extended<'a>(
    dir: &str,
    name: &str,
    read: &mut dyn FnMut(&str) -> Option<&'a [u8]>,
) -> Option<String> {
    let dirs: Vec<String> = match name.starts_with('.') {
        true => vec![dir.to_string()],
        false => ancestors(dir)
            .filter_map(|d| join(d, "node_modules"))
            .collect(),
    };
    for dir in dirs {
        let Some(path) = join(&dir, name) else {
            continue;
        };
        for candidate in [
            path.clone(),
            format!("{path}.json"),
            format!("{path}/tsconfig.json"),
        ] {
            if candidate.ends_with(".json") && read(&candidate).is_some() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The parts of a manifest used for imports. A folder may have no package name.
pub(super) struct Package {
    pub dir: String,
    pub name: Option<String>,
    pub folder: Vec<String>,
    pub imports: Option<Patterns>,
    exports: Option<Patterns>,
    versions: Patterns,
    types: String,
    root: Vec<String>,
    main: Option<String>,
}

pub(super) struct PackageEntries {
    pub paths: Vec<String>,
    /// A type redirect leaves the ordinary runtime path available too.
    pub also_plain: bool,
    /// A working main replaces the implicit index at the package root.
    pub main: Option<String>,
}

impl Package {
    pub fn read(dir: &str, bytes: &[u8]) -> Option<Package> {
        let json = jsonc(bytes)?;
        let fields = |names: &[&str]| -> Vec<String> {
            names
                .iter()
                .filter_map(|&field| json[field].as_str().map(str::to_owned))
                .collect()
        };
        let types = ["types", "typings", "main"]
            .into_iter()
            .find_map(|field| json[field].as_str())
            .unwrap_or("index")
            .to_owned();
        let mut versions = Patterns::default();
        for rules in json["typesVersions"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            for (pattern, values) in rules.as_object().into_iter().flatten() {
                let targets = values
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                versions.add(pattern, targets);
            }
        }
        let mut folder = vec![types.clone()];
        folder.extend(fields(&["main", "module", "browser", "react-native"]));
        folder.extend(versions.paths(types.strip_prefix("./").unwrap_or(&types), false));
        let exports = match &json["exports"] {
            Value::Null => None,
            Value::Object(map) if map.keys().any(|k| k.starts_with('.')) => Some(conditional(map)),
            other => {
                let mut indexed = Patterns::default();
                let mut targets = Vec::new();
                conditions(other, &mut targets, 0);
                indexed.add(".", targets);
                Some(indexed)
            }
        };
        Some(Package {
            dir: dir.to_string(),
            name: json["name"].as_str().map(str::to_owned),
            folder,
            imports: json["imports"].as_object().map(conditional),
            exports,
            versions,
            types,
            root: fields(&[
                "types",
                "typings",
                "module",
                "main",
                "browser",
                "react-native",
            ]),
            main: json["main"].as_str().and_then(|path| join(dir, path)),
        })
    }

    /// The files that the package offers for `subpath`, which is "." or starts "./".
    pub fn entries(&self, subpath: &str) -> PackageEntries {
        let mut found = self
            .exports
            .as_ref()
            .map(|rules| rules.paths(subpath, true))
            .unwrap_or_default();
        if subpath == "." {
            found.extend_from_slice(&self.root);
        }
        let requested = subpath.strip_prefix("./").unwrap_or(&self.types);
        let versions = self
            .versions
            .paths(requested.strip_prefix("./").unwrap_or(requested), false);
        // Only TypeScript follows typesVersions. Unless exports controls the
        // runtime path, look for the plain subpath or root entry as well.
        let also_plain = !versions.is_empty() && self.exports.is_none();
        found.extend(versions);
        PackageEntries {
            paths: found.iter().filter_map(|e| join(&self.dir, e)).collect(),
            also_plain,
            main: if subpath == "." {
                self.main.clone()
            } else {
                None
            },
        }
    }
}

fn conditional(map: &serde_json::Map<String, Value>) -> Patterns {
    let mut indexed = Patterns::default();
    for (key, value) in map {
        let mut targets = Vec::new();
        conditions(value, &mut targets, 0);
        indexed.add_conditional(key, targets);
    }
    indexed
}

/// Every file in an `exports` or `imports` value, whatever conditions lead to it.
fn conditions(value: &Value, found: &mut Vec<String>, depth: u32) {
    match value {
        Value::String(path) => found.push(path.clone()),
        Value::Array(list) if depth < 8 => {
            for v in list {
                conditions(v, found, depth + 1);
            }
        }
        Value::Object(map) if depth < 8 => {
            // The source, where a package names it, comes before what is built from it.
            let first = ["source", "types", "import", "default"];
            for key in first {
                if let Some(v) = map.get(key) {
                    conditions(v, found, depth + 1);
                }
            }
            for (key, v) in map {
                if !first.contains(&key.as_str()) {
                    conditions(v, found, depth + 1);
                }
            }
        }
        _ => {}
    }
}

/// A `Cargo.toml` with a package.
#[derive(Clone, Debug)]
pub(super) struct Crate {
    /// The directory of the manifest.
    pub dir: String,
    /// The name that other crates use for the library.
    pub name: String,
    /// The library's root file.
    pub lib: String,
    /// Other root files that the manifest names.
    pub others: Vec<String>,
    /// The names that paths use for the crates it depends on.
    pub dependencies: Vec<String>,
}

impl Crate {
    pub fn read(dir: &str, bytes: &[u8]) -> Option<Crate> {
        let table: toml::Table = std::str::from_utf8(bytes).ok()?.parse().ok()?;
        let package = table.get("package")?.get("name")?.as_str()?;
        let lib = table.get("lib");
        let field = |key: &str| lib.and_then(|l| l.get(key)).and_then(|v| v.as_str());
        let name = field("name").map_or_else(|| package.replace('-', "_"), str::to_string);
        let lib = join(dir, field("path").unwrap_or("src/lib.rs"))?;
        let mut others = Vec::new();
        for targets in ["bin", "test", "example", "bench"] {
            let listed = table.get(targets).and_then(|t| t.as_array());
            for target in listed.into_iter().flatten() {
                if let Some(path) = target.get("path").and_then(|p| p.as_str()) {
                    others.extend(join(dir, path));
                }
            }
        }
        let platforms = table.get("target").and_then(|t| t.as_table());
        let mut tables = vec![&table];
        tables.extend(
            platforms
                .into_iter()
                .flatten()
                .filter_map(|p| p.1.as_table()),
        );
        let mut dependencies = Vec::new();
        for table in tables {
            for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
                let listed = table.get(kind).and_then(|t| t.as_table());
                let names = listed.into_iter().flatten().map(|d| d.0.replace('-', "_"));
                dependencies.extend(names);
            }
        }
        Some(Crate {
            dir: dir.to_string(),
            name,
            lib,
            others,
            dependencies,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_acc_001_comments_and_trailing_commas_are_allowed() {
        let text = br#"{ // one
            "a": "//not a comment", /* two, */
            "b": [1, 2,], }"#;
        let json = jsonc(text).unwrap();
        assert_eq!(json["a"], "//not a comment");
        assert_eq!(json["b"].as_array().unwrap().len(), 2);
        assert!(jsonc(b"{ /* open").is_none());
        assert!(jsonc(b"\"open").is_none());
    }

    #[test]
    fn exp_acc_001_a_path_does_not_leave_the_root() {
        assert_eq!(join("a/b", "../c/./d"), Some("a/c/d".to_string()));
        assert_eq!(join("", "../c"), None);
        assert_eq!(ancestors("a/b").collect::<Vec<_>>(), ["a/b", "a", ""]);
    }
}
