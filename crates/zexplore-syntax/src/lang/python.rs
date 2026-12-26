use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::{Builder, MAX_DEPTH, children, line_of};
use crate::computed::is_plain_string;
use crate::facts::{
    Binding, Dataclass, Holds, Position, Qualifier, ScopeId, ScopeKind, SiteKind, SymbolKind,
};

pub(super) fn walk(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    visit(b, node, scope, depth, None);
}

/// The name that a definition, decorated or not, declares.
fn declared(b: &Builder, node: Node) -> Option<String> {
    let node = match node.kind() {
        "decorated_definition" => node.child_by_field_name("definition")?,
        _ => node,
    };
    matches!(node.kind(), "function_definition" | "class_definition")
        .then(|| node.child_by_field_name("name").map(|n| b.text(n)))
        .flatten()
}

/// What a decorator makes of a function in a class body.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Accessor {
    /// `@property`
    First,
    /// `@name.setter` or `@name.deleter`, where `name` is the function's own name.
    More,
}

fn accessor(b: &Builder, decorator: Node, name: &str) -> Option<Accessor> {
    let text = b.text(decorator.named_child(0)?);
    match text.rsplit_once('.') {
        None if text == "property" => Some(Accessor::First),
        Some((of, "setter" | "deleter")) if of == name => Some(Accessor::More),
        _ => None,
    }
}

/// Whether `node` is a `typing.overload` signature of what follows it.
fn overloads(b: &Builder, node: Node, next: Node) -> bool {
    node.kind() == "decorated_definition"
        && children(node).iter().any(|c| {
            c.kind() == "decorator"
                && c.named_child(0)
                    .is_some_and(|e| matches!(b.text(e).as_str(), "overload" | "typing.overload"))
        })
        && declared(b, node) == declared(b, next)
}

/// Walks the children. A definition after its overload signatures is told where they begin.
fn walk_children(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    let list: Vec<_> = children(node)
        .into_iter()
        .filter(|c| c.kind() != "comment")
        .collect();
    let mut start = None;
    let mut signatures = Vec::new();
    for (i, child) in list.iter().enumerate() {
        if list
            .get(i + 1)
            .is_some_and(|next| overloads(b, *child, *next))
        {
            start = start.or(Some(line_of(*child)));
            // Its decorators and annotations are still uses of their names.
            let inner = b.scope(scope, ScopeKind::Function);
            for part in children(*child) {
                if part.kind() == "decorator" {
                    walk(b, part, scope, depth);
                } else {
                    if let Some(name) = part.child_by_field_name("name") {
                        let signature = Builder::declaration(name, line_of(*child), *child);
                        signatures.push(signature);
                    }
                    function_parts(b, part, inner, depth);
                }
            }
        } else {
            b.signatures = std::mem::take(&mut signatures);
            visit(b, *child, scope, depth, start);
            start = None;
            b.signatures.clear();
        }
    }
}

