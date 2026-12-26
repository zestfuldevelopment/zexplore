//! Facts from one file. They do not name the file, so the same bytes give the same facts anywhere.
//!
//! An index keeps these for every file. After an edit it reads one file again and resolves with
//! the stored facts of the others, so everything the resolver needs has to be here.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Rust,
    #[serde(rename = "typescript")]
    TypeScript,
    Python,
}

/// Both start at 1. A line ends at a `0x0A` byte, and a column counts UTF-8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

/// An inclusive range of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Lines {
    pub first: u32,
    pub last: u32,
}

/// A name as written, and where it starts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Token {
    pub text: String,
    #[serde(flatten)]
    pub at: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Module,
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    TypeAlias,
    Constant,
    Variable,
    Field,
    EnumMember,
    Macro,
}

/// Index into [`FileFacts::scopes`].
pub type ScopeId = usize;
/// Index into [`FileFacts::definitions`].
pub type DefinitionId = usize;
/// Index into [`FileFacts::imports`].
pub type ImportId = usize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Definition {
    pub kind: SymbolKind,
    /// A method that runs when the name is read or assigned: a getter, a setter or both.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub property: bool,
    /// A `static` member of a TypeScript class, which is on the class and not on its objects.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_static: bool,
    pub name: Token,
    /// The name with its containers, as in the label IDs: `<FileSource as Source>.read`.
    pub qualified_name: String,
    pub extent: Lines,
    /// The scope that declares the name.
    pub scope: ScopeId,
    /// The scope that holds its members, if it has any.
    pub body: Option<ScopeId>,
    /// The scopes that hold more of its members, where TypeScript declarations merge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged: Vec<ScopeId>,
    /// The other places that declare it, in source order: overload signatures, the other
    /// accessors of a property, and TypeScript declarations that merge with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declarations: Vec<Declaration>,
}

/// One more place that declares a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Declaration {
    /// Where the name is.
    pub at: Position,
    pub extent: Lines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Module,
    Type,
    Function,
    Block,
    /// The names of `def f[T]`, `class C[T]` and `type A[T]` in Python, around the definition's
    /// own scope.
    /// It sees what the scope around it declares, also in a class body.
    TypeParameters,
    /// The annotations and default values of a Python function, which are read outside its
    /// body and belong to it. It sees what the scope around the `def` sees.
    Annotations,
}

/// What a name means in one scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    Definition(DefinitionId),
    Import(ImportId),
    /// A parameter or local, with its written type if it has one. It hides outer names.
    Local {
        /// Where the name is written that binds it.
        name_at: Position,
        written_type: Option<String>,
        /// The same with its generic arguments, where a Rust type has them, for the rules of
        /// ZEXP-138 alone. `written_type` stays the name that every other rule reads.
        full_type: Option<String>,
        /// Where it starts to be seen, for a Rust `let`: after its initializer. A site before
        /// this, in this scope or one inside it, does not see the binding. None: the whole
        /// scope sees it.
        from: Option<Position>,
        /// Set for a bare name in a Rust pattern that may instead name a constant, unit struct
        /// or variant: it does if one of that name is visible outside this binding, and binds a
        /// local only if not. Set in every pattern that can fail to match, and in others where
        /// the file declares or imports the name or imports by glob. Never set after `mut` or
        /// `ref`, or before `@`, which can only bind.
        ///
        /// It is the position of the name in the pattern, where there is also a [`Site`]. That
        /// site is a use only if the name turns out to be a constant's. Drop it otherwise.
        or_constant: Option<Position>,
        /// What it is given where it is bound, if that says what a call of it runs.
        holds: Holds,
    },
}

