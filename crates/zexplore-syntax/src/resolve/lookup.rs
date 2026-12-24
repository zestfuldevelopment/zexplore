//! What a name means where it is written: lexical scope, imports, re-exports and members.

use std::collections::{BTreeSet, HashMap};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use super::builtins;
use super::modules::Module;
use super::rebound::When;
use super::{Item, Key, World};
use crate::facts::{
    Binding, DefinitionId, Export, Holds, ImportId, Language, Position, Qualifier, ScopeId,
    ScopeKind, SiteKind, SymbolKind,
};

/// How many imports, re-exports and supertypes a lookup follows one inside another.
const MAX_CHAIN: usize = 64;
/// How many steps one lookup may take in all. Globs that import each other can make many.
const BUDGET: u32 = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// One symbol, or several that the source does not choose between. Sorted, never empty.
    Items(Vec<Item>),
    /// A parameter or local, with its written type.
    Local {
        written_type: Option<String>,
        scope: ScopeId,
    },
    /// Outside the snapshot.
    External,
    /// Looked for and not there.
    Missing,
}

impl Found {
    pub fn items(mut items: Vec<Item>) -> Found {
        items.sort();
        items.dedup();
        match items.is_empty() {
            true => Found::Missing,
            false => Found::Items(items),
        }
    }

    /// The only item, if there is one and no more.
    pub fn one(&self) -> Option<Item> {
        match self {
            Found::Items(items) if items.len() == 1 && items[0] != Item::Open => Some(items[0]),
            _ => None,
        }
    }
}

/// What the use of a name can stand for, where several things have the name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    Value,
    Call,
    Macro,
    Container,
    /// A type of TypeScript.
    Type,
    /// What can stand before a dot in a TypeScript type.
    Namespace,
    /// Anything that a module hands on to a later lookup, whatever that one wants. A Rust macro
    /// has a namespace of its own and is not among it.
    Offered,
}

/// How many files a renamed import is followed through.
const MAX_RENAMES: u32 = 8;

#[derive(Clone, PartialEq, Eq)]
enum Step {
    Import(usize, ImportId),
    Member(Item, String),
    Supertypes(Item),
}

/// One step of the order in which Python looks through a class and its bases.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ancestor {
    Class(Item),
    /// A base that is no class of the snapshot: the class that names it, its place among that
    /// class's bases, and whether it is outside the repository.
    Unknown(Item, usize, bool),
}

/// Where a lookup has been, so that a cycle ends.
pub(super) struct Trail {
    stack: Vec<Step>,
    /// A cycle or a limit cut something off, so the result holds for this lookup only.
    cut: bool,
    budget: u32,
    /// A limit cut something off, so a name that was not found may still be declared. A cycle
    /// sets only `cut`: every way round it was tried.
    limited: bool,
    /// A module name was followed by a convention that no configuration states, or the `*`
    /// that brought it in may bring in another from outside.
    pub guessed: bool,
    /// What modules in a cycle offered when this lookup first went through them. Going through
    /// them again on every other way round could take for ever. Where a limit cut something off,
    /// also how many steps in that was: with fewer steps behind it, a lookup gets further.
    seen: HashMap<(Item, String), (Found, Option<usize>)>,
}

/// A lookup with limits of its own inside another, which it tells when it ends that a limit cut
/// something off. Nobody has to think of that.
pub(super) struct Apart<'a> {
    own: Trail,
    outer: &'a mut Trail,
}

impl Deref for Apart<'_> {
    type Target = Trail;

    fn deref(&self) -> &Trail {
        &self.own
    }
}

impl DerefMut for Apart<'_> {
    fn deref_mut(&mut self) -> &mut Trail {
        &mut self.own
    }
}

impl Drop for Apart<'_> {
    fn drop(&mut self) {
        self.outer.limited |= self.own.limited;
        // `memo` and `orders` do not keep that a limit was met, so they must not keep the answer.
        self.outer.cut |= self.own.limited;
    }
}

/// An answer that is kept, with whether a limit cut something off. Only a trail that takes that
/// over can have it.
pub(super) struct Kept<T> {
    answer: T,
    limited: bool,
}

impl<T> Kept<T> {
    pub fn new(answer: T, trail: &Trail) -> Kept<T> {
        Kept {
            answer,
            limited: trail.limited,
        }
    }

    pub fn get(&self, trail: &mut Trail) -> &T {
        trail.limited |= self.limited;
        trail.cut |= self.limited;
        &self.answer
    }
}

impl Trail {
    /// For what becomes an edge: `doubt` then takes back what a limit leaves uncertain.
    pub fn of_an_edge() -> Trail {
        Trail::new()
    }

    /// For a lookup that tells nobody of a limit. The use has to say why that is safe.
    pub fn unreported() -> Trail {
        Trail::new()
    }

    /// For a lookup inside this one that does not use up its limits.
    pub fn apart(&mut self) -> Apart<'_> {
        Apart {
            own: Trail::new(),
            outer: self,
        }
    }

    pub fn is_limited(&self) -> bool {
        self.limited
    }

    fn new() -> Trail {
        Trail {
            stack: Vec::new(),
            cut: false,
            budget: BUDGET,
            limited: false,
            guessed: false,
            seen: HashMap::new(),
        }
    }

    fn enter(&mut self, step: Step) -> bool {
        if self.stack.contains(&step) {
            self.cut = true;
            return false;
        }
        if self.budget == 0 || self.stack.len() >= MAX_CHAIN {
            self.cut = true;
            self.limited = true;
            return false;
        }
        self.budget -= 1;
        self.stack.push(step);
        true
    }

    fn leave(&mut self) {
        self.stack.pop();
    }
}

