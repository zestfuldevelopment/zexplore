//! Where a name is written for all that it stands for (ZEXP-107, EXP-COV-002).
//!
//! `Object.values(ns)` can call each function that the module `ns` offers and writes none of
//! their names. `ns.load()` does write one. The edges of the two look alike, and the source does
//! not.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::facts::{Language, Position};
use crate::lang::Grammar;

/// The places of the names in `source` that are not written as `name.member`, in an import, in a
/// re-export from another module or in a type. A module that is written at one of them is passed
/// on with all that it offers. What is not sure counts as one. TypeScript's `require` counts at
/// the string that writes the path, unless members are only read from it: `import x = require(..)`
/// always does, because the resolver does not follow `x`.
pub fn passed_on(grammar: Grammar, source: &[u8]) -> BTreeSet<Position> {
    let tree = grammar.parser().parse(source, None);
    let tree = tree.expect("a parser with a language and no time limit returns a tree");
    let language = grammar.language();
    let mut found = BTreeSet::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        // An import says what a name stands for and passes nothing on.
        let is_import = matches!(
            node.kind(),
            "import_statement" | "import_from_statement" | "import_alias"
        ) || node.kind() == "export_statement"
            && node.child_by_field_name("source").is_some()
            // A type passes no value on.
            || matches!(node.kind(), "type_query" | "nested_type_identifier");
        let is_name = matches!(
            node.kind(),
            "identifier" | "property_identifier" | "shorthand_property_identifier"
        );
        if is_name && !is_only_read_from(node, language, source) {
            found.insert(position(node));
        }
        found.extend(required(node, language, source));
        if !is_import && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

fn position(node: Node) -> Position {
    let at = node.start_position();
    Position {
        line: at.row as u32 + 1,
        column: at.column as u32 + 1,
    }
}

/// The path string of the `require` at `node` whose module is passed on.
fn required(node: Node, language: Language, source: &[u8]) -> Option<Position> {
    match node.kind() {
        "import_statement" => {
            let mut cursor = node.walk();
            let clause = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "import_require_clause")?;
            clause.child_by_field_name("source").map(position)
        }
        "call_expression" => {
            let function = node.child_by_field_name("function")?;
            let path = node.child_by_field_name("arguments")?.named_child(0)?;
            let is_require = &source[function.byte_range()] == b"require";
            // A statement of its own keeps no value.
            let is_kept = (node.parent()).is_none_or(|p| p.kind() != "expression_statement");
            let is_whole = is_kept && !is_only_read_from(node, language, source);
            (is_require && is_whole).then(|| position(path))
        }
        _ => None,
    }
}

/// Whether the name, or the chain that it ends, is written only to read a member from it.
fn is_only_read_from(name: Node, language: Language, source: &[u8]) -> bool {
    let (access, member) = match language {
        Language::Python => ("attribute", "attribute"),
        _ => ("member_expression", "property"),
    };
    let is = |parent: Node, field: &str, node: Node| {
        parent.child_by_field_name(field).map(|n| n.id()) == Some(node.id())
    };
    let mut whole = name;
    // `a.b` in `a.b.c` stands for the module `b` as `b` alone does.
    if let Some(parent) = whole.parent()
        && parent.kind() == access
        && is(parent, member, whole)
    {
        whole = parent;
    }
    let Some(parent) = whole.parent() else {
        return false;
    };
    match parent.kind() {
        kind if kind == access && is(parent, "object", whole) => {
            // `module.__dict__` gives each attribute of it.
            let read = parent.child_by_field_name(member);
            let read = read.map(|n| &source[n.byte_range()]);
            !matches!(
                read,
                Some(b"__dict__" | b"__getattr__" | b"__getattribute__")
            )
        }
        // `const { load } = ns` reads members. With a rest it takes the others whole.
        "variable_declarator" if is(parent, "value", whole) => {
            let pattern = parent.child_by_field_name("name");
            pattern.is_some_and(|p| {
                let mut cursor = p.walk();
                p.kind() == "object_pattern"
                    && !p
                        .named_children(&mut cursor)
                        .any(|c| c.kind() == "rest_pattern")
            })
        }
        _ => false,
    }
}
