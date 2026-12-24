use std::collections::HashSet;

use tree_sitter::Node;

use super::{Builder, MAX_DEPTH, children, is_function, line_of};
use crate::facts::{
    Binding, FileFacts, Holds, Position, Qualifier, ScopeId, ScopeKind, Site, SiteKind, SymbolKind,
    Token,
};

pub(super) fn walk(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    visit(b, node, scope, depth, None);
}

/// Walks the children, telling each item the line of the first attribute above it.
fn walk_children(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    let mut attribute = None;
    for child in children(node) {
        match child.kind() {
            "attribute_item" => attribute = attribute.or(Some(line_of(child))),
            "line_comment" | "block_comment" => {}
            _ => {
                visit(b, child, scope, depth, attribute);
                attribute = None;
            }
        }
    }
}

fn visit(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, attribute: Option<u32>) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    let d = depth + 1;
    let first = attribute.unwrap_or_else(|| line_of(node));
    let name = node.child_by_field_name("name");
    match node.kind() {
        "function_item" | "function_signature_item" => {
            let Some(name) = name else { return };
            let kind = if b.facts.scopes[scope].kind == ScopeKind::Type {
                SymbolKind::Method
            } else {
                SymbolKind::Function
            };
            let def = b.define(kind, name, first, node, scope);
            let inner = b.body(def, ScopeKind::Function);
            generics(b, node, inner);
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "struct_item" | "enum_item" | "union_item" | "trait_item" | "type_item" => {
            let Some(name) = name else { return };
            let kind = match node.kind() {
                "enum_item" => SymbolKind::Enum,
                "trait_item" => SymbolKind::Interface,
                "type_item" => SymbolKind::TypeAlias,
                _ => SymbolKind::Struct,
            };
            let def = b.define(kind, name, first, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            generics(b, node, inner);
            let bounds = node
                .child_by_field_name("bounds")
                .filter(|_| node.kind() == "trait_item");
            for child in children(node) {
                if Some(child) == bounds {
                    for bound in children(child) {
                        base_site(b, bound, inner, d);
                    }
                } else if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "impl_item" => {
            let ty = node.child_by_field_name("type");
            let of = node.child_by_field_name("trait");
            let inner = b.scope(scope, ScopeKind::Type);
            b.facts.scopes[inner].type_name = ty.map(|t| base_type(b, t));
            generics(b, node, inner);
            if let Some(parameters) = node.child_by_field_name("type_parameters") {
                walk(b, parameters, inner, d);
            }
            if let Some(t) = of {
                let name = base_type(b, t);
                b.facts.scopes[inner].bases.push(name);
                base_site(b, t, inner, d);
            }
            // Seen from the block, where its generic parameters are.
            if let Some(t) = ty {
                walk(b, t, inner, d);
            }
            for clause in children(node) {
                if clause.kind() == "where_clause" {
                    walk(b, clause, inner, d);
                }
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk(b, body, inner, d);
            }
        }
        "mod_item" => {
            let Some(name) = name else { return };
            if let Some(body) = node.child_by_field_name("body") {
                let def = b.define(SymbolKind::Module, name, first, node, scope);
                let inner = b.body(def, ScopeKind::Module);
                walk(b, body, inner, d);
            } else {
                // `mod x;` names the module that another file is. Its symbol is that file's.
                let public = children(node)
                    .iter()
                    .any(|c| c.kind() == "visibility_modifier");
                let module = format!("self::{}", b.text(name));
                let local = b.token(name);
                b.import(name, module, None, Some(local), scope, public);
            }
        }
        "const_item" | "static_item" | "field_declaration" | "enum_variant" => {
            let Some(name) = name else { return };
            if node.kind() == "field_declaration" {
                // `x.f()` calls a method, so a field is not found by name.
                b.declare(SymbolKind::Field, name, first, node, scope);
            } else if node.kind() == "enum_variant" {
                let def = b.define(SymbolKind::EnumMember, name, first, node, scope);
                // A variant's named fields are its own, not the enum's.
                let fields = node
                    .child_by_field_name("body")
                    .filter(|body| body.kind() == "field_declaration_list");
                let inner = fields.map(|_| b.body(def, ScopeKind::Type));
                for child in children(node) {
                    if child != name {
                        let inside = inner.filter(|_| Some(child) == fields);
                        walk(b, child, inside.unwrap_or(scope), d);
                    }
                }
                return;
            } else {
                b.define(SymbolKind::Constant, name, first, node, scope);
            }
            for child in children(node) {
                if child != name {
                    walk(b, child, scope, d);
                }
            }
        }
        "macro_definition" => {
            if let Some(name) = name {
                b.define(SymbolKind::Macro, name, first, node, scope);
            }
        }
        "use_declaration" => {
            let public = children(node)
                .iter()
                .any(|c| c.kind() == "visibility_modifier");
            if let Some(arg) = node.child_by_field_name("argument") {
                use_tree(b, arg, None, scope, public, d);
            }
        }
        "parameter" | "let_declaration" => {
            let ty = node
                .child_by_field_name("type")
                .map(|t| local_type(b, t))
                .or_else(|| {
                    node.child_by_field_name("value")
                        .and_then(|v| constructor(b, v))
                });
            // Visit the initializer before binding, so `let x = x();` sees the outer `x`.
            for field in ["type", "value", "alternative"] {
                if let Some(child) = node.child_by_field_name(field) {
                    walk(b, child, scope, d);
                }
            }
            if let Some(pattern) = node.child_by_field_name("pattern") {
                // A `let` binds from its end. With `else` the pattern can fail to match.
                let mut how = How {
                    // `mut` stands beside the pattern here, not around it.
                    binds: children(node)
                        .iter()
                        .any(|c| c.kind() == "mutable_specifier"),
                    ..How::default()
                };
                if node.kind() == "let_declaration" {
                    how.from = Some(end_of(node));
                    how.refutable = node.child_by_field_name("alternative").is_some();
                }
                bind(b, pattern, scope, ty, how, d);
                if pattern.kind() == "identifier"
                    && let Some(value) = node.child_by_field_name("value")
                {
                    b.holds(scope, pattern, value);
                }
            }
        }
        "block" => {
            let inner = b.scope(scope, ScopeKind::Block);
            walk_children(b, node, inner, d);
        }
        "closure_expression" | "match_arm" | "for_expression" => {
            let inner = b.scope(scope, ScopeKind::Block);
            let pattern = node.child_by_field_name("pattern");
            let parameters = node.child_by_field_name("parameters");
            // A loop's iterable is evaluated before its pattern binds anything.
            let outside = node
                .child_by_field_name("value")
                .filter(|_| node.kind() == "for_expression");
            if let Some(v) = outside {
                walk(b, v, scope, d);
            }
            if let Some(p) = pattern {
                // A match guard reads names and binds none.
                let guard = p.child_by_field_name("condition");
                if p.kind() == "match_pattern" {
                    for part in children(p) {
                        if Some(part) != guard {
                            let how = How {
                                refutable: true,
                                ..How::default()
                            };
                            bind(b, part, inner, None, how, d);
                        }
                    }
                    if let Some(g) = guard {
                        walk(b, g, inner, d);
                    }
                } else {
                    bind(b, p, inner, None, How::default(), d);
                }
            }
            if let Some(p) = parameters {
                for param in children(p) {
                    if param.kind() == "parameter" {
                        walk(b, param, inner, d);
                    } else {
                        bind(b, param, inner, None, How::default(), d);
                    }
                }
            }
            for child in children(node) {
                if Some(child) != pattern && Some(child) != parameters && Some(child) != outside {
                    walk(b, child, inner, d);
                }
            }
        }
        "if_expression" | "while_expression" => {
            // What `let` binds here is seen in the condition and the body only.
            let inner = b.scope(scope, ScopeKind::Block);
            if let Some(condition) = node.child_by_field_name("condition") {
                let parts = match condition.kind() {
                    "let_chain" => children(condition),
                    _ => vec![condition],
                };
                for part in parts {
                    if part.kind() != "let_condition" {
                        walk(b, part, inner, d);
                        continue;
                    }
                    if let Some(v) = part.child_by_field_name("value") {
                        walk(b, v, inner, d);
                    }
                    if let Some(p) = part.child_by_field_name("pattern") {
                        // Later conditions and the body see it, this value does not.
                        let how = How {
                            from: Some(end_of(part)),
                            refutable: true,
                            ..How::default()
                        };
                        bind(b, p, inner, None, how, d);
                    }
                }
            }
            for field in ["consequence", "body"] {
                if let Some(child) = node.child_by_field_name(field) {
                    walk(b, child, inner, d);
                }
            }
            if let Some(other) = node.child_by_field_name("alternative") {
                walk(b, other, scope, d);
            }
        }
        "assignment_expression" => {
            let left = node.child_by_field_name("left");
            if let (Some(left), Some(value)) = (left, node.child_by_field_name("right")) {
                let holds = match left.kind() == "identifier" && is_function(value) {
                    true => Holds::Function,
                    false => Holds::Unknown,
                };
                // `(f, g) = (a, b)` assigns to each.
                let mut targets = vec![left];
                while let Some(target) = targets.pop() {
                    match target.kind() {
                        "identifier" => {
                            let name = b.text(target);
                            b.assigned.push((scope, name, holds.clone()));
                        }
                        "tuple_expression" | "array_expression" => {
                            targets.extend(children(target));
                        }
                        _ => {}
                    }
                }
            }
            walk_children(b, node, scope, d);
        }
        // What is lent with `&mut` can be assigned where it goes.
        "reference_expression" => {
            if children(node)
                .iter()
                .any(|c| c.kind() == "mutable_specifier")
                && let Some(value) = node.child_by_field_name("value")
                && value.kind() == "identifier"
            {
                let name = b.text(value);
                b.assigned.push((scope, name, Holds::Unknown));
            }
            walk_children(b, node, scope, d);
        }
        "call_expression" => {
            if let Some(f) = node.child_by_field_name("function") {
                callee(b, f, scope, d);
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                walk(b, args, scope, d);
            }
        }
        "macro_invocation" => {
            if let Some(m) = node.child_by_field_name("macro") {
                use_of(b, SiteKind::MacroCall, m, scope);
            }
            for child in children(node) {
                if child.kind() == "token_tree" {
                    b.facts.gaps.possible_macro_calls += possible_calls(child);
                }
            }
        }
        "identifier" | "type_identifier" | "scoped_identifier" | "scoped_type_identifier" => {
            use_of(b, SiteKind::Reference, node, scope);
        }
        "field_expression" => member(b, node, SiteKind::Reference, scope, d),
        "struct_expression" => {
            let written = node.child_by_field_name("name");
            if let Some(t) = written {
                walk(b, t, scope, d);
            }
            let ty = written.map(|t| base_type(b, t));
            let Some(body) = node.child_by_field_name("body") else {
                return;
            };
            for field in children(body) {
                let key = match field.kind() {
                    "field_initializer" => field.child_by_field_name("field"),
                    // `{ name }` uses the value of that name as well.
                    "shorthand_field_initializer" => field.named_child(0),
                    _ => None,
                };
                if let Some(key) = key.filter(|k| k.kind() != "integer_literal") {
                    let q = Qualifier::Field(ty.clone());
                    b.site(SiteKind::Reference, key, q, scope);
                }
                match field.kind() {
                    "field_initializer" => {
                        if let Some(v) = field.child_by_field_name("value") {
                            walk(b, v, scope, d);
                        }
                    }
                    _ => walk(b, field, scope, d),
                }
            }
        }
        "line_comment"
        | "block_comment"
        | "string_literal"
        | "raw_string_literal"
        | "attribute_item"
        | "inner_attribute_item"
        // `'a` and the label of a loop name no item.
        | "lifetime"
        | "label" => {}
        _ => walk_children(b, node, scope, d),
    }
}

/// The names of a path. A leading `::` stays, as an empty first name.
fn segments(path: &str) -> Vec<String> {
    let rooted = path.trim_start().starts_with("::");
    path.split("::")
        .map(|s| s.trim().to_string())
        .enumerate()
        .filter(|(i, s)| !s.is_empty() || rooted && *i == 0)
        .map(|(_, s)| s)
        .collect()
}

fn use_of(b: &mut Builder, kind: SiteKind, node: Node, scope: ScopeId) {
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let path = node
                .child_by_field_name("path")
                .map(|p| path_uses(b, p, scope, &[], 0))
                .unwrap_or_default();
            b.site(kind, name, Qualifier::Path(path), scope);
        }
        // `_` stands for a type that is not written.
        _ if b.text(node) == "_" => {}
        _ => b.site(kind, node, Qualifier::None, scope),
    }
}

/// The names of the path `node`, in order. Each module or type that one of them names is used
/// there, as `State` is in `State::On`. A path that starts with `::` begins with an empty name.
/// `outer` is the path that the node continues, as in a `use` list.
fn path_uses(
    b: &mut Builder,
    node: Node,
    scope: ScopeId,
    outer: &[String],
    depth: u32,
) -> Vec<String> {
    if depth > MAX_DEPTH {
        b.cut_off();
        return Vec::new();
    }
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => {
            let mut names = match node.child_by_field_name("path") {
                Some(p) => path_uses(b, p, scope, outer, depth + 1),
                None => vec![String::new()],
            };
            if let Some(name) = node.child_by_field_name("name") {
                let q = Qualifier::Segment(names.clone());
                names.push(b.text(name));
                if b.text(name) != "Self" {
                    b.site(SiteKind::Reference, name, q, scope);
                }
            }
            names
        }
        // `Context::<u32>::new`.
        "generic_type" | "generic_type_with_turbofish" => {
            if let Some(arguments) = node.child_by_field_name("type_arguments") {
                walk(b, arguments, scope, depth + 1);
            }
            match node.child_by_field_name("type") {
                Some(t) => path_uses(b, t, scope, outer, depth + 1),
                None => Vec::new(),
            }
        }
        "identifier" | "type_identifier" => {
            let name = b.text(node);
            if name != "Self" {
                let q = Qualifier::Segment(outer.to_vec());
                b.site(SiteKind::Reference, node, q, scope);
            }
            [outer, &[name]].concat()
        }
        "crate" | "self" | "super" => [outer, &[b.text(node)]].concat(),
        // `<T as Trait>` and what the grammar gives other names.
        _ => {
            walk(b, node, scope, depth + 1);
            segments(&b.text(node))
        }
    }
}

