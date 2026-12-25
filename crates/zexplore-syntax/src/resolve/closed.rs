//! Everything that a call by a computed name can run, where its receiver shows it (ZEXP-116).
//!
//! `None` means that it is not known, and the call stays open to every symbol.

use std::collections::BTreeSet;

use super::config::{join, parent};
use super::lookup::{Found, Trail};
use super::{Item, Key, World};
use crate::facts::{FileFacts, Import, Language, Position, SiteKind, SymbolKind};

/// The names that have been asked of each file.
type Asked = BTreeSet<(usize, String)>;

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
        let (mut names, mut erases) = (BTreeSet::new(), false);
        let (mut files, mut seen) = (vec![root], BTreeSet::new());
        while let Some(file) = files.pop() {
            if !seen.insert(file) {
                continue;
            }
            let facts = self.closed_module(file)?;
            erases |= !facts.modules.erased.is_empty();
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
        let (mut asked, mut items) = (Asked::new(), vec![]);
        for name in names {
            self.add_offer(root, name, erases, &mut asked, &mut items)?;
        }
        Some(items)
    }

    /// Adds what the module can have under the name when the code runs. That is not what the
    /// compiler takes it for: a type of its own does not hide the value behind an `export *`.
    fn add_offer(
        &self,
        file: usize,
        name: &str,
        erases: bool,
        asked: &mut Asked,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        if !asked.insert((file, name.to_owned())) {
            return Some(());
        }
        let facts = self.closed_module(file)?;
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: name.to_owned(),
        });
        let from = items.len();
        let mut own = false;
        for export in &facts.exports {
            if export.scope != 0 || export.exported.text != name {
                continue;
            }
            own = true;
            let local = export.local.text.as_str();
            let import = facts.imports.iter().find(|i| {
                i.scope == 0
                    && !i.re_export
                    && i.local_name.as_ref().is_some_and(|l| l.text == local)
            });
            match import {
                Some(import) => self.taken(file, import, erases, asked, items)?,
                None => {
                    // Cut off at a limit, what was found may not be all.
                    let trail = &mut Trail::unreported();
                    match self.bound(file, 0, local, None, false, trail) {
                        Some(Found::Items(found)) if !trail.is_limited() => items.extend(found),
                        _ => return None,
                    }
                }
            }
        }
        for import in facts.imports.iter().filter(|i| i.re_export && i.scope == 0) {
            if import.local_name.as_ref().is_some_and(|l| l.text == name) {
                own = true;
                self.taken(file, import, erases, asked, items)?;
            }
        }
        let is_value = |item: &Item| {
            use SymbolKind::{Class, Constant, Function, Variable};
            matches!(
                self.kind_of(*item),
                Some(Function | Class | Constant | Variable)
            )
        };
        // The file's own export hides the name only if it is certainly a value.
        let hides = own && !erases && items.len() > from && items[from..].iter().all(is_value);
        if !hides && name != "default" {
            for import in &facts.imports {
                if import.re_export && import.scope == 0 && import.local_name.is_none() {
                    let target = self.module_file(file, &import.module)?;
                    self.add_offer(target, name, erases, asked, items)?;
                }
            }
        }
        Some(())
    }

    /// What an import of the file brings.
    fn taken(
        &self,
        file: usize,
        import: &Import,
        erases: bool,
        asked: &mut Asked,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let target = self.module_file(file, &import.module)?;
        match &import.member {
            Some(member) => self.add_offer(target, &member.text, erases, asked, items),
            // A namespace cannot be called, if it is one of a module that is closed.
            None => self.closed_module(target).map(|_| ()),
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

    fn closed_module(&self, file: usize) -> Option<&FileFacts> {
        let facts = self.files[file].facts;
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
