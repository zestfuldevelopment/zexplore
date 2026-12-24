//! When a receiver is certainly none of the snapshot's objects (EXP-COV-002). Only then is a use
//! of a member through it no use of any symbol. A type from outside says what a value offers, not
//! that no class of the snapshot offers it.

use std::collections::{HashMap, HashSet};

use super::lookup::Want;
use super::{Found, Item, Key, Trail, World};
use crate::facts::{Language, Position, ScopeId, SymbolKind};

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

/// The Rust types whose values have the methods of what they hold.
pub(crate) const RUST_HOLDS: [&str; 11] = [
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

/// Whether `holder.member()` runs what the holder has.
fn holders_own(holder: &str, member: &str) -> bool {
    let own = match holder {
        "Rc" | "Arc" => "clone as_ref borrow to_owned eq ne cmp partial_cmp hash into try_into",
        "Box" => "as_ref as_mut borrow borrow_mut",
        "Pin" => "clone as_ref as_mut get_mut into_inner set",
        "Cow" => "clone to_owned into_owned to_mut as_ref borrow",
        _ => "",
    };
    listed(own, member)
}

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

impl<'a> World<'a> {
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
                let written = self.unwrapped(file, scope, written);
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
            Language::Rust => self.rust_type(file, scope, written, member, at, trail, 0),
        }
    }

    /// `Partial~A` is `A` where `Partial` is the language's own. A `Partial` that the snapshot
    /// declares or imports is a type by itself.
    pub(super) fn unwrapped<'w>(&self, file: usize, scope: ScopeId, written: &'w str) -> &'w str {
        let own = |name: &str| self.builtin(file, scope, name) && !self.is_global(name);
        let mut written = written;
        while let Some((wrapper, held)) = written.split_once('~') {
            if !own(wrapper) {
                return wrapper;
            }
            written = held;
        }
        // `A[]` is the language's array, whatever the file calls `Array`. Then none is named.
        match written {
            "[]" if own("Array") => "Array",
            "[]" => "?",
            _ => written,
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
                (listed(PYTHON_MAKES, written) || exception) && self.builtin(file, scope, written)
            }
            Language::Rust => {
                self.rust_type(file, scope, written, member, at, trail, 0) == Found::External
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

    /// `Optional[A]` holds an `A`, and `Any`, `object` or a type from outside may hold one,
    /// wrap one or be a base of one.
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
        let (base, inside) = match written.split_once('[') {
            Some((base, rest)) => (base.trim(), rest.strip_suffix(']')),
            None => (written, None),
        };
        let found = self.named_type(file, scope, base, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let last = base.rsplit('.').next().unwrap_or_default();
        // A wrapper of the project's own that cannot be read is not the one of `typing`.
        let head = base.split('.').next().unwrap_or_default();
        let may_wrap = found == Found::External || !self.takes(file, scope, head);
        if let Some(inside) = inside.filter(|_| may_wrap) {
            let listed = outside_brackets(inside, ',');
            // What the wrapper holds has the members.
            let held = match last {
                // Not `type[A]`: a class is no instance, and assigning on it runs no setter.
                "Optional" | "Final" | "ClassVar" | "Annotated" | "Required" | "NotRequired"
                | "ReadOnly" => listed.first().map(|one| (*one).to_owned()),
                "Union" => Some(listed.join("|")),
                _ => None,
            };
            if let Some(held) = held {
                return self.python_type(file, scope, &held, member, at, trail, depth + 1);
            }
        }
        // `typing.List` is imported, and `list` is not.
        let is_concrete = listed(PYTHON_CONCRETE, last)
            && (found == Found::External || self.builtin(file, scope, base));
        self.proven(is_concrete, Language::Python, last, member)
    }

    /// A `Box<A>` has the methods of `A`, and a trait of the snapshot may give any type from
    /// outside a method.
    #[allow(clippy::too_many_arguments)]
    fn rust_type(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
        depth: u32,
    ) -> Found {
        let found = self.named_type(file, scope, written, at, trail);
        if !matches!(found, Found::External | Found::Missing) {
            return found;
        }
        let written = written.trim_start_matches('&').trim_start();
        let written = written.strip_prefix("mut ").unwrap_or(written);
        let (path, inside) = match written.split_once('<') {
            Some((path, rest)) => (path.trim_end_matches(':'), rest.strip_suffix('>')),
            None => (written, None),
        };
        let last = path.rsplit("::").next().unwrap_or_default();
        // A method of the holder itself, or of a trait that it has, comes before that of what it
        // holds.
        if RUST_HOLDS.contains(&last) && !holders_own(last, member) {
            let held = inside.and_then(|inside| outside_brackets(inside, ',').pop());
            return match held {
                Some(held) if depth < MAX_DEPTH => {
                    self.rust_type(file, scope, held, member, at, trail, depth + 1)
                }
                _ => Found::Missing,
            };
        }
        let is_outside = found == Found::External || self.builtin(file, scope, last);
        self.note(Key::Declared(member.to_owned()));
        match is_outside && !self.trait_methods.contains(member) {
            true => Found::External,
            false => Found::Missing,
        }
    }

    /// The members of the classes below each type of the language, by name and by whether the
    /// classes are Python ones.
    pub(super) fn classes_below_builtins(&self) -> HashMap<(bool, &'a str), HashSet<&'a str>> {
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
                if definition.kind != SymbolKind::Class {
                    continue;
                }
                // The class and what is above it, and the types of the language above those.
                let mut chain = vec![Item::Def(f, d)];
                let mut kinds = HashSet::new();
                let mut next = 0;
                while let Some(&Item::Def(f, d)) = chain.get(next) {
                    next += 1;
                    for body in self.bodies(f, d) {
                        // TypeScript has one base, and its extractor also records the type
                        // arguments of a base that it names as one that it cannot read.
                        let scope = &self.files[f].facts.scopes[body];
                        let is_read = language == Language::TypeScript && !scope.bases.is_empty();
                        if !scope.unknown_bases.is_empty() && !is_read {
                            kinds.insert(ANY_KIND);
                        }
                        for &site in self.bases.get(&(f, body)).into_iter().flatten() {
                            let declared = |b: &Item| {
                                self.is_class(*b) || self.kind_of(*b) == Some(SymbolKind::Interface)
                            };
                            let base = self.base(f, site, &mut Trail::new());
                            match base.one().filter(declared) {
                                Some(base) if !chain.contains(&base) => chain.push(base),
                                Some(_) => {}
                                None => kinds.extend(self.kind_of_base(f, site)),
                            }
                        }
                    }
                }
                if kinds.is_empty() {
                    continue;
                }
                for &item in &chain {
                    let Item::Def(f, d) = item else { continue };
                    for body in self.bodies(f, d) {
                        let names = self.files[f].facts.scopes[body].names.keys();
                        for name in names {
                            let key = (language == Language::Python, name.as_str());
                            all.entry(key).or_default().extend(kinds.iter().copied());
                        }
                    }
                }
            }
        }
        all
    }

    /// The type of the language that a base which the snapshot does not declare is, or
    /// [`ANY_KIND`] where the source does not show what it derives from.
    fn kind_of_base(&self, file: usize, site: usize) -> Option<&'a str> {
        let facts = self.files[file].facts;
        let site = &facts.sites[site];
        let written = site.name.text.as_str();
        if let Some(kind) = builtin_below(facts.language, written) {
            return Some(kind);
        }
        // Seen from outside the class. `Exception` or `HTMLElement` is none of the others.
        let outside = facts.scopes[site.scope].parent.unwrap_or(site.scope);
        let is_other = matches!(written, "ABC" | "Generic" | "Protocol" | "Enum")
            || self.builtin(file, outside, written);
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