/// The type and const parameters of an item are names in the scope `inner` of its own.
fn generics(b: &mut Builder, node: Node, inner: ScopeId) {
    let Some(parameters) = node.child_by_field_name("type_parameters") else {
        return;
    };
    for parameter in children(parameters) {
        let name = match parameter.kind() {
            "type_identifier" => Some(parameter),
            "type_parameter" | "const_parameter" => parameter.child_by_field_name("name"),
            _ => None,
        };
        if let Some(name) = name {
            b.local(inner, name, None);
        }
    }
}

/// `value.name`: a use of a member of the value.
fn member(b: &mut Builder, node: Node, kind: SiteKind, scope: ScopeId, depth: u32) {
    let (Some(value), Some(field)) = (
        node.child_by_field_name("value"),
        node.child_by_field_name("field"),
    ) else {
        return;
    };
    let q = match value.kind() {
        "self" => Qualifier::SelfReceiver,
        "identifier" => Qualifier::Name(b.text(value)),
        _ => constructor(b, value).map_or(Qualifier::Expression, Qualifier::New),
    };
    // `x.0` names no declared field.
    if field.kind() == "field_identifier" {
        b.site(kind, field, q, scope);
    }
    walk(b, value, scope, depth);
}

/// A supertype in the member scope `inner`.
fn base_site(b: &mut Builder, t: Node, inner: ScopeId, depth: u32) {
    let mut named = t;
    while named.kind() == "generic_type" {
        if let Some(args) = named.child_by_field_name("type_arguments") {
            walk(b, args, inner, depth);
        }
        match named.child_by_field_name("type") {
            Some(next) => named = next,
            None => return,
        }
    }
    match named.kind() {
        "type_identifier" | "scoped_type_identifier" => use_of(b, SiteKind::Base, named, inner),
        _ => {}
    }
}

