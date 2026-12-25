//! Which file, or directory, a module name stands for.

use super::config::{self, ancestors, join, joined, names_a_folder, parent};
use super::{Item, Key, World};
use crate::facts::Language;

/// What a module name leads to.
pub(super) enum Module {
    Found {
        item: Item,
        /// Reached by a convention that no configuration states.
        guessed: bool,
    },
    /// Not part of the snapshot.
    External,
    /// It should be part of the snapshot, and is not there.
    Missing,
}

fn file_module(at: Option<(usize, bool)>) -> Module {
    at.map_or(Module::Missing, |(f, guessed)| Module::Found {
        item: Item::File(f),
        guessed,
    })
}

fn found(item: Item) -> Module {
    Module::Found {
        item,
        guessed: false,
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

    /// The TypeScript source that `path` stands for, as a file, a directory or built output, and
    /// whether it is a guess which file is loaded.
    fn typescript_at(&self, path: &str) -> Option<(usize, bool)> {
        if names_a_folder(path) {
            return self.typescript_folder(path);
        }
        // The compiler does not add `.mts` or `.cts` to a name, so a folder comes before them.
        let sure = |f| (f, false);
        self.typescript_file(path, &["ts", "tsx", "d.ts"])
            .map(sure)
            .or_else(|| self.typescript_folder(path))
            .or_else(|| self.typescript_file(path, &["mts", "cts"]).map(sure))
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

    /// The file that importing the folder at `path` loads: what its `package.json` names, or its
    /// index. Where the compiler and Node would not load the same, it is what Node loads, and a
    /// guess: the link still carries what the file offers, and is not a certain one.
    fn typescript_folder(&self, path: &str) -> Option<(usize, bool)> {
        let dir = join("", path)?;
        let index = |dir: &str| {
            ["index.ts", "index.tsx", "index.d.ts"]
                .into_iter()
                .find_map(|index| self.file_at(&join(dir, index)?, Language::TypeScript))
        };
        let Some(folder) = self.folders_named.get(&dir) else {
            return index(&dir).map(|f| (f, false));
        };
        self.note(Key::File(join(&dir, "package.json").unwrap_or_default()));
        // An entry is a file, or a folder whose index is meant: no second `package.json` is read.
        let named = |entry: &String| {
            let file = (*entry != dir)
                .then(|| self.typescript_file(entry, &["ts", "tsx", "d.ts", "mts", "cts"]))
                .flatten();
            file.or_else(|| index(entry))
        };
        let main = folder.main.as_ref().map(named);
        let node = main.flatten().or_else(|| index(&dir));
        let compiler = folder.types.as_ref().and_then(named).or(node);
        // A `main` that names no file here may be built from any of them.
        let guessed = node != compiler || main == Some(None);
        node.or(compiler).map(|f| (f, guessed))
    }

    /// The source behind a file that a package offers, and whether the way there is a guess.
    fn entry(&self, dir: &str, entry: &str) -> Option<(usize, bool)> {
        if let Some(found) = self.typescript_at(entry) {
            return Some(found);
        }
        let inside = entry.strip_prefix(dir)?.trim_start_matches('/');
        let (head, rest) = inside.split_once('/').unwrap_or((inside, ""));
        if !matches!(head, "dist" | "build" | "lib" | "out") {
            return None;
        }
        let rest = rest.strip_suffix(".d.ts").unwrap_or(rest);
        let path = join(&join(dir, "src")?, rest)?;
        self.typescript_at(&path).map(|(f, _)| (f, true))
    }

    fn package_module(&self, name: &str) -> Option<Module> {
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
        let at = |item: (usize, bool)| Module::Found {
            item: Item::File(item.0),
            guessed: item.1,
        };
        for entry in package.entries(&subpath) {
            if let Some(found) = self.entry(&package.dir, &entry) {
                return Some(at(found));
            }
        }
        let source = join(&package.dir, "src")?;
        let fallbacks = match rest.is_empty() {
            true => vec![join(&source, "index"), join(&package.dir, "index")],
            false => vec![join(&package.dir, rest), join(&source, rest)],
        };
        for path in fallbacks.into_iter().flatten() {
            if let Some((f, _)) = self.typescript_at(&path) {
                return Some(at((f, true)));
            }
        }
        Some(Module::Missing)
    }

    /// The module `name` as TypeScript file `file` writes it.
    pub(super) fn typescript_module(&self, file: usize, name: &str) -> Module {
        let dir = parent(&self.files[file].path);
        if name == "." || name == ".." || name.starts_with("./") || name.starts_with("../") {
            return file_module(joined(dir, name).and_then(|p| self.typescript_at(&p)));
        }
        // The nearest `tsconfig.json` above the file is the one that reads it.
        let nearest = ancestors(dir).find_map(|d| {
            let path = join(d, "tsconfig.json")?;
            self.note(Key::File(path.clone()));
            self.tsconfigs.get(&path)
        });
        if let Some((tsconfig, read)) = nearest {
            for path in read {
                self.note(Key::File(path.clone()));
            }
            if let Some(module) = self.mapped(tsconfig, name) {
                return module;
            }
        }
        self.package_module(name).unwrap_or(Module::External)
    }

    /// `name` through `paths`, then `baseUrl`.
    fn mapped(&self, tsconfig: &config::TsConfig, name: &str) -> Option<Module> {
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
                if let Some(at) = self.typescript_at(&target.replace('*', middle)) {
                    return Some(file_module(Some(at)));
                }
            }
            // `"*"` matches every name, so a miss there says nothing.
            return (middle != name).then_some(Module::Missing);
        }
        let base = tsconfig.base_url.as_deref()?;
        let path = joined(base, name)?;
        self.typescript_at(&path).map(|at| file_module(Some(at)))
    }
}