/// What a local is bound to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    /// A parameter, or a value that does not say what it is.
    #[default]
    Unknown,
    /// A function written in place. What it calls is recorded where it is written.
    Function,
    /// The value of this name, as in `parse = len`.
    Name(String),
    /// Not a value: a TypeScript type parameter, which is all that a type can see of the locals.
    Type,
    /// A constructor parameter that also declares a property. The definition is that of the
    /// property, so this is no second declaration.
    Property,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<ScopeId>,
    /// The definition whose body this is.
    pub definition: Option<DefinitionId>,
    /// The type whose members these are, for a type body or a Rust `impl` block.
    pub type_name: Option<String>,
    /// Supertypes as written. For a Rust `impl Trait for Type` block, the trait.
    pub bases: Vec<String>,
    /// In a TypeScript class's body: members whose keys may take the place of a written name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computed_class_members: Vec<ComputedClassMember>,
    /// The places of the Python base classes that no name stands for, counted among all bases
    /// without the keywords: 0 in `class A(make_base(), B)`. They are no uses and have no site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_bases: Vec<usize>,
    /// Where a TypeScript class that is written as a value names what it extends. The site there
    /// is an ordinary use. If no name stands for the base, it is in `unknown_bases`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_at: Option<Position>,
    /// Every declaration of a name, in source order. `if` and `else`, or two `#[cfg]` items, can
    /// declare one name twice, and the resolver then gives no edge.
    pub names: BTreeMap<String, Vec<Binding>>,
    /// In a type's body: the members that a method assigns on its own object, as in
    /// `self.read = f`. A method of that name may not be what runs.
    pub reassigned: BTreeSet<String>,
    /// Whether `this` in here is a TypeScript class itself: a static method, the value of a
    /// static field, or a static block.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_static: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputedClassMember {
    /// The last name of the key, if it is a name or chain that the resolver can follow.
    pub key: Option<Position>,
    pub is_static: bool,
    /// An instance field can even replace a method in a class nearer the receiver.
    pub is_field: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteKind {
    Call,
    MacroCall,
    Reference,
    /// A supertype: a base class, an implemented interface or trait, or a supertrait. Its scope
    /// is the member scope of the type that declares it, and the name is looked up outside it.
    Base,
    /// A call whose callee is picked by a computed name, as in `handlers[name](x)`. The name
    /// is the first token of the callee.
    ComputedCall,
    /// A TypeScript `import("x")` of a fixed path whose module is passed on whole, so that its
    /// members can be used where no name says so.
    ModuleValue,
    /// A call of `x[Symbol.iterator]` or of another well-known symbol, if `Symbol` is the
    /// language's own.
    SymbolCall,
    /// A call of any other value that no name stands for, as in `make()(x)`.
    ValueCall,
}

/// What stands before the name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Qualifier {
    None,
    /// `a::b::name`
    Path(Vec<String>),
    /// A name of a Rust path before its last one, `a` or `b` in `a::b::name`: a module, a crate
    /// or a type. The text is what the path has before it.
    Segment(Vec<String>),
    /// `self.name` or `this.name`
    SelfReceiver,
    /// `value.name`, or in Python and TypeScript a chain of names, `a.b.name`.
    Name(String),
    /// `X().name`, `new X().name` or `X::new().name`: the text is `X`.
    New(String),
    /// Any other expression.
    Expression,
    /// A field named without a dot: a key of a literal or pattern, or a keyword argument. The
    /// text is the type, or for a Python keyword the callee, if the source shows it.
    Field(Option<String>),
    /// A name read out of a value by a pattern whose type is written, as `read` in
    /// `{ read }: Source`. The text is the type.
    Typed(String),
    /// A name written as a type in TypeScript. A value of the same name does not hide it.
    Type,
    /// A member of the module of a fixed path, as `run` in `(await import("x")).run`. The text
    /// is the path.
    Imported(String),
    /// The same in a type, as `Foo` in `x: import("x").Foo`.
    ImportedType(String),
    /// A name before a dot in a type, `ns` in `x: ns.Part`. It is a namespace, so a value of
    /// the same name does not hide it.
    Namespace,
    /// A name after a dot in a type: the text is what is before the dot.
    TypeMember(String),
    /// A write to a name that is already declared: a later assignment in a Python module or
    /// class body, or one through `nonlocal`. It is a use of the variable or field only.
    Write,
    /// A name that a Python function declares `global`. It is looked up in the module, past
    /// the locals around the function. A `write` is a use of the module's variable only.
    Global {
        write: bool,
    },
}

