//! Where a module is written for all that it stands for (ZEXP-107, EXP-COV-002).
//!
//! `Object.values(ns)` can call each function that the module `ns` offers and writes none of
//! their names. `ns.load()` does write one. The edges of the two look alike, and the source does
//! not.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::facts::{Language, ModuleUses, Position, Token};

/// What the source says about modules that are taken as one value. `whole` has each place that
/// is not written as `name.member`, in an import, in a re-export from another module or in a
/// type, and the strings whose module is not only read by written names. What is not sure counts.
///
/// The places of the second set have no site, and are kept as they are.
pub(crate) fn modules(
    root: Node,
    language: Language,
    source: &[u8],
) -> (ModuleUses, BTreeSet<Position>) {
    let (mut found, mut imported) = (ModuleUses::default(), BTreeSet::new());
    if language == Language::Rust {
        return (found, imported);
    }
    let python = match language {
        Language::Python => python_names(root, source),
        _ => PythonNames::default(),
    };
    let has_builtins = python.has_builtins;
    each_node(root, |here| {
        let node = here.node;
        // `global a` and `import a` in one function make the module a name of this one.
        if imports_a_global(here, source, &python.globals) {
            each_node(node, |name| {
                if name.node.kind() == "identifier" {
                    imported.insert(position(name.node));
                }
                true
            });
        }
        if let Some((root, chain)) = alias_of_a_member(node, source) {
            found.whole.insert(position(root));
            found.aliased.push(Token {
                text: chain,
                at: position(root),
            });
        }
        match loaded(here, language, source, &python.tables) {
            Some(Load::Written(text, path)) => {
                let at = position(path);
                if is_kept_whole(here, language, source, has_builtins, false) {
                    found.whole.insert(at);
                    if language == Language::Python && returns_another(node, &text, source) {
                        found.computed_loads.push(position(node));
                    }
                }
                found.required.push(Token { text, at });
            }
            Some(Load::Computed) if is_kept_whole(here, language, source, has_builtins, true) => {
                found.computed_loads.push(position(node));
            }
            // What gives any module counts, however it is used.
            Some(Load::Loader) => found.computed_loads.push(position(node)),
            // `globals()` gives the module's own names, as `sys.modules[__name__]` does.
            Some(Load::Own(at)) => {
                let at = position(at);
                if gives_own_names(here, source) {
                    found.whole.insert(at);
                }
                found.required.push(Token {
                    text: "__name__".to_owned(),
                    at,
                });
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
    (found, imported)
}

/// Whether `__import__` returns another module than the path that is written for it:
/// `__import__("a.b")` returns `a`, and a level or a `fromlist` gives yet another.
fn returns_another(call: Node, path: &str, source: &[u8]) -> bool {
    let function = call.child_by_field_name("function");
    let arguments = call.child_by_field_name("arguments");
    function.is_some_and(|f| &source[f.byte_range()] == b"__import__")
        && (path.contains('.') || arguments.is_some_and(|a| a.named_child_count() > 1))
}

/// The first name and the whole of `b.c` in `import a = b.c`.
fn alias_of_a_member<'t>(node: Node<'t>, source: &[u8]) -> Option<(Node<'t>, String)> {
    if node.kind() != "import_alias" {
        return None;
    }
    let target = node
        .named_child(1)
        .filter(|t| t.kind() == "nested_identifier")?;
    let mut first = target;
    while let Some(before) = first.child_by_field_name("object") {
        first = before;
    }
    let chain = std::str::from_utf8(&source[target.byte_range()]).ok()?;
    Some((first, chain.split_whitespace().collect()))
}

/// Whether the node is an import, inside a function, of a name that some `global` statement
/// gives to the module.
fn imports_a_global(here: At, source: &[u8], globals: &BTreeSet<&[u8]>) -> bool {
    let node = here.node;
    let is_import = matches!(node.kind(), "import_statement" | "import_from_statement");
    if !is_import || globals.is_empty() {
        return false;
    }
    if !here.above.iter().any(|n| n.kind() == "function_definition") {
        return false;
    }
    let mut cursor = node.walk();
    (node.children_by_field_name("name", &mut cursor)).any(|name| {
        let bound = match name.kind() {
            "aliased_import" => name.child_by_field_name("alias"),
            _ => name.named_child(0),
        };
        bound.is_some_and(|b| globals.contains(&source[b.byte_range()]))
    })
}

/// What the scan of a Python file has to know beforehand.
#[derive(Default)]
struct PythonNames<'s> {
    /// Whether `getattr` and `hasattr` are Python's own: the file only ever calls them.
    has_builtins: bool,
    /// What `sys.modules` is called here.
    tables: Vec<String>,
    /// The names of the `global` statements.
    globals: BTreeSet<&'s [u8]>,
}

fn python_names<'s>(root: Node, source: &'s [u8]) -> PythonNames<'s> {
    let mut found = PythonNames {
        has_builtins: true,
        tables: vec!["sys.modules".to_owned()],
        globals: BTreeSet::new(),
    };
    each_node(root, |here| {
        let node = here.node;
        let text = |n: Node| &source[n.byte_range()];
        let mut cursor = node.walk();
        match node.kind() {
            "identifier" if matches!(text(node), b"getattr" | b"hasattr") => {
                found.has_builtins &= here.parent().is_some_and(|p| {
                    p.node.kind() == "call" && p.node.child_by_field_name("function") == Some(node)
                });
            }
            "global_statement" => {
                let listed = node.named_children(&mut cursor);
                found.globals.extend(listed.map(text));
            }
            "import_from_statement" => {
                let of_sys = node.child_by_field_name("module_name");
                if of_sys.is_some_and(|m| text(m) == b"sys") {
                    let mut listed = node.children_by_field_name("name", &mut cursor);
                    let is_listed = listed.any(|n| text(n) == b"modules");
                    let mut all = node.walk();
                    if is_listed || (node.children(&mut all)).any(|c| c.kind() == "wildcard_import")
                    {
                        found.tables.push("modules".to_owned());
                    }
                }
            }
            _ => {}
        }
        true
    });
    found
}

