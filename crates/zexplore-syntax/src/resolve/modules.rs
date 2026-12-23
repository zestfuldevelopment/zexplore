//! Which file, or directory, a module name stands for.

use super::config::{self, ancestors, join, parent};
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

    /// The TypeScript source that `path` stands for, as a file, a directory or built output.
    fn typescript_at(&self, path: &str) -> Option<usize> {
        let ts = Language::TypeScript;
        // This order is right only while JavaScript is not read. Where `a.js` and `a.ts` both
        // exist, `./a.js` means `a.ts`: once `.js` files are read, the literal file must be
        // tried after the TypeScript ones.
        if let Some(f) = self.file_at(path, ts) {
            return Some(f);
        }
        // `./a.js` is written for what `./a.ts` builds.
        let stem = [".js", ".jsx", ".mjs", ".cjs"]
            .iter()
            .find_map(|e| path.strip_suffix(e));
        for stem in [stem, Some(path)].into_iter().flatten() {
            for extension in ["ts", "tsx", "d.ts", "mts", "cts"] {
                if let Some(f) = self.file_at(&format!("{stem}.{extension}"), ts) {
                    return Some(f);
                }
            }
        }
        for index in ["index.ts", "index.tsx", "index.d.ts"] {
            if let Some(f) = self.file_at(&join(path, index)?, ts) {
                return Some(f);
            }
        }
        None
    }

    /// The source behind a file that a package offers, and whether the way there is a guess.
    fn entry(&self, dir: &str, entry: &str) -> Option<(usize, bool)> {
        if let Some(f) = self.typescript_at(entry) {
            return Some((f, false));
        }
        let inside = entry.strip_prefix(dir)?.trim_start_matches('/');
        let (head, rest) = inside.split_once('/').unwrap_or((inside, ""));
        if !matches!(head, "dist" | "build" | "lib" | "out") {
            return None;
        }
        let rest = rest.strip_suffix(".d.ts").unwrap_or(rest);
        let path = join(&join(dir, "src")?, rest)?;
        self.typescript_at(&path).map(|f| (f, true))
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
            if let Some(f) = self.typescript_at(&path) {
                return Some(at((f, true)));
            }
        }
        Some(Module::Missing)
    }

    /// The module `name` as TypeScript file `file` writes it.
    pub(super) fn typescript_module(&self, file: usize, name: &str) -> Module {
        let dir = parent(&self.files[file].path);
        let file_module = |f: Option<usize>| f.map_or(Module::Missing, |f| found(Item::File(f)));
        if name == "." || name == ".." || name.starts_with("./") || name.starts_with("../") {
            return file_module(join(dir, name).and_then(|p| self.typescript_at(&p)));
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
                if let Some(f) = self.typescript_at(&target.replace('*', middle)) {
                    return Some(found(Item::File(f)));
                }
            }
            // `"*"` matches every name, so a miss there says nothing.
            return (middle != name).then_some(Module::Missing);
        }
        let base = tsconfig.base_url.as_deref()?;
        let path = join(base, name)?;
        self.typescript_at(&path).map(|f| found(Item::File(f)))
    }
}
