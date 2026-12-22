//! Two declared resolver policies over syntax facts. Neither is Tree-sitter itself.
//!
//! `name`: every definition with the same spelling is a candidate.
//! `scoped`: lexical scope, imports and written receiver types; an edge only when
//! exactly one target is found.

use crate::lang::Lang;
use crate::model::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    Name,
    Scoped,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Calls,
    References,
    Imports,
    ReExports,
}

#[derive(Clone, Serialize, Debug, PartialEq, Eq)]
pub struct Edge {
    pub kind: EdgeKind,
    /// Name token of the innermost enclosing definition; `None` at file level.
    pub from: Option<Site>,
    pub site: Site,
    pub to: Site,
    pub evidence: &'static str,
}

#[derive(Clone, Serialize, Debug)]
pub struct Unresolved {
    pub kind: EdgeKind,
    pub from: Option<Site>,
    pub site: Site,
    pub reason: &'static str,
}

#[derive(Serialize, Default)]
pub struct Analysis {
    pub symbols: Vec<(DefKind, Site)>,
    pub edges: Vec<Edge>,
    pub unresolved: Vec<Unresolved>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Entity {
    Def(usize, usize),
    Module(usize, usize),
}

/// Names one resolution may visit before it gives up as unresolved.
const MAX_LOOKUPS: usize = 512;

pub struct Project<'a> {
    files: &'a [(Lang, FileFacts)],
    crates: &'a [(String, String)],
    by_path: HashMap<&'a str, usize>,
    /// Rust `impl` blocks by type name.
    impls: HashMap<&'a str, Vec<(usize, usize)>>,
}

impl<'a> Project<'a> {
    pub fn new(files: &'a [(Lang, FileFacts)], crates: &'a [(String, String)]) -> Self {
        let by_path = files
            .iter()
            .enumerate()
            .map(|(i, (_, f))| (f.path.as_str(), i))
            .collect();
        let mut impls: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (i, (lang, f)) in files.iter().enumerate() {
            for (s, scope) in f.scopes.iter().enumerate() {
                if let (Lang::Rust, ScopeKind::Type, None, Some(t)) =
                    (lang, scope.kind, scope.def, &scope.type_name)
                {
                    impls.entry(t.as_str()).or_default().push((i, s));
                }
            }
        }
        Project {
            files,
            crates,
            by_path,
            impls,
        }
    }

