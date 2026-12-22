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
        "function_definition" => {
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
        "class_definition" => {
            let Some(name) = name else { return };
            let def = b.def(DefKind::Class, name, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            if let Some(bases) = node.child_by_field_name("superclasses") {
                for base in children(bases) {
                    let text = b.text(base);
                    b.facts.scopes[inner].bases.push(text);
                }
                walk(b, bases, scope, d);
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk(b, body, inner, d);
            }
        }
        "typed_parameter" | "default_parameter" | "typed_default_parameter" => {
            let ty = node.child_by_field_name("type").map(|t| b.text(t));
            let id = name.or_else(|| node.named_child(0));
            for field in ["type", "value"] {
                if let Some(c) = node.child_by_field_name(field) {
                    walk(b, c, scope, d);
                }
            }
            if let Some(id) = id {
                bind(b, id, scope, ty, d);
            }
        }
        "parameters" | "lambda_parameters" => {
            for child in children(node) {
                if child.kind() == "identifier" {
                    b.local(scope, child, None);
                } else {
                    walk(b, child, scope, d);
                }
            }
        }
        "assignment" | "for_statement" | "for_in_clause" => {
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
                    walk(b, child, scope, d);
                }
            }
            if let Some(left) = left {
                if left.kind() == "identifier"
                    && b.facts.scopes[scope].kind == ScopeKind::Module
                    && node.kind() == "assignment"
                {
                    b.def(DefKind::Variable, left, node, scope);
                } else if left.kind() == "attribute" {
                    walk(b, left, scope, d);
                } else {
                    bind(b, left, scope, ty, d);
                }
            }
        }
        "import_statement" => {
            for child in children(node) {
                match child.kind() {
                    "dotted_name" => {
                        // `import a.b` binds `a`, and `a.b.f` is reached through it.
                        let full = b.text(child);
                        let head = full.split('.').next().unwrap_or(&full).to_string();
                        b.import(Some(head.clone()), head, None, child, scope, false);
                    }
                    "aliased_import" => {
                        if let (Some(n), Some(a)) = (
                            child.child_by_field_name("name"),
                            child.child_by_field_name("alias"),
                        ) {
                            b.import(Some(b.text(a)), b.text(n), None, n, scope, false);
                        }
                    }
                    _ => {}
                }
            }
        }
        "import_from_statement" => {
            let Some(module) = node.child_by_field_name("module_name") else {
                return;
            };
            let module_text = b.text(module);
            for child in children(node) {
                if child == module {
                    continue;
                }
                match child.kind() {
                    "dotted_name" => {
                        let member = b.text(child);
                        b.import(
                            Some(member.clone()),
                            module_text.clone(),
                            Some(member),
                            child,
                            scope,
                            true,
                        );
                    }
                    "aliased_import" => {
                        if let (Some(n), Some(a)) = (
                            child.child_by_field_name("name"),
                            child.child_by_field_name("alias"),
                        ) {
                            b.import(
                                Some(b.text(a)),
                                module_text.clone(),
                                Some(b.text(n)),
                                n,
                                scope,
                                true,
                            );
                        }
                    }
                    "wildcard_import" => {
                        b.import(None, module_text.clone(), None, child, scope, true)
                    }
                    _ => {}
                }
            }
        }
        "call" => {
            if let Some(f) = node.child_by_field_name("function") {
                callee(b, f, scope, d);
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                walk(b, args, scope, d);
            }
        }
        "keyword_argument" => {
            if let Some(v) = node.child_by_field_name("value") {
                walk(b, v, scope, d);
            }
        }
        "attribute" => {
            let object = node
                .child_by_field_name("object")
                .filter(|o| o.kind() == "identifier");
            if let (Some(o), Some(attr)) = (object, node.child_by_field_name("attribute")) {
                let qualifier = Qualifier::Ident(b.text(o));
                b.occurrence(OccKind::Reference, attr, qualifier, scope);
            }
            if let Some(o) = node.child_by_field_name("object") {
                walk(b, o, scope, d);
            }
        }
        "decorator" => {
            // A bare decorator is applied to the definition, which is a call.
            match node.named_child(0) {
                Some(e) if e.kind() != "call" => callee(b, e, scope, d),
                Some(e) => walk(b, e, scope, d),
                None => {}
            }
        }
        "identifier" => b.occurrence(OccKind::Reference, node, Qualifier::Bare, scope),
        "comment" => {}
        _ => {
            for child in children(node) {
                walk(b, child, scope, d);
            }
        }
    }
}

fn callee(b: &mut Builder, f: Node, scope: usize, depth: u32) {
    match f.kind() {
        "identifier" => b.occurrence(OccKind::Call, f, Qualifier::Bare, scope),
        "attribute" => {
            let (Some(object), Some(attr)) = (
                f.child_by_field_name("object"),
                f.child_by_field_name("attribute"),
            ) else {
                return;
            };
            let q = match object.kind() {
                "identifier" if matches!(b.text(object).as_str(), "self" | "cls") => {
                    Qualifier::SelfRecv
                }
                "identifier" => Qualifier::Ident(b.text(object)),
                _ => Qualifier::Expr,
            };
            b.occurrence(OccKind::Call, attr, q, scope);
            walk(b, object, scope, depth + 1);
        }
        _ => walk(b, f, scope, depth + 1),
    }
}

fn constructed(b: &Builder, v: Node) -> Option<String> {
    let f = (v.kind() == "call")
        .then(|| v.child_by_field_name("function"))
        .flatten()?;
    let name = b.text(f);
    name.starts_with(char::is_uppercase).then_some(name)
}

fn bind(b: &mut Builder, pattern: Node, scope: usize, ty: Option<String>, depth: u32) {
    if depth > MAX_DEPTH {
        return;
    }
    match pattern.kind() {
        "identifier" => b.local(scope, pattern, ty),
        "attribute" | "subscript" => walk(b, pattern, scope, depth + 1),
        _ => {
            for child in children(pattern) {
                bind(b, child, scope, ty.clone(), depth + 1);
            }
        }
    }
}
