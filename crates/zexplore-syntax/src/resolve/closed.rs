//! Everything that a call by a computed name can run, where its receiver shows it (ZEXP-116).
//!
//! `None` means that it is not known, and the call stays open to every symbol.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::config::{join, parent};
use super::lookup::{BUDGET, MAX_CHAIN};
use super::{File, Item, Key, World};
use crate::facts::{
    Binding, FileFacts, Import, ImportId, Language, Position, SiteKind, SymbolKind,
};

#[derive(Default)]
struct Offers {
    asked: BTreeSet<(usize, String)>,
    items: Vec<Item>,
    erases: bool,
    skipped_star: bool,
}

/// Index only files that participate in a computed call. Each site needs
/// its own candidates and lookup keys, but not a scan of all other sites.
#[derive(Default)]
pub(super) struct Index {
    calls: HashMap<Position, ImportId>,
    names: BTreeMap<String, Named>,
    stars: Vec<ImportId>,
}

#[derive(Default)]
struct Named {
    exports: Vec<usize>,
    imports: Vec<ImportId>,
}

impl File<'_> {
    fn closed_index(&self) -> &Index {
        self.closed.get_or_init(|| Box::new(Index::new(self.facts)))
    }
}

impl Index {
    fn new(facts: &FileFacts) -> Self {
        let mut index = Self::default();
        let mut namespaces = HashMap::new();
        for (id, import) in facts.imports.iter().enumerate() {
            #[cfg(test)]
            crate::closed::step();
            if !facts.closed.calls.is_empty()
                && import.member.is_none()
                && let Some(name) = &import.local_name
            {
                namespaces.entry(name.at).or_insert(id);
            }
            if import.re_export && import.scope == 0 {
                match &import.local_name {
                    Some(name) => index
                        .names
                        .entry(name.text.clone())
                        .or_default()
                        .imports
                        .push(id),
                    None => index.stars.push(id),
                }
            }
        }
        for (id, export) in facts.exports.iter().enumerate() {
            #[cfg(test)]
            crate::closed::step();
            if export.scope == 0 {
                index
                    .names
                    .entry(export.exported.text.clone())
                    .or_default()
                    .exports
                    .push(id);
            }
        }
        // A call of what it returns, as in `all[k]()[j]()`, stands at the same place.
        // Their edges are one. Keep only positions with exactly one call.
        if !namespaces.is_empty() {
            let mut calls = HashMap::new();
            for call in &facts.closed.calls {
                #[cfg(test)]
                crate::closed::step();
                calls.entry(call.at).or_insert((call.namespace, 0usize));
            }
            for site in &facts.sites {
                #[cfg(test)]
                crate::closed::step();
                if site.kind != SiteKind::Reference
                    && let Some((_, count)) = calls.get_mut(&site.name.at)
                {
                    *count += 1;
                }
            }
            for (at, (namespace, count)) in calls {
                if count == 1
                    && let Some(&import) = namespaces.get(&namespace)
                {
                    index.calls.insert(at, import);
                }
            }
        }
        index
    }
}

