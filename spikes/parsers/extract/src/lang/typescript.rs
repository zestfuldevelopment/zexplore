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
        "function_declaration"
        | "generator_function_declaration"
        | "method_definition"
        | "function_signature"
        | "method_signature"
        | "abstract_method_signature" => {
            let Some(name) = name else { return };
            let kind = if node.kind().contains("method") {
                DefKind::Method
            } else {
                DefKind::Function
            };
            // A method of an object literal is reached through the object, so it
            // must not bind its name, or hide one, in the enclosing scope.
            let in_object = node.parent().is_some_and(|p| p.kind() == "object");
            let text = b.text(name);
            let hidden = b.facts.scopes[scope].names.get(&text).cloned();
            let def = b.def(kind, name, node, scope);
            if in_object {
                match hidden {
                    Some(binding) => b.facts.scopes[scope].names.insert(text, binding),
                    None => b.facts.scopes[scope].names.remove(&text),
                };
            }
            let inner = b.body(def, ScopeKind::Function);
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            let Some(name) = name else { return };
            let kind = if node.kind() == "interface_declaration" {
                DefKind::Interface
            } else {
                DefKind::Class
            };
            let def = b.def(kind, name, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            for child in children(node) {
                if child.kind() == "class_heritage" {
                    for clause in children(child) {
                        if clause.kind() == "extends_clause"
                            && let Some(v) = clause.child_by_field_name("value")
                        {
                            let base = b.text(v);
                            b.facts.scopes[inner].bases.push(base);
                        }
                    }
                }
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "enum_declaration" | "type_alias_declaration" => {
            let Some(name) = name else { return };
            let kind = if node.kind() == "enum_declaration" {
                DefKind::Enum
            } else {
                DefKind::TypeAlias
            };
            b.def(kind, name, node, scope);
            for child in children(node) {
                if child != name {
                    walk(b, child, scope, d);
                }
            }
        }
        "variable_declarator" => {
            let value = node.child_by_field_name("value");
            let Some(name) = name else { return };
            let function =
                value.filter(|v| matches!(v.kind(), "arrow_function" | "function_expression"));
            let ty = annotation(b, node).or_else(|| value.and_then(|v| constructed(b, v)));
            if name.kind() != "identifier" {
                bind(b, name, scope, None, d);
            } else if let Some(f) = function {
                let def = b.def(DefKind::Function, name, node, scope);
                let inner = b.body(def, ScopeKind::Function);
                walk(b, f, inner, d);
                return;
            } else if b.facts.scopes[scope].kind == ScopeKind::Module {
                b.def(DefKind::Constant, name, node, scope);
            } else {
                b.local(scope, name, ty);
            }
            for child in children(node) {
                if child != name {
                    walk(b, child, scope, d);
                }
            }
        }
        "public_field_definition" => {
            if let Some(name) = name {
                b.def(DefKind::Field, name, node, scope);
                for child in children(node) {
                    if child != name {
                        walk(b, child, scope, d);
                    }
                }
            }
        }
        "required_parameter" | "optional_parameter" => {
            let ty = annotation(b, node);
            for child in children(node) {
                if Some(child) != node.child_by_field_name("pattern") {
                    walk(b, child, scope, d);
                }
            }
            if let Some(p) = node.child_by_field_name("pattern") {
                bind(b, p, scope, ty, d);
            }
        }
        "arrow_function"
        | "function_expression"
        | "statement_block"
        | "for_in_statement"
        | "catch_clause" => {
            let inner = b.scope(scope, ScopeKind::Block);
            let param = node
                .child_by_field_name("parameter")
                .or_else(|| node.child_by_field_name("left"));
            if let Some(p) = param {
                bind(b, p, inner, None, d);
            }
            for child in children(node) {
                if Some(child) != param {
                    walk(b, child, inner, d);
                }
            }
        }
        "import_statement" => import(b, node, scope),
        "export_statement" => {
            let Some(source) = node.child_by_field_name("source") else {
                let first = b.facts.defs.len();
                for child in children(node) {
                    walk(b, child, scope, d);
                }
                let mut cursor = node.walk();
                if node.children(&mut cursor).any(|c| c.kind() == "default")
                    && b.facts.defs.len() > first
                {
                    b.facts.scopes[scope]
                        .names
                        .insert("default".into(), Binding::Def(first));
                }
                return;
            };
            let module = unquote(&b.text(source));
            let mut named = false;
            for clause in children(node) {
                if clause.kind() == "export_clause" {
                    named = true;
                    for spec in children(clause) {
                        specifier(b, spec, &module, scope, true);
                    }
                }
            }
            if !named {
                b.import(None, module, None, source, scope, true);
            }
        }
        "call_expression" | "new_expression" => {
            let f = node
                .child_by_field_name("function")
                .or_else(|| node.child_by_field_name("constructor"));
            if let Some(f) = f {
                callee(b, f, scope, d);
            }
            for field in ["arguments", "type_arguments"] {
                if let Some(a) = node.child_by_field_name(field) {
                    walk(b, a, scope, d);
                }
            }
        }
        "member_expression" => {
            let object = node
                .child_by_field_name("object")
                .filter(|o| o.kind() == "identifier");
            if let (Some(o), Some(property)) = (object, node.child_by_field_name("property")) {
                let qualifier = Qualifier::Ident(b.text(o));
                b.occurrence(OccKind::Reference, property, qualifier, scope);
            }
            if let Some(o) = node.child_by_field_name("object") {
                walk(b, o, scope, d);
            }
        }
        "identifier" | "type_identifier" | "shorthand_property_identifier" => {
            b.occurrence(OccKind::Reference, node, Qualifier::Bare, scope);
        }
        "comment" | "string" | "regex" => {}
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
        "member_expression" => {
            let (Some(object), Some(property)) = (
                f.child_by_field_name("object"),
                f.child_by_field_name("property"),
            ) else {
                return;
            };
            let q = match object.kind() {
                "this" => Qualifier::SelfRecv,
                "identifier" => Qualifier::Ident(b.text(object)),
                _ => Qualifier::Expr,
            };
            b.occurrence(OccKind::Call, property, q, scope);
            walk(b, object, scope, depth + 1);
        }
        _ => walk(b, f, scope, depth + 1),
    }
}

fn annotation(b: &Builder, node: Node) -> Option<String> {
    let t = node.child_by_field_name("type")?.named_child(0)?;
    let t = if t.kind() == "generic_type" {
        t.child_by_field_name("name")?
    } else {
        t
    };
    (t.kind() == "type_identifier").then(|| b.text(t))
}

fn constructed(b: &Builder, v: Node) -> Option<String> {
    (v.kind() == "new_expression")
        .then(|| v.child_by_field_name("constructor").map(|c| b.text(c)))
        .flatten()
}

fn bind(b: &mut Builder, pattern: Node, scope: usize, ty: Option<String>, depth: u32) {
    if depth > MAX_DEPTH {
        return;
    }
    match pattern.kind() {
        "identifier" | "shorthand_property_identifier_pattern" => b.local(scope, pattern, ty),
        _ => {
            for child in children(pattern) {
                bind(b, child, scope, ty.clone(), depth + 1);
            }
        }
    }
}

fn unquote(s: &str) -> String {
    s.trim_matches(['"', '\'', '`']).to_string()
}

fn specifier(b: &mut Builder, spec: Node, module: &str, scope: usize, reexport: bool) {
    let Some(name) = spec.child_by_field_name("name") else {
        return;
    };
    let member = b.text(name);
    let local = spec
        .child_by_field_name("alias")
        .map(|a| b.text(a))
        .unwrap_or(member.clone());
    b.import(
        Some(local),
        module.to_string(),
        Some(member),
        name,
        scope,
        reexport,
    );
}

fn import(b: &mut Builder, node: Node, scope: usize) {
    let Some(source) = node.child_by_field_name("source") else {
        return;
    };
    let module = unquote(&b.text(source));
    for clause in children(node) {
        if clause.kind() != "import_clause" {
            continue;
        }
        for part in children(clause) {
            match part.kind() {
                "identifier" => {
                    let local = b.text(part);
                    b.import(
                        Some(local),
                        module.clone(),
                        Some("default".into()),
                        part,
                        scope,
                        false,
                    );
                }
                "namespace_import" => {
                    if let Some(id) = part.named_child(0) {
                        let local = b.text(id);
                        b.import(Some(local), module.clone(), None, id, scope, false);
                    }
                }
                "named_imports" => {
                    for spec in children(part) {
                        specifier(b, spec, &module, scope, false);
                    }
                }
                _ => {}
            }
        }
    }
}