fn callee(b: &mut Builder, f: Node, scope: ScopeId, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match f.kind() {
        "identifier" | "scoped_identifier" => use_of(b, SiteKind::Call, f, scope),
        "field_expression" => member(b, f, SiteKind::Call, scope, depth + 1),
        "generic_function" => {
            if let Some(arguments) = f.child_by_field_name("type_arguments") {
                walk(b, arguments, scope, depth + 1);
            }
            if let Some(inner) = f.child_by_field_name("function") {
                callee(b, inner, scope, depth + 1);
            }
        }
        _ => {
            let kind = match f.kind() {
                "index_expression" => SiteKind::ComputedCall,
                _ => SiteKind::ValueCall,
            };
            b.indirect(kind, f, scope);
            walk(b, f, scope, depth + 1);
        }
    }
}

/// The written type of a local without references, as [`base_type`] names it. The arguments of a
/// generic one follow directly, without the break or comment that may stand before them: the
/// resolver needs them, since a type from outside may lend the methods of what it is given.
fn local_type(b: &Builder, mut t: Node) -> String {
    while t.kind() == "reference_type" {
        match t.child_by_field_name("type") {
            Some(inner) => t = inner,
            None => return String::new(),
        }
    }
    let mut written = base_type(b, t);
    if t.kind() == "generic_type"
        && !written.is_empty()
        && let Some(arguments) = t.child_by_field_name("type_arguments")
    {
        written.push_str(&b.text(arguments));
    }
    written
}

