//! Takes facts from the bytes of one file with Tree-sitter, one walker per language.
//!
//! Nothing here opens a file or runs anything from the source (EXP-PRIV-001). Broken or hostile
//! input gives fewer facts and says so in [`Gaps`] (EXP-COV-002).

mod python;
mod python_bindings;
mod rust;
mod typescript;

use std::collections::HashSet;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};

use tree_sitter::{Node, ParseOptions, Parser, Tree};

use crate::evidence::Producer;
use crate::facts::{
    Binding, Declaration, Definition, DefinitionId, FileFacts, Gaps, Holds, Import, Language,
    Lines, ModuleUses, Position, Qualifier, Scope, ScopeId, ScopeKind, Site, SiteKind, SymbolKind,
    Token,
};
use crate::written::{self, Filed};

/// How deep the walkers follow the parse tree. Parts below this are counted and left out.
const MAX_DEPTH: u32 = 1000;

/// The walkers recurse, and a debug build needs up to 17 KiB a level: it adds up what each branch of
/// a walker keeps, so every new form costs a little. A main thread on Windows has 1 MiB, so they
/// run on a thread with a stack that holds [`MAX_DEPTH`] levels twice, which a test measures. Only
/// what is used of it takes memory.
const WALKER_STACK: usize = 40 << 20;

/// The grammar that reads a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grammar {
    Rust,
    TypeScript,
    Tsx,
    Python,
}

impl Grammar {
    /// A file that describes values and emits no JavaScript of its own.
    pub fn is_typescript_declaration_file(path: &str) -> bool {
        [".d.ts", ".d.mts", ".d.cts"]
            .iter()
            .any(|end| path.ends_with(end))
    }

    /// The grammar for a path, by its extension, or `None` if no grammar reads it.
    pub fn from_path(path: &str) -> Option<Grammar> {
        match path.rsplit_once('.')?.1 {
            "rs" => Some(Grammar::Rust),
            "ts" | "mts" | "cts" => Some(Grammar::TypeScript),
            "tsx" => Some(Grammar::Tsx),
            "py" | "pyi" => Some(Grammar::Python),
            _ => None,
        }
    }

    pub fn language(self) -> Language {
        match self {
            Grammar::Rust => Language::Rust,
            Grammar::TypeScript | Grammar::Tsx => Language::TypeScript,
            Grammar::Python => Language::Python,
        }
    }

    /// The grammar's name and version, for the evidence that rests on its facts.
    pub fn producer(self) -> Producer {
        let (name, version) = match self {
            Grammar::Rust => ("tree-sitter-rust", "0.24.2"),
            Grammar::TypeScript | Grammar::Tsx => ("tree-sitter-typescript", "0.23.2"),
            Grammar::Python => ("tree-sitter-python", "0.25.0"),
        };
        Producer {
            name: name.into(),
            version: version.into(),
        }
    }

    pub(crate) fn parser(self) -> Parser {
        let grammar = match self {
            Grammar::Rust => tree_sitter_rust::LANGUAGE,
            Grammar::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Grammar::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
            Grammar::Python => tree_sitter_python::LANGUAGE,
        };
        let mut parser = Parser::new();
        parser
            .set_language(&grammar.into())
            .expect("the pinned grammar fits the pinned parser");
        parser
    }
}

/// The facts of one file. The same bytes always give the same facts.
pub fn extract(grammar: Grammar, source: &[u8]) -> FileFacts {
    on_walker_thread(|| on_this_thread(grammar, source, None))
        .expect("extraction without a limit returns facts")
}

/// [`extract`] for many files, in their order, on one thread. Starting a thread for each file
/// costs seconds on a large repository.
pub fn extract_all(files: &[(Grammar, &[u8])]) -> Vec<FileFacts> {
    on_walker_thread(|| {
        let one = |(grammar, source): &(Grammar, &[u8])| on_this_thread(*grammar, source, None);
        let facts: Option<Vec<_>> = files.iter().map(one).collect();
        facts.expect("extraction without a limit returns facts")
    })
}

