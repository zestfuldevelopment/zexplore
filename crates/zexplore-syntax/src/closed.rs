//! What the receiver of a call by a computed name can hold, where one file shows it (ZEXP-116).
//!
//! Everything here has to be shown. A form that is not known leaves the call open.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::facts::{Closed, ClosedCall};
use crate::passed_on::{At, each_node, position};

pub(crate) fn closed(root: Node, source: &[u8]) -> Closed {
    let text = |node: Node| &source[node.byte_range()];
    let (mut calls, mut names, mut exports) = (vec![], BTreeMap::new(), vec![]);
    let mut assigned = BTreeSet::new();
    // Each name that the module binds, and whether all of its bindings are good ones.
    let mut bound: BTreeMap<&[u8], bool> = BTreeMap::new();
    let (mut runs_text, mut is_common, mut is_module) = (false, false, false);
    let mut is_decorated = false;
    let mut ancestors: Vec<Context> = Vec::new();
    each_node(root, |here| {
        ancestors.truncate(here.around().len());
        let outer = ancestors.last().copied().unwrap_or_default();
        let context = outer.child(here);
        ancestors.push(context);
        let node = here.node;
        match node.kind() {
            "identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern" => {
                if context.in_type {
                    return true;
                }
                runs_text |= matches!(text(node), b"eval" | b"Function");
                is_common |= matches!(text(node), b"module" | b"exports");
                if context.written {
                    assigned.insert(text(node));
                }
                // Keep a namespace only for one declaration and otherwise
                // nothing but reads. A second declaration also rules it out.
                match context.usage {
                    Use::Read => {}
                    Use::Namespace => {
                        names
                            .entry(text(node))
                            .and_modify(|n| *n = None)
                            .or_insert(Some(node));
                    }
                    Use::Other => {
                        names.insert(text(node), None);
                    }
                }
            }
            "import_statement" => {
                is_module = true;
                // One inside `declare module` binds nothing outside it, and `import type` no value.
                if !context.top || is_type_only(node) {
                    return true;
                }
                each_node(node, |part| match part.node.kind() {
                    // `a as b` binds `b` only.
                    "import_specifier" => {
                        if !is_type_only(part.node) {
                            let alias = part.node.child_by_field_name("alias");
                            let name = alias.or_else(|| part.node.child_by_field_name("name"));
                            if let Some(name) = name {
                                bound.entry(text(name)).or_insert(true);
                            }
                        }
                        false
                    }
                    "identifier" => {
                        bound.entry(text(part.node)).or_insert(true);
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
            "variable_declarator" => {
                let Some(statement) = here.parent() else {
                    return true;
                };
                let keyword = statement.node.child(0).map_or("", |c| c.kind());
                // A `var` in a block is the module's too, so each one counts.
                if keyword != "var" && !outer.top {
                    return true;
                }
                // What a pattern takes apart is also in `assigned`, so no such name is good.
                let name = node.child_by_field_name("name");
                if let Some(name) = name.filter(|n| n.kind() == "identifier") {
                    let value = node.child_by_field_name("value");
                    let is_good = keyword == "const" && value.is_some_and(is_itself);
                    *bound.entry(text(name)).or_insert(true) &= is_good;
                }
            }
            // A signature binds nothing by itself, and a type is no value.
            "function_signature" | "interface_declaration" | "type_alias_declaration" => {}
            // A decorator can put another value in the place of a class.
            "decorator" => is_decorated = true,
            "call_expression" => calls.extend(node.child_by_field_name("function")),
            // Whatever else has a name at the top, such as an abstract class, is not known.
            kind if context.top => {
                let name = match kind {
                    "import_alias" => node.named_child(0),
                    _ => node.child_by_field_name("name"),
                };
                if let Some(name) = name {
                    let is_good = match kind {
                        "function_declaration" | "generator_function_declaration" => {
                            !uses_this(node)
                        }
                        "class_declaration" | "enum_declaration" | "internal_module" => true,
                        _ => false,
                    };
                    *bound.entry(text(name)).or_insert(true) &= is_good;
                }
            }
            _ => {}
        }
        true
    });
    // Text that runs can write to any name, and a script shares its names with other files.
    if runs_text || is_decorated || !is_module {
        return Closed::default();
    }
    let offers_only =
        |name: Node| bound.get(text(name)) == Some(&true) && !assigned.contains(text(name));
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
        #[cfg(test)]
        step();
        let Some(&Some(declaration)) = names.get(text(object)) else {
            continue;
        };
        let mut first = callee;
        while let Some(child) = first.child(0) {
            first = child;
        }
        found.calls.push(ClosedCall {
            at: position(first),
            namespace: position(declaration),
        });
    }
    found
}

/// Whether `type` is written on an import or on one name of it.
fn is_type_only(node: Node) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|part| part.kind() == "type")
}

#[derive(Clone, Copy, Default)]
enum Use {
    /// `x.name` or `x[key]`, where nothing is written there.
    Read,
    /// `import * as x`
    Namespace,
    #[default]
    Other,
}

/// Carry these facts down the tree. Walking back through every enclosing
/// type or wrapper for each name can take quadratic time on nested TSX.
#[derive(Clone, Copy, Default)]
struct Context {
    top: bool,
    in_type: bool,
    written: bool,
    usage: Use,
}

impl Context {
    fn child(self, here: At) -> Self {
        let Some(parent) = here.parent() else {
            return Self::default();
        };
        let parent = parent.node;
        let kind = parent.kind();
        let is = |field: &str| parent.child_by_field_name(field) == Some(here.node);
        // `namespace N {}` is parsed as an expression.
        let top = kind == "program"
            || self.top && matches!(kind, "export_statement" | "expression_statement");
        let in_type = self.in_type || matches!(kind, "type_query" | "type_annotation");
        let (written, usage) = match kind {
            // A wrapper carries both a write and a read, as in `(x as any)[key]`.
            "parenthesized_expression" | "as_expression" | "non_null_expression" => {
                (self.written, self.usage)
            }
            "member_expression" | "subscript_expression" if !self.written && is("object") => {
                (false, Use::Read)
            }
            "namespace_import" => (false, Use::Namespace),
            "assignment_expression"
            | "augmented_assignment_expression"
            | "for_in_statement"
            | "object_assignment_pattern"
            | "assignment_pattern" => (is("left"), Use::Other),
            "update_expression" | "array_pattern" | "rest_pattern" | "object_pattern" => {
                (true, Use::Other)
            }
            "unary_expression" => (
                parent.child(0).is_some_and(|c| c.kind() == "delete"),
                Use::Other,
            ),
            "pair_pattern" => (is("value"), Use::Other),
            _ => (false, Use::Other),
        };
        Self {
            top,
            in_type,
            written,
            usage,
        }
    }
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

/// Whether `this` or `super` stands anywhere in the node. Only top-level
/// declarations and default exports ask this, never each nested function.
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
            "function_declaration"
            | "generator_function_declaration"
            | "class_declaration"
            | "enum_declaration"
            | "internal_module" => declaration
                .child_by_field_name("name")
                .is_some_and(offers_only),
            // Without a body nothing is there when the code runs, and an `export *` can bring it.
            "function_signature" => declaration
                .child_by_field_name("name")
                .is_some_and(offers_only),
            "interface_declaration" | "type_alias_declaration" => true,
            "lexical_declaration" => declaration
                .named_children(&mut cursor)
                .filter(|d| d.kind() == "variable_declarator")
                .all(|d| d.child_by_field_name("name").is_some_and(offers_only)),
            _ => false,
        };
    }
    if let Some(value) = export.child_by_field_name("value") {
        return match unwrapped(value) {
            // The parser records a default alias only for a bare identifier.
            name if name.kind() == "identifier" => name == value && offers_only(name),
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

#[cfg(test)]
thread_local! {
    pub(crate) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn step() {
    STEPS.set(STEPS.get() + 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-COV-002, EXP-COV-003, ZEXP-116. Count node visits, parent steps
    /// and receiver lookups. A second walk per ancestor or use would quadruple
    /// the work. No timing threshold depends on the host.
    #[test]
    fn exp_cov_002_closed_walk_scales_with_depth_and_width() {
        let measure = |source: String, calls: usize| {
            let mut parser = tree_sitter::Parser::new();
            parser
                .set_language(&tree_sitter_typescript::LANGUAGE_TSX.into())
                .unwrap();
            let tree = parser.parse(&source, None).unwrap();
            assert!(!tree.root_node().has_error());
            STEPS.set(0);
            let result = closed(tree.root_node(), source.as_bytes());
            assert_eq!(result.calls.len(), calls);
            STEPS.get()
        };
        let samples = [128, 256].map(|n| {
            let tags = format!(
                "export const view = {}0{};",
                "<Row>".repeat(n),
                "</Row>".repeat(n)
            );
            let calls = format!(
                "import * as all from './lib';\n{}",
                "all[key]();\n".repeat(n)
            );
            let functions = format!(
                "export function load() {{{}0{} }}",
                "var next = () => { ".repeat(n),
                " };".repeat(n)
            );
            [measure(tags, 0), measure(calls, n), measure(functions, 0)]
        });
        for (small, large) in samples[0].into_iter().zip(samples[1]) {
            assert!(small > 0 && large * 2 <= small * 5, "{samples:?}");
        }
    }

    /// EXP-COV-003: load is the caller. loadLine is a distinct value. Names
    /// inside nested annotations and queries do not write to or pass on all.
    #[test]
    fn exp_cov_003_type_context_ends_before_the_next_value() {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
            .unwrap();
        let source = "import * as all from './lib';\nexport function load(k: keyof typeof all) { all[k](); }\nexport function loadLine() {}";
        for (tail, expected) in [
            ("", 1),
            ("\nregister(all);", 0),
            ("\n(all as any).load = loadLine;", 0),
        ] {
            let body = format!("{source}{tail}");
            let tree = parser.parse(&body, None).unwrap();
            assert!(!tree.root_node().has_error());
            let result = closed(tree.root_node(), body.as_bytes());
            assert_eq!(result.calls.len(), expected, "{body}");
        }
    }

    /// EXP-COV-003, ZEXP-116: what binds a name and what does not. The resolver keeps some of
    /// these calls open for reasons of its own, so they are asked here.
    #[test]
    fn exp_cov_003_a_type_binds_no_value_and_a_pattern_is_not_known() {
        let is_closed = |body: &str| {
            let mut parser = tree_sitter::Parser::new();
            let language = tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into();
            parser.set_language(&language).unwrap();
            let tree = parser.parse(body, None).unwrap();
            closed(tree.root_node(), body.as_bytes()).is_closed_module
        };
        for body in [
            "import type { target } from './t';\nexport { target };",
            "import { type target } from './t';\nexport { target };",
            "import type target from './t';\nexport { target };",
            "const { target } = { target: ext() };\nexport { target };",
            "const [target] = [ext()];\nexport { target };",
        ] {
            assert!(!is_closed(body), "{body}");
        }
        for body in [
            "import { target } from './t';\nexport { target };",
            "const target = {};\nexport { target };",
        ] {
            assert!(is_closed(body), "{body}");
        }
    }
}
