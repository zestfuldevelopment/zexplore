//! The edges of one file.

use std::collections::BTreeSet;
use std::rc::Rc;

use super::builtins::is_builtin;
use super::lookup::{Ancestor, Found, Kept, Trail, Want};
use super::modules::Module;
use super::outside::after_the_first;
use super::{FolderUse, Item, Key, World};
use crate::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use crate::evidence::EvidenceClass;
use crate::facts::{
    Binding, Dataclass, DefinitionId, Holds, Import, Language, Means, Position, Qualifier, ScopeId,
    ScopeKind, Site, SiteKind, SymbolKind, Token,
};
use crate::passed_on::is_global_object;

use EvidenceClass::{Inferred, Syntactic};

/// What Python's own `property` offers on the class.
const PROPERTY_MEMBERS: [&str; 6] = ["getter", "setter", "deleter", "fget", "fset", "fdel"];

/// What the source shows about one use of a name.
enum Answer {
    /// Not a use of any symbol, such as a local.
    Nothing,
    /// One target, or several that the source does not choose between.
    To(Vec<Item>, EvidenceClass),
    /// The declared method, and what may run instead.
    Dispatch(Item, Vec<Item>, EvidenceClass),
    External,
    Unresolved(Reason),
    /// Not known which, and nothing but one of these.
    Offered(Reason, Vec<Item>),
    /// The source does not say whether these are meant at all.
    Among(Reason, Vec<Item>),
    /// An edge for each of them, where one does not say all.
    Each(Vec<Answer>),
}

/// Whether something of the project was found, also one of several.
fn is_of_the_project(found: &Answer) -> bool {
    match found {
        Answer::To(..) | Answer::Dispatch(..) => true,
        Answer::Among(_, items) | Answer::Offered(_, items) => !items.is_empty(),
        Answer::Each(all) => all.iter().any(is_of_the_project),
        Answer::Nothing | Answer::External | Answer::Unresolved(_) => false,
    }
}

/// How a use reaches a member of an object.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Used {
    Read,
    Called,
    /// Called on `self` or `this`.
    CalledOnSelf,
}

impl Used {
    fn of(call: bool) -> Used {
        match call {
            true => Used::Called,
            false => Used::Read,
        }
    }
}

/// What a limit cut off may be what the name means, so all that was found is a candidate. The
/// index takes one such edge of each kind at one place.
fn leave_open(edges: &mut Vec<Edge>) {
    let mut open: Vec<Edge> = Vec::new();
    for mut edge in edges.drain(..) {
        let (reason, found) = match edge.outcome {
            Outcome::Exact { to } => (Reason::Ambiguous, vec![to]),
            Outcome::Dispatch { to, candidates, .. } => {
                let found = std::iter::once(to).chain(candidates).collect();
                (Reason::Ambiguous, found)
            }
            Outcome::External => (Reason::NotFound, Vec::new()),
            Outcome::Unresolved {
                reason, candidates, ..
            } => (reason, candidates),
        };
        let same = |e: &&mut Edge| e.kind == edge.kind && e.name.at == edge.name.at;
        if let Some(Edge {
            outcome: Outcome::Unresolved { candidates, .. },
            ..
        }) = open.iter_mut().find(same)
        {
            for target in found {
                if !candidates.contains(&target) {
                    candidates.push(target);
                }
            }
            continue;
        }
        edge.outcome = Outcome::Unresolved {
            reason,
            candidates: found,
            complete: false,
        };
        edge.class = EvidenceClass::Unresolved;
        // Nothing shows that only what was found can run there.
        edge.only_offered = false;
        edge.open_for_escaped = false;
        open.push(edge);
    }
    *edges = open;
}