/// A use of a name that is neither a definition nor an import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub kind: SiteKind,
    pub name: Token,
    pub qualifier: Qualifier,
    pub scope: ScopeId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// Where the imported path starts. A glob has no other position.
    pub at: Position,
    /// The module as written: `crate::a`, `./a` or `.a`.
    /// Python `import a.b` has module `a.b` and local name `a`, which stands for the package `a`. A
    /// Rust `mod x;` is an import of `self::x`: the module's symbol is its file's.
    pub module: String,
    /// The member taken from it, or `None` for the module itself or a glob.
    pub member: Option<Token>,
    /// The name it gets here, or `None` for a glob, and where a broken line gives no name.
    pub local_name: Option<Token>,
    pub scope: ScopeId,
    /// Every Python `from` import is marked. It re-exports only in a package's `__init__`, and
    /// the facts do not know the file's name.
    pub re_export: bool,
    /// A TypeScript `const` that takes a member out of a module, `const { a } = ns`. It names
    /// the member as an import does, and the edge at its place is a use.
    pub reads: bool,
}

/// What a TypeScript file shows about the objects that it calls by a computed name, and about what
/// it offers to those who do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    /// The calls `x[key](..)` whose `x` is a module taken as a namespace and only read.
    pub calls: Vec<ClosedCall>,
    /// Whether it is a module whose own exports are all imports, or functions, classes and
    /// constants that run as written: nothing assigns to the name, and no function uses `this`.
    pub is_closed_module: bool,
}

impl Closed {
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty() && !self.is_closed_module
    }
}

/// One call whose receiver can hold nothing but what a module offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedCall {
    /// Where the call's site stands.
    pub at: Position,
    /// `x` in `import * as x`.
    pub namespace: Position,
}

/// A name that a TypeScript module offers to others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Export {
    /// The name that others import, and where it is written.
    pub exported: Token,
    /// The name it has here. In `export { a as b }` this is `a`.
    pub local: Token,
    pub scope: ScopeId,
    /// Written as `export { .. }` or `export default name`, so that the local name is a use of
    /// it. Otherwise it is the declaration's own name.
    pub clause: bool,
}

/// What a file says about modules that are taken as one value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleUses {
    /// The modules that a string loads, as with `require(..)` or `sys.modules[..]`, each at
    /// the string. The resolver binds no name to them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<Token>,
    /// The places of sites, exports and loads where the name, or the path string, is written
    /// for all that it stands for and may stand for a module. A module that is written there is
    /// passed on.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub whole: BTreeSet<Position>,
    /// What each TypeScript `import a = b.c` names, at its first name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliased: Vec<Token>,
    /// The places that load a module by a path that is put together at run time, and keep it
    /// whole. Any module of the language may be reached through them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computed_loads: Vec<Position>,
    /// A TypeScript file without `import` and `export`. What it declares at its top are members
    /// of the global object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub script: bool,
    /// The places where the TypeScript file takes from the global object by a computed name, or
    /// takes the object itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub globals_reads: Vec<Position>,
    /// The names of the Python imports inside a function. They are no names of the module, unless
    /// declared `global`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub local_imports: BTreeSet<Position>,
    /// The names of the Python imports whose bindings can be had without being written: in a
    /// class body, or in a function that takes its `locals()`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub held_imports: BTreeSet<Position>,
    /// The names in TypeScript that stand for nothing when the code runs: what `export type`,
    /// `import type` and `{ type a }` name, or the path after `export type *`, and what `declare`
    /// declares.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub erased: BTreeSet<Position>,
    /// The names at the places of `whole` with all that is written before them: `pkg.first` in
    /// `register(pkg.first)`. One that starts with a dot begins with something else than a name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub whole_paths: BTreeSet<String>,
}

