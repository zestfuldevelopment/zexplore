//! When a receiver is certainly none of the snapshot's objects (EXP-COV-002). Only then is a use
//! of a member through it no use of any symbol. A type from outside says what a value offers, not
//! that no class of the snapshot offers it.

use std::collections::{HashMap, HashSet};

use super::lookup::Want;
use super::modules::Module;
use super::{Found, Item, Key, Tables, Trail, World};
use crate::facts::{FileFacts, Language, Position, Qualifier, ScopeId, Site, SymbolKind};

const MAX_DEPTH: u32 = 8;

/// What is below a class whose base is not read: any type of the language, for all we know.
const ANY_KIND: &str = "*";

/// The types that Python gives itself, and what `typing` calls them.
const PYTHON_CONCRETE: &str = "str bytes bytearray int float complex bool list dict set frozenset \
    tuple memoryview range slice List Dict Set FrozenSet Tuple DefaultDict Deque";

/// The builtins of Python whose call gives a value of a type of the language, whatever it is
/// given. Its exceptions do too.
const PYTHON_MAKES: &str = "str bytes bytearray int float complex bool list dict set frozenset \
    tuple memoryview range slice object enumerate zip map filter sorted len repr hex oct bin chr \
    ascii ord hash id input open print isinstance issubclass callable hasattr all any";

const TYPESCRIPT_CONCRETE: &str = "Array ReadonlyArray Map ReadonlyMap Set ReadonlySet WeakMap \
    WeakSet WeakRef Promise Date RegExp String Number Boolean BigInt Symbol ArrayBuffer Error \
    EvalError RangeError ReferenceError SyntaxError TypeError URIError \
    SharedArrayBuffer DataView Float32Array Float64Array Int16Array Int32Array Int8Array \
    Uint16Array Uint32Array Uint8Array Uint8ClampedArray";

/// Holders of the standard library whose values also have the methods of what they hold, so a use
/// on one stays open. This list only ever makes an answer more careful: what is held is not read,
/// and no link is made from it.
const RUST_OPEN_HOLDERS: [&str; 11] = [
    "Box",
    "Rc",
    "Arc",
    "Ref",
    "RefMut",
    "MutexGuard",
    "RwLockReadGuard",
    "RwLockWriteGuard",
    "Cow",
    "Pin",
    "ManuallyDrop",
];

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|n| n == name)
}

/// The builtin that a base of this name is, or derives from.
fn builtin_below(language: Language, base: &str) -> Option<&str> {
    let base = match (language, base) {
        (Language::Python, "List") => "list",
        (Language::Python, "Set") => "set",
        (Language::Python, "FrozenSet") => "frozenset",
        (Language::Python, "Tuple" | "NamedTuple") => "tuple",
        (
            Language::Python,
            "Dict" | "OrderedDict" | "defaultdict" | "DefaultDict" | "Counter" | "TypedDict",
        ) => "dict",
        (Language::Python, "StrEnum") => "str",
        (Language::Python, "IntEnum" | "IntFlag") => "int",
        // What derives from one of these is an `Error`.
        (
            Language::TypeScript,
            "EvalError" | "RangeError" | "ReferenceError" | "SyntaxError" | "TypeError"
            | "URIError",
        ) => "Error",
        _ => base,
    };
    let concrete = match language {
        Language::Python => PYTHON_CONCRETE,
        _ => TYPESCRIPT_CONCRETE,
    };
    listed(concrete, base).then_some(base)
}

/// The other types of the language whose values can be given where `name` is written.
fn fits_too(language: Language, name: &str) -> &'static [&'static str] {
    match (language, name) {
        (Language::TypeScript, "ReadonlyMap") => &["Map"],
        (Language::TypeScript, "ReadonlySet") => &["Set"],
        (Language::TypeScript, "ReadonlyArray") => &["Array"],
        // Type checkers take an `int` for a `float`, and so on.
        (Language::Python, "float") => &["int"],
        (Language::Python, "complex") => &["int", "float"],
        (Language::Python, "bytes") => &["bytearray"],
        _ => &[],
    }
}

/// The types of a written Python union after the first, without `None`: `A` in `B | A`.
pub(super) fn after_the_first(written: &str) -> Vec<&str> {
    let written = written.trim().trim_matches(['"', '\'']);
    let types = outside_brackets(written, '|').into_iter();
    types.filter(|one| *one != "None").skip(1).collect()
}