/// The type's name without references and generic arguments.
fn base_type(b: &Builder, mut t: Node) -> String {
    // A loop, not recursion: `&&&&..T` can be arbitrarily deep.
    while matches!(t.kind(), "reference_type" | "generic_type") {
        match t.child_by_field_name("type") {
            Some(inner) => t = inner,
            None => return String::new(),
        }
    }
    b.text(t)
}

/// `Type::new(..)` or `Type { .. }` as a written hint of a local's type.
fn constructor(b: &Builder, v: Node) -> Option<String> {
    match v.kind() {
        "struct_expression" => v.child_by_field_name("name").map(|n| b.text(n)),
        "call_expression" => {
            let f = v.child_by_field_name("function")?;
            let name = f.child_by_field_name("name")?;
            (f.kind() == "scoped_identifier" && matches!(b.text(name).as_str(), "new" | "default"))
                .then(|| f.child_by_field_name("path").map(|p| b.text(p)))
                .flatten()
        }
        _ => None,
    }
}

/// How a pattern binds.
#[derive(Clone, Copy, Default)]
struct How {
    from: Option<Position>,
    refutable: bool,
    /// After `mut` or `ref`, or before `@`, a name can only bind.
    binds: bool,
}

fn end_of(node: Node) -> Position {
    let end = node.end_position();
    Position {
        line: end.row as u32 + 1,
        column: end.column as u32 + 1,
    }
}

