//! What the receiver of a call by a computed name can hold, where one file shows it (ZEXP-116).
//!
//! Everything here has to be shown. A form that is not known leaves the call open.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::facts::{Closed, ClosedCall};
use crate::passed_on::{At, each_node, position};

pub(crate) fn closed(root: Node, source: &[u8]) -> Closed {
    let text = |node: Node| &source[node.byte_range()];
    let (mut calls, mut names, mut imports) = (vec![], BTreeMap::new(), BTreeSet::new());
    let (mut exports, mut declared) = (vec![], vec![]);
    let (mut unsure, mut assigned) = (BTreeSet::new(), BTreeSet::new());
    let (mut runs_text, mut is_common, mut is_module) = (false, false, false);
    let mut is_decorated = false;
    each_node(root, |here| {
        let node = here.node;
        match node.kind() {
            "identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern" => {
                if is_in_a_type(here) {
                    return true;
                }
                runs_text |= matches!(text(node), b"eval" | b"Function");
                is_common |= matches!(text(node), b"module" | b"exports");
                if is_written(here) {
                    assigned.insert(text(node));
                }
                let uses: &mut Vec<_> = names.entry(text(node)).or_default();
                uses.push((node, what_use(here)));
            }
            "import_statement" => {
                is_module = true;
                // One inside `declare module` binds nothing outside it.
                if !is_at_the_top(here) {
                    return true;
                }
                each_node(node, |name| match name.node.kind() {
                    // `a as b` binds `b` only.
                    "import_specifier" => {
                        let alias = name.node.child_by_field_name("alias");
                        let bound = alias.or_else(|| name.node.child_by_field_name("name"));
                        imports.extend(bound.map(text));
                        false
                    }
                    "identifier" => {
                        imports.insert(text(name.node));
                        true
                    }
                    _ => true,
                });
            }
            "export_statement" => {
                is_module = true;
                if here.parent().is_some_and(|p| p.node.kind() == "program") {
                    exports.push(node);
                }
            }
            "function_declaration" | "generator_function_declaration" | "class_declaration" => {
                if let Some(name) = node.child_by_field_name("name") {
                    if node.kind() != "class_declaration" && uses_this(node) {
                        unsure.insert(text(name));
                    }
                    if is_at_the_top(here) {
                        declared.push(name);
                    }
                }
            }
            "variable_declarator" => {
                let is_constant = here
                    .parent()
                    .is_some_and(|p| p.node.child(0).is_some_and(|c| c.kind() == "const"));
                let name = node.child_by_field_name("name");
                let value = node.child_by_field_name("value");
                if is_constant
                    && let Some(name) = name.filter(|n| n.kind() == "identifier")
                    && value.is_some_and(|value| is_itself(value))
                    && here.parent().is_some_and(is_at_the_top)
                {
                    declared.push(name);
                }
            }
            // A decorator can put another value in the place of a class.
            "decorator" => is_decorated = true,
            "call_expression" => calls.extend(node.child_by_field_name("function")),
            _ => {}
        }
        true
    });
    // Text that runs can write to any name, and a script shares its names with other files.
    if runs_text || is_decorated || !is_module {
        return Closed::default();
    }
    let good = |name: &[u8]| !unsure.contains(name) && !assigned.contains(name);
    let locals: BTreeSet<&[u8]> = declared
        .iter()
        .map(|name| text(*name))
        .filter(|name| good(name))
        .collect();
    let offers_only = |name: Node| imports.contains(text(name)) || locals.contains(text(name));
    let is_closed_module = !is_common
        && exports
            .iter()
            .all(|export| is_closed_export(*export, &offers_only));
    let mut found = Closed {
        calls: vec![],
        is_closed_module,
    };
    for callee in calls {
        if callee.kind() != "subscript_expression" {
            continue;
        }
        let object = callee.child_by_field_name("object").map(unwrapped);
        let Some(object) = object.filter(|o| o.kind() == "identifier") else {
            continue;
        };
        let uses = names.get(text(object)).map(Vec::as_slice).unwrap_or(&[]);
        // The one declaration, and otherwise nothing but reads of members.
        let mut declarations = uses.iter().filter(|(_, what)| !matches!(what, Use::Read));
        let (Some(&(declaration, what)), None) = (declarations.next(), declarations.next()) else {
            continue;
        };
        if let Use::Namespace = what {
            let mut first = callee;
            while let Some(child) = first.child(0) {
                first = child;
            }
            found.calls.push(ClosedCall {
                at: position(first),
                namespace: position(declaration),
            });
        }
    }
    found
}

