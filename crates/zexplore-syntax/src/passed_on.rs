//! Where a name is written for all that it stands for (ZEXP-107, EXP-COV-002).
//!
//! `Object.values(ns)` can call each function that the module `ns` offers and writes none of
//! their names. `ns.load()` does write one. The edges of the two look alike, and the source does
//! not.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::facts::{Language, Position, Token};
use crate::lang::Grammar;

/// The places of the names in `source` that are not written as `name.member`, in an import, in a
/// re-export from another module or in a type. A module that is written at one of them is passed
/// on with all that it offers. What is not sure counts as one. A module that a string loads, as
/// in `require("./m")`, counts at that string unless only named members are read from it.
pub fn passed_on(grammar: Grammar, source: &[u8]) -> BTreeSet<Position> {
    let tree = grammar.parser().parse(source, None);
    let tree = tree.expect("a parser with a language and no time limit returns a tree");
    let language = grammar.language();
    let has_builtins = language == Language::Python && has_builtins(tree.root_node(), source);
    let mut found = BTreeSet::new();
    each_node(tree.root_node(), |node| {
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
            "identifier"
                | "property_identifier"
                | "shorthand_property_identifier"
                // `{ name }` in a pattern keeps all of the member.
                | "shorthand_property_identifier_pattern"
        );
        if is_name
            && !is_only_read_from(node, language, source)
            && !(has_builtins && is_reflected(node, language, source))
        {
            found.insert(position(node));
        }
        if let Some((_, path)) = loaded(node, language, source)
            && is_kept_whole(node, language, source)
        {
            found.insert(position(path));
        }
        !is_import
    });
    found
}

/// Whether `getattr` and `hasattr` are Python's own: the file only ever calls them.
fn has_builtins(root: Node, source: &[u8]) -> bool {
    let mut is_own = true;
    each_node(root, |node| {
        let is_one = matches!(&source[node.byte_range()], b"getattr" | b"hasattr");
        if node.kind() == "identifier" && is_one {
            let parent = node.parent();
            is_own &= parent.is_some_and(|p| {
                p.kind() == "call" && p.child_by_field_name("function") == Some(node)
            });
        }
        true
    });
    is_own
}

/// Whether the name, or the chain that it ends, stands in `hasattr(name, ..)`, which gives a
/// boolean, or in `getattr(name, "member")` that reads one member as `name.member` does. The
/// member may be a module itself, so only a double-underscore name or a result that is read
/// from or called counts.
fn is_reflected(name: Node, language: Language, source: &[u8]) -> bool {
    let mut whole = name;
    if let Some(parent) = whole.parent()
        && parent.kind() == "attribute"
        && parent.child_by_field_name("attribute") == Some(whole)
    {
        whole = parent;
    }
    let Some(arguments) = whole.parent().filter(|p| p.kind() == "argument_list") else {
        return false;
    };
    let Some(call) = arguments.parent().filter(|p| p.kind() == "call") else {
        return false;
    };
    if arguments.named_child(0) != Some(whole) {
        return false;
    }
    let function = call.child_by_field_name("function");
    match function.map(|f| &source[f.byte_range()]) {
        Some(b"hasattr") => true,
        Some(b"getattr") => {
            let member = arguments.named_child(1).and_then(|m| written(m, source));
            member.is_some_and(|member| {
                let is_of_the_whole = matches!(
                    member.as_str(),
                    "__dict__" | "__getattr__" | "__getattribute__"
                );
                let is_dunder = member.starts_with("__") && member.ends_with("__");
                let is_called = call.parent().is_some_and(|p| {
                    p.kind() == "call" && p.child_by_field_name("function") == Some(call)
                });
                !is_of_the_whole
                    && (is_dunder || is_called || is_only_read_from(call, language, source))
            })
        }
        _ => false,
    }
}

/// The value of a string that is written out in full, and not empty.
fn written(string: Node, source: &[u8]) -> Option<String> {
    let mut cursor = string.walk();
    let is_computed = (string.named_children(&mut cursor))
        .any(|p| matches!(p.kind(), "interpolation" | "template_substitution"));
    if is_computed || !matches!(string.kind(), "string" | "template_string") {
        return None;
    }
    let text = std::str::from_utf8(&source[string.byte_range()]).unwrap_or_default();
    let value = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let value = value.trim_matches(['"', '\'', '`']);
    (!value.is_empty()).then(|| value.to_owned())
}

/// The modules below `root` that a string loads, each with the path as it is looked up and at the
/// string that writes it. The resolver binds no name to them.
pub(crate) fn required(root: Node, language: Language, source: &[u8]) -> Vec<Token> {
    let mut found = Vec::new();
    each_node(root, |node| {
        if let Some((text, path)) = loaded(node, language, source) {
            let at = position(path);
            found.push(Token { text, at });
        }
        true
    });
    found
}

