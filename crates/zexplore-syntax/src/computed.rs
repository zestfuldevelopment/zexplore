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
const PYTHON_READERS: [&[u8]; 9] = [
    b"getattr",
    b"vars",
    b"attrgetter",
    b"methodcaller",
    b"getmembers",
    b"getmembers_static",
    b"getattr_static",
    b"classify_class_attrs",
    // Written as `object.__getattribute__(self, name)`.
    b"__getattribute__",
];
const PYTHON_WRITERS: [&[u8]; 4] = [b"setattr", b"delattr", b"__setattr__", b"__delattr__"];
/// The module that has Python's own functions, and the name for it that each module has.
const BUILTINS: [&[u8]; 2] = [b"builtins", b"__builtins__"];

fn in_python(here: At, source: &[u8]) -> Option<ComputedMember> {
    let node = here.node;
    let parent = here.parent()?;
    // `import_module("builtins")` and `globals()["__builtins__"]` give all of the functions.
    if node.kind() == "string" && parent.node.kind() != "comparison_operator" {
        let text = source[node.byte_range()].trim_ascii_start();
        let quotes = |c: &u8| matches!(c, b'"' | b'\'');
        let from = text.iter().position(quotes)?;
        let text = &text[from..];
        let text = text.trim_ascii();
        let start = text.iter().take_while(|c| quotes(c)).count();
        let text = text.get(start..text.len().checked_sub(start)?)?;
        return BUILTINS.contains(&text).then(|| place(node, None, true))?;
    }
    // A name that is defined, imported or a keyword is no use of the function.
    let is_use = match parent.node.kind() {
        "function_definition" | "class_definition" => !is_field(parent.node, "name", node),
        "keyword_argument" => !is_field(parent.node, "name", node),
        "attribute" => true,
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
        let is_one = [&PYTHON_READERS[..], &PYTHON_WRITERS, &BUILTINS];
        return match is_one.iter().any(|names| names.contains(&imported)) {
            true => place(node, None, true),
            false => None,
        };
    }
    let is_function = PYTHON_READERS.contains(&name) || PYTHON_WRITERS.contains(&name);
    if is_field(parent.node, "object", node) {
        let member = field(parent.node, "attribute").map(|m| &source[m.byte_range()])?;
        let gives_it = match BUILTINS.contains(&name) {
            // `__builtins__` can be a mapping. One function that is taken by name is looked at
            // itself.
            true => matches!(
                member,
                b"get" | b"pop" | b"setdefault" | b"items" | b"values" | b"copy" | b"__getitem__"
            ),
            // `getattr.__call__(obj, key)`
            false => is_function && matches!(member, b"__call__" | b"__get__" | b"__self__"),
        };
        return gives_it.then(|| place(node, None, true))?;
    }
    // Who has the module has its functions, also by `mid.builtins`.
    if BUILTINS.contains(&name) {
        let is_harmless = names_another_member(here, source);
        return (!is_harmless).then(|| place(node, None, true))?;
    }
    if parent.node.kind() == "attribute"
        && let Some(found) = patched(node, parent, source)
    {
        return found;
    }
    let mut value = here;
    if parent.node.kind() == "attribute" {
        if name == b"__dict__" {
            return place(node, None, true);
        }
        // `config.vars` is a member of its own.
        let object = field(parent.node, "object").map(|o| &source[o.byte_range()]);
        let is_builtin = matches!(name, b"getattr" | b"vars" | b"setattr" | b"delattr");
        // pytest's `monkeypatch.setattr`, under any name, sets like the function itself.
        let sets = matches!(name, b"setattr" | b"delattr");
        if is_builtin && !sets && !object.is_some_and(|o| BUILTINS.contains(&o)) {
            return None;
        }
        value = parent;
    }
    // In the body of a class these give its members.
    if matches!(name, b"vars" | b"locals") && is_in_class_body(here) {
        return place(node, None, true);
    }
    let is_reader = PYTHON_READERS.contains(&name);
    if !is_function {
        return None;
    }
    let call = value.parent().filter(|p| p.node.kind() == "call");
    let Some(call) = call.filter(|p| is_field(p.node, "function", value.node)) else {
        // Handed on as a value: `partial(getattr, obj)`.
        return place(node, None, true);
    };
    let arguments = arguments_of(call.node);
    let has_name = |n: usize| {
        let spread = arguments.iter().any(|a| a.kind() == "list_splat");
        !spread && arguments.get(n).is_some_and(|a| is_plain_string(*a))
    };
    let is_written = match name {
        // Without an argument it gives the names of the function.
        b"vars" => arguments.is_empty(),
        b"attrgetter" => !arguments.is_empty() && (0..arguments.len()).all(has_name),
        b"methodcaller" => has_name(0),
        b"getmembers" | b"getmembers_static" | b"classify_class_attrs" => false,
        // `monkeypatch.setattr("pkg.module.name", value)`
        b"setattr" | b"delattr" if value.node.id() != node.id() && has_name(0) => true,
        // The name is the last argument, or the one before the value. The object comes before it in
        // `C.__setattr__(obj, key, value)`, and not in `obj.__setattr__(key, value)`.
        b"__getattribute__" | b"__delattr__" => match arguments.len() {
            1 | 2 => has_name(arguments.len() - 1),
            _ => false,
        },
        b"__setattr__" => match arguments.len() {
            2 | 3 => has_name(arguments.len() - 2),
            _ => false,
        },
        _ => has_name(1),
    };
    let gives_all = matches!(
        name,
        b"vars"
            | b"attrgetter"
            | b"methodcaller"
            | b"getmembers"
            | b"getmembers_static"
            | b"classify_class_attrs"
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

/// The arguments of a call without the comments between them.
fn arguments_of(call: Node) -> Vec<Node> {
    let Some(list) = field(call, "arguments") else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    let all = list.named_children(&mut cursor);
    all.filter(|n| n.kind() != "comment").collect()
}

/// Whether `builtins` is only asked for a member by a written name that is none of the functions
/// above, as in `hasattr(builtins, name)` and `patch.object(builtins, "open")`.
fn names_another_member(builtins: At, source: &[u8]) -> bool {
    let list = builtins
        .parent()
        .filter(|p| p.node.kind() == "argument_list");
    let Some(call) = list
        .and_then(At::parent)
        .filter(|p| p.node.kind() == "call")
    else {
        return false;
    };
    let function = field(call.node, "function").map(|f| &source[f.byte_range()]);
    let function = function.unwrap_or_default();
    let arguments = arguments_of(call.node);
    if arguments.first().map(Node::id) != Some(builtins.node.id()) {
        return false;
    }
    let takes_a_name = matches!(function, b"getattr" | b"setattr" | b"delattr")
        || function.ends_with(b"patch.object")
        || function == b"monkeypatch.setattr"
        || function == b"monkeypatch.delattr";
    let is_other = |name: &Node| {
        let text = &source[name.byte_range()];
        let mut all = PYTHON_READERS.iter().chain(&PYTHON_WRITERS);
        is_plain_string(*name) && !all.any(|one| text.windows(one.len()).any(|w| w == *one))
    };
    function == b"hasattr" || takes_a_name && arguments.get(1).is_some_and(is_other)
}

/// The place of a write with `mock.patch.object(obj, key)` or `mock.patch.multiple(obj, **all)`, if
/// the node names one of these. `parent` is the member that it is the name of.
fn patched(node: Node, parent: At, source: &[u8]) -> Option<Option<ComputedMember>> {
    let object = &source[field(parent.node, "object")?.byte_range()];
    let is_patch = object == b"patch" || object.ends_with(b".patch");
    let name = &source[node.byte_range()];
    if !is_patch || !matches!(name, b"object" | b"multiple") {
        return None;
    }
    let call = parent
        .parent()
        .filter(|p| is_field(p.node, "function", parent.node));
    let Some(call) = call else {
        return Some(place(node, None, true));
    };
    let arguments = arguments_of(call.node);
    let is_spread = |n: &Node| matches!(n.kind(), "list_splat" | "dictionary_splat");
    let is_written = !arguments.iter().any(is_spread)
        && (name == b"multiple" || arguments.get(1).is_some_and(|n| is_plain_string(*n)));
    Some(match is_written {
        true => None,
        false => place(node, None, false),
    })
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
        "identifier"
        | "property_identifier"
        | "shorthand_property_identifier"
        | "shorthand_property_identifier_pattern"
        | "string" => through_the_objects(here, source),
        _ => None,
    }
}

/// What `Object` and `Reflect` offer that gives no value of a member and sets none by a name. All
/// else counts, however it is written.
const HARMLESS: [(&[u8], &[&[u8]]); 2] = [
    (
        b"Object",
        &[
            b"freeze",
            b"getOwnPropertyNames",
            b"getOwnPropertySymbols",
            b"getPrototypeOf",
            b"hasOwn",
            b"is",
            b"isExtensible",
            b"isFrozen",
            b"isSealed",
            b"keys",
            b"preventExtensions",
            b"seal",
            b"setPrototypeOf",
        ],
    ),
    (
        b"Reflect",
        &[
            b"apply",
            b"construct",
            b"getPrototypeOf",
            b"has",
            b"isExtensible",
            b"ownKeys",
            b"preventExtensions",
            b"setPrototypeOf",
        ],
    ),
];
/// What `Object` has that gives or sets a member, for a value that may be another class.
const OF_OBJECTS: [&[u8]; 9] = [
    b"assign",
    b"create",
    b"defineProperties",
    b"defineProperty",
    b"entries",
    b"fromEntries",
    b"getOwnPropertyDescriptor",
    b"getOwnPropertyDescriptors",
    b"values",
];
/// The same of `Object.prototype`.
const HARMLESS_OF_ALL: [&[u8]; 6] = [
    b"hasOwnProperty",
    b"isPrototypeOf",
    b"propertyIsEnumerable",
    b"toLocaleString",
    b"toString",
    b"valueOf",
];

/// A use of `Object` or `Reflect`, by whatever way the file reaches it: `window.Object`,
/// `const { Object: all } = globalThis`, `self["Reflect"]`. Any use reads or writes a member by a
/// name that is not written, unless it is known not to.
fn through_the_objects(here: At, source: &[u8]) -> Option<ComputedMember> {
    let node = here.node;
    let parent = here.parent()?;
    let text = &source[node.byte_range()];
    let is_index = is_field(parent.node, "index", node);
    let text = match node.kind() {
        // An index with an escape is a computed one.
        "string" if is_index => text.get(1..text.len().checked_sub(1)?)?,
        "string" => return None,
        // `Obj\u0065ct`
        _ if text.contains(&b'\\') => return place(node, None, true),
        _ => text,
    };
    let is_member = is_index || is_field(parent.node, "property", node);
    if is_member
        && matches!(
            text,
            b"__lookupGetter__" | b"__lookupSetter__" | b"__defineGetter__" | b"__defineSetter__"
        )
    {
        return place(node, None, true);
    }
    // `obj.constructor` is `Object` if nothing else made it.
    let is_constructor = text == b"constructor";
    let name = if is_constructor { b"Object" } else { text };
    let (_, harmless) = HARMLESS.iter().find(|(own, _)| *own == name)?;
    let is_a_name = match parent.node.kind() {
        // `{ Object: 1 }`, unlike `const { Object: all } = window`.
        "pair" => is_field(parent.node, "key", node),
        "method_definition"
        | "public_field_definition"
        | "method_signature"
        | "abstract_method_signature"
        | "property_signature"
        | "enum_assignment" => is_field(parent.node, "name", node),
        "import_specifier" | "enum_body" | "jsx_attribute" | "nested_identifier" => true,
        // A variable of this name is none of an object.
        _ => {
            is_constructor && matches!(node.kind(), "identifier" | "shorthand_property_identifier")
        }
    };
    if is_a_name {
        return None;
    }
    let value = around(if is_member { parent } else { here });
    let used = value.parent()?;
    let is = |field: &str| is_field(used.node, field, value.node);
    let method = match used.node.kind() {
        // `Object(x)` gives `x` itself.
        "call_expression" if is("function") => return None,
        "new_expression" if is("constructor") => return None,
        "type_query" => return None,
        _ if is_only_asked(used.node, value.node, source) => return None,
        "member_expression" if is("object") => &source[field(used.node, "property")?.byte_range()],
        "subscript_expression" if is("object") => {
            let index = unwrapped(field(used.node, "index")?);
            if index.kind() != "string" || !is_plain_string(index) {
                return place(node, None, true);
            }
            let text = &source[index.byte_range()];
            &text[1..text.len() - 1]
        }
        _ => return place(node, None, true),
    };
    // Of a class it gives the class, and these are names of that.
    if is_constructor && !OF_OBJECTS.contains(&method) {
        return None;
    }
    let value = around(used);
    let next = value.parent();
    let call = next.filter(|call| is_field(call.node, "function", value.node));
    let arguments = call.map(|call| arguments_of(call.node)).unwrap_or_default();
    // Where a spread comes before it, an argument can be any.
    let argument = |n: usize| {
        let before = arguments.get(..=n)?;
        let is_known = before.iter().all(|a| a.kind() != "spread_element");
        is_known.then(|| unwrapped(before[n]))
    };
    let writes_names = |n: usize| argument(n).is_some_and(|a| has_written_keys(a, source));
    match method {
        _ if harmless.contains(&method) => None,
        // It sets nothing on an object that is made in the call, and names that are written there.
        b"assign" if call.is_some() => {
            let is_new = argument(0).is_some_and(|a| a.kind() == "object");
            let is_known = argument(0).is_some();
            let is_written = is_new || is_known && (1..arguments.len()).all(writes_names);
            (!is_written).then(|| place(node, None, false))?
        }
        b"fromEntries" if call.is_some() => place(node, None, false),
        b"prototype" => {
            let member = next.filter(|n| is_field(n.node, "object", value.node));
            let member = member.and_then(|n| field(n.node, "property"));
            let is_harmless = member
                .is_some_and(|m| HARMLESS_OF_ALL.contains(&&source[m.byte_range()]))
                || next.is_some_and(|n| is_only_asked(n.node, value.node, source));
            (!is_harmless).then(|| place(node, None, true))?
        }
        b"create" if arguments.len() == 1 && argument(0).is_some() || writes_names(1) => None,
        b"defineProperties" if call.is_some() => match writes_names(1) {
            true => None,
            false => place(node, None, false),
        },
        b"get" | b"getOwnPropertyDescriptor" => match argument(1) {
            Some(key) => keyed(node, key, true, source),
            None => place(node, None, true),
        },
        b"set" | b"defineProperty" | b"deleteProperty" if call.is_some() => match argument(1) {
            Some(key) => keyed(node, key, false, source),
            None => place(node, None, false),
        },
        _ => place(node, None, true),
    }
}

/// Past the parentheses and types that are around the expression.
fn around<'a, 't>(mut value: At<'a, 't>) -> At<'a, 't> {
    while let Some(parent) = value.parent()
        && unwrapped(parent.node).id() == unwrapped(value.node).id()
        && parent.node.id() != value.node.id()
    {
        value = parent;
    }
    value
}

/// Whether the expression only asks what the value is, as `x instanceof Object` does.
fn is_only_asked(parent: Node, value: Node, source: &[u8]) -> bool {
    let operator = field(parent, "operator").map(|o| &source[o.byte_range()]);
    match parent.kind() {
        "binary_expression" => !matches!(operator, Some(b"||" | b"&&" | b"??")),
        "unary_expression" | "expression_statement" => true,
        "switch_case" => is_field(parent, "value", value),
        _ => false,
    }
}

/// Whether it is an object whose own keys are all written out. What it copies has its names
/// elsewhere.
fn has_written_keys(object: Node, source: &[u8]) -> bool {
    let is_written = |member: Node| {
        let key = field(member, "key").or_else(|| field(member, "name"));
        match key {
            Some(key) if key.kind() == "computed_property_name" => key
                .named_child(0)
                .is_some_and(|key| key_kind(unwrapped(key), source) == Key::Written),
            Some(key) if key.kind() == "string" => is_plain_string(key),
            Some(key) => key.kind() != "number" && !source[key.byte_range()].contains(&b'\\'),
            None => true,
        }
    };
    let mut cursor = object.walk();
    object.kind() == "object" && object.named_children(&mut cursor).all(is_written)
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