impl World<'_> {
    pub(super) fn target(&self, item: Item) -> Option<Target> {
        let (file, qualified_name) = match item {
            Item::Def(f, d) => (f, self.files[f].facts.definitions[d].qualified_name.clone()),
            Item::File(f) => (f, String::new()),
            Item::Dir(_) | Item::Open => return None,
        };
        Some(Target {
            path: self.files[file].path.clone(),
            qualified_name,
        })
    }

    /// The name that others call the target by.
    fn simple_name(&self, item: Item) -> String {
        match item {
            Item::Def(f, d) => self.files[f].facts.definitions[d].name.text.clone(),
            Item::File(f) => {
                let path = &self.files[f].path;
                let mut parts = path.rsplit('/');
                let file = parts.next().unwrap_or_default();
                let stem = file.split('.').next().unwrap_or_default();
                match stem {
                    "__init__" | "index" | "mod" => parts.next().unwrap_or(stem).to_string(),
                    _ => stem.to_string(),
                }
            }
            Item::Dir(d) => {
                let dir = &self.python_dirs[d];
                dir.rsplit('/').next().unwrap_or_default().to_string()
            }
            Item::Open => String::new(),
        }
    }

    /// Keep a tentative link, but leave a second edge open to all the candidates.
    /// For a namespace passed whole the candidates must be modules themselves.
    fn doubt(&self, trail: &Trail, edges: &mut Vec<Edge>) {
        if trail.is_limited() {
            return leave_open(edges);
        }
        let mut open = Vec::new();
        for edge in edges.iter_mut() {
            if edge.class == Syntactic && trail.guessed && edge.outcome != Outcome::External {
                edge.class = Inferred;
            }
            if trail.alternatives.is_empty() {
                continue;
            }
            let mut candidates = match &edge.outcome {
                Outcome::Exact { to } | Outcome::Dispatch { to, .. } => vec![to.clone()],
                Outcome::External => Vec::new(),
                Outcome::Unresolved { .. } => continue,
            };
            if let Some(to) = candidates.first().cloned() {
                for &(first, other) in &trail.alternatives {
                    if self.target(first).as_ref() == Some(&to)
                        && let Some(target) = self.target(other)
                    {
                        candidates.push(target);
                    }
                }
            }
            candidates.sort();
            candidates.dedup();
            open.push(Edge {
                outcome: Outcome::Unresolved {
                    reason: Reason::Ambiguous,
                    candidates,
                    complete: false,
                },
                class: EvidenceClass::Unresolved,
                open_for_escaped: false,
                ..edge.clone()
            });
        }
        edges.extend(open);
    }

    pub(super) fn builtin_method_wrappers(&self, file: usize) -> BTreeSet<u32> {
        let facts = self.files[file].facts;
        if facts.language != Language::Python
            || facts.gaps.parse_errors != 0
            || facts.gaps.depth_cutoffs != 0
        {
            return BTreeSet::new();
        }
        facts
            .sites
            .iter()
            .filter(|site| {
                let name = site.name.text.as_str();
                if !matches!(name, "staticmethod" | "classmethod")
                    || site.kind != SiteKind::Call
                    || site.qualifier != Qualifier::None
                    || facts.scopes[site.scope].kind != ScopeKind::Type
                    || !self.builtin(file, site.scope, name)
                    || self.may_be_rebound(file, name)
                {
                    return false;
                }
                let trail = &mut Trail::of_an_edge();
                self.lexical(file, site.scope, name, site.name.at, Want::Value, trail)
                    == Found::Missing
                    && !trail.is_limited()
                    && !trail.guessed
            })
            .map(|site| site.name.at.line)
            .collect()
    }

    pub(super) fn file_edges(&self, file: usize, out: &mut Vec<Edge>) -> Option<()> {
        let facts = self.files[file].facts;
        let first = out.len();
        for (index, site) in facts.sites.iter().enumerate() {
            self.checkpoint()?;
            self.keys.borrow_mut().clear();
            let mut edges = Vec::new();
            let trail = &mut Trail::of_an_edge();
            self.site_edges(file, index, trail, &mut edges);
            // Cut off at a limit, a use is no proof that it names no symbol.
            if trail.is_limited() && edges.is_empty() && self.declares(&site.name.text) {
                let kind = match site.kind {
                    SiteKind::Reference => EdgeKind::References,
                    SiteKind::Base => EdgeKind::Implements,
                    _ => EdgeKind::Calls,
                };
                let from = self.enclosing(file, site.scope);
                let answer = Answer::Unresolved(Reason::NotFound);
                self.emit(kind, &site.name, from, answer, &mut edges);
            }
            self.doubt(trail, &mut edges);
            let keys = self.keys.take();
            // A site with no edge still depends on what was looked up.
            self.record(site.name.at, &keys);
            out.append(&mut edges);
        }
        for (id, import) in facts.imports.iter().enumerate() {
            self.checkpoint()?;
            self.keys.borrow_mut().clear();
            let mut edges = Vec::new();
            self.import_edges(file, id, import, &mut edges);
            let keys = self.keys.take();
            // Where an edge of this import is, if it has one.
            let at = import.member.as_ref().or(import.local_name.as_ref());
            self.record(at.map_or(import.at, |t| t.at), &keys);
            out.append(&mut edges);
        }
        self.checkpoint()?;
        self.export_edges(file, out);
        self.checkpoint()?;
        self.required_edges(file, out);
        self.checkpoint()?;
        self.override_edges(file, out);
        let folders = self.folders.take().into_iter().map(|mut used| {
            used.whole = facts.modules.whole.contains(&used.at);
            used
        });
        let folders = folders.collect();
        self.folders.replace(folders);
        for edge in &mut out[first..] {
            self.checkpoint()?;
            let at = edge.name.at;
            edge.whole &= facts.modules.whole.contains(&at) && !self.aliases_a_type(file, at);
        }
        Some(())
    }

    fn site_edges(&self, file: usize, index: usize, trail: &mut Trail, out: &mut Vec<Edge>) {
        let facts = self.files[file].facts;
        let site = &facts.sites[index];
        let name = &site.name;
        if site.kind == SiteKind::Base {
            let answer = match self.base(file, index, trail) {
                Found::Items(items) => Answer::To(items, Syntactic),
                Found::External => Answer::External,
                Found::Local { .. } => Answer::Nothing,
                Found::Missing if site.qualifier == Qualifier::Expression => {
                    Answer::Unresolved(Reason::UntypedReceiver)
                }
                Found::Missing => self.unknown(file, site.scope, name),
            };
            // The edge is the declaring type's.
            let from = self.self_type(file, site.scope, trail);
            let from = from.and_then(|item| match item {
                Item::Def(f, d) if f == file => Some(d),
                _ => None,
            });
            self.emit(EdgeKind::Implements, name, from, answer, out);
            return;
        }
        let from = self.enclosing(file, site.scope);
        if self.runs_text(file, site, trail) {
            let kind = match site.kind {
                SiteKind::Reference => EdgeKind::References,
                _ => EdgeKind::Calls,
            };
            let answer = Answer::Unresolved(Reason::EvaluatedCode);
            self.emit(kind, name, from, answer, out);
            return;
        }
        let call = match site.kind {
            SiteKind::Reference => false,
            SiteKind::Call => true,
            SiteKind::MacroCall => {
                let answer = self.macro_answer(file, site, trail);
                self.emit(EdgeKind::Calls, name, from, answer, out);
                return;
            }
            SiteKind::ComputedCall | SiteKind::ValueCall => {
                let reason = match site.kind {
                    SiteKind::ComputedCall => Reason::ComputedName,
                    _ => Reason::FunctionValue,
                };
                let closed = match site.kind {
                    SiteKind::ComputedCall => self.closed_call(file, name.at),
                    _ => None,
                };
                let answer = match closed {
                    Some(items) => Answer::Offered(reason, items),
                    None => Answer::Unresolved(reason),
                };
                self.emit(EdgeKind::Calls, name, from, answer, out);
                return;
            }
            SiteKind::ModuleValue => {
                // A module outside the repository has no symbol of ours to call.
                let outside = match &site.qualifier {
                    Qualifier::Imported(module) => {
                        matches!(
                            self.typescript_module(file, module, trail),
                            Module::External
                        )
                    }
                    _ => false,
                };
                if !outside {
                    let answer = Answer::Unresolved(Reason::ComputedName);
                    self.emit(EdgeKind::Calls, name, from, answer, out);
                }
                return;
            }
            SiteKind::SymbolCall => {
                // A `Symbol` of the source can be any value.
                let own = self.lexical(file, site.scope, "Symbol", name.at, Want::Value, trail);
                let reason = match own {
                    Found::Missing => Reason::FunctionValue,
                    _ => Reason::ComputedName,
                };
                self.emit(EdgeKind::Calls, name, from, Answer::Unresolved(reason), out);
                return;
            }
            SiteKind::Base => unreachable!("handled above"),
        };
        // A bare name in a Rust pattern is a use only if it is a constant's.
        let in_pattern = facts.scopes[site.scope]
            .names
            .get(&name.text)
            .into_iter()
            .flatten()
            .any(|b| matches!(b, Binding::Local { or_constant: Some(at), .. } if *at == name.at));
        let answer = if in_pattern && site.qualifier == Qualifier::None {
            match self.constant(file, site.scope, &name.text, trail) {
                Some(Found::Items(items)) => Answer::To(items, Syntactic),
                _ => Answer::Nothing,
            }
        } else {
            self.answer(file, site, call, trail)
        };
        // A type is not replaced at run time.
        let is_type = matches!(
            site.qualifier,
            Qualifier::Type
                | Qualifier::Namespace
                | Qualifier::TypeMember(_)
                | Qualifier::ImportedType(_)
        );
        let answer = match answer {
            Answer::External
                if !is_type
                    && (self.is_put_outside(facts.language, &name.text)
                        || self.is_of_something_rewritten(file, site)
                        || matches!(&site.qualifier,
                            Qualifier::New(of) | Qualifier::Typed(of) | Qualifier::Field(Some(of))
                                if self.is_of_ours(file, site.scope, of))) =>
            {
                Answer::Unresolved(Reason::UntypedReceiver)
            }
            answer => answer,
        };
        let qualified = !is_type && site.qualifier != Qualifier::None;
        match call {
            true => self.emit_call(name, from, answer, qualified, out),
            false => {
                let segment = matches!(site.qualifier, Qualifier::Segment(_));
                // A name that nothing declares cannot be any symbol's.
                let answer = match answer {
                    // Code that is kept to be run may use any symbol.
                    Answer::Unresolved(reason)
                        if reason != Reason::EvaluatedCode && !self.declares(&name.text) =>
                    {
                        Answer::Nothing
                    }
                    // As `std` in `std::mem::take`.
                    Answer::External if segment && !self.declares(&name.text) => Answer::Nothing,
                    // No token names a file's own module, as `a` in `a::State` would.
                    Answer::To(items, _)
                        if segment && items.iter().all(|i| matches!(i, Item::File(_))) =>
                    {
                        Answer::Nothing
                    }
                    answer => answer,
                };
                self.emit_site(
                    EdgeKind::References,
                    name,
                    from,
                    answer,
                    qualified,
                    is_type,
                    out,
                );
            }
        }
    }

    /// Whether a function of the language that runs text is called, or `eval` is kept, as in
    /// `(0, eval)(text)`. `Function` as a value is mostly a type that a library asks for.
    fn runs_text(&self, file: usize, site: &Site, trail: &mut Trail) -> bool {
        let name = site.name.text.as_str();
        let does = match self.files[file].facts.language {
            Language::Python => matches!(name, "eval" | "exec"),
            Language::TypeScript if site.kind == SiteKind::Reference => name == "eval",
            Language::TypeScript => matches!(name, "eval" | "Function"),
            Language::Rust => false,
        };
        // In `Function(text)()` the outer call has the place and the name of the inner one.
        let is_bare = site.qualifier == Qualifier::None
            || matches!(site.kind, SiteKind::ValueCall | SiteKind::ComputedCall);
        let mut own = || self.lexical(file, site.scope, name, site.name.at, Want::Value, trail);
        does && is_bare && matches!(own(), Found::Missing | Found::External)
    }

    fn is_global(&self, name: &str) -> bool {
        self.note(Key::Global(name.to_string()));
        self.globals.contains(name)
    }

    fn declares(&self, name: &str) -> bool {
        self.note(Key::Declared(name.to_string()));
        self.declared.contains(name)
    }

    /// A name that was not found.
    fn unknown(&self, file: usize, scope: ScopeId, name: &Token) -> Answer {
        match self.builtin(file, scope, &name.text) {
            true => Answer::External,
            false => Answer::Unresolved(Reason::NotFound),
        }
    }

    /// Whether the written type of a local, or what made it, can hold no object of the snapshot
    /// that has `member`. Asked only through [`only_if`].
    fn still_outside(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        member: &str,
        at: Position,
        trail: &mut Trail,
    ) -> bool {
        match written.strip_prefix("new ") {
            Some(made) => self.makes_outside(file, scope, made, member, at, trail),
            None => self.receiver_type(file, scope, written, member, at, trail) == Found::External,
        }
    }

    fn macro_answer(&self, file: usize, site: &Site, trail: &mut Trail) -> Answer {
        let facts = self.files[file].facts;
        let name = &site.name.text;
        // A path says which macro is meant. No other one of the name will do.
        if let Qualifier::Path(path) = &site.qualifier {
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            let container = self.rust_path(file, site.scope, &path, site.name.at, trail);
            let item = match &container {
                Found::External => return Answer::External,
                Found::Items(_) => match container.one() {
                    Some(item) => item,
                    None => return Answer::Unresolved(Reason::Ambiguous),
                },
                Found::Local { .. } | Found::Missing => {
                    return Answer::Unresolved(Reason::NotFound);
                }
            };
            return match self.member(item, name, Want::Macro, trail) {
                Found::Items(items) => Answer::To(items, Syntactic),
                Found::External => Answer::External,
                _ => {
                    let root = matches!(path[..], ["crate"] | ["$crate"]);
                    match self.exported_macros(item, root, name) {
                        Some(items) => Answer::To(items, Inferred),
                        None => Answer::Unresolved(Reason::NotFound),
                    }
                }
            };
        }
        // A `macro_rules!` is seen in the modules inside the one that declares it.
        let mut imported = None;
        let mut scope = Some(site.scope);
        while let Some(s) = scope {
            match self.bound(file, s, name, None, false, trail) {
                Some(Found::Items(items)) => {
                    let bound = facts.scopes[s].names.get(name).into_iter().flatten();
                    let used = { bound }.any(|b| matches!(b, Binding::Import(_)));
                    let macros: Vec<_> = items
                        .into_iter()
                        .filter(|i| self.kind_of(*i) == Some(SymbolKind::Macro))
                        .filter(|i| used || !self.written_after(*i, file, site.name.at))
                        .collect();
                    if !macros.is_empty() {
                        return Answer::To(macros, Syntactic);
                    }
                }
                // A `use` of the name says where the macro is from.
                Some(Found::External) => imported = imported.or(Some(Answer::External)),
                Some(Found::Missing) => {
                    imported = imported.or(Some(Answer::Unresolved(Reason::NotFound)));
                }
                Some(Found::Local { .. }) | None => {}
            }
            scope = facts.scopes[s].parent;
        }
        if let Some(answer) = imported {
            return answer;
        }
        // Elsewhere it is reached by `#[macro_use]` or `#[macro_export]`, which are not read.
        self.note(Key::Declared(name.clone()));
        let elsewhere: Vec<Item> = self
            .macros
            .get(name.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|i| !self.written_after(*i, file, site.name.at))
            .collect();
        // A function or module of the name does not hide a macro of the language.
        match (elsewhere.is_empty(), is_builtin(Language::Rust, name)) {
            // Nor is it known whether one of these does.
            (false, true) => Answer::Among(Reason::Ambiguous, elsewhere),
            (false, false) => Answer::To(elsewhere, Inferred),
            (true, true) => Answer::External,
            (true, false) => Answer::Unresolved(Reason::NotFound),
        }
    }

    /// Whether the item is declared in `file` below `at`, where its text does not reach.
    fn written_after(&self, item: Item, file: usize, at: Position) -> bool {
        matches!(item, Item::Def(f, d)
            if f == file && self.files[f].facts.definitions[d].name.at > at)
    }

    /// Whether the use names Python's `eval` or `exec` by one of the ways beside a call of the
    /// bare name: by another name of it, as a member of `builtins`, or kept to be called
    /// somewhere else.
    fn is_evaluator(&self, file: usize, site: &Site, trail: &mut Trail) -> bool {
        let name = site.name.text.as_str();
        // Only such a name can be either of them, and to ask what any other stands for, through
        // every `*` import, costs far more.
        if !self.evaluator_names.contains(name) {
            return false;
        }
        let is_one = matches!(name, "eval" | "exec");
        let imported = |written: &str| self.imported_name(file, site.scope, written, 0);
        match &site.qualifier {
            // `from builtins import eval as run`, also through another file. The bare names
            // themselves are [`Self::runs_text`]'s.
            Qualifier::None => {
                matches!(
                    imported(name).as_deref(),
                    Some("builtins.eval" | "builtins.exec")
                )
            }
            // `builtins.exec`, also as `b.exec` after `import builtins as b`, as
            // `mid.builtins.exec` where another file imports it, and as `mid.run` where that
            // file has it under another name.
            Qualifier::Name(chain) => {
                let last = chain.rsplit('.').next().unwrap_or(chain);
                // An object or a parameter of the project that is only called `builtins` is
                // not the module.
                let is_not_of_the_project = |trail: &mut Trail| {
                    let head = chain.split('.').next().unwrap_or(chain);
                    let at = site.name.at;
                    let own = &mut trail.apart();
                    let found = self.lexical(file, site.scope, head, at, Want::Value, own);
                    matches!(found, Found::Missing | Found::External)
                };
                let of_builtins = is_one
                    && (imported(chain).as_deref() == Some("builtins")
                        || matches!(last, "builtins" | "__builtins__")
                            && is_not_of_the_project(trail));
                let full = || imported(&format!("{chain}.{name}"));
                of_builtins || matches!(full().as_deref(), Some("builtins.eval" | "builtins.exec"))
            }
            _ => false,
        }
    }

    /// What a use means. Text that is evaluated may use anything (ZEXP-137), but what the
    /// resolver finds in the project under the name is not the built-in function.
    fn answer(&self, file: usize, site: &Site, call: bool, trail: &mut Trail) -> Answer {
        let found = self.written_answer(file, site, call, trail);
        let is_python = self.files[file].facts.language == Language::Python;
        if is_python && self.is_evaluator(file, site, trail) && !is_of_the_project(&found) {
            return Answer::Unresolved(Reason::EvaluatedCode);
        }
        found
    }

    fn written_answer(&self, file: usize, site: &Site, call: bool, trail: &mut Trail) -> Answer {
        let language = self.files[file].facts.language;
        let name = site.name.text.as_str();
        let at = site.name.at;
        let want = match call {
            true => Want::Call,
            false if site.qualifier == Qualifier::Type => Want::Type,
            false if site.qualifier == Qualifier::Namespace => Want::Namespace,
            false if matches!(site.qualifier, Qualifier::TypeMember(_)) => Want::Type,
            false => Want::Value,
        };
        match &site.qualifier {
            Qualifier::Typed(written) => {
                match self.annotated_type(file, site.scope, written, at, trail) {
                    Found::External => {
                        let still = self.receiver_type(file, site.scope, written, name, at, trail);
                        only_if(still == Found::External)
                    }
                    found => match found.one() {
                        Some(class) => self.typed(class, name, call, trail),
                        None => Answer::Unresolved(Reason::UntypedReceiver),
                    },
                }
            }
            Qualifier::None | Qualifier::Type | Qualifier::Namespace => {
                let found = self.lexical(file, site.scope, name, at, want, trail);
                match found {
                    Found::Local { scope, .. } if call => {
                        match self.runs_nothing_named(file, scope, name, at, trail) {
                            true => Answer::Nothing,
                            false => {
                                let named = self.named_in(file, scope, name, trail);
                                Answer::Among(Reason::FunctionValue, named)
                            }
                        }
                    }
                    Found::Local { .. } => Answer::Nothing,
                    Found::Items(items) => Answer::To(items, Syntactic),
                    Found::External => Answer::External,
                    Found::Missing => self.unknown(file, site.scope, &site.name),
                }
            }
            Qualifier::Imported(module) | Qualifier::ImportedType(module) => {
                match self.typescript_module(file, module, trail) {
                    Module::External => Answer::External,
                    Module::Missing => Answer::Unresolved(Reason::NotFound),
                    Module::Found { item, guessed } => {
                        trail.guessed |= guessed;
                        let want = match &site.qualifier {
                            Qualifier::ImportedType(_) => Want::Type,
                            _ => want,
                        };
                        match self.member(item, name, want, trail) {
                            Found::Items(items) => Answer::To(items, Syntactic),
                            Found::External => Answer::External,
                            _ => Answer::Unresolved(Reason::NotFound),
                        }
                    }
                }
            }
            Qualifier::Write => self.written(file, site.scope, name, trail),
            Qualifier::Global { write: true } => self.written(file, 0, name, trail),
            Qualifier::Global { write: false } => {
                let module = Site {
                    qualifier: Qualifier::None,
                    scope: 0,
                    ..site.clone()
                };
                self.answer(file, &module, call, trail)
            }
            Qualifier::Segment(before) => {
                // A generic parameter is no symbol.
                if before.is_empty()
                    && let Found::Local { .. } =
                        self.lexical(file, site.scope, name, at, Want::Container, trail)
                {
                    return Answer::Nothing;
                }
                let mut path: Vec<&str> = before.iter().map(String::as_str).collect();
                path.push(name);
                match self.rust_path(file, site.scope, &path, at, trail) {
                    Found::Items(items) => Answer::To(items, Syntactic),
                    Found::External => Answer::External,
                    _ => self.unknown(file, site.scope, &site.name),
                }
            }
            Qualifier::Path(path) => {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let container = self.rust_path(file, site.scope, &path, at, trail);
                match container {
                    Found::Items(_) => {}
                    Found::External => return Answer::External,
                    Found::Local { .. } | Found::Missing => {
                        return Answer::Unresolved(Reason::NotFound);
                    }
                }
                let Some(item) = container.one() else {
                    return Answer::Unresolved(Reason::Ambiguous);
                };
                let found = self.member(item, name, want, trail);
                // `Trait::method` runs what an implementation has.
                let through_trait = self.kind_of(item) == Some(SymbolKind::Interface);
                match found {
                    Found::Items(items) if call && through_trait && items.len() == 1 => {
                        let others = self.reached_below(item, name, false, trail).0.to_vec();
                        Answer::Dispatch(items[0], others, Syntactic)
                    }
                    Found::Items(items) => Answer::To(items, Syntactic),
                    Found::External => Answer::External,
                    _ => Answer::Unresolved(Reason::NotFound),
                }
            }
            Qualifier::SelfReceiver => {
                let Some(class) = self.self_type(file, site.scope, trail) else {
                    return Answer::Unresolved(Reason::UntypedReceiver);
                };
                if self.has_statics(class) && self.is_in_static(file, site.scope) {
                    return match self.static_member(class, name, want, trail) {
                        Found::Items(items) => self.on_this_class(class, items, name, want, trail),
                        Found::External => Answer::External,
                        _ => Answer::Unresolved(Reason::NotFound),
                    };
                }
                match self.type_member(class, name, want, trail) {
                    Found::Items(items) => {
                        let (own, _) = self.own_members(class, name);
                        let trusted = language != Language::Rust
                            || items.iter().all(|i| own.contains(i))
                                && self.kind_of(class) != Some(SymbolKind::Interface);
                        let class_of = match trusted {
                            true => Syntactic,
                            false => Inferred,
                        };
                        let runs = call && items.iter().all(|i| self.is_run(*i));
                        match runs || language == Language::Rust {
                            true => {
                                let used = if call { Used::CalledOnSelf } else { Used::Read };
                                self.on_instance(class, items, name, used, class_of, trail)
                            }
                            false => self.read_on_self(class, items, name, call, trail),
                        }
                    }
                    // Python's `self.x = 1` makes an attribute that is no symbol.
                    Found::Missing if !call && language == Language::Python => Answer::Nothing,
                    _ => Answer::Unresolved(Reason::NotFound),
                }
            }
            Qualifier::Name(chain) | Qualifier::TypeMember(chain) => {
                self.on_name(file, site, chain, call, trail)
            }
            // What a loader gives may be a module of the snapshot, though the loader is not.
            Qualifier::New(written)
                if language == Language::Python
                    && (gives_a_module(written)
                        || self
                            .imported_name(file, site.scope, written, 0)
                            .is_some_and(|name| gives_a_module(&name))) =>
            {
                Answer::Unresolved(Reason::UntypedReceiver)
            }
            Qualifier::New(written) => {
                match self.named_type(file, site.scope, written, at, trail) {
                    Found::External => {
                        only_if(self.makes_outside(file, site.scope, written, name, at, trail))
                    }
                    found => match found.one().filter(|i| self.is_instance_of(*i)) {
                        Some(class) => self.typed(class, name, call, trail),
                        None if found == Found::Missing
                            && self.builtin(file, site.scope, written) =>
                        {
                            only_if(self.makes_outside(file, site.scope, written, name, at, trail))
                        }
                        None => Answer::Unresolved(Reason::UntypedReceiver),
                    },
                }
            }
            Qualifier::Expression => Answer::Unresolved(Reason::UntypedReceiver),
            Qualifier::Field(Some(written)) => {
                // `Mocked<A>` of a dependency may take its keys from `A`.
                let facts = self.files[file].facts;
                let given = &facts.key_arguments;
                if let Ok(of) = given.binary_search_by_key(&site.name.at, |(at, _)| *at) {
                    let mut named =
                        |name: &str| self.lexical(file, site.scope, name, at, Want::Type, trail);
                    if matches!(named(written), Found::External | Found::Missing)
                        && given[of]
                            .1
                            .split(',')
                            .any(|a| matches!(named(a), Found::Items(_)))
                    {
                        return Answer::Unresolved(Reason::UntypedReceiver);
                    }
                }
                // Python's keywords are a call's, and name fields only if it makes a dataclass.
                let keyword = language == Language::Python && written != "Self";
                let found = self.annotated_type(file, site.scope, written, at, trail);
                match found {
                    Found::External if !keyword => Answer::External,
                    Found::Items(ref all) => match found.one() {
                        Some(ty) if self.is_instance_of(ty) => {
                            match self.type_member(ty, name, Want::Value, trail) {
                                Found::Items(items) if keyword => {
                                    self.dataclass_field(ty, items, trail)
                                }
                                // A TypeScript key gets its type from around it, which only a
                                // type checker follows.
                                Found::Items(items) if language == Language::TypeScript => {
                                    Answer::To(items, Inferred)
                                }
                                Found::Items(items) => Answer::To(items, Syntactic),
                                _ if keyword => Answer::Nothing,
                                _ => Answer::Unresolved(Reason::NotFound),
                            }
                        }
                        // One of several, and a class among them may take the field.
                        None if keyword => {
                            let mut fields = Vec::new();
                            for ty in all.iter().filter(|ty| self.is_instance_of(**ty)) {
                                if let Found::Items(items) =
                                    self.type_member(*ty, name, Want::Value, trail)
                                    && let Answer::To(found, _) =
                                        self.dataclass_field(*ty, items, trail)
                                {
                                    fields.extend(found);
                                }
                            }
                            match fields.is_empty() {
                                true => Answer::Nothing,
                                false => Answer::Among(Reason::Ambiguous, fields),
                            }
                        }
                        _ => Answer::Nothing,
                    },
                    _ if keyword => Answer::Nothing,
                    _ => Answer::Unresolved(Reason::NotFound),
                }
            }
            Qualifier::Field(None) => {
                match self.declares(name) && self.field_names.contains(name) {
                    true => Answer::Unresolved(Reason::UntypedReceiver),
                    false => Answer::Nothing,
                }
            }
        }
    }

    /// The field that a Python keyword names, where a call of the class takes its fields: it
    /// does so through a generated `__init__`, as of a dataclass. Where the source does not show
    /// that one is generated and runs, this is a guess, and no `__init__` may be written.
    fn dataclass_field(&self, class: Item, mut items: Vec<Item>, trail: &mut Trail) -> Answer {
        items.retain(|i| self.kind_of(*i) == Some(SymbolKind::Field));
        // The decorator writes a new one, whatever the classes above have.
        let generated = self.dataclass(class, trail).is_some_and(|of| of.init);
        if let [field] = items[..]
            && generated
            && self.takes_field(class, field, trail)
        {
            return Answer::To(items, Syntactic);
        }
        let written =
            !generated && self.type_member(class, "__init__", Want::Call, trail) != Found::Missing;
        match items.is_empty() || written {
            true => Answer::Nothing,
            false => Answer::To(items, Inferred),
        }
    }

    /// Whether the source shows that a call of `class`, a dataclass with a generated `__init__`,
    /// takes `field` as a keyword. The class has it itself or from another dataclass, and
    /// nothing comes between the call and that `__init__`.
    fn takes_field(&self, class: Item, field: Item, trail: &mut Trail) -> bool {
        let Item::Def(file, d) = field else {
            return false;
        };
        let facts = self.files[file].facts;
        let definition = &facts.definitions[d];
        let Some(owner) = facts.scopes[definition.scope].definition else {
            return false;
        };
        // Code elsewhere may put something else in the place of any of these.
        let set = |name: &str| {
            self.note(Key::Replaced(name.to_string()));
            self.assigned_outside.contains(&(Language::Python, name))
        };
        let made = self
            .dataclass(Item::Def(file, owner), trail)
            .and_then(|of| of.fields.get(&definition.name.text));
        let is_plain = match made {
            None => false,
            Some(None) => true,
            Some(Some((by, at))) => {
                !set("field")
                    && self.of_dataclasses(file, definition.scope, by, *at, "field", trail)
            }
        };
        let methods = ["__init__", "__new__"];
        is_plain
            && !set("dataclass")
            && !methods
                .iter()
                .any(|m| set(m) || self.replaced(class, m, trail))
            && self.order(class, trail).is_some_and(|order| {
                order.iter().all(|above| match above {
                    Ancestor::Class(above) => self.makes_plainly(*above),
                    // Its head is that of a class here, which is looked at in its turn.
                    Ancestor::Unknown(..) => true,
                })
            })
    }

    /// Whether the head and the body of a Python class leave a call to `__init__` alone: no
    /// `__new__`, no metaclass, and no base that is not here, which might have either.
    fn makes_plainly(&self, class: Item) -> bool {
        let Item::Def(f, d) = class else { return false };
        let facts = self.files[f].facts;
        let Some(body) = facts.definitions[d].body else {
            return false;
        };
        let here = &facts.scopes[body];
        let sites = self.bases.get(&(f, body)).map_or(&[][..], Vec::as_slice);
        // A keyword, `*bases` and `make()` are written there and are no site.
        here.bases.len() == sites.len()
            && !here.names.contains_key("__new__")
            && !here
                .bases
                .iter()
                .any(|base| base.contains('=') || base.starts_with("**"))
            && sites.iter().all(|site| {
                let base = &facts.sites[*site];
                // Not found is not known, which is the careful answer.
                let found = self.base(f, *site, &mut Trail::unreported()).one();
                found.is_some_and(|b| self.is_class(b))
                    || base.name.text == "object"
                        && base.qualifier == Qualifier::None
                        && self.builtin(f, facts.definitions[d].scope, "object")
            })
    }

    /// What the decorator says about this class, if it is the one of the standard library.
    fn dataclass(&self, class: Item, trail: &mut Trail) -> Option<&Dataclass> {
        let Item::Def(file, d) = class else {
            return None;
        };
        let facts = self.files[file].facts;
        let definition = &facts.definitions[d];
        let mut all = facts.dataclasses.iter();
        let of = all.find(|of| of.name_at == definition.name.at)?;
        let scope = definition.scope;
        self.of_dataclasses(file, scope, &of.decorator, of.at, "dataclass", trail)
            .then_some(of)
    }

    /// Whether `written` can only mean `member` of the standard library's `dataclasses`.
    fn of_dataclasses(
        &self,
        file: usize,
        scope: ScopeId,
        written: &str,
        at: Position,
        member: &str,
        trail: &mut Trail,
    ) -> bool {
        let facts = self.files[file].facts;
        let (module, name) = match written.rsplit_once('.') {
            Some((module, name)) => (Some(module), name),
            None => (None, written),
        };
        let head = module.unwrap_or(name);
        // Whatever else could have the name, this has to be the only thing that it means.
        let found = self.lexical(file, scope, head, at, Want::Value, trail);
        if found != Found::External || module.is_some() && name != member {
            return false;
        }
        let bound = std::iter::successors(Some(scope), |s| facts.scopes[*s].parent)
            .find_map(|s| facts.scopes[s].names.get(head));
        let is_real = |binding: &Binding| match binding {
            Binding::Import(i) => {
                let import = &facts.imports[*i];
                let taken = import.member.as_ref().map(|m| m.text.as_str());
                import.module == "dataclasses" && taken == module.is_none().then_some(member)
            }
            _ => false,
        };
        let outside = |binding: &Binding| match binding {
            // Cut off, it is not the decorator, and nothing is said about the fields.
            Binding::Import(i) => {
                self.import(file, *i, &mut Trail::unreported()) == Found::External
            }
            _ => false,
        };
        // Of several bindings, `lexical` has ruled out those inside the repository.
        let bound = bound.into_iter().flatten();
        let mut outside = bound.filter(|b| outside(b)).peekable();
        outside.peek().is_some() && outside.all(is_real)
    }

    /// What the definitions and imports among the bindings of a local name stand for.
    fn named_in(&self, file: usize, scope: ScopeId, name: &str, trail: &mut Trail) -> Vec<Item> {
        let bound = self.files[file].facts.scopes[scope].names.get(name);
        let mut items = Vec::new();
        for binding in bound.into_iter().flatten() {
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
        items.sort();
        items.dedup();
        items
    }

    /// Whether a call of this local can only run a function written in place or one from
    /// outside, so that it is no use of any symbol.
    fn runs_nothing_named(
        &self,
        file: usize,
        scope: ScopeId,
        name: &str,
        at: Position,
        trail: &mut Trail,
    ) -> bool {
        let facts = self.files[file].facts;
        let bound = facts.scopes[scope].names.get(name);
        let mut locals = bound
            .into_iter()
            .flatten()
            .filter_map(|binding| match binding {
                Binding::Local { holds, from, .. } if from.is_none_or(|from| from <= at) => {
                    Some(holds)
                }
                _ => None,
            });
        let mut harmless = |holds: &Holds| match holds {
            Holds::Function => true,
            Holds::Unknown | Holds::Type | Holds::Property => false,
            Holds::Name(of) => {
                let found = self.lexical(file, scope, of, at, Want::Value, trail);
                found == Found::External || found == Found::Missing && self.builtin(file, scope, of)
            }
        };
        // A Rust `let` hides the one before it. Elsewhere any assignment may be the last.
        match facts.language {
            Language::Rust => locals.next_back().is_some_and(&mut harmless),
            _ => {
                // A definition or an import of the name may be what runs.
                let mut others = bound.into_iter().flatten();
                if others.any(|binding| !matches!(binding, Binding::Local { .. })) {
                    return false;
                }
                let all: Vec<_> = locals.collect();
                !all.is_empty() && all.into_iter().all(harmless)
            }
        }
    }

    /// Whether reading the item runs it, so that a call runs what it returns.
    fn is_property(&self, item: Item) -> bool {
        matches!(item, Item::Def(f, d) if self.files[f].facts.definitions[d].property)
    }

    /// Whether a namespace merged with this function, so that its members are named.
    fn has_namespace(&self, item: Item) -> bool {
        matches!(item, Item::Def(f, d) if {
            let definition = &self.files[f].facts.definitions[d];
            definition.kind == SymbolKind::Function && !definition.merged.is_empty()
        })
    }

    /// Whether an interface declares the member, also one that merged with a class. What runs
    /// is written somewhere else.
    fn is_of_interface(&self, item: Item) -> bool {
        let Item::Def(f, d) = item else { return false };
        let facts = self.files[f].facts;
        let scope = facts.definitions[d].scope;
        let of = facts.scopes[scope].definition;
        of.is_some_and(|of| {
            let of = &facts.definitions[of];
            of.kind == SymbolKind::Interface
                || of.kind == SymbolKind::Class
                    && facts.scopes[scope].kind == ScopeKind::Type
                    && of.merged.contains(&scope)
        })
    }

    /// What a write to the declared `name` uses: the variable or field of this file that
    /// declares it, from `scope` outwards. There is a certain link only if that is all that
    /// binds the name. With an import, a function, a class or a type alias beside it, in
    /// either order, there is none, as none of them is used by giving the name another value.
    fn written(&self, file: usize, scope: ScopeId, name: &str, trail: &mut Trail) -> Answer {
        let facts = self.files[file].facts;
        let mut at = Some(scope);
        while let Some(s) = at {
            // A function sees no names of a class around it.
            let seen = s == scope || facts.scopes[s].kind != ScopeKind::Type;
            if seen && let Some(bound) = facts.scopes[s].names.get(name) {
                let variable = |binding: &Binding| match binding {
                    Binding::Definition(d) => matches!(
                        facts.definitions[*d].kind,
                        SymbolKind::Variable | SymbolKind::Field
                    )
                    .then_some(Item::Def(file, *d)),
                    _ => None,
                };
                // An import, or a definition of another kind.
                let other = |binding: &Binding| {
                    matches!(binding, Binding::Import(_) | Binding::Definition(_))
                        && variable(binding).is_none()
                };
                // After `global name`, what a function imports or defines is the module's.
                let rebound = facts.rebound.iter().filter(|rebound| rebound.scope == s);
                let mut again = rebound.filter_map(|rebound| rebound.names.get(name));
                let again = again.next();
                let through_global = || {
                    let mut again = again.into_iter().flatten();
                    again.any(|bound| bound.through_global && bound.means != Means::Other)
                };
                // A star import may bring the name.
                let mut starred = || match again {
                    Some(again) => again
                        .iter()
                        .any(|bound| self.may_come_by_star(file, name, bound, trail)),
                    None => { facts.imports.iter() }
                        .any(|i| i.scope == s && i.member.is_none() && i.local_name.is_none()),
                };
                let own: Vec<Item> = bound.iter().filter_map(variable).collect();
                let shared = bound.iter().any(other) || s == 0 && (through_global() || starred());
                return match own.is_empty() || shared {
                    true => Answer::Nothing,
                    false => Answer::To(own, Syntactic),
                };
            }
            at = facts.scopes[s].parent;
        }
        Answer::Nothing
    }

    /// Whether the item has instances with members.
    fn is_instance_of(&self, item: Item) -> bool {
        self.kind_of(item)
            .is_some_and(|k| Self::is_type(k) || k == SymbolKind::EnumMember)
    }

    /// `name` on a value of the type `class`, which the source states or implies.
    fn typed(&self, class: Item, name: &str, call: bool, trail: &mut Trail) -> Answer {
        let want = match call {
            true => Want::Call,
            false => Want::Value,
        };
        match self.type_member(class, name, want, trail) {
            Found::Items(items) => {
                self.on_instance(class, items, name, Used::of(call), Inferred, trail)
            }
            _ => Answer::Unresolved(Reason::NotFound),
        }
    }

    /// What is read on a value of the written type `B | A`. `first` is the link to what the first
    /// class has, which stays: it is what says that a method is handed around. Where another
    /// class has a member of the name too, the source does not say which is meant, and a second
    /// edge says so, with all of them.
    #[allow(clippy::too_many_arguments)]
    fn or_of_another(
        &self,
        first: Answer,
        others: &[&str],
        file: usize,
        scope: ScopeId,
        name: &str,
        at: Position,
        trail: &mut Trail,
    ) -> Answer {
        let member = match &first {
            Answer::To(items, _) if items.len() == 1 => items[0],
            Answer::Dispatch(item, ..) => *item,
            _ => return first,
        };
        let mut meant = vec![member];
        for written in others {
            let ty = self.annotated_type(file, scope, written, at, trail);
            let Some(other) = ty.one().filter(|i| self.is_instance_of(*i)) else {
                continue;
            };
            if let Found::Items(items) = self.type_member(other, name, Want::Value, trail) {
                for item in items {
                    if !meant.contains(&item) {
                        meant.push(item);
                    }
                }
            }
        }
        match meant.len() {
            1 => first,
            _ => Answer::Each(vec![first, Answer::Among(Reason::Ambiguous, meant)]),
        }
    }

    /// Whether a call of the item runs it. What a getter returns is called, and not the getter.
    fn is_run(&self, item: Item) -> bool {
        let kind = self.kind_of(item);
        matches!(kind, Some(SymbolKind::Method | SymbolKind::Function)) && !self.is_property(item)
    }

    fn is_method(&self, item: Item) -> bool {
        self.kind_of(item) == Some(SymbolKind::Method)
    }

    /// The members read on `this` or `self` in a method, also if what they hold is then called.
    /// The object can be of a class below, and a read gives whatever that one has.
    fn read_on_self(
        &self,
        class: Item,
        items: Vec<Item>,
        name: &str,
        call: bool,
        trail: &mut Trail,
    ) -> Answer {
        let [item] = items[..] else {
            return Answer::To(items, Syntactic);
        };
        if item == Item::Open {
            return Answer::To(items, Syntactic);
        }
        let (below, in_doubt) = self.held_below(class, name, false, trail);
        let computed = self.may_be_unread(class, item, name, false, trail);
        let in_doubt = computed
            || in_doubt
            || !self
                .adrift_below(class, item, name, false, Want::Value, trail)
                .is_empty();
        let others: Vec<Item> = below.iter().copied().filter(|o| *o != item).collect();
        // `self.name = 1` in a method below writes this field, and is recorded as a use of it.
        let evidence = match in_doubt {
            true => Inferred,
            false => Syntactic,
        };
        match others.is_empty() && !computed {
            true => Answer::To(items, evidence),
            false if call => Answer::To(items, Inferred),
            false => Answer::Dispatch(item, others, evidence),
        }
    }

    /// What objects of the classes below `class` have as `name`, and whether one of them may have
    /// something that is no symbol. With `after`, what `super()` in a Python class finds there.
    fn held_below(
        &self,
        class: Item,
        name: &str,
        after: bool,
        trail: &mut Trail,
    ) -> (Rc<[Item]>, bool) {
        let note = |ty: Item| {
            if let Item::Def(f, d) = ty {
                let written = &self.files[f].facts.definitions[d].name.text;
                self.note(Key::Members(written.clone()));
            }
        };
        note(class);
        let key = (class, name.to_string(), after);
        if let Some((held, types)) = self.held.borrow().get(&key) {
            self.keys.borrow_mut().extend(types.iter().cloned());
            return held.get(trail).clone();
        }
        let noted = self.keys.borrow().len();
        let mut found = Vec::new();
        let trail = &mut trail.apart();
        let (mut seen, mut queue) = (BTreeSet::from([class]), vec![class]);
        while let Some(ty) = queue.pop() {
            for &below in self.subtypes.get(&ty).into_iter().flatten() {
                // A TypeScript class that only implements another does not run its methods.
                let inherits = !self.has_statics(below)
                    || self
                        .extended(below, &mut trail.apart())
                        .and_then(|base| base.one())
                        == Some(ty);
                if !inherits || !seen.insert(below) {
                    continue;
                }
                queue.push(below);
                note(below);
                if !self.is_python(below) {
                    found.extend(self.own_members(below, name).0);
                    continue;
                }
                // It can be a sibling's, and a base that cannot be read may have it too.
                let (items, guessed) =
                    self.python_reaches(below, class, name, after, Want::Value, trail);
                found.extend(items);
                found.extend(guessed.then_some(Item::Open));
            }
        }
        found.sort();
        found.dedup();
        let in_doubt = found.contains(&Item::Open);
        found.retain(|i| *i != Item::Open);
        let found: Rc<[Item]> = found.into();
        // As in `reached_below`: the members of types cover who is a subtype of whom.
        let types = self.noted_since(noted, |k| matches!(k, Key::Members(_)));
        let held = (found, in_doubt);
        let entry = (Kept::new(held.clone(), trail), types.into());
        self.held.borrow_mut().insert(key, entry);
        held
    }

    /// The members found on `this` where it is a TypeScript class itself. It can be a class
    /// below, which may have its own.
    fn on_this_class(
        &self,
        class: Item,
        items: Vec<Item>,
        name: &str,
        want: Want,
        trail: &mut Trail,
    ) -> Answer {
        let [item] = items[..] else {
            return Answer::To(items, Syntactic);
        };
        let is_run = |i: &Item| self.is_run(*i);
        let call = want == Want::Call && is_run(&item);
        if call && self.replaced(class, name, trail) {
            return Answer::Among(Reason::FunctionValue, items);
        }
        let mut others = Vec::new();
        let (mut seen, mut queue) = (BTreeSet::from([class]), vec![class]);
        while let Some(ty) = queue.pop() {
            for &below in self.subtypes.get(&ty).into_iter().flatten() {
                let extends = self.extended(below, trail).and_then(|base| base.one());
                if extends == Some(ty) && seen.insert(below) {
                    queue.push(below);
                    match self.own_statics(below, name, want, trail) {
                        Some(Found::Items(own)) => others.extend(own),
                        _ => continue,
                    }
                }
            }
        }
        let own = |c, trail: &mut Trail| match self.own_statics(c, name, want, trail) {
            Some(Found::Items(own)) => own,
            _ => Vec::new(),
        };
        let mut adrift = self.may_be_below(class, name, false, trail, own);
        adrift.extend(self.unnamed_below(class, name, true));
        adrift.retain(|other| *other != item);
        let computed = self.may_be_unread(class, item, name, true, trail);
        let is_sure = adrift.is_empty() && !computed;
        // A field there can hold any function.
        others.extend(adrift.into_iter().filter(|i| !is_run(i)));
        let evidence = if is_sure { Syntactic } else { Inferred };
        if others.is_empty() && !computed {
            return Answer::To(items, evidence);
        }
        // A read gives whatever the class below has.
        if want != Want::Call {
            return Answer::Dispatch(item, others, evidence);
        }
        let evidence = match call && is_sure && others.iter().all(is_run) {
            true => Syntactic,
            false => Inferred,
        };
        others.retain(is_run);
        match call {
            true => Answer::Dispatch(item, others, evidence),
            false => Answer::To(items, evidence),
        }
    }

    /// The members found on an instance, and what a subtype may run instead.
    fn on_instance(
        &self,
        class: Item,
        items: Vec<Item>,
        name: &str,
        used: Used,
        evidence: EvidenceClass,
        trail: &mut Trail,
    ) -> Answer {
        let [item] = items[..] else {
            return Answer::To(items, evidence);
        };
        if self.kind_of(item) == Some(SymbolKind::Method) {
            let call = used != Used::Read && !self.is_property(item);
            // `self.name = f` puts something else in the method's place.
            if call && self.replaced(class, name, trail) {
                return Answer::Among(Reason::FunctionValue, items);
            }
            // So may a subtype that declares the name as a field.
            // On `self`, so may a base of a class below that cannot be read.
            let (below, mut hidden, mut unread) = self.reached_below(class, name, false, trail);
            hidden |= self.may_be_unread(class, item, name, false, trail);
            let on_self = used == Used::CalledOnSelf;
            if on_self {
                let adrift = self.adrift_below(class, item, name, false, Want::Call, trail);
                unread |= !adrift.is_empty();
                hidden |= !adrift.iter().all(|i| self.is_method(*i));
            }
            let evidence = match hidden || on_self && unread {
                true => Inferred,
                false => evidence,
            };
            if !call {
                return Answer::To(items, evidence);
            }
            // A subtype may only inherit the same method.
            let others: Vec<Item> = below.iter().copied().filter(|o| *o != item).collect();
            let declared_only =
                self.kind_of(class) == Some(SymbolKind::Interface) || self.is_of_interface(item);
            if declared_only || hidden || !others.is_empty() {
                return Answer::Dispatch(item, others, evidence);
            }
            return Answer::To(items, evidence);
        }
        Answer::To(items, evidence)
    }

    /// Whether some code assigns something else to the name that `item` is reached by. The
    /// name alone is matched: which object it is assigned on is not worked out.
    fn may_be_replaced(&self, item: Item, qualified: bool) -> bool {
        let Item::Def(f, d) = item else {
            return false;
        };
        let definition = &self.files[f].facts.definitions[d];
        let name = definition.name.text.as_str();
        let language = self.files[f].facts.language;
        // A Python module's functions and classes are attributes that other code can set; in
        // TypeScript a qualified member (as on a namespace or module object) can be replaced,
        // while a bare ES-module binding stays bound.
        let in_module = matches!(definition.kind, SymbolKind::Function | SymbolKind::Class)
            && (language == Language::Python || language == Language::TypeScript && qualified);
        if definition.kind != SymbolKind::Method && !in_module {
            return false;
        }
        self.note(Key::Replaced(name.to_string()));
        // Assigning a property on an object runs its setter and leaves it in place.
        if definition.property {
            let on_a_class = |class: &Item| self.may_be_metaclass(*class);
            return self.replaced_properties.contains(&(language, name))
                || self.patched.contains(&(language, name))
                || language == Language::Python
                    && self
                        .assigns
                        .get(name)
                        .is_some_and(|classes| classes.iter().any(on_a_class));
        }
        let same_language = |class: &Item| matches!(class, Item::Def(f, _) if self.files[*f].facts.language == language);
        self.assigned_outside.contains(&(language, name))
            || self.patched.contains(&(language, name))
            || !in_module
                && self
                    .assigns
                    .get(name)
                    .is_some_and(|classes| classes.iter().any(same_language))
    }

    /// Whether `self` in a method of this Python class may be a class itself: one of its bases
    /// is `type`, or is no known class and may derive from it.
    fn may_be_metaclass(&self, class: Item) -> bool {
        // A base that is not found counts as one that may be a metaclass.
        self.above(class, &mut Trail::unreported())
            .iter()
            .any(|item| {
                let Item::Def(f, d) = *item else { return true };
                let facts = self.files[f].facts;
                if facts.language != Language::Python {
                    return false;
                }
                // A variable may hold any class.
                let Some(body) = facts.definitions[d].body else {
                    return true;
                };
                let sites = self.bases.get(&(f, body)).map_or(&[][..], Vec::as_slice);
                // `make()`, `*bases` and `(Base)` are written there and name no base.
                let is_keyword = |written: &String| {
                    let named = written.split_once('=').map(|(name, _)| name.trim());
                    written.starts_with("**")
                        || named.is_some_and(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_'))
                };
                let written = facts.scopes[body].bases.iter();
                written.filter(|base| !is_keyword(base)).count() != sites.len()
                    || sites.iter().any(|site| {
                        let base = &facts.sites[*site];
                        let name = base.name.text.as_str();
                        // Every other class of the language itself makes objects.
                        let makes_objects = name != "type"
                            && base.qualifier == Qualifier::None
                            && self.builtin(f, facts.definitions[d].scope, name);
                        // Not found is not known, and then it may be one.
                        let known = || {
                            self.base(f, *site, &mut Trail::unreported())
                                .one()
                                .is_some()
                        };
                        !makes_objects && (base.qualifier == Qualifier::Expression || !known())
                    })
            })
    }

    /// Whether a method of `class`, of a base of it or of a type below it assigns `name`.
    fn replaced(&self, class: Item, name: &str, trail: &mut Trail) -> bool {
        // Also where nothing assigns it yet, and the edge is `inferred` anyway.
        self.note(Key::Replaced(name.to_string()));
        let Some(assigners) = self.assigns.get(name) else {
            return false;
        };
        let above = self.above(class, trail);
        assigners
            .iter()
            .any(|a| above.contains(a) || self.above(*a, trail).contains(&class))
    }

    /// The type and every base of it.
    pub(super) fn above(&self, class: Item, trail: &mut Trail) -> BTreeSet<Item> {
        let mut seen = BTreeSet::from([class]);
        let mut queue = vec![class];
        while let Some(ty) = queue.pop() {
            if let Item::Def(f, d) = ty {
                let written = &self.files[f].facts.definitions[d].name.text;
                self.note(Key::Members(written.clone()));
            }
            for base in self.supertypes(ty, &mut trail.apart()) {
                if let Some(base) = base.one()
                    && seen.insert(base)
                {
                    queue.push(base);
                }
            }
        }
        seen
    }

    /// The methods called `name` that the types below `class` run: from the object, or
    /// with `after`, from `super()` in a method of a Python class.
    fn reached_below(
        &self,
        class: Item,
        name: &str,
        after: bool,
        trail: &mut Trail,
    ) -> (Rc<[Item]>, bool, bool) {
        if let Item::Def(f, d) = class {
            let written = &self.files[f].facts.definitions[d].name.text;
            self.note(Key::Members(written.clone()));
        }
        let key = (class, name.to_string(), after);
        if let Some((below, types)) = self.below.borrow().get(&key) {
            self.keys.borrow_mut().extend(types.iter().cloned());
            let below = below.get(trail);
            return (below.found.clone(), below.hidden, below.unread);
        }
        let mut found = Vec::new();
        let (mut hidden, mut unread) = (false, false);
        let trail = &mut trail.apart();
        // For a trait, what each `impl` of it has, whatever type that is for.
        let impls = self.trait_impls.get(&class).filter(|_| !after);
        for &(file, scope) in impls.into_iter().flatten() {
            let bound = self.files[file].facts.scopes[scope].names.get(name);
            for binding in bound.into_iter().flatten() {
                if let Binding::Definition(d) = binding {
                    found.push(Item::Def(file, *d));
                }
            }
        }
        let noted = self.keys.borrow().len();
        let mut seen = BTreeSet::new();
        let mut queue = vec![class];
        while let Some(ty) = queue.pop() {
            for &below in self.subtypes.get(&ty).into_iter().flatten() {
                if seen.insert(below) {
                    queue.push(below);
                    if let Item::Def(f, d) = below {
                        let written = &self.files[f].facts.definitions[d].name.text;
                        self.note(Key::Members(written.clone()));
                    }
                    // What an instance of a Python subtype runs can be a sibling's method.
                    let members = match self.is_python(below) {
                        true => {
                            let (members, guessed) =
                                self.python_reaches(below, class, name, after, Want::Call, trail);
                            unread |= guessed;
                            members
                        }
                        false => self.own_members(below, name).0,
                    };
                    // A field, or something that is not known, stands in the method's place.
                    let is_method = |i: &Item| self.kind_of(*i) == Some(SymbolKind::Method);
                    hidden |= !members.iter().all(is_method);
                    found.extend(members.into_iter().filter(is_method));
                }
            }
        }
        found.sort();
        found.dedup();
        let found: Rc<[Item]> = found.into();
        // Of what the walk looked up, the members of types: that covers who is a subtype of
        // whom, and many calls ask again.
        let types = self.noted_since(noted, |k| matches!(k, Key::Members(_)));
        let below = super::Below {
            found: found.clone(),
            hidden,
            unread,
        };
        let entry = (Kept::new(below, trail), types.into());
        self.below.borrow_mut().insert(key, entry);
        (found, hidden, unread)
    }

    /// The member that an object of the Python class `object` runs: from itself, or with
    /// `after`, from `super()` in a method of `class`. And whether a base that cannot be read comes
    /// before it, which may have the name too.
    fn python_reaches(
        &self,
        object: Item,
        class: Item,
        name: &str,
        after: bool,
        want: Want,
        trail: &mut Trail,
    ) -> (Vec<Item>, bool) {
        // Each object has limits of its own, so many subtypes do not use up those of the call.
        let trail = &mut trail.apart();
        let skip = match after {
            false => 0,
            true => {
                let order = self.order(object, trail);
                let place = order.and_then(|o| o.iter().position(|a| *a == Ancestor::Class(class)));
                match place {
                    Some(place) => place + 1,
                    None => return (Vec::new(), false),
                }
            }
        };
        let found = self.python_member(object, skip, name, want, trail);
        match found {
            Found::Items(items) => (items, trail.guessed),
            _ => (Vec::new(), false),
        }
    }

    /// `a.name`, where `a` may be a chain.
    fn on_name(
        &self,
        file: usize,
        site: &Site,
        chain: &str,
        call: bool,
        trail: &mut Trail,
    ) -> Answer {
        let language = self.files[file].facts.language;
        let name = site.name.text.as_str();
        let at = site.name.at;
        // Before the dots of a type stand namespaces, which no value hides.
        let in_type = matches!(site.qualifier, Qualifier::TypeMember(_));
        let want = match call {
            true => Want::Call,
            false if in_type => Want::Type,
            false => Want::Value,
        };
        let before = match in_type {
            true => Want::Namespace,
            false => Want::Value,
        };
        if chain == "super" {
            let class = self.self_type(file, site.scope, trail);
            if let Some(class) = class.filter(|c| self.is_python(*c)) {
                return self.python_super(class, name, call, trail);
            }
            let is_static = self.is_in_static(file, site.scope);
            let bases = match class {
                Some(class) if self.has_statics(class) => {
                    self.extended(class, trail).into_iter().collect()
                }
                Some(class) => self.supertypes(class, trail),
                None => Vec::new(),
            };
            let mut external = false;
            for base in bases {
                match base.one() {
                    Some(base) => {
                        let found = match is_static {
                            true => self.static_member(base, name, want, trail),
                            false => self.type_member(base, name, want, trail),
                        };
                        if let Found::Items(items) = found {
                            return self.on_class_chain(base, items, is_static, call, trail);
                        }
                    }
                    None => external |= base == Found::External,
                }
            }
            return match external {
                true => Answer::External,
                false => Answer::Unresolved(Reason::NotFound),
            };
        }
        let mut parts = chain.split('.');
        let head = parts.next().unwrap_or_default();
        let mut found = self.lexical(file, site.scope, head, at, before, trail);
        // A Rust module is not a value, so `x.name` never starts at one.
        for part in parts {
            if let Found::Items(items) = &found
                && items.len() > 1
                && self.may_be_a_module(items)
            {
                found = Found::items(self.in_each(items, part, before, trail));
                if found == Found::Missing {
                    return Answer::Unresolved(Reason::Ambiguous);
                }
                continue;
            }
            found = match found.one() {
                Some(item) => self.member(item, part, before, trail),
                // The type of `x.part` is not known from that of `x`.
                None if matches!(found, Found::Local { .. }) => {
                    return Answer::Unresolved(Reason::UntypedReceiver);
                }
                None => break,
            };
        }
        // What a script declares is had from the global object too, as in `window.load`.
        if found == Found::Missing
            && language == Language::TypeScript
            && is_global_object(head.as_bytes())
            && self.builtin(file, site.scope, head)
        {
            let mut members = chain.split('.').chain([name]);
            let global = members.find(|part| !is_global_object(part.as_bytes()));
            if global.is_some_and(|global| self.is_global(global)) {
                return Answer::Unresolved(Reason::UntypedReceiver);
            }
        }
        match found {
            Found::Local {
                written_type: Some(written),
                full_type,
                scope,
            } => {
                // `new X()` names the value `X`, and a written type names a type.
                let (plain, ty) = match written.strip_prefix("new ") {
                    Some(made) => (made, self.named_type(file, scope, made, at, trail)),
                    None => {
                        let ty = self.annotated_type(file, scope, &written, at, trail);
                        (written.as_str(), ty)
                    }
                };
                // The rules of ZEXP-138 ask about the type with its arguments.
                let full = full_type.as_deref().unwrap_or(&written);
                // `m: ModuleType` or `m = IM(x)`: a module, and not which, whatever the file
                // calls the type or the loader.
                let is_module = |name: &str| name.ends_with("ModuleType") || gives_a_module(name);
                match ty {
                    Found::External | Found::Missing if self.is_of_ours(file, scope, &written) => {
                        Answer::Unresolved(Reason::UntypedReceiver)
                    }
                    Found::External
                        if language == Language::Python
                            && (is_module(plain)
                                || self
                                    .imported_name(file, scope, plain, 0)
                                    .is_some_and(|name| is_module(&name))) =>
                    {
                        Answer::Unresolved(Reason::UntypedReceiver)
                    }
                    Found::External => {
                        only_if(self.still_outside(file, scope, full, name, at, trail))
                    }
                    ty => match ty.one().filter(|i| self.is_instance_of(*i)) {
                        Some(class) => {
                            let first = self.typed(class, name, call, trail);
                            if language != Language::Python {
                                return first;
                            }
                            let others = after_the_first(&written);
                            self.or_of_another(first, &others, file, scope, name, at, trail)
                        }
                        None if ty == Found::Missing && self.builtin(file, scope, plain) => {
                            only_if(self.still_outside(file, scope, full, name, at, trail))
                        }
                        None => Answer::Unresolved(Reason::UntypedReceiver),
                    },
                }
            }
            Found::Local { .. } => Answer::Unresolved(Reason::UntypedReceiver),
            Found::External if !in_type && self.may_hold_ours(file, site.scope, chain) => {
                Answer::Unresolved(Reason::UntypedReceiver)
            }
            Found::External => Answer::External,
            Found::Missing if self.builtin(file, site.scope, head) => {
                match !in_type && self.may_hold_ours(file, site.scope, chain) {
                    true => Answer::Unresolved(Reason::UntypedReceiver),
                    false => only_if(!self.may_be_rebound(file, head)),
                }
            }
            Found::Missing => Answer::Unresolved(Reason::UntypedReceiver),
            Found::Items(items) => {
                let [item] = items[..] else {
                    // A member of a name for two modules may be that of either.
                    let among = match self.may_be_a_module(&items) {
                        true => self.in_each(&items, name, want, trail),
                        false => Vec::new(),
                    };
                    return Answer::Among(Reason::Ambiguous, among);
                };
                if item == Item::Open {
                    return Answer::Unresolved(Reason::UntypedReceiver);
                }
                let kind = self.kind_of(item);
                let module = matches!(kind, None | Some(SymbolKind::Module));
                match self.member(item, name, want, trail) {
                    Found::Items(found) => {
                        // A module's and a class's members are named. An object may change.
                        let evidence = match kind {
                            _ if module || self.has_namespace(item) => Syntactic,
                            Some(k) if Self::is_type(k) && language != Language::Rust => Syntactic,
                            _ => Inferred,
                        };
                        match found[..] {
                            // The class is named, so no class below it is meant.
                            [one] if self.has_statics(item) => {
                                // What a field or a variable holds is not known anyway.
                                let holds = self.is_property(one)
                                    || matches!(
                                        self.kind_of(one),
                                        Some(
                                            SymbolKind::Field
                                                | SymbolKind::Constant
                                                | SymbolKind::Variable
                                        )
                                    );
                                match call && !holds && self.replaced(item, name, trail) {
                                    true => Answer::Among(Reason::FunctionValue, vec![one]),
                                    false if !in_type => {
                                        self.on_class_chain(item, found, true, call, trail)
                                    }
                                    false => Answer::To(vec![one], evidence),
                                }
                            }
                            [one] if !module => {
                                let used = Used::of(call);
                                self.on_instance(item, vec![one], name, used, evidence, trail)
                            }
                            _ => Answer::To(found, evidence),
                        }
                    }
                    Found::External => Answer::External,
                    _ if module => Answer::Unresolved(Reason::NotFound),
                    // `@value.setter` calls a method of the property itself.
                    _ if language == Language::Python
                        && self.is_property(item)
                        && PROPERTY_MEMBERS.contains(&name) =>
                    {
                        Answer::External
                    }
                    _ => Answer::Unresolved(Reason::UntypedReceiver),
                }
            }
        }
    }

    /// The written member remains a possible target when the chain can supply an unknown one.
    fn on_class_chain(
        &self,
        class: Item,
        items: Vec<Item>,
        statics: bool,
        call: bool,
        trail: &mut Trail,
    ) -> Answer {
        if let [item] = items[..]
            && self.unread_on_class_chain(class, item, statics, trail)
        {
            return if !call || self.is_direct_call(item) {
                Answer::Dispatch(item, Vec::new(), Inferred)
            } else {
                // `emit_call` records the read and leaves the call of its value open.
                Answer::To(items, Inferred)
            };
        }
        Answer::To(items, Syntactic)
    }

    fn may_be_a_module(&self, items: &[Item]) -> bool {
        let is_module = |i: &Item| matches!(self.kind_of(*i), None | Some(SymbolKind::Module));
        items.iter().any(is_module)
    }

    /// What `name` is in any of these.
    fn in_each(&self, items: &[Item], name: &str, want: Want, trail: &mut Trail) -> Vec<Item> {
        let mut all = Vec::new();
        for item in items {
            if let Found::Items(found) = self.member(*item, name, want, trail) {
                all.extend(found);
            }
        }
        all.sort();
        all.dedup();
        all
    }

    /// `super().name` of a Python class: what comes after the class in the order of the
    /// object's class, which may be a subtype.
    fn python_super(&self, class: Item, name: &str, call: bool, trail: &mut Trail) -> Answer {
        let want = match call {
            true => Want::Call,
            false => Want::Value,
        };
        let Found::Items(items) = self.python_member(class, 1, name, want, trail) else {
            let order = self.order(class, trail);
            let outside = order
                .iter()
                .flat_map(|o| o.iter())
                .any(|a| matches!(a, Ancestor::Unknown(_, _, true)));
            if !outside {
                return Answer::Unresolved(Reason::NotFound);
            }
            // A subtype can put a class of the snapshot after this one, before the base from
            // outside, as a mixin is meant to be used.
            let (reached, in_doubt) = match call {
                true => {
                    let (reached, hidden, unread) = self.reached_below(class, name, true, trail);
                    (reached, hidden || unread)
                }
                false => self.held_below(class, name, true, trail),
            };
            return match reached.is_empty() {
                false => Answer::Among(Reason::Ambiguous, reached.to_vec()),
                true => only_if(!in_doubt),
            };
        };
        let [item] = items[..] else {
            return Answer::To(items, Syntactic);
        };
        if item == Item::Open {
            return Answer::To(items, Syntactic);
        }
        // In an object of a subtype, another class can come in between.
        let (reached, mut hidden, mut in_doubt) = match call {
            true => self.reached_below(class, name, true, trail),
            false => {
                let (held, in_doubt) = self.held_below(class, name, true, trail);
                (held, false, in_doubt)
            }
        };
        let adrift = self.adrift_below(class, item, name, true, want, trail);
        in_doubt |= !adrift.is_empty();
        hidden |= call && !adrift.iter().all(|i| self.is_method(*i));
        let others: Vec<Item> = reached.iter().copied().filter(|o| *o != item).collect();
        match others.is_empty() {
            // A field there can hold any function.
            true if hidden && self.is_run(item) => Answer::Dispatch(item, others, Inferred),
            true if in_doubt => Answer::To(items, Inferred),
            true => Answer::To(items, Syntactic),
            false if call => Answer::Dispatch(item, others, Inferred),
            false => Answer::To(items, Inferred),
        }
    }

    fn is_direct_call(&self, item: Item) -> bool {
        use SymbolKind::*;
        !self.is_property(item)
            && matches!(
                self.kind_of(item),
                Some(Function | Method | Class | Struct | EnumMember | Macro)
            )
    }

    /// The edges of a call. A target that only holds a function is named, and the function that
    /// runs is not known.
    fn emit_call(
        &self,
        name: &Token,
        from: Option<DefinitionId>,
        answer: Answer,
        qualified: bool,
        out: &mut Vec<Edge>,
    ) {
        if let Answer::Each(answers) = answer {
            for answer in answers {
                self.emit_call(name, from, answer, qualified, out);
            }
            return;
        }
        if let Answer::To(items, evidence) = &answer
            && let [item] = items[..]
            && item != Item::Open
            && !self.is_direct_call(item)
        {
            let answer = Answer::To(items.clone(), *evidence);
            self.emit_site(
                EdgeKind::References,
                name,
                from,
                answer,
                qualified,
                false,
                out,
            );
            let answer = Answer::Unresolved(Reason::FunctionValue);
            self.emit(EdgeKind::Calls, name, from, answer, out);
            return;
        }
        self.emit_site(EdgeKind::Calls, name, from, answer, qualified, false, out);
    }

    /// `export * from` and `from x import *` name no symbol. The edge says which module they
    /// pass on, so that what uses this one whole is known to reach that one (ZEXP-107).
    fn star_edge(&self, file: usize, import: &Import, out: &mut Vec<Edge>) {
        let language = self.files[file].facts.language;
        let trail = &mut Trail::of_an_edge();
        let found = match language {
            Language::Python => self.python_module(file, &import.module),
            Language::TypeScript if import.re_export => {
                self.typescript_module(file, &import.module, trail)
            }
            // A Rust module is no value, so none is passed on.
            _ => return,
        };
        let super::modules::Module::Found { item, .. } = found else {
            return;
        };
        let package = self.files[file].path.ends_with("__init__.py");
        let kind = match language == Language::TypeScript || package {
            true => EdgeKind::ReExports,
            false => EdgeKind::Imports,
        };
        let name = Token {
            text: import.module.clone(),
            at: import.at,
        };
        self.emit(kind, &name, None, Answer::To(vec![item], Syntactic), out);
        self.doubt(trail, out);
    }

    fn emit(
        &self,
        kind: EdgeKind,
        name: &Token,
        from: Option<DefinitionId>,
        answer: Answer,
        out: &mut Vec<Edge>,
    ) {
        self.emit_site(kind, name, from, answer, false, false, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_site(
        &self,
        kind: EdgeKind,
        name: &Token,
        from: Option<DefinitionId>,
        answer: Answer,
        qualified: bool,
        is_type: bool,
        out: &mut Vec<Edge>,
    ) {
        if let Answer::Each(answers) = answer {
            for answer in answers {
                self.emit_site(kind, name, from, answer, qualified, is_type, out);
            }
            return;
        }
        let targets = |items: &[Item]| items.iter().filter_map(|i| self.target(*i)).collect();
        let among = |reason, items: &[Item]| {
            let outcome = Outcome::Unresolved {
                reason,
                candidates: targets(items),
                complete: false,
            };
            (outcome, EvidenceClass::Unresolved)
        };
        let meant = match &answer {
            Answer::To(items, _) | Answer::Among(_, items) | Answer::Offered(_, items) => {
                &items[..]
            }
            Answer::Dispatch(_, candidates, _) => candidates,
            _ => &[],
        };
        for item in meant {
            if let Item::Dir(folder) = item {
                self.folders.borrow_mut().insert(FolderUse {
                    at: name.at,
                    folder: self.python_dirs[*folder].clone(),
                    name: matches!(kind, EdgeKind::Imports | EdgeKind::ReExports)
                        .then(|| name.text.clone()),
                    whole: false,
                });
            }
        }
        let replaced = matches!(kind, EdgeKind::Calls | EdgeKind::References)
            && !is_type
            && match &answer {
                Answer::To(items, Syntactic | Inferred) => {
                    items.iter().any(|i| self.may_be_replaced(*i, qualified))
                }
                Answer::Dispatch(to, _, Syntactic | Inferred) => {
                    self.may_be_replaced(*to, qualified)
                }
                _ => false,
            };
        let is_module =
            |i: &Item| matches!(i, Item::File(_)) || self.kind_of(*i) == Some(SymbolKind::Module);
        // Whether the name here may stand for a module.
        let whole = match &answer {
            Answer::To(items, _) | Answer::Among(_, items) => items.iter().any(is_module),
            Answer::Dispatch(to, candidates, _) => {
                is_module(to) || candidates.iter().any(is_module)
            }
            _ => false,
        };
        let only_offered = matches!(answer, Answer::Offered(..));
        let (outcome, class) = match answer {
            // Each of them is an edge of its own, above.
            Answer::Nothing | Answer::Each(_) => return,
            Answer::Among(reason, items) => among(reason, &items),
            Answer::Offered(reason, items) => {
                let mut candidates: Vec<Target> = targets(&items);
                candidates.sort();
                candidates.dedup();
                let outcome = Outcome::Unresolved {
                    reason,
                    candidates,
                    complete: true,
                };
                (outcome, EvidenceClass::Unresolved)
            }
            Answer::External => (Outcome::External, Syntactic),
            Answer::Unresolved(reason) => (
                Outcome::Unresolved {
                    reason,
                    candidates: Vec::new(),
                    complete: false,
                },
                EvidenceClass::Unresolved,
            ),
            Answer::To(items, class) => match items[..] {
                [item] if item != Item::Open => match self.target(item) {
                    Some(to) => (Outcome::Exact { to }, class),
                    None => return,
                },
                _ => among(Reason::Ambiguous, &items),
            },
            Answer::Dispatch(to, candidates, class) => {
                let Some(to) = self.target(to) else { return };
                // An implementation that a macro or a later file makes would not be listed.
                let outcome = Outcome::Dispatch {
                    to,
                    candidates: targets(&candidates),
                    complete: false,
                };
                (outcome, class)
            }
        };
        let open_for_escaped =
            replaced && matches!(outcome, Outcome::Exact { .. } | Outcome::Dispatch { .. });
        let class = match replaced && class == Syntactic {
            true => Inferred,
            false => class,
        };
        out.push(Edge {
            kind,
            name: name.clone(),
            alias: None,
            from,
            outcome,
            whole,
            class,
            only_offered,
            open_for_escaped,
        });
    }

    fn import_edges(&self, file: usize, id: usize, import: &Import, out: &mut Vec<Edge>) {
        // `mod x;` declares its module.
        if self.mod_child(file, id).is_some() {
            return;
        }
        if import.local_name.is_none() && import.member.is_none() {
            self.star_edge(file, import, out);
            return;
        }
        let facts = self.files[file].facts;
        let token = match (&import.member, &import.local_name) {
            // `import x from "./m"` names its target `x`.
            (Some(m), Some(l)) if m.text == "default" && m.at == l.at => l,
            (Some(m), _) => m,
            (None, Some(l)) => l,
            (None, None) => return,
        };
        let trail = &mut Trail::of_an_edge();
        let found = match (&import.member, facts.language) {
            // `import a.b` imports `a.b`, though the name it binds is `a`.
            (None, Language::Python) => match self.python_module(file, &import.module) {
                Module::Found { item, .. } => Found::Items(vec![item]),
                Module::External => Found::External,
                Module::Missing => Found::Missing,
            },
            _ => self.import(file, id, trail),
        };
        // What others call each target.
        let called: Vec<String> = match &found {
            Found::Items(items) => items.iter().map(|i| self.simple_name(*i)).collect(),
            _ => import.member.iter().map(|m| m.text.clone()).collect(),
        };
        let package = self.files[file].path.ends_with("__init__.py");
        let kind = match import.re_export && (facts.language != Language::Python || package) {
            true => EdgeKind::ReExports,
            false if import.reads => EdgeKind::References,
            false => EdgeKind::Imports,
        };
        let from = match import.reads {
            true => self.enclosing(file, import.scope),
            false => None,
        };
        match found {
            Found::Items(items) => {
                // Rust imports every namespace that has the name.
                let apart = facts.language == Language::Rust
                    && items.iter().enumerate().all(|(i, a)| {
                        items[i + 1..]
                            .iter()
                            .all(|b| self.kind_of(*a) != self.kind_of(*b))
                    });
                if apart || self.are_meanings(&items) {
                    for item in items {
                        self.emit(kind, token, from, Answer::To(vec![item], Syntactic), out);
                    }
                } else {
                    self.emit(kind, token, from, Answer::To(items, Syntactic), out);
                }
            }
            Found::External => {
                // Under another name, its uses do not say what they are uses of.
                let member = import.member.as_ref().map(|m| m.text.as_str());
                let local = import.local_name.as_ref().map(|l| l.text.as_str());
                let is_put = member
                    .is_some_and(|m| local != Some(m) && self.is_put_outside(facts.language, m));
                let answer = match is_put {
                    true => Answer::Unresolved(Reason::UntypedReceiver),
                    false => Answer::External,
                };
                self.emit(kind, token, from, answer, out);
            }
            Found::Local { .. } => {}
            Found::Missing => {
                let answer = Answer::Unresolved(Reason::NotFound);
                self.emit(kind, token, from, answer, out);
            }
        }
        self.doubt(trail, out);
        let Some(local) = &import.local_name else {
            return;
        };
        // `import a.b` names the package `a`, not what it imports.
        let head = import.member.is_none()
            && facts.language == Language::Python
            && import.module.split('.').next() == Some(local.text.as_str());
        if !head && !called.is_empty() && !called.contains(&local.text) {
            for edge in out {
                edge.alias = Some(local.clone());
            }
            let folders = self.folders.take().into_iter().map(|mut used| {
                if used.at == token.at && used.name.is_some() {
                    used.name = Some(local.text.clone());
                }
                used
            });
            let folders = folders.collect();
            self.folders.replace(folders);
        }
    }

    /// `require("./m")` imports the module, whatever the file then does with it.
    fn required_edges(&self, file: usize, out: &mut Vec<Edge>) {
        let facts = self.files[file].facts;
        for path in &facts.modules.required {
            self.keys.borrow_mut().clear();
            // How a path names the file itself.
            let own = match facts.language {
                Language::Python => "__name__",
                _ => "",
            };
            let trail = &mut Trail::of_an_edge();
            let module = match facts.language {
                _ if path.text == own => {
                    let item = Item::File(file);
                    let answer = Answer::To(vec![item], Syntactic);
                    self.emit(EdgeKind::Imports, path, None, answer, out);
                    continue;
                }
                Language::Python => self.python_module(file, &path.text),
                _ => self.typescript_module(file, &path.text, trail),
            };
            let keys = self.keys.take();
            self.record(path.at, &keys);
            if let super::modules::Module::Found { item, .. } = module {
                let answer = Answer::To(vec![item], Syntactic);
                let mut edges = Vec::new();
                self.emit(EdgeKind::Imports, path, None, answer, &mut edges);
                self.doubt(trail, &mut edges);
                out.extend(edges);
            }
        }
    }

    /// Whether `at` starts an `import a = b.c` whose `c` is a type, so that passing `a` on hands
    /// on nothing of `b`. A value, or what cannot be followed, may hand on a module or a symbol.
    fn aliases_a_type(&self, file: usize, at: Position) -> bool {
        let facts = self.files[file].facts;
        let Some(target) = facts.modules.aliased.iter().find(|t| t.at == at) else {
            return false;
        };
        let mut parts = target.text.split('.');
        let head = parts.next().unwrap_or_default();
        let site = facts.sites.iter().find(|s| s.name.at == at);
        let scope = site.map_or(0, |s| s.scope);
        // Not found is no type, so the module still counts as passed on.
        let trail = &mut Trail::unreported();
        let mut reached = self.lexical(file, scope, head, at, Want::Namespace, trail);
        for part in parts {
            let Some(item) = reached.one() else {
                return false;
            };
            reached = self.member(item, part, Want::Any, trail);
        }
        let is_type = |i: &Item| {
            let kind = self.kind_of(*i);
            matches!(kind, Some(SymbolKind::Interface | SymbolKind::TypeAlias))
        };
        matches!(&reached, Found::Items(items) if items.iter().all(is_type))
    }

    /// `export { a as b }` and `export default a`.
    fn export_edges(&self, file: usize, out: &mut Vec<Edge>) {
        let facts = self.files[file].facts;
        for export in facts.exports.iter().filter(|e| e.clause) {
            self.keys.borrow_mut().clear();
            let trail = &mut Trail::of_an_edge();
            let local = &export.local;
            let bound = facts.scopes[export.scope].names.get(&local.text);
            let imported = bound
                .into_iter()
                .flatten()
                .any(|b| matches!(b, Binding::Import(_)));
            let kind = match imported {
                true => EdgeKind::ReExports,
                false => EdgeKind::References,
            };
            let found = self.lexical(file, export.scope, &local.text, local.at, Want::Any, trail);
            let answers = match found {
                Found::Items(items) if self.are_meanings(&items) => items
                    .into_iter()
                    .map(|item| Answer::To(vec![item], Syntactic))
                    .collect(),
                Found::Items(items) => vec![Answer::To(items, Syntactic)],
                Found::External => vec![Answer::External],
                Found::Local { .. } => Vec::new(),
                Found::Missing => vec![self.unknown(file, export.scope, local)],
            };
            let mut edges = Vec::new();
            for answer in answers {
                self.emit(kind, local, None, answer, &mut edges);
            }
            self.doubt(trail, &mut edges);
            for edge in &mut edges {
                let other = export.exported.text != local.text;
                if other && export.exported.text != "default" {
                    edge.alias = Some(export.exported.clone());
                }
            }
            let keys = self.keys.take();
            self.record(local.at, &keys);
            out.append(&mut edges);
        }
    }

    /// A method that fulfils or replaces one of a supertype's.
    fn override_edges(&self, file: usize, out: &mut Vec<Edge>) {
        let facts = self.files[file].facts;
        for (id, method) in facts.definitions.iter().enumerate() {
            let scope: ScopeId = method.scope;
            if method.kind != SymbolKind::Method || facts.scopes[scope].kind != ScopeKind::Type {
                continue;
            }
            self.keys.borrow_mut().clear();
            let trail = &mut Trail::of_an_edge();
            let name = &method.name.text;
            let here = &facts.scopes[scope];
            let supers: Vec<Item> = match (here.definition, facts.language) {
                // An `impl Trait for Type` block overrides the trait's.
                (None, _) => here
                    .bases
                    .first()
                    .and_then(|of| {
                        let outside = here.parent?;
                        let at = Position { line: 1, column: 1 };
                        self.named_type(file, outside, of, at, trail).one()
                    })
                    .into_iter()
                    .collect(),
                (Some(_), Language::Rust) => Vec::new(),
                // A class that is only implemented hands on nothing of its own.
                (Some(class), _) if method.is_static => self
                    .extended(Item::Def(file, class), trail)
                    .and_then(|base| base.one())
                    .into_iter()
                    .collect(),
                (Some(class), _) => self
                    .supertypes(Item::Def(file, class), trail)
                    .iter()
                    .filter_map(Found::one)
                    .collect(),
            };
            let overridden = supers.into_iter().find_map(|base| {
                let found = match method.is_static {
                    true => self.static_member(base, name, Want::Call, trail),
                    false => self.type_member(base, name, Want::Call, trail),
                };
                match found {
                    Found::Items(items) => {
                        // One of several is a guess.
                        trail.guessed |= items.len() > 1;
                        items
                            .into_iter()
                            .find(|i| self.kind_of(*i) == Some(SymbolKind::Method))
                    }
                    _ => None,
                }
            });
            let mut edges = Vec::new();
            // A method that a limit hides may be replaced here.
            let answer = match overridden {
                Some(overridden) => Some(Answer::To(vec![overridden], Syntactic)),
                None if trail.is_limited() => Some(Answer::Unresolved(Reason::NotFound)),
                None => None,
            };
            if let Some(answer) = answer {
                self.emit(
                    EdgeKind::Overrides,
                    &method.name,
                    Some(id),
                    answer,
                    &mut edges,
                );
                self.doubt(trail, &mut edges);
            }
            let keys = self.keys.take();
            self.record(method.name.at, &keys);
            out.append(&mut edges);
        }
    }
}

/// ZEXP-138 is held here. The checks that say a use is `external` are the ones from before it,
/// and only where one of them does so are its own rules asked, as `rule`. They can turn that
/// `external` into an open use, and can do nothing else.
fn only_if(rule: bool) -> Answer {
    match rule {
        true => Answer::External,
        false => Answer::Unresolved(Reason::UntypedReceiver),
    }
}

/// Whether a Python call written as `callee` gives a module.
fn gives_a_module(callee: &str) -> bool {
    let (of, last) = callee.rsplit_once('.').unwrap_or(("", callee));
    matches!(
        last,
        // `getattr` gives whatever the name holds, also a module.
        "import_module" | "__import__" | "module_from_spec" | "run_module" | "run_path" | "getattr"
    ) || matches!(last, "get" | "pop" | "setdefault") && of.ends_with("modules")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-COV-003, ZEXP-116: where a lookup was cut off, an edge that named all that can run
    /// there no longer says so.
    #[test]
    fn exp_cov_003_a_cut_off_lookup_takes_back_that_only_the_offered_can_run() {
        let to = Target {
            path: "a.ts".to_owned(),
            qualified_name: "load".to_owned(),
        };
        let mut edges = vec![Edge {
            kind: EdgeKind::Calls,
            name: Token {
                text: "all".to_owned(),
                at: Position { line: 1, column: 1 },
            },
            alias: None,
            from: None,
            outcome: Outcome::Unresolved {
                reason: Reason::ComputedName,
                candidates: vec![to.clone()],
                complete: true,
            },
            class: EvidenceClass::Unresolved,
            whole: false,
            only_offered: true,
            open_for_escaped: false,
        }];
        leave_open(&mut edges);
        assert_eq!(edges.len(), 1);
        assert!(!edges[0].only_offered);
        assert_eq!(
            edges[0].outcome,
            Outcome::Unresolved {
                reason: Reason::ComputedName,
                candidates: vec![to],
                complete: false,
            }
        );
    }
}