/// Whether the table of all modules is used here other than to take one of them, which the
/// subscript or the call then says.
fn keeps_the_table(here: At, source: &[u8]) -> bool {
    let Some(parent) = here.parent() else {
        return false;
    };
    let (node, parent_node) = (here.node, parent.node);
    let is = |field: &str| parent_node.child_by_field_name(field) == Some(node);
    match parent_node.kind() {
        "subscript" if is("value") => false,
        // The last name of `a.modules` is not the table that `modules` alone names.
        "attribute" if is("attribute") => false,
        "attribute" => {
            let taken = parent_node.child_by_field_name("attribute");
            let by_key = matches!(
                taken.map(|t| &source[t.byte_range()]),
                Some(b"get" | b"pop" | b"setdefault")
            );
            !(by_key && parent.parent().is_some_and(|p| p.node.kind() == "call"))
        }
        _ => true,
    }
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

/// The value of a string that is written out in full, without an escape, and not empty.
fn written(string: Node, source: &[u8]) -> Option<String> {
    let mut cursor = string.walk();
    let is_computed = (string.named_children(&mut cursor))
        .any(|p| matches!(p.kind(), "interpolation" | "template_substitution"));
    if is_computed || !matches!(string.kind(), "string" | "template_string") {
        return None;
    }
    let text = std::str::from_utf8(&source[string.byte_range()]).unwrap_or_default();
    // An escape stands for another character, and nothing here decodes it.
    if text.contains('\\') {
        return None;
    }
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
    /// Something that gives any module to whoever has it: the table of all modules, a loader
    /// that is renamed or taken as a value, `runpy`, or a maker of `require`.
    Loader,
    /// The module's own names as a mapping, with the node where the edge to it stands.
    Own(Node<'t>),
}

/// The module that `node` loads: `require(..)`, `import(..)`, `import x = require(..)`,
/// `importlib.import_module(..)`, `__import__(..)`, `sys.modules` by one of `tables`, a loader
/// by itself, or the module's own names.
fn loaded<'t>(
    here: At<'_, 't>,
    language: Language,
    source: &[u8],
    tables: &[String],
) -> Option<Load<'t>> {
    let node = here.node;
    let text = |n: Node| std::str::from_utf8(&source[n.byte_range()]).unwrap_or_default();
    let is_table = |n: Node| tables.iter().any(|table| table == text(n));
    let argument = |at: u32| node.child_by_field_name("arguments")?.named_child(at);
    // A path by what is written for it.
    let load = |path: Node<'t>| match written(path, source) {
        Some(value) => Load::Written(value, path),
        None => Load::Computed,
    };
    match (language, node.kind()) {
        (Language::TypeScript, "import_statement") => {
            let mut makes_require = false;
            each_node(node, |name| {
                makes_require |= text(name.node) == "createRequire";
                true
            });
            if makes_require {
                return Some(Load::Loader);
            }
            let mut cursor = node.walk();
            let clause = node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "import_require_clause")?;
            clause.child_by_field_name("source").map(load)
        }
        (
            Language::TypeScript,
            "identifier"
            | "property_identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern",
        ) if text(node) == "createRequire" => Some(Load::Loader),
        (Language::TypeScript, "identifier" | "shorthand_property_identifier")
            if text(node) == "require" =>
        {
            is_taken_as_value(here, source).then_some(Load::Loader)
        }
        (Language::Python, "import_statement" | "import_from_statement") => {
            imports_a_loader(node, source).then_some(Load::Loader)
        }
        (Language::TypeScript, "call_expression") => {
            let function = node.child_by_field_name("function")?;
            let loads = function.kind() == "import" || text(function) == "require";
            argument(0).filter(|_| loads).map(load)
        }
        (Language::Python, "call") => {
            let function = node.child_by_field_name("function")?;
            // Without an argument, `vars` and `locals` give the module's names only outside of a
            // function and a class.
            let arguments = node.child_by_field_name("arguments")?;
            let at_top = !here.above.iter().any(|n| {
                matches!(
                    n.kind(),
                    "function_definition" | "class_definition" | "lambda"
                )
            });
            let is_own = match text(function) {
                "globals" => true,
                "vars" | "locals" => at_top,
                _ => false,
            };
            if is_own && arguments.named_child_count() == 0 {
                return Some(Load::Own(arguments));
            }
            let (name, of) = match function.kind() {
                "attribute" => (
                    function.child_by_field_name("attribute").map(text),
                    function.child_by_field_name("object"),
                ),
                _ => (None, None),
            };
            if of.is_some_and(is_table) {
                let by_key = matches!(name?, "get" | "pop" | "setdefault");
                return argument(0).filter(|_| by_key).map(load);
            }
            // A module from a file or a spec that the source does not name.
            if text(function).ends_with("module_from_spec") {
                return Some(Load::Computed);
            }
            let loads = matches!(
                text(function),
                "importlib.import_module" | "import_module" | "__import__"
            );
            let load = argument(0).filter(|_| loads).map(load)?;
            let Load::Written(path, at) = load else {
                return Some(load);
            };
            // `import_module(".plugins", "pkg")` is `pkg.plugins`. Without the second argument,
            // or with the file's own package, the path is relative to the file.
            let package = argument(1)
                .filter(|_| path.starts_with('.') && text(function) != "__import__")
                .and_then(|p| match p.kind() {
                    "keyword_argument" => p.child_by_field_name("value"),
                    _ => Some(p),
                })
                .filter(|p| !matches!(text(*p), "__package__" | "__name__"));
            let Some(package) = package else {
                return Some(Load::Written(path, at));
            };
            Some(match written(package, source) {
                Some(package) if !path.starts_with("..") => {
                    Load::Written(format!("{package}{path}"), at)
                }
                _ => Load::Computed,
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
        (Language::Python, "attribute" | "identifier")
            if matches!(
                text(node),
                "import_module" | "importlib.import_module" | "__import__"
            ) =>
        {
            is_taken_as_value(here, source).then_some(Load::Loader)
        }
        (Language::Python, "attribute" | "identifier") if is_table(node) => {
            keeps_the_table(here, source).then_some(Load::Loader)
        }
        _ => None,
    }
}

/// Whether a Python import brings in a loader that no other rule follows: `runpy`, or
/// `importlib`, `import_module`, `sys` or `sys.modules` under another name.
fn imports_a_loader(node: Node, source: &[u8]) -> bool {
    let text = |n: Node| &source[n.byte_range()];
    let from = node.child_by_field_name("module_name").map(text);
    if from == Some(b"runpy") {
        return true;
    }
    let mut cursor = node.walk();
    (node.children_by_field_name("name", &mut cursor)).any(|entry| {
        let renamed = entry.kind() == "aliased_import";
        let name = match renamed {
            true => entry.child_by_field_name("name").map(text),
            false => Some(text(entry)),
        };
        match (from, name) {
            (None, Some(b"runpy")) => true,
            (None, Some(name)) => {
                renamed
                    && (name == b"sys" || name.split(|c| *c == b'.').next() == Some(b"importlib"))
            }
            (Some(b"importlib"), Some(b"import_module"))
            | (Some(b"importlib.util"), Some(b"module_from_spec"))
            | (Some(b"sys"), Some(b"modules")) => renamed,
            _ => false,
        }
    })
}

/// Whether a loader is used other than to call it or to read a member of it, where it is not
/// being declared.
fn is_taken_as_value(here: At, source: &[u8]) -> bool {
    let Some(parent) = here.parent() else {
        return false;
    };
    let (node, parent) = (here.node, parent.node);
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "call" | "call_expression" => !is("function"),
        // The last name of a longer one is taken with that. Of what is read from a loader,
        // `require.resolve` gives a path and `require.main` the module that was started.
        "attribute" | "member_expression" => {
            let member = parent
                .child_by_field_name("attribute")
                .or_else(|| parent.child_by_field_name("property"));
            member != Some(node)
                && !member.is_some_and(|m| matches!(&source[m.byte_range()], b"resolve" | b"main"))
        }
        "function_definition"
        | "function_declaration"
        | "variable_declarator"
        | "keyword_argument" => !is("name"),
        "required_parameter" => !is("pattern"),
        "parameters" => false,
        "unary_expression" => {
            let operator = parent.child_by_field_name("operator");
            operator.is_none_or(|o| &source[o.byte_range()] != b"typeof")
        }
        _ => true,
    }
}