fn visit(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, start: Option<u32>) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    let d = depth + 1;
    let first = start.unwrap_or_else(|| line_of(node));
    let name = node.child_by_field_name("name");
    match node.kind() {
        "decorated_definition" => {
            let is_static = children(node).iter().any(|c| {
                c.kind() == "decorator"
                    && c.named_child(0)
                        .is_some_and(|e| b.text(e) == "staticmethod")
            });
            // Also `abc.abstractclassmethod`.
            let is_class_method = children(node).iter().any(|c| {
                c.kind() == "decorator"
                    && c.named_child(0)
                        .is_some_and(|e| b.text(e).ends_with("classmethod"))
            });
            let name = declared(b, node).unwrap_or_default();
            let decorators = children(node).into_iter();
            let accessor = decorators
                .filter(|c| c.kind() == "decorator")
                .find_map(|c| accessor(b, c, &name));
            for child in children(node) {
                b.decorator = match child.kind() {
                    "class_definition" => only_decorator(b, node),
                    _ => None,
                };
                b.is_static = is_static && child.kind() == "function_definition";
                b.is_class_method = is_class_method && child.kind() == "function_definition";
                b.accessor = accessor.filter(|_| child.kind() == "function_definition");
                visit(b, child, scope, d, Some(first));
            }
        }
        "function_definition" => {
            let Some(name) = name else { return };
            let kind = if b.facts.scopes[scope].kind == ScopeKind::Type {
                SymbolKind::Method
            } else {
                SymbolKind::Function
            };
            let accessor = b.accessor.take().filter(|_| kind == SymbolKind::Method);
            // The property that the name means where the decorator stands.
            let property = accessor
                .filter(|a| *a == Accessor::More)
                .and_then(|_| b.facts.scopes[scope].names.get(&b.text(name))?.last())
                .and_then(|binding| match binding {
                    Binding::Definition(d) if b.facts.definitions[*d].property => Some(*d),
                    _ => None,
                });
            let inner = match property {
                Some(def) => b.accessor(def, name, first, node),
                None => {
                    let def = b.define(kind, name, first, node, scope);
                    b.facts.definitions[def].property = accessor == Some(Accessor::First);
                    b.body(def, ScopeKind::Function)
                }
            };
            if std::mem::take(&mut b.is_static) {
                b.own_this.insert(inner);
            }
            if std::mem::take(&mut b.is_class_method) {
                b.class_methods.insert(inner);
            }
            function_parts(b, node, inner, d);
        }
        // `type A = ...` and `type A[T] = ...` define `A`, and name `T` in their two sides.
        "type_alias_statement" => {
            let left = node
                .child_by_field_name("left")
                .and_then(|left| left.named_child(0));
            let generic = left.filter(|t| t.kind() == "generic_type");
            let declared = match generic {
                Some(g) => g.named_child(0),
                None => left,
            };
            let Some(declared) = declared.filter(|n| n.kind() == "identifier") else {
                walk_children(b, node, scope, d);
                return;
            };
            b.define(SymbolKind::TypeAlias, declared, first, node, scope);
            let parameters = generic.and_then(|g| {
                let parts = children(g);
                parts.into_iter().find(|c| c.kind() == "type_parameter")
            });
            let mut inner = scope;
            if let Some(parameters) = parameters {
                inner = b.scope(scope, ScopeKind::TypeParameters);
                type_parameter_names(b, parameters, inner, d);
            }
            if let Some(value) = node.child_by_field_name("right") {
                walk(b, value, inner, d);
            }
        }
        "class_definition" => {
            let decorator = b.decorator.take();
            let Some(name) = name else { return };
            let def = b.define(SymbolKind::Class, name, first, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            type_parameters(b, node, inner, d);
            if let Some(bases) = node.child_by_field_name("superclasses") {
                let mut place = 0;
                for base in children(bases) {
                    let text = b.text(base);
                    b.facts.scopes[inner].bases.push(text);
                    if matches!(
                        base.kind(),
                        "keyword_argument" | "dictionary_splat" | "comment"
                    ) {
                        // The type parameters of the class can be used here.
                        let outside = b.facts.scopes[inner].parent.unwrap_or(scope);
                        walk(b, base, outside, d);
                        continue;
                    }
                    if supertype(b, base, inner, d).is_none() {
                        b.facts.scopes[inner].unknown_bases.push(place);
                    }
                    place += 1;
                }
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk(b, body, inner, d);
                if let Some((decorator, at, init)) = decorator {
                    let written = b.facts.scopes[inner].names.contains_key("__init__");
                    let dataclass = Dataclass {
                        name_at: Builder::position(name),
                        decorator,
                        at,
                        init: init && !written,
                        fields: taken_fields(b, body),
                    };
                    b.facts.dataclasses.push(dataclass);
                }
            }
        }
        "typed_parameter" | "default_parameter" | "typed_default_parameter" => {
            let ty = node.child_by_field_name("type").map(|t| b.text(t));
            let id = name.or_else(|| node.named_child(0));
            if let Some(annotation) = node.child_by_field_name("type") {
                let around = annotations(b, scope);
                walk(b, annotation, around, d);
            }
            // A default is evaluated outside the function and outside its type parameters. The
            // use stands inside the `def` all the same, so it is the function's.
            if let Some(value) = node.child_by_field_name("value") {
                let mut outside = b.facts.scopes[scope].parent.unwrap_or(scope);
                let function = node.parent().and_then(|list| list.parent());
                if function.is_some_and(|f| f.child_by_field_name("type_parameters").is_some()) {
                    outside = b.facts.scopes[outside].parent.unwrap_or(outside);
                }
                let around = header(b, scope, outside);
                walk(b, value, around, d);
            }
            if let Some(id) = id {
                bind(b, id, scope, ty, d);
            }
        }
        "parameters" | "lambda_parameters" => {
            for child in children(node) {
                match child.kind() {
                    "identifier" => b.local(scope, child, None),
                    "list_splat_pattern" | "dictionary_splat_pattern" => {
                        bind(b, child, scope, None, d)
                    }
                    _ => walk(b, child, scope, d),
                }
            }
        }
        "assignment" | "for_statement" | "for_in_clause" => assignment(b, node, scope, d, first),
        "augmented_assignment" => {
            if let Some(left) = node.child_by_field_name("left")
                && left.kind() == "identifier"
            {
                let name = b.text(left);
                b.assigned.push((scope, name, Holds::Unknown));
            }
            walk_children(b, node, scope, d);
        }
        "lambda" => {
            let inner = b.scope(scope, ScopeKind::Function);
            let walrus = b.walrus.take();
            for child in children(node) {
                walk(b, child, inner, d);
            }
            b.walrus = walrus;
        }
        "list_comprehension"
        | "set_comprehension"
        | "dictionary_comprehension"
        | "generator_expression" => comprehension(b, node, scope, d),
        "named_expression" => {
            if let Some(v) = node.child_by_field_name("value") {
                walk(b, v, scope, d);
            }
            if let Some(n) = name {
                b.local(b.walrus.unwrap_or(scope), n, None);
            }
        }
        "global_statement" | "nonlocal_statement" => {
            let global = node.kind() == "global_statement";
            for child in children(node) {
                let text = b.text(child);
                b.elsewhere.insert((scope, text.clone()));
                // The statement names what another scope binds. For `global` that is the
                // module's variable, if it has one.
                let q = match global {
                    true => {
                        b.globals.insert((scope, text));
                        Qualifier::Global { write: true }
                    }
                    false => Qualifier::None,
                };
                b.site(SiteKind::Reference, child, q, scope);
            }
        }
        // `with a as x` and `except E as x`. A `match` pattern's `as` has no alias field.
        "as_pattern" => {
            let alias = node.child_by_field_name("alias");
            for child in children(node) {
                if Some(child) != alias {
                    walk(b, child, scope, d);
                }
            }
            if let Some(a) = alias {
                bind(b, a, scope, None, d);
            }
        }
        "case_pattern" => pattern(b, node, scope, d),
        "import_statement" => import(b, node, scope),
        "import_from_statement" => import_from(b, node, scope),
        "call" => {
            if let Some(f) = node.child_by_field_name("function") {
                callee(b, f, scope, d);
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                keywords(b, node, args, scope);
                if let Some(f) = node.child_by_field_name("function") {
                    set_attribute(b, f, args, scope);
                    if calls_its_argument(b, f)
                        && let Some(called) = args.named_child(0)
                    {
                        b.indirect(value_call(b, called), called, scope);
                    }
                    patch(b, f, args, scope);
                    // `patch = classmethod(patch)`
                    if b.text(f).ends_with("classmethod")
                        && let Some(of) = args.named_child(0)
                    {
                        b.made_class_methods.insert((scope, b.text(of)));
                    }
                }
                walk(b, args, scope, d);
            }
        }
        "keyword_argument" => {
            if let Some(v) = node.child_by_field_name("value") {
                walk(b, v, scope, d);
            }
        }
        "attribute" => member(b, node, SiteKind::Reference, scope, d),
        "decorator" => {
            // A bare decorator is applied to the definition, which is a call.
            match node.named_child(0) {
                Some(e) if e.kind() != "call" => callee(b, e, scope, d),
                Some(e) => walk(b, e, scope, d),
                None => {}
            }
        }
        "identifier" => b.site(SiteKind::Reference, node, Qualifier::None, scope),
        "comment" => {}
        _ => walk_children(b, node, scope, d),
    }
}