/// Whether the statement is one of the module itself, also behind `export`, so that the name it
/// binds is what the name means in an export.
fn is_at_the_top(here: At) -> bool {
    here.parent()
        .is_some_and(|parent| match parent.node.kind() {
            "program" => true,
            "export_statement" => is_at_the_top(parent),
            _ => false,
        })
}

#[derive(Clone, Copy)]
enum Use {
    /// `x.name` or `x[key]`, where nothing is written there.
    Read,
    /// `import * as x`
    Namespace,
    Other,
}

fn what_use(here: At) -> Use {
    let Some(parent) = here.parent() else {
        return Use::Other;
    };
    let is = |field: &str| parent.node.child_by_field_name(field) == Some(here.node);
    match parent.node.kind() {
        "member_expression" | "subscript_expression" if is("object") && !is_written(parent) => {
            Use::Read
        }
        // `(x as any)[key]`
        "parenthesized_expression" | "as_expression" | "non_null_expression" => what_use(parent),
        "namespace_import" => Use::Namespace,
        _ => Use::Other,
    }
}

/// Whether the place is written to or deleted, also as a part of a pattern.
fn is_written(here: At) -> bool {
    let Some(parent) = here.parent() else {
        return false;
    };
    let is = |field: &str| parent.node.child_by_field_name(field) == Some(here.node);
    match parent.node.kind() {
        "assignment_expression" | "augmented_assignment_expression" | "for_in_statement" => {
            is("left")
        }
        "update_expression" | "array_pattern" | "rest_pattern" => true,
        "unary_expression" => parent.node.child(0).is_some_and(|c| c.kind() == "delete"),
        "pair_pattern" => is("value"),
        "object_assignment_pattern" | "assignment_pattern" => is("left"),
        "object_pattern" => true,
        "parenthesized_expression" | "as_expression" | "non_null_expression" => is_written(parent),
        _ => false,
    }
}

fn is_in_a_type(mut here: At) -> bool {
    while let Some(parent) = here.parent() {
        if matches!(parent.node.kind(), "type_query" | "type_annotation") {
            return true;
        }
        here = parent;
    }
    false
}

fn unwrapped(mut node: Node) -> Node {
    while matches!(
        node.kind(),
        "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression"
    ) && let Some(inner) = node.named_child(0)
    {
        node = inner;
    }
    node
}

/// Whether `this` or `super` stands anywhere in the node.
fn uses_this(node: Node) -> bool {
    let mut found = false;
    each_node(node, |here| {
        found |= matches!(here.node.kind(), "this" | "super");
        !found
    });
    found
}

/// Whether a call of the value can run nothing but what is written there.
fn is_itself(value: Node) -> bool {
    let value = unwrapped(value);
    match value.kind() {
        "string" | "number" | "true" | "false" | "null" | "regex" | "object" | "array" => true,
        "arrow_function" | "function_expression" | "generator_function" => !uses_this(value),
        "template_string" => value
            .named_child(0)
            .is_none_or(|c| c.kind() != "template_substitution"),
        _ => false,
    }
}

/// Whether a top-level `export` offers nothing but definitions that are only themselves, and what
/// comes from other modules.
fn is_closed_export(export: Node, offers_only: &impl Fn(Node) -> bool) -> bool {
    if export.child_by_field_name("source").is_some() {
        return true;
    }
    if let Some(declaration) = export.child_by_field_name("declaration") {
        let mut cursor = declaration.walk();
        return match declaration.kind() {
            "function_declaration" | "generator_function_declaration" | "class_declaration" => {
                declaration
                    .child_by_field_name("name")
                    .is_some_and(offers_only)
            }
            // Without a body nothing is there when the code runs, and an `export *` can bring it.
            "function_signature" => declaration
                .child_by_field_name("name")
                .is_some_and(offers_only),
            "interface_declaration"
            | "type_alias_declaration"
            | "enum_declaration"
            | "internal_module" => true,
            "lexical_declaration" => declaration
                .named_children(&mut cursor)
                .filter(|d| d.kind() == "variable_declarator")
                .all(|d| d.child_by_field_name("name").is_some_and(offers_only)),
            _ => false,
        };
    }
    if let Some(value) = export.child_by_field_name("value") {
        return match unwrapped(value) {
            name if name.kind() == "identifier" => offers_only(name),
            value => value.kind() == "class" || is_itself(value),
        };
    }
    let mut cursor = export.walk();
    export.children(&mut cursor).all(|part| match part.kind() {
        "export_clause" => {
            let mut specifiers = part.walk();
            part.named_children(&mut specifiers)
                .filter(|s| s.kind() == "export_specifier")
                .all(|s| s.child_by_field_name("name").is_some_and(offers_only))
        }
        "export" | ";" | "default" | "comment" => true,
        // Such as the parts of `export = x`.
        _ => false,
    })
}