/// [`extract_all`], with what each file writes where, from the same trees. It asks `keep_going`
/// before each file, during its parse and along the way, and gives nothing at all once that says
/// no.
pub fn extract_filed_while(
    files: &[(Grammar, &[u8])],
    keep_going: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<(FileFacts, Filed)>> {
    on_walker_thread(|| {
        let both = |(grammar, source): &(Grammar, &[u8])| {
            let tree = parse(*grammar, source, Some(keep_going))?;
            let facts = facts_of(*grammar, source, &tree, Some(keep_going))?;
            let filed = written::filed(*grammar, source, &tree, &facts);
            keep_going().then_some((facts, filed))
        };
        files.iter().map(both).collect()
    })
}

fn on_walker_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|threads| {
        std::thread::Builder::new()
            .stack_size(WALKER_STACK)
            .spawn_scoped(threads, work)
            .expect("a thread can be started")
            .join()
            .expect("extraction does not panic")
    })
}

static PARSES: AtomicU64 = AtomicU64::new(0);

/// How often this process has run a parser over the bytes of a file. Tests of what an update or a
/// question costs read it, each in a process of its own.
pub fn parses() -> u64 {
    PARSES.load(Ordering::Relaxed)
}

pub(crate) fn count_parse() {
    PARSES.fetch_add(1, Ordering::Relaxed);
}

