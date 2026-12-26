use std::collections::{BTreeMap, HashMap};
use tree_sitter::Node;

use super::{Builder, MAX_DEPTH, children, is_function, line_of};
use crate::facts::{
    Binding, DefinitionId, Export, Holds, Qualifier, ScopeId, ScopeKind, SiteKind, SymbolKind,
    Token,
};

pub(super) fn walk(b: &mut Builder, node: Node, scope: ScopeId, depth: u32) {
    visit(b, node, scope, depth, None, false);
}

/// The declaration under `export` or `declare`. A bare `namespace A {}` is an expression to the
/// grammar.
fn declaration(node: Node) -> Node {
    let mut node = node;
    if node.kind() == "expression_statement"
        && let Some(inner) = node
            .named_child(0)
            .filter(|n| n.kind() == "internal_module")
    {
        return inner;
    }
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

/// Whether one of `words` stands before the name of a member.
fn has_word(member: Node, words: &[&str]) -> bool {
    let name = member.child_by_field_name("name");
    let mut cursor = member.walk();
    member
        .children(&mut cursor)
        .take_while(|c| Some(*c) != name)
        .any(|c| words.contains(&c.kind()))
}

/// Whether `method` is a `get` or `set` with a name that is written out, and then whether it is
/// static.
fn accessor(method: Node) -> Option<bool> {
    let name = method.child_by_field_name("name")?;
    let accesses = has_word(method, &["get", "set"]);
    (accesses && !is_computed(name)).then(|| has_word(method, &["static"]))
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
    // Members with computed keys are no symbols, so there is nothing to make one of them.
    let computed = signature
        .child_by_field_name("name")
        .is_some_and(is_computed);
    let one_side = has_word(signature, &["static"]) == has_word(next, &["static"]);
    fits && !computed && one_side && name(signature) == name(next) && accessor(signature).is_none()
}

/// Declarations of one name in one list of statements that are one symbol. The numbers are
/// their places in the list.
struct Group {
    /// Where the symbol stands.
    main: usize,
    kind: SymbolKind,
    all: Vec<usize>,
}

/// The declarations in `list` that merge: a class with interfaces and namespaces, a function or
/// enums with namespaces, several enums, several interfaces, or several namespaces.
fn merging(b: &Builder, list: &[Node]) -> Vec<Group> {
    use SymbolKind::{Class, Enum, Function, Interface, Module};
    let mut by_name: BTreeMap<String, Vec<(usize, SymbolKind)>> = BTreeMap::new();
    for (i, node) in list.iter().enumerate() {
        let declared = declaration(*node);
        let kind = match declared.kind() {
            "class_declaration" | "abstract_class_declaration" => Class,
            "interface_declaration" => Interface,
            "enum_declaration" => Enum,
            "internal_module" | "module" => Module,
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                // Its implementation or last signature stands for all of them.
                let next = list.get(i + 1);
                if next.is_some_and(|next| overloads(b, *node, *next)) {
                    continue;
                }
                Function
            }
            _ => continue,
        };
        let name = declared.child_by_field_name("name");
        let name = name.and_then(|n| match n.kind() {
            "nested_identifier" => dotted(n).first().copied(),
            "string" => None,
            _ => Some(n),
        });
        if let Some(name) = name {
            by_name.entry(b.text(name)).or_default().push((i, kind));
        }
    }
    let mut groups = Vec::new();
    for declared in by_name.into_values().filter(|d| d.len() > 1) {
        let of = |kinds: &[SymbolKind]| -> Vec<usize> {
            let fits = declared.iter().filter(|(_, kind)| kinds.contains(kind));
            fits.map(|(i, _)| *i).collect()
        };
        let mut add = |kind, with: &[SymbolKind]| {
            let all = of(with);
            if let (Some(&main), 2..) = (of(&[kind]).first(), all.len()) {
                groups.push(Group { main, kind, all });
            }
        };
        match (of(&[Class]).len(), of(&[Enum]).len(), of(&[Function]).len()) {
            (1, 0, 0) => add(Class, &[Class, Interface, Module]),
            (0, 1.., 0) => {
                add(Enum, &[Enum, Module]);
                add(Interface, &[Interface]);
            }
            (0, 0, 1) => {
                add(Function, &[Function, Module]);
                add(Interface, &[Interface]);
            }
            (0, 0, 0) => {
                add(Interface, &[Interface]);
                add(Module, &[Module]);
            }
            // Two classes or two functions of one name are an error.
            _ => {}
        }
    }
    groups
}

/// Gives a group its lines, once all of it was read: those of its main place and of each
/// declaration directly before or after that.
fn join_lines(b: &mut Builder, list: &[Node], group: &Group, def: DefinitionId) {
    let is_part = |i: usize| {
        list[i].kind() == "decorator"
            || group.all.contains(&i)
            || list
                .get(i + 1)
                .is_some_and(|next| overloads(b, list[i], *next))
    };
    let first = (0..group.main).rev().take_while(|i| is_part(*i)).last();
    let after = (group.main + 1..list.len()).take_while(|i| is_part(*i));
    let last = after.last().unwrap_or(group.main);
    // A decorator or a signature at an end belongs to what follows it.
    let beside = |i: &&usize| (first.unwrap_or(group.main)..=last).contains(*i);
    let lines: Vec<_> = group.all.iter().filter(beside).map(|i| list[*i]).collect();
    let rows = |n: &Node| {
        (
            n.start_position().row as u32 + 1,
            n.end_position().row as u32 + 1,
        )
    };
    let definition = &mut b.facts.definitions[def];
    for (first, last) in lines.iter().map(rows) {
        definition.extent.first = definition.extent.first.min(first);
        definition.extent.last = definition.extent.last.max(last);
    }
    definition.declarations.sort_by_key(|d| d.at);
}

/// Walks the children. A declaration is told the line where its decorators or earlier
/// overload signatures begin.
fn walk_children(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: Option<u32>) {
    let list: Vec<_> = children(node)
        .into_iter()
        .filter(|c| c.kind() != "comment")
        .collect();
    let mut start = first;
    // Those before an `export` belong to the function in it.
    let mut signatures = std::mem::take(&mut b.signatures);
    let groups = merging(b, &list);
    let mut merged: Vec<Option<DefinitionId>> = vec![None; groups.len()];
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
            if let Some(name) = name {
                let signature = Builder::declaration(written(name), line_of(*child), *child);
                signatures.push(signature);
            }
            for part in children(signature) {
                if Some(part) != name {
                    walk(b, part, inner, depth);
                }
            }
        } else {
            // The first of them brings the symbol, wherever it stands.
            let group = groups.iter().position(|g| g.all.contains(&i));
            if let Some(g) = group.filter(|g| merged[*g].is_none()) {
                let main = declaration(list[groups[g].main]);
                let name = main.child_by_field_name("name").map(|n| match n.kind() {
                    "nested_identifier" => dotted(n)[0],
                    _ => n,
                });
                if let Some(name) = name {
                    let def = b.define(groups[g].kind, name, line_of(main), main, scope);
                    merged[g] = Some(def);
                    for i in &groups[g].all {
                        let id = declaration(list[*i]).id();
                        b.merges.insert(id, (def, *i == groups[g].main));
                    }
                }
            }
            b.signatures = std::mem::take(&mut signatures);
            visit(b, *child, scope, depth, start, false);
            start = None;
            b.signatures.clear();
        }
    }
    for (group, def) in groups.iter().zip(merged) {
        if let Some(def) = def {
            join_lines(b, &list, group, def);
        }
    }
}

fn is_class(node: Node) -> bool {
    matches!(
        node.kind(),
        "class_declaration" | "abstract_class_declaration" | "class"
    )
}