/// Reads all of a function but its name.
fn function_parts(b: &mut Builder, node: Node, inner: ScopeId, depth: u32) {
    type_parameters(b, node, inner, depth);
    let read = ["name", "type_parameters"].map(|field| node.child_by_field_name(field));
    let returns = node.child_by_field_name("return_type");
    for child in children(node) {
        if Some(child) == returns {
            let around = annotations(b, inner);
            walk(b, child, around, depth);
        } else if !read.contains(&Some(child)) {
            walk(b, child, inner, depth);
        }
    }
}

/// A scope for the annotations of the function whose scope is `inner`. The body's locals are
/// not seen there.
fn annotations(b: &mut Builder, inner: ScopeId) -> ScopeId {
    let around = b.facts.scopes[inner].parent.unwrap_or(inner);
    header(b, inner, around)
}

/// A scope for what the header of the function with the scope `inner` reads outside the body:
/// names are looked up from `around`, and the use is the function's.
fn header(b: &mut Builder, inner: ScopeId, around: ScopeId) -> ScopeId {
    let scope = b.scope(around, ScopeKind::Annotations);
    b.facts.scopes[scope].definition = b.facts.scopes[inner].definition;
    scope
}

/// Puts the names of `def f[T]` or `class C[T]` between the scope `inner` of the definition
/// and the scope around it.
fn type_parameters(b: &mut Builder, node: Node, inner: ScopeId, depth: u32) {
    let Some(parameters) = node.child_by_field_name("type_parameters") else {
        return;
    };
    let around = b.facts.scopes[inner].parent.unwrap_or(inner);
    let names = b.scope(around, ScopeKind::TypeParameters);
    b.facts.scopes[inner].parent = Some(names);
    type_parameter_names(b, parameters, names, depth);
}

/// Binds the names in `[..]` in the scope `names`, and reads their bounds there.
fn type_parameter_names(b: &mut Builder, parameters: Node, names: ScopeId, depth: u32) {
    for parameter in children(parameters) {
        // `T`, `T: Bound`, `*Ts` or `**P`.
        let mut name = parameter;
        let mut bound = None;
        while name.kind() != "identifier" {
            if name.kind() == "constrained_type" {
                bound = name.named_child(1);
            }
            match name.named_child(0) {
                Some(first) => name = first,
                None => break,
            }
        }
        if name.kind() == "identifier" {
            b.local(names, name, None);
        }
        if let Some(bound) = bound {
            walk(b, bound, names, depth);
        }
    }
}

/// The name of a base class of the class whose member scope is `inner`, if it has one.
fn supertype<'tree>(
    b: &mut Builder,
    base: Node<'tree>,
    inner: ScopeId,
    depth: u32,
) -> Option<Node<'tree>> {
    let outside = b.facts.scopes[inner].parent.unwrap_or(inner);
    match base.kind() {
        "identifier" => {
            b.site(SiteKind::Base, base, Qualifier::None, inner);
            Some(base)
        }
        "attribute" => {
            let object = base.child_by_field_name("object")?;
            let attr = base.child_by_field_name("attribute")?;
            let q = b
                .chain(object, "attribute", "object", "attribute")
                .map_or(Qualifier::Expression, Qualifier::Name);
            b.site(SiteKind::Base, attr, q, inner);
            walk(b, object, outside, depth);
            Some(attr)
        }
        // `Base[T]`
        "subscript" => {
            let value = base.child_by_field_name("value")?;
            let named = supertype(b, value, inner, depth);
            let mut cursor = base.walk();
            for part in base.children_by_field_name("subscript", &mut cursor) {
                walk(b, part, outside, depth);
            }
            if let Some(name) = named {
                b.facts.subscripted_bases.insert(Builder::position(name));
            }
            named
        }
        _ => {
            walk(b, base, outside, depth);
            None
        }
    }
}

/// A comprehension has a scope for its targets. Its first iterable is evaluated outside it,
/// and `:=` inside it binds outside it.
fn comprehension(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    let inner = b.scope(scope, ScopeKind::Block);
    let walrus = b.walrus;
    b.walrus = walrus.or(Some(scope));
    let mut first = true;
    for child in children(node) {
        if child.kind() == "for_in_clause" && first {
            first = false;
            let left = child.child_by_field_name("left");
            for part in children(child) {
                if Some(part) != left {
                    walk(b, part, scope, depth);
                }
            }
            if let Some(target) = left {
                bind(b, target, inner, None, depth);
            }
        } else {
            walk(b, child, inner, depth);
        }
    }
    b.walrus = walrus;
}

/// A `match` pattern. A bare name in it is captured, into the scope around the `match`.
fn pattern(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    let d = depth + 1;
    match node.kind() {
        "dotted_name" => match (node.named_child_count(), node.named_child(0)) {
            (1, Some(id)) => b.local(scope, id, None),
            // `a.b` is a value to compare with, not a capture.
            _ => dotted_use(b, node, scope),
        },
        "identifier" => b.local(scope, node, None),
        "class_pattern" => {
            for (i, child) in children(node).into_iter().enumerate() {
                if i == 0 {
                    dotted_use(b, child, scope);
                } else {
                    pattern(b, child, scope, d);
                }
            }
            // `case C(name=n)` names the field `name` of `C`.
            let parts = children(node);
            let class = parts.first().map(|c| b.text(*c));
            for part in parts.iter().skip(1) {
                let inner = match part.kind() {
                    "case_pattern" => part.named_child(0),
                    _ => Some(*part),
                };
                if let Some(keyword) = inner.filter(|i| i.kind() == "keyword_pattern")
                    && let Some(name) = keyword.named_child(0)
                {
                    let q = Qualifier::Field(class.clone());
                    b.site(SiteKind::Reference, name, q, scope);
                }
            }
        }
        // `name=pattern`: the name is the attribute's.
        "keyword_pattern" => {
            for child in children(node).into_iter().skip(1) {
                pattern(b, child, scope, d);
            }
        }
        "dict_pattern" => {
            let mut cursor = node.walk();
            let keys: Vec<_> = node.children_by_field_name("key", &mut cursor).collect();
            for child in children(node) {
                if keys.contains(&child) {
                    match child.kind() {
                        "dotted_name" => dotted_use(b, child, scope),
                        _ => walk(b, child, scope, d),
                    }
                } else {
                    pattern(b, child, scope, d);
                }
            }
        }
        "case_pattern" | "as_pattern" | "list_pattern" | "tuple_pattern" | "union_pattern"
        | "splat_pattern" => {
            for child in children(node) {
                pattern(b, child, scope, d);
            }
        }
        _ => walk(b, node, scope, d),
    }
}

