//! Resolves what the files of a snapshot state into edges, with no database: ZEXP-62.
//!
//! [`resolve`] takes the facts of every file through [`Project`] and gives each use of a name
//! one target, or none with a reason. It reads no source and runs nothing (EXP-PRIV-001). The
//! same files give the same edges in any order, on any number of threads (EXP-DET-001).
//!
//! What it claims (EXP-ACC-006):
//!
//! - `syntactic`: lexical scope and the language's module rules lead to one definition.
//! - `inferred`: the target follows from the type of a receiver, as the source writes or implies
//!   it. No type checker has seen it.
//! - `unresolved`: the site is known and its target is not. No candidate list it gives is claimed
//!   to be complete.

pub(crate) mod builtins;
mod closed;
mod config;
mod edges;
mod held;
mod lookup;
mod modules;
mod outside;
mod patterns;
mod rebound;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use config::{Crate, Package, TsConfig, ancestors, join, parent};
use lookup::{Adrift, Ancestor, ClassKeys, Found, Kept, Trail, Unnamed};

use crate::edges::{Edge, Outcome, Target};
use crate::evidence::Producer;
use crate::facts::{
    DefinitionId, FileFacts, ImportId, Language, Position, ScopeId, ScopeKind, SiteKind, SymbolKind,
};
use crate::lang::Grammar;

/// The files of one snapshot, as the resolver asks for them.
pub trait Project: Sync {
    /// The path of every source file from the root of the snapshot, with `/`.
    fn paths(&self) -> Vec<String>;
    /// The facts of the file at `path`, one of [`Project::paths`].
    fn facts(&self, path: &str) -> Option<&FileFacts>;
    /// The bytes of a file that says where modules are: `tsconfig.json`, `package.json` or
    /// `Cargo.toml`. `None` if there is none at `path`, or it is outside the scope.
    fn config(&self, path: &str) -> Option<&[u8]>;
}

/// Something that was looked up to resolve a site. A change to it can change the answer.
/// A manifest that was not there, a `package.json` or a `Cargo.toml`, has no key: a new one can move
/// the files of a whole directory. When one comes or goes, resolve every file again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    /// A file or directory at this path, or that there is none. A path that ends in `*` stands
    /// for every file in one folder whose path begins so.
    File(String),
    /// What the file at `path` declares or imports as `name`.
    Name { path: String, name: String },
    /// The members, `impl` blocks and subtypes of every type of this name, wherever written.
    Members(String),
    /// What anywhere declares this name, if anything does.
    Declared(String),
    /// The classes, wherever written, whose objects have a member of this name and that have a
    /// base the source does not show or are written as a value. Each may be below any other class.
    AnywhereBelow(String),
    /// Whether a TypeScript script anywhere declares this name at its top level.
    Global(String),
    /// Whether anything anywhere assigns a member of this name, on any object.
    Replaced(String),
    /// What anywhere is replaced as a whole, or gets members by names that are not to be read.
    Rewritten,
    /// Whether a chain of imports leads from the Python file at this path back to it.
    Cycle(String),
}

/// What the uses of names in one file refer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// What every edge here was made by (EXP-ACC-006).
    pub producer: Producer,
    /// Sorted by position, kind and target. No two have the same three.
    pub edges: Vec<Edge>,
    /// Where the file means a package that has no file, in the order of the places.
    pub folders: Vec<FolderUse>,
    /// Lines where a bare call in a Python class body certainly names a method wrapper.
    pub builtin_method_wrappers: BTreeSet<u32>,
    /// What was looked up, and the positions that looked it up, also where there is no edge.
    pub lookups: BTreeMap<Key, BTreeSet<Position>>,
}

/// A place that stands for a Python package without an `__init__.py`. No edge can lead to it, because
/// it has no file. What is done with it is done with the modules in it (EXP-COV-002).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FolderUse {
    pub at: Position,
    /// The path of the folder.
    pub folder: String,
    /// What an import calls it in the file. A place that uses it has none.
    pub name: Option<String>,
    /// Whether the place hands it on, as [`Edge::whole`] says it of a module.
    pub whole: bool,
}

/// The tool that the edges of a file come from: the resolver and the grammar that it rests on.
pub fn producer(language: Language, path: &str) -> Producer {
    // Every file has facts of a language, whether or not its name says which.
    let grammar = Grammar::from_path(path).filter(|g| g.language() == language);
    let grammar = grammar.unwrap_or(match language {
        Language::Rust => Grammar::Rust,
        Language::TypeScript => Grammar::TypeScript,
        Language::Python => Grammar::Python,
    });
    let grammar = grammar.producer();
    Producer {
        name: "zexplore-resolver".into(),
        version: format!(
            "{} {} {}",
            env!("CARGO_PKG_VERSION"),
            grammar.name,
            grammar.version
        ),
    }
}

/// The most threads that resolve at once. More gain little on the largest pinned repository: one
/// of its files alone takes a sixth of the work.
const MAX_THREADS: usize = 4;

/// The edges of every file of the project, by path.
///
/// Uses up to [`MAX_THREADS`] threads, and leaves one core to other work if there is a second.
pub fn resolve(project: &dyn Project) -> BTreeMap<String, Resolved> {
    resolve_on(project, resolution_threads())
}

fn resolution_threads() -> NonZeroUsize {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(cores.saturating_sub(1).min(MAX_THREADS)).unwrap_or(NonZeroUsize::MIN)
}

/// [`resolve`] on this many threads, the caller's included. The number changes only the time.
pub fn resolve_on(project: &dyn Project, threads: NonZeroUsize) -> BTreeMap<String, Resolved> {
    resolve_checked(project, threads, None).expect("resolution without a limit visits every file")
}

/// Resolves the project as long as the check allows it. An interrupted run gives no edges.
pub fn resolve_while(
    project: &dyn Project,
    keep_going: &(dyn Fn() -> bool + Sync),
) -> Option<BTreeMap<String, Resolved>> {
    resolve_checked(project, resolution_threads(), Some(keep_going))
}

