//! Where a module is written for all that it stands for (ZEXP-107, EXP-COV-002).
//!
//! `Object.values(ns)` can call each function that the module `ns` offers and writes none of
//! their names. `ns.load()` does write one. The edges of the two look alike, and the source does
//! not.

use tree_sitter::Node;

use crate::facts::{Language, ModuleUses, Position, Token};

/// What the source says about modules that are taken as one value. `whole` has each place that
/// is not written as `name.member`, in an import, in a re-export from another module or in a
/// type, and the strings whose module is not only read by written names. What is not sure counts.
pub(crate) fn modules(root: Node, language: Language, source: &[u8]) -> ModuleUses {
    let mut found = ModuleUses::default();
    if language == Language::Rust {
        return found;
    }
    let python = language == Language::Python;
    let (has_builtins, bare) = match python {
        true => python_names(root, source),
        false => (false, false),
    };
    each_node(root, |here| {
        let node = here.node;
        match loaded(here, language, source, bare) {
            Some(Load::Written(text, path)) => {
                let at = position(path);
                if is_kept_whole(here, language, source, has_builtins, false) {
                    found.whole.insert(at);
                }
                found.required.push(Token { text, at });
            }
            Some(Load::Computed) if is_kept_whole(here, language, source, has_builtins, true) => {
                found.computed_loads.push(position(node));
            }
            _ => {}
        }
        // An import says what a name stands for and passes nothing on. `import a = b.c` does
        // count, as the resolver does not follow `a`.
        let is_import = matches!(node.kind(), "import_statement" | "import_from_statement")
            || node.kind() == "export_statement"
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
            && !is_only_read_from(here, language, source)
            && !(has_builtins && is_reflected(here, language, source, false))
        {
            found.whole.insert(position(node));
        }
        !is_import
    });
    found
}

/// Whether `getattr` and `hasattr` are Python's own, as the file only ever calls them, and
/// whether it brings in `modules` from `sys`.
fn python_names(root: Node, source: &[u8]) -> (bool, bool) {
    let (mut has_builtins, mut has_modules) = (true, false);
    each_node(root, |here| {
        let node = here.node;
        let text = |n: Node| &source[n.byte_range()];
        match node.kind() {
            "identifier" if matches!(text(node), b"getattr" | b"hasattr") => {
                has_builtins &= here.parent().is_some_and(|p| {
                    p.node.kind() == "call" && p.node.child_by_field_name("function") == Some(node)
                });
            }
            "import_from_statement" => {
                let of_sys = node.child_by_field_name("module_name");
                if of_sys.is_some_and(|m| text(m) == b"sys") {
                    let mut cursor = node.walk();
                    has_modules |= (node.children_by_field_name("name", &mut cursor))
                        .any(|n| text(n) == b"modules");
                }
            }
            _ => {}
        }
        true
    });
    (has_builtins, has_modules)
}