/// `a.b.c` in a pattern: a use of `a`, then of each member.
fn dotted_use(b: &mut Builder, node: Node, scope: ScopeId) {
    let mut before = Vec::new();
    for part in children(node) {
        let qualifier = match before.is_empty() {
            true => Qualifier::None,
            false => Qualifier::Name(before.join(".")),
        };
        b.site(SiteKind::Reference, part, qualifier, scope);
        before.push(b.text(part));
    }
}

/// `left = right` and the targets of `for`. An assignment to a new name declares a variable
/// at module level and a field in a class body. Assigning to it again does not declare another,
/// and nor does assigning to the name of a definition or an import.
fn assignment(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: u32) {
    let left = node.child_by_field_name("left");
    let ty = node
        .child_by_field_name("type")
        .map(|t| b.text(t))
        .or_else(|| {
            node.child_by_field_name("right")
                .and_then(|v| constructed(b, v))
        });
    for child in children(node) {
        if Some(child) != left {
            walk(b, child, scope, depth);
        }
    }
    let Some(left) = left else { return };
    let declares = match b.facts.scopes[scope].kind {
        _ if node.kind() != "assignment" => None,
        ScopeKind::Module => Some(SymbolKind::Variable),
        ScopeKind::Type => Some(SymbolKind::Field),
        _ => None,
    };
    let Some(kind) = declares else {
        if left.kind() == "attribute" {
            assigned_member(b, left, scope);
            walk(b, left, scope, depth);
        } else {
            bind(b, left, scope, ty, depth);
            if left.kind() == "identifier"
                && node.kind() == "assignment"
                && let Some(value) = node.child_by_field_name("right")
            {
                b.holds(scope, left, value);
            }
        }
        return;
    };
    let mut names = Vec::new();
    targets(b, left, scope, depth, &mut names);
    for name in names {
        let text = b.text(name);
        let bound = b.facts.scopes[scope].names.get(&text);
        let bound: Vec<_> = bound.into_iter().flatten().collect();
        let variable = |binding: &&Binding| matches!(binding, Binding::Definition(d) if b.facts.definitions[*d].kind == kind);
        if bound.iter().copied().any(|binding| variable(&binding)) {
            // The symbol is the first assignment. A later one writes to it.
            b.site(SiteKind::Reference, name, Qualifier::Write, scope);
            continue;
        }
        // It takes the name from a definition or an import, and is no symbol of its own.
        if bound
            .iter()
            .any(|binding| !matches!(binding, Binding::Local { .. }))
        {
            let taken = Binding::Local {
                name_at: Builder::position(name),
                written_type: None,
                full_type: None,
                from: None,
                or_constant: None,
                holds: Holds::Unknown,
            };
            b.bind_name(scope, text, taken);
            b.site(SiteKind::Reference, name, Qualifier::Write, scope);
        } else {
            b.define(kind, name, first, node, scope);
        }
    }
}

fn import(b: &mut Builder, node: Node, scope: ScopeId) {
    for child in children(node) {
        match child.kind() {
            "dotted_name" => {
                // `import a.b` binds `a`, and `a.b.f` is reached through it.
                let module = b.text(child);
                let head = child.named_child(0).map(|h| b.token(h));
                b.import(child, module, None, head, scope, false);
            }
            "aliased_import" => {
                if let (Some(n), Some(a)) = (
                    child.child_by_field_name("name"),
                    child.child_by_field_name("alias"),
                ) {
                    let (module, alias) = (b.text(n), b.token(a));
                    b.import(n, module, None, Some(alias), scope, false);
                }
            }
            _ => {}
        }
    }
}

fn import_from(b: &mut Builder, node: Node, scope: ScopeId) {
    let Some(module) = node.child_by_field_name("module_name") else {
        return;
    };
    let from = b.text(module);
    for child in children(node) {
        if child == module {
            continue;
        }
        // It calls what it gets, under whatever name.
        let member = child.child_by_field_name("name").unwrap_or(child);
        if from == "operator" && b.text(member) == "call" {
            b.indirect(SiteKind::ValueCall, member, scope);
        }
        match child.kind() {
            "dotted_name" => {
                let member = b.token(child);
                let local = Some(member.clone());
                b.import(child, from.clone(), Some(member), local, scope, true);
            }
            "aliased_import" => {
                if let (Some(n), Some(a)) = (
                    child.child_by_field_name("name"),
                    child.child_by_field_name("alias"),
                ) {
                    let (member, alias) = (b.token(n), b.token(a));
                    b.import(n, from.clone(), Some(member), Some(alias), scope, true);
                }
            }
            "wildcard_import" => b.import(child, from.clone(), None, None, scope, true),
            _ => {}
        }
    }
}

fn callee(b: &mut Builder, f: Node, scope: ScopeId, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match f.kind() {
        "identifier" => b.site(SiteKind::Call, f, Qualifier::None, scope),
        "attribute" => member(b, f, SiteKind::Call, scope, depth + 1),
        _ => {
            b.indirect(value_call(b, f), f, scope);
            walk(b, f, scope, depth + 1);
        }
    }
}

fn without_parentheses(mut value: Node) -> Node {
    while value.kind() == "parenthesized_expression" {
        let mut parts = children(value).into_iter();
        match parts.rfind(|c| c.kind() != "comment") {
            Some(inner) => value = inner,
            None => break,
        }
    }
    value
}

fn is_getattr(b: &Builder, call: Node) -> bool {
    call.child_by_field_name("function")
        .is_some_and(|inner| b.text(inner) == "getattr")
}