fn bind(b: &mut Builder, pattern: Node, scope: ScopeId, ty: Option<String>, how: How, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match pattern.kind() {
        "identifier" => {
            let name = b.token(pattern);
            if how.refutable && !how.binds {
                // The name may be a constant's, so it is a use of it as well.
                b.site(SiteKind::Reference, pattern, Qualifier::None, scope);
                b.local_from(scope, pattern, ty, how.from, Some(name.at));
            } else {
                b.local_from(scope, pattern, ty, how.from, None);
                // A name that error recovery invented is not bound.
                if !how.binds
                    && let Some(bound) = b.facts.scopes[scope].names.get(&name.text)
                {
                    let index = bound.len() - 1;
                    b.bare.push((scope, name, index));
                }
            }
        }
        "shorthand_field_identifier" => b.local_from(scope, pattern, ty, how.from, None),
        // A path names what is matched: a variant, a constant or a type.
        // So does `None::<T>`, whose arguments are uses of their types.
        "scoped_identifier" | "generic_pattern" => walk(b, pattern, scope, depth + 1),
        "type_identifier" => {}
        // The bounds of `A..=B` are values to compare with.
        "range_pattern" => {
            for bound in children(pattern) {
                walk(b, bound, scope, depth + 1);
            }
        }
        kind => {
            let skip = pattern.child_by_field_name("type");
            if kind == "struct_pattern" {
                let ty = skip.map(|t| base_type(b, t));
                for field in children(pattern) {
                    if field.kind() == "field_pattern"
                        && let Some(name) = field.child_by_field_name("name")
                    {
                        let q = Qualifier::Field(ty.clone());
                        b.site(SiteKind::Reference, name, q, scope);
                    }
                }
            }
            // The type of `Name { .. }` and `Name(..)` is a use of it.
            if let Some(ty) = skip {
                walk(b, ty, scope, depth + 1);
            }
            for (i, child) in children(pattern).into_iter().enumerate() {
                if Some(child) != skip {
                    let how = How {
                        binds: matches!(
                            (kind, i),
                            ("mut_pattern" | "ref_pattern", _) | ("captured_pattern", 0)
                        ),
                        ..how
                    };
                    bind(b, child, scope, ty.clone(), how, depth + 1);
                }
            }
        }
    }
}

