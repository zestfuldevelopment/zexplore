use super::{Builder, MAX_DEPTH, children};
use crate::model::*;
use tree_sitter::Node;

pub(super) fn walk(b: &mut Builder, node: Node, scope: usize, depth: u32) {
    if depth > MAX_DEPTH {
        b.facts.truncated_subtrees += 1;
        return;
    }
    let d = depth + 1;
    let name = node.child_by_field_name("name");
    match node.kind() {
        "function_item" | "function_signature_item" => {
            let Some(name) = name else { return };
            let kind = if b.facts.scopes[scope].kind == ScopeKind::Type {
                DefKind::Method
            } else {
                DefKind::Function
            };
            let def = b.def(kind, name, node, scope);
            let inner = b.body(def, ScopeKind::Function);
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "struct_item" | "enum_item" | "union_item" | "trait_item" | "type_item" => {
            let Some(name) = name else { return };
            let kind = match node.kind() {
                "enum_item" => DefKind::Enum,
                "trait_item" => DefKind::Interface,
                "type_item" => DefKind::TypeAlias,
                _ => DefKind::Struct,
            };
            let def = b.def(kind, name, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "impl_item" => {
            let ty = node.child_by_field_name("type");
            let inner = b.scope(scope, ScopeKind::Type);
            b.facts.scopes[inner].type_name = ty.map(|t| base_type(b, t));
            if let Some(t) = node.child_by_field_name("trait") {
                walk(b, t, scope, d);
            }
            if let Some(t) = ty {
                walk(b, t, scope, d);
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk(b, body, inner, d);
            }
        }
        "mod_item" => {
            let Some(name) = name else { return };
            let def = b.def(DefKind::Module, name, node, scope);
            if let Some(body) = node.child_by_field_name("body") {
                let inner = b.body(def, ScopeKind::Module);
                walk(b, body, inner, d);
            }
        }
        "const_item" | "static_item" | "field_declaration" | "enum_variant" => {
            let Some(name) = name else { return };
            let kind = if node.kind() == "field_declaration" {
                DefKind::Field
            } else {
                DefKind::Constant
            };
            b.def(kind, name, node, scope);
            if kind == DefKind::Field {
                // `x.f()` calls a method, so a field is not found by name.
                let text = b.text(name);
                b.facts.scopes[scope].names.remove(&text);
            }
            for child in children(node) {
                if child != name {
                    walk(b, child, scope, d);
                }
            }
        }
        "macro_definition" => {
            if let Some(name) = name {
                b.def(DefKind::Macro, name, node, scope);
            }
        }
        "use_declaration" => {
            let public = children(node)
                .iter()
                .any(|c| c.kind() == "visibility_modifier");
            if let Some(arg) = node.child_by_field_name("argument") {
                use_tree(b, arg, "", scope, public, d);
            }
        }
        "parameter" | "let_declaration" => {
            let ty = node
                .child_by_field_name("type")
                .map(|t| base_type(b, t))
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
                bind(b, pattern, scope, ty, d);
            }
        }
        "closure_expression" | "block" | "match_arm" | "for_expression" => {
            let inner = b.scope(scope, ScopeKind::Block);
            if let Some(p) = node.child_by_field_name("pattern") {
                bind(b, p, inner, None, d);
            }
            if let Some(p) = node.child_by_field_name("parameters") {
                for param in children(p) {
                    if param.kind() == "identifier" {
                        b.local(inner, param, None);
                    } else {
                        walk(b, param, inner, d);
                    }
                }
            }
            let skip = [
                node.child_by_field_name("pattern"),
                node.child_by_field_name("parameters"),
            ];
            for child in children(node) {
                if !skip.contains(&Some(child)) {
                    walk(b, child, inner, d);
                }
            }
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
                occurrence_of(b, OccKind::MacroCall, m, scope);
            }
            for child in children(node) {
                if child.kind() == "token_tree" {
                    b.facts.opaque_macro_calls += opaque_calls(child);
                }
            }
        }
        "identifier" | "type_identifier" | "scoped_identifier" | "scoped_type_identifier" => {
            occurrence_of(b, OccKind::Reference, node, scope);
        }
        "field_expression" => {
            if let Some(v) = node.child_by_field_name("value") {
                walk(b, v, scope, d);
            }
        }
        "line_comment"
        | "block_comment"
        | "string_literal"
        | "raw_string_literal"
        | "attribute_item"
        | "inner_attribute_item" => {}
        _ => {
            for child in children(node) {
                walk(b, child, scope, d);
            }
        }
    }
}

fn occurrence_of(b: &mut Builder, kind: OccKind, node: Node, scope: usize) {
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let segments = node
                .child_by_field_name("path")
                .map(|p| {
                    b.text(p)
                        .split("::")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            b.occurrence(kind, name, Qualifier::Path(segments), scope);
        }
        _ => b.occurrence(kind, node, Qualifier::Bare, scope),
    }
}

fn callee(b: &mut Builder, f: Node, scope: usize, depth: u32) {
    match f.kind() {
        "identifier" | "scoped_identifier" => occurrence_of(b, OccKind::Call, f, scope),
        "field_expression" => {
            let (Some(value), Some(field)) = (
                f.child_by_field_name("value"),
                f.child_by_field_name("field"),
            ) else {
                return;
            };
            let q = match value.kind() {
                "self" => Qualifier::SelfRecv,
                "identifier" => Qualifier::Ident(b.text(value)),
                _ => Qualifier::Expr,
            };
            b.occurrence(OccKind::Call, field, q, scope);
            walk(b, value, scope, depth + 1);
        }
        "generic_function" => {
            if let Some(inner) = f.child_by_field_name("function") {
                callee(b, inner, scope, depth + 1);
            }
        }
        _ => walk(b, f, scope, depth + 1),
    }
}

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

fn bind(b: &mut Builder, pattern: Node, scope: usize, ty: Option<String>, depth: u32) {
    if depth > MAX_DEPTH {
        return;
    }
    match pattern.kind() {
        "identifier" | "shorthand_field_identifier" => b.local(scope, pattern, ty),
        "scoped_identifier" | "type_identifier" => {}
        _ => {
            let skip = pattern.child_by_field_name("type");
            for child in children(pattern) {
                if Some(child) != skip {
                    bind(b, child, scope, ty.clone(), depth + 1);
                }
            }
        }
    }
}

fn join(prefix: &str, rest: &str) -> String {
    if prefix.is_empty() {
        rest.to_string()
    } else {
        format!("{prefix}::{rest}")
    }
}

fn use_tree(b: &mut Builder, node: Node, prefix: &str, scope: usize, public: bool, depth: u32) {
    if depth > MAX_DEPTH {
        return;
    }
    match node.kind() {
        "identifier" | "self" => {
            let name = b.text(node);
            if name == "self" {
                let local = prefix.rsplit("::").next().unwrap_or(prefix).to_string();
                b.import(Some(local), prefix.to_string(), None, node, scope, public);
            } else {
                b.import(
                    Some(name.clone()),
                    prefix.to_string(),
                    Some(name),
                    node,
                    scope,
                    public,
                );
            }
        }
        "scoped_identifier" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let module = node
                .child_by_field_name("path")
                .map(|p| join(prefix, &b.text(p)))
                .unwrap_or(prefix.to_string());
            let text = b.text(name);
            b.import(Some(text.clone()), module, Some(text), name, scope, public);
        }
        "use_as_clause" => {
            let (Some(path), Some(alias)) = (
                node.child_by_field_name("path"),
                node.child_by_field_name("alias"),
            ) else {
                return;
            };
            let full = join(prefix, &b.text(path));
            let (module, member) = full
                .rsplit_once("::")
                .map(|(m, n)| (m.to_string(), n.to_string()))
                .unwrap_or((String::new(), full.clone()));
            let at = path.child_by_field_name("name").unwrap_or(path);
            b.import(Some(b.text(alias)), module, Some(member), at, scope, public);
        }
        "scoped_use_list" => {
            let next = node
                .child_by_field_name("path")
                .map(|p| join(prefix, &b.text(p)))
                .unwrap_or(prefix.to_string());
            if let Some(list) = node.child_by_field_name("list") {
                use_tree(b, list, &next, scope, public, depth + 1);
            }
        }
        "use_list" => {
            for child in children(node) {
                use_tree(b, child, prefix, scope, public, depth + 1);
            }
        }
        "use_wildcard" => {
            let module = children(node)
                .first()
                .map(|p| join(prefix, &b.text(*p)))
                .unwrap_or(prefix.to_string());
            b.import(None, module, None, node, scope, public);
        }
        _ => {}
    }
}

fn opaque_calls(tree: Node) -> u32 {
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