/// Whether a call by a computed name stands where `value` starts, as in `table[k]().x()()`, where
/// the key is not written out. The calls around it start there too, and only one edge is kept of
/// those that start at one place.
fn returned_by_a_pick(b: &Builder, mut value: Node) -> bool {
    loop {
        value = without_parentheses(value);
        let next = match value.kind() {
            "call" => {
                let Some(inner) = value.child_by_field_name("function") else {
                    return false;
                };
                let inner = without_parentheses(inner);
                let key = match inner.kind() {
                    "subscript" => inner.child_by_field_name("subscript"),
                    "call" if is_getattr(b, inner) => {
                        let arguments = inner.child_by_field_name("arguments");
                        arguments.and_then(|a| a.named_child(1))
                    }
                    _ => None,
                };
                let is_picked = key.is_some_and(|key| {
                    let number = match key.kind() {
                        "unary_operator" => key.child_by_field_name("argument").unwrap_or(key),
                        _ => key,
                    };
                    !is_plain_string(key) && !matches!(number.kind(), "integer" | "float")
                });
                if is_picked {
                    return true;
                }
                Some(inner)
            }
            "attribute" => value.child_by_field_name("object"),
            "subscript" => value.child_by_field_name("value"),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        value = next;
    }
}

/// `operator.call(f)` is a call of `f` in another spelling. The other functions that call what they
/// get do so in code that is not here.
fn calls_its_argument(b: &Builder, function: Node) -> bool {
    // A chain can be as long as the file, so its text is only read if it can be this one.
    let name = "operator.call";
    function.byte_range().len() == name.len() && b.text(function) == name
}

/// How something is called that no name stands for.
fn value_call(b: &Builder, value: Node) -> SiteKind {
    // `(table[k])()` calls what `table[k]()` calls.
    let value = without_parentheses(value);
    let computed = match value.kind() {
        "subscript" => true,
        // `getattr(x, name)(..)` picks its callee by name.
        "call" if is_getattr(b, value) => true,
        _ => returned_by_a_pick(b, value),
    };
    match computed {
        true => SiteKind::ComputedCall,
        false => SiteKind::ValueCall,
    }
}

/// `object.name`: a use of a member of the object.
fn member(b: &mut Builder, node: Node, kind: SiteKind, scope: ScopeId, depth: u32) {
    let object = node.child_by_field_name("object");
    let attribute = node.child_by_field_name("attribute");
    if let (Some(o), Some(attr)) = (object, attribute) {
        let q = match o.kind() {
            "identifier" if matches!(b.text(o).as_str(), "self" | "cls") => {
                match is_receiver(b, scope, &b.text(o)) {
                    true => Qualifier::SelfReceiver,
                    false => Qualifier::Name(b.text(o)),
                }
            }
            "call" => {
                let called = o
                    .child_by_field_name("function")
                    .and_then(|f| b.chain(f, "attribute", "object", "attribute"));
                match called {
                    // `super().name` is looked up in the bases.
                    Some(name) if name == "super" => Qualifier::Name(name),
                    called => called.map_or(Qualifier::Expression, Qualifier::New),
                }
            }
            // `sys.modules[name]` may be `builtins`, whose `eval` and `exec` run code.
            "subscript"
                if matches!(b.text(attr).as_str(), "eval" | "exec")
                    && o.child_by_field_name("value")
                        .is_some_and(|v| b.text(v) == "sys.modules") =>
            {
                Qualifier::Name("__builtins__".to_owned())
            }
            _ => b
                .chain(o, "attribute", "object", "attribute")
                .map_or(Qualifier::Expression, Qualifier::Name),
        };
        b.site(kind, attr, q, scope);
        // Whoever has `operator.call` can call with it. If it is called here, the argument says so.
        if kind == SiteKind::Reference && calls_its_argument(b, node) {
            b.indirect(SiteKind::ValueCall, node, scope);
        }
    }
    if let Some(o) = object {
        walk(b, o, scope, depth);
    }
}

/// Whether `name`, read in `scope`, is the parameter that a method gets its object or class in.
/// A nested function or lambda with a parameter of its own, and a `staticmethod`, have another.
fn is_receiver(b: &Builder, scope: ScopeId, name: &str) -> bool {
    let mut at = Some(scope);
    while let Some(s) = at {
        let here = &b.facts.scopes[s];
        if here.kind == ScopeKind::Function && here.names.contains_key(name) {
            let method = here
                .definition
                .is_some_and(|d| b.facts.definitions[d].kind == SymbolKind::Method);
            return method && !b.own_this.contains(&s);
        }
        at = here.parent;
    }
    false
}

/// Records the member that `target` assigns, where it is one.
fn assigned_member(b: &mut Builder, target: Node, scope: ScopeId) {
    if target.kind() == "subscript"
        && let Some(table) = target.child_by_field_name("value")
        && let Some(key) = target.child_by_field_name("subscript")
        && is_module_table(b, table)
    {
        let path = module_path(b, key);
        b.facts.replaced_modules.extend(path);
    }
    let (Some(object), Some(attribute)) = (
        target.child_by_field_name("object"),
        target.child_by_field_name("attribute"),
    ) else {
        return;
    };
    let member = b.text(attribute);
    let own = is_own_object(b, object, scope);
    sets_property(b, object, member.clone(), scope);
    b.assigns_member(scope, member, own);
}

/// Records that `object.member` is set, for the case that it is a property.
fn sets_property(b: &mut Builder, object: Node, member: String, scope: ScopeId) {
    match object.kind() {
        "identifier" => {
            let object = b.text(object);
            b.assigned_on.push((scope, object, member));
        }
        // `Box().size = 1`
        _ if constructed(b, object).is_some_and(|ty| is_class_name(&ty)) => {}
        _ => _ = b.facts.replaced_properties.insert(member),
    }
}

/// Whether a value of this written type is an instance, as far as the name of the type tells.
/// A value of the type `type[Box]` or `Any` may be a class.
pub(super) fn is_class_name(ty: &str) -> bool {
    let name = ty.trim_matches(['"', '\'']);
    let name = name.strip_suffix("| None").unwrap_or(name).trim_end();
    let last = name.rsplit('.').next().unwrap_or(name);
    name.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && last.starts_with(char::is_uppercase)
        && !matches!(last, "Any" | "Type")
}

fn is_own_object(b: &Builder, object: Node, scope: ScopeId) -> bool {
    let name = b.text(object);
    matches!(name.as_str(), "self" | "cls") && is_receiver(b, scope, &name)
}

/// Records what `setattr(object, "name", value)` or `object.__setattr__` assigns by a name
/// that is written out, also as a method of a helper such as pytest's `monkeypatch`, which
/// takes `"module.name"` too.
fn set_attribute(b: &mut Builder, function: Node, arguments: Node, scope: ScopeId) {
    let attribute = function.child_by_field_name("attribute");
    let callee = b.text(attribute.unwrap_or(function));
    if callee != "setattr" && callee != "__setattr__" {
        return;
    }
    let mut cursor = arguments.walk();
    let mut positional = Vec::new();
    let (mut target, mut name) = (None, None);
    for argument in arguments.named_children(&mut cursor) {
        if argument.kind() == "keyword_argument" {
            let keyword = argument.child_by_field_name("name").map(|k| b.text(k));
            let value = argument.child_by_field_name("value");
            match keyword.as_deref() {
                Some("target") => target = value,
                Some("name") => name = value,
                _ => {}
            }
        } else if argument.kind() != "comment" {
            positional.push(argument);
        }
    }
    // `object.__setattr__(name, value)` has the object before the dot.
    let bound = callee == "__setattr__" && positional.len() == 2;
    let object = match bound {
        true => function.child_by_field_name("object"),
        false => target.or_else(|| positional.first().copied()),
    };
    // `monkeypatch.setattr(path, value)`
    let is_path = attribute.is_some() && !bound && name.is_none() && positional.len() == 2;
    let object = object.map(|o| if is_path { held(b, o) } else { o });
    let dotted = object
        .filter(|_| name.is_none())
        .and_then(|o| name_at_end(b, o));
    if is_path && dotted.is_none() && object.is_some_and(|path| written(b, path).is_none()) {
        let module = object.and_then(|path| module_at_start(b, path));
        b.facts.replaced_modules.extend(module);
        return;
    }
    let at = usize::from(!bound);
    let member = dotted.clone().or_else(|| {
        let name = name.or_else(|| positional.get(at).copied());
        name.and_then(|n| written(b, n))
    });
    if let (Some(object), Some(member)) = (object, member) {
        let own = dotted.is_none() && is_own_object(b, object, scope);
        match dotted {
            Some(_) => _ = b.facts.replaced_properties.insert(member.clone()),
            None => sets_property(b, object, member.clone(), scope),
        }
        b.assigns_member(scope, member, own);
    } else if let Some(object) = object {
        rewrites(b, object, scope);
    }
}

/// Records that `object`, a chain of names, gets a member whose name is not written out.
fn rewrites(b: &mut Builder, object: Node, scope: ScopeId) {
    let chain = b.chain(object, "attribute", "object", "attribute");
    let chain = chain.map(|chain| (scope, chain));
    b.facts.rewritten.extend(chain);
}

/// The last name of a path in a string, also where what is before it is worked out, as in
/// `f"{module}.run"`, `module + ".run"` and `"%s.%s" % (module, "run")`.
fn name_at_end(b: &Builder, path: Node) -> Option<String> {
    let string = |node: Node| {
        let text = b.text(node);
        (node.kind() == "string").then(|| text.trim_matches(['"', '\'']).to_string())
    };
    // `"os." "run"` is one string.
    if path.kind() == "concatenated_string" {
        let whole: String = children(path).into_iter().filter_map(string).collect();
        return whole.rsplit_once('.').map(|(_, name)| name.to_string());
    }
    let template = template(b, path);
    let mut last = match template {
        Some(template) => template,
        None if path.kind() == "binary_operator" => path.child_by_field_name("right")?,
        None => path,
    };
    let is_filled = template
        .and_then(string)
        .is_some_and(|t| t.ends_with(".%s") || t.ends_with(".{}"));
    if is_filled {
        // The value that is put in last.
        let values = match path.kind() {
            "call" => path.child_by_field_name("arguments")?,
            _ => path.child_by_field_name("right")?,
        };
        last = children(values).pop().unwrap_or(values);
    }
    let text = string(last)?;
    let is_whole = is_filled || path.kind() == "binary_operator" && template.is_none();
    let name = match text.rsplit_once('.') {
        Some((_, name)) => name,
        // `module + "." + "run"`
        None if is_whole && b.text(path).contains(['.']) => &text,
        None => return None,
    };
    let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    is_name.then(|| name.to_string())
}

/// The module that the start of a path names, where the rest is worked out, as in `f"json.{k}"`,
/// `"json." + k` and `"json.%s" % k`. Any member of it may be meant.
fn module_at_start(b: &Builder, path: Node) -> Option<String> {
    let first = match template(b, path) {
        Some(template) => template,
        None if path.kind() == "binary_operator" => path.child_by_field_name("left")?,
        None => path,
    };
    if first.kind() != "string" {
        return None;
    }
    let text = b.text(first);
    let text = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let start = text
        .trim_start_matches(['"', '\''])
        .split(['{', '%', '"', '\'']);
    let (module, _) = start.into_iter().next()?.rsplit_once('.')?;
    let is_module = !module.is_empty()
        && module
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    is_module.then(|| module.to_string())
}

/// What a local variable holds where its function assigns it once, before this use, and binds it
/// in no other way. Otherwise the node itself.
fn held<'a>(b: &Builder, used: Node<'a>) -> Node<'a> {
    let once = || {
        let mut function = used;
        while function.kind() != "function_definition" {
            function = function.parent()?;
        }
        let (mut value, mut left) = (None, vec![function]);
        while let Some(node) = left.pop() {
            left.extend(children(node));
            if node.kind() != "identifier" || b.text(node) != b.text(used) {
                continue;
            }
            let parent = node.parent()?;
            match parent.kind() {
                "assignment" if parent.child_by_field_name("left") == Some(node) => {
                    let is_first = value.is_none() && parent.start_byte() < used.start_byte();
                    value = Some(parent.child_by_field_name("right").filter(|_| is_first)?);
                }
                // These read the name. Any other place may bind it.
                "argument_list"
                | "keyword_argument"
                | "binary_operator"
                | "interpolation"
                | "assignment"
                | "attribute"
                | "return_statement"
                | "comparison_operator" => {}
                _ => return None,
            }
        }
        let value = value?;
        match value.kind() {
            "parenthesized_expression" => value.named_child(0),
            _ => Some(value),
        }
    };
    let found = (used.kind() == "identifier").then(once).flatten();
    found.unwrap_or(used)
}