fn resolve_checked(
    project: &dyn Project,
    threads: NonZeroUsize,
    keep_going: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<BTreeMap<String, Resolved>> {
    let tables = Tables::working(project, keep_going)?;
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            tables.checkpoint()?;
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = tables.files.get(index) else {
                break Some(done);
            };
            done.push((file.path.clone(), World::over(&tables).file(index)?));
        }
    };
    std::thread::scope(|scope| {
        let others = 1..threads.get().min(tables.files.len());
        // With a thread that cannot be started, the others do its part.
        let others: Vec<_> = others
            .map_while(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect();
        let mut all: BTreeMap<_, _> = work()?.into_iter().collect();
        for thread in others {
            match thread.join() {
                Ok(done) => all.extend(done?),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        tables.checkpoint()?;
        Some(all)
    })
}

/// The targets of an outcome, where `External` and `Unresolved` count as one.
fn key_of(edge: &Edge) -> (Position, crate::edges::EdgeKind, Option<&Target>) {
    let target = match &edge.outcome {
        Outcome::Exact { to } | Outcome::Dispatch { to, .. } => Some(to),
        Outcome::External | Outcome::Unresolved { .. } => None,
    };
    (edge.name.at, edge.kind, target)
}

/// Sorted, with one edge for each site, kind and target: the store takes no more. Of two
/// without a target, the unresolved one stays, because it keeps an answer from being complete.
/// Of two with the same target, the stronger claim stays. `eval(k)()` has two calls in one
/// place, and the one that evaluates code stays, since it may use anything.
fn distinct(mut edges: Vec<Edge>) -> Vec<Edge> {
    let outside = |e: &Edge| e.outcome == Outcome::External;
    let evaluates = |e: &Edge| {
        matches!(
            e.outcome,
            Outcome::Unresolved {
                reason: crate::edges::Reason::EvaluatedCode,
                ..
            }
        )
    };
    edges.sort_by(|a, b| {
        key_of(a)
            .cmp(&key_of(b))
            .then(outside(a).cmp(&outside(b)))
            .then(evaluates(b).cmp(&evaluates(a)))
            .then(a.class.cmp(&b.class))
    });
    edges.dedup_by(|later, first| key_of(later) == key_of(first));
    edges
}

/// A symbol, or a module that is a whole file or directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Item {
    Def(usize, DefinitionId),
    File(usize),
    /// A directory that Python imports as a package without an `__init__.py`.
    Dir(usize),
    /// Something that is no symbol, beside the others that a Python name can mean here. It is
    /// never the answer: with it, the use is open.
    Open,
}

/// A Rust `impl` block for a type of the snapshot.
struct Impl {
    file: usize,
    scope: ScopeId,
    /// The trait, if it is one of the snapshot's.
    of: Option<Item>,
}

struct File<'a> {
    path: String,
    facts: &'a FileFacts,
    closed: OnceLock<Box<closed::Index>>,
}

/// The file that each `mod x;` names.
type RustChildren = HashMap<(usize, ImportId), usize>;

/// The module that declares each Rust file.
type RustParents = HashMap<usize, (usize, ScopeId)>;

/// The `impl` blocks of each type.
type Impls = HashMap<Item, Vec<Impl>>;

/// The scopes of the `impl` blocks of each trait.
type TraitImpls = HashMap<Item, Vec<(usize, ScopeId)>>;

/// A module member and the lookup keys, guesses and alternatives that led to it.
struct CachedMember {
    found: Found,
    keys: Vec<Key>,
    guessed: bool,
    alternatives: BTreeSet<(Item, Item)>,
}
type Memo = HashMap<(Item, String), CachedMember>;

/// What the types below another have under a name.
struct Below {
    /// The methods that their objects run.
    found: Rc<[Item]>,
    /// Whether something other than a method stands in the place of one.
    hidden: bool,
    /// Whether a base that cannot be read comes before one.
    unread: bool,
}

/// The methods of one name below a type, and the keys of the types that were looked through.
type Belows = HashMap<(Item, String, bool), (Kept<Below>, Rc<[Key]>)>;

/// The same for all that objects of the types below have under the name, and whether that is in
/// doubt.
type Held = HashMap<(Item, String, bool), (Kept<(Rc<[Item]>, bool)>, Rc<[Key]>)>;

/// The method resolution order of a class, the keys that gave it, and whether a guess did.
type Orders = HashMap<Item, (Option<Rc<[Ancestor]>>, Vec<Key>, bool)>;