impl ModuleUses {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where a member is read or written by a name that is a value, as in `obj[key]`. Any member of any
/// object may be meant there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputedMember {
    pub at: Position,
    /// A name that the key consists of. The place does not count if this is one of the
    /// [constants](ComputedMembers::constants) of a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Position>,
    /// Whether the value can get anywhere else, as in `run(obj[key])` and not in `obj[key]()`.
    pub is_kept: bool,
    /// The key is a number, so only a member whose name is one can be meant.
    #[serde(default)]
    pub is_number: bool,
    /// An item of a collection and no member: Python's `handlers[key]`, or `handlers.get(key)`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_item: bool,
}

/// What a file says about members that are used by a computed name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputedMembers {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<ComputedMember>,
    /// The names of the TypeScript constants whose value is written out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constants: Vec<Position>,
    /// Members with no initializer in an enum outside a `declare` block. They count as
    /// numbers only in a file that can supply the runtime enum.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implicit_enum_members: Vec<Position>,
    /// Constant declarations whose values can be compared with a written member's name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_values: Vec<ClassKeyValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassKeyValue {
    pub at: Position,
    /// A property of a const object literal, if the constant itself is an object.
    pub member: Option<String>,
    pub key: ConstantKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstantKey {
    Written(String),
    Number,
}