/// A bare name in a pattern that cannot fail still names a constant or unit struct, if one of
/// that name is in reach. So it is marked where the pattern's module, or a block around the
/// pattern, declares or imports the name, or imports by glob.
pub(super) fn settle(b: &mut Builder) {
    let bare = std::mem::take(&mut b.bare);
    let open = open_names(&b.facts, &bare);
    for ((scope, name, index), open) in bare.into_iter().zip(open) {
        if !open {
            continue;
        }
        let bound = b.facts.scopes[scope].names.get_mut(&name.text);
        if let Some(Binding::Local { or_constant, .. }) = bound.and_then(|x| x.get_mut(index)) {
            *or_constant = Some(name.at);
        }
        b.facts.sites.push(Site {
            kind: SiteKind::Reference,
            name,
            qualifier: Qualifier::None,
            scope,
        });
    }
}

/// For each bare name, whether the file leaves open that it is a constant.
fn open_names(facts: &FileFacts, bare: &[(ScopeId, Token, usize)]) -> Vec<bool> {
    let globs: HashSet<ScopeId> = facts
        .imports
        .iter()
        .filter(|i| i.local_name.is_none() && i.member.is_none())
        .map(|i| i.scope)
        .collect();
    let mut declared = HashSet::new();
    for (id, scope) in facts.scopes.iter().enumerate() {
        for (name, bound) in &scope.names {
            let value = bound.iter().any(|binding| match binding {
                Binding::Import(_) => true,
                Binding::Definition(d) => matches!(
                    facts.definitions[*d].kind,
                    SymbolKind::Constant | SymbolKind::Struct
                ),
                Binding::Local { .. } => false,
            });
            if value {
                declared.insert((id, name.as_str()));
            }
        }
    }
    bare.iter()
        .map(|(scope, name, _)| {
            let mut at = Some(*scope);
            while let Some(s) = at {
                if globs.contains(&s) || declared.contains(&(s, name.text.as_str())) {
                    return true;
                }
                // A module does not see the items of the module around it.
                let scope = &facts.scopes[s];
                at = scope.parent.filter(|_| scope.kind != ScopeKind::Module);
            }
            false
        })
        .collect()
}

fn join(prefix: Option<&str>, rest: &str) -> String {
    match prefix {
        Some(prefix) => format!("{prefix}::{rest}"),
        None => rest.to_string(),
    }
}