impl World<'_> {
    pub(super) fn is_type(kind: SymbolKind) -> bool {
        matches!(
            kind,
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Class | SymbolKind::Interface
        )
    }

    pub(super) fn kind_of(&self, item: Item) -> Option<SymbolKind> {
        match item {
            Item::Def(f, d) => Some(self.files[f].facts.definitions[d].kind),
            Item::File(_) | Item::Dir(_) | Item::Open => None,
        }
    }

    fn fits(&self, item: Item, want: Want, language: Language) -> bool {
        use SymbolKind::*;
        let kind = self.kind_of(item);
        let rust = language == Language::Rust;
        match want {
            Want::Macro => kind == Some(Macro),
            Want::Value => !(rust && matches!(kind, Some(Macro | Module) | None)),
            Want::Offered => !(rust && kind == Some(Macro)),
            Want::Call => match kind {
                // A TypeScript interface or type alias is no value, though a function of the
                // same name is.
                Some(Macro | Field | Interface) => false,
                Some(TypeAlias) => language != Language::TypeScript,
                Some(Module | Enum) => !rust,
                _ => true,
            },
            Want::Container => !matches!(kind, Some(Function | Method | Macro)),
            Want::Type => !matches!(kind, Some(Function | Method | Constant | Variable | Field)),
            // A function can be merged with a namespace of its name.
            Want::Namespace => !matches!(
                kind,
                Some(Method | Constant | Variable | Field | Interface | TypeAlias)
            ),
        }
    }

    /// Whether the item exists when the code runs. A TypeScript interface or type alias does
    /// not, nor does a namespace that holds nothing else.
    fn is_value(&self, item: Item) -> bool {
        let Item::Def(f, d) = item else { return true };
        let facts = self.files[f].facts;
        if facts.language != Language::TypeScript {
            return true;
        }
        match facts.definitions[d].kind {
            SymbolKind::Interface | SymbolKind::TypeAlias => false,
            SymbolKind::Module => self.bodies(f, d).any(|s| {
                let mut bound = facts.scopes[s].names.values().flatten();
                let of_types = |q: &Qualifier| {
                    matches!(
                        q,
                        Qualifier::Type | Qualifier::Namespace | Qualifier::TypeMember(_)
                    )
                };
                bound.any(|binding| match binding {
                    Binding::Definition(d) => self.is_value(Item::Def(f, *d)),
                    _ => true,
                }) || facts
                    .sites
                    .iter()
                    .any(|site| site.scope == s && !of_types(&site.qualifier))
            }),
            _ => true,
        }
    }

    /// The part of `found` that fits, or `None` to look further.
    fn filter(&self, found: Found, want: Want, language: Language) -> Option<Found> {
        match found {
            Found::Items(mut items) => {
                items.retain(|i| self.fits(*i, want, language));
                (!items.is_empty()).then_some(Found::Items(items))
            }
            Found::Local { .. } if want == Want::Macro => None,
            found => Some(found),
        }
    }

    /// What `name` means where it is written in `scope` of `file` at `at`.
    pub(super) fn lexical(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        at: Position,
        want: Want,
        trail: &mut Trail,
    ) -> Found {
        let facts = self.files[file].facts;
        let language = facts.language;
        let mut s = scope;
        // A `*` further in may bring the name from outside, and would then hide what is found.
        let mut outside = false;
        let mut in_function = false;
        loop {
            let here = &facts.scopes[s];
            if !self.members_only(file, s, scope, name) {
                let types = matches!(want, Want::Type | Want::Namespace);
                let time = match in_function {
                    true => When::In(at),
                    false => When::At(at),
                };
                let own = match self.rebound(file, s, name, time, trail) {
                    Some(found) => found,
                    None => self.bound(file, s, name, Some(at), types, trail),
                };
                let own = own.or_else(|| self.beside(file, s, name, trail));
                // An import that leads nowhere still takes the name.
                if own == Some(Found::Missing) {
                    return Found::Missing;
                }
                if let Some(found) = own.and_then(|f| self.filter(f, want, language)) {
                    trail.guessed |= outside;
                    return found;
                }
                match self.globbed(file, s, name, want, trail) {
                    Some(Found::External) => outside = true,
                    Some(found) => {
                        if let Some(found) = self.filter(found, want, language) {
                            trail.guessed |= outside;
                            return found;
                        }
                    }
                    None => {}
                }
            }
            // A Rust module does not see the items of the module around it.
            if language == Language::Rust && here.kind == ScopeKind::Module {
                break;
            }
            in_function |= here.kind == ScopeKind::Function;
            match here.parent {
                Some(parent) => s = parent,
                None => break,
            }
        }
        match outside {
            true => Found::External,
            false => Found::Missing,
        }
    }

    /// The scopes that hold the members of a definition.
    fn bodies(&self, file: usize, d: DefinitionId) -> impl Iterator<Item = ScopeId> {
        let definition = &self.files[file].facts.definitions[d];
        definition
            .body
            .into_iter()
            .chain(definition.merged.iter().copied())
    }

    /// What `name` means in the namespace or enum block `s` through the other blocks of the
    /// same symbol: a member of an enum, or what a namespace exports.
    fn beside(&self, file: usize, s: ScopeId, name: &str, trail: &mut Trail) -> Option<Found> {
        let facts = self.files[file].facts;
        let d = facts.scopes[s].definition?;
        if facts.definitions[d].merged.is_empty() || facts.scopes[s].kind == ScopeKind::Function {
            return None;
        }
        let is_enum = facts.definitions[d].kind == SymbolKind::Enum;
        let others = self.bodies(file, d).filter(|other| *other != s);
        let found = others.filter_map(|other| match facts.scopes[other].kind {
            ScopeKind::Module => self.shown(file, other, name, trail),
            ScopeKind::Type if is_enum => self.bound(file, other, name, None, false, trail),
            _ => None,
        });
        found.reduce(Found::and)
    }

    /// What the TypeScript namespaces that belong to a definition offer as `name` to code
    /// outside them, all blocks together.
    fn of_namespaces(
        &self,
        file: usize,
        d: DefinitionId,
        name: &str,
        trail: &mut Trail,
    ) -> Option<Found> {
        let scopes = &self.files[file].facts.scopes;
        self.bodies(file, d)
            .filter(|s| scopes[*s].kind == ScopeKind::Module)
            .filter_map(|s| self.shown(file, s, name, trail))
            .reduce(Found::and)
    }

    /// What one block of a TypeScript namespace offers as `name` to code outside it: only what
    /// it exports. In a declaration file that is all of it.
    fn shown(&self, file: usize, s: ScopeId, name: &str, trail: &mut Trail) -> Option<Found> {
        let path = &self.files[file].path;
        let ends = [".d.ts", ".d.mts", ".d.cts"];
        if ends.iter().any(|end| path.ends_with(end)) {
            return self.bound(file, s, name, None, false, trail);
        }
        self.note(Key::Name {
            path: path.clone(),
            name: name.to_string(),
        });
        let facts = self.files[file].facts;
        let of_name = |e: &&Export| e.scope == s && e.exported.text == name;
        let exports: Vec<&Export> = facts.exports.iter().filter(of_name).collect();
        let mut locals: Vec<&str> = exports.iter().map(|e| e.local.text.as_str()).collect();
        locals.sort();
        locals.dedup();
        // An interface can be exported beside a function of its name that is not.
        let is_exported = |item: &Item| match *item {
            Item::Def(f, d) if f == file => {
                let at = facts.definitions[d].name.at;
                exports.iter().any(|e| e.clause || e.local.at == at)
            }
            _ => true,
        };
        let found = locals.into_iter().filter_map(|local| {
            match self.bound(file, s, local, None, false, trail)? {
                Found::Items(mut items) => {
                    items.retain(is_exported);
                    (!items.is_empty()).then_some(Found::Items(items))
                }
                found => Some(found),
            }
        });
        found.reduce(Found::and)
    }

    /// Whether the item is a TypeScript class, whose static members are not on its objects.
    pub(super) fn has_statics(&self, item: Item) -> bool {
        self.kind_of(item) == Some(SymbolKind::Class)
            && matches!(item, Item::Def(f, _)
                if self.files[f].facts.language == Language::TypeScript)
    }

    /// Whether `this` in `scope` is the class around it and not an object of the class.
    pub(super) fn is_in_static(&self, file: usize, scope: ScopeId) -> bool {
        let scopes = &self.files[file].facts.scopes;
        let inside = |s: &ScopeId| scopes[*s].kind != ScopeKind::Type;
        std::iter::successors(Some(scope), |s| scopes[*s].parent)
            .take_while(inside)
            .any(|s| scopes[s].is_static)
    }

    /// What a TypeScript class `extends`, which is where its objects and the class itself
    /// inherit from. What it only implements gives it nothing.
    pub(super) fn extended(&self, class: Item, trail: &mut Trail) -> Option<Found> {
        let Item::Def(f, d) = class else { return None };
        let facts = self.files[f].facts;
        let body = facts.definitions[d].body?;
        let sites = self.bases.get(&(f, body)).into_iter().flatten();
        let mut extends = sites.filter(|site| {
            let named = &facts.sites[**site].qualifier;
            !matches!(named, Qualifier::Type | Qualifier::TypeMember(_))
        });
        Some(self.base(f, *extends.next()?, trail))
    }

    /// What a TypeScript class itself declares as `name`: what a namespace beside it exports,
    /// or a static member.
    pub(super) fn own_statics(
        &self,
        class: Item,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Option<Found> {
        let Item::Def(f, d) = class else { return None };
        let facts = self.files[f].facts;
        let definition = &facts.definitions[d];
        self.note(Key::Members(definition.name.text.clone()));
        // A type that the namespace exports is not there when the code runs, so it leaves the
        // name to a static member.
        let of_a_value = matches!(want, Want::Value | Want::Call);
        let fits = |found| {
            let found = self.filter(found, want, Language::TypeScript)?;
            let Found::Items(mut items) = found else {
                return Some(found);
            };
            items.retain(|i| !of_a_value || self.is_value(*i));
            (!items.is_empty()).then_some(Found::Items(items))
        };
        if let Some(found) = self.of_namespaces(f, d, name, trail).and_then(fits) {
            return Some(found);
        }
        let bound = &facts.scopes[definition.body?].names;
        let of_name = bound.get(name)?.iter().filter_map(|binding| match binding {
            Binding::Definition(d) if facts.definitions[*d].is_static => Some(Item::Def(f, *d)),
            _ => None,
        });
        let mut members: Vec<Item> = of_name.collect();
        // A field takes the name from what stands above, also where it is called.
        let wanted = match want {
            Want::Call => Want::Value,
            want => want,
        };
        members.retain(|i| self.fits(*i, wanted, Language::TypeScript));
        if want == Want::Call
            && members
                .iter()
                .any(|i| self.fits(*i, want, Language::TypeScript))
        {
            members.retain(|i| self.fits(*i, want, Language::TypeScript));
        }
        (!members.is_empty()).then(|| Found::items(members))
    }

    /// The member that a TypeScript class itself has as `name`: its own, or the first that a
    /// class above it has.
    pub(super) fn static_member(
        &self,
        class: Item,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Found {
        if !self.has_statics(class) {
            return Found::Missing;
        }
        if let Some(found) = self.own_statics(class, name, want, trail) {
            return found;
        }
        if !trail.enter(Step::Supertypes(class)) {
            return Found::Missing;
        }
        let above = self.extended(class, trail).and_then(|base| base.one());
        let found = above.map(|base| self.static_member(base, name, want, trail));
        trail.leave();
        found.unwrap_or(Found::Missing)
    }

    /// Whether `s`, seen from `from` inside it, has `name` as a member only, which a bare
    /// name does not reach: `self.name` or `Self::name` does.
    fn members_only(&self, file: usize, s: ScopeId, from: ScopeId, name: &str) -> bool {
        let facts = self.files[file].facts;
        let here = &facts.scopes[s];
        if here.kind != ScopeKind::Type {
            return false;
        }
        match facts.language {
            // A Python class body sees its own names, and its methods do not. The type
            // parameters of a definition in the body see them too.
            Language::Python => {
                // The class body sees them, and so do the type parameters and the annotations
                // of a definition that stands in it.
                let mut at = from;
                while at != s {
                    let between = &facts.scopes[at];
                    let through = matches!(
                        between.kind,
                        ScopeKind::TypeParameters | ScopeKind::Annotations
                    );
                    match between.parent {
                        Some(parent) if through => at = parent,
                        _ => return true,
                    }
                }
                false
            }
            // A type parameter is a name there, and a TypeScript enum's members are in its
            // initializers.
            language => {
                let mut bound = here.names.get(name).into_iter().flatten();
                let of_enum = here.definition.is_some_and(|d| {
                    language == Language::TypeScript
                        && facts.definitions[d].kind == SymbolKind::Enum
                });
                !of_enum && !bound.any(|b| matches!(b, Binding::Local { .. }))
            }
        }
    }

    /// Whether a declaration or an import in reach takes `name`, wherever it leads.
    pub(super) fn takes(&self, file: usize, scope: ScopeId, name: &str) -> bool {
        let facts = self.files[file].facts;
        let mut s = scope;
        loop {
            let here = &facts.scopes[s];
            let taken = here.names.get(name).into_iter().flatten();
            if !self.members_only(file, s, scope, name) && { taken }
                .any(|b| !matches!(b, Binding::Local { .. }))
            {
                return true;
            }
            if facts.language == Language::Rust && here.kind == ScopeKind::Module {
                return false;
            }
            match here.parent {
                Some(parent) => s = parent,
                None => return false,
            }
        }
    }

    /// Whether `name` is the language's own, with no declaration here to hide it.
    pub(super) fn builtin(&self, file: usize, scope: ScopeId, name: &str) -> bool {
        builtins::is_builtin(self.files[file].facts.language, name)
            && !self.takes(file, scope, name)
    }

    /// What `scope` itself declares or imports as `name`, or `None` if it does neither. A
    /// position hides the locals that are bound after it.
    pub(super) fn bound(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        at: Option<Position>,
        types: bool,
        trail: &mut Trail,
    ) -> Option<Found> {
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: name.to_string(),
        });
        let facts = self.files[file].facts;
        let bindings = facts.scopes[scope].names.get(name)?;
        let mut locals = bindings.iter().rev().filter_map(|binding| match binding {
            Binding::Local {
                written_type,
                from,
                or_constant,
                holds,
                ..
            } if from.is_none_or(|from| at.is_none_or(|at| from <= at))
                && (!types || *holds == Holds::Type) =>
            {
                Some((written_type, or_constant))
            }
            _ => None,
        });
        let mut local = locals.next();
        // A Rust `let` hides the one before it. Elsewhere any other binding of the name may
        // have been the last to run, so none of their types holds.
        if facts.language != Language::Rust
            && bindings.len() > 1
            && let Some((written_type, _)) = &mut local
        {
            *written_type = &None;
        }
        if let Some((written_type, or_constant)) = local
            && (or_constant.is_none() || self.constant(file, scope, name, trail).is_none())
        {
            return Some(Found::Local {
                written_type: written_type.clone(),
                scope,
            });
        }
        let mut items = Vec::new();
        let (mut external, mut missing) = (false, false);
        for binding in bindings {
            match binding {
                Binding::Definition(d) => items.push(Item::Def(file, *d)),
                Binding::Import(i) => match self.import(file, *i, trail) {
                    Found::Items(found) => items.extend(found),
                    Found::External => external = true,
                    Found::Missing => missing = true,
                    Found::Local { .. } => {}
                },
                Binding::Local { .. } => {}
            }
        }
        match (items.is_empty(), external, missing) {
            (false, ..) => Some(Found::items(items)),
            (true, true, _) => Some(Found::External),
            (true, false, true) => Some(Found::Missing),
            _ => None,
        }
    }

    /// The constant, unit struct or variant that a bare name in a Rust pattern would name: one
    /// that is declared or imported in reach, whatever locals there are.
    pub(super) fn constant(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        trail: &mut Trail,
    ) -> Option<Found> {
        let facts = self.files[file].facts;
        let mut s = scope;
        loop {
            let here = &facts.scopes[s];
            let mut items = Vec::new();
            for binding in here.names.get(name).into_iter().flatten() {
                match binding {
                    Binding::Definition(d) => items.push(Item::Def(file, *d)),
                    Binding::Import(i) => {
                        if let Found::Items(found) = self.import(file, *i, trail) {
                            items.extend(found);
                        }
                    }
                    Binding::Local { .. } => {}
                }
            }
            if let Some(Found::Items(found)) = self.globbed(file, s, name, Want::Value, trail) {
                items.extend(found);
            }
            items.retain(|i| {
                matches!(
                    self.kind_of(*i),
                    Some(SymbolKind::Constant | SymbolKind::Struct | SymbolKind::EnumMember)
                )
            });
            if !items.is_empty() {
                return Some(Found::items(items));
            }
            if here.kind == ScopeKind::Module {
                return None;
            }
            s = here.parent?;
        }
    }

    /// What the glob imports of `scope` bring in as `name`, for a use that takes `want`.
    fn globbed(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Option<Found> {
        // The first name of a path may be a module that a glob brings in.
        let want = match want {
            Want::Container | Want::Offered => want,
            _ => Want::Value,
        };
        let facts = self.files[file].facts;
        match facts.language {
            // `export * from` offers names to others and brings none into the file.
            Language::TypeScript => return None,
            Language::Python if name.starts_with('_') => return None,
            _ => {}
        }
        let mut items = Vec::new();
        let mut external = false;
        for &id in self.globs.get(&(file, scope))? {
            match self.import(file, id, trail) {
                Found::Items(targets) => {
                    for target in targets {
                        match self.member(target, name, want, trail) {
                            Found::Items(found) => items.extend(found),
                            Found::External => external = true,
                            _ => {}
                        }
                    }
                }
                Found::External => external = true,
                _ => {}
            }
        }
        // As under two `cfg`s, of which one re-exports a crate.
        if external && !items.is_empty() {
            trail.guessed = true;
        }
        match (items.is_empty(), external) {
            (false, _) => Some(Found::items(items)),
            (true, true) => Some(Found::External),
            (true, false) => None,
        }
    }

    /// The full name of what `dotted` is bound to in `scope`, where imports take it from
    /// outside the snapshot: `importlib.import_module` for `il.import_module` after
    /// `import importlib as il`, or for `im` after a `from` import as `im`, also through other
    /// files of the snapshot.
    pub(super) fn imported_name(
        &self,
        file: usize,
        scope: ScopeId,
        dotted: &str,
        depth: u32,
    ) -> Option<String> {
        if depth > MAX_RENAMES {
            return None;
        }
        let (head, rest) = match dotted.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (dotted, None),
        };
        let facts = self.files[file].facts;
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: head.to_string(),
        });
        let mut s = scope;
        let bindings = loop {
            match (facts.scopes[s].names.get(head), facts.scopes[s].parent) {
                (Some(bindings), _) => break Some(bindings),
                (None, Some(parent)) => s = parent,
                (None, None) => break None,
            }
        };
        let joined = |parts: [Option<&str>; 3]| {
            let parts: Vec<&str> = parts.into_iter().flatten().collect();
            parts.join(".")
        };
        let Some(bindings) = bindings else {
            // A `*` import may bring it in.
            let globs = facts.imports.iter();
            let mut globs = globs.filter(|i| i.member.is_none() && i.local_name.is_none());
            return globs.find_map(|glob| {
                let Module::Found { item, .. } = self.python_module(file, &glob.module) else {
                    return None;
                };
                let Item::File(of) = item else {
                    return None;
                };
                self.imported_name(of, 0, dotted, depth + 1)
            });
        };
        bindings.iter().find_map(|binding| {
            let Binding::Import(id) = binding else {
                return None;
            };
            let import = &facts.imports[*id];
            let member = import.member.as_ref().map(|m| m.text.as_str());
            // `import a.b` binds `a`.
            let first = import.module.split('.').next().unwrap_or_default();
            let local = import.local_name.as_ref().map(|l| l.text.as_str());
            let module = match member {
                None if local == Some(first) => first,
                _ => &import.module,
            };
            match self.python_module(file, module) {
                Module::Found {
                    item: Item::File(of),
                    ..
                } => {
                    let inside = joined([member, rest, None]);
                    self.imported_name(of, 0, &inside, depth + 1)
                }
                Module::Found { .. } => None,
                _ => Some(joined([Some(module), member, rest])),
            }
        })
    }

    /// What an import brings in.
    pub(super) fn import(&self, file: usize, id: ImportId, trail: &mut Trail) -> Found {
        if !trail.enter(Step::Import(file, id)) {
            return Found::Missing;
        }
        let found = self.follow(file, id, trail);
        trail.leave();
        found
    }

    fn follow(&self, file: usize, id: ImportId, trail: &mut Trail) -> Found {
        let facts = self.files[file].facts;
        let import = &facts.imports[id];
        let member = import.member.as_ref().map(|m| m.text.as_str());
        let module = match facts.language {
            Language::Rust => {
                if let Some(child) = self.mod_child(file, id) {
                    return Found::Items(vec![Item::File(child)]);
                }
                // A `mod x;` with no file yet: making one changes the answer.
                let root = self.is_root(&self.files[file].path);
                for path in self.module_files(file, id, root).into_iter().flatten() {
                    self.note(Key::File(path));
                }
                let path = rust_segments(&import.module);
                let container = self.rust_path(file, import.scope, &path, import.at, trail);
                return match member {
                    // `use a::{self}`, `use a::*`
                    None => container,
                    Some(member) => match container.one() {
                        Some(item) => {
                            let named = self
                                .member(item, member, Want::Value, trail)
                                .or_module(|| self.member(item, member, Want::Container, trail));
                            // A macro has a namespace of its own.
                            let found = named.and(self.member(item, member, Want::Macro, trail));
                            let root = matches!(path[..], ["crate"] | ["$crate"]);
                            match self.exported_macros(item, root, member) {
                                Some(items) if found == Found::Missing => {
                                    trail.guessed = true;
                                    Found::items(items)
                                }
                                _ => found,
                            }
                        }
                        None => container,
                    },
                };
            }
            Language::Python => {
                // `import a.b` binds `a`, and `import a.b as c` binds `a.b`.
                let head = import.module.split('.').next().unwrap_or_default();
                let local = import.local_name.as_ref().map(|l| l.text.as_str());
                let name = match member {
                    None if local == Some(head) => head,
                    _ => &import.module,
                };
                self.python_module(file, name)
            }
            Language::TypeScript => self.typescript_module(file, &import.module),
        };
        match (module, member) {
            (Module::External, _) => Found::External,
            (Module::Missing, _) => Found::Missing,
            (Module::Found { item, guessed }, member) => {
                trail.guessed |= guessed;
                match member {
                    None => Found::Items(vec![item]),
                    Some(member) => self.member(item, member, Want::Value, trail),
                }
            }
        }
    }

    /// The module path `segments`, written in `scope` of a Rust file.
    pub(super) fn rust_path(
        &self,
        file: usize,
        scope: ScopeId,
        segments: &[&str],
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        let here = self.module_of(file, scope);
        let Some((first, mut rest)) = segments.split_first() else {
            return Found::Items(vec![here]);
        };
        let mut found = match *first {
            "crate" | "$crate" => Found::Items(vec![self.crate_root(here)]),
            "self" => Found::Items(vec![here]),
            "Self" => match self.self_type(file, scope, trail) {
                Some(item) => Found::Items(vec![item]),
                None => Found::Missing,
            },
            "super" => match self.parent_module(here) {
                Some(parent) => Found::Items(vec![parent]),
                None => Found::Missing,
            },
            // `::name` is a crate, of this repository or outside it.
            "" => match rest.split_first() {
                Some((next, after)) => match self.crate_named(next) {
                    Some(root) => {
                        rest = after;
                        Found::Items(vec![Item::File(root)])
                    }
                    None => Found::External,
                },
                None => Found::External,
            },
            name => {
                let lexical = self.lexical(file, scope, name, at, Want::Container, trail);
                match lexical {
                    // `T::new` of a generic `T` is whatever `T` turns out to be.
                    Found::Local { .. } => Found::Missing,
                    Found::Missing if self.takes(file, scope, name) => Found::Missing,
                    Found::Missing => match self.crate_named(name) {
                        Some(root) => Found::Items(vec![Item::File(root)]),
                        None if self.leaves(file, name) => Found::External,
                        None => Found::Missing,
                    },
                    found => found,
                }
            }
        };
        while let Some((segment, after)) = rest.split_first() {
            rest = after;
            found = match found.one() {
                Some(item) if *segment == "super" => match self.parent_module(item) {
                    Some(parent) => Found::Items(vec![parent]),
                    None => Found::Missing,
                },
                Some(item) => self.member(item, segment, Want::Container, trail),
                None => return found,
            };
        }
        found
    }

    /// `name` in a module or a type.
    pub(super) fn member(
        &self,
        container: Item,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Found {
        let Item::Def(f, d) = container else {
            let language = match container {
                Item::File(f) => self.files[f].facts.language,
                _ => Language::Python,
            };
            let found = self.module_member(container, name, trail);
            return self.offers(container, found, want, language, trail);
        };
        let facts = self.files[f].facts;
        let definition = &facts.definitions[d];
        let found = match definition.kind {
            SymbolKind::Module => {
                let found = self.module_member(container, name, trail);
                return self.offers(container, found, want, facts.language, trail);
            }
            SymbolKind::Enum if !definition.merged.is_empty() => {
                let named = self.of_namespaces(f, d, name, trail);
                let named = named.and_then(|found| self.filter(found, want, facts.language));
                named.unwrap_or_else(|| self.type_member(container, name, want, trail))
            }
            SymbolKind::Struct
            | SymbolKind::Enum
            | SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::EnumMember => match self.has_statics(container) {
                // It fits already. A static field stays in where it is called.
                true => return self.static_member(container, name, want, trail),
                false => self.type_member(container, name, want, trail),
            },
            // A method of an object literal is named after the variable that holds it.
            SymbolKind::Constant | SymbolKind::Variable => {
                let qualified = format!("{}.{name}", definition.qualified_name);
                let methods = self.methods_named.get(&(f, qualified));
                // Of a class that a variable holds, only the static ones.
                let is_on_it = |method: &Item| match *method {
                    Item::Def(f, d) => {
                        let facts = self.files[f].facts;
                        let method = &facts.definitions[d];
                        facts.language != Language::TypeScript
                            || facts.scopes[method.scope].kind != ScopeKind::Type
                            || method.is_static
                    }
                    _ => true,
                };
                let methods = methods.into_iter().flatten().copied();
                Found::items(methods.filter(is_on_it).collect())
            }
            // Of a TypeScript function, only the namespaces that merged with it.
            SymbolKind::Function if !definition.merged.is_empty() => {
                let found = self.of_namespaces(f, d, name, trail);
                found.unwrap_or(Found::Missing)
            }
            _ => Found::Missing,
        };
        self.filter(found, want, facts.language)
            .unwrap_or(Found::Missing)
    }

    /// The part of what a module offers that fits. What it has can leave the other namespace of
    /// Rust free, and a `*` may then bring the name from outside.
    fn offers(
        &self,
        module: Item,
        found: Found,
        want: Want,
        language: Language,
        trail: &mut Trail,
    ) -> Found {
        let has = matches!(found, Found::Items(_));
        match self.filter(found, want, language) {
            Some(found) => found,
            None if has && language == Language::Rust && want != Want::Macro => {
                match self.passes_on_a_crate(module, &mut BTreeSet::new(), trail) {
                    true => Found::External,
                    false => Found::Missing,
                }
            }
            None => Found::Missing,
        }
    }

    /// Whether a `*` in this Rust module, or in one that it leads to, names something outside.
    fn passes_on_a_crate(
        &self,
        module: Item,
        seen: &mut BTreeSet<Item>,
        trail: &mut Trail,
    ) -> bool {
        let place = match module {
            Item::File(f) => Some((f, 0)),
            Item::Def(f, d) => self.files[f].facts.definitions[d]
                .body
                .map(|body| (f, body)),
            Item::Dir(_) | Item::Open => None,
        };
        let Some((file, scope)) = place.filter(|_| seen.insert(module)) else {
            return false;
        };
        let globs = self.globs.get(&(file, scope)).into_iter().flatten();
        globs
            .into_iter()
            .any(|&id| match self.import(file, id, trail) {
                Found::External => true,
                Found::Items(items) => items
                    .into_iter()
                    .any(|item| self.passes_on_a_crate(item, seen, trail)),
                _ => false,
            })
    }

    /// What a module offers as `name`.
    fn module_member(&self, module: Item, name: &str, trail: &mut Trail) -> Found {
        let key = (module, name.to_string());
        if let Some((found, keys, guessed)) = self.memo.borrow().get(&key) {
            self.keys.borrow_mut().extend(keys.iter().cloned());
            trail.guessed |= guessed;
            return found.clone();
        }
        let steps = trail.stack.len();
        if let Some((found, cut_at)) = trail.seen.get(&key)
            && cut_at.is_none_or(|cut_at| steps >= cut_at)
        {
            let found = found.clone();
            trail.cut = true;
            return found;
        }
        if !trail.enter(Step::Member(module, name.to_string())) {
            return Found::Missing;
        }
        let (cut, noted) = (trail.cut, self.keys.borrow().len());
        let guessed = std::mem::take(&mut trail.guessed);
        let limited = std::mem::take(&mut trail.limited);
        trail.cut = false;
        let found = self.offered(module, name, trail);
        trail.leave();
        let keys = self.noted_since(noted, |_| true);
        if trail.cut {
            let cut_at = trail.limited.then_some(steps);
            trail.seen.insert(key, (found.clone(), cut_at));
        } else {
            let entry = (found.clone(), keys, trail.guessed);
            self.memo.borrow_mut().insert(key, entry);
        }
        trail.limited |= limited;
        trail.guessed |= guessed;
        trail.cut |= cut;
        found
    }

    fn offered(&self, module: Item, name: &str, trail: &mut Trail) -> Found {
        let (file, scope) = match module {
            Item::Dir(dir) => return self.submodule(&self.python_dirs[dir], name),
            Item::File(f) => (f, 0),
            Item::Def(f, d) => match self.files[f].facts.definitions[d].body {
                Some(body) => (f, body),
                None => return Found::Missing,
            },
            Item::Open => return Found::Missing,
        };
        let language = self.files[file].facts.language;
        if language == Language::TypeScript && scope == 0 && self.has_exports(file) {
            return self.exported(file, name, trail);
        }
        if let (Item::Def(_, d), Language::TypeScript) = (module, language) {
            let found = self.of_namespaces(file, d, name, trail);
            return found.unwrap_or(Found::Missing);
        }
        let own = match self.rebound(file, scope, name, When::After, trail) {
            Some(found) => found,
            None => self.bound(file, scope, name, None, false, trail),
        };
        let found = match own {
            Some(Found::Items(items)) if language == Language::Rust => {
                Some(self.beside_globs(file, scope, name, items, trail))
            }
            own => own.or_else(|| self.globbed(file, scope, name, Want::Offered, trail)),
        };
        let package = match module {
            Item::File(f) => self.files[f].path.strip_suffix("__init__.py"),
            _ => None,
        };
        match (found, package) {
            (Some(found @ (Found::Items(_) | Found::External | Found::Local { .. })), _) => found,
            (_, Some(dir)) if language == Language::Python => {
                self.submodule(dir.trim_end_matches('/'), name)
            }
            _ => Found::Missing,
        }
    }

    /// `own`, and what a `*` brings under the same name in a namespace that `own` leaves free.
    /// A Rust function and a module of one name stand side by side.
    fn beside_globs(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        mut own: Vec<Item>,
        trail: &mut Trail,
    ) -> Found {
        use SymbolKind::*;
        let is_type = |i: &Item| {
            let kind = self.kind_of(*i);
            matches!(
                kind,
                None | Some(Module | Struct | Enum | Interface | TypeAlias)
            )
        };
        let has = [false, true].map(|types| own.iter().any(|i| is_type(i) == types));
        if let Some(Found::Items(more)) = self.globbed(file, scope, name, Want::Offered, trail) {
            own.extend(more.into_iter().filter(|i| !has[usize::from(is_type(i))]));
        }
        Found::items(own)
    }

    /// The module `name` inside the Python package at `dir`.
    pub(super) fn submodule(&self, dir: &str, name: &str) -> Found {
        let Some(path) = super::config::join(dir, name) else {
            return Found::Missing;
        };
        let file = self.file_at(&format!("{path}.py"), Language::Python);
        let item = file.map(Item::File).or_else(|| self.python_package(&path));
        Found::items(item.into_iter().collect())
    }

    pub(super) fn has_exports(&self, file: usize) -> bool {
        let facts = self.files[file].facts;
        !facts.exports.is_empty() || facts.imports.iter().any(|i| i.re_export && i.scope == 0)
    }

    /// What a TypeScript module exports as `name`.
    fn exported(&self, file: usize, name: &str, trail: &mut Trail) -> Found {
        self.note(Key::Name {
            path: self.files[file].path.clone(),
            name: name.to_string(),
        });
        let facts = self.files[file].facts;
        let mut items = Vec::new();
        let (mut external, mut own) = (false, false);
        let mut take = |found: Found, items: &mut Vec<Item>| match found {
            Found::Items(found) => items.extend(found),
            Found::External => external = true,
            _ => {}
        };
        for export in &facts.exports {
            if export.scope == 0 && export.exported.text == name {
                own = true;
                let found = self.bound(file, 0, &export.local.text, None, false, trail);
                take(found.unwrap_or(Found::Missing), &mut items);
            }
        }
        for (id, import) in facts.imports.iter().enumerate() {
            let named = import.local_name.as_ref().is_some_and(|l| l.text == name);
            if import.re_export && import.scope == 0 && named {
                own = true;
                take(self.import(file, id, trail), &mut items);
            }
        }
        // A file's own export hides the same name from `export *`, which never offers `default`.
        if !own && name != "default" {
            for &id in self.globs.get(&(file, 0)).into_iter().flatten() {
                if !facts.imports[id].re_export {
                    continue;
                }
                match self.import(file, id, trail) {
                    Found::Items(targets) => {
                        for target in targets {
                            take(self.module_member(target, name, trail), &mut items);
                        }
                    }
                    found => take(found, &mut items),
                }
            }
        }
        match (items.is_empty(), external) {
            (false, _) => Found::items(items),
            (true, true) => Found::External,
            (true, false) => Found::Missing,
        }
    }

    /// The members called `name` that the type declares itself for its objects: in its body or
    /// inherent impls, and in its trait impls.
    pub(super) fn own_members(&self, ty: Item, name: &str) -> (Vec<Item>, Vec<Item>) {
        let (mut inherent, mut by_trait) = (Vec::new(), Vec::new());
        let Item::Def(f, d) = ty else {
            return (inherent, by_trait);
        };
        let mut scopes = Vec::new();
        // What a namespace beside a TypeScript class has is no member of its instances.
        let kinds = &self.files[f].facts.scopes;
        let bodies = self.bodies(f, d);
        let bodies = bodies.filter(|body| kinds[*body].kind != ScopeKind::Module);
        scopes.extend(bodies.map(|body| (f, body, false)));
        for block in self.impls.get(&ty).into_iter().flatten() {
            scopes.push((block.file, block.scope, block.of.is_some()));
        }
        for (file, scope, of_trait) in scopes {
            let facts = self.files[file].facts;
            let into = match of_trait {
                true => &mut by_trait,
                false => &mut inherent,
            };
            for binding in facts.scopes[scope].names.get(name).into_iter().flatten() {
                if let Binding::Definition(d) = binding
                    && !facts.definitions[*d].is_static
                {
                    into.push(Item::Def(file, *d));
                }
            }
            // A Rust field is not bound by its name.
            for &d in self.fields.get(&(file, scope)).into_iter().flatten() {
                let field = &facts.definitions[d];
                let is_new = !into.contains(&Item::Def(file, d));
                if field.name.text == name && !field.is_static && is_new {
                    into.push(Item::Def(file, d));
                }
            }
        }
        (inherent, by_trait)
    }

    /// The member called `name` of a type: its own, or the first that a supertype has.
    pub(super) fn type_member(&self, ty: Item, name: &str, want: Want, trail: &mut Trail) -> Found {
        if self.is_python(ty) {
            return self.python_member(ty, 0, name, want, trail);
        }
        let members = self.declared_members(ty, name, want, trail);
        if !members.is_empty() {
            return Found::items(members);
        }
        if !trail.enter(Step::Supertypes(ty)) {
            return Found::Missing;
        }
        let (mut from_classes, mut from_others) = (Vec::new(), Vec::new());
        for base in self.supertypes(ty, trail) {
            let Some(base) = base.one() else { continue };
            if let Found::Items(items) = self.type_member(base, name, want, trail) {
                match self.kind_of(base) {
                    Some(SymbolKind::Class) => from_classes.extend(items),
                    _ => from_others.extend(items),
                }
            }
        }
        trail.leave();
        // What a base class has is what runs. Interfaces and supertraits that both have the
        // name leave it open which is meant.
        match from_classes.is_empty() {
            true => Found::items(from_others),
            false => Found::items(from_classes),
        }
    }

    /// The members that the type declares itself, by what the use of the name can mean.
    fn declared_members(&self, ty: Item, name: &str, want: Want, trail: &mut Trail) -> Vec<Item> {
        if let Item::Def(f, d) = ty {
            let written = &self.files[f].facts.definitions[d].name.text;
            self.note(Key::Members(written.clone()));
        }
        if let Some(last) = self.last_member(ty, name, trail) {
            return last;
        }
        let (inherent, by_trait) = self.own_members(ty, name);
        let mut members = match inherent.is_empty() {
            true => by_trait,
            false => inherent,
        };
        // A field and a method can share a name: a call means the method.
        let field = |i: &Item| self.kind_of(*i) == Some(SymbolKind::Field);
        let preferred = |i: &Item| field(i) != (want == Want::Call);
        if members.iter().any(preferred) {
            members.retain(preferred);
        }
        members
    }

    pub(super) fn is_class(&self, item: Item) -> bool {
        self.kind_of(item) == Some(SymbolKind::Class)
    }

    pub(super) fn is_python(&self, item: Item) -> bool {
        matches!(item, Item::Def(f, _) if self.files[f].facts.language == Language::Python)
    }

    /// The member of a Python class that its method resolution order reaches first, after
    /// `skip` steps of it: 1 for `super()`. A base that cannot be read and comes before the
    /// answer may have the name, so the answer is then a guess.
    pub(super) fn python_member(
        &self,
        class: Item,
        skip: usize,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Found {
        // With no consistent order Python makes no class: only its own names are certain.
        let order = self.order(class, trail);
        let order = order.unwrap_or_else(|| Rc::from([Ancestor::Class(class)]));
        let mut unread = false;
        for ancestor in order.iter().skip(skip) {
            match *ancestor {
                Ancestor::Unknown(..) => unread = true,
                Ancestor::Class(ty) => {
                    let members = self.declared_members(ty, name, want, trail);
                    if !members.is_empty() {
                        trail.guessed |= unread;
                        return Found::items(members);
                    }
                }
            }
        }
        Found::Missing
    }

    /// A Python class and its bases in the order that C3 gives them, or `None` if there is no
    /// such order, or a cycle or a limit cut the walk.
    pub(super) fn order(&self, class: Item, trail: &mut Trail) -> Option<Rc<[Ancestor]>> {
        if let Some((order, keys, guessed)) = self.orders.borrow().get(&class) {
            self.keys.borrow_mut().extend(keys.iter().cloned());
            trail.guessed |= guessed;
            return order.clone();
        }
        if !trail.enter(Step::Supertypes(class)) {
            return None;
        }
        let (cut, noted) = (trail.cut, self.keys.borrow().len());
        let guessed = std::mem::take(&mut trail.guessed);
        trail.cut = false;
        let order = self.linearize(class, trail).map(Rc::<[Ancestor]>::from);
        trail.leave();
        let keys = self.noted_since(noted, |_| true);
        if !trail.cut {
            let entry = (order.clone(), keys, trail.guessed);
            self.orders.borrow_mut().insert(class, entry);
        }
        trail.guessed |= guessed;
        trail.cut |= cut;
        order
    }

    fn linearize(&self, class: Item, trail: &mut Trail) -> Option<Vec<Ancestor>> {
        let mut lists = Vec::new();
        let mut bases = Vec::new();
        for (i, base) in self.supertypes(class, trail).into_iter().enumerate() {
            // A variable can hold any class, and at another place another one.
            let list = match base.one().filter(|b| self.is_class(*b)) {
                Some(base) => self.order(base, trail)?.to_vec(),
                None => vec![Ancestor::Unknown(class, i, base == Found::External)],
            };
            bases.extend(list.first().copied());
            lists.push(list);
        }
        lists.push(bases);
        merge(class, &lists, BUDGET as usize, trail)
    }

    /// The macros called `name` that `#[macro_export]`, which is not read, may have put in
    /// `root`, the root of their crate. `by_path`: it was written as `crate` or `$crate`.
    pub(super) fn exported_macros(
        &self,
        root: Item,
        by_path: bool,
        name: &str,
    ) -> Option<Vec<Item>> {
        let Item::File(file) = root else {
            return None;
        };
        if !by_path && !self.is_root(&self.files[file].path) {
            return None;
        }
        self.note(Key::Declared(name.to_string()));
        let crate_of = |f: usize| self.crate_of(f).map(|c| c.dir.as_str());
        let items: Vec<Item> = self
            .macros
            .get(name)?
            .iter()
            .copied()
            .filter(|item| matches!(item, Item::Def(f, _) if crate_of(*f) == crate_of(file)))
            .collect();
        (!items.is_empty()).then_some(items)
    }

    /// What each supertype of a type means, in the order written.
    pub(super) fn supertypes(&self, ty: Item, trail: &mut Trail) -> Vec<Found> {
        let Item::Def(f, d) = ty else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for body in self.bodies(f, d) {
            let unknown = &self.files[f].facts.scopes[body].unknown_bases;
            let named = self.bases.get(&(f, body)).map_or(&[][..], Vec::as_slice);
            let mut named = named.iter();
            for place in 0..named.len() + unknown.len() {
                let site = match unknown.contains(&place) {
                    true => None,
                    false => named.next(),
                };
                found.push(site.map_or(Found::Missing, |s| self.base(f, *s, trail)));
            }
        }
        for block in self.impls.get(&ty).into_iter().flatten() {
            if let Some(of) = block.of {
                found.push(Found::Items(vec![of]));
            }
        }
        found
    }

    /// What the supertype at site `site` of `file` names.
    pub(super) fn base(&self, file: usize, site: usize, trail: &mut Trail) -> Found {
        let facts = self.files[file].facts;
        let site = &facts.sites[site];
        debug_assert_eq!(site.kind, SiteKind::Base);
        let outside = facts.scopes[site.scope].parent.unwrap_or(site.scope);
        let written = match &site.qualifier {
            crate::facts::Qualifier::Path(path) => {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let container = self.rust_path(file, outside, &path, site.name.at, trail);
                return match container.one() {
                    Some(item) => self.member(item, &site.name.text, Want::Container, trail),
                    None => container,
                };
            }
            crate::facts::Qualifier::Name(chain) => format!("{chain}.{}", site.name.text),
            // `get().Base`: a class of the same name is not meant.
            crate::facts::Qualifier::Expression => return Found::Missing,
            crate::facts::Qualifier::TypeMember(chain) => {
                let mut parts = chain.split('.');
                let head = parts.next().unwrap_or_default();
                let at = site.name.at;
                let mut found = self.lexical(file, outside, head, at, Want::Namespace, trail);
                for part in parts.chain([site.name.text.as_str()]) {
                    let Some(item) = found.one() else { break };
                    found = self.member(item, part, Want::Container, trail);
                }
                return found;
            }
            // A value of the same name does not hide an interface.
            crate::facts::Qualifier::Type => {
                let (name, at) = (&site.name.text, site.name.at);
                return self.lexical(file, outside, name, at, Want::Type, trail);
            }
            _ => site.name.text.clone(),
        };
        self.named_type(file, outside, &written, site.name.at, trail)
    }

    /// What the written type of a variable, a parameter or an object names. In TypeScript a
    /// value of the same name does not hide it. `new X()` names a value, and goes to
    /// [`Self::named_type`].
    pub(super) fn annotated_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        match self.files[file].facts.language {
            Language::TypeScript => self.lexical(file, scope, written, at, Want::Type, trail),
            _ => self.named_type(file, scope, written, at, trail),
        }
    }

    /// What a written type such as `&dyn a::B<C>` or `a.B` names.
    pub(super) fn named_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        let mut written = written.trim().trim_matches(['"', '\'']);
        loop {
            let shorter = written.trim_start_matches('&').trim_start();
            let shorter = ["mut ", "dyn ", "impl ", "readonly "]
                .iter()
                .find_map(|p| shorter.strip_prefix(p))
                .unwrap_or(shorter);
            if shorter == written {
                break;
            }
            written = shorter.trim_start();
        }
        let written = written
            .split(['<', '[', '(', ' '])
            .next()
            .unwrap_or_default();
        let rust = self.files[file].facts.language == Language::Rust;
        let parts: Vec<&str> = match rust {
            true => rust_segments(written),
            false => written.split('.').collect(),
        };
        let Some((last, front)) = parts.split_last() else {
            return Found::Missing;
        };
        if rust && *last == "Self" && front.is_empty() {
            return match self.self_type(file, scope, trail) {
                Some(item) => Found::Items(vec![item]),
                None => Found::Missing,
            };
        }
        if front.is_empty() {
            return self.lexical(file, scope, last, at, Want::Container, trail);
        }
        let mut found = match rust {
            true => self.rust_path(file, scope, front, at, trail),
            false => {
                let mut found = self.lexical(file, scope, front[0], at, Want::Container, trail);
                for part in &front[1..] {
                    match found.one() {
                        Some(item) => found = self.member(item, part, Want::Container, trail),
                        None => break,
                    }
                }
                found
            }
        };
        if let Some(item) = found.one() {
            found = self.member(item, last, Want::Container, trail);
        }
        found
    }

    /// The type whose body or `impl` block is around `scope`.
    pub(super) fn self_type(&self, file: usize, scope: ScopeId, trail: &mut Trail) -> Option<Item> {
        let facts = self.files[file].facts;
        let mut at = Some(scope);
        while let Some(s) = at {
            let here = &facts.scopes[s];
            if here.kind == ScopeKind::Type {
                return match here.definition {
                    Some(d) => Some(Item::Def(file, d)),
                    // An `impl` block names its type, seen from outside the block.
                    None => {
                        let written = here.type_name.as_deref()?;
                        let outside = here.parent?;
                        let at = Position { line: 1, column: 1 };
                        self.named_type(file, outside, written, at, trail).one()
                    }
                };
            }
            at = here.parent;
        }
        None
    }

    /// The function or method that a site of `scope` is in.
    pub(super) fn enclosing(&self, file: usize, scope: ScopeId) -> Option<DefinitionId> {
        let facts = self.files[file].facts;
        let mut at = Some(scope);
        while let Some(s) = at {
            let here = &facts.scopes[s];
            // A namespace that merged with a function is not run by a call of it.
            if let Some(d) = here.definition
                && here.kind != ScopeKind::Module
                && matches!(
                    facts.definitions[d].kind,
                    SymbolKind::Function | SymbolKind::Method
                )
            {
                return Some(d);
            }
            at = here.parent;
        }
        None
    }
}

