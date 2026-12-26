//! Which file, or directory, a module name stands for.

use super::config::{self, ancestors, join, joined, names_a_folder, parent};
use super::{Item, Key, World, lookup::Trail};
use crate::facts::Language;

/// What a module name leads to.
pub(super) enum Module {
    Found {
        item: Item,
        /// Reached by convention or one of several possible sources.
        guessed: bool,
    },
    /// Not part of the snapshot.
    External,
    /// It should be part of the snapshot, and is not there.
    Missing,
}

fn found(item: Item) -> Module {
    Module::Found {
        item,
        guessed: false,
    }
}

/// Keep the first link and collect other sources separately. A second way to the
/// same file changes neither the link nor its evidence.
#[derive(Default)]
struct Sources {
    files: Vec<usize>,
    guessed: bool,
    unread: bool,
}

impl Sources {
    fn add(&mut self, file: usize, guessed: bool) {
        if self.files.is_empty() {
            self.guessed = guessed;
        }
        if !self.files.contains(&file) {
            self.files.push(file);
        }
    }

    fn module(self, trail: &mut Trail, absent: Module) -> Module {
        let Some(&first) = self.files.first() else {
            return absent;
        };
        let item = Item::File(first);
        let ambiguous = self.files.len() > 1 || self.unread;
        if ambiguous {
            trail.guessed = true;
            for file in self.files {
                trail.alternatives.insert((item, Item::File(file)));
            }
        }
        Module::Found {
            item,
            guessed: self.guessed || ambiguous,
        }
    }
}

