//! Which statement binds a Python name, for the names of a file or class body that more than
//! one statement binds: the table "Python names that are bound more than once" in
//! `docs/design/graph-semantics.md` (EXP-ACC-001).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use tree_sitter::Node;

use super::{Builder, MAX_DEPTH, children};
use crate::facts::{
    Bound, DefinitionId, FileFacts, ImportId, Language, Means, Position, Rebound, ScopeId,
    ScopeKind, Span,
};
use crate::resolve::builtins;

/// The statements of one file or class body, or of one function.
#[derive(Default)]
struct Body {
    names: BTreeMap<String, Vec<Bound>>,
    stars: Vec<Bound>,
    loops: Vec<Span>,
    /// The names in its `global` statements.
    globals: BTreeSet<String>,
}

struct Pass<'s> {
    src: &'s [u8],
    /// Whether an expression in the file can bind a name.
    walrus: bool,
    /// What each name in a declaration declares.
    definitions: HashMap<Position, DefinitionId>,
    imports: HashMap<Position, ImportId>,
    /// The bodies of the file and of each class, with their scopes.
    bodies: Vec<(ScopeId, Body)>,
    /// What functions and class bodies bind through `global`.
    through_global: BTreeMap<String, Vec<Bound>>,
    /// Names that a scope binds through `global`, and so not for itself.
    not_own: Vec<(ScopeId, String)>,
}

/// Where a statement stands.
#[derive(Clone, Copy)]
struct Place {
    /// The innermost block under a condition.
    block: Option<Span>,
    /// The start of the outermost function or class around it, for a `global` in there.
    outer: Option<Position>,
    depth: u32,
}

/// Fills in `facts.rebound`.
pub(super) fn record(facts: &mut FileFacts, src: &[u8], root: Node) {
    let mut definitions = HashMap::new();
    for (d, definition) in facts.definitions.iter().enumerate() {
        definitions.insert(definition.name.at, d);
        definitions.extend(definition.declarations.iter().map(|more| (more.at, d)));
    }
    let of = |(i, import): (ImportId, &crate::facts::Import)| {
        let at = import.local_name.as_ref().map_or(import.at, |l| l.at);
        (at, i)
    };
    let mut pass = Pass {
        src,
        walrus: has(src, b":="),
        definitions,
        imports: facts.imports.iter().enumerate().map(of).collect(),
        bodies: Vec::new(),
        through_global: BTreeMap::new(),
        not_own: Vec::new(),
    };
    let mut file = Body::default();
    let place = Place {
        block: None,
        outer: None,
        depth: 0,
    };
    for statement in children(root) {
        pass.visit(facts, statement, place, &mut file);
    }
    // `global` in a file's own code says nothing new.
    file.globals.clear();
    for (name, bound) in std::mem::take(&mut pass.through_global) {
        file.names.entry(name).or_default().extend(bound);
    }
    pass.bodies.push((0, file));
    pass.bodies.sort_by_key(|(scope, _)| *scope);
    for (scope, name) in pass.not_own {
        facts.scopes[scope].names.remove(&name);
    }
    for (scope, body) in pass.bodies {
        let mut names = body.names;
        names.retain(|name, bound| {
            if !name.starts_with('_') {
                bound.extend(body.stars.iter().cloned());
            }
            bound.sort_by_key(|b| b.from);
            let builtin = builtins::is_builtin(Language::Python, name);
            // A builtin that only some function replaces is no variable of the file, and an
            // attribute that may be left out leaves the one of a base class.
            is_in_doubt(bound, builtin || scope != 0)
                || builtin && bound.iter().any(|b| b.through_global)
                || scope != 0 && bound.iter().all(|b| b.block.is_some())
        });
        if !names.is_empty() {
            facts.rebound.push(Rebound {
                scope,
                names,
                loops: body.loops,
            });
        }
    }
}

/// Whether it is not plain what the name means: more than one thing is bound, or one in a
/// function through `global`, and a definition or an import is among them. A name that is only
/// ever assigned is one variable. `hides` says that the name means something else as long as
/// nothing has bound it: a builtin, or what a class inherits or has around it. Then one binding
/// that may not have run is enough.
fn is_in_doubt(bound: &[Bound], hides: bool) -> bool {
    let differs =
        |b: &Bound| b.means != bound[0].means || b.means == Means::Other || b.through_global;
    let unsure = |b: &Bound| hides && b.block.is_some();
    let named = bound.iter().any(|b| b.means != Means::Other);
    named && bound.iter().any(|b| differs(b) || unsure(b))
}

fn has(src: &[u8], word: &[u8]) -> bool {
    src.windows(word.len()).any(|w| w == word)
}

fn end(node: Node) -> Position {
    let end = node.end_position();
    Position {
        line: end.row as u32 + 1,
        column: end.column as u32 + 1,
    }
}