impl ComputedMembers {
    /// The enum values the language supplies in a file that makes the enum.
    pub fn implicit_enum_numbers(&self, path: &str) -> &[Position] {
        if crate::lang::Grammar::is_typescript_declaration_file(path) {
            return &[];
        }
        &self.implicit_enum_members
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What the parser could not see (EXP-COV-002). Anything but zero makes the facts incomplete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gaps {
    pub parse_errors: u32,
    /// Parts not visited because they nest too deeply.
    pub depth_cutoffs: u32,
    /// Names followed by parentheses inside macro arguments. This is a heuristic: some are not
    /// calls, and zero does not show that there are none.
    pub possible_macro_calls: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    pub language: Language,
    /// Lines in the file, at least 1. The file's module spans them all.
    pub lines: u32,
    pub definitions: Vec<Definition>,
    pub scopes: Vec<Scope>,
    pub sites: Vec<Site>,
    /// Names of Python bases written as subscriptions, such as `Base[T]`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub subscripted_bases: BTreeSet<Position>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    /// The names of members that this file assigns on an object other than its own, as in
    /// `obj.read = f` or `setattr(A, "read", f)`. A method of such a name may not be what
    /// runs.
    pub assigned_members: BTreeSet<String>,
    /// In a box, so that these lists add little to the size of `FileFacts`.
    #[serde(default, skip_serializing_if = "ModuleUses::is_empty")]
    pub modules: Box<ModuleUses>,
    #[serde(default, skip_serializing_if = "ComputedMembers::is_empty")]
    pub computed: Box<ComputedMembers>,
    /// The names of members that this file sets in a way that replaces a property of that name
    /// too, as `Object.defineProperty(A.prototype, "size", ..)` or, on a Python class, `A.size = f`
    /// does. An assignment on an object only runs the property's setter.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub replaced_properties: BTreeSet<String>,
    /// The names of members that Python's `unittest.mock` replaces here while a test runs, as in
    /// `patch("a.b.read")` and `patch.object(A, "read")`, and those of `vi.spyOn(a, "read")`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub patched_members: BTreeSet<String>,
    /// What this file writes a member onto by a name that is not written out, each as the scope and
    /// the chain of names there: `setattr(lib, name, f)`, `window[name] = f`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rewritten: BTreeSet<(ScopeId, String)>,
    /// The paths of the Python modules that this file replaces, as `sys.modules["a.b"] = ..` does.
    /// An empty one stands for a path that is not written out.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub replaced_modules: BTreeSet<String>,
    /// For the keys of a TypeScript object literal of a written generic type: where each key is
    /// written, and the names among the type's arguments, joined by `,`. In the order of the
    /// places. The type's own name is that of the key's [`Qualifier::Field`].
    pub key_arguments: Vec<(Position, String)>,
    /// The Python names that more than one statement binds, a definition or an import among them,
    /// by the scope of the file or class body. Sorted by scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebound: Vec<Rebound>,
    /// The Python classes that have one decorator, which may be `dataclass`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dataclasses: Vec<Dataclass>,
    /// Type names in member signatures of decorated TypeScript classes.
    /// The compiler may need the value to emit decorator metadata.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub metadata_types: BTreeSet<Position>,
    #[serde(default, skip_serializing_if = "Closed::is_empty")]
    pub closed: Box<Closed>,
    pub gaps: Gaps,
}

impl FileFacts {
    /// Positions proven to be type uses for callers (EXP-COV-002). A name
    /// may also occur as a value elsewhere, even on the same line. A type
    /// query (`typeof f`) looks up a value. Namespace prefixes and apparent
    /// import types can also be values, so leave those open.
    pub fn type_only_sites(&self) -> BTreeSet<Position> {
        if self.language != Language::TypeScript || self.gaps != Gaps::default() {
            return BTreeSet::new();
        }
        let is_type = |s: &Site| {
            matches!(s.kind, SiteKind::Reference | SiteKind::Base)
                && matches!(s.qualifier, Qualifier::Type | Qualifier::TypeMember(_))
        };
        let mut positions: BTreeSet<_> = self
            .sites
            .iter()
            .filter(|s| is_type(s))
            .map(|s| s.name.at)
            .collect();
        // A token with several roles must be a type in all of them.
        for site in &self.sites {
            if !is_type(site) || self.metadata_types.contains(&site.name.at) {
                positions.remove(&site.name.at);
            }
        }
        positions
    }
}

/// A Python class with one decorator, for the case that it is that of `dataclasses`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dataclass {
    /// The name of the class.
    pub name_at: Position,
    /// The decorator as written, without a call: `dataclass` or `dataclasses.dataclass`.
    pub decorator: String,
    pub at: Position,
    /// Whether the decorator would write an `__init__` for it.
    pub init: bool,
    /// The names in its body that `__init__` would take, as far as that is plain to see, and
    /// what makes the default where that has to be `field` of `dataclasses`.
    pub fields: BTreeMap<String, Option<(String, Position)>>,
}

/// The names of one Python file or class body that are bound more than once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rebound {
    pub scope: ScopeId,
    /// Every binding of each name, in the order of [`Bound::from`].
    pub names: BTreeMap<String, Vec<Bound>>,
    /// The loops of this body, also without a binding in them.
    pub loops: Vec<Span>,
}

/// One statement that binds a Python name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    /// Where the name starts to have this meaning. For a binding through `global`: where the
    /// outermost function or class around it starts, since it can run at any time after.
    pub from: Position,
    /// The same for code in a function. The code of a `def` runs only after its name is bound,
    /// so there this is the name itself.
    pub inside: Position,
    pub means: Means,
    /// The innermost block around it that may not run, or may stop before it. None: it runs
    /// whenever the body does.
    pub block: Option<Span>,
    pub through_global: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Means {
    Definition(DefinitionId),
    Import(ImportId),
    /// `from a import *`, which binds the name only if `a` has it.
    Star(ImportId),
    /// An assignment, a `del` or another statement that says nothing about a symbol.
    Other,
}

/// From a position up to, but not including, another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub from: Position,
    pub to: Position,
}

impl Span {
    pub fn contains(&self, at: Position) -> bool {
        self.from <= at && at < self.to
    }
}
