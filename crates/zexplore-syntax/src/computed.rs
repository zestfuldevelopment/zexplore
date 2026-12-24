//! Where a member is read by a name that is not written there (ZEXP-113, EXP-COV-002).
//!
//! `run(obj[key])` can hand any method of `obj` to `run`, and nobody writes its name. A name that
//! is written as a string somewhere is found by the search for names, so only the place where a
//! name is computed is noted here. Copies such as `{ ...obj }` keep the names of the members, so
//! a use through one is a use by name or another such place.

use tree_sitter::Node;

use crate::facts::{ComputedMember, ComputedMembers, Language};
use crate::passed_on::{At, each_node, position};

pub(crate) fn members(root: Node, language: Language, source: &[u8]) -> ComputedMembers {
    let mut found = ComputedMembers::default();
    if language == Language::Rust {
        return found;
    }
    each_node(root, |here| {
        let place = match language {
            Language::Python => in_python(here, source),
            _ => {
                if let Some(name) = constant(here, source) {
                    found.constants.push(position(name));
                }
                in_typescript(here, source)
            }
        };
        found.places.extend(place);
        true
    });
    found
}

fn field<'t>(node: Node<'t>, name: &str) -> Option<Node<'t>> {
    node.child_by_field_name(name)
}

fn is_field(parent: Node, name: &str, node: Node) -> bool {
    field(parent, name).map(|n| n.id()) == Some(node.id())
}

fn place(node: Node, key: Option<Node>, is_kept: bool) -> Option<ComputedMember> {
    Some(ComputedMember {
        at: position(node),
        key: key.map(position),
        is_kept,
        is_number: false,
    })
}

/// The place of a TypeScript key, unless the search for names finds what it says.
fn keyed(at: Node, key: Node, is_kept: bool, source: &[u8]) -> Option<ComputedMember> {
    let kind = key_kind(key, source);
    let found = place(at, Some(last_name(key)), is_kept)?;
    (kind != Key::Written).then_some(ComputedMember {
        is_number: kind == Key::Number,
        ..found
    })
}

/// Python's own functions that give a member, or all of them, by a name that is a value.
const PYTHON_READERS: [&[u8]; 8] = [
    b"getattr",
    b"vars",
    b"attrgetter",
    b"methodcaller",
    b"getmembers",
    b"getmembers_static",
    b"getattr_static",
    // Written as `object.__getattribute__(self, name)`.
    b"__getattribute__",
];
const PYTHON_WRITERS: [&[u8]; 4] = [b"setattr", b"delattr", b"__setattr__", b"__delattr__"];

fn in_python(here: At, source: &[u8]) -> Option<ComputedMember> {
    let node = here.node;
    let parent = here.parent()?;
    // A name that is defined, imported or a keyword is no use of the function.
    let is_use = match parent.node.kind() {
        "function_definition" | "class_definition" => !is_field(parent.node, "name", node),
        "keyword_argument" => !is_field(parent.node, "name", node),
        "attribute" => is_field(parent.node, "attribute", node),
        "dotted_name" => false,
        "aliased_import" => is_field(parent.node, "alias", node),
        _ => true,
    };
    if node.kind() != "identifier" || !is_use {
        return None;
    }
    let name = &source[node.byte_range()];
    if parent.node.kind() == "aliased_import" {
        // `from operator import attrgetter as read` calls it by another name.
        let imported = field(parent.node, "name").map(|n| &source[n.byte_range()])?;
        return match PYTHON_READERS.contains(&imported) {
            true => place(node, None, true),
            false => None,
        };
    }
    let mut value = here;
    if parent.node.kind() == "attribute" {
        if name == b"__dict__" {
            return place(node, None, true);
        }
        // `config.vars` is a member of its own.
        let object = field(parent.node, "object").map(|o| &source[o.byte_range()]);
        let is_builtin = matches!(name, b"getattr" | b"vars" | b"setattr" | b"delattr");
        if is_builtin && object != Some(b"builtins") {
            return None;
        }
        value = parent;
    }
    // In the body of a class these give its members.
    if matches!(name, b"vars" | b"locals") && is_in_class_body(here) {
        return place(node, None, true);
    }
    let is_reader = PYTHON_READERS.contains(&name);
    if !is_reader && !PYTHON_WRITERS.contains(&name) {
        return None;
    }
    let call = value.parent().filter(|p| p.node.kind() == "call");
    let Some(call) = call.filter(|p| is_field(p.node, "function", value.node)) else {
        // Handed on as a value: `partial(getattr, obj)`.
        return place(node, None, true);
    };
    let mut cursor = call.node.walk();
    let arguments = field(call.node, "arguments")?;
    let arguments: Vec<Node> = arguments
        .named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect();
    let has_name = |n: usize| {
        let spread = arguments.iter().any(|a| a.kind() == "list_splat");
        !spread && arguments.get(n).is_some_and(|a| is_plain_string(*a))
    };
    let is_written = match name {
        // Without an argument it gives the names of the function.
        b"vars" => arguments.is_empty(),
        b"attrgetter" => !arguments.is_empty() && (0..arguments.len()).all(has_name),
        b"methodcaller" => has_name(0),
        b"getmembers" | b"getmembers_static" => false,
        // `super().__getattribute__(name)` has no object among its arguments.
        b"__getattribute__" | b"__setattr__" | b"__delattr__" => has_name(0) || has_name(1),
        _ => has_name(1),
    };
    let gives_all = matches!(
        name,
        b"vars" | b"attrgetter" | b"methodcaller" | b"getmembers" | b"getmembers_static"
    );
    match is_written {
        true => None,
        false => place(
            node,
            None,
            is_reader && (gives_all || is_kept(call, source)),
        ),
    }
}