/// The string that values are put into, as in `"%s.run" % x` and `"{}.run".format(x)`.
fn template<'a>(b: &Builder, path: Node<'a>) -> Option<Node<'a>> {
    let string = match path.kind() {
        "binary_operator" => {
            let operator = path.child_by_field_name("operator")?;
            (b.text(operator) == "%").then(|| path.child_by_field_name("left"))??
        }
        "call" => {
            let function = path.child_by_field_name("function")?;
            let method = function.child_by_field_name("attribute")?;
            (b.text(method) == "format").then(|| function.child_by_field_name("object"))??
        }
        _ => return None,
    };
    (string.kind() == "string").then_some(string)
}

/// Whether this is `sys.modules`, also as the text that `patch.dict` takes.
fn is_module_table(b: &Builder, node: Node) -> bool {
    let text = b.text(node);
    matches!(text.trim_matches(['"', '\'']), "sys.modules" | "modules")
}

/// The path that a key of `sys.modules` names, or an empty one if it is not written out. A file that
/// puts something in its own place, by `__name__`, says so.
fn module_path(b: &Builder, key: Node) -> Option<String> {
    let is_own = b.text(key) == "__name__";
    (!is_own).then(|| written(b, key).unwrap_or_default())
}

/// Records the modules that `patch.dict(sys.modules, {"a.b": ..})` and pytest's
/// `monkeypatch.setitem(sys.modules, "a.b", ..)` replace.
fn replaced_modules(b: &mut Builder, by: &str, positional: &[Node]) {
    let [table, what, ..] = positional else {
        return;
    };
    if !is_module_table(b, *table) {
        return;
    }
    let paths: Vec<String> = match (by, what.kind()) {
        ("setitem", _) => module_path(b, *what).into_iter().collect(),
        (_, "dictionary") => children(*what)
            .into_iter()
            .filter(|entry| entry.kind() != "comment")
            .filter_map(|entry| match entry.child_by_field_name("key") {
                Some(key) => module_path(b, key),
                // `**others`
                None => Some(String::new()),
            })
            .collect(),
        _ => vec![String::new()],
    };
    b.facts.replaced_modules.extend(paths);
}

