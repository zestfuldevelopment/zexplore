//! The parts of `tsconfig.json`, `package.json` and `Cargo.toml` that say where modules are.
//!
//! All three are data from the repository. Nothing in them is run, and a part that cannot be
//! read is left out, so that its imports stay unresolved.

use serde_json::Value;

/// How many `extends` a `tsconfig.json` is followed through.
const MAX_EXTENDS: u32 = 16;

/// JSON with the comments and trailing commas that `tsconfig.json` allows.
pub(super) fn jsonc(bytes: &[u8]) -> Option<Value> {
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
    pub paths: Vec<(String, Vec<String>)>,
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
    let paths = paths.map_or_else(Vec::new, |(own, dir, map)| {
        let from = own.or_else(|| base_url.clone()).unwrap_or(dir);
        map.into_iter()
            .map(|(pattern, targets)| {
                let targets = targets.as_array().into_iter().flatten();
                let targets = targets
                    .filter_map(|t| t.as_str())
                    .filter_map(|t| joined(&from, t))
                    .collect();
                (pattern, targets)
            })
            .collect()
    });
    Some(TsConfig {
        base_url,
        paths,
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

/// A `package.json` that names itself.
#[derive(Clone, Debug)]
pub(super) struct Package {
    pub dir: String,
    pub name: String,
    json: Value,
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
        let name = json["name"].as_str()?.to_string();
        Some(Package {
            dir: dir.to_string(),
            name,
            json,
        })
    }

    /// The files that the package offers for `subpath`, which is `"."` or starts `"./"`, as
    /// paths from the root. They may be build output that is not there.
    pub fn entries(&self, subpath: &str) -> PackageEntries {
        let mut found = Vec::new();
        let exports = &self.json["exports"];
        match exports {
            Value::Object(map) if map.keys().any(|k| k.starts_with('.')) => {
                found = matching(map, subpath);
            }
            _ if subpath == "." => conditions(exports, "", &mut found, 0),
            _ => {}
        }
        if subpath == "." {
            for field in [
                "types",
                "typings",
                "module",
                "main",
                "browser",
                "react-native",
            ] {
                if let Some(entry) = self.json[field].as_str() {
                    found.push(entry.to_string());
                }
            }
        }
        let requested = subpath
            .strip_prefix("./")
            .unwrap_or_else(|| type_entry(&self.json));
        let versions = versioned(&self.json, requested);
        // Only TypeScript follows typesVersions. Unless exports controls the
        // runtime path, look for the plain subpath or root entry as well.
        let also_plain = !versions.is_empty() && exports.is_null();
        let main = match subpath {
            "." => self.json["main"]
                .as_str()
                .and_then(|path| join(&self.dir, path)),
            _ => None,
        };
        found.extend(versions);
        let paths = found.iter().filter_map(|e| join(&self.dir, e)).collect();
        PackageEntries {
            paths,
            also_plain,
            main,
        }
    }
}

/// A private specifier belongs to the nearest package, even one without a name.
pub(super) fn private_entries(bytes: &[u8], name: &str) -> Option<Vec<String>> {
    let json = jsonc(bytes)?;
    Some(matching(json["imports"].as_object()?, name))
}

/// Exact keys take priority. Retain all matching patterns when no exact key exists.
fn matching(map: &serde_json::Map<String, Value>, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(value) = map.get(name) {
        conditions(value, "", &mut found, 0);
    } else {
        for (key, value) in map {
            if let Some((before, after)) = key.split_once('*')
                && let Some(middle) = name
                    .strip_prefix(before)
                    .and_then(|r| r.strip_suffix(after))
            {
                conditions(value, middle, &mut found, 0);
            }
        }
    }
    found
}

pub(super) fn type_entry(json: &Value) -> &str {
    ["types", "typings", "main"]
        .into_iter()
        .find_map(|field| json[field].as_str())
        .unwrap_or("index")
}

/// All compiler versions matter. A star stands for the part left by the pattern.
pub(super) fn versioned(json: &Value, name: &str) -> Vec<String> {
    let name = name.strip_prefix("./").unwrap_or(name);
    let mut result = Vec::new();
    for rules in json["typesVersions"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        for (pattern, values) in rules.as_object().into_iter().flatten() {
            let matched = match pattern.split_once('*') {
                Some((before, after)) => name
                    .strip_prefix(before)
                    .and_then(|s| s.strip_suffix(after)),
                None => (pattern == name).then_some(""),
            };
            if let Some(part) = matched {
                for value in values
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    result.push(value.replace('*', part));
                }
            }
        }
    }
    result
}

/// Every file in an `exports` or `imports` value, whatever conditions lead to it.
fn conditions(value: &Value, star: &str, found: &mut Vec<String>, depth: u32) {
    match value {
        Value::String(path) => found.push(path.replace('*', star)),
        Value::Array(list) if depth < 8 => {
            for v in list {
                conditions(v, star, found, depth + 1);
            }
        }
        Value::Object(map) if depth < 8 => {
            // The source, where a package names it, comes before what is built from it.
            let first = ["source", "types", "import", "default"];
            for key in first {
                if let Some(v) = map.get(key) {
                    conditions(v, star, found, depth + 1);
                }
            }
            for (key, v) in map {
                if !first.contains(&key.as_str()) {
                    conditions(v, star, found, depth + 1);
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