impl World<'_> {
    pub(super) fn closed_call(&self, file: usize, at: Position) -> Option<Vec<Item>> {
        let caller = &self.files[file];
        if caller.facts.closed.calls.is_empty() {
            return None;
        }
        let &id = caller.closed_index().calls.get(&at)?;
        let import = &caller.facts.imports[id];
        let root = self.module_file(file, &import.module)?;
        let mut names = BTreeSet::new();
        let mut offers = Offers::default();
        let (mut files, mut seen) = (vec![root], BTreeSet::new());
        while let Some(file) = files.pop() {
            if !seen.insert(file) {
                continue;
            }
            let facts = self.closed_module(file, &mut offers)?;
            let index = self.files[file].closed_index();
            names.extend(index.names.keys());
            for &id in &index.stars {
                let import = &facts.imports[id];
                files.push(self.module_file(file, &import.module)?);
            }
        }
        for name in &names {
            self.add_offer(root, name, 0, &mut offers)?;
        }
        // A named import can lead to a module the star walk never saw. If it erases
        // names, even stars skipped for an earlier name must contribute candidates.
        if offers.erases && offers.skipped_star {
            offers = Offers {
                erases: true,
                ..Offers::default()
            };
            for name in names {
                self.add_offer(root, name, 0, &mut offers)?;
            }
        }
        Some(offers.items)
    }

    /// Add every candidate. Return true only for an explicit export traced to a
    /// runtime value. Candidates from competing stars do not prove that.
    fn add_offer(
        &self,
        file: usize,
        name: &str,
        depth: usize,
        offers: &mut Offers,
    ) -> Option<bool> {
        if depth >= MAX_CHAIN || offers.asked.len() >= BUDGET as usize {
            return None;
        }
        if !offers.asked.insert((file, name.to_owned())) {
            // Already collected or still in a cycle. Neither proves a value here.
            return Some(false);
        }
        let facts = self.closed_module(file, offers)?;
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: name.to_owned(),
        });
        let mut own = false;
        let mut value = true;
        let index = self.files[file].closed_index();
        let named = index.names.get(name);
        for &id in named.into_iter().flat_map(|n| &n.exports) {
            let export = &facts.exports[id];
            #[cfg(test)]
            crate::closed::step();
            own = true;
            let local = &export.local.text;
            self.note(Key::Name {
                path: self.files[file].path.clone(),
                name: local.clone(),
            });
            let bindings = facts.scopes[0].names.get(local)?;
            if bindings.is_empty() {
                return None;
            }
            for binding in bindings {
                match binding {
                    Binding::Definition(id) => {
                        use SymbolKind::{Class, Constant, Function};
                        offers.items.push(Item::Def(file, *id));
                        value &= matches!(facts.definitions[*id].kind, Function | Class | Constant);
                    }
                    Binding::Import(id) if !facts.imports[*id].re_export => {
                        value &= self.taken(file, &facts.imports[*id], depth, offers)?;
                    }
                    _ => return None,
                }
            }
        }
        for &id in named.into_iter().flat_map(|n| &n.imports) {
            let import = &facts.imports[id];
            own = true;
            value &= self.taken(file, import, depth, offers)?;
        }
        let hides = own && value && !offers.erases;
        if name != "default" {
            for &id in &index.stars {
                let import = &facts.imports[id];
                if hides {
                    offers.skipped_star = true;
                    break;
                }
                let target = self.module_file(file, &import.module)?;
                self.add_offer(target, name, depth + 1, offers)?;
            }
        }
        Some(hides)
    }

    /// What an import of the file brings.
    fn taken(
        &self,
        file: usize,
        import: &Import,
        depth: usize,
        offers: &mut Offers,
    ) -> Option<bool> {
        let target = self.module_file(file, &import.module)?;
        match &import.member {
            Some(member) => self.add_offer(target, &member.text, depth + 1, offers),
            // A closed namespace cannot be called. It proves no callable binding.
            None => self.closed_module(target, offers).map(|_| false),
        }
    }

    /// The one file that a relative path can mean, whatever a build prefers: `./name` or
    /// `./name.js` where the folder has `name.ts` or `name.tsx` and no other file that begins with
    /// `name`. A package name or an alias can mean other files to another tool.
    fn module_file(&self, file: usize, written: &str) -> Option<usize> {
        let (_, last) = written.rsplit_once('/')?;
        let is_relative = written.starts_with("./") || written.starts_with("../");
        if !is_relative || matches!(last, "" | "." | "..") {
            return None;
        }
        let path = join(parent(&self.files[file].path), written)?;
        let stem = path.strip_suffix(".js").unwrap_or(&path);
        // A file that is added with a longer name has to be seen, as `name.web.ts` has.
        self.note(Key::File(format!("{stem}*")));
        // Tables stores paths in sorted order. Only the prefix range can compete.
        let start = self.files.partition_point(|f| f.path.as_str() < stem);
        let mut beside = self
            .files
            .iter()
            .enumerate()
            .skip(start)
            .take_while(|(_, f)| f.path.starts_with(stem))
            .filter_map(|(found, other)| {
                let more = other.path.strip_prefix(stem)?;
                (!more.contains('/')).then_some((found, more))
            });
        match (beside.next(), beside.next()) {
            (Some((found, ".ts" | ".tsx")), None) => Some(found),
            _ => None,
        }
    }

    fn closed_module(&self, file: usize, offers: &mut Offers) -> Option<&FileFacts> {
        let facts = self.files[file].facts;
        offers.erases |= !facts.modules.erased.is_empty();
        let path = &self.files[file].path;
        let is_declarations = [".d.ts", ".d.mts", ".d.cts"]
            .iter()
            .any(|end| path.ends_with(end));
        (facts.language == Language::TypeScript
            && facts.closed.is_closed_module
            && facts.gaps.parse_errors == 0
            && !is_declarations)
            .then_some(facts)
    }
}
