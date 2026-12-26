//! What a name means where it is written: lexical scope, imports, re-exports and members.

use std::collections::{BTreeSet, HashMap};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

use super::builtins;
use super::modules::Module;
use super::rebound::When;
use super::{Item, Key, Tables, World};
use crate::facts::{
    Binding, ConstantKey, DefinitionId, Export, Holds, ImportId, Language, Position, Qualifier,
    ScopeId, ScopeKind, Site, SiteKind, SymbolKind,
};
use crate::lang::Grammar;

#[cfg(test)]
thread_local! {
    pub(super) static CLASS_KEY_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn class_key_step() {
    CLASS_KEY_STEPS.update(|steps| steps + 1);
}

/// How many imports, re-exports and supertypes a lookup follows one inside another.
pub(super) const MAX_CHAIN: usize = 64;
/// How many steps one lookup may take in all. Globs that import each other can make many.
pub(super) const BUDGET: u32 = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// One symbol, or several that the source does not choose between. Sorted, never empty.
    Items(Vec<Item>),
    /// A parameter or local, with its written type.
    Local {
        written_type: Option<String>,
        /// See [`Binding::Local`].
        full_type: Option<String>,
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
    /// Everything with the name, as an import or export passes on.
    Any,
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

/// A class with a base that the source does not show, itself or by way of another class.
#[derive(Clone)]
pub(super) struct Adrift {
    class: Item,
    /// The classes that its objects look through before that base, and those after it.
    before: Arc<[Item]>,
    after: Arc<[Item]>,
}

/// A TypeScript class that is written as a value and extends something. It has no symbol of its
/// own, so it is not among the types below what it extends.
pub(super) struct Unnamed {
    file: usize,
    body: ScopeId,
    /// The known classes above it.
    above: Vec<Item>,
    /// Whether a base that the source does not show comes after them.
    is_open: bool,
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
    /// The tentative target of an import and what may stand there instead.
    pub alternatives: BTreeSet<(Item, Item)>,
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

pub(super) type ClassKeys<'a> =
    HashMap<(usize, Position), (Kept<Option<&'a ConstantKey>>, Vec<Key>)>;
type ClassKeyValues<'a> = HashMap<(usize, Position, Option<&'a str>), &'a ConstantKey>;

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
            alternatives: BTreeSet::new(),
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

impl<'a> Tables<'a> {
    /// Find each written key's site and resolve it once, recording what made the answer.
    pub(super) fn computed_class_keys(&self) -> ClassKeys<'a> {
        let mut values = ClassKeyValues::new();
        for (file, entry) in self.files.iter().enumerate() {
            for &at in entry.facts.computed.implicit_enum_numbers(&entry.path) {
                #[cfg(test)]
                class_key_step();
                values.insert((file, at, None), &ConstantKey::Number);
            }
            for value in &entry.facts.computed.key_values {
                #[cfg(test)]
                class_key_step();
                values
                    .entry((file, value.at, value.member.as_deref()))
                    .or_insert(&value.key);
            }
        }

        let mut keys = ClassKeys::new();
        for (file, entry) in self.files.iter().enumerate() {
            let members = entry
                .facts
                .scopes
                .iter()
                .flat_map(|scope| &scope.computed_class_members);
            let mut sites: HashMap<_, _> = members
                .filter_map(|member| member.key.map(|at| (at, None)))
                .collect();
            if sites.is_empty() {
                continue;
            }
            for site in &entry.facts.sites {
                #[cfg(test)]
                class_key_step();
                if let Some(first) = sites.get_mut(&site.name.at) {
                    first.get_or_insert(site);
                }
            }
            for site in sites.into_values().flatten() {
                // Give each key its own lookup limits and caches so that its answer does not
                // depend on which other keys or calls have been looked up.
                let world = World::over(self);
                let trail = &mut Trail::unreported();
                let key = world.constant_class_key(file, site, &values, trail);
                let noted = world.noted_since(0, |_| true);
                keys.insert((file, site.name.at), (Kept::new(key, trail), noted));
            }
        }
        keys
    }

    /// The classes of [`Adrift`], by the names that their members have.
    pub(super) fn classes_adrift(&self) -> HashMap<&'a str, Vec<Adrift>> {
        let world = World::over(self);
        let mut all: HashMap<&'a str, Vec<Adrift>> = HashMap::new();
        for (f, file) in self.files.iter().enumerate() {
            for (d, definition) in file.facts.definitions.iter().enumerate() {
                if definition.kind != SymbolKind::Class {
                    continue;
                }
                let class = Item::Def(f, d);
                let found = match file.facts.language {
                    Language::Python => world.python_adrift(class),
                    _ => world.typescript_adrift(class),
                };
                let Some((before, after)) = found else {
                    continue;
                };
                let mut names = BTreeSet::new();
                for item in before.iter().chain(&after) {
                    let Item::Def(f, d) = *item else { continue };
                    for body in world.bodies(f, d) {
                        let names_here = self.files[f].facts.scopes[body].names.keys();
                        names.extend(names_here.map(String::as_str));
                    }
                }
                let (before, after) = (before.into(), after.into());
                let adrift = Adrift {
                    class,
                    before,
                    after,
                };
                for name in names {
                    all.entry(name).or_default().push(adrift.clone());
                }
            }
        }
        all
    }

    /// The classes of [`Unnamed`], by the names of their members.
    pub(super) fn unnamed_classes(&self) -> HashMap<&'a str, Vec<Arc<Unnamed>>> {
        let world = World::over(self);
        let mut all: HashMap<&'a str, Vec<Arc<Unnamed>>> = HashMap::new();
        for (f, file) in self.files.iter().enumerate() {
            for (body, scope) in file.facts.scopes.iter().enumerate() {
                let is_named = scope
                    .definition
                    .is_some_and(|d| world.is_class(Item::Def(f, d)));
                let extends = scope.base_at.is_some() || !scope.unknown_bases.is_empty();
                if is_named || !extends || file.facts.language != Language::TypeScript {
                    continue;
                }
                let site = scope.base_at.and_then(|at| {
                    let mut sites = file.facts.sites.iter();
                    sites.position(|site| site.scope == body && site.name.at == at)
                });
                // As in `python_adrift`.
                let trail = &mut Trail::unreported();
                let base = site.map_or(Found::Missing, |s| world.base(f, s, trail));
                let (above, is_open) = match world.is_unread(f, site, &base) {
                    true => (Vec::new(), true),
                    false => {
                        let base = base.one().filter(|b| world.is_class(*b));
                        let above = base.map_or_else(BTreeSet::new, |b| world.above(b, trail));
                        let is_open = base.is_some_and(|b| world.typescript_adrift(b).is_some());
                        (above.into_iter().collect(), is_open)
                    }
                };
                let class = Arc::new(Unnamed {
                    file: f,
                    body,
                    above,
                    is_open,
                });
                // No member is called by the empty name: it stands for one that is not read.
                let unread = (!scope.computed_class_members.is_empty()).then_some("");
                for name in scope.names.keys().map(String::as_str).chain(unread) {
                    all.entry(name).or_default().push(class.clone());
                }
            }
        }
        all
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
            Want::Any | Want::Value if rust => !matches!(kind, Some(Macro | Module) | None),
            Want::Any => true,
            Want::Value => self.is_value(item),
            Want::Offered => !(rust && kind == Some(Macro)),
            Want::Call => match kind {
                // A TypeScript interface or type alias is no value, though a function of the
                // same name is.
                Some(Macro | Field | Interface) => false,
                Some(TypeAlias) => language != Language::TypeScript,
                Some(Module) => !rust && self.is_value(item),
                Some(Enum) => !rust,
                _ => true,
            },
            Want::Container => !matches!(kind, Some(Function | Method | Macro)),
            Want::Type => !matches!(
                kind,
                Some(Function | Method | Constant | Variable | Field | Module)
            ),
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
                        Qualifier::Type
                            | Qualifier::Namespace
                            | Qualifier::TypeMember(_)
                            | Qualifier::ImportedType(_)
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

    /// Whether these are the different meanings of one TypeScript name: a type, a value and a
    /// namespace, all declared in one place.
    pub(super) fn are_meanings(&self, items: &[Item]) -> bool {
        let mut place = None;
        let mut seen = [0; 3];
        for item in items {
            let Item::Def(f, d) = *item else { return false };
            let facts = self.files[f].facts;
            let definition = &facts.definitions[d];
            let here = (f, definition.scope);
            if facts.language != Language::TypeScript || *place.get_or_insert(here) != here {
                return false;
            }
            // A class or an enum is a type and a value.
            let means = match definition.kind {
                SymbolKind::Interface | SymbolKind::TypeAlias => [1, 0, 0],
                SymbolKind::Class | SymbolKind::Enum => [1, 1, 0],
                SymbolKind::Module => [0, u8::from(self.is_value(*item)), 1],
                _ => [0, 1, 0],
            };
            for (all, one) in seen.iter_mut().zip(means) {
                *all += one;
            }
        }
        seen.iter().all(|n| *n <= 1)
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
    pub(super) fn bodies(&self, file: usize, d: DefinitionId) -> impl Iterator<Item = ScopeId> {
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
        if Grammar::is_typescript_declaration_file(path) {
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
        let site = self.extends(f, facts.definitions[d].body?)?;
        Some(self.base(f, site, trail))
    }

    /// The site of the name that a TypeScript class `extends`.
    fn extends(&self, file: usize, body: ScopeId) -> Option<usize> {
        let facts = self.files[file].facts;
        let mut sites = self.bases.get(&(file, body)).into_iter().flatten();
        let extends = sites.find(|site| {
            let named = &facts.sites[**site].qualifier;
            !matches!(named, Qualifier::Type | Qualifier::TypeMember(_))
        });
        extends.copied()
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
        let fits = |found| self.filter(found, want, Language::TypeScript);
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
    pub(super) fn members_only(&self, file: usize, s: ScopeId, from: ScopeId, name: &str) -> bool {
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
                full_type,
                from,
                or_constant,
                holds,
                ..
            } if from.is_none_or(|from| at.is_none_or(|at| from <= at))
                && (!types || *holds == Holds::Type) =>
            {
                Some((written_type, full_type, or_constant))
            }
            _ => None,
        });
        let mut local = locals.next();
        // A Rust `let` hides the one before it. Elsewhere any other binding of the name may
        // have been the last to run, so none of their types holds.
        if facts.language != Language::Rust
            && bindings.len() > 1
            && let Some((written_type, _, _)) = &mut local
        {
            *written_type = &None;
        }
        if let Some((written_type, full_type, or_constant)) = local
            && (or_constant.is_none() || self.constant(file, scope, name, trail).is_none())
        {
            return Some(Found::Local {
                written_type: written_type.clone(),
                full_type: full_type.clone(),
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
        self.renamed(file, scope, dotted, depth, &mut HashMap::new())
    }

    /// [`Self::imported_name`]. `failed` holds the files that were asked for a name and had
    /// nothing, and the fewest renames that led there. Modules that import each other by `*` can
    /// be reached in more ways than can be tried, and with no more renames left than before, a
    /// file has nothing again. A file goes in once it has been asked, not before, so that what is
    /// found, and by which way first, is as without the record.
    fn renamed(
        &self,
        file: usize,
        scope: ScopeId,
        dotted: &str,
        depth: u32,
        failed: &mut HashMap<(usize, String), u32>,
    ) -> Option<String> {
        // Another file is asked only in its module scope, at a depth above 0.
        if depth == 0 {
            return self.renamed_here(file, scope, dotted, depth, failed);
        }
        let key = (file, dotted.to_string());
        if failed.get(&key).is_some_and(|&at| at <= depth) {
            return None;
        }
        let found = self.renamed_here(file, scope, dotted, depth, failed);
        if found.is_none() {
            let at = failed.entry(key).or_insert(depth);
            *at = depth.min(*at);
        }
        found
    }

    fn renamed_here(
        &self,
        file: usize,
        scope: ScopeId,
        dotted: &str,
        depth: u32,
        failed: &mut HashMap<(usize, String), u32>,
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
                self.renamed(of, 0, dotted, depth + 1, failed)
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
            let mut module = module.to_string();
            let inside = joined([member, rest, None]);
            let mut inside = inside.as_str();
            // `run` after `from . import mid` or `import pkg.mid` is looked up in that file.
            while let Some((next, after)) = inside.split_once('.') {
                let dot = if module.ends_with('.') { "" } else { "." };
                let deeper = format!("{module}{dot}{next}");
                if !matches!(self.python_module(file, &deeper), Module::Found { .. }) {
                    break;
                }
                (module, inside) = (deeper, after);
            }
            match self.python_module(file, &module) {
                Module::Found {
                    item: Item::File(of),
                    ..
                } => self.renamed(of, 0, inside, depth + 1, failed),
                Module::Found { .. } => None,
                _ => {
                    let inside = Some(inside).filter(|i| !i.is_empty());
                    Some(joined([Some(module.as_str()), inside, None]))
                }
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
            Language::TypeScript => self.typescript_module(file, &import.module, trail),
        };
        match (module, member) {
            (Module::External, _) => Found::External,
            (Module::Missing, _) => Found::Missing,
            (Module::Found { item, guessed }, member) => {
                trail.guessed |= guessed;
                match member {
                    None => Found::Items(vec![item]),
                    Some(member) => self.member(item, member, Want::Any, trail),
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
        let found = self.lookup_member(module, name, trail);
        // An alternative is about this route to the module, not about the module
        // itself. Keep that distinction when reusing the same cached member.
        if let Found::Items(items) = &found
            && !trail.alternatives.is_empty()
        {
            let others: Vec<_> = trail
                .alternatives
                .iter()
                .filter_map(|&(first, other)| (first == module && other != module).then_some(other))
                .collect();
            for other in others {
                if let Found::Items(more) = self.lookup_member(other, name, trail) {
                    for &item in items {
                        trail.alternatives.extend(more.iter().map(|&m| (item, m)));
                    }
                }
            }
        }
        found
    }

    fn lookup_member(&self, module: Item, name: &str, trail: &mut Trail) -> Found {
        let key = (module, name.to_string());
        if let Some(entry) = self.memo.borrow().get(&key) {
            self.keys.borrow_mut().extend(entry.keys.iter().cloned());
            trail.guessed |= entry.guessed;
            trail.alternatives.extend(&entry.alternatives);
            return entry.found.clone();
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
        let choices = std::mem::take(&mut trail.alternatives);
        let limited = std::mem::take(&mut trail.limited);
        trail.cut = false;
        let found = self.offered(module, name, trail);
        trail.leave();
        let keys = self.noted_since(noted, |_| true);
        if trail.cut {
            let cut_at = trail.limited.then_some(steps);
            trail.seen.insert(key, (found.clone(), cut_at));
        } else {
            let entry = super::CachedMember {
                found: found.clone(),
                keys,
                guessed: trail.guessed,
                alternatives: trail.alternatives.clone(),
            };
            self.memo.borrow_mut().insert(key, entry);
        }
        trail.limited |= limited;
        trail.guessed |= guessed;
        trail.alternatives.extend(choices);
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
    pub(super) fn declared_members(
        &self,
        ty: Item,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Vec<Item> {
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
        self.language_of(item) == Some(Language::Python)
    }

    fn language_of(&self, item: Item) -> Option<Language> {
        match item {
            Item::Def(f, _) => Some(self.files[f].facts.language),
            _ => None,
        }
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

    /// The site of each base that is written in the head of a class, or `None` for one that no
    /// name stands for.
    fn written_bases(&self, file: usize, body: ScopeId) -> Vec<Option<usize>> {
        let unknown = &self.files[file].facts.scopes[body].unknown_bases;
        let named = self.bases.get(&(file, body)).map_or(&[][..], Vec::as_slice);
        let mut named = named.iter();
        (0..named.len() + unknown.len())
            .map(|place| match unknown.contains(&place) {
                true => None,
                false => named.next().copied(),
            })
            .collect()
    }

    /// What each supertype of a type means, in the order written.
    pub(super) fn supertypes(&self, ty: Item, trail: &mut Trail) -> Vec<Found> {
        let Item::Def(f, d) = ty else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for body in self.bodies(f, d) {
            // What a function makes is not known.
            let made = |item| self.kind_of(item) == Some(SymbolKind::Function);
            for site in self.written_bases(f, body) {
                let base = site.map_or(Found::Missing, |s| self.inheritance_base(f, s, trail));
                found.push(match base.one().is_some_and(made) {
                    true => Found::Missing,
                    false => base,
                });
            }
        }
        for block in self.impls.get(&ty).into_iter().flatten() {
            if let Some(of) = block.of {
                found.push(Found::Items(vec![of]));
            }
        }
        found
    }

    /// Whether the base of a class is one that the source does not show, and that can be below a
    /// class of the snapshot. What the language or another project declares is not.
    fn is_unread(&self, file: usize, site: Option<usize>, base: &Found) -> bool {
        let is_builtin = |s: usize| {
            let site = &self.files[file].facts.sites[s];
            let outside = self.files[file].facts.scopes[site.scope].parent;
            site.qualifier == Qualifier::None
                && self.builtin(file, outside.unwrap_or(site.scope), &site.name.text)
        };
        *base != Found::External
            && !base.one().is_some_and(|b| self.is_class(b))
            && !(*base == Found::Missing && site.is_some_and(is_builtin))
    }

    fn python_adrift(&self, class: Item) -> Option<(Vec<Item>, Vec<Item>)> {
        let trail = &mut Trail::unreported();
        let order = self.order(class, trail);
        if trail.is_limited() {
            // Whether it has such a base is not known, so it counts as having one after all others.
            let above = self.above(class, &mut Trail::unreported());
            return Some((above.into_iter().collect(), Vec::new()));
        }
        let order = order?;
        let gap = order.iter().position(|ancestor| match *ancestor {
            Ancestor::Unknown(Item::Def(f, d), place, false) => self
                .bodies(f, d)
                .flat_map(|body| self.written_bases(f, body))
                .nth(place)
                .is_some_and(|site| {
                    // A base that a limit leaves unnamed counts as one that cannot be read.
                    let trail = &mut Trail::unreported();
                    let base = site.map_or(Found::Missing, |s| self.inheritance_base(f, s, trail));
                    self.is_unread(f, site, &base)
                }),
            _ => false,
        })?;
        let classes = |part: &[Ancestor]| {
            let classes = part.iter().filter_map(|ancestor| match *ancestor {
                Ancestor::Class(item) => Some(item),
                Ancestor::Unknown(..) => None,
            });
            classes.collect()
        };
        Some((classes(&order[..gap]), classes(&order[gap + 1..])))
    }

    /// Whether a member whose name is not written out may take the place of `item` in what
    /// a named TypeScript class or a `super` lookup finds. Follow `extends` from the
    /// lookup's starting class up to and including the class that declares `item`.
    pub(super) fn unread_on_class_chain(
        &self,
        mut class: Item,
        item: Item,
        statics: bool,
        trail: &mut Trail,
    ) -> bool {
        let Item::Def(file, member) = item else {
            return false;
        };
        if !self.any_unread {
            return false;
        }
        let owner = self.files[file].facts.definitions[member].scope;
        // Keep the visited classes on this lookup's trail to stop on cycles and limits.
        let trail = &mut trail.apart();
        while let Item::Def(f, d) = class {
            if !self.has_statics(class) {
                break;
            }
            let definition = &self.files[f].facts.definitions[d];
            self.note(Key::Members(definition.name.text.clone()));
            if self.has_unread_members(class, statics) {
                return true;
            }
            if (f == file && self.bodies(f, d).any(|body| body == owner))
                || !trail.enter(Step::Supertypes(class))
            {
                break;
            }
            let Some(base) = self.extended(class, trail).and_then(|base| base.one()) else {
                break;
            };
            class = base;
        }
        false
    }

    fn scope_has_unread_members(&self, file: usize, body: ScopeId, statics: bool) -> bool {
        self.files[file].facts.scopes[body]
            .computed_class_members
            .iter()
            .any(|member| member.is_static == statics)
    }

    fn has_unread_members(&self, class: Item, statics: bool) -> bool {
        match class {
            Item::Def(f, d) => self
                .bodies(f, d)
                .any(|body| self.scope_has_unread_members(f, body, statics)),
            _ => false,
        }
    }

    /// What a computed class key can be proved to name through a literal constant.
    fn constant_class_key<'facts>(
        &self,
        file: usize,
        site: &Site,
        values: &ClassKeyValues<'facts>,
        trail: &mut Trail,
    ) -> Option<&'facts ConstantKey> {
        #[cfg(test)]
        class_key_step();
        let lookup = |name, trail: &mut Trail| {
            self.lexical(file, site.scope, name, site.name.at, Want::Value, trail)
                .one()
        };
        let (item, property) = match &site.qualifier {
            Qualifier::None => (lookup(&site.name.text, trail)?, None),
            Qualifier::Name(prefix) => {
                let mut names = prefix.split('.');
                let mut item = lookup(names.next()?, trail)?;
                for name in names {
                    item = self.class_key_member(item, name, trail)?;
                }
                let name = site.name.text.as_str();
                if self.kind_of(item) == Some(SymbolKind::Constant) {
                    (item, Some(name))
                } else {
                    (self.class_key_member(item, name, trail)?, None)
                }
            }
            _ => return None,
        };
        let Item::Def(target_file, def) = item else {
            return None;
        };
        if trail.is_limited() || trail.guessed {
            return None;
        }
        let facts = self.files[target_file].facts;
        let declaration = &facts.definitions[def];
        let assigned = property.or_else(|| {
            (declaration.kind == SymbolKind::EnumMember).then_some(declaration.name.text.as_str())
        });
        if let Some(name) = assigned {
            self.note(Key::Replaced(name.to_owned()));
            let assigned = (Language::TypeScript, name);
            if self.assigned_outside.contains(&assigned)
                || self.replaced_properties.contains(&assigned)
                || self.patched.contains(&assigned)
                || self.is_of_something_rewritten(file, site)
            {
                return None;
            }
        }
        values
            .get(&(target_file, declaration.name.at, property))
            .copied()
    }

    /// Only namespaces and enums give a constant without making a runtime receiver lookup.
    fn class_key_member(&self, item: Item, name: &str, trail: &mut Trail) -> Option<Item> {
        if !matches!(item, Item::File(_))
            && !matches!(
                self.kind_of(item),
                Some(SymbolKind::Enum | SymbolKind::Module)
            )
        {
            return None;
        }
        self.member(item, name, Want::Value, trail).one()
    }

    fn scope_may_shadow(
        &self,
        file: usize,
        body: ScopeId,
        name: &str,
        statics: bool,
        fields_only: bool,
        trail: &mut Trail,
    ) -> bool {
        self.files[file].facts.scopes[body]
            .computed_class_members
            .iter()
            .any(|member| {
                #[cfg(test)]
                class_key_step();
                if member.is_static != statics || fields_only && !member.is_field {
                    return false;
                }
                let key = member
                    .key
                    .and_then(|at| self.class_keys.get(&(file, at)))
                    .and_then(|(key, noted)| {
                        // Even a proved different name can change after an edit.
                        self.keys.borrow_mut().extend(noted.iter().cloned());
                        *key.get(trail)
                    });
                match key {
                    Some(ConstantKey::Written(key)) => key == name,
                    Some(ConstantKey::Number) => {
                        name.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '.'))
                            || matches!(name, "NaN" | "Infinity")
                    }
                    None => true,
                }
            })
    }

    /// Whether a member whose name is not written out may take the place of `item` in what
    /// counts as a `class`: in an object, or with `statics` on the class itself. It can be in
    /// the written member's class or one below it. An instance field can come from above it too.
    pub(super) fn may_be_unread(
        &self,
        class: Item,
        item: Item,
        name: &str,
        statics: bool,
        trail: &mut Trail,
    ) -> bool {
        if !self.any_unread || self.language_of(class) != Some(Language::TypeScript) {
            return false;
        }
        let owner = match item {
            Item::Def(f, d) => {
                let facts = self.files[f].facts;
                let around = facts.definitions[d].scope;
                facts.scopes[around].definition.map(|o| Item::Def(f, o))
            }
            _ => None,
        };
        let above_owner = owner.map_or_else(BTreeSet::new, |o| self.above(o, trail));
        let above_class = self.above(class, trail);
        let mut shadows = |ty, fields_only| match ty {
            Item::Def(f, d) => self
                .bodies(f, d)
                .any(|body| self.scope_may_shadow(f, body, name, statics, fields_only, trail)),
            _ => false,
        };
        if above_class.into_iter().any(|ty| {
            let higher = Some(ty) != owner && above_owner.contains(&ty);
            (!statics || !higher) && shadows(ty, higher)
        }) {
            return true;
        }
        let (mut seen, mut queue) = (BTreeSet::from([class]), vec![class]);
        while let Some(ty) = queue.pop() {
            for &below in self.subtypes.get(&ty).into_iter().flatten() {
                if seen.insert(below) {
                    if shadows(below, false) {
                        return true;
                    }
                    queue.push(below);
                }
            }
        }
        let mut values = self.unnamed.get("").into_iter().flatten();
        values.any(|one| {
            one.above.contains(&class)
                && self.scope_may_shadow(one.file, one.body, name, statics, false, trail)
        })
    }

    /// What the classes written as a value that may be below `class` have as `name`.
    pub(super) fn unnamed_below(&self, class: Item, name: &str, of_statics: bool) -> Vec<Item> {
        // Only TypeScript writes a class as a value, and only a TypeScript class is below none.
        if self.language_of(class) != Some(Language::TypeScript) {
            return Vec::new();
        }
        self.note(Key::AnywhereBelow(name.to_owned()));
        let mut found = Vec::new();
        for one in self.unnamed.get(name).into_iter().flatten() {
            if !one.is_open && !one.above.contains(&class) {
                continue;
            }
            let facts = self.files[one.file].facts;
            let bound = facts.scopes[one.body].names.get(name).into_iter().flatten();
            found.extend(bound.filter_map(|binding| match binding {
                Binding::Definition(d) if facts.definitions[*d].is_static == of_statics => {
                    Some(Item::Def(one.file, *d))
                }
                _ => None,
            }));
        }
        found
    }

    /// Of a TypeScript class, whose bases form a chain.
    fn typescript_adrift(&self, class: Item) -> Option<(Vec<Item>, Vec<Item>)> {
        let mut before = vec![class];
        loop {
            let Item::Def(f, d) = *before.last()? else {
                return None;
            };
            let body = self.files[f].facts.definitions[d].body?;
            if !self.files[f].facts.scopes[body].unknown_bases.is_empty() {
                return Some((before, Vec::new()));
            }
            let site = self.extends(f, body)?;
            // As in `python_adrift`.
            let base = self.base(f, site, &mut Trail::unreported());
            if self.is_unread(f, Some(site), &base) {
                return Some((before, Vec::new()));
            }
            let base = base.one().filter(|b| !before.contains(b))?;
            before.push(base);
        }
    }

    /// What takes the place of a member `name` of `class` in the objects of classes that may be
    /// below it by way of a base that the source does not show. With `after`, as `super()` in
    /// `class` looks it up. `members` says what a class itself has.
    pub(super) fn may_be_below(
        &self,
        class: Item,
        name: &str,
        after: bool,
        trail: &mut Trail,
        members: impl Fn(Item, &mut Trail) -> Vec<Item>,
    ) -> Vec<Item> {
        self.note(Key::AnywhereBelow(name.to_owned()));
        let Some(adrift) = self.adrift.get(name) else {
            return Vec::new();
        };
        let above = self.above(class, trail);
        let mut found = Vec::new();
        for one in adrift {
            // A known class above or below is none of these, and languages do not mix.
            if self.language_of(one.class) != self.language_of(class)
                || above.contains(&one.class)
                || one.before.contains(&class)
                || one.after.contains(&class)
            {
                continue;
            }
            // Python puts a class between two others only if it is below the second one.
            let mut between = |c: Item| {
                let theirs = self.above(c, trail);
                above.iter().any(|a| *a != class && theirs.contains(a))
            };
            let places: Vec<Item> = match after {
                false => one.before.to_vec(),
                true => one.after.iter().copied().filter(|c| between(*c)).collect(),
            };
            let mut has = |c| Some(members(c, trail)).filter(|m| !m.is_empty());
            let taken = places.into_iter().find_map(&mut has);
            if let Some(taken) = taken {
                let Item::Def(f, d) = one.class else { continue };
                let written = &self.files[f].facts.definitions[d].name.text;
                self.note(Key::Members(written.clone()));
                found.extend(taken);
            }
        }
        found
    }

    /// The same for the members of objects, without `item`, which `class` has already: a class
    /// that only hands on the same member puts nothing in its place.
    pub(super) fn adrift_below(
        &self,
        class: Item,
        item: Item,
        name: &str,
        after: bool,
        want: Want,
        trail: &mut Trail,
    ) -> Vec<Item> {
        let own = |c, trail: &mut Trail| match self.is_python(c) {
            true => self.declared_members(c, name, want, trail),
            false => self.own_members(c, name).0,
        };
        let mut found = self.may_be_below(class, name, after, trail, own);
        found.extend(self.unnamed_below(class, name, false));
        found.retain(|other| *other != item);
        found
    }

    /// The base used for inheritance. In Python, subscribing a class or another object can
    /// produce a base from this project even if the name before the brackets is external.
    fn inheritance_base(&self, file: usize, index: usize, trail: &mut Trail) -> Found {
        let found = self.base(file, index, trail);
        let facts = self.files[file].facts;
        let site = &facts.sites[index];
        if found != Found::External || !facts.subscripted_bases.contains(&site.name.at) {
            return found;
        }
        let name = match &site.qualifier {
            Qualifier::Name(chain) => format!("{chain}.{}", site.name.text),
            _ => site.name.text.clone(),
        };
        let outside = facts.scopes[site.scope].parent.unwrap_or(site.scope);
        match self.imported_name(file, outside, &name, 0).as_deref() {
            Some(
                "typing.Generic"
                | "typing.Protocol"
                | "typing_extensions.Generic"
                | "typing_extensions.Protocol",
            ) => found,
            _ => Found::Missing,
        }
    }

    /// What the supertype at site `site` of `file` names.
    pub(super) fn base(&self, file: usize, site: usize, trail: &mut Trail) -> Found {
        let facts = self.files[file].facts;
        let site = &facts.sites[site];
        // A class that is written as a value has an ordinary use there.
        debug_assert!(matches!(site.kind, SiteKind::Base | SiteKind::Reference));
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
            crate::facts::Qualifier::None => site.name.text.clone(),
            crate::facts::Qualifier::Name(chain) => format!("{chain}.{}", site.name.text),
            crate::facts::Qualifier::Imported(module) => {
                return match self.typescript_module(file, module, trail) {
                    Module::External => Found::External,
                    Module::Missing => Found::Missing,
                    Module::Found { item, guessed } => {
                        trail.guessed |= guessed;
                        self.member(item, &site.name.text, Want::Value, trail)
                    }
                };
            }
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
            // `get().Base` or `this.Base`: a class of the same name is not meant. The others are no
            // base. Each kind is listed, so that a new one is decided here too.
            crate::facts::Qualifier::SelfReceiver
            | crate::facts::Qualifier::New(_)
            | crate::facts::Qualifier::Expression
            | crate::facts::Qualifier::Segment(_)
            | crate::facts::Qualifier::Field(_)
            | crate::facts::Qualifier::Typed(_)
            | crate::facts::Qualifier::ImportedType(_)
            | crate::facts::Qualifier::Namespace
            | crate::facts::Qualifier::Write
            | crate::facts::Qualifier::Global { .. } => return Found::Missing,
        };
        // A class extends a value.
        if facts.language == Language::TypeScript {
            let mut parts = written.split('.');
            let head = parts.next().unwrap_or_default();
            let mut found = self.lexical(file, outside, head, site.name.at, Want::Value, trail);
            for part in parts {
                let Some(item) = found.one() else { break };
                found = self.member(item, part, Want::Value, trail);
            }
            return found;
        }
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