/// `written` cut at each `separator` that stands in no brackets.
fn outside_brackets(written: &str, separator: char) -> Vec<&str> {
    let (mut depth, mut from, mut parts) = (0i32, 0, Vec::new());
    for (at, c) in written.char_indices() {
        match c {
            '[' | '(' | '<' => depth += 1,
            ']' | ')' | '>' => depth -= 1,
            c if c == separator && depth == 0 => {
                parts.push(written[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(written[from..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

/// With one of these, written by itself, a Python file can give any of its names another meaning.
const PYTHON_BINDERS: [&str; 6] = [
    "__builtins__",
    "builtins",
    "exec",
    "globals",
    "locals",
    "vars",
];

/// These do so only on a module, and these names give one.
const PYTHON_WRITES_MEMBERS: [&str; 2] = ["__dict__", "setattr"];
const PYTHON_GIVES_MODULES: [&str; 4] = ["__import__", "getmodule", "import_module", "modules"];

/// Whether the source of the Python file does not show all that binds its names.
pub(super) fn binds_unseen(facts: &FileFacts) -> bool {
    // `cursor.exec()` is a member of its own.
    let is_binder = |site: &Site| {
        site.qualifier == Qualifier::None && PYTHON_BINDERS.contains(&site.name.text.as_str())
    };
    let is_named = |names: &[&str]| {
        let mut sites = facts.sites.iter().map(|site| &site.name);
        let mut imported = facts.imports.iter().filter_map(|i| i.member.as_ref());
        sites.any(|name| names.contains(&name.text.as_str()))
            || imported.any(|name| names.contains(&name.text.as_str()))
    };
    facts.sites.iter().any(is_binder)
        || facts
            .imports
            .iter()
            .any(|import| import.module == "builtins")
        || is_named(&PYTHON_WRITES_MEMBERS) && is_named(&PYTHON_GIVES_MODULES)
}

impl World<'_> {
    /// Whether the Python `file` may have a `name` of its own at run time though its source
    /// declares none: by what it, or a module that it takes `*` from, does, or because
    /// something assigns a member of this name, as `builtins.str = A` does.
    pub(super) fn may_be_rebound(&self, file: usize, name: &str) -> bool {
        if self.files[file].facts.language != Language::Python {
            return false;
        }
        self.note(Key::Replaced(name.to_owned()));
        if self.assigned_outside.contains(&(Language::Python, name)) {
            return true;
        }
        let mut reached = vec![file];
        let mut next = 0;
        while let Some(&f) = reached.get(next) {
            next += 1;
            if self.binding_unseen.contains(&f) {
                return true;
            }
            for &i in self.globs.get(&(f, 0)).into_iter().flatten() {
                let module = &self.files[f].facts.imports[i].module;
                if let Module::Found {
                    item: Item::File(of),
                    ..
                } = self.python_module(f, module)
                    && !reached.contains(&of)
                {
                    reached.push(of);
                }
            }
        }
        false
    }

    /// What a receiver of the written type is. `Found::External` only where no object of the
    /// snapshot that has `member` can be one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn receiver_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        match self.files[file].facts.language {
            Language::TypeScript => {
                match self.lexical(file, scope, written, at, Want::Type, trail) {
                    Found::External => Found::Missing,
                    Found::Missing => {
                        let is_concrete = listed(TYPESCRIPT_CONCRETE, written)
                            && self.builtin(file, scope, written);
                        self.proven(is_concrete, Language::TypeScript, written, member)
                    }
                    found => found,
                }
            }
            Language::Python => self.python_type(file, scope, written, member, at, trail, 0),
            Language::Rust => self.rust_type(file, scope, written, member, at, trail),
        }
    }

    /// Whether what a call or `new` of `written` gives, which the snapshot does not declare, can
    /// be no object of the snapshot that has `member`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn makes_outside(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> bool {
        match self.files[file].facts.language {
            // `new` makes what it names. A `Proxy` has the members of what it stands before.
            Language::TypeScript => written != "Proxy",
            Language::Python => {
                let exception = written.starts_with(char::is_uppercase)
                    && !matches!(written, "True" | "False" | "None" | "NotImplemented");
                (listed(PYTHON_MAKES, written) || exception)
                    && self.builtin(file, scope, written)
                    && !self.may_be_rebound(file, written)
            }
            Language::Rust => {
                self.rust_type(file, scope, written, member, at, trail) == Found::External
            }
        }
    }

    /// `Found::External` for a type of the language that no class of the snapshot with `member`
    /// is below.
    fn proven(&self, is_concrete: bool, language: Language, name: &str, member: &str) -> Found {
        if !is_concrete {
            return Found::Missing;
        }
        self.note(Key::AnywhereBelow(member.to_owned()));
        let kinds = self
            .below_builtins
            .get(&(language == Language::Python, member));
        let base = builtin_below(language, name);
        let is_below = |kinds: &HashSet<&str>| {
            let mut fits = base.iter().chain(fits_too(language, name));
            kinds.contains(ANY_KIND) || fits.any(|kind| kinds.contains(kind))
        };
        match kinds.is_some_and(is_below) {
            true => Found::Missing,
            false => Found::External,
        }
    }

    /// `Any`, `object` or a type from outside may hold an object of the snapshot, as `Optional`
    /// does, wrap one or be a base of one.
    #[allow(clippy::too_many_arguments)]
    fn python_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
        depth: u32,
    ) -> Found {
        if depth > MAX_DEPTH {
            return Found::Missing;
        }
        let written = written.trim().trim_matches(['"', '\'']);
        let mut either = outside_brackets(written, '|');
        either.retain(|part| *part != "None");
        let written = match either[..] {
            [] => return Found::External,
            [one] => one,
            _ => {
                // None of them may be an object of the snapshot.
                let outside = either.iter().all(|one| {
                    let found = self.python_type(file, scope, one, member, at, trail, depth + 1);
                    found == Found::External
                });
                return match outside {
                    true => Found::External,
                    false => Found::Missing,
                };
            }
        };
        let base = written
            .split_once('[')
            .map_or(written, |(base, _)| base.trim());
        let found = self.named_type(file, scope, base, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let last = base.rsplit('.').next().unwrap_or_default();
        // `typing.List` is imported, and `list` is not.
        let is_concrete = listed(PYTHON_CONCRETE, last)
            && (found == Found::External || self.builtin(file, scope, base))
            && !self.may_be_rebound(file, last);
        self.proven(is_concrete, Language::Python, last, member)
    }

    /// A trait of the snapshot may give any type from outside a method, and a type from outside
    /// that is given one of the snapshot's types may have its methods, as through `Deref`.
    fn rust_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Found {
        let found = self.named_type(file, scope, written, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let (path, arguments) = written.split_once('<').unwrap_or((written, ""));
        let name = path.trim_end_matches(':');
        let last = name.rsplit("::").next().unwrap_or_default().trim();
        if RUST_OPEN_HOLDERS.contains(&last) {
            return Found::Missing;
        }
        let in_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | '\'');
        let mut given = arguments.split(|c| !in_name(c)).filter(|name| {
            let is_word = matches!(*name, "" | "dyn" | "mut" | "const" | "impl" | "for" | "as");
            !is_word && !name.starts_with('\'')
        });
        if given.any(|name| {
            matches!(
                self.named_type(file, scope, name.trim_matches(':'), at, trail),
                Found::Items(_)
            )
        }) {
            return Found::Missing;
        }
        // A path that cannot be followed may lead to a type of the snapshot, whatever it ends in.
        // `Vec::<u8>` is a path too: a macro or glob of the file may bring in a `Vec` of its own.
        let is_prelude = !path.contains("::") && self.builtin(file, scope, last);
        let is_outside = found == Found::External || is_prelude;
        self.note(Key::Declared(member.to_owned()));
        match is_outside && !self.trait_methods.contains(member) {
            true => Found::External,
            false => Found::Missing,
        }
    }
}

impl<'a> Tables<'a> {
    /// `eval`, `exec` and every name that a Python import gives to one of them, directly or to a
    /// name that another import gave.
    pub(super) fn names_of_evaluators(&self) -> HashSet<&'a str> {
        let renames: Vec<(&str, &str)> = self
            .files
            .iter()
            .filter(|file| file.facts.language == Language::Python)
            .flat_map(|file| &file.facts.imports)
            .filter_map(|import| {
                let (member, local) = (import.member.as_ref()?, import.local_name.as_ref()?);
                Some((member.text.as_str(), local.text.as_str()))
            })
            .collect();
        let mut names = HashSet::from(["eval", "exec"]);
        loop {
            let known = names.len();
            for &(member, local) in &renames {
                if names.contains(member) {
                    names.insert(local);
                }
            }
            if names.len() == known {
                return names;
            }
        }
    }

    /// The members of the classes below each type of the language, by name and by whether the
    /// classes are Python ones.
    pub(super) fn classes_below_builtins(&self) -> HashMap<(bool, &'a str), HashSet<&'a str>> {
        let world = World::over(self);
        let mut all: HashMap<(bool, &'a str), HashSet<&'a str>> = HashMap::new();
        for (f, file) in self.files.iter().enumerate() {
            let language = file.facts.language;
            if language == Language::Rust {
                continue;
            }
            for (d, definition) in file.facts.definitions.iter().enumerate() {
                // `interface String { .. }` adds to the type of the language itself.
                if definition.kind == SymbolKind::Interface
                    && language == Language::TypeScript
                    && let Some(kind) = builtin_below(language, &definition.name.text)
                    && let Some(body) = definition.body
                {
                    for name in file.facts.scopes[body].names.keys() {
                        all.entry((false, name.as_str())).or_default().insert(kind);
                    }
                }
                if definition.kind == SymbolKind::Class {
                    let bodies = world.bodies(f, d).map(|body| (body, None)).collect();
                    self.note_below(&world, f, Some(Item::Def(f, d)), bodies, &mut all);
                }
            }
            // `class extends Map { .. }` written as a value is below `Map` too.
            for (body, scope) in file.facts.scopes.iter().enumerate() {
                let is_named = scope
                    .definition
                    .is_some_and(|d| world.is_class(Item::Def(f, d)));
                let extends = scope.base_at.is_some() || !scope.unknown_bases.is_empty();
                if is_named || !extends || language != Language::TypeScript {
                    continue;
                }
                // Its base is an ordinary use, and no site of a base.
                let site = scope.base_at.and_then(|at| {
                    let mut sites = file.facts.sites.iter();
                    sites.position(|site| site.scope == body && site.name.at == at)
                });
                self.note_below(&world, f, None, vec![(body, site)], &mut all);
            }
        }
        all
    }

    /// Adds to `all` the members of a class and of what is above it, under the types of the
    /// language above those. The class is `class`, if it has a name, and its bodies are in `file`,
    /// each with the site of a base that the resolver does not list.
    fn note_below(
        &self,
        world: &World<'_>,
        file: usize,
        class: Option<Item>,
        bodies: Vec<(ScopeId, Option<usize>)>,
        all: &mut HashMap<(bool, &'a str), HashSet<&'a str>>,
    ) {
        let language = self.files[file].facts.language;
        let mut chain: Vec<Item> = class.into_iter().collect();
        let mut kinds = HashSet::new();
        let mut queue: Vec<(usize, ScopeId, Option<usize>)> = bodies
            .into_iter()
            .map(|(body, site)| (file, body, site))
            .collect();
        let mut next = 0;
        while let Some(&(f, body, site)) = queue.get(next) {
            next += 1;
            // TypeScript has one base, and its extractor also records the type arguments of a
            // base that it names as one that it cannot read.
            let scope = &self.files[f].facts.scopes[body];
            let is_read = language == Language::TypeScript && !scope.bases.is_empty();
            if !scope.unknown_bases.is_empty() && !is_read {
                kinds.insert(ANY_KIND);
            }
            let listed = self.bases.get(&(f, body)).into_iter().flatten().copied();
            for site in listed.chain(site) {
                let declared = |b: &Item| {
                    world.is_class(*b) || world.kind_of(*b) == Some(SymbolKind::Interface)
                };
                let trail = &mut Trail::unreported();
                let base = world.base(f, site, trail);
                // A base that a limit leaves unnamed may be of any kind.
                if trail.is_limited() {
                    kinds.insert(ANY_KIND);
                }
                match base.one().filter(declared) {
                    Some(base) if !chain.contains(&base) => {
                        chain.push(base);
                        if let Item::Def(f, d) = base {
                            queue.extend(world.bodies(f, d).map(|body| (f, body, None)));
                        }
                    }
                    Some(_) => {}
                    None => kinds.extend(self.kind_of_base(world, f, site)),
                }
            }
        }
        if kinds.is_empty() {
            return;
        }
        for (f, body, _) in queue {
            for name in self.files[f].facts.scopes[body].names.keys() {
                let key = (language == Language::Python, name.as_str());
                all.entry(key).or_default().extend(kinds.iter().copied());
            }
        }
    }

    /// The type of the language that a base which the snapshot does not declare is, or
    /// [`ANY_KIND`] where the source does not show what it derives from.
    fn kind_of_base(&self, world: &World<'_>, file: usize, site: usize) -> Option<&'a str> {
        let facts = self.files[file].facts;
        let site = &facts.sites[site];
        let written = site.name.text.as_str();
        if let Some(kind) = builtin_below(facts.language, written) {
            return Some(kind);
        }
        // Seen from outside the class. `Exception` or `HTMLElement` is none of the others.
        let outside = facts.scopes[site.scope].parent.unwrap_or(site.scope);
        let is_other = matches!(written, "ABC" | "Generic" | "Protocol" | "Enum")
            || world.builtin(file, outside, written);
        (!is_other).then_some(ANY_KIND)
    }

    /// The names of the methods that traits declare.
    pub(super) fn methods_of_traits(&self) -> HashSet<&'a str> {
        let mut names = HashSet::new();
        for file in &self.files {
            if file.facts.language != Language::Rust {
                continue;
            }
            for definition in &file.facts.definitions {
                let scope = &file.facts.scopes[definition.scope];
                let in_trait = scope
                    .definition
                    .is_some_and(|d| file.facts.definitions[d].kind == SymbolKind::Interface);
                if in_trait {
                    names.insert(definition.name.text.as_str());
                }
            }
        }
        names
    }
}