impl Found {
    /// What `self` and `other` found between them.
    fn and(self, other: Found) -> Found {
        match (self, other) {
            (Found::Items(mut a), Found::Items(b)) => {
                a.extend(b);
                Found::items(a)
            }
            (Found::Missing, other) => other,
            (found, _) => found,
        }
    }

    /// `self`, or what `other` finds if this found nothing.
    fn or_module(self, other: impl FnOnce() -> Found) -> Found {
        match self {
            Found::Missing => other(),
            found => found,
        }
    }
}

/// The names of a Rust path. A leading `::` stays, as an empty first name.
fn rust_segments(path: &str) -> Vec<&str> {
    let rooted = path.starts_with("::");
    path.split("::")
        .enumerate()
        .filter(|(i, p)| !p.is_empty() || rooted && *i == 0)
        .map(|(_, p)| p)
        .collect()
}

/// The order of `class`, made by C3 from those of its bases and the bases themselves: the first
/// head that no list still has further down comes next. `None` if there is no such order, or it
/// has more than `most` classes.
fn merge(
    class: Item,
    lists: &[Vec<Ancestor>],
    most: usize,
    trail: &mut Trail,
) -> Option<Vec<Ancestor>> {
    let mut order = vec![Ancestor::Class(class)];
    let mut at = vec![0; lists.len()];
    loop {
        let mut heads = lists
            .iter()
            .zip(&at)
            .filter_map(|(l, &i)| l.get(i))
            .peekable();
        if heads.peek().is_none() {
            return Some(order);
        }
        let next = *heads.find(|head| {
            let later =
                |(l, &i): (&Vec<Ancestor>, &usize)| l.iter().skip(i + 1).any(|a| a == *head);
            !lists.iter().zip(&at).any(later)
        })?;
        for (list, i) in lists.iter().zip(&mut at) {
            *i += usize::from(list.get(*i) == Some(&next));
        }
        order.push(next);
        if order.len() > most {
            trail.cut = true;
            trail.limited = true;
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The outer lookup hears of a limit, and its own answer is then for this time only.
    #[test]
    fn exp_cov_003_a_limit_apart_reaches_the_outer_lookup_and_keeps_its_answer_out_of_the_caches() {
        for limited in [false, true] {
            let mut outer = Trail::new();
            outer.apart().limited = limited;
            assert_eq!((outer.limited, outer.cut), (limited, limited));

            let own = Trail {
                limited,
                ..Trail::new()
            };
            let mut outer = Trail::new();
            assert_eq!(*Kept::new(1, &own).get(&mut outer), 1);
            assert_eq!((outer.limited, outer.cut), (limited, limited));
        }
        // Being cut off by a cycle is the business of the lookup inside alone.
        let mut outer = Trail::new();
        outer.apart().cut = true;
        assert_eq!((outer.limited, outer.cut), (false, false));
    }

    /// No order for lack of a consistent one is an answer. No order because of a limit is not.
    #[test]
    fn exp_cov_003_an_order_of_classes_that_is_too_long_counts_as_cut_off() {
        let class = |n| Ancestor::Class(Item::File(n));
        let ordered = |lists: &[Vec<Ancestor>], most| {
            let mut trail = Trail::new();
            let order = merge(Item::File(0), lists, most, &mut trail);
            assert_eq!(trail.cut, trail.limited);
            (order, trail.limited)
        };
        let lists = [
            vec![class(1), class(3)],
            vec![class(2), class(3)],
            vec![class(1), class(2)],
        ];
        let all = vec![class(0), class(1), class(2), class(3)];
        assert!(ordered(&lists, 4) == (Some(all), false));
        assert!(ordered(&lists, 3) == (None, true));
        let against = [vec![class(1), class(2)], vec![class(2), class(1)]];
        assert!(ordered(&against, 4) == (None, false));
    }
}