/// Whether the node is a string whose text is what the source writes: an escape and a part that is
/// filled in hide it from the search for names.
fn is_plain_string(node: Node) -> bool {
    let is_text = |part: Node| match part.kind() {
        "string_start" | "string_end" | "string_fragment" => true,
        "string_content" => part.named_child_count() == 0,
        _ => false,
    };
    let mut cursor = node.walk();
    matches!(node.kind(), "string" | "template_string")
        && node.named_children(&mut cursor).all(is_text)
}

fn is_in_class_body(here: At) -> bool {
    let mut around = here;
    while let Some(parent) = around.parent() {
        match parent.node.kind() {
            "class_definition" => return is_field(parent.node, "body", around.node),
            "function_definition" | "lambda" => return false,
            _ => around = parent,
        }
    }
    false
}

/// What gives the values of an object's members in JavaScript.
const READERS: [&[u8]; 6] = [
    b"Object.values",
    b"Object.entries",
    b"Object.getOwnPropertyDescriptor",
    b"Object.getOwnPropertyDescriptors",
    b"Reflect.get",
    b"Reflect.getOwnPropertyDescriptor",
];

fn in_typescript(here: At, source: &[u8]) -> Option<ComputedMember> {
    let node = here.node;
    match node.kind() {
        "subscript_expression" => {
            let index = unwrapped(field(node, "index")?);
            keyed(index, index, is_kept(here, source), source)
        }
        // `const { [key]: read } = obj`
        "computed_property_name" => {
            let parent = here.parent()?;
            let key = unwrapped(node.named_child(0)?);
            let reads = parent.node.kind() == "pair_pattern";
            match reads {
                true => keyed(key, key, true, source),
                false => None,
            }
        }
        // `const { 0xa: read } = obj`, and `{ 0xa() {} }` itself: a use can write that name as `10`.
        "number" => {
            let parent = here.parent()?.node;
            let is_name = is_field(parent, "key", node) || is_field(parent, "name", node);
            is_name.then(|| keyed(node, node, true, source))?
        }
        "member_expression" => {
            let text = &source[node.byte_range()];
            let text = text.strip_prefix(b"globalThis.").unwrap_or(text);
            let is_reader = READERS.contains(&text);
            let arguments = here.parent().filter(|p| is_field(p.node, "function", node));
            let arguments = arguments.and_then(|call| field(call.node, "arguments"));
            let name = arguments.and_then(|a| a.named_child(1)).map(unwrapped);
            match (is_reader, name) {
                (true, Some(name)) => keyed(node, name, true, source),
                (true, None) => place(node, None, true),
                (false, _) => None,
            }
        }
        // `const { values } = Object`, `run(Object)` and `Object["values"]`
        "identifier" if matches!(&source[node.byte_range()], b"Object" | b"Reflect") => {
            let parent = here.parent()?.node;
            let is_named = match parent.kind() {
                // `x === Object` and `x instanceof Object` are in the second.
                "member_expression" | "binary_expression" => true,
                "call_expression" => is_field(parent, "function", node),
                "new_expression" => is_field(parent, "constructor", node),
                _ => false,
            };
            match is_named {
                true => None,
                false => place(node, None, true),
            }
        }
        _ => None,
    }
}

/// The expression without parentheses and types around it.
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