fn visit(
    b: &mut Builder,
    node: Node,
    scope: ScopeId,
    depth: u32,
    start: Option<u32>,
    on_export: bool,
) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    let d = depth + 1;
    let first = start.unwrap_or_else(|| line_of(node));
    if is_class(node) {
        metadata_types(b, node, on_export);
    }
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
            let is_static = kind == SymbolKind::Method && has_word(node, &["static"]);
            if node.kind() == "method_definition" && may_be_any_name(b, name) {
                computed_class_member(b, name, scope, is_static, false);
            }
            let accessor =
                accessor(node).map(|is_static| (scope, is_static, b.text(written(name))));
            let property = accessor.as_ref().and_then(|key| b.accessors.get(key));
            let inner = match property {
                // A member with a computed key is no symbol.
                _ if is_computed(name) => b.scope(scope, ScopeKind::Function),
                Some(def) => b.accessor(*def, written(name), first, node),
                None => {
                    let def = b.define_or_merge(kind, written(name), first, node, scope);
                    b.facts.definitions[def.0].is_static = is_static;
                    if let Some(key) = accessor {
                        b.facts.definitions[def.0].property = true;
                        b.accessors.insert(key, def.0);
                    }
                    b.member_scope(def, ScopeKind::Function)
                }
            };
            if kind == SymbolKind::Function {
                b.own_this.insert(inner);
            }
            b.facts.scopes[inner].is_static = is_static;
            computed_name(b, name, scope, d);
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "object" => object(b, node, scope, d, None, None),
        "type_parameter" => {
            if let Some(n) = name {
                b.local(scope, n, None);
                b.local_holds(scope, n, Holds::Type);
            }
            for child in children(node) {
                if Some(child) != name {
                    walk(b, child, scope, d);
                }
            }
        }
        // These have no scope of their own to hold their type parameters.
        "function_type" | "constructor_type" | "call_signature" | "construct_signature"
            if node.child_by_field_name("type_parameters").is_some() =>
        {
            let inner = b.scope(scope, ScopeKind::Block);
            walk_children(b, node, inner, d, None);
        }
        // An object passed or returned takes a type from where it goes, which is not written.
        "arguments" | "return_statement" => {
            for child in children(node) {
                match child.kind() {
                    "object" => object(b, child, scope, d, None, Some(None)),
                    _ => walk(b, child, scope, d),
                }
            }
        }
        "as_expression" | "satisfies_expression" => {
            let parts = children(node);
            let ty = parts.get(1).filter(|t| t.kind() == "type_identifier");
            let ty = ty.map(|t| b.text(*t));
            for child in parts {
                match child.kind() {
                    "object" => object(b, child, scope, d, None, Some(ty.clone())),
                    _ => walk(b, child, scope, d),
                }
            }
        }
        "decorator" => match node.named_child(0) {
            // A decorator that is not itself a call is applied to what follows, which is one.
            Some(e) if e.kind() != "call_expression" => callee(b, e, scope, d),
            Some(e) => walk(b, e, scope, d),
            None => {}
        },
        "nested_type_identifier" => {
            let (Some(module), Some(name)) = (node.child_by_field_name("module"), name) else {
                return;
            };
            let q = match b.chain(module, "nested_identifier", "object", "property") {
                Some(chain) => Qualifier::TypeMember(chain),
                None => Qualifier::Expression,
            };
            b.site(SiteKind::Reference, name, q, scope);
            namespace_before_dot(b, module, scope, d);
        }
        "jsx_opening_element" | "jsx_closing_element" | "jsx_self_closing_element" => {
            for child in children(node) {
                // `<div>` is the document's own, and no name of the source.
                let intrinsic = Some(child) == name
                    && child.kind() == "identifier"
                    && b.text(child).starts_with(|c: char| c.is_ascii_lowercase());
                if !intrinsic {
                    walk(b, child, scope, d);
                }
            }
        }
        "class_declaration" | "abstract_class_declaration" | "interface_declaration" => {
            let Some(name) = name else { return };
            let kind = if node.kind() == "interface_declaration" {
                SymbolKind::Interface
            } else {
                SymbolKind::Class
            };
            let def = b.define_or_merge(kind, name, first, node, scope);
            let inner = b.member_scope(def, ScopeKind::Type);
            b.facts.scopes[inner].type_name = Some(b.text(name));
            for child in children(node) {
                match child.kind() {
                    "class_heritage" | "extends_type_clause" => {
                        heritage(b, child, inner, d);
                    }
                    _ if child != name => walk(b, child, inner, d),
                    _ => {}
                }
            }
        }
        "type_alias_declaration" => {
            let Some(name) = name else { return };
            b.define(SymbolKind::TypeAlias, name, first, node, scope);
            let generic = node.child_by_field_name("type_parameters").is_some();
            let inner = match generic {
                true => b.scope(scope, ScopeKind::Block),
                false => scope,
            };
            for child in children(node) {
                if child != name {
                    walk(b, child, inner, d);
                }
            }
        }
        "enum_declaration" => {
            let Some(name) = name else { return };
            let def = b.define_or_merge(SymbolKind::Enum, name, first, node, scope);
            let inner = b.member_scope(def, ScopeKind::Type);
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
                // A computed name, as `[Flags.A]`, is a use of what it names.
                let own = member.child_by_field_name("name").filter(|n| is_static(*n));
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
        // `var` in a block also assigns to a `var` of the same name around the block.
        "variable_declaration" => {
            if let Some(outer) = b.facts.scopes[scope].parent {
                for declarator in children(node) {
                    if let Some(name) = declarator.child_by_field_name("name")
                        && declarator.child_by_field_name("value").is_some()
                    {
                        assigned(b, name, outer, Holds::Unknown);
                    }
                }
            }
            walk_children(b, node, scope, d, start);
        }
        "public_field_definition" => {
            if let Some(name) = name {
                let is_static = has_word(node, &["static"]);
                if may_be_any_name(b, name) {
                    computed_class_member(b, name, scope, is_static, true);
                }
                if !is_computed(name) {
                    let def = b.define(SymbolKind::Field, written(name), first, node, scope);
                    b.facts.definitions[def].is_static = is_static;
                }
                computed_name(b, name, scope, d);
                let value = node.child_by_field_name("value");
                for child in children(node) {
                    if Some(child) == value && is_static {
                        let inner = b.scope(scope, ScopeKind::Block);
                        b.facts.scopes[inner].is_static = true;
                        walk(b, child, inner, d);
                    } else if child != name {
                        walk(b, child, scope, d);
                    }
                }
            }
        }
        "class_static_block" => {
            let inner = b.scope(scope, ScopeKind::Block);
            b.facts.scopes[inner].is_static = true;
            walk_children(b, node, inner, d, None);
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
                // `import("x").then(({ run }) => ..)` takes `run` out of the module.
                let from = match then_module(b, node) {
                    Some(module) => Qualifier::Imported(module),
                    None => taken_from(b, node, node.child_by_field_name("value"), scope),
                };
                member_reads(b, p, &from, scope, d);
                // `constructor(private x: T)` declares a field of the class as well.
                let mut cursor = node.walk();
                let declares = node
                    .children(&mut cursor)
                    .any(|c| matches!(c.kind(), "accessibility_modifier" | "readonly"));
                if ty.is_some() {
                    b.annotated.insert((scope, b.text(p)));
                }
                if let Some(class) = b.facts.scopes[scope].parent
                    && declares
                    && p.kind() == "identifier"
                    && b.facts.scopes[class].kind == ScopeKind::Type
                {
                    b.define(SymbolKind::Field, p, first, node, class);
                    bind(b, p, scope, ty.clone(), d);
                    b.local_holds(scope, p, Holds::Property);
                    return;
                }
                bind(b, p, scope, ty, d);
            }
        }
        "arrow_function"
        | "function_expression"
        | "generator_function"
        | "statement_block"
        | "for_statement"
        | "switch_body"
        | "for_in_statement"
        | "catch_clause" => {
            let inner = b.scope(scope, ScopeKind::Block);
            // A function expression's own name is seen inside it only.
            let function = matches!(node.kind(), "function_expression" | "generator_function");
            if function {
                b.own_this.insert(inner);
            }
            let own = name.filter(|_| function);
            if let Some(n) = own {
                b.local(inner, n, None);
            }
            // `for (x of xs)` without `const` or `let` assigns to an `x` that exists.
            let assigns =
                node.kind() == "for_in_statement" && node.child_by_field_name("kind").is_none();
            if assigns && let Some(left) = node.child_by_field_name("left") {
                assigned(b, left, scope, Holds::Unknown);
                shorthand_writes(b, left, scope);
                member_reads(b, left, &Qualifier::Expression, scope, d);
            }
            let param = node
                .child_by_field_name("parameter")
                .or_else(|| node.child_by_field_name("left"))
                .filter(|_| !assigns);
            if let Some(p) = param {
                member_reads(b, p, &Qualifier::Expression, inner, d);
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
            for (i, part) in parts.iter().enumerate() {
                let def = match i {
                    0 => b.define_or_merge(SymbolKind::Module, *part, first, node, inner),
                    _ => {
                        // `namespace a.b` exports `b` from `a`.
                        let local = b.token(*part);
                        b.facts.exports.push(Export {
                            exported: local.clone(),
                            local,
                            scope: inner,
                            clause: false,
                        });
                        let def = b.define(SymbolKind::Module, *part, first, node, inner);
                        (def, true)
                    }
                };
                inner = b.member_scope(def, ScopeKind::Module);
            }
            if parts.is_empty() {
                inner = b.scope(scope, ScopeKind::Module);
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk_children(b, body, inner, d, None);
            }
            if !parts.is_empty() && is_ambient(node) {
                export_all(b, inner);
            }
        }
        "import_statement" => import(b, node, scope),
        "export_statement" => export(b, node, scope, d, first),
        "assignment_expression" | "augmented_assignment_expression" => {
            if let Some(left) = node.child_by_field_name("left") {
                if let Some(value) = node.child_by_field_name("right") {
                    let from = receiver(b, value, scope);
                    member_reads(b, left, &from, scope, d);
                }
                let value = node
                    .child_by_field_name("right")
                    .filter(|_| node.kind() == "assignment_expression");
                let plain = value.filter(|_| left.kind() == "identifier");
                let holds = match plain.is_some_and(is_function) {
                    true => Holds::Function,
                    false => Holds::Unknown,
                };
                // `this.f = this.f.bind(this)` leaves the same function there.
                if !value.is_some_and(|v| is_bound_self(b, left, v)) {
                    assigned(b, left, scope, holds);
                }
                shorthand_writes(b, left, scope);
            }
            walk_children(b, node, scope, d, start);
        }
        "call_expression" | "new_expression" => {
            let f = node
                .child_by_field_name("function")
                .or_else(|| node.child_by_field_name("constructor"));
            if let Some(f) = f {
                match fixed_import(b, node) {
                    Some((path, module)) => import_call(b, node, path, module, scope),
                    None => callee(b, f, scope, d),
                }
            }
            if let (Some(f), Some(a)) = (f, node.child_by_field_name("arguments")) {
                set_members(b, f, a, scope);
                if calls_its_argument(b, f)
                    && let Some(called) = children(a).into_iter().find(|c| c.kind() != "comment")
                {
                    b.indirect(value_call(b, without_parentheses(called)), called, scope);
                }
            }
            for field in ["arguments", "type_arguments"] {
                if let Some(a) = node.child_by_field_name(field) {
                    walk(b, a, scope, d);
                }
            }
        }
        "member_expression" => member(b, node, SiteKind::Reference, scope, d),
        // `api["run"]` reads what `api.run` reads.
        "subscript_expression" => {
            if let (Some(key), Some(object)) =
                (key_name(b, node), node.child_by_field_name("object"))
            {
                let q = receiver(b, object, scope);
                b.site(SiteKind::Reference, key, q, scope);
            }
            walk_children(b, node, scope, d, start);
        }
        "identifier" | "type_identifier" | "shorthand_property_identifier" => {
            b.site(SiteKind::Reference, node, written_as(node), scope);
        }
        "comment" | "string" | "regex" => {}
        _ => walk_children(b, node, scope, d, start),
    }
}