/// Calls `visit` for `root` and each node below it, in the order of the source. What is below a
/// node for which it says `false` is left out.
fn each_node<'t>(root: Node<'t>, mut visit: impl FnMut(Node<'t>) -> bool) {
    let mut cursor = root.walk();
    loop {
        if visit(cursor.node()) && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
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

/// The module path that `node` loads by, and the string that writes it: `require(..)`,
/// `import(..)`, `import x = require(..)`, `importlib.import_module(..)`, `__import__(..)` or
/// `sys.modules[..]`, also with `__name__` for the module itself. A path that no string writes
/// out is an open site of its own.
fn loaded<'t>(node: Node<'t>, language: Language, source: &[u8]) -> Option<(String, Node<'t>)> {
    let text = |n: Node| std::str::from_utf8(&source[n.byte_range()]).unwrap_or_default();
    let string = |n: Node<'t>| written(n, source).map(|value| (value, n));
    let argument = |at: u32| node.child_by_field_name("arguments")?.named_child(at);
    match (language, node.kind()) {
        (Language::TypeScript, "import_statement") => {
            let mut cursor = node.walk();
            let clause = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "import_require_clause")?;
            string(clause.child_by_field_name("source")?)
        }
        (Language::TypeScript, "call_expression") => {
            let function = node.child_by_field_name("function")?;
            let loads = function.kind() == "import" || text(function) == "require";
            string(argument(0)?).filter(|_| loads)
        }
        (Language::Python, "call") => {
            let function = text(node.child_by_field_name("function")?);
            let loads = matches!(
                function,
                "importlib.import_module" | "import_module" | "__import__"
            );
            let (mut path, at) = string(argument(0)?).filter(|_| loads)?;
            // `import_module(".plugins", "pkg")` is `pkg.plugins`.
            let package = argument(1).and_then(string);
            if let Some((package, _)) = package
                && path.starts_with('.')
                && !path.starts_with("..")
            {
                path = format!("{package}{path}");
            }
            Some((path, at))
        }
        (Language::Python, "subscript") => {
            let value = text(node.child_by_field_name("value")?);
            let key = node.child_by_field_name("subscript")?;
            if !matches!(value, "sys.modules" | "modules") {
                return None;
            }
            // The module itself. No name stands at the bracket.
            if text(key) == "__name__" {
                return Some(("__name__".to_owned(), node.child(1)?));
            }
            string(key)
        }
        _ => None,
    }
}

/// Whether the module that `node` loads is kept as one value.
fn is_kept_whole(node: Node, language: Language, source: &[u8]) -> bool {
    if node.kind() == "import_statement" {
        return true;
    }
    let mut value = node;
    let mut is_awaited = false;
    while let Some(parent) = value.parent()
        && matches!(
            parent.kind(),
            "await_expression" | "await" | "parenthesized_expression"
        )
    {
        is_awaited |= parent.kind().starts_with("await");
        value = parent;
    }
    // A statement of its own keeps no value.
    let parent = value.parent();
    if parent.is_some_and(|p| p.kind() == "expression_statement") {
        return false;
    }
    // Without `await`, `import(..)` gives a promise: `.then(f)` hands the module to `f`.
    let is_promise = !is_awaited
        && node
            .child_by_field_name("function")
            .is_some_and(|f| f.kind() == "import");
    is_promise || !is_only_read_from(value, language, source)
}

/// Whether the object pattern takes only members that it names, each into a name or into such a
/// pattern again. A rest or a computed key takes members that no one can tell.
fn names_its_members(pattern: Node) -> bool {
    let mut cursor = pattern.walk();
    pattern.kind() == "object_pattern"
        && (pattern.named_children(&mut cursor)).all(|part| match part.kind() {
            "shorthand_property_identifier_pattern" | "object_assignment_pattern" | "comment" => {
                true
            }
            "pair_pattern" => {
                let key = part.child_by_field_name("key");
                let is_named = key.is_some_and(|k| k.kind() != "computed_property_name");
                let mut into = part.child_by_field_name("value");
                if into.is_some_and(|v| v.kind() == "assignment_pattern") {
                    into = into.and_then(|v| v.child_by_field_name("left"));
                }
                let is_followed =
                    into.is_some_and(|v| v.kind() == "identifier" || names_its_members(v));
                is_named && is_followed
            }
            _ => false,
        })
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
        // `const { load } = ns` reads members.
        "variable_declarator" if is(parent, "value", whole) => {
            let pattern = parent.child_by_field_name("name");
            pattern.is_some_and(names_its_members)
        }
        _ => false,
    }
}
