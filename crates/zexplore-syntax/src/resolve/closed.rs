//! Everything that a call by a computed name can run, where its receiver shows it (ZEXP-116).
//!
//! `None` means that it is not known, and the call stays open to every symbol.

use std::collections::BTreeSet;

use super::config::{join, parent};
use super::lookup::{BUDGET, MAX_CHAIN};
use super::{Item, Key, World};
use crate::facts::{Binding, FileFacts, Import, Language, Position, SiteKind, SymbolKind};

#[derive(Default)]
struct Offers {
    asked: BTreeSet<(usize, String)>,
    items: Vec<Item>,
    erases: bool,
    skipped_star: bool,
}

impl World<'_> {
    pub(super) fn closed_call(&self, file: usize, at: Position) -> Option<Vec<Item>> {
        let facts = self.files[file].facts;
        let call = facts.closed.calls.iter().find(|call| call.at == at)?;
        // A call of what it returns, as in `all[k]()[j]()`, stands at the same place. Their edges
        // are one, so what this call can run may only be said where it is the only call there.
        let calls = facts.sites.iter().filter(|site| site.name.at == at);
        if calls
            .filter(|site| site.kind != SiteKind::Reference)
            .count()
            != 1
        {
            return None;
        }
        self.namespace_offers(file, call.namespace)
    }

    /// Everything that `x[key]` can be in `import * as x`.
    fn namespace_offers(&self, file: usize, at: Position) -> Option<Vec<Item>> {
        let facts = self.files[file].facts;
        let import = facts.imports.iter().find(|i| {
            i.member.is_none() && i.local_name.as_ref().is_some_and(|name| name.at == at)
        })?;
        let root = self.module_file(file, &import.module)?;
        let mut names = BTreeSet::new();
        let mut offers = Offers::default();
        let (mut files, mut seen) = (vec![root], BTreeSet::new());
        while let Some(file) = files.pop() {
            if !seen.insert(file) {
                continue;
            }
            let facts = self.closed_module(file, &mut offers)?;
            for export in facts.exports.iter().filter(|e| e.scope == 0) {
                names.insert(export.exported.text.as_str());
            }
            for import in facts.imports.iter().filter(|i| i.re_export && i.scope == 0) {
                match &import.local_name {
                    Some(name) => {
                        names.insert(name.text.as_str());
                    }
                    None => files.push(self.module_file(file, &import.module)?),
                }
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
        for export in &facts.exports {
            if export.scope != 0 || export.exported.text != name {
                continue;
            }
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
        for import in facts.imports.iter().filter(|i| i.re_export && i.scope == 0) {
            if import.local_name.as_ref().is_some_and(|l| l.text == name) {
                own = true;
                value &= self.taken(file, import, depth, offers)?;
            }
        }
        let hides = own && value && !offers.erases;
        if name != "default" {
            for import in &facts.imports {
                if import.re_export && import.scope == 0 && import.local_name.is_none() {
                    if hides {
                        offers.skipped_star = true;
                        break;
                    }
                    let target = self.module_file(file, &import.module)?;
                    self.add_offer(target, name, depth + 1, offers)?;
                }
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
        let mut beside = self.files.iter().enumerate().filter_map(|(found, other)| {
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