/// Every file, and what is worked out once for all lookups. Threads share it.
struct Tables<'a> {
    project: &'a dyn Project,
    keep_going: Option<&'a (dyn Fn() -> bool + Sync)>,
    files: Vec<File<'a>>,
    by_path: HashMap<String, usize>,
    python_dirs: Vec<String>,
    /// By path, with every file that was read for it.
    tsconfigs: BTreeMap<String, (TsConfig, Vec<String>)>,
    packages: HashMap<String, Arc<Package>>,
    /// By manifest path, including unnamed and unreadable manifests.
    manifests: RwLock<HashMap<String, Option<Arc<Package>>>>,
    crates: Vec<Crate>,
    rust_children: RustChildren,
    rust_parents: RustParents,
    globs: HashMap<(usize, ScopeId), Vec<ImportId>>,
    /// The supertype sites of each type body.
    bases: HashMap<(usize, ScopeId), Vec<usize>>,
    fields: HashMap<(usize, ScopeId), Vec<DefinitionId>>,
    field_names: HashSet<&'a str>,
    methods_named: HashMap<(usize, String), Vec<Item>>,
    macros: HashMap<&'a str, Vec<Item>>,
    /// The classes whose methods assign each member on their own object.
    assigns: HashMap<&'a str, Vec<Item>>,
    /// The members that some file assigns on an object that is not of a class known by
    /// name, with the language of the file.
    assigned_outside: HashSet<(Language, &'a str)>,
    /// The members that some test replaces while it runs, with the language of the file.
    patched: HashSet<(Language, &'a str)>,
    /// What may have any member, since the snapshot replaces the whole or writes a member whose name
    /// is not to be read: what is outside, by its path in the language, and files of the snapshot.
    rewritten: (HashSet<(Language, String)>, HashSet<usize>),
    /// The members that some file sets in a way that replaces a property too.
    replaced_properties: HashSet<(Language, &'a str)>,
    /// Every name that a definition, an import or an export introduces.
    declared: HashSet<&'a str>,
    /// What the top levels of the TypeScript scripts declare: members of the global object.
    globals: HashSet<&'a str>,
    impls: Impls,
    trait_impls: TraitImpls,
    subtypes: HashMap<Item, Vec<Item>>,
    /// The classes with a base that the source does not show, by the names of the members that
    /// their objects can have. Such a class may stand below any other.
    adrift: HashMap<&'a str, Vec<Adrift>>,
    /// Of [`Self::classes_below_builtins`].
    below_builtins: HashMap<(bool, &'a str), HashSet<&'a str>>,
    /// The names of the methods that traits declare.
    trait_methods: HashSet<&'a str>,
    /// `eval`, `exec` and the names that a Python import gives to one of those.
    evaluator_names: HashSet<&'a str>,
    /// The Python files that may bind names by means that the source does not show.
    binding_unseen: HashSet<usize>,
    /// The TypeScript classes that are written as a value, by the names of their members.
    unnamed: HashMap<&'a str, Vec<Arc<Unnamed>>>,
    /// Whether each file is on a chain of Python imports that leads back to it. The first thread
    /// that asks works it out for all.
    cycles: OnceLock<Vec<bool>>,
    /// Whether a TypeScript class has a member whose name is not written out.
    any_unread: bool,
    /// The meaning of each computed class key and the lookups it needed.
    class_keys: ClassKeys<'a>,
}

/// The tables, with what the lookups of one file keep.
///
/// Each file starts with empty caches. A cached answer spends none of a [`Trail`]'s limits, so
/// near a limit it can be one that the lookup itself would not have reached. With the caches of
/// other files, an answer would depend on which files came before (EXP-DET-001).
struct World<'a> {
    tables: &'a Tables<'a>,
    /// The keys of the lookup in hand.
    keys: RefCell<Vec<Key>>,
    lookups: RefCell<BTreeMap<Key, BTreeSet<Position>>>,
    /// Those of the file whose edges are made.
    folders: RefCell<BTreeSet<FolderUse>>,
    memo: RefCell<Memo>,
    /// The methods of one name below a type, which many calls ask for.
    below: RefCell<Belows>,
    held: RefCell<Held>,
    orders: RefCell<Orders>,
}

impl<'a> Tables<'a> {
    #[cfg(test)]
    fn new(project: &'a dyn Project) -> Tables<'a> {
        Self::working(project, None).expect("building lookup tables without a limit")
    }

    fn working(
        project: &'a dyn Project,
        keep_going: Option<&'a (dyn Fn() -> bool + Sync)>,
    ) -> Option<Tables<'a>> {
        let mut paths = project.paths();
        paths.sort();
        paths.dedup();
        let files: Vec<File> = paths
            .into_iter()
            .filter_map(|path| {
                project.facts(&path).map(|facts| File {
                    path,
                    facts,
                    closed: OnceLock::new(),
                })
            })
            .collect();
        let by_path = files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.clone(), i))
            .collect();
        let mut tables = Tables {
            project,
            keep_going,
            files,
            by_path,
            python_dirs: Vec::new(),
            tsconfigs: BTreeMap::new(),
            packages: HashMap::new(),
            manifests: RwLock::default(),
            crates: Vec::new(),
            rust_children: HashMap::new(),
            rust_parents: HashMap::new(),
            globs: HashMap::new(),
            bases: HashMap::new(),
            fields: HashMap::new(),
            field_names: HashSet::new(),
            methods_named: HashMap::new(),
            macros: HashMap::new(),
            assigns: HashMap::new(),
            assigned_outside: HashSet::new(),
            patched: HashSet::new(),
            rewritten: Default::default(),
            replaced_properties: HashSet::new(),
            declared: HashSet::new(),
            globals: HashSet::new(),
            impls: HashMap::new(),
            trait_impls: HashMap::new(),
            subtypes: HashMap::new(),
            adrift: HashMap::new(),
            below_builtins: HashMap::new(),
            trait_methods: HashSet::new(),
            evaluator_names: HashSet::new(),
            binding_unseen: HashSet::new(),
            unnamed: HashMap::new(),
            cycles: OnceLock::new(),
            any_unread: false,
            class_keys: ClassKeys::new(),
        };
        tables.checkpoint()?;
        tables.index()?;
        tables.configure(project)?;
        tables.checkpoint()?;
        // Each step looks things up in what the steps before it found.
        (tables.rust_children, tables.rust_parents) = World::over(&tables).rust_modules();
        tables.checkpoint()?;
        (tables.impls, tables.trait_impls) = World::over(&tables).impls();
        tables.checkpoint()?;
        tables.subtypes = World::over(&tables).subtypes();
        tables.checkpoint()?;
        tables.rewritten = World::over(&tables).rewritten_outside();
        tables.checkpoint()?;
        tables.adrift = tables.classes_adrift();
        tables.checkpoint()?;
        tables.below_builtins = tables.classes_below_builtins();
        tables.checkpoint()?;
        tables.trait_methods = tables.methods_of_traits();
        tables.checkpoint()?;
        tables.evaluator_names = tables.names_of_evaluators();
        tables.checkpoint()?;
        tables.unnamed = tables.unnamed_classes();
        tables.checkpoint()?;
        let mut scopes = tables.files.iter().flat_map(|file| &file.facts.scopes);
        tables.any_unread = scopes.any(|s| !s.computed_class_members.is_empty());
        if tables.any_unread {
            tables.class_keys = tables.computed_class_keys();
        }
        tables.checkpoint()?;
        Some(tables)
    }

    fn checkpoint(&self) -> Option<()> {
        self.keep_going.is_none_or(|check| check()).then_some(())
    }

    fn index(&mut self) -> Option<()> {
        for (f, file) in self.files.iter().enumerate() {
            self.checkpoint()?;
            let facts = file.facts;
            for (i, import) in facts.imports.iter().enumerate() {
                let glob = import.local_name.is_none() && import.member.is_none();
                if glob {
                    self.globs.entry((f, import.scope)).or_default().push(i);
                }
                if let Some(local) = &import.local_name {
                    self.declared.insert(&local.text);
                }
            }
            self.declared
                .extend(facts.exports.iter().map(|e| e.exported.text.as_str()));
            for (i, site) in facts.sites.iter().enumerate() {
                if site.kind == SiteKind::Base {
                    self.bases.entry((f, site.scope)).or_default().push(i);
                }
            }
            let language = facts.language;
            if language == Language::Python && outside::binds_unseen(facts) {
                self.binding_unseen.insert(f);
            }
            let elsewhere = facts.assigned_members.iter();
            self.assigned_outside
                .extend(elsewhere.map(|member| (language, member.as_str())));
            let patched = facts.patched_members.iter();
            self.patched
                .extend(patched.map(|member| (language, member.as_str())));
            let properties = facts.replaced_properties.iter();
            self.replaced_properties
                .extend(properties.map(|member| (language, member.as_str())));
            for scope in &facts.scopes {
                for member in &scope.reassigned {
                    match scope.definition {
                        Some(class) => {
                            let classes = self.assigns.entry(member).or_default();
                            classes.push(Item::Def(f, class));
                        }
                        // A class without a name, as one that a function returns.
                        None => {
                            self.assigned_outside.insert((language, member));
                        }
                    }
                }
            }
            for (d, definition) in facts.definitions.iter().enumerate() {
                let name = definition.name.text.as_str();
                self.declared.insert(name);
                if facts.modules.script && definition.scope == 0 {
                    self.globals.insert(name);
                }
                match definition.kind {
                    SymbolKind::Field => {
                        self.field_names.insert(name);
                        self.fields
                            .entry((f, definition.scope))
                            .or_default()
                            .push(d);
                    }
                    SymbolKind::Method => {
                        let key = (f, definition.qualified_name.clone());
                        let same = self.methods_named.entry(key).or_default();
                        same.push(Item::Def(f, d));
                    }
                    SymbolKind::Macro => {
                        self.macros.entry(name).or_default().push(Item::Def(f, d));
                    }
                    _ => {}
                }
            }
        }
        Some(())
    }

    /// An import can also reach a folder without any TypeScript files of
    /// its own. Read such a manifest the first time that folder is probed.
    fn manifest(&self, path: &str, bytes: &[u8]) -> Option<Arc<Package>> {
        if let Some(known) = self.manifests.read().unwrap().get(path) {
            return known.clone();
        }
        self.manifests
            .write()
            .unwrap()
            .entry(path.to_owned())
            .or_insert_with(|| Package::read(parent(path), bytes).map(Arc::new))
            .clone()
    }

    fn configure(&mut self, project: &'a dyn Project) -> Option<()> {
        let mut dirs: BTreeMap<Language, BTreeSet<&str>> = BTreeMap::new();
        for file in &self.files {
            self.checkpoint()?;
            let above = dirs.entry(file.facts.language).or_default();
            above.extend(ancestors(parent(&file.path)));
        }
        for dir in dirs.get(&Language::Python).into_iter().flatten() {
            self.checkpoint()?;
            self.python_dirs.push(dir.to_string());
        }
        self.python_dirs.sort();
        for dir in dirs.get(&Language::TypeScript).into_iter().flatten() {
            self.checkpoint()?;
            if let Some(path) = join(dir, "package.json")
                && let Some(package) = project.config(&path).and_then(|b| self.manifest(&path, b))
                && let Some(name) = &package.name
            {
                // The last directory in sorted order wins for duplicate names.
                self.packages.insert(name.clone(), package);
            }
            let Some(path) = join(dir, "tsconfig.json") else {
                continue;
            };
            let mut read = Vec::new();
            let mut reader = |p: &str| {
                read.push(p.to_string());
                project.config(p)
            };
            if let Some(tsconfig) = config::tsconfig(&path, &mut reader) {
                self.tsconfigs.insert(path, (tsconfig, read));
            }
        }
        for dir in dirs.get(&Language::Rust).into_iter().flatten() {
            self.checkpoint()?;
            if let Some(path) = join(dir, "Cargo.toml")
                && let Some(found) = project.config(&path).and_then(|b| Crate::read(dir, b))
            {
                self.crates.push(found);
            }
        }
        Some(())
    }
}