/// Whether the mapping of a module's own names is used in another way than these, which pass
/// nothing on: as a statement, to set or delete a key, to read one key that is written out, which
/// is recorded as a use of that name, to ask whether a key is in it, and to update it.
fn gives_own_names(here: At, source: &[u8]) -> bool {
    let Some(parent) = here.parent() else {
        return true;
    };
    let (node, above) = (here.node, parent.parent());
    let parent = parent.node;
    let is = |of: Node, field: &str, child: Node| of.child_by_field_name(field) == Some(child);
    match parent.kind() {
        "expression_statement" => false,
        "subscript" if is(parent, "value", node) => {
            let is_target = above.is_some_and(|p| {
                p.node.kind() == "delete_statement"
                    || p.node.kind() == "assignment" && is(p.node, "left", parent)
            });
            let key = parent.child_by_field_name("subscript");
            !is_target && key.and_then(|k| written(k, source)).is_none()
        }
        // `"x" in globals()`
        "comparison_operator" => {
            let count = parent.child_count() as u32;
            let operator = count.checked_sub(2).and_then(|at| parent.child(at));
            let asks = operator.is_some_and(|o| matches!(o.kind(), "in" | "not in"));
            !(asks && parent.child(count.saturating_sub(1)) == Some(node))
        }
        "attribute" => {
            let taken = parent.child_by_field_name("attribute");
            taken.is_none_or(|t| &source[t.byte_range()] != b"update")
        }
        _ => true,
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
    // `import x = require(..)` is a name for what it loads.
    if node.kind() == "import_statement" {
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
                let is_named = key.is_some_and(|k| k.kind() == "property_identifier");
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
            read.is_some_and(|name| {
                !name.contains(&b'\\')
                    && !matches!(name, b"__dict__" | b"__getattr__" | b"__getattribute__")
            })
        }
        // `const { load } = ns` reads members.
        "variable_declarator" if is(parent, "value", whole) => {
            let pattern = parent.child_by_field_name("name");
            pattern.is_some_and(|p| names_its_members(p, 0))
        }
        _ => false,
    }
}
