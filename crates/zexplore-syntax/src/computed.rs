//! Where a member is read by a name that is not written there (ZEXP-113, EXP-COV-002).
//!
//! `run(obj[key])` can hand any method of `obj` to `run`, and nobody writes its name. A name that
//! is written as a string somewhere is found by the search for names, so only the place where a
//! name is computed is noted here. Copies such as `{ ...obj }` keep the names of the members, so
//! a use through one is a use by name or another such place.

use std::collections::BTreeMap;
use tree_sitter::Node;

use crate::facts::{ClassKeyValue, ComputedMember, ComputedMembers, ConstantKey, Language};
use crate::passed_on::{At, each_node, position};

pub(crate) fn members(root: Node, language: Language, source: &[u8]) -> ComputedMembers {
    let mut found = ComputedMembers::default();
    if language == Language::Rust {
        return found;
    }
    let patches = match language {
        Language::Python => names_of_patch(root, source),
        _ => Vec::new(),
    };
    let mut declare_end = 0;
    each_node(root, |here| {
        let place = match language {
            Language::Python => in_python(here, source, &patches),
            _ => {
                let node = here.node;
                if node.kind() == "ambient_declaration" {
                    declare_end = declare_end.max(node.end_byte());
                }
                // This walk visits the children before continuing past the declaration.
                if node.start_byte() >= declare_end
                    && node.kind() == "property_identifier"
                    && here.parent().is_some_and(|p| p.node.kind() == "enum_body")
                {
                    found.implicit_enum_members.push(position(node));
                }
                if let Some((name, key)) = constant(here, source) {
                    let at = position(name);
                    found.constants.push(at);
                    found.key_values.extend(key.map(|key| ClassKeyValue {
                        at,
                        member: None,
                        key,
                    }));
                }
                if let Some((name, keys)) = constant_object(here, source) {
                    let at = position(name);
                    found
                        .key_values
                        .extend(keys.into_iter().map(|(member, key)| ClassKeyValue {
                            at,
                            member: Some(member),
                            key,
                        }));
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
        is_item: false,
    })
}

/// The place of an item that is read by a key which is a value, and kept. A function in it was used
/// as a value before, so this only matters for one that was.
fn item(here: At, key: Node, source: &[u8]) -> Option<ComputedMember> {
    let is_written = is_plain_string(key)
        || matches!(
            key.kind(),
            "integer" | "float" | "slice" | "unary_operator" | "number"
        );
    let is_target = here.parent().is_some_and(|p| match p.node.kind() {
        "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
            is_field(p.node, "left", here.node)
        }
        "delete_statement" | "pattern_list" | "tuple_pattern" | "list_pattern" => true,
        _ => false,
    });
    if is_written || is_target || !is_kept(here, source) {
        return None;
    }
    Some(ComputedMember {
        is_item: true,
        ..place(here.node, None, true)?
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
/// What `builtins` has that gives no member and evaluates nothing, beside its exceptions.
const HARMLESS_BUILTINS: [&[u8]; 60] = [
    b"_",
    b"abs",
    b"all",
    b"any",
    b"ascii",
    b"bin",
    b"bool",
    b"breakpoint",
    b"bytearray",
    b"bytes",
    b"callable",
    b"chr",
    b"classmethod",
    b"complex",
    b"dict",
    b"dir",
    b"divmod",
    b"enumerate",
    b"filter",
    b"float",
    b"format",
    b"frozenset",
    b"hasattr",
    b"hash",
    b"help",
    b"hex",
    b"id",
    b"input",
    b"int",
    b"isinstance",
    b"issubclass",
    b"iter",
    b"len",
    b"list",
    b"map",
    b"max",
    b"memoryview",
    b"min",
    b"next",
    b"object",
    b"oct",
    b"open",
    b"ord",
    b"pow",
    b"print",
    b"property",
    b"range",
    b"repr",
    b"reversed",
    b"round",
    b"set",
    b"slice",
    b"sorted",
    b"staticmethod",
    b"str",
    b"sum",
    b"super",
    b"tuple",
    b"type",
    b"zip",
];

/// The other names under which the file has `patch` of `mock`.
fn names_of_patch<'s>(root: Node, source: &'s [u8]) -> Vec<&'s [u8]> {
    let mut found = Vec::new();
    each_node(root, |here| {
        let node = here.node;
        let text = |n: Node| &source[n.byte_range()];
        if node.kind() == "import_from_statement"
            && field(node, "module_name").is_some_and(|m| text(m).ends_with(b"mock"))
        {
            let mut cursor = node.walk();
            let renamed = node.children_by_field_name("name", &mut cursor);
            found.extend(
                renamed
                    .filter(|n| field(*n, "name").is_some_and(|n| text(n) == b"patch"))
                    .filter_map(|n| field(n, "alias").map(text)),
            );
        }
        true
    });
    found
}

fn in_python(here: At, source: &[u8], patches: &[&[u8]]) -> Option<ComputedMember> {
    let node = here.node;
    let parent = here.parent()?;
    if node.kind() == "string" {
        return names_a_reader(here, source).then(|| place(node, None, true))?;
    }
    // Another file can have it as `mid.getattr`.
    if node.kind() == "import_from_statement" {
        let from = field(node, "module_name").map(|m| &source[m.byte_range()]);
        let mut cursor = node.walk();
        let gives_one = node.named_children(&mut cursor).skip(1).any(|n| {
            let is_reader = |name| PYTHON_READERS.contains(&name) || PYTHON_WRITERS.contains(&name);
            match n.kind() {
                "wildcard_import" => true,
                "dotted_name" => !is_harmless_builtin(&source[n.byte_range()]),
                // The new name of a reader is looked at itself.
                "aliased_import" => field(n, "name").is_some_and(|name| {
                    let name = &source[name.byte_range()];
                    !is_reader(name) && !is_harmless_builtin(name)
                }),
                _ => false,
            }
        });
        return (from == Some(b"builtins") && gives_one).then(|| place(node, None, true))?;
    }
    let is_in_a_type = || here.around().any(|n| n.kind() == "type");
    match node.kind() {
        "subscript" if !is_in_a_type() => return item(here, field(node, "subscript")?, source),
        "call" => {
            let function = field(node, "function")?;
            let name = field(function, "attribute").unwrap_or(function);
            let is_reader = match &source[name.byte_range()] {
                b"get" | b"pop" | b"__getitem__" => function.kind() == "attribute",
                b"itemgetter" => true,
                _ => false,
            };
            let key = field(node, "arguments").and_then(|a| a.named_child(0));
            return item(here, key.filter(|_| is_reader)?, source);
        }
        _ => {}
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
            // `builtins.eval`, or `__builtins__.get`, which can be a mapping. A reader that is taken
            // by name is looked at itself.
            true => {
                let is_reader =
                    PYTHON_READERS.contains(&member) || PYTHON_WRITERS.contains(&member);
                !is_reader && member != b"__dict__" && !is_harmless_builtin(member)
            }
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
    if let Some(found) = patched(here, source, patches) {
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
    let is_harmless = |name: &Node| {
        let text = python_text(*name, source);
        is_plain_string(*name) && text.is_some_and(is_harmless_builtin)
    };
    function == b"hasattr" || takes_a_name && arguments.get(1).is_some_and(is_harmless)
}

fn is_harmless_builtin(name: &[u8]) -> bool {
    HARMLESS_BUILTINS.contains(&name) || name.first().is_some_and(u8::is_ascii_uppercase)
}

/// What stands between the quotes of a string.
fn python_text<'s>(string: Node, source: &'s [u8]) -> Option<&'s [u8]> {
    let text = source[string.byte_range()].trim_ascii();
    let is_quote = |c: &u8| matches!(c, b'"' | b'\'');
    let text = &text[text.iter().position(is_quote)?..];
    let quotes = text.iter().take_while(|c| is_quote(c)).count();
    text.get(quotes..text.len().checked_sub(quotes)?)
}

/// Whether a string is exactly the name of something that gives members, so that
/// `import_module("builtins")`, `getattr(operator, "attrgetter")` or `getattr(obj, "__dict__")` can
/// reach it.
fn names_a_reader(string: At, source: &[u8]) -> bool {
    let Some(text) = python_text(string.node, source) else {
        return false;
    };
    // `vars` is a common word, and only `builtins` has the function.
    let is_one = BUILTINS.contains(&text)
        || text == b"__dict__"
        || text != b"vars" && PYTHON_READERS.contains(&text)
        || PYTHON_WRITERS.contains(&text);
    let is_only_asked = string.parent().is_some_and(|parent| {
        let asks = |list: At| {
            let function = list.parent().and_then(|call| field(call.node, "function"));
            function.is_some_and(|f| &source[f.byte_range()] == b"hasattr")
        };
        match parent.node.kind() {
            "comparison_operator" => true,
            "argument_list" => asks(parent),
            _ => false,
        }
    });
    is_one && !is_only_asked
}

/// The place of a write with `mock.patch.object(obj, key)`, `mock.patch.multiple(obj, **all)`,
/// `patch(path)` or `mocker.spy(obj, key)`, if the node names one of these. `patches` are the
/// other names of `patch` here.
fn patched(name: At, source: &[u8], patches: &[&[u8]]) -> Option<Option<ComputedMember>> {
    let node = name.node;
    let member = name.parent().filter(|p| p.node.kind() == "attribute");
    let object = member.and_then(|m| field(m.node, "object"));
    let object = object.map(|o| &source[o.byte_range()]);
    let is_patch = |written: &[u8]| {
        let last = written.rsplit(|c| *c == b'.').next().unwrap_or(written);
        last == b"patch" || patches.contains(&written)
    };
    let written = &source[node.byte_range()];
    let written_as = match (written, object) {
        (other, None) if patches.contains(&other) && node.kind() == "identifier" => None,
        (b"patch", None) => None,
        // `client.patch(url)` is a request.
        (b"patch", Some(object)) => {
            let last = object.rsplit(|c| *c == b'.').next().unwrap_or(object);
            if !last.windows(4).any(|w| w == b"mock") {
                return None;
            }
            None
        }
        (one @ (b"object" | b"multiple"), Some(object)) if is_patch(object) => Some(one),
        // pytest-mock's `spy` puts a wrapper in the place of the member.
        (b"spy", Some(object)) if object.ends_with(b"mocker") => Some(b"spy" as &[u8]),
        _ => return None,
    };
    let value = member.unwrap_or(name);
    let call = value
        .parent()
        .filter(|p| is_field(p.node, "function", value.node));
    let Some(call) = call else {
        // `patch.object` and an import are looked at themselves.
        return written_as.map(|_| place(node, None, true));
    };
    let arguments = arguments_of(call.node);
    let is_spread = |n: &Node| matches!(n.kind(), "list_splat" | "dictionary_splat");
    let is_text = |n: usize| arguments.get(n).is_some_and(|n| is_plain_string(*n));
    let is_written = !arguments.iter().any(is_spread)
        && match written_as {
            Some(b"multiple") => true,
            Some(_) => is_text(1),
            None => is_text(0),
        };
    Some(match is_written {
        true => None,
        false => place(node, None, false),
    })
}

/// Whether the node is a string whose text is what the source writes: an escape and a part that is
/// filled in hide it from the search for names.
pub(crate) fn is_plain_string(node: Node) -> bool {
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
        // `handlers.get(key)` on a `Map`
        "call_expression" => {
            let function = field(node, "function")?;
            let name = field(function, "property")?;
            let key = field(node, "arguments").and_then(|a| a.named_child(0));
            let key = key.filter(|_| &source[name.byte_range()] == b"get")?;
            item(here, unwrapped(key), source)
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
        | "string"
        | "template_string" => through_the_objects(here, source),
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
/// Members of every object that give or set one of its members.
const OF_ALL: [&[u8]; 4] = [
    b"__lookupGetter__",
    b"__lookupSetter__",
    b"__defineGetter__",
    b"__defineSetter__",
];
/// What is harmless of `Object.prototype`.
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
    let is_string = matches!(node.kind(), "string" | "template_string");
    let text = match is_string {
        // An index with an escape is a computed one.
        true if !is_plain_string(node) => return None,
        true => text.get(1..text.len().checked_sub(1)?)?,
        // `Obj\u0065ct`
        false if text.contains(&b'\\') => return place(node, None, true),
        false => text,
    };
    let is_member = is_index || is_field(parent.node, "property", node);
    // `obj.constructor` is `Object` if nothing else made it.
    let is_constructor = text == b"constructor";
    let name = if is_constructor { b"Object" } else { text };
    let is_of_all = OF_ALL.contains(&text);
    let harmless = HARMLESS.iter().find(|(own, _)| *own == name);
    if harmless.is_none() && !is_of_all {
        return None;
    }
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
    // A string that is exactly this name can reach it: `Reflect.get(globalThis, "Object")`.
    if is_string && !is_index {
        let is_harmless =
            parent.node.kind() == "literal_type" || is_compared(parent.node, node, source);
        return (!is_harmless).then(|| place(node, None, true))?;
    }
    let Some((_, harmless)) = harmless else {
        return place(node, None, true);
    };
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

/// Whether the value is only compared with another one.
fn is_compared(parent: Node, value: Node, source: &[u8]) -> bool {
    let operator = field(parent, "operator").map(|o| &source[o.byte_range()]);
    match parent.kind() {
        "binary_expression" => matches!(operator, Some(b"===" | b"!==" | b"==" | b"!=" | b"in")),
        "switch_case" => is_field(parent, "value", value),
        _ => false,
    }
}

/// Whether it is an object whose keys are all written out, also those that it copies.
fn has_written_keys(object: Node, source: &[u8]) -> bool {
    let is_written = |member: Node| {
        let key = field(member, "key").or_else(|| field(member, "name"));
        match key {
            Some(key) if key.kind() == "computed_property_name" => key
                .named_child(0)
                .is_some_and(|key| key_kind(unwrapped(key), source) == Key::Written),
            Some(key) if key.kind() == "string" => is_plain_string(key),
            Some(key) => key.kind() != "number" && !source[key.byte_range()].contains(&b'\\'),
            None if member.kind() == "spread_element" => {
                let copied = member.named_child(0).map(unwrapped);
                copied.is_some_and(|copied| has_written_keys(copied, source))
            }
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
fn constant<'t>(here: At<'_, 't>, source: &[u8]) -> Option<(Node<'t>, Option<ConstantKey>)> {
    let node = here.node;
    let (name, value) = match node.kind() {
        "variable_declarator" => {
            let (name, value) = const_binding(here)?;
            (name, unwrapped(value))
        }
        "enum_assignment" => (field(node, "name")?, field(node, "value")?),
        _ => return None,
    };
    let is_symbol = value.kind() == "call_expression"
        && field(value, "function")
            .is_some_and(|f| matches!(&source[f.byte_range()], b"Symbol" | b"Symbol.for"));
    let kind = key_kind(value, source);
    if !is_symbol && kind == Key::Computed {
        return None;
    }
    Some((name, literal_key(value, source)))
}

fn const_binding<'t>(here: At<'_, 't>) -> Option<(Node<'t>, Node<'t>)> {
    let node = here.node;
    let declaration = here.parent()?.node;
    let is_const = node.kind() == "variable_declarator"
        && declaration.child(0).is_some_and(|c| c.kind() == "const");
    let name = field(node, "name").filter(|n| is_const && n.kind() == "identifier")?;
    Some((name, field(node, "value")?))
}

/// The literal properties of an `as const` object. A spread or another declaration of a key
/// can give it a different value, so only objects with distinct, written keys are read here.
fn constant_object<'t>(
    here: At<'_, 't>,
    source: &[u8],
) -> Option<(Node<'t>, BTreeMap<String, ConstantKey>)> {
    let (name, value) = const_binding(here)?;
    let mut cursor = value.walk();
    if value.kind() != "as_expression" || !value.children(&mut cursor).any(|c| c.kind() == "const")
    {
        return None;
    }
    let object = value
        .named_child(0)
        .filter(|node| node.kind() == "object")?;
    let mut keys = BTreeMap::new();
    let mut cursor = object.walk();
    for pair in object
        .named_children(&mut cursor)
        .filter(|node| node.kind() != "comment")
    {
        let key = field(pair, "key").filter(|key| key.kind() == "property_identifier")?;
        let key = std::str::from_utf8(&source[key.byte_range()])
            .ok()?
            .to_owned();
        let value = literal_key(field(pair, "value")?, source)?;
        if keys.insert(key, value).is_some() {
            return None;
        }
    }
    Some((name, keys))
}

fn literal_key(value: Node, source: &[u8]) -> Option<ConstantKey> {
    let written = &source[value.byte_range()];
    if is_plain_string(value) {
        // A template normalizes CRLF at run time. Leave it open if the bytes need conversion.
        std::str::from_utf8(written).ok().and_then(|text| {
            let inner = text.get(1..text.len().checked_sub(1)?)?;
            (!inner.contains('\r')).then(|| ConstantKey::Written(inner.to_owned()))
        })
    } else if value.kind() == "number" && key_kind(value, source) == Key::Written {
        std::str::from_utf8(written)
            .ok()
            .map(|text| ConstantKey::Written(text.to_owned()))
    } else {
        is_number(value, source).then_some(ConstantKey::Number)
    }
}