/// Records what `patch("a.b.name")`, `patch.object(value, "name")` and `patch.multiple(value,
/// name=..)` of `unittest.mock` replace, also as a method of a helper such as `mocker`.
fn patch(b: &mut Builder, function: Node, arguments: Node, scope: ScopeId) {
    let last = |node: Node| b.text(node.child_by_field_name("attribute").unwrap_or(node));
    let of = function.child_by_field_name("object").map(last);
    let by = last(function);
    let of_patch = of.as_deref() == Some("patch");
    if of_patch && by == "dict" || by == "setitem" {
        return replaced_modules(b, &by, &children(arguments));
    }
    if by != "patch" && !(of_patch && matches!(by.as_str(), "object" | "multiple")) {
        return;
    }
    let (mut target, mut attribute, mut positional) = (None, None, Vec::new());
    let mut names = Vec::new();
    for argument in children(arguments) {
        if argument.kind() != "keyword_argument" {
            positional.push(argument);
            continue;
        }
        let keyword = argument.child_by_field_name("name").map(|k| b.text(k));
        let value = argument.child_by_field_name("value");
        match keyword.as_deref() {
            Some("target") => target = value,
            Some("attribute") => attribute = value,
            Some(name) if by == "multiple" => names.push(name.to_string()),
            _ => {}
        }
    }
    let text = |node: Option<Node>| node.and_then(|node| written(b, node));
    match by.as_str() {
        "patch" => {
            // `client.patch(url)` is another one, of which only a written path counts.
            let is_of_mock = of.is_none_or(|of| of.to_lowercase().contains("mock"));
            let path = target.or(positional.first().copied());
            let path = path.map(|path| if is_of_mock { held(b, path) } else { path });
            let name = match is_of_mock {
                true => path.and_then(|path| name_at_end(b, path)),
                false => text(path).and_then(|p| Some(p.rsplit_once('.')?.1.to_string())),
            };
            let is_worked_out = path.is_some_and(|path| written(b, path).is_none());
            if name.is_none() && is_of_mock && is_worked_out {
                let module = path.and_then(|path| module_at_start(b, path));
                b.facts.replaced_modules.extend(module);
            }
            names.extend(name);
        }
        "object" => {
            let at = usize::from(target.is_none());
            match text(attribute.or(positional.get(at).copied())) {
                Some(name) => names.push(name),
                None => {
                    if let Some(object) = target.or(positional.first().copied()) {
                        rewrites(b, object, scope);
                    }
                }
            }
        }
        // `patch.multiple(value, **others)`
        _ if positional.iter().any(|a| a.kind() == "dictionary_splat") => {
            match target.or(positional.first().copied()) {
                Some(path) if path.kind() == "string" => {
                    b.facts.replaced_modules.extend(written(b, path));
                }
                Some(object) => rewrites(b, object, scope),
                None => {}
            }
        }
        _ => {}
    }
    b.facts.patched_members.extend(names);
}

/// The text of a string that is written out, with nothing computed in it.
fn written(b: &Builder, node: Node) -> Option<String> {
    let text = b.text(node);
    let inner = text.trim_matches(['"', '\'']);
    let plain = !inner.is_empty() && !inner.contains(['{', '"', '\'']);
    (node.kind() == "string" && plain).then(|| inner.to_string())
}