    fn facts(&self, f: usize) -> &'a FileFacts {
        &self.files[f].1
    }

    fn lang(&self, f: usize) -> Lang {
        self.files[f].0
    }

    fn file(&self, path: &str) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    fn follow(
        &self,
        f: usize,
        i: usize,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        let imp = &self.facts(f).imports[i];
        let Some(base) = self.module_of(f, imp.scope, &imp.module, seen) else {
            return Vec::new();
        };
        match &imp.member {
            None => vec![base],
            Some(m) => self.member(base, m, seen),
        }
    }

    /// Where names are looked up for an entity used as a namespace.
    fn container(&self, e: Entity) -> Option<(usize, usize)> {
        match e {
            Entity::Module(f, s) => Some((f, s)),
            Entity::Def(f, d) => self.facts(f).defs[d].body.map(|s| (f, s)),
        }
    }

    fn member(
        &self,
        of: Entity,
        name: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        // Rust `mod x;` stands for another file.
        if let Entity::Def(f, d) = of {
            let def = &self.facts(f).defs[d];
            if def.kind == DefKind::Module && def.body.is_none() {
                return match self.submodule(f, def.scope, &def.site.text) {
                    Some(m) => self.member(m, name, seen),
                    None => Vec::new(),
                };
            }
        }
        let Some((f, s)) = self.container(of) else {
            return Vec::new();
        };
        if seen.len() > MAX_LOOKUPS || !seen.insert((f, s, name.to_string())) {
            return Vec::new();
        }
        let facts = self.facts(f);
        let scope = &facts.scopes[s];
        match scope.names.get(name) {
            Some(Binding::Def(d)) => return vec![Entity::Def(f, *d)],
            // A plain TypeScript import is private to its module.
            Some(Binding::Import(i))
                if self.lang(f).family() != "typescript" || facts.imports[*i].reexport =>
            {
                return self.follow(f, *i, seen);
            }
            _ => {}
        }
        let mut out = self.globs(f, s, name, seen, true);
        if out.is_empty() && self.lang(f) == Lang::Python && s == 0 {
            out.extend(self.submodule(f, s, name));
        }
        if let (true, Entity::Def(f, d)) = (out.is_empty(), of) {
            out = self.type_members(f, d, name, seen);
        }
        out
    }

    fn globs(
        &self,
        f: usize,
        s: usize,
        name: &str,
        seen: &mut HashSet<(usize, usize, String)>,
        exported: bool,
    ) -> Vec<Entity> {
        // Resolving a glob's own module can lead back here (`use a::*;` naming `a`).
        // The guard also bounds recursion depth on hostile or very large trees.
        if seen.len() > MAX_LOOKUPS || !seen.insert((f, usize::MAX / 2 - s, name.to_string())) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for imp in &self.facts(f).imports {
            let visible = !exported || self.lang(f).family() != "typescript" || imp.reexport;
            if imp.scope == s
                && imp.local.is_none()
                && visible
                && let Some(m) = self.module_of(f, s, &imp.module, seen)
            {
                out.extend(self.member(m, name, seen));
            }
        }
        dedup(&mut out);
        out
    }

    /// Members declared outside a type's own body: Rust impls and base classes.
    fn type_members(
        &self,
        f: usize,
        d: usize,
        name: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        let def = &self.facts(f).defs[d];
        let mut out = Vec::new();
        for &(g, s) in self
            .impls
            .get(def.site.text.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let scope = &self.facts(g).scopes[s];
            // The impl must name this type, not another one with the same spelling.
            let parent = scope.parent.unwrap_or(0);
            if self.lexical(g, parent, &def.site.text, seen) == vec![Entity::Def(f, d)]
                && let Some(Binding::Def(m)) = scope.names.get(name)
            {
                out.push(Entity::Def(g, *m));
            }
        }
        if out.is_empty()
            && let Some(body) = def.body
        {
            for base in &self.facts(f).scopes[body].bases {
                for entity in self.lexical(f, def.scope, base, seen) {
                    out.extend(self.member(entity, name, seen));
                }
            }
        }
        dedup(&mut out);
        out
    }

    fn binding(
        &self,
        f: usize,
        mut s: usize,
        name: &str,
    ) -> Result<(usize, &'a Binding), Vec<usize>> {
        let facts = self.facts(f);
        let start = s;
        let mut visited = Vec::new();
        loop {
            let scope = &facts.scopes[s];
            // Class and impl members are not visible by bare name from inside them.
            if scope.kind != ScopeKind::Type || s == start {
                if let Some(b) = scope.names.get(name) {
                    return Ok((s, b));
                }
                visited.push(s);
            }
            // A Rust module does not inherit its parent's items.
            let stop = scope.kind == ScopeKind::Module && self.lang(f) == Lang::Rust;
            match scope.parent {
                Some(p) if !stop => s = p,
                _ => return Err(visited),
            }
        }
    }

    fn lexical(
        &self,
        f: usize,
        s: usize,
        name: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        if seen.len() > MAX_LOOKUPS {
            return Vec::new();
        }
        match self.binding(f, s, name) {
            Ok((_, Binding::Def(d))) => vec![Entity::Def(f, *d)],
            Ok((_, Binding::Import(i))) => {
                if seen.insert((f, usize::MAX - *i, name.to_string())) {
                    self.follow(f, *i, seen)
                } else {
                    Vec::new()
                }
            }
            Ok((_, Binding::Local { .. })) => Vec::new(),
            Err(scopes) => {
                for s in scopes {
                    let found = self.globs(f, s, name, seen, false);
                    if !found.is_empty() {
                        return found;
                    }
                }
                Vec::new()
            }
        }
    }

    fn module_scope(&self, f: usize, mut s: usize) -> usize {
        let scopes = &self.facts(f).scopes;
        while scopes[s].kind != ScopeKind::Module {
            s = scopes[s].parent.unwrap_or(0);
        }
        s
    }

    fn crate_dir(&self, path: &str) -> &'a str {
        self.crates
            .iter()
            .map(|(d, _)| d.as_str())
            .filter(|d| d.is_empty() || path.strip_prefix(*d).is_some_and(|r| r.starts_with('/')))
            .max_by_key(|d| d.len())
            .unwrap_or("")
    }

    fn crate_root(&self, dir: &str) -> Option<usize> {
        let at = |p: &str| {
            if dir.is_empty() {
                p.to_string()
            } else {
                format!("{dir}/{p}")
            }
        };
        ["src/lib.rs", "src/main.rs", "lib.rs", "main.rs"]
            .iter()
            .find_map(|p| self.file(&at(p)))
    }

    /// A module declared by or next to scope `s` of file `f`.
    fn submodule(&self, f: usize, s: usize, name: &str) -> Option<Entity> {
        let facts = self.facts(f);
        let (dir, base) = facts
            .path
            .rsplit_once('/')
            .map(|(d, b)| (d.to_string(), b))
            .unwrap_or((String::new(), &facts.path));
        let mut at = dir;
        match self.lang(f) {
            Lang::Rust => {
                let stem = base.trim_end_matches(".rs");
                if !matches!(stem, "lib" | "main" | "mod") {
                    at = join_path(&at, stem);
                }
                // Inline modules add directory levels.
                let mut inline = Vec::new();
                let mut cur = self.module_scope(f, s);
                while let Some(d) = facts.scopes[cur].def {
                    inline.push(facts.defs[d].site.text.clone());
                    cur = self.module_scope(f, facts.scopes[cur].parent.unwrap_or(0));
                }
                for part in inline.iter().rev() {
                    at = join_path(&at, part);
                }
                [format!("{name}.rs"), format!("{name}/mod.rs")]
                    .iter()
                    .find_map(|p| self.file(&join_path(&at, p)))
                    .map(|g| Entity::Module(g, 0))
            }
            Lang::Python => {
                if !base.starts_with("__init__.") {
                    return None;
                }
                [format!("{name}.py"), format!("{name}/__init__.py")]
                    .iter()
                    .find_map(|p| self.file(&join_path(&at, p)))
                    .map(|g| Entity::Module(g, 0))
            }
            _ => None,
        }
    }

    fn module_of(
        &self,
        f: usize,
        s: usize,
        spec: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Option<Entity> {
        match self.lang(f) {
            Lang::Rust => self.rust_path(f, s, spec, seen),
            Lang::TypeScript | Lang::Tsx => self.ts_module(f, spec),
            Lang::Python => self.py_module(f, spec),
        }
    }

    fn rust_path(
        &self,
        f: usize,
        s: usize,
        spec: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Option<Entity> {
        let mut segments = spec.split("::").filter(|p| !p.is_empty());
        let facts = self.facts(f);
        let own = self.module_scope(f, s);
        let first = segments.next();
        let mut at = match first {
            None => Entity::Module(f, own),
            Some("crate") => Entity::Module(self.crate_root(self.crate_dir(&facts.path))?, 0),
            Some("self") => Entity::Module(f, own),
            Some("super") => self.parent_module(f, own)?,
            Some("Self") => {
                let mut cur = s;
                while facts.scopes[cur].kind != ScopeKind::Type {
                    cur = facts.scopes[cur].parent?;
                }
                let t = facts.scopes[cur].type_name.as_deref()?;
                *self
                    .lexical(f, facts.scopes[cur].parent.unwrap_or(0), t, seen)
                    .first()?
            }
            Some(name) => match self.lexical(f, s, name, seen).first() {
                Some(e) => *e,
                None => {
                    let dir = self
                        .crates
                        .iter()
                        .find(|(_, c)| c == name)
                        .map(|(d, _)| d.as_str())?;
                    Entity::Module(self.crate_root(dir)?, 0)
                }
            },
        };
        for segment in segments {
            at = match (segment, at) {
                ("super", Entity::Module(g, m)) => self.parent_module(g, m)?,
                _ => *self.member(at, segment, seen).first()?,
            };
        }
        // `mod x;` found by name is the file behind it.
        if let Entity::Def(g, d) = at {
            let def = &self.facts(g).defs[d];
            if def.kind == DefKind::Module {
                return match def.body {
                    Some(body) => Some(Entity::Module(g, body)),
                    None => self.submodule(g, def.scope, &def.site.text),
                };
            }
        }
        Some(at)
    }

    fn parent_module(&self, f: usize, s: usize) -> Option<Entity> {
        let facts = self.facts(f);
        if let Some(p) = facts.scopes[s].parent {
            return Some(Entity::Module(f, self.module_scope(f, p)));
        }
        let (dir, base) = facts.path.rsplit_once('/').unwrap_or(("", &facts.path));
        let up = if base == "mod.rs" {
            dir.rsplit_once('/').map(|x| x.0).unwrap_or("")
        } else {
            dir
        };
        let candidates = [
            format!("{up}.rs"),
            join_path(up, "mod.rs"),
            join_path(up, "lib.rs"),
            join_path(up, "main.rs"),
        ];
        candidates
            .iter()
            .find_map(|p| self.file(p))
            .map(|g| Entity::Module(g, 0))
    }

    fn ts_module(&self, f: usize, spec: &str) -> Option<Entity> {
        if !spec.starts_with('.') {
            return None;
        }
        let dir = self
            .facts(f)
            .path
            .rsplit_once('/')
            .map(|x| x.0)
            .unwrap_or("");
        let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
        for part in spec.split('/') {
            match part {
                "." | "" => {}
                ".." => {
                    parts.pop()?;
                }
                p => parts.push(p),
            }
        }
        let joined = parts.join("/");
        let stem = joined.strip_suffix(".js").unwrap_or(&joined);
        [
            format!("{stem}.ts"),
            format!("{stem}.tsx"),
            joined.clone(),
            join_path(stem, "index.ts"),
            join_path(stem, "index.tsx"),
        ]
        .iter()
        .find_map(|p| self.file(p))
        .map(|g| Entity::Module(g, 0))
    }

    fn py_module(&self, f: usize, spec: &str) -> Option<Entity> {
        let dots = spec.len() - spec.trim_start_matches('.').len();
        let rest = spec.trim_start_matches('.').replace('.', "/");
        let bases = if dots == 0 {
            vec![String::new(), "src".to_string()]
        } else {
            let mut dir: Vec<&str> = self.facts(f).path.split('/').collect();
            dir.truncate(dir.len().checked_sub(dots)?);
            vec![dir.join("/")]
        };
        for base in bases {
            let stem = join_path(&base, &rest);
            let options = [
                format!("{stem}.py"),
                join_path(&stem, "__init__.py"),
                format!("{stem}.pyi"),
            ];
            if let Some(g) = options.iter().find_map(|p| self.file(p)) {
                return Some(Entity::Module(g, 0));
            }
        }
        None
    }

    fn def_site(&self, e: Entity) -> Option<&'a Site> {
        match e {
            Entity::Def(f, d) => Some(&self.facts(f).defs[d].site),
            Entity::Module(..) => None,
        }
    }

    fn enclosing(&self, f: usize, mut s: usize) -> Option<Site> {
        let facts = self.facts(f);
        loop {
            if let Some(d) = facts.scopes[s].def {
                return Some(facts.defs[d].site.clone());
            }
            s = facts.scopes[s].parent?;
        }
    }

    /// A written type name, which may be qualified: `b::C` or `mod.C`.
    fn named_type(
        &self,
        f: usize,
        s: usize,
        name: &str,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        if name.contains("::") {
            return self.rust_path(f, s, name, seen).into_iter().collect();
        }
        let mut parts = name.split('.');
        let mut found = self.lexical(f, s, parts.next().unwrap_or(name), seen);
        for part in parts {
            found = found
                .into_iter()
                .flat_map(|e| self.member(e, part, seen))
                .collect();
        }
        found
    }

    fn receiver_type(
        &self,
        f: usize,
        s: usize,
        seen: &mut HashSet<(usize, usize, String)>,
    ) -> Vec<Entity> {
        let facts = self.facts(f);
        let mut cur = s;
        while facts.scopes[cur].kind != ScopeKind::Type {
            let Some(p) = facts.scopes[cur].parent else {
                return Vec::new();
            };
            cur = p;
        }
        let scope = &facts.scopes[cur];
        match (scope.def, &scope.type_name) {
            (Some(d), _) => vec![Entity::Def(f, d)],
            (None, Some(t)) => self.lexical(f, scope.parent.unwrap_or(0), t, seen),
            _ => Vec::new(),
        }
    }

    /// Candidates under the `scoped` policy, with why there are none.
    fn scoped(&self, f: usize, occ: &Occurrence) -> (Vec<Entity>, &'static str) {
        let seen = &mut HashSet::new();
        let name = occ.site.text.as_str();
        let found = match &occ.qualifier {
            Qualifier::Bare => {
                if matches!(
                    self.binding(f, occ.scope, name),
                    Ok((_, Binding::Local { .. }))
                ) {
                    return (Vec::new(), "local_binding");
                }
                self.lexical(f, occ.scope, name, seen)
            }
            Qualifier::Path(path) => match self.rust_path(f, occ.scope, &path.join("::"), seen) {
                Some(base) => self.member(base, name, seen),
                None => return (Vec::new(), "unknown_path"),
            },
            Qualifier::SelfRecv => {
                let types = self.receiver_type(f, occ.scope, seen);
                types
                    .into_iter()
                    .flat_map(|t| self.member(t, name, &mut HashSet::new()))
                    .collect()
            }
            Qualifier::Ident(receiver) => {
                let types = match self.binding(f, occ.scope, receiver) {
                    Ok((_, Binding::Local { ty: Some(t) })) => {
                        self.named_type(f, occ.scope, t, seen)
                    }
                    Ok((_, Binding::Local { ty: None })) => {
                        return (Vec::new(), "untyped_receiver");
                    }
                    _ => self.lexical(f, occ.scope, receiver, seen),
                };
                types
                    .into_iter()
                    .flat_map(|t| self.member(t, name, &mut HashSet::new()))
                    .collect()
            }
            Qualifier::Expr => return (Vec::new(), "untyped_receiver"),
        };
        (found, "not_found")
    }

    fn is_macro(&self, e: Entity) -> bool {
        matches!(e, Entity::Def(f, d) if self.facts(f).defs[d].kind == DefKind::Macro)
    }

    pub fn analyze(&self, tier: Tier) -> Analysis {
        let mut out = Analysis::default();
        let mut by_name: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (f, (lang, facts)) in self.files.iter().enumerate() {
            for (d, def) in facts.defs.iter().enumerate() {
                if !(*lang == Lang::Rust && def.kind == DefKind::Module && def.body.is_none()) {
                    out.symbols.push((def.kind, def.site.clone()));
                }
                by_name
                    .entry(def.site.text.as_str())
                    .or_default()
                    .push((f, d));
            }
        }
        for (f, (lang, facts)) in self.files.iter().enumerate() {
            for occ in &facts.occurrences {
                let kind = if occ.kind != OccKind::Reference {
                    EdgeKind::Calls
                } else {
                    EdgeKind::References
                };
                let (targets, reason, evidence): (Vec<Entity>, _, _) = match tier {
                    Tier::Name => {
                        let all = by_name
                            .get(occ.site.text.as_str())
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        let hits = all
                            .iter()
                            .filter(|(g, d)| {
                                let t = &self.facts(*g).defs[*d];
                                self.lang(*g).family() == lang.family()
                                    && (kind == EdgeKind::References || callable(t.kind))
                            })
                            .map(|&(g, d)| Entity::Def(g, d));
                        (hits.collect(), "not_found", "inferred")
                    }
                    Tier::Scoped => {
                        let (mut found, reason) = self.scoped(f, occ);
                        dedup(&mut found);
                        if *lang == Lang::Rust {
                            // Macros have their own namespace in Rust.
                            let invocation = occ.kind == OccKind::MacroCall;
                            found.retain(|e| self.is_macro(*e) == invocation);
                        }
                        if found.len() > 1 {
                            (Vec::new(), "ambiguous", "syntactic")
                        } else {
                            let typed = matches!(&occ.qualifier, Qualifier::Ident(r)
                                if matches!(self.binding(f, occ.scope, r), Ok((_, Binding::Local { .. }))));
                            (found, reason, if typed { "inferred" } else { "syntactic" })
                        }
                    }
                };
                let from = self.enclosing(f, occ.scope);
                let mut any = false;
                for to in targets.into_iter().filter_map(|t| self.def_site(t)) {
                    any = true;
                    out.edges.push(Edge {
                        kind,
                        from: from.clone(),
                        site: occ.site.clone(),
                        to: to.clone(),
                        evidence,
                    });
                }
                if !any {
                    out.unresolved.push(Unresolved {
                        kind,
                        from,
                        site: occ.site.clone(),
                        reason,
                    });
                }
            }
            for (i, imp) in facts.imports.iter().enumerate() {
                if imp.local.is_none() {
                    continue;
                }
                let package = facts
                    .path
                    .rsplit('/')
                    .next()
                    .is_some_and(|n| n.starts_with("__init__."));
                let reexport = imp.reexport && (*lang != Lang::Python || package);
                let kind = if reexport {
                    EdgeKind::ReExports
                } else {
                    EdgeKind::Imports
                };
                let mut found = self.follow(f, i, &mut HashSet::new());
                dedup(&mut found);
                match found.as_slice() {
                    [one] if self.def_site(*one).is_some() => out.edges.push(Edge {
                        kind,
                        from: self.enclosing(f, imp.scope),
                        site: imp.site.clone(),
                        to: self.def_site(*one).unwrap().clone(),
                        evidence: "syntactic",
                    }),
                    _ => out.unresolved.push(Unresolved {
                        kind,
                        from: self.enclosing(f, imp.scope),
                        site: imp.site.clone(),
                        reason: "not_a_project_symbol",
                    }),
                }
            }
        }
        out.symbols.sort_by(|a, b| a.1.cmp(&b.1));
        out.edges
            .sort_by(|a, b| (a.kind, &a.site, &a.to).cmp(&(b.kind, &b.site, &b.to)));
        out.unresolved
            .sort_by(|a, b| (a.kind, &a.site).cmp(&(b.kind, &b.site)));
        out
    }
}

fn callable(k: DefKind) -> bool {
    matches!(
        k,
        DefKind::Function | DefKind::Method | DefKind::Class | DefKind::Struct | DefKind::Macro
    )
}

fn join_path(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a}/{b}"),
    }
}

fn dedup(v: &mut Vec<Entity>) {
    let mut seen = HashSet::new();
    v.retain(|e| seen.insert(*e));
}