/// One part of a `use` declaration below the path `prefix`: its text, where it starts and what
/// is written last of it, which is nearer to `node` than the start is between nested braces.
fn use_tree(
    b: &mut Builder,
    node: Node,
    prefix: Option<(&str, Node, Node)>,
    scope: ScopeId,
    public: bool,
    depth: u32,
) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    let path = prefix.map(|p| p.0);
    let start = prefix.map(|p| p.1);
    let outer = path.map(segments).unwrap_or_default();
    match node.kind() {
        "self" => {
            // `a::b::{self}` brings in `b` itself.
            let Some((module, at, last)) = prefix else {
                return;
            };
            let local = last.child_by_field_name("name").unwrap_or(last);
            let local = b.token(local);
            b.import(at, module.to_string(), None, Some(local), scope, public);
        }
        "identifier" => {
            let module = path.unwrap_or_default().to_string();
            let at = start.unwrap_or(node);
            let name = b.token(node);
            b.import(at, module, Some(name.clone()), Some(name), scope, public);
        }
        "scoped_identifier" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            if let Some(p) = node.child_by_field_name("path") {
                path_uses(b, p, scope, &outer, 0);
            }
            let module = match node.child_by_field_name("path") {
                Some(p) => join(path, &b.text(p)),
                // `use ::name;`
                None if path.is_none() && b.text(node).starts_with("::") => "::".to_string(),
                None => path.unwrap_or_default().to_string(),
            };
            let at = start.unwrap_or(node);
            let name = b.token(name);
            b.import(at, module, Some(name.clone()), Some(name), scope, public);
        }
        "use_as_clause" => {
            let (Some(target), Some(alias)) = (
                node.child_by_field_name("path"),
                node.child_by_field_name("alias"),
            ) else {
                return;
            };
            // `a::b::{self as c}` brings in `b` under another name.
            if target.kind() == "self" {
                if let Some((module, at, last)) = prefix {
                    let alias = b.token(alias);
                    // As `use a::b as c`: the use of `b` is where it is written.
                    let name = last.child_by_field_name("name");
                    let name = name.or_else(|| (last.kind() == "identifier").then_some(last));
                    let (above, name) = match name {
                        Some(name) => {
                            let above = module.rsplit_once("::").map_or("", |(m, _)| m);
                            let rooted = above.is_empty() && module.starts_with("::");
                            (if rooted { "::" } else { above }, Some(b.token(name)))
                        }
                        None => (module, None),
                    };
                    b.import(at, above.to_string(), name, Some(alias), scope, public);
                }
                return;
            }
            let full = join(path, &b.text(target));
            let module = full.rsplit_once("::").map_or("", |(m, _)| m).to_string();
            if let Some(p) = target.child_by_field_name("path") {
                path_uses(b, p, scope, &outer, 0);
            }
            let member = target.child_by_field_name("name").unwrap_or(target);
            let at = start.unwrap_or(target);
            let (member, alias) = (b.token(member), b.token(alias));
            b.import(at, module, Some(member), Some(alias), scope, public);
        }
        "scoped_use_list" => {
            let written = node.child_by_field_name("path");
            let next = written.map(|p| (join(path, &b.text(p)), start.unwrap_or(p), p));
            if let Some(list) = node.child_by_field_name("list") {
                // `a::b::{self}` and `{self as c}` record `b` itself as what is imported.
                let itself = children(list).iter().any(|c| {
                    let renamed = c.child_by_field_name("path");
                    c.kind() == "self" || renamed.is_some_and(|p| p.kind() == "self")
                });
                let through = match itself {
                    true => written.and_then(|p| p.child_by_field_name("path")),
                    false => written,
                };
                if let Some(p) = through {
                    path_uses(b, p, scope, &outer, 0);
                }
                let prefix = next
                    .as_ref()
                    .map(|(p, start, last)| (p.as_str(), *start, *last))
                    .or(prefix);
                use_tree(b, list, prefix, scope, public, depth + 1);
            }
        }
        "use_list" => {
            for child in children(node) {
                use_tree(b, child, prefix, scope, public, depth + 1);
            }
        }
        "use_wildcard" => {
            let written = children(node).first().copied();
            if let Some(p) = written {
                path_uses(b, p, scope, &outer, 0);
            }
            let module = match written {
                Some(p) => join(path, &b.text(p)),
                None => path.unwrap_or_default().to_string(),
            };
            let at = start.or(written).unwrap_or(node);
            b.import(at, module, None, None, scope, public);
        }
        _ => {}
    }
}

/// `name(..)` sequences in macro arguments, which the grammar leaves unparsed.
fn possible_calls(tree: Node) -> u32 {
    let mut n = 0;
    let mut stack = vec![tree];
    while let Some(tree) = stack.pop() {
        let kids = children(tree);
        for (i, k) in kids.iter().enumerate() {
            if k.kind() == "token_tree" {
                stack.push(*k);
                if i > 0
                    && kids[i - 1].kind() == "identifier"
                    && k.child(0).is_some_and(|c| c.kind() == "(")
                {
                    n += 1;
                }
            }
        }
    }
    n
}
