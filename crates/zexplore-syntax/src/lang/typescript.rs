use tree_sitter::Node;

use super::{Builder, MAX_DEPTH, children, line_of};
use crate::facts::{Binding, Qualifier, ScopeId, ScopeKind, SiteKind, SymbolKind, Token};

pub(super) fn walk(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    visit(b, node, scope, depth, None);
}

/// The declaration under `export` or `declare`.
fn declaration(node: Node) -> Node {
    let mut node = node;
    while matches!(node.kind(), "export_statement" | "ambient_declaration") {
        let inner = node
            .child_by_field_name("declaration")
            .or_else(|| (node.kind() == "ambient_declaration").then(|| node.named_child(0))?);
        match inner {
            Some(inner) => node = inner,
            None => break,
        }
    }
    node
}

/// Whether `signature` is an overload of what follows it, so that the two are one symbol.
fn overloads(b: &Builder, signature: Node, next: Node) -> bool {
    let (signature, next) = (declaration(signature), declaration(next));
    let fits = match signature.kind() {
        "function_signature" => {
            matches!(next.kind(), "function_signature" | "function_declaration")
        }
        "method_signature" => matches!(next.kind(), "method_signature" | "method_definition"),
        _ => false,
    };
    let name = |n: Node| n.child_by_field_name("name").map(|name| b.text(name));
    fits && name(signature) == name(next)
}