/// An object literal. Its methods are reached through the object, so they are not bound by name.
///
/// `keys` says whether its keys may name declared fields: `Some(Some(T))` where a type is
/// written, `Some(None)` where one comes from somewhere not written, `None` for a new object.
fn object(
    b: &mut Builder,
    node: Node,
    scope: ScopeId,
    depth: u32,
    variable: Option<&str>,
    keys: Option<Option<String>>,
) {
    let mut properties: HashMap<String, DefinitionId> = HashMap::new();
    let arguments = b.key_arguments.take();
    for child in children(node) {
        let name = child.child_by_field_name("name");
        if let Some(ty) = &keys {
            let key = match child.kind() {
                "pair" => child.child_by_field_name("key").filter(|k| is_static(*k)),
                "shorthand_property_identifier" => Some(child),
                _ => None,
            };
            if let Some(key) = key {
                let q = Qualifier::Field(ty.clone());
                if let Some(arguments) = &arguments {
                    let at = b.token(written(key)).at;
                    b.facts.key_arguments.push((at, arguments.clone()));
                }
                b.site(SiteKind::Reference, written(key), q, scope);
            }
        }
        match (child.kind(), name) {
            ("method_definition", Some(name)) => {
                let method = written(name);
                let accessor = accessor(child).map(|_| b.text(method));
                let first = line_of(child);
                let property = accessor.as_ref().and_then(|name| properties.get(name));
                let inner = match property {
                    _ if is_computed(name) => b.scope(scope, ScopeKind::Function),
                    Some(def) => b.accessor(*def, method, first, child),
                    None => {
                        b.object = variable.map(str::to_string);
                        let def = b.declare(SymbolKind::Method, method, first, child, scope);
                        if let Some(name) = accessor {
                            b.facts.definitions[def].property = true;
                            properties.insert(name, def);
                        }
                        b.body(def, ScopeKind::Function)
                    }
                };
                b.own_this.insert(inner);
                computed_name(b, name, scope, depth + 1);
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
    // A function held by a `const` of a module is a definition. A `let` or `var` stays a
    // variable, because it can get another value. Inside a function it is a local that shadows.
    let top = b.facts.scopes[scope].kind == ScopeKind::Module;
    let fixed = node
        .parent()
        .and_then(|p| p.child_by_field_name("kind"))
        .is_some_and(|k| b.text(k) == "const");
    let function = value
        .filter(|v| top && fixed && matches!(v.kind(), "arrow_function" | "function_expression"));
    let ty = annotation(b, node).or_else(|| {
        let made = value.and_then(|v| constructed(b, v));
        made.map(|class| format!("new {class}"))
    });
    let held = match fixed {
        true => SymbolKind::Constant,
        false => SymbolKind::Variable,
    };
    // A function's or a class's definition is all that is read below, so its variable's
    // written type is read here.
    let holds_definition = function.is_some() || value.is_some_and(|v| v.kind() == "class");
    if top
        && holds_definition
        && name.kind() == "identifier"
        && let Some(written_type) = node.child_by_field_name("type")
    {
        walk(b, written_type, scope, depth);
    }
    if name.kind() != "identifier" {
        let from = taken_from(b, node, value, scope);
        let module = value
            .filter(|_| fixed && !top && name.kind() == "object_pattern")
            .and_then(|v| namespace(b, v, scope).or_else(|| imported_module(b, v)));
        if module.is_none() {
            member_reads(b, name, &from, scope, depth);
        }
        if let Some(module) = module {
            destructure_namespace(b, name, &module, &from, scope, depth);
        } else if top {
            let mut names = Vec::new();
            targets(b, name, scope, depth, &mut names);
            for bound in names {
                b.define(held, bound, first, node, scope);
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
        let def = b.define(held, name, first, node, scope);
        if let Some(class) = value.filter(|v| v.kind() == "class") {
            let inner = b.body(def, ScopeKind::Type);
            metadata_types(b, class, false);
            class_value(b, class, inner, depth);
            return;
        }
    } else {
        if annotation(b, node).is_some() {
            b.annotated.insert((scope, b.text(name)));
        }
        b.local(scope, name, ty);
        if let Some(value) = value {
            b.holds(scope, name, value);
        }
    }
    let variable = (name.kind() == "identifier").then(|| b.text(name));
    for child in children(node) {
        if child == name {
        } else if Some(child) == value && child.kind() == "object" {
            let typed = annotation(b, node).map(Some);
            b.key_arguments = key_arguments(b, node);
            object(b, child, scope, depth, variable.as_deref(), typed);
        } else {
            walk(b, child, scope, depth);
        }
    }
}

fn decorated(node: Node) -> bool {
    #[cfg(test)]
    tests::step();
    node.child_by_field_name("decorator").is_some()
}

/// With emitDecoratorMetadata a member annotation can refer to a value.
/// One decorator anywhere on this class keeps all its member annotations
/// open. Look only at signatures, never at a body, initializer or heritage.
fn metadata_types(b: &mut Builder, class: Node, on_export: bool) {
    if b.metadata_classes.contains(&class.id()) {
        return;
    }
    let Some(body) = class.child_by_field_name("body") else {
        return;
    };
    let mut has_decorator = on_export || decorated(class);
    let mut types = Vec::new();
    for member in children(body) {
        // A method decorator is a sibling. A field's is its own child.
        has_decorator |= member.kind() == "decorator" || decorated(member);
        types.extend(member.child_by_field_name("type"));
        types.extend(member.child_by_field_name("return_type"));
        if let Some(parameters) = member.child_by_field_name("parameters") {
            for parameter in children(parameters) {
                has_decorator |= decorated(parameter);
                types.extend(parameter.child_by_field_name("type"));
            }
        }
    }
    if has_decorator {
        // Include nested arguments, unions and qualified type names.
        while let Some(node) = types.pop() {
            #[cfg(test)]
            tests::step();
            if node.kind() == "type_identifier" {
                b.facts.metadata_types.insert(Builder::position(node));
            } else if is_class(node) {
                // A computed key can contain a class. This walk already
                // covers all its annotations, including nested classes.
                b.metadata_classes.insert(node.id());
            }
            types.extend(children(node));
        }
    }
}

/// A class written as a value. Its methods are reached through it, not by their bare names.
fn class_value(b: &mut Builder, class: Node, inner: ScopeId, depth: u32) {
    let name = class.child_by_field_name("name");
    b.facts.scopes[inner].type_name = name.map(|n| b.text(n));
    if let Some(base) = extended(class) {
        let named = match base.kind() {
            "member_expression" => base.child_by_field_name("property"),
            "identifier" => Some(base),
            _ => None,
        };
        match named {
            Some(named) => b.facts.scopes[inner].base_at = Some(b.token(named).at),
            None => b.facts.scopes[inner].unknown_bases.push(0),
        }
    }
    for child in children(class) {
        if Some(child) != name {
            walk(b, child, inner, depth + 1);
        }
    }
}

/// What a class extends.
fn extended(class: Node) -> Option<Node> {
    let heritage = children(class)
        .into_iter()
        .find(|c| c.kind() == "class_heritage")?;
    let clause = children(heritage)
        .into_iter()
        .find(|c| c.kind() == "extends_clause")?;
    clause.child_by_field_name("value")
}

/// Whether the node is in a `declare`.
fn is_ambient(node: Node) -> bool {
    std::iter::successors(node.parent(), |n| n.parent()).any(|n| n.kind() == "ambient_declaration")
}

/// In a `declare namespace` every declaration is exported.
fn export_all(b: &mut Builder, scope: ScopeId) {
    let names = b.facts.definitions.iter().filter(|d| d.scope == scope);
    let names: Vec<_> = names.map(|d| d.name.clone()).collect();
    for local in names {
        let exported = local.clone();
        b.facts.exports.push(Export {
            exported,
            local,
            scope,
            clause: false,
        });
    }
}

fn export(b: &mut Builder, node: Node, scope: ScopeId, depth: u32, first: u32) {
    let Some(source) = node.child_by_field_name("source") else {
        let before = b.facts.definitions.len();
        let mut cursor = node.walk();
        let default = node.children(&mut cursor).find(|c| c.kind() == "default");
        // In `@dec export default class {}` the decorator belongs to the
        // export. Looking up the parent at the class would walk from the root.
        let on_export = decorated(node);
        b.merged_into = None;
        for child in children(node) {
            match child.kind() {
                "export_clause" => {
                    for spec in children(child) {
                        let Some(name) = spec.child_by_field_name("name") else {
                            continue;
                        };
                        let local = b.token(written(name));
                        let exported = spec
                            .child_by_field_name("alias")
                            .map_or_else(|| local.clone(), |a| b.token(written(a)));
                        b.facts.exports.push(Export {
                            exported,
                            local,
                            scope,
                            clause: true,
                        });
                    }
                }
                // `export default name;`
                "identifier" if default.is_some() => {
                    let local = b.token(child);
                    let exported = Token {
                        text: "default".into(),
                        at: local.at,
                    };
                    b.facts.exports.push(Export {
                        exported,
                        local,
                        scope,
                        clause: true,
                    });
                }
                "decorator" => walk(b, child, scope, depth),
                _ => visit(b, child, scope, depth, Some(first), on_export),
            }
        }
        // What this statement declared at this level is exported.
        let merged = b.merged_into.take().filter(|d| *d < before);
        let declared: Vec<_> = b.facts.definitions[before..]
            .iter()
            .chain(merged.map(|d| &b.facts.definitions[d]))
            .filter(|d| d.scope == scope)
            .map(|d| d.name.clone())
            .collect();
        for local in declared {
            let exported = match default {
                Some(_) => Token {
                    text: "default".into(),
                    at: local.at,
                },
                None => local.clone(),
            };
            b.facts.exports.push(Export {
                exported,
                local,
                scope,
                clause: false,
            });
        }
        // The default is what this statement declares at this level, never something inside it: a
        // class or function without a name declares nothing here.
        let new = (before..b.facts.definitions.len())
            .find(|&def| b.facts.definitions[def].scope == scope);
        if let (Some(_), Some(def)) = (default, merged.or(new)) {
            b.bind_name(scope, "default".into(), Binding::Definition(def));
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
        "member_expression" => member(b, f, SiteKind::Call, scope, depth + 1),
        // `super(..)` is the base constructor, which the class already names.
        "super" => {}
        // `slots["run"](..)` is `slots.run(..)`.
        "subscript_expression" if key_name(b, f).is_some() => {
            let (Some(key), Some(object)) = (key_name(b, f), f.child_by_field_name("object"))
            else {
                return;
            };
            let q = receiver(b, object, scope);
            b.site(SiteKind::Call, key, q, scope);
            walk(b, object, scope, depth + 1);
        }
        _ => {
            b.indirect(value_call(b, f), f, scope);
            let called = bare(f);
            // `(Function as any)(text)`. As a value alone, `Function` is mostly a type to ask for.
            if called.kind() == "identifier" && b.text(called) == "Function" {
                b.site(SiteKind::Call, called, Qualifier::None, scope);
            }
            walk(b, f, scope, depth + 1);
        }
    }
}

/// Whether a call by a computed name stands where `value` starts, as in `table[k]().x()()`, where
/// the key is not written out. The calls around it start there too, and only one edge is kept of
/// those that start at one place.
fn returned_by_a_pick(b: &Builder, value: Node) -> bool {
    let mut value = bare(value);
    loop {
        let next = match value.kind() {
            "call_expression" => {
                let Some(inner) = value.child_by_field_name("function") else {
                    return false;
                };
                let inner = bare(inner);
                let key = inner.child_by_field_name("index");
                let is_picked = inner.kind() == "subscript_expression"
                    && !has_well_known_key(b, inner)
                    && key.is_some_and(|key| fixed_text(key).is_none() && key.kind() != "number");
                if is_picked {
                    return true;
                }
                Some(inner)
            }
            "member_expression" | "subscript_expression" => value.child_by_field_name("object"),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        value = bare(next);
    }
}

/// How something is called that no name stands for.
fn value_call(b: &Builder, value: Node) -> SiteKind {
    // `(table[k])()` and `(table[k] as Run)()` call what `table[k]()` calls.
    let called = bare(value);
    match called.kind() {
        "subscript_expression" if has_well_known_key(b, called) => SiteKind::SymbolCall,
        // In parentheses, a key that is written stays the plain value that it was.
        "subscript_expression" if called != value && key_name(b, called).is_some() => {
            SiteKind::ValueCall
        }
        "subscript_expression" | "import" => SiteKind::ComputedCall,
        _ if returned_by_a_pick(b, called) => SiteKind::ComputedCall,
        _ => SiteKind::ValueCall,
    }
}

/// `Reflect.apply(f)` is a call of `f` in another spelling. The other functions that call what they
/// get do so in code that is not here.
fn calls_its_argument(b: &Builder, function: Node) -> bool {
    // A chain can be as long as the file, so its text is only read if it can be one of these.
    if function.byte_range().len() > 64 {
        return false;
    }
    let chain = b.chain(function, "member_expression", "object", "property");
    let chain = chain.unwrap_or_default();
    matches!(
        chain.strip_prefix("globalThis.").unwrap_or(&chain),
        "Reflect.apply"
            | "Reflect.construct"
            | "Function.prototype.call"
            | "Function.prototype.apply"
    )
}

/// `object.name`: a use of a member of the object.
fn member(b: &mut Builder, node: Node, kind: SiteKind, scope: ScopeId, depth: u32) {
    // Whoever has `Reflect.apply` can call with it. If it is called here, the argument says so.
    // The call has the last name: one with `Function` for its name would run text.
    if kind == SiteKind::Reference
        && calls_its_argument(b, node)
        && let Some(property) = node.child_by_field_name("property")
    {
        b.indirect(SiteKind::ValueCall, property, scope);
    }
    let object = node.child_by_field_name("object");
    let property = node.child_by_field_name("property");
    if let (Some(o), Some(property)) = (object, property) {
        let q = receiver(b, o, scope);
        b.site(kind, property, q, scope);
    }
    if let Some(o) = object {
        walk(b, o, scope, depth);
    }
}

/// What a member of `object` is looked up on.
fn receiver(b: &Builder, object: Node, scope: ScopeId) -> Qualifier {
    if let Some(module) = imported_module(b, object) {
        // What follows `typeof` in a type is a value, and so is all that is awaited.
        let mut around = std::iter::successors(object.parent(), |p| p.parent());
        let after_typeof = around
            .find(|p| p.kind() != "member_expression")
            .is_some_and(|p| p.kind() == "type_query");
        return match without_parentheses(object).kind() == "call_expression" && !after_typeof {
            true => Qualifier::ImportedType(module),
            false => Qualifier::Imported(module),
        };
    }
    match object.kind() {
        "this" if is_class_this(b, scope) => Qualifier::SelfReceiver,
        "super" => Qualifier::Name("super".into()),
        "new_expression" => constructed(b, object).map_or(Qualifier::Expression, Qualifier::New),
        _ => b
            .chain(object, "member_expression", "object", "property")
            .map_or(Qualifier::Expression, Qualifier::Name),
    }
}

/// The text of a string or template that has nothing to work out in it.
fn fixed_text(node: Node) -> Option<Node> {
    if !matches!(node.kind(), "string" | "template_string") {
        return None;
    }
    match children(node).as_slice() {
        [text] if text.kind() == "string_fragment" => Some(*text),
        _ => None,
    }
}

/// The token of a key that names a member, as `run` in `slots["run"]`. A number is none, also in
/// quotes: `10`, `0xa` and `1_0` declare the same member, and `"10"` names each of them.
fn key_name<'a>(b: &Builder, subscript: Node<'a>) -> Option<Node<'a>> {
    let key = fixed_text(subscript.child_by_field_name("index")?)?;
    let may_be_number = |text: String| text.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    (!may_be_number(b.text(key))).then_some(key)
}

/// Whether the key is one of the symbols that the language itself names.
fn has_well_known_key(b: &Builder, subscript: Node) -> bool {
    const WELL_KNOWN: &[&str] = &[
        "asyncDispose",
        "asyncIterator",
        "dispose",
        "hasInstance",
        "isConcatSpreadable",
        "iterator",
        "match",
        "matchAll",
        "replace",
        "search",
        "species",
        "split",
        "toPrimitive",
        "toStringTag",
        "unscopables",
    ];
    let index = subscript.child_by_field_name("index");
    index.is_some_and(|i| {
        let object = i.child_by_field_name("object");
        let property = i.child_by_field_name("property");
        i.kind() == "member_expression"
            && object.is_some_and(|o| o.kind() == "identifier" && b.text(o) == "Symbol")
            && property.is_some_and(|p| WELL_KNOWN.contains(&b.text(p).as_str()))
    })
}

/// `import("x")` with a fixed path: the token of the path and the module.
fn fixed_import<'a>(b: &Builder, call: Node<'a>) -> Option<(Node<'a>, String)> {
    if call.kind() != "call_expression" || call.child_by_field_name("function")?.kind() != "import"
    {
        return None;
    }
    let path = fixed_text(call.child_by_field_name("arguments")?.named_child(0)?)?;
    Some((path, b.text(path)))
}

fn without_parentheses(mut node: Node) -> Node {
    while node.kind() == "parenthesized_expression"
        && let Some(inner) = node.named_child(0)
    {
        node = inner;
    }
    node
}

/// Whether `node` stands in a type, where nothing runs.
fn in_type(node: Node) -> bool {
    std::iter::successors(node.parent(), |p| p.parent())
        .any(|p| p.kind().contains("type") && p.kind() != "type_assertion")
}

/// The module that `value` is: `await import("x")`, or in a type `import("x")`.
fn imported_module(b: &Builder, value: Node) -> Option<String> {
    let value = without_parentheses(value);
    let call = match value.kind() {
        "await_expression" => without_parentheses(value.named_child(0)?),
        "call_expression" if in_type(value) => value,
        _ => return None,
    };
    fixed_import(b, call).map(|(_, module)| module)
}

/// Whether an object pattern names all that it takes, also in the patterns inside it.
fn names_all(pattern: Node) -> bool {
    pattern.kind() == "object_pattern"
        && children(pattern).iter().all(|entry| match entry.kind() {
            "rest_pattern" => false,
            "pair_pattern" => {
                let key = entry.child_by_field_name("key");
                let mut value = entry.child_by_field_name("value");
                // `{ a: { b } = fallback }`
                if let Some(v) = value.filter(|v| v.kind() == "assignment_pattern") {
                    value = v.child_by_field_name("left");
                }
                key.is_some_and(spells_name)
                    && value.is_none_or(|v| v.kind() != "object_pattern" || names_all(v))
            }
            _ => true,
        })
}

/// The function that `import("x").then(..)` calls with the module, if it is written there.
fn then_callback(import: Node) -> Option<Node> {
    let member = import
        .parent()
        .filter(|p| p.kind() == "member_expression")?;
    let call = member.parent().filter(|p| p.kind() == "call_expression")?;
    let first = call.child_by_field_name("arguments")?.named_child(0)?;
    matches!(first.kind(), "arrow_function" | "function_expression").then_some(first)
}

/// The module that the parameter `declaration` is taken apart from, as the first parameter of
/// such a function.
fn then_module(b: &Builder, declaration: Node) -> Option<String> {
    let list = declaration.parent()?;
    let function = list.parent()?;
    let call = function.parent()?.parent()?;
    let member = call.child_by_field_name("function")?;
    if member.kind() != "member_expression"
        || b.text(member.child_by_field_name("property")?) != "then"
        || list.named_child(0)? != declaration
    {
        return None;
    }
    let import = member.child_by_field_name("object")?;
    let (_, module) = fixed_import(b, import)?;
    (then_callback(import)? == function).then_some(module)
}

/// Whether the source shows each member that is taken from the module that `call` imports.
fn names_what_it_takes(b: &Builder, call: Node) -> bool {
    if in_type(call) {
        return true;
    }
    let parent = call.parent();
    let awaited = parent.is_some_and(|p| p.kind() == "await_expression");
    let mut value = if awaited {
        parent.unwrap_or(call)
    } else {
        call
    };
    while let Some(outer) = value.parent()
        && outer.kind() == "parenthesized_expression"
    {
        value = outer;
    }
    let Some(user) = value.parent() else {
        return false;
    };
    match user.kind() {
        // Only what loading the module does.
        "expression_statement" => true,
        "member_expression" if awaited => true,
        "variable_declarator" if awaited => user.child_by_field_name("name").is_some_and(names_all),
        "member_expression" => {
            let then = user
                .child_by_field_name("property")
                .is_some_and(|p| b.text(p) == "then");
            then && then_callback(call).is_some_and(|function| {
                // With no parameter it takes nothing.
                let lone = function.child_by_field_name("parameter");
                let list = function.child_by_field_name("parameters");
                let first = list.and_then(|l| l.named_child(0));
                let pattern = first.and_then(|p| p.child_by_field_name("pattern"));
                lone.is_none() && (first.is_none() || pattern.is_some_and(names_all))
            })
        }
        _ => false,
    }
}

/// An import of a fixed path. It is one by a computed name only where the module is passed on
/// whole and is of the repository.
fn import_call(b: &mut Builder, call: Node, path: Node, module: String, scope: ScopeId) {
    if names_what_it_takes(b, call) {
        b.import(path, module, None, None, scope, false);
    } else if let Some(f) = call.child_by_field_name("function") {
        b.site(SiteKind::ModuleValue, f, Qualifier::Imported(module), scope);
    }
}

/// How a name stands where it is written.
fn written_as(name: Node) -> Qualifier {
    match name.kind() {
        "type_identifier" => Qualifier::Type,
        _ => Qualifier::None,
    }
}

/// What the pattern of `declaration`, a variable or a parameter, takes its names from: a value
/// of the written type, or `value`.
fn taken_from(b: &Builder, declaration: Node, value: Option<Node>, scope: ScopeId) -> Qualifier {
    if declaration.child_by_field_name("type").is_some() {
        return annotation(b, declaration).map_or(Qualifier::Expression, Qualifier::Typed);
    }
    value.map_or(Qualifier::Expression, |v| receiver(b, v, scope))
}

/// A record for each member that `pattern` reads out of `from`.
fn member_reads(b: &mut Builder, pattern: Node, from: &Qualifier, scope: ScopeId, depth: u32) {
    if depth > MAX_DEPTH {
        b.cut_off();
        return;
    }
    match pattern.kind() {
        "object_pattern" => {
            for child in children(pattern) {
                member_read(b, child, from, scope, depth);
            }
        }
        "array_pattern" => {
            for child in children(pattern) {
                member_reads(b, child, &Qualifier::Expression, scope, depth + 1);
            }
        }
        // `{ a: { b } = fallback }`
        "assignment_pattern" | "object_assignment_pattern" => {
            if let Some(left) = pattern.child_by_field_name("left") {
                member_reads(b, left, from, scope, depth + 1);
            }
        }
        _ => {}
    }
}

/// One entry of an object pattern.
fn member_read(b: &mut Builder, entry: Node, from: &Qualifier, scope: ScopeId, depth: u32) {
    match entry.kind() {
        "shorthand_property_identifier_pattern" => {
            b.site(SiteKind::Reference, entry, from.clone(), scope);
        }
        "object_assignment_pattern" => {
            if let Some(left) = entry.child_by_field_name("left") {
                member_read(b, left, from, scope, depth);
            }
        }
        "pair_pattern" => {
            let key = entry.child_by_field_name("key");
            let value = entry.child_by_field_name("value");
            let named = key.filter(|k| spells_name(*k));
            let mut inner = Qualifier::Expression;
            if let Some(key) = named.map(written) {
                b.site(SiteKind::Reference, key, from.clone(), scope);
                if let Qualifier::Name(chain) = from {
                    inner = Qualifier::Name(format!("{chain}.{}", b.text(key)));
                }
            }
            if let Some(value) = value {
                member_reads(b, value, &inner, scope, depth + 1);
            }
        }
        _ => {}
    }
}

/// The module that `value` is, if it is the name of an `import * as ns`.
fn namespace(b: &Builder, value: Node, scope: ScopeId) -> Option<String> {
    if value.kind() != "identifier" {
        return None;
    }
    let name = b.text(value);
    let mut at = Some(scope);
    while let Some(s) = at {
        if let Some(bound) = b.facts.scopes[s].names.get(&name) {
            let [Binding::Import(i)] = bound.as_slice() else {
                return None;
            };
            let import = &b.facts.imports[*i];
            let whole = import.member.is_none() && !import.re_export;
            return whole.then(|| import.module.clone());
        }
        at = b.facts.scopes[s].parent;
    }
    None
}

/// `const { a, b: c } = ns` in a function: each name stands for the module's, as after an
/// import.
fn destructure_namespace(
    b: &mut Builder,
    pattern: Node,
    module: &str,
    from: &Qualifier,
    scope: ScopeId,
    depth: u32,
) {
    for entry in children(pattern) {
        let taken = match entry.kind() {
            "shorthand_property_identifier_pattern" => Some((entry, entry)),
            "pair_pattern" => entry
                .child_by_field_name("key")
                .filter(|k| spells_name(*k))
                .zip(
                    entry
                        .child_by_field_name("value")
                        .filter(|v| v.kind() == "identifier"),
                ),
            _ => None,
        };
        match taken {
            Some((member, local)) => {
                b.destructured(entry, module.to_string(), written(member), local, scope)
            }
            // A default, a nested pattern or the rest: a local like any other.
            None => {
                member_read(b, entry, from, scope, depth);
                bind(b, entry, scope, None, depth);
            }
        }
    }
}

/// Whether `this` in `scope` is the object of the class around it.
fn is_class_this(b: &Builder, scope: ScopeId) -> bool {
    let mut at = Some(scope);
    while let Some(s) = at {
        if b.own_this.contains(&s) {
            return false;
        }
        if b.facts.scopes[s].kind == ScopeKind::Type {
            break;
        }
        at = b.facts.scopes[s].parent;
    }
    true
}

/// The text of a string that is written out.
fn literal(b: &Builder, node: Node) -> Option<String> {
    let text = b.text(node);
    let inner = text.trim_matches(['"', '\'']);
    (node.kind() == "string" && !inner.is_empty()).then(|| inner.to_string())
}

/// Records what `Object.assign`, `Object.defineProperty` and their like assign by a name
/// that is written out.
fn set_members(b: &mut Builder, function: Node, arguments: Node, scope: ScopeId) {
    let callee = b.text(function);
    let mut cursor = arguments.walk();
    let values: Vec<Node> = arguments
        .named_children(&mut cursor)
        .filter(|a| a.kind() != "comment")
        .collect();
    let mut members = Vec::new();
    match (callee.as_str(), &values[..]) {
        (
            "Object.defineProperty" | "Reflect.defineProperty" | "Reflect.set",
            [object, name, ..],
        ) => match literal(b, *name) {
            Some(member) => members.push((*object, member)),
            None => rewrites(b, *object, scope),
        },
        // Of `vi`, whatever the file calls it.
        (stub, [name, ..]) if stub.ends_with(".stubGlobal") => match literal(b, *name) {
            Some(member) => members.push((*name, member)),
            None => _ = b.facts.rewritten.insert((scope, "globalThis".into())),
        },
        // A test's `vi.spyOn(process, "load").mockImplementation(f)`, also of `jest`.
        (spy, [object, name, ..]) if spy.ends_with(".spyOn") => match literal(b, *name) {
            Some(member) => _ = b.facts.patched_members.insert(member),
            None => rewrites(b, *object, scope),
        },
        ("Object.assign" | "Object.defineProperties", [object, sources @ ..]) => {
            for source in sources {
                if source.kind() != "object" {
                    rewrites(b, *object, scope);
                    continue;
                }
                for entry in children(*source) {
                    let key = match entry.kind() {
                        "pair" => entry.child_by_field_name("key"),
                        "method_definition" => entry.child_by_field_name("name"),
                        "shorthand_property_identifier" => Some(entry),
                        _ => None,
                    };
                    let member = key.and_then(|key| match key.kind() {
                        "string" => literal(b, key),
                        "computed_property_name" => None,
                        _ => Some(b.text(key)),
                    });
                    match member {
                        Some(member) => members.push((*object, member)),
                        None if entry.kind() == "comment" => {}
                        None => rewrites(b, *object, scope),
                    }
                }
            }
        }
        _ => {}
    }
    // The others assign, which runs the setter of a property.
    let defines = callee.contains(".defineProp");
    for (object, member) in members {
        if defines {
            b.facts.replaced_properties.insert(member.clone());
        }
        let own = object.kind() == "this" && is_class_this(b, scope);
        b.assigns_member(scope, member, own);
    }
}

/// Records that `object`, a chain of names, gets a member whose name is not written out.
fn rewrites(b: &mut Builder, object: Node, scope: ScopeId) {
    let chain = b.chain(bare(object), "member_expression", "object", "property");
    let chain = chain.map(|chain| (scope, chain));
    b.facts.rewritten.extend(chain);
}

/// The value itself, without parentheses and without what says its type.
fn bare(mut value: Node) -> Node {
    loop {
        let inner = match value.kind() {
            "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression" => children(value).into_iter().find(|c| c.kind() != "comment"),
            // `<any>value` and `(0, value)`
            "type_assertion" | "sequence_expression" => {
                let mut parts = children(value).into_iter();
                parts.rfind(|c| c.kind() != "comment")
            }
            _ => None,
        };
        match inner {
            Some(inner) => value = inner,
            None => return value,
        }
    }
}

/// Whether `value` is `left.bind(..)`.
fn is_bound_self(b: &Builder, left: Node, value: Node) -> bool {
    let callee = value.child_by_field_name("function");
    callee.is_some_and(|f| {
        let bind = f.child_by_field_name("property");
        let object = f.child_by_field_name("object");
        bind.is_some_and(|p| b.text(p) == "bind")
            && object.is_some_and(|o| b.text(o) == b.text(left))
    })
}

/// The names that the left side of an assignment changes, and the members of `this`.
fn assigned(b: &mut Builder, left: Node, scope: ScopeId, holds: Holds) {
    let mut stack = vec![left];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => {
                let name = b.text(node);
                b.assigned.push((scope, name, holds.clone()));
            }
            "member_expression" | "subscript_expression" => {
                let member = match node.kind() {
                    "member_expression" => node
                        .child_by_field_name("property")
                        .map(|property| b.text(property)),
                    _ => node
                        .child_by_field_name("index")
                        .and_then(|index| literal(b, index)),
                };
                let object = node.child_by_field_name("object");
                match (object, member) {
                    (Some(object), Some(member)) => {
                        let own = object.kind() == "this" && is_class_this(b, scope);
                        b.assigns_member(scope, member, own);
                    }
                    (Some(object), None) => {
                        let index = node.child_by_field_name("index");
                        if index.is_some_and(|index| index.kind() != "number") {
                            rewrites(b, object, scope);
                        }
                    }
                    _ => {}
                }
            }
            _ => stack.extend(children(node)),
        }
    }
}

/// Records what stands before the dots of a type: its first name is a namespace.
fn namespace_before_dot(b: &mut Builder, mut before: Node, scope: ScopeId, depth: u32) {
    while before.kind() == "nested_identifier" {
        let Some(object) = before.child_by_field_name("object") else {
            break;
        };
        before = object;
    }
    match before.kind() {
        "identifier" => {
            b.site(SiteKind::Reference, before, Qualifier::Namespace, scope);
        }
        _ => walk(b, before, scope, depth),
    }
}

/// `({ port } = o)` writes `port`. The walk records a plain target, and this a shorthand one.
fn shorthand_writes(b: &mut Builder, left: Node, scope: ScopeId) {
    let mut stack = vec![left];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "shorthand_property_identifier_pattern" => {
                b.site(SiteKind::Reference, node, Qualifier::None, scope);
            }
            // A default is no target, and the walk reads it.
            "assignment_pattern" | "object_assignment_pattern" => {
                stack.extend(node.child_by_field_name("left"));
            }
            "member_expression" | "subscript_expression" => {}
            _ => stack.extend(children(node)),
        }
    }
}