/// The name whose edge says what the key is: `Raw` in `Flag.Raw`.
fn last_name(key: Node) -> Node {
    match key.kind() {
        "member_expression" => field(key, "property").unwrap_or(key),
        _ => key,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    /// The source has its letters or digits, or it is a symbol of the language and names nothing.
    Written,
    /// It gives some number, as `0x7` and `8 - 1` do. That is only a name for a member like `7`.
    Number,
    Computed,
}

fn key_kind(key: Node, source: &[u8]) -> Key {
    let digits = &source[key.byte_range()];
    // A broken file can have an empty key.
    let is_plain = digits.len() < 16
        && digits.iter().all(u8::is_ascii_digit)
        && (digits.len() == 1 || !digits.starts_with(b"0"))
        && !digits.is_empty();
    match (is_symbol_or_text(key, source), is_number(key, source)) {
        (true, _) => Key::Written,
        (_, true) if is_plain => Key::Written,
        (_, true) => Key::Number,
        _ => Key::Computed,
    }
}

fn is_symbol_or_text(key: Node, source: &[u8]) -> bool {
    match key.kind() {
        "string" | "template_string" => is_plain_string(key),
        "member_expression" => {
            field(key, "object").is_some_and(|o| &source[o.byte_range()] == b"Symbol")
        }
        _ => false,
    }
}

fn is_number(key: Node, source: &[u8]) -> bool {
    match key.kind() {
        "number" | "update_expression" => true,
        "unary_expression" | "binary_expression" => {
            let operator = field(key, "operator").map(|o| &source[o.byte_range()]);
            // `+` can put a name together.
            matches!(
                operator,
                Some(
                    b"-" | b"~"
                        | b"*"
                        | b"/"
                        | b"%"
                        | b"**"
                        | b"&"
                        | b"|"
                        | b"^"
                        | b"<<"
                        | b">>"
                        | b">>>"
                )
            ) || key.kind() == "unary_expression" && operator == Some(b"+")
        }
        _ => false,
    }
}

/// Whether something may still have the value after the expression. What is called at once or only
/// compared is used up there.
fn is_kept(here: At, source: &[u8]) -> bool {
    let mut value = here;
    while let Some(parent) = value.parent()
        && matches!(
            parent.node.kind(),
            "parenthesized_expression"
                | "as_expression"
                | "satisfies_expression"
                | "non_null_expression"
                | "await_expression"
                | "await"
        )
    {
        value = parent;
    }
    let Some(parent) = value.parent() else {
        return true;
    };
    let (parent, value) = (parent.node, value.node);
    match parent.kind() {
        "call" | "call_expression" => !is_field(parent, "function", value),
        "new_expression" => !is_field(parent, "constructor", value),
        "expression_statement" => false,
        "assignment_expression" | "augmented_assignment_expression" => {
            !is_field(parent, "left", value)
        }
        "comparison_operator"
        | "not_operator"
        | "unary_expression"
        | "update_expression"
        | "unary_operator" => false,
        "binary_expression" => {
            let operator = field(parent, "operator").map(|o| &source[o.byte_range()]);
            matches!(operator, Some(b"||" | b"&&" | b"??"))
        }
        // `obj[key].bind(obj)` is the method again, and so is Python's `__func__`.
        "member_expression" | "attribute" => {
            let member = field(parent, "property").or_else(|| field(parent, "attribute"));
            let member = member.map(|m| &source[m.byte_range()]).unwrap_or_default();
            member == b"bind" || member.starts_with(b"__")
        }
        _ => true,
    }
}

/// The name of a constant or of an enum's member whose value is written out, so that a key of that
/// name is no computed one: `const SLOT = "slot"`. A symbol is never the name of a method that
/// has a name.
fn constant<'t>(here: At<'_, 't>, source: &[u8]) -> Option<Node<'t>> {
    let node = here.node;
    let (name, value) = match node.kind() {
        "variable_declarator" => {
            let declaration = here.parent()?.node;
            let is_const = declaration.child(0).is_some_and(|c| c.kind() == "const");
            let name = field(node, "name").filter(|n| is_const && n.kind() == "identifier")?;
            (name, unwrapped(field(node, "value")?))
        }
        "enum_assignment" => (field(node, "name")?, field(node, "value")?),
        // Without a value it is a number.
        "property_identifier" if here.parent()?.node.kind() == "enum_body" => return Some(node),
        _ => return None,
    };
    let is_symbol = value.kind() == "call_expression"
        && field(value, "function")
            .is_some_and(|f| matches!(&source[f.byte_range()], b"Symbol" | b"Symbol.for"));
    (is_symbol || key_kind(value, source) != Key::Computed).then_some(name)
}