impl World<'_> {
    /// The file at `path` in the language, and the fact that it was looked for.
    pub(super) fn file_at(&self, path: &str, language: Language) -> Option<usize> {
        self.note(Key::File(path.to_string()));
        self.by_path
            .get(path)
            .copied()
            .filter(|f| self.files[*f].facts.language == language)
    }

    /// The file or package directory that the Python module `dotted` is, below `root`.
    fn python_at(&self, root: &str, dotted: &str) -> Option<Item> {
        let path = join(root, &dotted.replace('.', "/"))?;
        for candidate in [format!("{path}.py"), format!("{path}/__init__.py")] {
            let candidate = candidate.trim_start_matches('/');
            if let Some(f) = self.file_at(candidate, Language::Python) {
                return Some(Item::File(f));
            }
        }
        self.note(Key::File(format!("{path}/")));
        self.python_dirs.binary_search(&path).ok().map(Item::Dir)
    }

    /// The module `name` as Python file `file` writes it, such as `..a.b` or `a.b`.
    pub(super) fn python_module(&self, file: usize, name: &str) -> Module {
        let dir = parent(&self.files[file].path);
        let dots = name.len() - name.trim_start_matches('.').len();
        let rest = &name[dots..];
        if dots > 0 {
            let mut base = dir;
            for _ in 1..dots {
                if base.is_empty() {
                    return Module::Missing;
                }
                base = parent(base);
            }
            let item = match rest.is_empty() {
                true => self.python_package(base),
                false => self.python_at(base, rest),
            };
            return item.map_or(Module::Missing, found);
        }
        // The directory above the importer's outermost package, then the usual roots.
        let top = ancestors(dir).find(|d| {
            let init = join(d, "__init__.py").unwrap_or_default();
            self.file_at(&init, Language::Python).is_none()
        });
        let mut roots = vec![top.unwrap_or(""), "", "src"];
        roots.dedup();
        let head = rest.split('.').next().unwrap_or(rest);
        let mut matches = Vec::new();
        for root in roots {
            if self.python_at(root, head).is_some() {
                matches.push(self.python_at(root, rest));
            }
        }
        match matches.as_slice() {
            [] => Module::External,
            [first, others @ ..] => match first {
                Some(item) => Module::Found {
                    item: *item,
                    guessed: others.iter().any(|o| o.is_some_and(|o| o != *item)),
                },
                None => Module::Missing,
            },
        }
    }

    /// The package that the directory `dir` is.
    pub(super) fn python_package(&self, dir: &str) -> Option<Item> {
        let init = join(dir, "__init__.py")?;
        if let Some(f) = self.file_at(&init, Language::Python) {
            return Some(Item::File(f));
        }
        let dir = dir.to_string();
        self.python_dirs.binary_search(&dir).ok().map(Item::Dir)
    }

    /// Record the usual link before considering compiler and runtime alternatives.
    fn typescript_at(
        &self,
        path: &str,
        suffixes: &[String],
        guessed: bool,
        sources: &mut Sources,
    ) -> bool {
        let Some(folder) = join("", path) else {
            return false;
        };
        let manifest = join(&folder, "package.json").unwrap();
        self.note(Key::File(manifest.clone()));
        let json = self.project.config(&manifest);
        let file = if names_a_folder(path) {
            None
        } else {
            self.typescript_file(path, &["ts", "tsx", "d.ts"])
        };
        let declaration = file.is_some_and(|f| self.files[f].path.ends_with(".d.ts"));
        let index = || self.typescript_index(&folder);
        let sibling = || self.typescript_file(&folder, &["ts", "tsx", "d.ts", "mts", "cts"]);
        let first = match json {
            Some(_) => sibling().or_else(index),
            None if names_a_folder(path) => index(),
            None => file
                .or_else(index)
                .or_else(|| self.typescript_file(path, &["mts", "cts"])),
        };
        let mut found = first.is_some();
        if let Some(f) = first {
            sources.add(f, guessed);
        }
        if !suffixes.is_empty() {
            let selected = (!names_a_folder(path))
                .then(|| self.compiler_file(path, suffixes))
                .flatten()
                .or_else(|| self.compiler_file(&join(&folder, "index")?, suffixes));
            if let Some(f) = selected {
                sources.add(f, guessed);
                found = true;
            }
        }
        if file.is_some() && !declaration {
            return found;
        }
        if let Some(bytes) = json {
            let Some(value) = config::jsonc(bytes) else {
                sources.unread = true;
                return found;
            };
            // A folder entry is a file or an index. Never re-enter the manifest:
            // "." and "../m" can name the file beside the folder.
            let types = config::type_entry(&value);
            let versions = config::versioned(&value, types);
            for name in [
                Some(types),
                value["main"].as_str(),
                value["module"].as_str(),
                value["browser"].as_str(),
                value["react-native"].as_str(),
            ]
            .into_iter()
            .flatten()
            .chain(versions.iter().map(String::as_str))
            {
                let Some(entry) = join(&folder, name) else {
                    continue;
                };
                let direct = self
                    .compiler_file(&entry, &[])
                    .or_else(|| self.typescript_index(&entry));
                let mut selected = direct;
                if !suffixes.is_empty()
                    && let Some(f) = self.compiler_file(&entry, suffixes)
                {
                    sources.add(f, guessed);
                    found = true;
                }
                if selected.is_none()
                    && let Some(path) = built_source(&folder, &entry)
                {
                    selected = self
                        .compiler_file(&path, &[])
                        .or_else(|| self.typescript_index(&path));
                }
                if let Some(f) = selected.or_else(index) {
                    sources.add(f, guessed || direct.is_none() && selected.is_some());
                    found = true;
                }
            }
        } else if declaration && let Some(f) = index() {
            sources.add(f, guessed);
        }
        found
    }

    /// An entry cannot silently change module format. In particular, neither
    /// "./two" nor "./two.mjs" can stand for every TypeScript extension.
    fn compiler_file(&self, path: &str, suffixes: &[String]) -> Option<usize> {
        let extensions = [
            (".d.ts", &["d.ts"][..]),
            (".ts", &["ts"]),
            (".tsx", &["tsx"]),
            (".mts", &["mts"]),
            (".cts", &["cts"]),
            (".mjs", &["mts", "d.mts"]),
            (".cjs", &["cts", "d.cts"]),
            (".js", &["ts", "tsx", "d.ts"]),
            (".jsx", &["tsx", "ts", "d.ts"]),
        ];
        let (base, extensions) = extensions
            .into_iter()
            .find_map(|(end, choices)| Some((path.strip_suffix(end)?, choices)))
            .unwrap_or((path, &["ts", "tsx", "d.ts"]));
        for ext in extensions {
            let at =
                |suffix: &str| self.file_at(&format!("{base}{suffix}.{ext}"), Language::TypeScript);
            if suffixes.is_empty() {
                if let Some(f) = at("") {
                    return Some(f);
                }
            } else if let Some(f) = suffixes.iter().find_map(|suffix| at(suffix)) {
                return Some(f);
            }
        }
        None
    }

    /// The file that `path` stands for, with one of `added` after it where it has no extension.
    fn typescript_file(&self, path: &str, added: &[&str]) -> Option<usize> {
        let ts = Language::TypeScript;
        // This order is right only while JavaScript is not read. Where `a.js` and `a.ts` both
        // exist, `./a.js` means `a.ts`: once `.js` files are read, the literal file must be
        // tried after the TypeScript ones.
        if let Some(f) = self.file_at(path, ts) {
            return Some(f);
        }
        // `./a.js` is written for what `./a.ts` builds, and `./a.mjs` for what `./a.mts` does.
        let stem = [
            (".js", ["ts", "tsx", "d.ts"].as_slice()),
            (".jsx", &["tsx", "ts", "d.ts"]),
            (".mjs", &["mts"]),
            (".cjs", &["cts"]),
        ]
        .into_iter()
        .find_map(|(written, own)| Some((path.strip_suffix(written)?, own)));
        if let Some((stem, own)) = stem {
            let others = ["ts", "tsx", "d.ts", "mts", "cts"];
            for extension in own.iter().chain(&others) {
                if let Some(f) = self.file_at(&format!("{stem}.{extension}"), ts) {
                    return Some(f);
                }
            }
        }
        for extension in added {
            if let Some(f) = self.file_at(&format!("{path}.{extension}"), ts) {
                return Some(f);
            }
        }
        None
    }

    fn typescript_index(&self, dir: &str) -> Option<usize> {
        ["index.ts", "index.tsx", "index.d.ts"]
            .into_iter()
            .find_map(|index| self.file_at(&join(dir, index)?, Language::TypeScript))
    }

    /// An entry under a build directory may stand for a source file. Only look
    /// under src if the written path has no source of its own.
    fn package_entry(
        &self,
        dir: &str,
        entry: &str,
        suffixes: &[String],
        sources: &mut Sources,
    ) -> bool {
        self.typescript_at(entry, suffixes, false, sources)
            || built_source(dir, entry)
                .is_some_and(|path| self.typescript_at(&path, suffixes, true, sources))
    }

    fn private_module(&self, dir: &str, name: &str, suffixes: &[String], sources: &mut Sources) {
        for dir in ancestors(dir) {
            let Some(path) = join(dir, "package.json") else {
                continue;
            };
            self.note(Key::File(path.clone()));
            let Some(bytes) = self.project.config(&path) else {
                continue;
            };
            let Some(entries) = config::private_entries(bytes, name) else {
                sources.unread = true;
                break;
            };
            for entry in entries {
                if entry.starts_with("./") {
                    if let Some(path) = join(dir, &entry) {
                        self.package_entry(dir, &path, suffixes, sources);
                    }
                } else if entry.starts_with('#') {
                    // A chain of aliases can lead back to this import.
                    sources.unread = true;
                } else {
                    self.package_module(&entry, suffixes, sources);
                }
            }
            break;
        }
    }

    fn package_module(&self, name: &str, suffixes: &[String], sources: &mut Sources) -> Option<()> {
        let package = self
            .packages
            .iter()
            .filter(|p| {
                name.strip_prefix(&p.name)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .max_by_key(|p| p.name.len())?;
        self.note(Key::File(
            join(&package.dir, "package.json").unwrap_or_default(),
        ));
        let rest = name[package.name.len()..].trim_start_matches('/');
        let subpath = match rest.is_empty() {
            true => ".".to_string(),
            false => format!("./{rest}"),
        };
        let entries = package.entries(&subpath);
        let mut also_plain = entries.also_plain;
        for entry in entries.paths {
            if self.package_entry(&package.dir, &entry, suffixes, sources)
                && entries.main.as_ref() == Some(&entry)
            {
                also_plain = false;
            }
        }
        if !also_plain && !sources.files.is_empty() {
            return Some(());
        }
        // A path mapping or type redirect may already have found the compiler's
        // file. Try the runtime path independently, using src only as a fallback.
        // Keep the old src-first guess for roots with no entry at all.
        let source = join(&package.dir, "src")?;
        let name = if rest.is_empty() { "index" } else { rest };
        let mut paths = [join(&package.dir, name), join(&source, name)];
        if rest.is_empty() && !also_plain {
            paths.reverse();
        }
        for path in paths.into_iter().flatten() {
            if self.typescript_at(&path, suffixes, true, sources) {
                break;
            }
        }
        Some(())
    }

    /// The module `name` as TypeScript file `file` writes it.
    pub(super) fn typescript_module(&self, file: usize, name: &str, trail: &mut Trail) -> Module {
        let dir = parent(&self.files[file].path);
        let mut sources = Sources::default();
        // The nearest `tsconfig.json` above the file is the one that reads it.
        let nearest = ancestors(dir).find_map(|d| {
            let path = join(d, "tsconfig.json")?;
            self.note(Key::File(path.clone()));
            self.tsconfigs.get(&path)
        });
        let suffixes = nearest.map_or(&[][..], |(config, read)| {
            for path in read {
                self.note(Key::File(path.clone()));
            }
            &config.suffixes
        });
        if name == "." || name == ".." || name.starts_with("./") || name.starts_with("../") {
            if let Some(path) = joined(dir, name) {
                self.typescript_at(&path, suffixes, false, &mut sources);
            }
            return sources.module(trail, Module::Missing);
        }
        let mapped = nearest.is_some_and(|(tsconfig, _)| self.mapped(tsconfig, name, &mut sources));
        if name.starts_with('#') {
            self.private_module(dir, name, suffixes, &mut sources);
            return sources.module(trail, Module::Missing);
        }
        let package = self.package_module(name, suffixes, &mut sources);
        let absent = if mapped || package.is_some() {
            Module::Missing
        } else {
            Module::External
        };
        sources.module(trail, absent)
    }

    /// `name` through `paths`, then `baseUrl`.
    fn mapped(&self, tsconfig: &config::TsConfig, name: &str, sources: &mut Sources) -> bool {
        // The pattern with the longest text before its `*` wins.
        let best = tsconfig
            .paths
            .iter()
            .filter_map(|(pattern, targets)| match pattern.split_once('*') {
                Some((before, after)) => name
                    .strip_prefix(before)
                    .and_then(|r| r.strip_suffix(after))
                    .map(|middle| (before.len(), middle, targets)),
                None => (pattern == name).then_some((usize::MAX, "", targets)),
            })
            .max_by_key(|(length, ..)| *length);
        if let Some((_, middle, targets)) = best {
            for target in targets {
                if self.typescript_at(
                    &target.replace('*', middle),
                    &tsconfig.suffixes,
                    false,
                    sources,
                ) {
                    return true;
                }
            }
            // `"*"` matches every name, so a miss there says nothing.
            return middle != name;
        }
        tsconfig
            .base_url
            .as_deref()
            .and_then(|base| joined(base, name))
            .is_some_and(|path| self.typescript_at(&path, &tsconfig.suffixes, false, sources))
    }
}

/// Try each entry's source before moving to the next entry.
fn built_source(dir: &str, entry: &str) -> Option<String> {
    let inside = entry.strip_prefix(dir)?.trim_start_matches('/');
    let (head, rest) = inside.split_once('/').unwrap_or((inside, ""));
    if !matches!(head, "dist" | "build" | "lib" | "out") {
        return None;
    }
    let rest = rest.strip_suffix(".d.ts").unwrap_or(rest);
    join(&join(dir, "src")?, rest)
}