fn span(node: Node) -> Span {
    Span {
        from: Builder::position(node),
        to: end(node),
    }
}

impl Pass<'_> {
    fn text(&self, node: Node) -> String {
        String::from_utf8_lossy(&self.src[node.byte_range()]).into_owned()
    }

    fn bind(&self, body: &mut Body, name: Node, from: Position, means: Means, place: Place) {
        let bound = Bound {
            from,
            inside: from,
            means,
            block: place.block,
            through_global: false,
        };
        body.names.entry(self.text(name)).or_default().push(bound);
    }

    /// Every name in the target of an assignment, a `for`, a `with` or an `except`.
    fn targets(&self, body: &mut Body, target: Node, from: Position, place: Place) {
        match target.kind() {
            "identifier" => self.bind(body, target, from, Means::Other, place),
            // `a.b = ..` and `a[b] = ..` bind no name.
            "attribute" | "subscript" => {}
            _ if place.depth > MAX_DEPTH => {}
            _ => {
                let place = Place {
                    depth: place.depth + 1,
                    ..place
                };
                for child in children(target) {
                    self.targets(body, child, from, place);
                }
            }
        }
    }

    /// A pattern of `case`: a bare name binds, and a dotted one or a class is a value.
    fn captures(&self, body: &mut Body, pattern: Node, place: Place) {
        let from = end(pattern);
        match pattern.kind() {
            "identifier" => self.bind(body, pattern, from, Means::Other, place),
            "dotted_name" if pattern.named_child_count() == 1 => {
                self.bind(body, pattern, from, Means::Other, place);
            }
            "dotted_name" => {}
            _ if place.depth > MAX_DEPTH => {}
            kind => {
                let place = Place {
                    depth: place.depth + 1,
                    ..place
                };
                let skip = usize::from(matches!(kind, "class_pattern" | "keyword_pattern"));
                for child in children(pattern).into_iter().skip(skip) {
                    self.captures(body, child, place);
                }
            }
        }
    }

    /// The body of a function or class, whose names are its own unless `global` says else.
    fn inner(&mut self, facts: &FileFacts, node: Node, scope: Option<ScopeId>, place: Place) {
        let mut body = Body::default();
        let outer = place.outer.unwrap_or_else(|| Builder::position(node));
        let inside = Place {
            block: None,
            outer: Some(outer),
            depth: place.depth,
        };
        // Most functions hold neither.
        let text = &self.src[node.byte_range()];
        let is_function = node.kind() == "function_definition";
        if is_function && !has(text, b"global") && !has(text, b"class") {
            return;
        }
        if let Some(statements) = node.child_by_field_name("body") {
            self.visit(facts, statements, inside, &mut body);
        }
        for name in &body.globals {
            let Some(bound) = body.names.remove(name) else {
                continue;
            };
            self.not_own.extend(scope.map(|s| (s, name.clone())));
            let through = bound.into_iter().map(|b| Bound {
                from: outer,
                inside: outer,
                block: None,
                through_global: true,
                means: b.means,
            });
            let all = self.through_global.entry(name.clone()).or_default();
            all.extend(through);
        }
        if let Some(scope) = scope
            && facts.scopes[scope].kind == ScopeKind::Type
        {
            self.bodies.push((scope, body));
        }
    }

    fn visit(&mut self, facts: &FileFacts, node: Node, place: Place, body: &mut Body) {
        if place.depth > MAX_DEPTH {
            return;
        }
        let place = Place {
            depth: place.depth + 1,
            ..place
        };
        let within = |node: Node| Place {
            block: Some(span(node)),
            ..place
        };
        let kind = node.kind();
        let statement = kind.ends_with("_statement")
            || kind.ends_with("_clause")
            || kind.ends_with("_definition")
            || matches!(
                kind,
                "assignment" | "augmented_assignment" | "block" | "with_item" | "as_pattern"
            );
        if !statement && !self.walrus {
            return;
        }
        match kind {
            "decorated_definition" => {
                let outer = place.outer.unwrap_or_else(|| Builder::position(node));
                for child in children(node) {
                    let place = Place {
                        outer: match child.kind() {
                            "decorator" => place.outer,
                            _ => Some(outer),
                        },
                        ..place
                    };
                    self.visit(facts, child, place, body);
                }
            }
            "function_definition" | "class_definition" => {
                let parts = ["parameters", "return_type", "superclasses"];
                for part in parts.iter().filter_map(|p| node.child_by_field_name(p)) {
                    self.visit(facts, part, place, body);
                }
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                let definition = self.definitions.get(&Builder::position(name)).copied();
                let scope = definition.and_then(|d| facts.definitions[d].body);
                self.inner(facts, node, scope, place);
                let decorated = node
                    .parent()
                    .is_some_and(|p| p.kind() == "decorated_definition");
                // Its own code runs after the name is bound, unless a decorator or the class
                // body calls it before.
                let early = !decorated && node.kind() == "function_definition";
                let bound = Bound {
                    from: end(node),
                    inside: match early {
                        true => Builder::position(name),
                        false => end(node),
                    },
                    means: definition.map_or(Means::Other, Means::Definition),
                    block: place.block,
                    through_global: false,
                };
                body.names.entry(self.text(name)).or_default().push(bound);
            }
            // The names of these are their own.
            "lambda" => {}
            "global_statement" => {
                let names = children(node).into_iter().map(|n| self.text(n));
                body.globals.extend(names);
            }
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                self.import(node, place, body);
            }
            "assignment" | "augmented_assignment" => {
                for child in children(node) {
                    if Some(child) != node.child_by_field_name("left") {
                        self.visit(facts, child, place, body);
                    }
                }
                let left = node.child_by_field_name("left");
                // `x: int` alone binds nothing.
                if let Some(left) = left.filter(|_| node.child_by_field_name("right").is_some()) {
                    self.targets(body, left, end(node), place);
                }
            }
            "named_expression" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.bind(body, name, end(node), Means::Other, within(node));
                }
                if let Some(value) = node.child_by_field_name("value") {
                    self.visit(facts, value, place, body);
                }
            }
            "delete_statement" => {
                for child in children(node) {
                    self.targets(body, child, end(node), place);
                }
            }
            "type_alias_statement" => {
                let name = node.child_by_field_name("left").or(node.named_child(0));
                if let Some(name) = name {
                    let name = first_identifier(name);
                    let definition = self.definitions.get(&Builder::position(name));
                    let means = definition.map_or(Means::Other, |d| Means::Definition(*d));
                    self.bind(body, name, end(node), means, place);
                }
            }
            "for_statement" => {
                // What it goes through is read once, before the first round.
                body.loops
                    .extend(node.child_by_field_name("body").map(span));
                let left = node.child_by_field_name("left");
                if let (Some(left), Some(run)) = (left, node.child_by_field_name("body")) {
                    self.targets(body, left, Builder::position(run), within(run));
                }
                for child in children(node).into_iter().filter(|c| Some(*c) != left) {
                    self.visit(facts, child, place, body);
                }
            }
            "while_statement" => {
                body.loops.push(span(node));
                self.each(facts, node, place, body);
            }
            // The target is bound before the next item of the `with` is read.
            "with_statement" => self.each(facts, node, within(node), body),
            "except_clause" | "except_group_clause" => {
                self.each(facts, node, within(node), body);
            }
            "as_pattern" => {
                self.each(facts, node, place, body);
                if let Some(alias) = node.child_by_field_name("alias") {
                    self.targets(body, alias, end(node), place);
                }
            }
            "case_clause" => {
                for child in children(node) {
                    match child.kind() {
                        "case_pattern" => self.captures(body, child, within(node)),
                        _ => self.visit(facts, child, within(node), body),
                    }
                }
            }
            // The suite of an `if`, a `try`, a loop and so on. A function's or class's own
            // body has no condition around it.
            "block" => {
                let owner = node.parent().map(|p| p.kind());
                let own = matches!(owner, Some("function_definition" | "class_definition"));
                let place = if own { place } else { within(node) };
                self.each(facts, node, place, body);
            }
            _ => self.each(facts, node, place, body),
        }
    }

    fn each(&mut self, facts: &FileFacts, node: Node, place: Place, body: &mut Body) {
        for child in children(node) {
            self.visit(facts, child, place, body);
        }
    }

    fn import(&self, node: Node, place: Place, body: &mut Body) {
        let module = node.child_by_field_name("module_name");
        for child in children(node).into_iter().filter(|c| Some(*c) != module) {
            let local = match child.kind() {
                "dotted_name" => child.named_child(0),
                "aliased_import" => child.child_by_field_name("alias"),
                "wildcard_import" => {
                    // The import stands at the module's path or at the star.
                    let at = [Some(child), module].into_iter().flatten();
                    let mut at = at.map(Builder::position);
                    if let Some(id) = at.find_map(|at| self.imports.get(&at)) {
                        body.stars.push(Bound {
                            from: end(node),
                            inside: end(node),
                            means: Means::Star(*id),
                            block: place.block,
                            through_global: false,
                        });
                    }
                    continue;
                }
                _ => None,
            };
            let Some(local) = local else { continue };
            let import = self.imports.get(&Builder::position(local));
            let means = import.map_or(Means::Other, |i| Means::Import(*i));
            self.bind(body, local, end(node), means, place);
        }
    }
}

fn first_identifier(node: Node) -> Node {
    let mut at = node;
    while at.kind() != "identifier"
        && let Some(child) = at.named_child(0)
    {
        at = child;
    }
    at
}