/// Walks the children. A declaration is told the line where its decorators or earlier
/// overload signatures begin.
fn walk_children(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: Option<u32>) {
    let list: Vec<_> = children(node)
        .into_iter()
        .filter(|c| c.kind() != "comment")
        .collect();
    let mut start = first;
    for (i, child) in list.iter().enumerate() {
        if child.kind() == "decorator" {
            start = start.or(Some(line_of(*child)));
            walk(b, *child, scope, depth);
        } else if list
            .get(i + 1)
            .is_some_and(|next| overloads(b, *child, *next))
        {
            start = start.or(Some(line_of(*child)));
            // Its types are still uses of their names.
            let inner = b.scope(scope, ScopeKind::Function);
            let signature = declaration(*child);
            let name = signature.child_by_field_name("name");
            for part in children(signature) {
                if Some(part) != name {
                    walk(b, part, inner, depth);
                }
            }
        } else {
            visit(b, *child, scope, depth, start);
            start = None;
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
        "function_declaration"
        | "generator_function_declaration"
        | "method_definition"
        | "function_signature"
        | "method_signature"
        | "abstract_method_signature" => {
            let Some(name) = name else { return };
            let kind = if node.kind().contains("method") {
                SymbolKind::Method
            } else {
                SymbolKind::Function
            };
            let def = b.define(kind, written(name), first, node, scope);
            let inner = b.body(def, ScopeKind::Function);
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "object" => object(b, node, scope, d, None),
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            let Some(name) = name else { return };
            let kind = if node.kind() == "interface_declaration" {
                SymbolKind::Interface
            } else {
                SymbolKind::Class
            };
            let def = b.define(kind, name, first, node, scope);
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
        "type_alias_declaration" => {
            let Some(name) = name else { return };
            b.define(SymbolKind::TypeAlias, name, first, node, scope);
            for child in children(node) {
                if child != name {
                    walk(b, child, scope, d);
                }
            }
        }
        "enum_declaration" => {
            let Some(name) = name else { return };
            let def = b.define(SymbolKind::Enum, name, first, node, scope);
            let inner = b.body(def, ScopeKind::Type);
            let Some(body) = node.child_by_field_name("body") else {
                return;
            };
            for member in children(body) {
                let (id, value) = match member.kind() {
                    "enum_assignment" => (
                        member.child_by_field_name("name"),
                        member.child_by_field_name("value"),
                    ),
                    _ => (Some(member), None),
                };
                if let Some(id) = id.filter(|id| is_static(*id)) {
                    let id = written(id);
                    b.define(SymbolKind::EnumMember, id, line_of(member), member, inner);
                }
                if let Some(v) = value {
                    walk(b, v, inner, d);
                }
            }
        }
        // Reached in an interface's body only: a type literal's members are read below.
        "property_signature" => {
            let declared = name.filter(|n| is_static(*n));
            if let Some(n) = declared {
                b.define(SymbolKind::Field, written(n), first, node, scope);
            }
            for child in children(node) {
                if Some(child) != declared {
                    walk(b, child, scope, d);
                }
            }
        }
        // A type written in place. Its members are not symbols.
        "object_type" => {
            for member in children(node) {
                let own = member.child_by_field_name("name");
                if matches!(member.kind(), "property_signature" | "method_signature") {
                    for child in children(member) {
                        if Some(child) != own {
                            walk(b, child, scope, d);
                        }
                    }
                } else {
                    walk(b, member, scope, d);
                }
            }
        }
        "variable_declarator" => variable(b, node, scope, d, first),
        "public_field_definition" => {
            if let Some(name) = name {
                b.define(SymbolKind::Field, written(name), first, node, scope);
                for child in children(node) {
                    if child != name {
                        walk(b, child, scope, d);
                    }
                }
            }
        }
        "required_parameter" | "optional_parameter" => {
            let ty = annotation(b, node);
            let pattern = node.child_by_field_name("pattern");
            for child in children(node) {
                if Some(child) != pattern {
                    walk(b, child, scope, d);
                }
            }
            if let Some(p) = pattern {
                // `constructor(private x: T)` declares a field of the class as well.
                let mut cursor = node.walk();
                let declares = node
                    .children(&mut cursor)
                    .any(|c| matches!(c.kind(), "accessibility_modifier" | "readonly"));
                if let Some(class) = b.facts.scopes[scope].parent
                    && declares
                    && p.kind() == "identifier"
                    && b.facts.scopes[class].kind == ScopeKind::Type
                {
                    b.define(SymbolKind::Field, p, first, node, class);
                }
                bind(b, p, scope, ty, d);
            }
        }
        "arrow_function"
        | "function_expression"
        | "statement_block"
        | "for_statement"
        | "switch_body"
        | "for_in_statement"
        | "catch_clause" => {
            let inner = b.scope(scope, ScopeKind::Block);
            // A function expression's own name is seen inside it only.
            let own = name.filter(|_| node.kind() == "function_expression");
            if let Some(n) = own {
                b.local(inner, n, None);
            }
            // `for (x of xs)` without `const` or `let` assigns to an `x` that exists.
            let assigns =
                node.kind() == "for_in_statement" && node.child_by_field_name("kind").is_none();
            let param = node
                .child_by_field_name("parameter")
                .or_else(|| node.child_by_field_name("left"))
                .filter(|_| !assigns);
            if let Some(p) = param {
                bind(b, p, inner, None, d);
                for child in children(node) {
                    if child != p {
                        walk(b, child, inner, d);
                    }
                }
            } else {
                if own.is_some() {
                    for child in children(node) {
                        if Some(child) != own {
                            walk(b, child, inner, d);
                        }
                    }
                } else {
                    walk_children(b, node, inner, d, None);
                }
            }
        }
        "class" => {
            let inner = b.scope(scope, ScopeKind::Type);
            class_value(b, node, inner, d);
        }
        "internal_module" | "module" => {
            // `namespace a.b` is `b` in `a`. `declare module "x"` names another module, so it
            // adds nothing to its members' names.
            let parts = match name {
                Some(n) if n.kind() == "identifier" => vec![n],
                Some(n) if n.kind() == "nested_identifier" => dotted(n),
                _ => Vec::new(),
            };
            let mut inner = scope;
            for part in &parts {
                let def = b.define(SymbolKind::Module, *part, first, node, inner);
                inner = b.body(def, ScopeKind::Module);
            }
            if parts.is_empty() {
                inner = b.scope(scope, ScopeKind::Module);
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk_children(b, body, inner, d, None);
            }
        }
        "import_statement" => import(b, node, scope),
        "export_statement" => export(b, node, scope, d, first),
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
            let object = node.child_by_field_name("object");
            if let (Some(o), Some(property)) = (object, node.child_by_field_name("property"))
                && o.kind() == "identifier"
            {
                let qualifier = Qualifier::Name(b.text(o));
                b.site(SiteKind::Reference, property, qualifier, scope);
            }
            if let Some(o) = object {
                walk(b, o, scope, d);
            }
        }
        "identifier" | "type_identifier" | "shorthand_property_identifier" => {
            b.site(SiteKind::Reference, node, Qualifier::None, scope);
        }
        "comment" | "string" | "regex" => {}
        _ => walk_children(b, node, scope, d, start),
    }
}

/// An object literal. Its methods are reached through the object, so they are not bound by name.
fn object(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, variable: Option<&str>) {
    for child in children(node) {
        let name = child.child_by_field_name("name");
        match (child.kind(), name) {
            ("method_definition", Some(name)) => {
                b.object = variable.map(str::to_string);
                let method = written(name);
                let def = b.declare(SymbolKind::Method, method, line_of(child), child, scope);
                let inner = b.body(def, ScopeKind::Function);
                for part in children(child) {
                    if part != name {
                        walk(b, part, inner, depth + 1);
                    }
                }
            }
            _ => walk(b, child, scope, depth),
        }
    }
}

fn variable(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: u32) {
    let value = node.child_by_field_name("value");
    let Some(name) = node.child_by_field_name("name") else {
        return;
    };
    // A function held by a variable is a definition at module level only. Inside a function
    // it is a local that shadows.
    let top = b.facts.scopes[scope].kind == ScopeKind::Module;
    let function =
        value.filter(|v| top && matches!(v.kind(), "arrow_function" | "function_expression"));
    let ty = annotation(b, node).or_else(|| value.and_then(|v| constructed(b, v)));
    if name.kind() != "identifier" {
        if top {
            let mut names = Vec::new();
            targets(b, name, scope, depth, &mut names);
            for bound in names {
                b.define(SymbolKind::Constant, bound, first, node, scope);
            }
        } else {
            bind(b, name, scope, None, depth);
        }
    } else if let Some(f) = function {
        let def = b.define(SymbolKind::Function, name, first, node, scope);
        let inner = b.body(def, ScopeKind::Function);
        walk(b, f, inner, depth);
        return;
    } else if top {
        let def = b.define(SymbolKind::Constant, name, first, node, scope);
        if let Some(class) = value.filter(|v| v.kind() == "class") {
            let inner = b.body(def, ScopeKind::Type);
            class_value(b, class, inner, depth);
            return;
        }
    } else {
        b.local(scope, name, ty);
    }
    let variable = (name.kind() == "identifier").then(|| b.text(name));
    for child in children(node) {
        if child == name {
        } else if Some(child) == value && child.kind() == "object" {
            object(b, child, scope, depth, variable.as_deref());
        } else {
            walk(b, child, scope, depth);
        }
    }
}

/// A class written as a value. Its methods are reached through it, not by their bare names.
fn class_value(b: &mut Builder, class: Node, inner: ScopeId, depth: u32) {
    let name = class.child_by_field_name("name");
    b.facts.scopes[inner].type_name = name.map(|n| b.text(n));
    for child in children(class) {
        if Some(child) != name {
            walk(b, child, inner, depth + 1);
        }
    }
}

fn export(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: u32) {
    let Some(source) = node.child_by_field_name("source") else {
        let before = b.facts.definitions.len();
        walk_children(b, node, scope, depth, Some(first));
        let mut cursor = node.walk();
        if node.children(&mut cursor).any(|c| c.kind() == "default")
            && b.facts.definitions.len() > before
        {
            b.bind_name(scope, "default".into(), Binding::Definition(before));
        }
        return;
    };
    let module = unquote(&b.text(source));
    let mut named = false;
    for clause in children(node) {
        match clause.kind() {
            "export_clause" => {
                named = true;
                for spec in children(clause) {
                    specifier(b, spec, &module, scope, true);
                }
            }
            // `export * as name from "./a"`
            "namespace_export" => {
                named = true;
                if let Some(id) = clause.named_child(0) {
                    let local = b.token(id);
                    b.import(id, module.clone(), None, Some(local), scope, true);
                }
            }
            _ => {}
        }
    }
    if !named {
        b.import(source, module, None, None, scope, true);
    }
}

fn callee(b: &mut Builder, f: Node, scope: ScopeId, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match f.kind() {
        "identifier" => b.site(SiteKind::Call, f, Qualifier::None, scope),
        "member_expression" => {
            let (Some(object), Some(property)) = (
                f.child_by_field_name("object"),
                f.child_by_field_name("property"),
            ) else {
                return;
            };
            let q = match object.kind() {
                "this" => Qualifier::SelfReceiver,
                "identifier" => Qualifier::Name(b.text(object)),
                _ => Qualifier::Expression,
            };
            b.site(SiteKind::Call, property, q, scope);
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

fn bind(b: &mut Builder, pattern: Node, scope: ScopeId, ty: Option<String>, depth: u32) {
    let mut names = Vec::new();
    targets(b, pattern, scope, depth, &mut names);
    for name in names {
        b.local(scope, name, ty.clone());
    }
}

/// The names that a pattern binds. Defaults and computed keys in it are uses, and are walked.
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
        "identifier" | "shorthand_property_identifier_pattern" => names.push(pattern),
        "computed_property_name" => walk(b, pattern, scope, depth + 1),
        "object_assignment_pattern" | "assignment_pattern" => {
            if let Some(left) = pattern.child_by_field_name("left") {
                targets(b, left, scope, depth + 1, names);
            }
            if let Some(default) = pattern.child_by_field_name("right") {
                walk(b, default, scope, depth + 1);
            }
        }
        _ => {
            for child in children(pattern) {
                targets(b, child, scope, depth + 1, names);
            }
        }
    }
}

/// Whether a member's name is written out, not computed.
fn is_static(name: Node) -> bool {
    matches!(name.kind(), "property_identifier" | "string" | "number")
}

/// The node that spells a member's name: inside the quotes, for a string.
fn written(name: Node) -> Node {
    match children(name).as_slice() {
        [text] if name.kind() == "string" && text.kind() == "string_fragment" => *text,
        _ => name,
    }
}

/// The names in `a.b.c`, in order.
fn dotted(name: Node) -> Vec<Node> {
    let mut parts = Vec::new();
    let mut stack = vec![name];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "identifier" | "property_identifier" => parts.push(node),
            _ => stack.extend(children(node).into_iter().rev()),
        }
    }
    parts
}

fn unquote(s: &str) -> String {
    s.trim_matches(['"', '\'', '`']).to_string()
}

fn specifier(b: &mut Builder, spec: Node, module: &str, scope: ScopeId, re_export: bool) {
    let Some(name) = spec.child_by_field_name("name") else {
        return;
    };
    let member = b.token(name);
    let local = spec
        .child_by_field_name("alias")
        .map(|a| b.token(a))
        .unwrap_or_else(|| member.clone());
    b.import(
        name,
        module.to_string(),
        Some(member),
        Some(local),
        scope,
        re_export,
    );
}

fn import(b: &mut Builder, node: Node, scope: ScopeId) {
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
                    let local = b.token(part);
                    let member = Token {
                        text: "default".into(),
                        at: local.at,
                    };
                    b.import(
                        part,
                        module.clone(),
                        Some(member),
                        Some(local),
                        scope,
                        false,
                    );
                }
                "namespace_import" => {
                    if let Some(id) = part.named_child(0) {
                        let local = b.token(id);
                        b.import(id, module.clone(), None, Some(local), scope, false);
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