/// The supertypes of the class or interface whose member scope is `inner`.
fn heritage(b: &mut Builder, node: Node, inner: ScopeId, depth: u32) {
    let clauses = match node.kind() {
        "class_heritage" => children(node),
        _ => vec![node],
    };
    for clause in clauses {
        for part in children(clause) {
            let mut named = part;
            if named.kind() == "generic_type" {
                let outside = b.facts.scopes[inner].parent.unwrap_or(inner);
                if let Some(args) = named.child_by_field_name("type_arguments") {
                    walk(b, args, outside, depth);
                }
                match named.child_by_field_name("name") {
                    Some(n) => named = n,
                    None => continue,
                }
            }
            let (qualifier, name) = match named.kind() {
                "identifier" | "type_identifier" => (written_as(named), named),
                "member_expression" | "nested_type_identifier" => {
                    let (object, member) = match named.kind() {
                        "member_expression" => ("object", "property"),
                        _ => ("module", "name"),
                    };
                    let (Some(o), Some(m)) = (
                        named.child_by_field_name(object),
                        named.child_by_field_name(member),
                    ) else {
                        continue;
                    };
                    let chain = b.chain(o, "member_expression", "object", "property");
                    let chain =
                        chain.or_else(|| b.chain(o, "nested_identifier", "object", "property"));
                    // `implements ns.Shape` is a type, and `extends ns.Base` a value.
                    let in_type = named.kind() == "nested_type_identifier";
                    let q = match in_type {
                        true => {
                            namespace_before_dot(b, o, inner, depth);
                            chain.map(Qualifier::TypeMember)
                        }
                        false => {
                            walk(b, o, inner, depth);
                            chain.map(Qualifier::Name)
                        }
                    };
                    (q.unwrap_or(Qualifier::Expression), m)
                }
                // `extends mixin(A)`: the base is a value.
                _ => {
                    walk(b, part, inner, depth);
                    if clause.kind() != "implements_clause" {
                        b.facts.scopes[inner].unknown_bases.push(0);
                    }
                    continue;
                }
            };
            if clause.kind() != "implements_clause" {
                let base = b.text(part);
                b.facts.scopes[inner].bases.push(base);
            }
            b.site(SiteKind::Base, name, qualifier, inner);
        }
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

/// The names among the arguments of a written generic type that may be from outside: a key of an
/// object literal of that type may name a member of one of them.
fn key_arguments(b: &Builder, node: Node) -> Option<String> {
    let name = annotation(b, node)?;
    let t = node.child_by_field_name("type")?.named_child(0)?;
    // The keys of a container are not its elements'.
    let container = matches!(
        name.as_str(),
        "Array" | "Map" | "Set" | "Record" | "Promise" | "WeakMap"
    );
    if container || t.kind() != "generic_type" {
        return None;
    }
    let arguments = t.child_by_field_name("type_arguments")?;
    let mut named = Vec::new();
    let mut inside = children(arguments);
    while let Some(part) = inside.pop() {
        match part.kind() {
            "type_identifier" => named.push(b.text(part)),
            _ if named.len() < 8 && inside.len() < 64 => inside.extend(children(part)),
            _ => {}
        }
    }
    (!named.is_empty()).then(|| named.join(","))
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

/// Reads the expression in a member's name that is computed, as in `[Flags.A]() {}`.
fn computed_name(b: &mut Builder, name: Node, scope: ScopeId, depth: u32) {
    if name.kind() == "computed_property_name" {
        // It runs outside the class, so its `this` is neither the class nor an object of it.
        let mut around = scope;
        if b.facts.scopes[scope].kind == ScopeKind::Type {
            around = b.scope(scope, ScopeKind::Block);
            b.own_this.insert(around);
        }
        walk(b, name, around, depth);
    }
}

fn is_computed(name: Node) -> bool {
    name.kind() == "computed_property_name" && fixed_key(name).is_none()
}

/// The text of a member's name that is written in brackets, as in `['load']`. A method called
/// `constructor` in this way is not the constructor to the language, yet it is a symbol of that
/// name: beside the constructor, a use is open between the two.
fn fixed_key(name: Node) -> Option<Node> {
    if name.kind() != "computed_property_name" {
        return None;
    }
    let [key] = parts(name)[..] else { return None };
    if !matches!(key.kind(), "string" | "template_string") {
        return None;
    }
    match parts(key)[..] {
        [text] if text.kind() == "string_fragment" => Some(text),
        _ => None,
    }
}

/// The named children that are no comment.
fn parts(node: Node) -> Vec<Node> {
    children(node)
        .into_iter()
        .filter(|c| c.kind() != "comment")
        .collect()
}

/// Whether the name of a class's member may be any name: it is computed from what is not
/// written here. A number and a symbol of the language are no name that a member is called by.
fn may_be_any_name(b: &Builder, name: Node) -> bool {
    let has = |node: Node, kinds: &[&str]| parts(node).iter().any(|c| kinds.contains(&c.kind()));
    if name.kind() == "string" {
        return has(name, &["escape_sequence"]);
    }
    if name.kind() != "computed_property_name" {
        return false;
    }
    let [key] = parts(name)[..] else { return true };
    match key.kind() {
        "number" => false,
        "string" | "template_string" => has(key, &["escape_sequence", "template_substitution"]),
        "member_expression" => key
            .child_by_field_name("object")
            .is_none_or(|object| b.text(object) != "Symbol"),
        _ => true,
    }
}

fn computed_class_member(
    b: &mut Builder,
    name: Node,
    scope: ScopeId,
    is_static: bool,
    is_field: bool,
) {
    let key = match parts(name).as_slice() {
        [key] if key.kind() == "identifier" => Some(*key),
        [key] if key.kind() == "member_expression" => key.child_by_field_name("property"),
        _ => None,
    };
    let key = key.map(Builder::position);
    b.facts.scopes[scope]
        .computed_class_members
        .push(crate::facts::ComputedClassMember {
            key,
            is_static,
            is_field,
        });
}

/// Whether a member's name is written out, not computed.
fn is_static(name: Node) -> bool {
    matches!(name.kind(), "property_identifier" | "string" | "number")
}

/// Whether the key of a pattern spells a member's name as it is: an identifier, or a string
/// without an escape that is not empty.
fn spells_name(key: Node) -> bool {
    match key.kind() {
        "property_identifier" => true,
        "string" => matches!(children(key).as_slice(), [t] if t.kind() == "string_fragment"),
        _ => false,
    }
}

/// The node that spells a member's name: inside the quotes, for a string.
fn written(name: Node) -> Node {
    if let Some(text) = fixed_key(name) {
        return text;
    }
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
    let member = b.token(written(name));
    let local = spec
        .child_by_field_name("alias")
        .map(|a| b.token(written(a)))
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

#[cfg(test)]
mod tests {
    use super::super::{Grammar, on_this_thread, on_walker_thread};
    use std::cell::Cell;

    thread_local! {
        static STEPS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn step() {
        STEPS.set(STEPS.get() + 1);
    }

    /// Count decorator lookups and annotation nodes on the walker thread.
    fn measure(source: String) -> (crate::facts::FileFacts, usize) {
        on_walker_thread(|| {
            STEPS.set(0);
            let facts = on_this_thread(Grammar::TypeScript, source.as_bytes(), None)
                .expect("parsing without a stop callback finishes");
            assert_eq!(facts.gaps, Default::default());
            (facts, STEPS.get())
        })
    }

    /// EXP-COV-002. Tree-sitter starts at the root to find a parent.
    /// Getting the flag directly from the export costs one lookup there
    /// and one on the class regardless of namespace depth.
    #[test]
    fn exp_cov_002_metadata_work_grows_linearly_in_nested_namespaces() {
        for depth in [32, 64] {
            let (facts, steps) = measure(format!(
                "{}{}",
                "namespace N { export class C {} ".repeat(depth),
                " }".repeat(depth)
            ));
            assert_eq!(facts.exports.len(), depth);
            assert_eq!(steps, 2 * depth);
        }
    }

    /// The grammar accepts a class inside a computed key in a type
    /// even though tsc rejects the nested decorators (TS1206).
    #[test]
    fn exp_cov_002_metadata_visits_nested_class_annotations_once() {
        let count = |depth| {
            let (facts, steps) = measure(format!(
                "class Root {{ {}Parser{} }}",
                "@dec field!: { [(class { static readonly key = 'x'; ".repeat(depth),
                " }).key]: Parser };".repeat(depth)
            ));
            assert_eq!(facts.metadata_types.len(), depth);
            steps
        };
        assert_eq!(count(64), 2 * count(32));
    }
}