/// Whether the name, or the chain that it ends, stands in `hasattr(name, ..)`, which gives a
/// boolean, or in `getattr(name, "member")` that reads one member as `name.member` does. The
/// member may be a module itself, so only a double-underscore name or a result that is read
/// from or called counts. `reads_one` takes any written name, for a module that no string names.
fn is_reflected(name: At, language: Language, source: &[u8], reads_one: bool) -> bool {
    let mut whole = name;
    if let Some(parent) = whole.parent()
        && parent.node.kind() == "attribute"
        && parent.node.child_by_field_name("attribute") == Some(whole.node)
    {
        whole = parent;
    }
    let Some(list) = whole.parent().filter(|p| p.node.kind() == "argument_list") else {
        return false;
    };
    let Some(outer) = list.parent().filter(|p| p.node.kind() == "call") else {
        return false;
    };
    let (arguments, call) = (list.node, outer.node);
    if arguments.named_child(0) != Some(whole.node) {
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
                let is_called = outer.parent().is_some_and(|p| {
                    p.node.kind() == "call" && p.node.child_by_field_name("function") == Some(call)
                });
                !is_of_the_whole
                    && (reads_one
                        || is_dunder
                        || is_called
                        || is_only_read_from(outer, language, source))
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

/// A node and those around it, the nearest last. `Node::parent` walks down from the root, which
/// takes too long at each name of a deeply nested file.
#[derive(Clone, Copy)]
struct At<'a, 't> {
    node: Node<'t>,
    above: &'a [Node<'t>],
}

impl At<'_, '_> {
    fn parent(self) -> Option<Self> {
        let (&node, above) = self.above.split_last()?;
        Some(At { node, above })
    }
}

/// Calls `visit` for `root` and each node below it, in the order of the source. What is below a
/// node for which it says `false` is left out.
fn each_node<'t>(root: Node<'t>, mut visit: impl FnMut(At<'_, 't>) -> bool) {
    let mut cursor = root.walk();
    let mut above = Vec::new();
    loop {
        let node = cursor.node();
        let here = At {
            node,
            above: &above,
        };
        if visit(here) && cursor.goto_first_child() {
            above.push(node);
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            above.pop();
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

enum Load<'t> {
    /// The path as it is looked up, and where it is written.
    Written(String, Node<'t>),
    /// A path that is put together at run time, so it may lead to any module.
    Computed,
}

/// The module that `node` loads: `require(..)`, `import(..)`, `import x = require(..)`,
/// `importlib.import_module(..)`, `__import__(..)` or `sys.modules`. `bare` says that the file
/// brings in `modules` from `sys`.
fn loaded<'t>(here: At<'_, 't>, language: Language, source: &[u8], bare: bool) -> Option<Load<'t>> {
    let node = here.node;
    let text = |n: Node| std::str::from_utf8(&source[n.byte_range()]).unwrap_or_default();
    let is_table = |n: Node| text(n) == "sys.modules" || bare && text(n) == "modules";
    let argument = |at: u32| node.child_by_field_name("arguments")?.named_child(at);
    // A path by what is written for it.
    let load = |path: Node<'t>| match written(path, source) {
        Some(value) => Load::Written(value, path),
        None => Load::Computed,
    };
    match (language, node.kind()) {
        (Language::TypeScript, "import_statement") => {
            let mut cursor = node.walk();
            let clause = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "import_require_clause")?;
            clause.child_by_field_name("source").map(load)
        }
        (Language::TypeScript, "call_expression") => {
            let function = node.child_by_field_name("function")?;
            let loads = function.kind() == "import" || text(function) == "require";
            argument(0).filter(|_| loads).map(load)
        }
        (Language::Python, "call") => {
            let function = node.child_by_field_name("function")?;
            let (name, of) = match function.kind() {
                "attribute" => (
                    function.child_by_field_name("attribute").map(text),
                    function.child_by_field_name("object"),
                ),
                _ => (None, None),
            };
            if of.is_some_and(is_table) {
                return match name? {
                    "get" | "pop" | "setdefault" => argument(0).map(load),
                    "values" | "items" => Some(Load::Computed),
                    _ => None,
                };
            }
            // A module from a file or a spec that the source does not name.
            if matches!(
                text(function),
                "importlib.util.module_from_spec" | "module_from_spec"
            ) {
                return Some(Load::Computed);
            }
            let loads = matches!(
                text(function),
                "importlib.import_module" | "import_module" | "__import__"
            );
            let load = argument(0).filter(|_| loads).map(load)?;
            // `import_module(".plugins", "pkg")` is `pkg.plugins`.
            let package = argument(1).and_then(|p| written(p, source));
            Some(match (load, package) {
                (Load::Written(path, at), Some(package))
                    if path.starts_with('.') && !path.starts_with("..") =>
                {
                    Load::Written(format!("{package}{path}"), at)
                }
                (load, _) => load,
            })
        }
        (Language::Python, "subscript") => {
            let key = node.child_by_field_name("subscript")?;
            let is_target = here.parent().is_some_and(|p| {
                p.node.kind() == "delete_statement"
                    || p.node.kind() == "assignment"
                        && p.node.child_by_field_name("left") == Some(node)
            });
            if !is_table(node.child_by_field_name("value")?) || is_target {
                return None;
            }
            // The module itself. No name stands at the bracket.
            if text(key) == "__name__" {
                return Some(Load::Written("__name__".to_owned(), node.child(1)?));
            }
            Some(load(key))
        }
        // `map(sys.modules.__getitem__, names)` and `modules = sys.modules` give any module.
        (Language::Python, "attribute") => {
            let parent = here.parent()?.node;
            let is_getter = text(node).ends_with(".__getitem__")
                && node.child_by_field_name("object").is_some_and(is_table);
            let is_kept = is_table(node)
                && parent.kind() == "assignment"
                && parent.child_by_field_name("right") == Some(node);
            (is_getter || is_kept).then_some(Load::Computed)
        }
        _ => None,
    }
}

/// Whether the module that `node` loads is kept as one value.
fn is_kept_whole(
    here: At,
    language: Language,
    source: &[u8],
    has_builtins: bool,
    is_computed: bool,
) -> bool {
    let node = here.node;
    // `import x = require(..)` and the table of all modules are names for what they hold.
    if matches!(node.kind(), "import_statement" | "attribute") {
        return true;
    }
    let mut value = here;
    let mut is_awaited = false;
    while let Some(parent) = value.parent()
        && matches!(
            parent.node.kind(),
            "await_expression" | "await" | "parenthesized_expression"
        )
    {
        is_awaited |= parent.node.kind().starts_with("await");
        value = parent;
    }
    // A statement of its own keeps no value.
    let parent = value.parent();
    if parent.is_some_and(|p| p.node.kind() == "expression_statement") {
        return false;
    }
    // Without `await`, `import(..)` gives a promise: `.then(f)` hands the module to `f`.
    let is_promise = !is_awaited
        && node
            .child_by_field_name("function")
            .is_some_and(|f| f.kind() == "import");
    let is_read = is_only_read_from(value, language, source)
        || has_builtins && is_reflected(value, language, source, is_computed);
    is_promise || !is_read
}

/// How deep patterns are followed into each other.
const MAX_PATTERN: u32 = 32;

/// Whether the object pattern takes only members that it names, each into a name or into such a
/// pattern again. A rest or a computed key takes members that no one can tell.
fn names_its_members(pattern: Node, depth: u32) -> bool {
    if depth > MAX_PATTERN {
        return false;
    }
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
                let is_followed = into
                    .is_some_and(|v| v.kind() == "identifier" || names_its_members(v, depth + 1));
                is_named && is_followed
            }
            _ => false,
        })
}

/// Whether the name, or the chain that it ends, is written only to read a member from it.
fn is_only_read_from(name: At, language: Language, source: &[u8]) -> bool {
    // TypeScript writes the dot in `import a = b.c` as a node of its own.
    let (access, member): (&[&str], &str) = match language {
        Language::Python => (&["attribute"], "attribute"),
        _ => (&["member_expression", "nested_identifier"], "property"),
    };
    let is = |parent: Node, field: &str, node: Node| {
        parent.child_by_field_name(field).map(|n| n.id()) == Some(node.id())
    };
    let mut whole = name;
    // `a.b` in `a.b.c` stands for the module `b` as `b` alone does.
    if let Some(parent) = whole.parent()
        && access.contains(&parent.node.kind())
        && is(parent.node, member, whole.node)
    {
        whole = parent;
    }
    let Some(parent) = whole.parent() else {
        return false;
    };
    let (parent, whole) = (parent.node, whole.node);
    match parent.kind() {
        kind if access.contains(&kind) && is(parent, "object", whole) => {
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
            pattern.is_some_and(|p| names_its_members(p, 0))
        }
        _ => false,
    }
}