impl<'a> Deref for World<'a> {
    type Target = Tables<'a>;

    fn deref(&self) -> &Tables<'a> {
        self.tables
    }
}

impl<'a> World<'a> {
    fn over(tables: &'a Tables<'a>) -> World<'a> {
        World {
            tables,
            keys: RefCell::default(),
            lookups: RefCell::default(),
            folders: RefCell::default(),
            memo: RefCell::default(),
            below: RefCell::default(),
            held: RefCell::default(),
            orders: RefCell::default(),
        }
    }

    /// What the uses of names in the file refer to.
    fn file(self, index: usize) -> Option<Resolved> {
        let mut edges = Vec::new();
        self.file_edges(index, &mut edges)?;
        let File { path, facts, .. } = &self.tables.files[index];
        let edges = distinct(edges);
        self.checkpoint()?;
        let builtin_method_wrappers = self.builtin_method_wrappers(index);
        self.checkpoint()?;
        Some(Resolved {
            producer: producer(facts.language, path),
            edges,
            builtin_method_wrappers,
            folders: self.folders.into_inner().into_iter().collect(),
            lookups: self.lookups.into_inner(),
        })
    }

    /// Whether a Rust path that starts with `name`, which nothing declares here, leaves the
    /// repository: a name that the manifest does not list may be one that a macro declares.
    fn leaves(&self, file: usize, name: &str) -> bool {
        let sysroot = matches!(name, "std" | "core" | "alloc" | "proc_macro" | "test");
        if sysroot || builtins::is_builtin(Language::Rust, name) {
            return true;
        }
        match self.crate_of(file) {
            Some(owner) => {
                self.note(Key::File(
                    config::join(&owner.dir, "Cargo.toml").unwrap_or_default(),
                ));
                owner.dependencies.iter().any(|d| d == name)
            }
            None => true,
        }
    }

    /// The crate of the nearest `Cargo.toml` above a file.
    fn crate_of(&self, file: usize) -> Option<&Crate> {
        ancestors(parent(&self.files[file].path))
            .find_map(|dir| self.crates.iter().find(|c| c.dir == dir))
    }

    /// Whether Cargo starts a crate at this file, by its manifest or by its place.
    fn is_root(&self, path: &str) -> bool {
        let named = |c: &Crate| c.lib == path || c.others.iter().any(|o| o == path);
        let dir = parent(path);
        let file = path.rsplit('/').next().unwrap_or(path);
        let in_src = dir == "src" || dir.ends_with("/src");
        let placed = ["src/bin", "tests", "examples", "benches"]
            .iter()
            .any(|d| dir == *d || dir.ends_with(&format!("/{d}")));
        self.crates.iter().any(named) || (in_src && matches!(file, "lib.rs" | "main.rs")) || placed
    }

    /// Follows `mod x;` from each root, so that every file has its place in a crate.
    fn rust_modules(&self) -> (RustChildren, RustParents) {
        let (mut children, mut parents) = (HashMap::new(), HashMap::new());
        let rust: Vec<usize> = (0..self.files.len())
            .filter(|f| self.files[*f].facts.language == Language::Rust)
            .collect();
        let roots: HashSet<usize> = rust
            .iter()
            .copied()
            .filter(|f| self.is_root(&self.files[*f].path))
            .collect();
        // Libraries first: a module that a binary declares as well belongs to the library.
        let mut order: Vec<usize> = rust.clone();
        order.sort_by_key(|f| {
            let path = &self.files[*f].path;
            let library = self.crates.iter().any(|c| c.lib == *path) || path.ends_with("lib.rs");
            (!roots.contains(f), !library, *f)
        });
        let mut seen = HashSet::new();
        for start in order {
            let mut queue = VecDeque::from([start]);
            while let Some(f) = queue.pop_front() {
                if !seen.insert(f) {
                    continue;
                }
                for (id, scope, child) in self.declared_modules(f, roots.contains(&f)) {
                    children.insert((f, id), child);
                    if !roots.contains(&child) && child != start {
                        parents.entry(child).or_insert((f, scope));
                    }
                    queue.push_back(child);
                }
            }
        }
        (children, parents)
    }

    /// The `mod x;` of a file, with the file that each names.
    fn declared_modules(&self, f: usize, root: bool) -> Vec<(ImportId, ScopeId, usize)> {
        let facts = self.files[f].facts;
        let mut found = Vec::new();
        for (id, import) in facts.imports.iter().enumerate() {
            let child = self
                .module_files(f, id, root)
                .into_iter()
                .flatten()
                .find_map(|p| self.by_path.get(&p).copied());
            if let Some(child) = child.filter(|c| *c != f) {
                found.push((id, import.scope, child));
            }
        }
        found
    }

    /// The files that import `id` of file `f` can name, if it is a `mod x;`.
    fn module_files(&self, f: usize, id: ImportId, root: bool) -> [Option<String>; 2] {
        let File { path, facts, .. } = &self.files[f];
        let import = &facts.imports[id];
        let Some(local) = &import.local_name else {
            return [None, None];
        };
        let name = local.text.trim_start_matches("r#");
        let declares = import.member.is_none()
            && import.module.strip_prefix("self::") == Some(local.text.as_str())
            && facts.scopes[import.scope].kind == ScopeKind::Module;
        if !declares {
            return [None, None];
        }
        let own = path.ends_with("/mod.rs") || path == "mod.rs" || root;
        let mut dir = match own {
            true => parent(path).to_string(),
            false => path.strip_suffix(".rs").unwrap_or(path).to_string(),
        };
        // Inside `mod a { mod x; }` the file is below `a`.
        let mut inline = Vec::new();
        let mut at = Some(import.scope);
        while let Some(s) = at {
            if let Some(d) = facts.scopes[s].definition
                && facts.scopes[s].kind == ScopeKind::Module
            {
                inline.push(facts.definitions[d].name.text.as_str());
            }
            at = facts.scopes[s].parent;
        }
        for part in inline.into_iter().rev() {
            dir = join(&dir, part).unwrap_or(dir);
        }
        [format!("{name}.rs"), format!("{name}/mod.rs")].map(|file| join(&dir, &file))
    }

    /// Which `impl` blocks each type has, and which each trait.
    fn impls(&self) -> (Impls, TraitImpls) {
        let (mut impls, mut trait_impls) = (Impls::new(), TraitImpls::new());
        for (f, file) in self.files.iter().enumerate() {
            if file.facts.language != Language::Rust {
                continue;
            }
            for (s, scope) in file.facts.scopes.iter().enumerate() {
                let (ScopeKind::Type, None, Some(written), Some(outside)) =
                    (scope.kind, scope.definition, &scope.type_name, scope.parent)
                else {
                    continue;
                };
                let at = Position { line: 1, column: 1 };
                let one = |name: &str| {
                    // The use of the name in the header is an open place itself.
                    let trail = &mut Trail::unreported();
                    let found = self.named_type(f, outside, name, at, trail);
                    found.one()
                };
                let of = scope.bases.first().and_then(|of| one(of));
                if let Some(of) = of {
                    trait_impls.entry(of).or_default().push((f, s));
                }
                if let Some(ty) = one(written) {
                    let block = Impl {
                        file: f,
                        scope: s,
                        of,
                    };
                    impls.entry(ty).or_default().push(block);
                }
            }
        }
        (impls, trait_impls)
    }

    /// Which types are directly below each.
    fn subtypes(&self) -> HashMap<Item, Vec<Item>> {
        let mut below: HashMap<Item, Vec<Item>> = HashMap::new();
        for (f, file) in self.files.iter().enumerate() {
            for (d, definition) in file.facts.definitions.iter().enumerate() {
                if Self::is_type(definition.kind) {
                    let ty = Item::Def(f, d);
                    // The name of the base is an open place itself.
                    for base in self.supertypes(ty, &mut Trail::unreported()) {
                        if let Some(base) = base.one() {
                            below.entry(base).or_default().push(ty);
                        }
                    }
                }
            }
        }
        below
    }

    fn note(&self, key: Key) {
        self.keys.borrow_mut().push(key);
    }

    /// The keys looked up after the first `noted`, each once here and in the list. An answer made
    /// of two others often has the same keys from both. Kept twice, they would double with every
    /// link of a chain. Those that `keep` refuses are forgotten.
    fn noted_since(&self, noted: usize, keep: impl Fn(&Key) -> bool) -> Vec<Key> {
        let mut keys = self.keys.borrow_mut();
        let mut since = keys.split_off(noted);
        since.retain(keep);
        since.sort();
        since.dedup();
        keys.extend(since.iter().cloned());
        since
    }

    fn record(&self, at: Position, keys: &[Key]) {
        let mut lookups = self.lookups.borrow_mut();
        for key in keys {
            // A key is looked up far more often than it is new.
            match lookups.get_mut(key) {
                Some(positions) => {
                    positions.insert(at);
                }
                None => {
                    lookups.insert(key.clone(), BTreeSet::from([at]));
                }
            }
        }
    }

    /// The file of a `mod x;`. Making or removing one changes the answer.
    fn mod_child(&self, file: usize, import: ImportId) -> Option<usize> {
        if self.files[file].facts.language != Language::Rust {
            return None;
        }
        let root = self.is_root(&self.files[file].path);
        for path in self.module_files(file, import, root).into_iter().flatten() {
            self.note(Key::File(path));
        }
        self.rust_children.get(&(file, import)).copied()
    }

    /// The module that holds `scope`.
    fn module_of(&self, file: usize, scope: ScopeId) -> Item {
        let facts = self.files[file].facts;
        let mut s = scope;
        loop {
            let here = &facts.scopes[s];
            if here.kind == ScopeKind::Module
                && let Some(d) = here.definition
            {
                return Item::Def(file, d);
            }
            match here.parent {
                Some(parent) => s = parent,
                None => return Item::File(file),
            }
        }
    }

    fn parent_module(&self, module: Item) -> Option<Item> {
        match module {
            Item::Def(f, d) => {
                let scope = self.files[f].facts.definitions[d].scope;
                Some(self.module_of(f, scope))
            }
            Item::File(f) => {
                let (parent, scope) = *self.rust_parents.get(&f)?;
                Some(self.module_of(parent, scope))
            }
            Item::Dir(_) | Item::Open => None,
        }
    }

    fn crate_root(&self, module: Item) -> Item {
        let mut at = module;
        // Files that declare each other make a ring with no root.
        for _ in 0..self.files.len() + 1000 {
            match self.parent_module(at) {
                Some(parent) => at = parent,
                None => break,
            }
        }
        at
    }

    /// The root file of the library that other crates of the snapshot call `name`.
    fn crate_named(&self, name: &str) -> Option<usize> {
        let found = self.crates.iter().find(|c| c.name == name)?;
        self.file_at(&found.lib, Language::Rust)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::extract;

    struct Files(BTreeMap<String, (Vec<u8>, Option<FileFacts>)>);

    #[test]
    fn zexp_182_exp_cov_002_computed_key_work_grows_at_most_quadratically() {
        use std::fmt::Write;

        let count = |size| {
            let mut source = String::new();
            for i in 0..size {
                writeln!(source, "const K{i} = 'other{i}';").unwrap();
            }
            source.push_str("export class C {\n  load() {}\n  loads() {}\n");
            for i in 0..size {
                writeln!(source, "  [K{i}]() {{}}").unwrap();
            }
            source.push_str("  go() {\n");
            source.push_str(&"    this.load();\n".repeat(size));
            source.push_str("  }\n}\n");
            let facts = extract(Grammar::TypeScript, source.as_bytes());
            let project = Files(BTreeMap::from([(
                "a.ts".to_string(),
                (source.into_bytes(), Some(facts)),
            )]));
            lookup::CLASS_KEY_STEPS.set(0);
            let resolved = resolve_on(&project, NonZeroUsize::MIN);
            assert_eq!(
                resolved["a.ts"]
                    .edges
                    .iter()
                    .filter(|edge| edge.name.text == "load")
                    .count(),
                size
            );
            lookup::CLASS_KEY_STEPS.get()
        };
        let (small, large) = (count(32), count(64));
        eprintln!("computed class key steps: {small} at 32, {large} at 64");
        assert!(small > 0 && large <= 4 * small);
    }

    #[test]
    fn zexp_182_exp_cov_002_each_caller_records_the_lookups_of_a_computed_key() {
        use crate::edges::EdgeKind;

        let module = |source: &str| {
            (
                source.as_bytes().to_vec(),
                Some(extract(Grammar::TypeScript, source.as_bytes())),
            )
        };
        let base = "import { Keys } from './keys';\n\
                    export class Base { load() {} loads() {} [Keys.alternate]() {} }";
        let derived = "import { Base } from './base';\n\
                       export class Derived extends Base { run() { this.load(); this.load(); } }";
        let mut project = Files(BTreeMap::from([
            (
                "keys.ts".to_owned(),
                module("export const Keys = { alternate: 'loads' } as const;"),
            ),
            ("base.ts".to_owned(), module(base)),
            ("a.ts".to_owned(), module(derived)),
            (
                "b.ts".to_owned(),
                module(&derived.replace("Derived", "Another")),
            ),
        ]));
        let verify = |project: &Files, complete, assigned: bool| {
            let resolved = resolve_on(project, NonZeroUsize::new(2).unwrap());
            for path in ["a.ts", "b.ts"] {
                let file = &resolved[path];
                let calls: Vec<_> = file
                    .edges
                    .iter()
                    .filter(|edge| edge.kind == EdgeKind::Calls && edge.name.text == "load")
                    .collect();
                assert_eq!(calls.len(), 2, "{path}");
                for edge in calls {
                    match &edge.outcome {
                        Outcome::Exact { to } if complete => assert_eq!(to.path, "base.ts"),
                        Outcome::Dispatch {
                            to,
                            complete: claimed,
                            ..
                        } => {
                            assert_eq!(to.path, "base.ts");
                            assert_eq!(*claimed, complete);
                        }
                        outcome => panic!("{path}: {outcome:?}"),
                    }
                    let keys = [
                        Key::Name {
                            path: "base.ts".to_owned(),
                            name: "Keys".to_owned(),
                        },
                        Key::Name {
                            path: "keys.ts".to_owned(),
                            name: "Keys".to_owned(),
                        },
                        Key::Replaced("alternate".to_owned()),
                    ];
                    for key in keys
                        .into_iter()
                        .chain((!assigned).then_some(Key::Rewritten))
                    {
                        assert!(
                            file.lookups
                                .get(&key)
                                .is_some_and(|sites| sites.contains(&edge.name.at)),
                            "{path}: {key:?}"
                        );
                    }
                }
            }
        };
        verify(&project, true, false);
        let keys = project.0.get_mut("keys.ts").unwrap();
        *keys = module("export const Keys = { alternate: 'load' } as const;");
        verify(&project, false, false);
        let keys = project.0.get_mut("keys.ts").unwrap();
        *keys = module("export const Keys = { alternate: 'loads' } as const;");
        project.0.insert(
            "change.ts".to_owned(),
            module("import { Keys } from './keys';\nKeys.alternate = 'load';"),
        );
        verify(&project, false, true);
    }

    impl Project for Files {
        fn paths(&self) -> Vec<String> {
            let sources = self.0.iter().filter(|(_, (_, facts))| facts.is_some());
            sources.map(|(path, _)| path.clone()).collect()
        }

        fn facts(&self, path: &str) -> Option<&FileFacts> {
            self.0.get(path)?.1.as_ref()
        }

        fn config(&self, path: &str) -> Option<&[u8]> {
            Some(&self.0.get(path)?.0)
        }
    }

    /// ZEXP-164, ZEXP-165, EXP-ACC-002, EXP-COV-002. Only load is imported.
    /// Adding unrelated packages and patterns beside it must not increase
    /// the work of each lookup. Count probes, bytes reparsed and file keys
    /// after the shared tables have been built.
    #[test]
    fn exp_cov_002_imports_do_not_scan_unrelated_packages_or_entries() {
        use serde_json::json;
        let measure = |width| {
            let mut files = Files(BTreeMap::new());
            let mut package = json!({
                "name": "@scope/pkg", "main": "./load.ts",
                "exports": {"./*": "./*.ts"},
                "typesVersions": {"*": {"*": ["*.ts"]}}
            });
            let mut root = json!({"imports": {"#*": "./pkg/*.ts"}});
            let mut paths = json!({"alias/*": ["./pkg/*.ts"]});
            let source = b"export function load() {} export function loadLine() {}";
            let facts = extract(Grammar::TypeScript, source);
            for path in ["app.ts", "pkg/load.ts", "pkg/loadLine.ts"] {
                files
                    .0
                    .insert(path.into(), (source.to_vec(), Some(facts.clone())));
            }
            for i in 0..width {
                files.0.insert(
                    format!("other{i}/package.json"),
                    (
                        json!({"name": format!("other{i}")})
                            .to_string()
                            .into_bytes(),
                        None,
                    ),
                );
                files.0.insert(
                    format!("other{i}/index.ts"),
                    (source.to_vec(), Some(facts.clone())),
                );
                package["exports"][format!("./*{i}")] = json!("./loadLine.ts");
                package["typesVersions"][format!("={i}")] =
                    json!({format!("*{i}"): ["loadLine.ts"]});
                root["imports"][format!("#*{i}")] = json!("./pkg/loadLine.ts");
                paths[format!("alias/*{i}")] = json!(["./pkg/loadLine.ts"]);
            }
            for (path, json) in [
                ("package.json", root),
                ("pkg/package.json", package),
                (
                    "tsconfig.json",
                    json!({"compilerOptions": {"paths": paths}}),
                ),
            ] {
                files
                    .0
                    .insert(path.into(), (json.to_string().into_bytes(), None));
            }
            let tables = Tables::new(&files);
            let world = World::over(&tables);
            ["@scope/pkg/load", "#load", "alias/load", "./pkg"].map(|name| {
                config::PROBES.set(0);
                let mut trail = Trail::of_an_edge();
                let modules::Module::Found {
                    item: Item::File(file),
                    guessed: false,
                } = world.typescript_module(world.by_path["app.ts"], name, &mut trail)
                else {
                    panic!("{name}")
                };
                assert_eq!(world.files[file].path, "pkg/load.ts");
                assert!(trail.alternatives.is_empty());
                config::PROBES.get() + world.keys.take().len()
            })
        };
        let counts = [32, 64].map(measure);
        assert_eq!(counts[0], counts[1]);
    }

    /// EXP-COV-002, EXP-COV-003, ZEXP-116. Vary one dimension at a time:
    /// one export for many calls, then one call for many exports. Both the
    /// work and the number of candidates should roughly double.
    #[test]
    fn exp_cov_002_closed_calls_scale_with_sites_and_exports() {
        use crate::closed::STEPS;
        let measure = |calls, exports| {
            let caller = format!(
                "import * as all from './lib';\n{}",
                "all[key]();\n".repeat(calls)
            );
            let library: String = (0..exports)
                .map(|n| format!("export function load{n}() {{}}\n"))
                .collect();
            let files = Files(
                [("a.ts", caller), ("lib.ts", library)]
                    .into_iter()
                    .map(|(path, body)| {
                        let facts = extract(Grammar::TypeScript, body.as_bytes());
                        (path.to_owned(), (body.into_bytes(), Some(facts)))
                    })
                    .collect(),
            );
            let tables = Tables::new(&files);
            let world = World::over(&tables);
            let sites = &tables.files[0].facts.closed.calls;
            assert_eq!(sites.len(), calls);
            STEPS.set(0);
            for site in sites {
                assert_eq!(world.closed_call(0, site.at).unwrap().len(), exports);
            }
            STEPS.get() + world.keys.borrow().len()
        };
        let samples = [128, 256].map(|n| [measure(n, 1), measure(1, n)]);
        for (small, large) in samples[0].into_iter().zip(samples[1]) {
            assert!(small > 0 && large * 2 <= small * 5, "{samples:?}");
        }
    }

    /// How a module passes `f` on from the modules named.
    type Link = fn(&[String]) -> String;

    fn each(next: &[String], line: impl Fn(&String) -> String) -> String {
        next.iter().map(line).collect()
    }

    const LINKS: [(&str, &str, Link, &str); 4] = [
        (
            "Rust, by name",
            "rs",
            |next| each(next, |n| format!("#[cfg({n})]\npub use crate::{n}::f;\n")),
            "pub fn f() {}\n",
        ),
        (
            "TypeScript, by name",
            "ts",
            |next| each(next, |n| format!("export {{ f }} from \"./{n}\";\n")),
            "export function f() {}\n",
        ),
        (
            "TypeScript, all",
            "ts",
            |next| each(next, |n| format!("export * from \"./{n}\";\n")),
            "export function f() {}\n",
        ),
        (
            "Python, by name",
            "py",
            |next| {
                each(next, |n| {
                    format!("try:\n    from .{n} import f\nexcept ImportError:\n    pass\n")
                })
            },
            "def f():\n    pass\n",
        ),
    ];

    /// `links` steps from `a0` to `last`, which declares `f`. With `ways` of 2, each step has
    /// two modules, and both name both of the next.
    fn chain(extension: &str, link: Link, last: &str, links: usize, ways: usize) -> Files {
        let named = |i: usize| match i == links {
            true => vec!["last".to_string()],
            false => ["a", "b"][..ways]
                .iter()
                .map(|w| format!("{w}{i}"))
                .collect(),
        };
        let mut files = vec![("last".to_string(), last.to_string())];
        for i in 0..links {
            let source = link(&named(i + 1));
            files.extend(named(i).into_iter().map(|name| (name, source.clone())));
        }
        if extension == "rs" {
            let modules = files.iter().map(|(name, _)| format!("pub mod {name};\n"));
            files.push(("lib".to_string(), modules.collect()));
        } else if extension == "py" {
            files.push(("__init__".to_string(), String::new()));
        }
        let mut all = BTreeMap::new();
        let manifest = b"[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
        all.insert("Cargo.toml".to_string(), (manifest.to_vec(), None));
        for (name, source) in files {
            let path = format!("src/{name}.{extension}");
            let facts = extract(Grammar::from_path(&path).unwrap(), source.as_bytes());
            all.insert(path, (source.into_bytes(), Some(facts)));
        }
        Files(all)
    }

    /// The keys kept for the lookup of `f` in the first module, and behind all answers it left.
    fn kept(project: &Files, extension: &str) -> usize {
        let tables = Tables::new(project);
        let world = World::over(&tables);
        let first = world.by_path[&format!("src/a0.{extension}")];
        let trail = &mut Trail::of_an_edge();
        let found = world.member(Item::File(first), "f", lookup::Want::Value, trail);
        let last = world.by_path[&format!("src/last.{extension}")];
        // A Python import that may fail leaves open whether the name is bound, beside the symbol.
        let Found::Items(mut found) = found else {
            panic!("nothing found")
        };
        found.retain(|item| *item != Item::Open);
        assert!(matches!(found[..], [Item::Def(f, _)] if f == last));
        let answers = world.memo.borrow();
        let behind = answers.values().map(|entry| entry.keys.len());
        behind.sum::<usize>() + world.keys.borrow().len()
    }

    /// Twice the links are four times the keys at most: each answer keeps those of all behind
    /// it. If one kept them twice, 8 links would have 16 times as many as 4. The chains are this short
    /// so that a failure does not take all the memory.
    #[test]
    fn exp_cov_002_what_a_chain_of_re_exports_keeps_does_not_double_with_each_link() {
        let mut doubled = Vec::new();
        for (what, extension, link, last) in LINKS {
            for ways in [1, 2] {
                let of = |links| kept(&chain(extension, link, last, links, ways), extension);
                let (four, eight) = (of(4), of(8));
                if eight > 5 * four {
                    doubled.push(format!("{what}, {ways} ways: {four} keys, then {eight}"));
                }
            }
        }
        assert!(doubled.is_empty(), "{doubled:#?}");
        // Far beyond the limit of a lookup.
        for (what, extension, link, last) in LINKS {
            for ways in [1, 2] {
                let long = resolve(&chain(extension, link, last, 200, ways));
                assert!(long.len() > 200 * ways, "{what}, {ways} ways");
            }
        }
    }

    /// A name that a rename leads to only by the shorter of two ways round a ring of `*` imports.
    /// The longer way is gone first, and reaches `t` with too few renames left to end. `t` is
    /// asked again by the short way, so it may not count as asked for good (ZEXP-137).
    #[test]
    fn exp_cov_002_a_file_that_had_too_few_renames_left_is_asked_again() {
        let mut files = vec![
            (
                "m".to_string(),
                "from l1 import *\nfrom t import *\n".to_string(),
            ),
            ("t".to_string(), "from r1 import a as name\n".to_string()),
            ("r1".to_string(), "from r2 import b as a\n".to_string()),
            // The ring is closed here.
            (
                "r2".to_string(),
                "from m import *\nfrom importlib import import_module as b\n".to_string(),
            ),
        ];
        for i in 1..6 {
            files.push((format!("l{i}"), format!("from l{} import *\n", i + 1)));
        }
        files.push(("l6".to_string(), "from t import *\n".to_string()));
        let files = files.into_iter().map(|(name, source)| {
            let path = format!("{name}.py");
            let facts = extract(Grammar::from_path(&path).unwrap(), source.as_bytes());
            (path, (source.into_bytes(), Some(facts)))
        });
        let project = Files(files.collect());
        let tables = Tables::new(&project);
        let world = World::over(&tables);
        let ask = |path: &str, depth| world.imported_name(world.by_path[path], 0, "name", depth);
        let want = Some("importlib.import_module".to_string());
        assert_eq!(ask("m.py", 0), want);
        // The long way alone ends short.
        assert_eq!(ask("l1.py", 1), None);
    }

    /// The same for the order of Python classes, where every class has both of the next two.
    #[test]
    fn exp_cov_002_what_the_order_of_classes_keeps_does_not_double_with_each_step() {
        let of = |steps: usize| {
            let mut source = format!("class A{steps}:\n    pass\nclass B{steps}:\n    pass\n");
            for i in (0..steps).rev() {
                for class in ["A", "B"] {
                    let next = i + 1;
                    source += &format!("class {class}{i}(A{next}, B{next}):\n    pass\n");
                }
            }
            let facts = extract(Grammar::from_path("a.py").unwrap(), source.as_bytes());
            let first = facts.definitions.iter().position(|d| d.name.text == "A0");
            let file = (source.into_bytes(), Some(facts));
            let project = Files(BTreeMap::from([("a.py".to_string(), file)]));
            let tables = Tables::new(&project);
            let world = World::over(&tables);
            let order = world.order(Item::Def(0, first.unwrap()), &mut Trail::of_an_edge());
            // The class itself and both of each step.
            assert_eq!(order.unwrap().len(), 1 + 2 * steps);
            let orders = world.orders.borrow();
            let behind = orders.values().map(|(_, keys, _)| keys.len());
            behind.sum::<usize>() + world.keys.borrow().len()
        };
        let (four, eight) = (of(4), of(8));
        assert!(eight <= 5 * four, "{four} keys, then {eight}");
    }
}