fn parse(
    grammar: Grammar,
    source: &[u8],
    keep_going: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<Tree> {
    let checkpoint = || keep_going.is_none_or(|check| check()).then_some(());
    checkpoint()?;
    count_parse();
    let mut parser = grammar.parser();
    let tree = match keep_going {
        Some(check) => {
            let mut progress = |_: &tree_sitter::ParseState| {
                if check() {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            };
            let options = ParseOptions::new().progress_callback(&mut progress);
            parser.parse_with_options(
                &mut |offset, _| source.get(offset..).unwrap_or_default(),
                None,
                Some(options),
            )
        }
        None => parser.parse(source, None),
    };
    // Without a check to stop it, a parser with a language returns a tree.
    checkpoint().and(tree)
}

fn on_this_thread(
    grammar: Grammar,
    source: &[u8],
    keep_going: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<FileFacts> {
    let tree = parse(grammar, source, keep_going)?;
    facts_of(grammar, source, &tree, keep_going)
}

fn facts_of(
    grammar: Grammar,
    source: &[u8],
    tree: &Tree,
    keep_going: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<FileFacts> {
    let checkpoint = || keep_going.is_none_or(|check| check()).then_some(());
    let newlines = source.iter().filter(|&&b| b == b'\n').count();
    let unfinished = usize::from(source.last().is_some_and(|&b| b != b'\n'));
    let mut b = Builder {
        src: source,
        qualified: HashMap::new(),
        object: None,
        walrus: None,
        elsewhere: HashSet::new(),
        bare: Vec::new(),
        is_static: false,
        full_type: None,
        key_arguments: None,
        own_this: HashSet::new(),
        is_class_method: false,
        class_methods: HashSet::new(),
        made_class_methods: HashSet::new(),
        globals: HashSet::new(),
        annotated: HashSet::new(),
        assigned: Vec::new(),
        assigned_on: Vec::new(),
        accessors: HashMap::new(),
        metadata_classes: HashSet::new(),
        merges: HashMap::new(),
        merged_into: None,
        signatures: Vec::new(),
        accessor: None,
        decorator: None,
        facts: FileFacts {
            language: grammar.language(),
            lines: (newlines + unfinished).max(1) as u32,
            definitions: Vec::new(),
            scopes: vec![new_scope(None, ScopeKind::Module)],
            sites: Vec::new(),
            subscripted_bases: BTreeSet::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            assigned_members: BTreeSet::new(),
            modules: Box::default(),
            computed: Box::default(),
            closed: Box::default(),
            replaced_properties: BTreeSet::new(),
            patched_members: BTreeSet::new(),
            rewritten: BTreeSet::new(),
            replaced_modules: BTreeSet::new(),
            key_arguments: Vec::new(),
            rebound: Vec::new(),
            dataclasses: Vec::new(),
            metadata_types: BTreeSet::new(),
            gaps: Gaps {
                parse_errors: count_errors(tree),
                ..Gaps::default()
            },
        },
    };
    let root = tree.root_node();
    match grammar {
        Grammar::Rust => {
            rust::walk(&mut b, root, 0, 0);
            rust::settle(&mut b);
        }
        Grammar::TypeScript | Grammar::Tsx => typescript::walk(&mut b, root, 0, 0),
        Grammar::Python => python::walk(&mut b, root, 0, 0),
    }
    checkpoint()?;
    b.settle_assignments();
    checkpoint()?;
    let (mut modules, imported, own_names) =
        crate::passed_on::modules(root, b.facts.language, source);
    checkpoint()?;
    b.facts.computed = Box::new(crate::computed::members(root, b.facts.language, source));
    if b.facts.language == Language::TypeScript {
        b.facts.closed = Box::new(crate::closed::closed(root, source));
    }
    checkpoint()?;
    b.settle_properties();
    drop_nameless(&mut b.facts);
    for (at, own) in own_names {
        checkpoint()?;
        if is_free(&b.facts, at, &own.name) {
            own.count(at, &mut modules);
        }
    }
    modules.computed_loads.sort();
    modules.computed_loads.dedup();
    b.facts.key_arguments.sort();
    let mut modules = written_at_uses(&b.facts, modules);
    modules.whole.extend(imported);
    b.facts.modules = Box::new(modules);
    checkpoint()?;
    if grammar == Grammar::Python {
        python_bindings::record(&mut b.facts, source, root);
    }
    checkpoint()?;
    Some(b.facts)
}

/// Whether nothing in the file binds the name that is used at this place. A place without a site
/// binds it itself.
fn is_free(facts: &FileFacts, at: Position, name: &str) -> bool {
    let site = facts.sites.iter().find(|site| site.name.at == at);
    let Some(site) = site else {
        return !facts.scopes.iter().any(|s| s.names.contains_key(name));
    };
    let mut scope = Some(site.scope);
    while let Some(id) = scope {
        if facts.scopes[id].names.contains_key(name) {
            return false;
        }
        scope = facts.scopes[id].parent;
    }
    true
}

/// Keeps the places of `whole` where an edge to a module can stand. The rest would only make the
/// stored facts larger.
fn written_at_uses(facts: &FileFacts, mut modules: ModuleUses) -> ModuleUses {
    // What a bare name can stand for a module by: an import or a namespace of the file, and any
    // name if the file has a star import.
    let has_star = facts.imports.iter().any(|i| i.local_name.is_none());
    let imported = facts.imports.iter().filter_map(|i| i.local_name.as_ref());
    let namespaces = facts.definitions.iter();
    let namespaces = namespaces.filter(|d| d.kind == SymbolKind::Module);
    let bound: HashSet<&str> = imported
        .chain(namespaces.map(|d| &d.name))
        .map(|name| name.text.as_str())
        .collect();
    let sites = facts.sites.iter().filter(|site| {
        let is_bare = site.qualifier == Qualifier::None;
        // A module cannot be called.
        site.kind != SiteKind::Call
            && (!is_bare || has_star || bound.contains(site.name.text.as_str()))
    });
    let sites = sites.map(|s| s.name.at);
    let exports = facts.exports.iter().map(|e| e.local.at);
    let loads = modules.required.iter().map(|r| r.at);
    let uses = sites.chain(exports).chain(loads);
    modules.whole = uses.filter(|at| modules.whole.contains(at)).collect();
    modules
}

/// Error recovery can invent a name that has no text. Nothing can mean it, and a definition of
/// it would pass for the file's own module. The builder records no binding, site or import of
/// one; this takes out its definitions. The parse error that made it is still counted
/// (EXP-COV-002).
fn drop_nameless(facts: &mut FileFacts) {
    // The new id of each definition that stays.
    let mut kept = 0;
    let ids: Vec<Option<DefinitionId>> = facts
        .definitions
        .iter()
        .map(|d| {
            (!d.name.text.is_empty()).then(|| {
                kept += 1;
                kept - 1
            })
        })
        .collect();
    facts.definitions.retain(|d| !d.name.text.is_empty());
    facts
        .exports
        .retain(|e| !e.exported.text.is_empty() && !e.local.text.is_empty());
    for scope in &mut facts.scopes {
        scope.definition = scope.definition.and_then(|d| ids[d]);
        scope.type_name.take_if(|t| t.is_empty());
        scope.bases.retain(|t| !t.is_empty());
        for bound in scope.names.values_mut() {
            bound.retain_mut(|binding| match binding {
                // `export default` can point to a definition that goes.
                Binding::Definition(d) => ids[*d].map(|id| *d = id).is_some(),
                Binding::Local { written_type, .. } => {
                    written_type.take_if(|t| t.is_empty());
                    true
                }
                Binding::Import(_) => true,
            });
        }
        scope.names.retain(|_, bound| !bound.is_empty());
    }
}

/// Whether the value is a function written in place.
fn is_function(value: Node) -> bool {
    matches!(
        value.kind(),
        "closure_expression"
            | "arrow_function"
            | "function_expression"
            | "generator_function"
            | "lambda"
    )
}

fn count_errors(tree: &Tree) -> u32 {
    let mut n = 0;
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            n += 1;
        }
        if node.has_error() {
            stack.extend(all_children(node));
        }
    }
    n
}

fn new_scope(parent: Option<ScopeId>, kind: ScopeKind) -> Scope {
    Scope {
        kind,
        parent,
        definition: None,
        type_name: None,
        bases: Vec::new(),
        unknown_bases: Vec::new(),
        computed_class_members: Vec::new(),
        base_at: None,
        names: BTreeMap::new(),
        reassigned: BTreeSet::new(),
        is_static: false,
    }
}

fn all_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

/// The named children. Walkers go over this list to look at siblings, because asking a node for
/// its sibling or parent costs time in proportion to the file.
fn children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn line_of(node: Node) -> u32 {
    node.start_position().row as u32 + 1
}

struct Builder<'a> {
    src: &'a [u8],
    /// How many definitions have had each qualified name, for the `~2` suffix.
    qualified: HashMap<String, u32>,
    /// The variable whose object literal is being read, for its methods' names.
    object: Option<String>,
    /// Where Python's `:=` binds while a comprehension is being read.
    walrus: Option<ScopeId>,
    /// Names that a Python `global` or `nonlocal` keeps out of a function's scope.
    elsewhere: HashSet<(ScopeId, String)>,
    /// Those of them that are declared `global`.
    globals: HashSet<(ScopeId, String)>,
    /// The only decorator of the Python class that comes next: its text, its place, and whether
    /// it would write an `__init__` if it is `dataclass`.
    decorator: Option<(String, Position, bool)>,
    /// Bare names in Rust patterns that cannot fail, to judge when the whole file is read.
    /// The last number is the place of the binding among those of its name.
    bare: Vec<(ScopeId, Token, usize)>,
    /// The full type of the Rust locals that are about to be bound, if it has arguments.
    full_type: Option<String>,
    /// The arguments of the type of the object literal that is about to be read.
    key_arguments: Option<String>,
    /// Set while a Python function that is a `staticmethod` is about to be read.
    is_static: bool,
    /// Function scopes of TypeScript that have a `this` of their own, as all but arrows do
    /// outside a class body.
    own_this: HashSet<ScopeId>,
    /// Set while a Python function that is a `classmethod` is about to be read.
    is_class_method: bool,
    /// Python functions that get the class, whatever they call it.
    class_methods: HashSet<ScopeId>,
    /// Python names that `classmethod(name)` was called with, and where.
    made_class_methods: HashSet<(ScopeId, String)>,
    /// Locals whose type is written beside their name, so that no assignment changes it.
    annotated: HashSet<(ScopeId, String)>,
    /// Assignments to a name that may be a local: where, and what the new value holds. They
    /// are applied when every declaration has been read.
    assigned: Vec<(ScopeId, String, Holds)>,
    /// Members that Python code assigns: the scope, the name of the object and the member.
    assigned_on: Vec<(ScopeId, String, String)>,
    /// The properties of TypeScript types that have an accessor so far: the scope of the
    /// members, whether it is static, and the name.
    accessors: HashMap<(ScopeId, bool, String), DefinitionId>,
    /// Class nodes already visited inside a decorated TypeScript annotation.
    metadata_classes: HashSet<usize>,
    /// The TypeScript declarations that merge, by the id of the node: their symbol, and whether
    /// it stands there.
    merges: HashMap<usize, (DefinitionId, bool)>,
    /// The symbol of the last declaration that merged.
    merged_into: Option<DefinitionId>,
    /// The overload signatures of the definition that is about to be read.
    signatures: Vec<Declaration>,
    /// Set while a Python function that is an accessor of a property is about to be read.
    accessor: Option<python::Accessor>,
    facts: FileFacts,
}

impl Builder<'_> {
    /// The node's text with LF line ends, so that a CRLF copy of a file gives the same facts.
    fn text(&self, node: Node) -> String {
        let text = String::from_utf8_lossy(&self.src[node.byte_range()]);
        match text.contains('\r') {
            true => text.replace("\r\n", "\n"),
            false => text.into_owned(),
        }
    }

    fn position(node: Node) -> Position {
        Position {
            line: line_of(node),
            column: node.start_position().column as u32 + 1,
        }
    }

    fn token(&self, node: Node) -> Token {
        Token {
            text: self.text(node),
            at: Self::position(node),
        }
    }

    fn scope(&mut self, parent: ScopeId, kind: ScopeKind) -> ScopeId {
        self.facts.scopes.push(new_scope(Some(parent), kind));
        self.facts.scopes.len() - 1
    }

    /// The name of `name` declared in `scope`, with its containers, as in the label IDs.
    fn qualify(&mut self, scope: ScopeId, name: &str) -> String {
        let mut parts = vec![name.to_string()];
        parts.extend(self.object.take().filter(|o| !o.is_empty()));
        let mut at = Some(scope);
        while let Some(s) = at {
            let scope = &self.facts.scopes[s];
            // A container without a name adds nothing: it will not be there.
            let named = |d: &DefinitionId| !self.facts.definitions[*d].name.text.is_empty();
            if let Some(d) = scope.definition.filter(named) {
                // This already carries the containers above it.
                parts.push(self.facts.definitions[d].qualified_name.clone());
                break;
            }
            if let Some(ty) = scope.type_name.as_ref().filter(|t| !t.is_empty()) {
                parts.push(match scope.bases.first().filter(|of| !of.is_empty()) {
                    Some(of) => format!("<{ty} as {of}>"),
                    None => ty.clone(),
                });
            }
            at = scope.parent;
        }
        parts.reverse();
        let base = parts.join(".");
        let seen = self.qualified.entry(base.clone()).or_default();
        *seen += 1;
        match *seen {
            1 => base,
            n => format!("{base}~{n}"),
        }
    }

    /// Records a definition of `name` in `scope` that runs from line `first` to the end of `whole`.
    /// It does not bind the name: see [`Self::define`].
    fn declare(
        &mut self,
        kind: SymbolKind,
        name: Node,
        first: u32,
        whole: Node,
        scope: ScopeId,
    ) -> DefinitionId {
        let extent = Self::declaration(name, first, whole).extent;
        let name = self.token(name);
        let qualified_name = self.qualify(scope, &name.text);
        let declarations = std::mem::take(&mut self.signatures);
        self.facts.definitions.push(Definition {
            kind,
            property: false,
            is_static: false,
            extent,
            name,
            qualified_name,
            scope,
            body: None,
            merged: Vec::new(),
            declarations,
        });
        self.facts.definitions.len() - 1
    }

    /// The place of `name` in `whole`, which runs from line `first`.
    fn declaration(name: Node, first: u32, whole: Node) -> Declaration {
        let at = Self::position(name);
        let end = whole.end_position();
        // A node that ends at the start of a line does not reach into it.
        let last = (end.row as u32 + u32::from(end.column > 0)).max(at.line);
        let extent = Lines { first, last };
        Declaration { at, extent }
    }

    /// Adds another accessor to the property `def`, and gives it its own function scope. The
    /// property's lines reach to its end if it follows directly: only blank lines, comments and
    /// decorators stand between them.
    fn accessor(&mut self, def: DefinitionId, name: Node, first: u32, whole: Node) -> ScopeId {
        let more = Self::declaration(name, first, whole);
        let scope = self.facts.definitions[def].scope;
        let decorated = whole
            .parent()
            .filter(|p| p.kind() == "decorated_definition");
        let mut before = decorated.unwrap_or(whole).prev_named_sibling();
        while let Some(node) = before.filter(|n| matches!(n.kind(), "comment" | "decorator")) {
            before = node.prev_named_sibling();
        }
        let property = &mut self.facts.definitions[def];
        if before.is_some_and(|n| n.end_position().row as u32 + 1 == property.extent.last) {
            property.extent.last = more.extent.last;
        }
        property.declarations.push(more);
        let inner = self.scope(scope, ScopeKind::Function);
        self.facts.scopes[inner].definition = Some(def);
        inner
    }

    /// [`Self::declare`], and the name means this definition in `scope`.
    fn define(
        &mut self,
        kind: SymbolKind,
        name: Node,
        first: u32,
        whole: Node,
        scope: ScopeId,
    ) -> DefinitionId {
        let id = self.declare(kind, name, first, whole, scope);
        let text = self.text(name);
        self.bind_name(scope, text, Binding::Definition(id));
        id
    }

    /// [`Self::define`] for a declaration that may merge with others. Also says whether its
    /// symbol stands here.
    fn define_or_merge(
        &mut self,
        kind: SymbolKind,
        name: Node,
        first: u32,
        whole: Node,
        scope: ScopeId,
    ) -> (DefinitionId, bool) {
        let Some(&(def, stands_here)) = self.merges.get(&whole.id()) else {
            return (self.define(kind, name, first, whole, scope), true);
        };
        let place = Self::declaration(name, first, whole);
        let signatures = std::mem::take(&mut self.signatures);
        let definition = &mut self.facts.definitions[def];
        definition.declarations.extend(signatures);
        match stands_here {
            true => definition.extent = place.extent,
            false => definition.declarations.push(place),
        }
        self.merged_into = Some(def);
        (def, stands_here)
    }

    /// The scope for the members of a declaration that [`Self::define_or_merge`] read.
    fn member_scope(&mut self, of: (DefinitionId, bool), kind: ScopeKind) -> ScopeId {
        let (def, stands_here) = of;
        if stands_here {
            return self.body(def, kind);
        }
        let scope = self.scope(self.facts.definitions[def].scope, kind);
        self.facts.scopes[scope].definition = Some(def);
        self.facts.definitions[def].merged.push(scope);
        scope
    }

    fn bind_name(&mut self, scope: ScopeId, name: String, binding: Binding) {
        if name.is_empty() {
            return;
        }
        self.facts.scopes[scope]
            .names
            .entry(name)
            .or_default()
            .push(binding);
    }

    /// Gives definition `def` its own member scope.
    fn body(&mut self, def: DefinitionId, kind: ScopeKind) -> ScopeId {
        let scope = self.scope(self.facts.definitions[def].scope, kind);
        self.facts.scopes[scope].definition = Some(def);
        self.facts.definitions[def].body = Some(scope);
        scope
    }

    fn local(&mut self, scope: ScopeId, name: Node, written_type: Option<String>) {
        self.local_from(scope, name, written_type, None, None);
    }

    fn local_from(
        &mut self,
        scope: ScopeId,
        name: Node,
        written_type: Option<String>,
        from: Option<Position>,
        or_constant: Option<Position>,
    ) {
        let text = self.text(name);
        if self.elsewhere.contains(&(scope, text.clone())) {
            // `nonlocal x` and then `x = ..` changes what an outer function's `x` is. What
            // `global x` binds is in `FileFacts::rebound`.
            let global = self.globals.contains(&(scope, text.clone()));
            if !global {
                self.facts.assigned_members.insert(text.clone());
            }
            self.assigned.push((scope, text, Holds::Unknown));
            // The write is a use of that name.
            let q = match global {
                true => Qualifier::Global { write: true },
                false => Qualifier::Write,
            };
            self.site(SiteKind::Reference, name, q, scope);
        } else {
            let full_type = written_type.as_ref().and(self.full_type.clone());
            let binding = Binding::Local {
                name_at: self.token(name).at,
                written_type,
                full_type,
                from,
                or_constant,
                holds: Holds::Unknown,
            };
            self.bind_name(scope, text, binding);
        }
    }

    /// A local that is assigned again keeps no type that a constructor gave it, and a function
    /// only if every value is one written in place. A Rust local cannot change its type, and a
    /// written type stays.
    fn settle_assignments(&mut self) {
        let rust = self.facts.language == Language::Rust;
        for (scope, name, holds) in std::mem::take(&mut self.assigned) {
            let mut at = Some(scope);
            while let Some(s) = at {
                at = self.facts.scopes[s].parent;
                let written = self.annotated.contains(&(s, name.clone()));
                let Some(bound) = self.facts.scopes[s].names.get_mut(&name) else {
                    continue;
                };
                for binding in bound {
                    if let Binding::Local {
                        written_type,
                        holds: of,
                        ..
                    } = binding
                    {
                        if !rust && !written {
                            *written_type = None;
                        }
                        // What these two hold says what they are, not what was given to them.
                        let kept = matches!(*of, Holds::Type | Holds::Property);
                        if !(kept || *of == Holds::Function && holds == Holds::Function) {
                            *of = Holds::Unknown;
                        }
                    }
                }
                break;
            }
        }
    }

    /// Decides which Python assignments on a named object replace a property, when every
    /// binding is known: those on a class or on what may be one. On an instance they run the
    /// setter, or fail if there is none.
    fn settle_properties(&mut self) {
        for (scope, object, member) in std::mem::take(&mut self.assigned_on) {
            let scopes = &self.facts.scopes;
            let mut around = std::iter::successors(Some(scope), |s| scopes[*s].parent);
            // `global` passes over what the functions around it bind.
            let known = around
                .find(|s| {
                    scopes[*s].names.contains_key(&object)
                        || self.globals.contains(&(*s, object.clone()))
                })
                .filter(|s| !self.globals.contains(&(*s, object.clone())));
            let bound = known.map(|s| scopes[s].names[&object].as_slice());
            // The parameter that a method gets its object in has no type, and nothing else may
            // bind the name.
            let own = object == "self" && known.is_some_and(|s| self.gets_object(s));
            let is_instance = |b: &Binding| match b {
                Binding::Local { written_type, .. } => match written_type {
                    Some(ty) => python::is_class_name(ty),
                    None => own && bound.is_some_and(|bound| bound.len() == 1),
                },
                _ => false,
            };
            if !bound.is_some_and(|bound| bound.iter().all(is_instance)) {
                self.facts.replaced_properties.insert(member);
            }
        }
    }

    /// Whether `scope` is that of a Python method that is called with an object, and not with
    /// the class or with neither.
    fn gets_object(&self, scope: ScopeId) -> bool {
        let here = &self.facts.scopes[scope];
        let method = here.definition.map(|d| &self.facts.definitions[d]);
        method.is_some_and(|method| {
            let name = method.name.text.as_str();
            let made = (method.scope, name.to_string());
            here.kind == ScopeKind::Function
                && method.kind == SymbolKind::Method
                && !self.own_this.contains(&scope)
                && !self.class_methods.contains(&scope)
                && !self.made_class_methods.contains(&made)
                && !matches!(name, "__new__" | "__init_subclass__" | "__class_getitem__")
        })
    }

    /// The innermost type body around `scope`.
    fn type_around(&self, scope: ScopeId) -> Option<ScopeId> {
        let mut at = Some(scope);
        while let Some(s) = at.filter(|s| self.facts.scopes[*s].kind != ScopeKind::Type) {
            at = self.facts.scopes[s].parent;
        }
        at
    }

    /// Something in `scope` assigns `member`: with `own`, on the object of the method that
    /// it is in, and otherwise on some other object.
    fn assigns_member(&mut self, scope: ScopeId, member: String, own: bool) {
        match own {
            true => self.replaces(scope, member),
            false => {
                self.facts.assigned_members.insert(member);
            }
        }
    }

    /// A method assigns `member` on its own object, somewhere in `scope`. Where no type is
    /// around it, the object may be anything.
    fn replaces(&mut self, scope: ScopeId, member: String) {
        match self.type_around(scope) {
            Some(ty) => _ = self.facts.scopes[ty].reassigned.insert(member),
            None => _ = self.facts.assigned_members.insert(member),
        }
    }

    /// Records what the local that was just bound as `name` is given.
    fn holds(&mut self, scope: ScopeId, name: Node, value: Node) {
        let holds = match value.kind() {
            "identifier" => Holds::Name(self.text(value)),
            _ if is_function(value) => Holds::Function,
            _ => return,
        };
        let text = self.text(name);
        let bound = self.facts.scopes[scope].names.get_mut(&text);
        if let Some(Binding::Local { holds: of, .. }) = bound.and_then(|b| b.last_mut()) {
            *of = holds;
        }
    }

    fn site(&mut self, kind: SiteKind, name: Node, mut qualifier: Qualifier, scope: ScopeId) {
        let name = self.token(name);
        if name.text.is_empty() {
            return;
        }
        if qualifier == Qualifier::None && self.globals.contains(&(scope, name.text.clone())) {
            qualifier = Qualifier::Global { write: false };
        }
        self.facts.sites.push(Site {
            kind,
            name,
            qualifier,
            scope,
        });
    }

    /// `at` is where the imported path starts. `member` and `local_name` are the tokens that
    /// name them.
    fn import(
        &mut self,
        at: Node,
        module: String,
        member: Option<Token>,
        local_name: Option<Token>,
        scope: ScopeId,
        re_export: bool,
    ) {
        if member.as_ref().is_some_and(|m| m.text.is_empty()) {
            return;
        }
        let local_name = local_name.filter(|n| !n.text.is_empty());
        let id = self.facts.imports.len();
        if let Some(name) = &local_name {
            self.bind_name(scope, name.text.clone(), Binding::Import(id));
        }
        self.facts.imports.push(Import {
            at: Self::position(at),
            module,
            member,
            local_name,
            scope,
            re_export,
            reads: false,
        });
    }

    /// `const { member: local } = ns`, where `ns` is the module `module`.
    fn destructured(
        &mut self,
        at: Node,
        module: String,
        member: Node,
        local: Node,
        scope: ScopeId,
    ) {
        let (member, local) = (self.token(member), self.token(local));
        let id = self.facts.imports.len();
        self.import(at, module, Some(member), Some(local), scope, false);
        if let Some(import) = self.facts.imports.get_mut(id) {
            import.reads = true;
        }
    }

    /// Says what the local that `name` has just bound in `scope` holds.
    fn local_holds(&mut self, scope: ScopeId, name: Node, holds: Holds) {
        let name = self.text(name);
        let bound = self.facts.scopes[scope].names.get_mut(&name);
        if let Some(Binding::Local { holds: of, .. }) = bound.and_then(|b| b.last_mut()) {
            *of = holds;
        }
    }

    /// A call whose callee is not a name. It is marked at the callee's first token.
    fn indirect(&mut self, kind: SiteKind, callee: Node, scope: ScopeId) {
        let mut first = callee;
        while let Some(child) = first.child(0) {
            first = child;
        }
        self.site(kind, first, Qualifier::Expression, scope);
    }

    /// The dotted text of a chain of names, `a.b.c`, or `None` if it holds anything else.
    /// `object` and `member` are the grammar's field names for the two sides.
    fn chain(&self, node: Node, access: &str, object: &str, member: &str) -> Option<String> {
        let mut parts = Vec::new();
        let mut at = node;
        // A loop, not recursion: a chain can be arbitrarily long.
        while at.kind() == access && parts.len() < MAX_DEPTH as usize {
            parts.push(self.text(at.child_by_field_name(member)?));
            at = at.child_by_field_name(object)?;
        }
        if at.kind() != "identifier" {
            return None;
        }
        parts.push(self.text(at));
        parts.reverse();
        Some(parts.join("."))
    }

    fn cut_off(&mut self) {
        #[cfg(test)]
        tests::note_depth();
        self.facts.gaps.depth_cutoffs += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// The lowest place of the stack at which a walker stopped because of the depth.
        static DEEPEST: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    /// Where the stack is now.
    fn place() -> usize {
        let here = 0_u8;
        std::ptr::from_ref(std::hint::black_box(&here)) as usize
    }

    pub fn note_depth() {
        DEEPEST.set(DEEPEST.get().min(place()));
    }

    /// EXP-COV-002: a file that is nested as deep as the walkers go takes at most half of their
    /// stack. A new form in a walker can cost more than it seems, and too much ends the program.
    #[test]
    fn exp_cov_002_the_deepest_nesting_takes_at_most_half_of_the_stack() {
        let deep = |open: &str, close: &str| {
            let times = 2 * MAX_DEPTH as usize;
            format!("{}x{}", open.repeat(times), close.repeat(times))
        };
        for (grammar, source) in [
            (Grammar::Rust, format!("fn f() {{ {} }}", deep("(", ")"))),
            (Grammar::Rust, format!("fn f() {}", deep("{", "}"))),
            (
                Grammar::Rust,
                format!("fn f() {{ a{}; }}", ".b()".repeat(2000)),
            ),
            (Grammar::TypeScript, format!("f({});", deep("[", "]"))),
            (Grammar::TypeScript, format!("a{};", ".b()".repeat(2000))),
            (
                Grammar::TypeScript,
                format!("f({});", deep("() => { const a = ", "; }")),
            ),
            (
                Grammar::TypeScript,
                format!("f({});", deep("class { a = ", "; }")),
            ),
            (Grammar::TypeScript, format!("f({});", deep("{ a: ", "}"))),
            (Grammar::Tsx, format!("const x = {};", deep("<a>", "</a>"))),
            (Grammar::Python, format!("x = {}\n", deep("[", "]"))),
            (Grammar::Python, format!("a{}\n", ".b()".repeat(2000))),
        ] {
            let used = on_walker_thread(|| {
                let top = place();
                let facts = on_this_thread(grammar, source.as_bytes(), None).unwrap();
                assert!(
                    facts.gaps.depth_cutoffs > 0,
                    "{grammar:?} {}",
                    &source[..20]
                );
                top - DEEPEST.get()
            });
            println!("{grammar:?} {:20} {:6} KiB", &source[..20], used >> 10);
            assert!(
                used <= WALKER_STACK / 2,
                "{grammar:?} {}: {used}",
                &source[..20]
            );
        }
    }
}