/// The keywords of a call, which may name fields of the class that is called.
/// The decorator of a class that has one and no more, if it can be `dataclass`.
fn only_decorator(b: &Builder, node: Node) -> Option<(String, Position, bool)> {
    let mut decorators = children(node)
        .into_iter()
        .filter(|c| c.kind() == "decorator");
    let (decorator, None) = (decorators.next()?, decorators.next()) else {
        return None;
    };
    let mut name = decorator.named_child(0)?;
    let mut init = true;
    if name.kind() == "call" {
        init = says_init(b, name.child_by_field_name("arguments")?);
        name = name.child_by_field_name("function")?;
    }
    let text = b.chain(name, "attribute", "object", "attribute")?;
    Some((text, Builder::position(name), init))
}

/// Whether these arguments, of `dataclass(..)` or `field(..)`, leave `init` at `True`.
fn says_init(b: &Builder, arguments: Node) -> bool {
    children(arguments).into_iter().all(|argument| {
        let part = |field| argument.child_by_field_name(field).map(|n| b.text(n));
        match argument.kind() {
            "keyword_argument" => {
                part("name").as_deref() != Some("init") || part("value").as_deref() == Some("True")
            }
            "comment" => true,
            // `**options` can hold it.
            _ => false,
        }
    })
}

/// The names of a class body that the `__init__` of a dataclass takes: those with a type, unless
/// something about them is not plain to see.
fn taken_fields(b: &Builder, body: Node) -> BTreeMap<String, Option<(String, Position)>> {
    let special = special_types(b, body);
    let mut fields = BTreeMap::new();
    let mut unclear = BTreeSet::new();
    for statement in children(body) {
        if matches!(
            statement.kind(),
            "function_definition" | "class_definition" | "decorated_definition" | "comment"
        ) {
            if let Some(name) = declared(b, statement) {
                unclear.insert(name);
            }
            continue;
        }
        let assignment = statement
            .named_child(0)
            .filter(|_| statement.kind() == "expression_statement");
        let Some(assignment) = assignment else {
            match statement.kind() {
                "pass_statement" => continue,
                // It may bind any of them again.
                _ => return BTreeMap::new(),
            }
        };
        if assignment.kind() == "string" || assignment.kind() == "ellipsis" {
            continue;
        }
        let part = |field| assignment.child_by_field_name(field);
        let Some(name) = part("left").filter(|l| l.kind() == "identifier") else {
            return BTreeMap::new();
        };
        let ty = part("type").map(|t| b.text(t)).unwrap_or_default();
        let mut words = ty.split(|c: char| !c.is_alphanumeric() && c != '_');
        let mut takes = !ty.is_empty() && !words.any(|word| special.contains(word));
        let mut made = None;
        if let Some(call) = part("right").filter(|value| value.kind() == "call") {
            let function = call.child_by_field_name("function");
            made = function.and_then(|f| {
                let name = b.chain(f, "attribute", "object", "attribute")?;
                Some((name, Builder::position(f)))
            });
            // Another function may return a field that `__init__` leaves out.
            takes &= made.is_some()
                && call
                    .child_by_field_name("arguments")
                    .is_some_and(|a| says_init(b, a));
        }
        let name = b.text(name);
        if !takes || fields.insert(name.clone(), made).is_some() {
            unclear.insert(name);
        }
    }
    fields.retain(|name, _| !unclear.contains(name));
    fields
}

/// The names in this file of the types that make something else than a field of a dataclass.
/// `InitVar` makes a parameter that sets none.
fn special_types(b: &Builder, node: Node) -> BTreeSet<String> {
    let mut special = BTreeSet::from(["ClassVar", "InitVar", "KW_ONLY"].map(String::from));
    let root = std::iter::successors(Some(node), |n| n.parent()).last();
    for statement in root.map(children).unwrap_or_default() {
        let pairs = match statement.kind() {
            "import_from_statement" => children(statement)
                .into_iter()
                .map(|n| {
                    (
                        n.child_by_field_name("alias"),
                        n.child_by_field_name("name"),
                    )
                })
                .collect(),
            "expression_statement" => children(statement)
                .into_iter()
                .map(|n| {
                    (
                        n.child_by_field_name("left"),
                        n.child_by_field_name("right"),
                    )
                })
                .collect(),
            _ => Vec::new(),
        };
        for pair in pairs {
            if let (Some(name), Some(of)) = pair {
                let of = b.text(of);
                let mut words = of.split(|c: char| !c.is_alphanumeric() && c != '_');
                if words.any(|word| special.contains(word)) {
                    special.insert(b.text(name));
                }
            }
        }
    }
    special
}

fn keywords(b: &mut Builder, call: Node, arguments: Node, scope: ScopeId) {
    // None for `table[kind](..)` and `super().__init__(..)`, where the source does not name it.
    let callee = call
        .child_by_field_name("function")
        .and_then(|f| b.chain(f, "attribute", "object", "attribute"));
    for argument in children(arguments) {
        if argument.kind() == "keyword_argument"
            && let Some(name) = argument.child_by_field_name("name")
        {
            let q = Qualifier::Field(callee.clone());
            b.site(SiteKind::Reference, name, q, scope);
        }
    }
}

fn constructed(b: &Builder, v: Node) -> Option<String> {
    let f = (v.kind() == "call")
        .then(|| v.child_by_field_name("function"))
        .flatten()?;
    let name = b.text(f);
    name.starts_with(char::is_uppercase).then_some(name)
}

fn bind(b: &mut Builder, pattern: Node, scope: ScopeId, ty: Option<String>, depth: u32) {
    let mut names = Vec::new();
    targets(b, pattern, scope, depth, &mut names);
    for name in names {
        b.local(scope, name, ty.clone());
    }
}

/// The names that a target binds. Attributes and subscripts in it are uses, and are walked.
fn targets<'t>(
    b: &mut Builder,
    pattern: Node<'t>,
    scope: ScopeId,
    depth: u32,
    names: &mut Vec<Node<'t>>,
) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match pattern.kind() {
        "identifier" => names.push(pattern),
        "attribute" | "subscript" => {
            assigned_member(b, pattern, scope);
            walk(b, pattern, scope, depth + 1);
        }
        _ => {
            for child in children(pattern) {
                targets(b, child, scope, depth + 1, names);
            }
        }
    }
}
