//! Where a module is written for all that it stands for (ZEXP-107, EXP-COV-002).
//!
//! `Object.values(ns)` can call each function that the module `ns` offers and writes none of
//! their names. `ns.load()` does write one. The edges of the two look alike, and the source does
//! not.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tree_sitter::Node;

use crate::facts::{Language, ModuleUses, Position, Token};

/// What the source says about modules that are taken as one value. `whole` has each place that
/// is not written as `name.member`, in an import, in a re-export from another module or in a
/// type, and the strings whose module is not only read by written names. What is not sure counts.
///
/// The places of the second set have no site, and are kept as they are. Those of the third give the
/// names of a CommonJS module, unless the file binds the name that stands there.
pub(crate) fn modules(
    root: Node,
    language: Language,
    source: &[u8],
) -> (ModuleUses, BTreeSet<Position>, BTreeMap<Position, OwnNames>) {
    let (mut found, mut imported) = (ModuleUses::default(), BTreeSet::new());
    let mut own_names = BTreeMap::new();
    if language == Language::Rust {
        return (found, imported, own_names);
    }
    // `declare const module: any` binds nothing when the code runs.
    let mut declares_them = false;
    let python = match language {
        Language::Python => python_names(root, source),
        _ => PythonNames::default(),
    };
    let has_builtins = python.has_builtins;
    if language == Language::TypeScript {
        let mut cursor = root.walk();
        found.script = !(root.named_children(&mut cursor))
            .any(|s| matches!(s.kind(), "import_statement" | "export_statement"));
    }
    // The names that patterns take out of computed loads, with the places of those loads.
    let mut taken: BTreeMap<&[u8], Vec<Position>> = BTreeMap::new();
    // The paths that a loader is given, which its own rule follows.
    let mut loaded_paths = BTreeSet::new();
    // The imports inside functions, by function, and the functions that take their `locals()`.
    let mut in_functions: BTreeMap<usize, Vec<Position>> = BTreeMap::new();
    let mut take_locals = BTreeSet::new();
    // Where the outermost function or class around the node ends. The nodes come in source order.
    let mut in_scope_to = 0;
    // The same for what gives TypeScript's `this` a meaning of its own. An arrow function does not.
    let mut this_bound_to = 0;
    each_node(root, |here| {
        let node = here.node;
        let at_top = node.start_byte() >= in_scope_to;
        if at_top
            && matches!(
                node.kind(),
                "function_definition" | "class_definition" | "lambda"
            )
        {
            in_scope_to = node.end_byte();
        }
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
        match loaded(here, language, source, &python, at_top) {
            Some(Load::Written(text, path)) => {
                if language == Language::Python && gives_a_loading_module(here, source, &text) {
                    found.computed_loads.push(position(node));
                }
                let at = position(path);
                loaded_paths.insert(at);
                if is_kept_whole(here, language, source, has_builtins) {
                    found.whole.insert(at);
                    if language == Language::Python && returns_another(node, &text, source) {
                        found.computed_loads.push(position(node));
                    }
                }
                found.required.push(Token { text, at });
            }
            Some(Load::Computed) if is_kept_whole(here, language, source, has_builtins) => {
                found.computed_loads.push(position(node));
            }
            // `const { sub } = require(x)` takes out a name that may be a module again.
            Some(Load::Computed) if language == Language::TypeScript => {
                for name in taken_out_of(here, source) {
                    taken.entry(name).or_default().push(position(node));
                }
            }
            // What gives any module counts, however it is used.
            Some(Load::Loader) => found.computed_loads.push(position(node)),
            // `globals()` gives the module's own names, as `sys.modules[__name__]` does.
            Some(Load::Own(at)) => {
                let at = position(at);
                if gives_own_names(here, source, has_builtins) {
                    found.whole.insert(at);
                }
                found.required.push(Token {
                    text: "__name__".to_owned(),
                    at,
                });
            }
            _ => {}
        }
        // A function that gets the path of a module may hand the module on, as `vi.importActual`
        // and `jest.requireActual` do (ZEXP-115).
        if language == Language::TypeScript
            && let Some(text) = path_in_a_call(here, source)
        {
            let at = position(node);
            found.whole.insert(at);
            found.required.push(Token { text, at });
        }
        if language == Language::Python {
            let around = || {
                here.above.iter().rev().find(|n| {
                    matches!(
                        n.kind(),
                        "function_definition" | "class_definition" | "lambda"
                    )
                })
            };
            if matches!(node.kind(), "import_statement" | "import_from_statement")
                && let Some(around) = around()
            {
                let mut names = Vec::new();
                each_node(node, |name| {
                    if name.node.kind() == "identifier" {
                        names.push(position(name.node));
                    }
                    true
                });
                if around.kind() == "class_definition" {
                    found.held_imports.extend(names);
                } else if !imports_a_global(here, source, &python.globals) {
                    in_functions.entry(around.id()).or_default().extend(names);
                }
            }
            let takes_locals = !at_top
                && node.kind() == "call"
                && node
                    .child_by_field_name("function")
                    .is_some_and(|f| matches!(&source[f.byte_range()], b"locals" | b"vars"))
                && node
                    .child_by_field_name("arguments")
                    .is_some_and(|a| a.named_child_count() == 0)
                && gives_own_names(here, source, python.has_builtins);
            if takes_locals && let Some(around) = around() {
                take_locals.insert(around.id());
            }
        }
        // A list of settings names a module in full, for a framework to load (ZEXP-115).
        if language == Language::Python
            && node.kind() == "string"
            && !loaded_paths.contains(&position(node))
            && let Some(text) = written(node, source)
            && is_dotted_name(&text)
        {
            let at = position(node);
            found.whole.insert(at);
            found.required.push(Token { text, at });
        }
        if node.start_byte() >= this_bound_to && binds_this(here) {
            this_bound_to = node.end_byte();
        }
        // Not so for a node that is itself what binds, as in `x = this` in a class.
        let at_top_of_this = node.start_byte() >= this_bound_to;
        // At the top of a script `this` is the global object too.
        let is_the_globals = match node.kind() {
            "identifier" | "shorthand_property_identifier" => {
                may_be_global_object(&source[node.byte_range()])
            }
            "this" => found.script && at_top_of_this,
            _ => false,
        };
        if language == Language::TypeScript
            && is_the_globals
            && takes_from_the_globals(here, source)
        {
            found.globals_reads.push(position(node));
        }
        if language == Language::TypeScript {
            found.erased.extend(erased(node));
            declares_them |= node.kind() == "ambient_declaration";
            // At the top of a CommonJS module `this` is what it exports.
            let is_exports = node.kind() == "this" && !found.script && at_top_of_this;
            if let Some(of_any) = gives_the_exports(here, source, is_exports) {
                let name = short_text(node, source).to_owned();
                own_names.insert(position(node), OwnNames { name, of_any });
            }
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
            && !(has_builtins && is_reflected(here, source))
        {
            found.whole.insert(position(node));
        }
        !is_import
    });
    for (function, names) in in_functions {
        if take_locals.contains(&function) {
            found.held_imports.extend(names.iter().copied());
        }
        found.local_imports.extend(names);
    }
    found
        .local_imports
        .retain(|at| !found.held_imports.contains(at));
    if !taken.is_empty() {
        count_loads_passed_on(root, source, has_builtins, taken, &mut found);
    }
    if language == Language::TypeScript {
        count_an_escaped_file(root, source, &mut found);
    }
    found.whole_paths = written_paths(root, &found.whole, source);
    if declares_them {
        for (at, own) in std::mem::take(&mut own_names) {
            own.count(at, &mut found);
        }
    }
    (found, imported, own_names)
}

/// A place that gives the names of a module without a load.
pub(crate) struct OwnNames {
    /// The name that stands there. If the file binds it, it is something else.
    pub(crate) name: String,
    /// Whether the module may be another one than this file.
    of_any: bool,
}

impl OwnNames {
    pub(crate) fn count(&self, at: Position, found: &mut ModuleUses) {
        if self.of_any {
            found.computed_loads.push(at);
            return;
        }
        found.whole.insert(at);
        // An empty path is the file itself.
        found.required.push(Token {
            text: String::new(),
            at,
        });
    }
}

/// The relative path that stands here as an argument of a call which is no load itself.
fn path_in_a_call(here: At, source: &[u8]) -> Option<String> {
    let text = written(here.node, source)?;
    let is_relative =
        text.starts_with("./") || text.starts_with("../") || matches!(&*text, "." | "..");
    (is_relative && is_given_to_another_call(here, source)).then_some(text)
}

/// Whether the string is an argument of a call or `new` which is no load itself, and so may load
/// what the string names.
fn is_given_to_another_call(here: At, source: &[u8]) -> bool {
    let Some(list) = here.parent().filter(|p| p.node.kind() == "arguments") else {
        return false;
    };
    let Some(call) = list.parent() else {
        return false;
    };
    let call = call.node;
    let Some(function) = call
        .child_by_field_name("function")
        .or_else(|| call.child_by_field_name("constructor"))
    else {
        return false;
    };
    // `require.resolve` gives the path of a file, and `new URL` its address. What loads such a
    // path does so by a computed name.
    let is_other = !matches!(
        &source[function.byte_range()],
        b"require" | b"import" | b"require.resolve" | b"URL"
    );
    is_other && !is_mock_without_the_module(list.node, &source[function.byte_range()], source)
}

/// How many bytes at the start of a text spell a dot, as `.` or an escape for it does.
fn dot(text: &[u8]) -> Option<usize> {
    let is_dot = |digits: &[u8], radix| {
        let digits = std::str::from_utf8(digits).ok();
        digits.and_then(|d| u32::from_str_radix(d, radix).ok()) == Some(u32::from(b'.'))
    };
    match text {
        [b'.', ..] => Some(1),
        [b'\\', b'.', ..] => Some(2),
        [b'\\', b'x', a, b, ..] => is_dot(&[*a, *b], 16).then_some(4),
        [b'\\', b'u', b'{', rest @ ..] => {
            let end = rest.iter().position(|b| *b == b'}')?;
            is_dot(&rest[..end], 16).then_some(end + 4)
        }
        [b'\\', b'u', rest @ ..] => is_dot(rest.get(..4)?, 16).then_some(6),
        [b'\\', rest @ ..] => {
            let digits = rest.iter().take(3).take_while(|b| matches!(b, b'0'..=b'7'));
            let end = digits.count();
            is_dot(&rest[..end], 8).then_some(end + 1)
        }
        _ => None,
    }
}

/// Whether the string, with its quotes, may be a relative path: `.`, `..`, or what starts with
/// `./` or `../`, also with an escape for one of these signs.
fn may_be_a_relative_path(quoted: &[u8]) -> bool {
    let text = quoted.get(1..).unwrap_or_default();
    // A line that goes on writes nothing.
    if matches!(text, [b'\\', b'\n' | b'\r' | 0xE2, ..]) {
        return true;
    }
    let Some(first) = dot(text) else {
        return false;
    };
    let text = &text[first..];
    let text = &text[dot(text).unwrap_or(0)..];
    matches!(text.first(), Some(b'/' | b'\\' | b'"' | b'\'' | b'`'))
}

/// Whether the call replaces a module in a test and nothing in it can get the module: there is
/// no factory, or one that takes no argument and does not read `arguments`. A call of
/// `importActual` in the factory counts on its own path.
fn is_mock_without_the_module(arguments: Node, function: &[u8], source: &[u8]) -> bool {
    let is_mock = matches!(
        function,
        b"vi.mock" | b"vi.doMock" | b"vi.unmock" | b"vi.doUnmock"
    ) || matches!(
        function,
        b"jest.mock" | b"jest.doMock" | b"jest.unmock" | b"jest.dontMock"
    );
    let mut cursor = arguments.walk();
    let mut listed = arguments.named_children(&mut cursor);
    let factory = listed.by_ref().filter(|a| a.kind() != "comment").nth(1);
    is_mock
        && factory.is_none_or(|f| {
            f.kind() == "object"
                || f.child_by_field_name("parameters")
                    .is_some_and(|p| p.named_child_count() == 0)
                    && !reads_its_arguments(f, source)
        })
}

/// The name `b` of `a.b`.
fn member_of(node: Node) -> Option<Node> {
    match node.kind() {
        "attribute" => node.child_by_field_name("attribute"),
        "member_expression" | "nested_identifier" => node.child_by_field_name("property"),
        _ => None,
    }
}

/// How many names of `a.b.c` are looked at.
const PARTS: usize = 16;

/// The names at these places, each with the names that it is read from. One that is read from
/// something else than a name, or from very many, starts with a dot.
fn written_paths(root: Node, places: &BTreeSet<Position>, source: &[u8]) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    if places.is_empty() {
        return paths;
    }
    let text = |node: Node| String::from_utf8_lossy(&source[node.byte_range()]).into_owned();
    // The place of a load is its string, and what it gives has no name yet.
    let is_name = |node: Node| node.child_count() == 0 && node.kind().contains("identifier");
    each_node(root, |here| {
        let node = here.node;
        if !is_name(node) || !places.contains(&position(node)) {
            return true;
        }
        let parent = here.parent().map(|parent| parent.node);
        // `namespace inner {}` gives a name to something and uses nothing.
        let declares = |parent: Node| {
            (parent.kind().ends_with("_declaration") || parent.kind() == "internal_module")
                && parent.child_by_field_name("name").map(|n| n.id()) == Some(node.id())
        };
        if parent.is_some_and(declares) {
            return true;
        }
        let mut path = text(node);
        let parent = parent.filter(|parent| member_of(*parent).map(|n| n.id()) == Some(node.id()));
        let mut object = parent.and_then(|parent| parent.child_by_field_name("object"));
        for part in 0.. {
            let Some(of) = object else { break };
            let member = if is_name(of) { Some(of) } else { member_of(of) };
            let Some(member) = member.filter(|_| part < PARTS) else {
                path.insert(0, '.');
                break;
            };
            path = format!("{}.{path}", text(member));
            object = of.child_by_field_name("object");
        }
        paths.insert(path);
        true
    });
    paths
}

/// Whether `__import__` returns another module than the path that is written for it:
/// `__import__("a.b")` returns `a`, and a level or a `fromlist` gives yet another.
fn returns_another(call: Node, path: &str, source: &[u8]) -> bool {
    let function = call.child_by_field_name("function");
    let arguments = call.child_by_field_name("arguments");
    function.is_some_and(|f| is_builtin_import(&source[f.byte_range()]))
        && (path.contains('.') || arguments.is_some_and(|a| a.named_child_count() > 1))
}

/// The methods that load whatever a string or a file names to them.
fn loads_by_a_name(method: &str) -> bool {
    matches!(
        method,
        "loadTestsFromName" | "loadTestsFromNames" | "fileConfig"
    )
}

/// `__import__`, also as a member: of `builtins`, `__builtins__` or what else holds them.
fn is_builtin_import(name: &[u8]) -> bool {
    name == b"__import__" || name.ends_with(b".__import__")
}

fn is_python_loader(name: &[u8]) -> bool {
    matches!(name, b"import_module" | b"importlib.import_module")
        // `mid.importlib` is the module that another file imports.
        || name.ends_with(b".importlib.import_module")
        || is_builtin_import(name)
}

/// Whether the name is `last`, or ends with it after a dot.
fn is_named(name: &[u8], last: &[u8]) -> bool {
    name.strip_suffix(last)
        .is_some_and(|before| before.is_empty() || before.ends_with(b"."))
}

/// `a.b.c`: names with dots between them.
fn is_dotted_name(text: &str) -> bool {
    let is_name =
        |part: &str| !part.is_empty() && part.chars().all(|c| c == '_' || c.is_alphanumeric());
    text.contains('.') && text.split('.').all(is_name)
}

/// Whether `this` inside the node is another object than the one outside it. A class is not as a
/// whole: what it extends, its decorators and its computed keys have the `this` around it. So have
/// those of a method.
fn binds_this(here: At) -> bool {
    match here.node.kind() {
        "function_declaration"
        | "function_expression"
        | "generator_function"
        | "generator_function_declaration"
        | "class_static_block" => true,
        _ => here.parent().is_some_and(|parent| {
            let is = |field: &str| parent.node.child_by_field_name(field) == Some(here.node);
            match parent.node.kind() {
                "method_definition" => is("body"),
                // Not the decorator of a parameter, which is run with the class.
                "required_parameter" | "optional_parameter" => {
                    let list = parent.parent();
                    let of = list.and_then(|list| list.parent());
                    (is("pattern") || is("value"))
                        && of.is_some_and(|of| of.node.kind() == "method_definition")
                }
                "public_field_definition" => is("value"),
                _ => false,
            }
        }),
    }
}

/// The names that a pattern takes out of what the load gives, if it stands before one.
fn taken_out_of<'s>(load: At, source: &'s [u8]) -> Vec<&'s [u8]> {
    let mut value = load;
    let pattern = loop {
        let Some(parent) = value.parent() else {
            return Vec::new();
        };
        let is = |field: &str| parent.node.child_by_field_name(field) == Some(value.node);
        match parent.node.kind() {
            "await_expression"
            | "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression"
            | "type_assertion" => {}
            "member_expression" | "subscript_expression" if is("object") => {}
            "variable_declarator" if is("value") => {
                break parent.node.child_by_field_name("name");
            }
            "assignment_expression" if is("right") => {
                break parent.node.child_by_field_name("left");
            }
            _ => return Vec::new(),
        }
        value = parent;
    };
    let mut names = Vec::new();
    if let Some(pattern) =
        pattern.filter(|p| matches!(p.kind(), "object_pattern" | "array_pattern"))
    {
        each_node(pattern, |name| {
            if name.node.kind() == "shorthand_property_identifier_pattern"
                || name.node.kind() == "identifier" && is_bound_here(name)
            {
                names.push(&source[name.node.byte_range()]);
            }
            true
        });
    }
    names
}

/// Whether the identifier is what a declaration or a pattern binds.
fn is_bound_here(name: At) -> bool {
    let Some(parent) = name.parent() else {
        return false;
    };
    let is = |field: &str| parent.node.child_by_field_name(field) == Some(name.node);
    match parent.node.kind() {
        "array_pattern" | "rest_pattern" => true,
        "pair_pattern" => is("value"),
        "assignment_pattern" | "object_assignment_pattern" => is("left"),
        "variable_declarator" => is("name"),
        _ => false,
    }
}

/// Whether the name is what a call, a `new` or a JSX element runs.
fn is_called(name: At) -> bool {
    let value = without_brackets(name);
    value.parent().is_some_and(|parent| {
        let field = match parent.node.kind() {
            "call_expression" => "function",
            "new_expression" => "constructor",
            "jsx_opening_element" | "jsx_closing_element" | "jsx_self_closing_element" => "name",
            _ => return false,
        };
        parent.node.child_by_field_name(field) == Some(value.node)
    })
}

/// Counts a load of which a name that was taken out of it is used other than to call it or to
/// read a member of it. Every use of the name in the file counts, whichever binding it is of.
fn count_loads_passed_on(
    root: Node,
    source: &[u8],
    has_builtins: bool,
    mut taken: BTreeMap<&[u8], Vec<Position>>,
    found: &mut ModuleUses,
) {
    let mut counted = BTreeSet::new();
    each_node(root, |here| {
        let kind = here.node.kind();
        let is_use =
            kind == "shorthand_property_identifier" || kind == "identifier" && !is_bound_here(here);
        let name = &source[here.node.byte_range()];
        if is_use
            && taken.contains_key(name)
            && !is_called(here)
            && is_kept_whole(here, Language::TypeScript, source, has_builtins)
        {
            counted.extend(taken.remove(name).unwrap_or_default());
        }
        true
    });
    counted.retain(|at| !found.computed_loads.contains(at));
    found.computed_loads.extend(counted);
}

/// The names of the object whose members the functions of a script are.
pub(crate) fn is_global_object(name: &[u8]) -> bool {
    matches!(name, b"globalThis" | b"window" | b"self" | b"global")
}

/// [`is_global_object`], or a name under which a window also has itself (`frames`) or the window
/// around it (`parent`, `top`) (ZEXP-171). Like `self`, these are names of variables too, and no
/// binding is looked for. So ask this only where one more global object opens an answer: a name
/// that is taken for the object can otherwise class a call through it as outside the project.
pub(crate) fn may_be_global_object(name: &[u8]) -> bool {
    is_global_object(name) || matches!(name, b"frames" | b"parent" | b"top")
}

/// The places in the statement that name something which is gone when the code runs.
fn erased(statement: Node) -> Vec<Position> {
    let mut places = Vec::new();
    let is_type = |node: Node| {
        let mut cursor = node.walk();
        node.children(&mut cursor).any(|c| c.kind() == "type")
    };
    let declares = statement.kind() == "ambient_declaration";
    if !declares && !matches!(statement.kind(), "import_statement" | "export_statement") {
        return places;
    }
    let is_whole = declares || is_type(statement);
    // Without a path or a list of names, the statement exports a declaration of its own.
    let names_others = declares
        || statement.child_by_field_name("source").is_some()
        // A comment can be the first named child before the clause.
        || statement
            .named_children(&mut statement.walk())
            .any(|c| c.kind() == "export_clause");
    if !names_others {
        return places;
    }
    each_node(statement, |here| {
        let node = here.node;
        match node.kind() {
            "import_specifier" | "export_specifier" => {
                let name = node.child_by_field_name("name");
                places.extend(name.filter(|_| is_whole || is_type(node)).map(position));
                false
            }
            "identifier" | "type_identifier" | "string" if is_whole => {
                places.push(position(node));
                false
            }
            // What a function takes or gives is no name of the module.
            "formal_parameters" | "type_annotation" | "class_body" => false,
            _ => true,
        }
    });
    places
}

/// Whether what a CommonJS module exports is used so that a function can be had from it by a name
/// that is not written: `exports[key]`, `run(module.exports)`, `const { exports: all } = module`.
/// `is_exports` says so of a `this`. The answer is whether the module may be another one.
fn gives_the_exports(here: At, source: &[u8], is_exports: bool) -> Option<bool> {
    #[derive(PartialEq)]
    enum Is {
        Exports,
        Module,
        /// `require`. Its other uses have a rule of their own.
        Loader,
    }
    let text = |node: Node| short_text(node, source);
    let mut is = match (here.node.kind(), text(here.node)) {
        ("this", _) if is_exports => Is::Exports,
        ("identifier" | "shorthand_property_identifier", "exports") => Is::Exports,
        ("identifier" | "shorthand_property_identifier", "module") => Is::Module,
        ("identifier", "require") => Is::Loader,
        ("member_expression", "process.mainModule") => Is::Module,
        _ => return None,
    };
    // `require.main` and `module.parent` are other modules, and `module` itself leads to them.
    let mut is_other = is == Is::Loader || here.node.kind() == "member_expression";
    let mut value = here;
    loop {
        let parent = value.parent()?;
        let has = |field: &str| parent.node.child_by_field_name(field) == Some(value.node);
        let member = match parent.node.kind() {
            "member_expression" if has("object") => {
                parent.node.child_by_field_name("property").map(text)
            }
            "subscript_expression" if has("object") => {
                let key = parent.node.child_by_field_name("index");
                let key = key.and_then(|key| written(key, source));
                match (key.as_deref(), &is) {
                    (Some("exports"), _) => Some("exports"),
                    (Some(_), _) => Some(""),
                    // `require[key]` is a loader taken as a value.
                    (None, Is::Loader) => return None,
                    (None, Is::Module) => return Some(true),
                    (None, Is::Exports) => return (!is_written_to(parent)).then_some(is_other),
                }
            }
            // `o[module]` only makes a text of it.
            "subscript_expression" => return None,
            // `module.exports = { run }` says what the file exports and takes nothing.
            _ if is == Is::Exports && is_written_to(value) => return None,
            _ => {
                match goes(parent.node, value.node) {
                    Goes::On => value = parent,
                    Goes::Nowhere => return None,
                    Goes::Away => {
                        return (is != Is::Loader).then_some(is_other || is == Is::Module);
                    }
                }
                continue;
            }
        };
        is = match (is, member) {
            (Is::Module, Some("exports")) => Is::Exports,
            (Is::Module, Some("parent")) | (Is::Loader, Some("main")) => {
                is_other = true;
                Is::Module
            }
            (Is::Module, Some("children")) => return Some(true),
            _ => return None,
        };
        value = parent;
    }
}

/// Whether the member is only set there: `o[key] = f`.
fn is_written_to(member: At) -> bool {
    member.parent().is_some_and(|p| {
        p.node.kind() == "assignment_expression"
            && p.node.child_by_field_name("left") == Some(member.node)
    })
}

/// What becomes of a TypeScript value in the expression or statement around it.
enum Goes {
    /// It is the value of that too.
    On,
    /// It is asked about, or a declaration of the name, and not taken.
    Nowhere,
    Away,
}

fn goes(parent: Node, value: Node) -> Goes {
    let is = |field: &str| parent.child_by_field_name(field) == Some(value);
    let away_unless = |is_nowhere| match is_nowhere {
        true => Goes::Nowhere,
        false => Goes::Away,
    };
    match parent.kind() {
        "parenthesized_expression"
        | "as_expression"
        | "satisfies_expression"
        | "non_null_expression"
        | "type_assertion" => Goes::On,
        // Asked about, and not taken.
        "unary_expression" | "expression_statement" => Goes::Nowhere,
        "binary_expression" => {
            let operator = parent.child_by_field_name("operator");
            match operator.map(|o| o.kind()) {
                Some("===" | "==" | "!==" | "!=" | "instanceof" | "in") => Goes::Nowhere,
                // The left of `&&` is only tested. The rest goes on to what is around.
                Some("&&") if is("left") => Goes::Nowhere,
                Some("&&" | "||" | "??") => Goes::On,
                _ => Goes::Away,
            }
        }
        "if_statement" | "while_statement" | "do_statement" | "ternary_expression" => {
            away_unless(is("condition"))
        }
        // A declaration of the same name.
        "variable_declarator" => away_unless(is("name")),
        "required_parameter" | "optional_parameter" => away_unless(is("pattern")),
        "arrow_function" => away_unless(is("parameter")),
        _ => Goes::Away,
    }
}

/// Whether the global object is used so that a function of a script can be had from it by a name
/// that is not written: the object itself is kept or handed on, or a member is taken by a key.
fn takes_from_the_globals(here: At, source: &[u8]) -> bool {
    let mut value = here;
    loop {
        let Some(parent) = value.parent() else {
            return false;
        };
        let is = |field: &str| parent.node.child_by_field_name(field) == Some(value.node);
        match parent.node.kind() {
            "member_expression" if is("object") => {
                // `window.window` is the object again.
                let member = parent.node.child_by_field_name("property");
                if !member.is_some_and(|m| may_be_global_object(&source[m.byte_range()])) {
                    return false;
                }
                value = parent;
            }
            "subscript_expression" if is("object") => {
                let key = parent.node.child_by_field_name("index");
                match key.and_then(|key| written(key, source)) {
                    Some(key) if may_be_global_object(key.as_bytes()) => value = parent,
                    Some(_) => return false,
                    // Setting a member takes nothing.
                    None => return !is_written_to(parent),
                }
            }
            _ => match goes(parent.node, value.node) {
                Goes::On => value = parent,
                Goes::Nowhere => return false,
                Goes::Away => return true,
            },
        }
    }
}

/// Whether a `function` reads its own `arguments`, which an arrow function has not.
fn reads_its_arguments(function: Node, source: &[u8]) -> bool {
    if function.kind() == "arrow_function" {
        return false;
    }
    let mut found = false;
    each_node(function, |here| {
        let node = here.node;
        found |= node.kind() == "identifier" && &source[node.byte_range()] == b"arguments";
        let has_its_own = matches!(
            node.kind(),
            "function_expression" | "function_declaration" | "method_definition"
        );
        !found && (node == function || !has_its_own)
    });
    found
}

/// Nothing here decodes an escape, wherever it stands. So in a TypeScript file whose text has one
/// that could spell a name or a path, all that it imports and loads is passed on, and so are its
/// own names.
fn count_an_escaped_file(root: Node, source: &[u8], found: &mut ModuleUses) {
    // Where a backslash says nothing of a name, and the strings, where some do not.
    let (mut skipped, mut strings, mut paths) = (Vec::new(), Vec::new(), Vec::new());
    each_node(root, |here| {
        let node = here.node;
        match node.kind() {
            "comment" | "html_comment" | "regex" => skipped.push(node.byte_range()),
            // In a string that is only a value, as a colour code is.
            "escape_sequence" if here.parent().is_some_and(|s| !may_name(s, source)) => {
                skipped.push(node.byte_range());
            }
            "string" | "template_string" => {
                strings.push(node.byte_range());
                // Where an import or a re-export takes from, and a path with an escape that
                // another call gets. A load is taken up below.
                let parent = here.parent().map(|p| p.node);
                let is_source = parent.and_then(|p| p.child_by_field_name("source")) == Some(node);
                let text = &source[node.byte_range()];
                let is_path = text.contains(&b'\\')
                    && may_be_a_relative_path(text)
                    && is_given_to_another_call(here, source)
                    && (here.parent().and_then(At::parent))
                        .is_none_or(|call| loader(call.node, source).is_none());
                if is_source || is_path {
                    paths.push(node);
                }
            }
            "call_expression" => paths.extend(loaded_by(node, source)),
            _ => {}
        }
        true
    });
    if !may_spell_by_escape(source, &skipped, &strings) {
        return;
    }
    for path in paths {
        match written(path, source) {
            Some(text) => found.required.push(Token {
                text,
                at: position(path),
            }),
            // Which module it is cannot be told.
            None => found.computed_loads.push(position(path)),
        }
    }
    // A script's function may be called by such a name with no import. Where is not told, so it is
    // the start of the file.
    found.globals_reads.push(Position { line: 1, column: 1 });
    // The empty path is the file itself. It stands in column 0, where no name or string starts:
    // an edge at the place of one would account for it.
    found.required.push(Token {
        text: String::new(),
        at: Position { line: 1, column: 0 },
    });
    let places = found.required.iter().map(|path| path.at);
    found.whole.extend(places);
}

/// Whether the file has an escape that could spell a part of a name or of a path. The everyday
/// ones of strings cannot. Both lists of ranges are in the order of their starts.
fn may_spell_by_escape(source: &[u8], skipped: &[Range<usize>], strings: &[Range<usize>]) -> bool {
    // How far the ranges that have started by here reach.
    let reach = |ranges: &[Range<usize>], next: &mut usize, to: &mut usize, at: usize| {
        while let Some(range) = ranges.get(*next).filter(|r| r.start <= at) {
            *to = (*to).max(range.end);
            *next += 1;
        }
        at < *to
    };
    let (mut skip, mut skip_to, mut string, mut string_to) = (0, 0, 0, 0);
    let mut at = 0;
    while at < source.len() {
        if source[at] != b'\\' || reach(skipped, &mut skip, &mut skip_to, at) {
            at += 1;
            continue;
        }
        let everyday = match source.get(at + 1) {
            Some(b'n' | b'r' | b't' | b'\\' | b'"' | b'\'' | b'`' | b'$') => true,
            // `\154` is a letter.
            Some(b'0') => !source.get(at + 2).is_some_and(u8::is_ascii_digit),
            _ => false,
        };
        if !(everyday && reach(strings, &mut string, &mut string_to, at)) {
            return true;
        }
        at += 2;
    }
    false
}

/// Whether the string can be what something is called or where it is taken from: the name in an
/// import or an export, a key of any kind, or the argument of a loader.
fn may_name(string: At, source: &[u8]) -> bool {
    let Some(parent) = string.parent() else {
        return true;
    };
    let (node, outer) = (string.node, parent.node);
    let is_part_of_a_name = matches!(
        outer.kind(),
        "import_specifier"
            | "export_specifier"
            | "namespace_export"
            | "computed_property_name"
            | "enum_body"
    );
    let is_field = |field: &str| outer.child_by_field_name(field) == Some(node);
    if is_part_of_a_name || ["key", "name", "index", "source"].into_iter().any(is_field) {
        return true;
    }
    // Any other call that gets the path of a module may load it, as `path_in_a_call` has it.
    if may_be_a_relative_path(&source[node.byte_range()])
        && is_given_to_another_call(string, source)
    {
        return true;
    }
    // Also in a list of them.
    let arguments = match outer.kind() {
        "array" => parent.parent(),
        _ => Some(parent),
    };
    let call = arguments.filter(|a| a.node.kind() == "arguments");
    call.and_then(|a| a.parent())
        .is_some_and(|call| loader(call.node, source).is_some())
}

/// What a call loads by, if it is a load: `require`, `import()`, or a test tool's way to a module.
fn loader<'t>(call: Node<'t>, source: &[u8]) -> Option<Node<'t>> {
    let function = call.child_by_field_name("function")?;
    let member = function.child_by_field_name("property");
    let name = &source[member.unwrap_or(function).byte_range()];
    let loads = function.kind() == "import"
        || name == b"require"
        || &source[function.byte_range()] == b"require.resolve"
        || member.is_some()
            && matches!(
                name,
                b"importActual"
                    | b"importMock"
                    | b"requireActual"
                    | b"requireMock"
                    | b"mock"
                    | b"doMock"
                    | b"unmock"
                    | b"unstable_mockModule"
                    | b"glob"
            );
    loads.then_some(function)
}

/// The first argument of a load.
fn loaded_by<'t>(call: Node<'t>, source: &[u8]) -> Option<Node<'t>> {
    loader(call, source)?;
    call.child_by_field_name("arguments")?.named_child(0)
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

type Bound<'s> = BTreeMap<&'s [u8], BTreeSet<String>>;

/// What the scan of a Python file has to know beforehand.
#[derive(Default)]
struct PythonNames<'s> {
    /// Whether `getattr` and `hasattr` are Python's own: the file only ever calls them.
    has_builtins: bool,
    /// What `sys.modules` is called here.
    tables: Vec<String>,
    /// The names of the `global` statements.
    globals: BTreeSet<&'s [u8]>,
    /// Which of `sys` and `importlib` the file imports under these names.
    loaders: BTreeSet<&'s [u8]>,
    /// What each name stands for that an import binds to a module that can load code, or to a
    /// part of one. A file may bind one name twice, in two functions.
    bound: Bound<'s>,
    /// The names that the file reads or declares outside of its imports.
    used: BTreeSet<&'s [u8]>,
    /// The names that the file binds, also or only, to what is not from `pickle`.
    otherwise: BTreeSet<&'s [u8]>,
    /// Whether a `*` import may bind any name to what is not from `pickle`.
    other_star: bool,
}

fn python_names<'s>(root: Node, source: &'s [u8]) -> PythonNames<'s> {
    let mut found = PythonNames {
        has_builtins: true,
        tables: vec!["sys.modules".to_owned()],
        globals: BTreeSet::new(),
        loaders: BTreeSet::new(),
        // Known by this name wherever it comes from, also through a file of the project.
        bound: BTreeMap::from([(
            BACKPORT.as_bytes(),
            BTreeSet::from(["importlib.metadata".to_owned()]),
        )]),
        used: BTreeSet::new(),
        otherwise: BTreeSet::new(),
        other_star: false,
    };
    each_node(root, |here| {
        let node = here.node;
        let text = |n: Node| &source[n.byte_range()];
        let mut cursor = node.walk();
        match node.kind() {
            "identifier" => {
                if matches!(text(node), b"getattr" | b"hasattr") {
                    found.has_builtins &= here.parent().is_some_and(|p| {
                        p.node.kind() == "call"
                            && p.node.child_by_field_name("function") == Some(node)
                    });
                }
                // The name after a dot, or before the `=` of an argument, is not this file's.
                let is_of_the_file = here.parent().is_none_or(|p| match p.node.kind() {
                    "dotted_name" | "aliased_import" => false,
                    "attribute" => p.node.child_by_field_name("object") == Some(node),
                    "keyword_argument" => p.node.child_by_field_name("name") != Some(node),
                    _ => true,
                });
                if is_of_the_file {
                    found.used.insert(text(node));
                }
                if (is_of_the_file && may_rebind(here, source)) || is_in_a_pattern(here) {
                    found.otherwise.insert(text(node));
                }
            }
            "import_statement" => {
                for name in node.children_by_field_name("name", &mut cursor) {
                    let first = text(name).split(|c| *c == b'.').next();
                    if name.kind() == "dotted_name"
                        && let Some(first @ (b"sys" | b"importlib")) = first
                    {
                        found.loaders.insert(first);
                    }
                    bind_a_loading_name(name, None, source, &mut found.bound);
                    note_another_binding(name, None, source, &mut found.otherwise);
                }
            }
            "global_statement" => {
                let listed = node.named_children(&mut cursor);
                found.globals.extend(listed.map(text));
            }
            "import_from_statement" => {
                let of_sys = node.child_by_field_name("module_name");
                for name in node.children_by_field_name("name", &mut cursor) {
                    bind_a_loading_name(name, of_sys, source, &mut found.bound);
                    note_another_binding(name, of_sys, source, &mut found.otherwise);
                }
                let mut all = node.walk();
                found.other_star |= (node.children(&mut all))
                    .any(|c| c.kind() == "wildcard_import")
                    && !of_sys.is_some_and(|m| matches!(text(m), b"pickle" | b"_pickle"));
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
        "comparison_operator" => !is_asked_about(node, parent_node),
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
/// from or called counts.
fn is_reflected(name: At, source: &[u8]) -> bool {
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
                // What is read from the member has to be used up too.
                !is_of_the_whole
                    && (is_dunder
                        || is_called
                        || is_only_read_from(outer, Language::Python, source)
                            && is_done_with(outer, false, source, true))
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
pub(crate) struct At<'a, 't> {
    pub(crate) node: Node<'t>,
    above: &'a [Node<'t>],
}

impl At<'_, '_> {
    pub(crate) fn parent(self) -> Option<Self> {
        #[cfg(test)]
        crate::closed::step();
        let (&node, above) = self.above.split_last()?;
        Some(At { node, above })
    }

    /// The nodes around it, from the outermost.
    pub(crate) fn around(&self) -> impl ExactSizeIterator<Item = &Node<'_>> {
        self.above.iter()
    }
}

/// Calls `visit` for `root` and each node below it, in the order of the source. What is below a
/// node for which it says `false` is left out.
pub(crate) fn each_node<'t>(root: Node<'t>, mut visit: impl FnMut(At<'_, 't>) -> bool) {
    let mut cursor = root.walk();
    let mut above = Vec::new();
    loop {
        let node = cursor.node();
        let here = At {
            node,
            above: &above,
        };
        #[cfg(test)]
        crate::closed::step();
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

pub(crate) fn position(node: Node) -> Position {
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

/// Longer than each name and chain of names that is looked for here.
const LONGEST: usize = 64;

/// The text of a node, or nothing for a long one. What is called can be a chain as long as the
/// file, and reading it at each link takes time that grows with the square of its length.
fn short_text<'s>(node: Node, source: &'s [u8]) -> &'s str {
    let range = node.byte_range();
    if range.len() > LONGEST {
        return "";
    }
    #[cfg(test)]
    tests::READ.with(|read| read.set(read.get() + range.len()));
    std::str::from_utf8(&source[range]).unwrap_or_default()
}

/// The modules of the standard library that can load code (ZEXP-132).
const LOADING: [&str; 10] = [
    "importlib",
    "runpy",
    "pkgutil",
    "zipimport",
    "imp",
    "pydoc",
    // Saved data names what it holds by its path, and unpickling imports that.
    "pickle",
    "_pickle",
    "shelve",
    // What a connection receives may come from another program, and is unpickled.
    "multiprocessing",
];

fn is_loading(name: &str) -> bool {
    LOADING.contains(&name.split('.').next().unwrap_or_default())
}

/// The package that gives `importlib.metadata` to older versions, under this name.
const BACKPORT: &str = "importlib_metadata";

/// `name`, with the backport written as what it gives.
fn without_backport(name: &str) -> String {
    match name.strip_prefix(BACKPORT) {
        Some(rest) if rest.is_empty() || rest.starts_with('.') => {
            format!("importlib.metadata{rest}")
        }
        _ => name.to_owned(),
    }
}

/// The name that an import binds and what it stands for, if that is in a module that can load
/// code. `from` is the module of a `from` import.
fn loading_name<'s>(
    name: Node,
    from: Option<Node>,
    source: &'s [u8],
) -> Option<(&'s [u8], String)> {
    let renamed = name.kind() == "aliased_import";
    let (imported, alias) = match renamed {
        true => (
            name.child_by_field_name("name"),
            name.child_by_field_name("alias"),
        ),
        false => (Some(name), None),
    };
    let text = |n: Node| &source[n.byte_range()];
    let imported = std::str::from_utf8(text(imported?)).ok()?;
    let from = from.and_then(|n| std::str::from_utf8(text(n)).ok());
    let from = from.map(without_backport);
    let first = imported.split('.').next().unwrap_or_default();
    let stands_for = match from {
        // `from mid import pkgutil` gives the module that another file imports.
        Some(from) if is_loading(&from) => format!("{from}.{imported}"),
        _ if renamed => without_backport(imported),
        // `import a.b` binds `a`.
        _ => without_backport(first),
    };
    if !is_loading(&stands_for) {
        return None;
    }
    let known_as = match alias {
        Some(alias) => text(alias),
        None => &source[name.start_byte()..name.start_byte() + first.len()],
    };
    Some((known_as, stands_for))
}

fn is_of_pickle(name: &str) -> bool {
    matches!(name.split('.').next(), Some("pickle" | "_pickle"))
}

/// Records the name of an import that binds it to what is not from `pickle`.
fn note_another_binding<'s>(
    name: Node,
    from: Option<Node>,
    source: &'s [u8],
    otherwise: &mut BTreeSet<&'s [u8]>,
) {
    if loading_name(name, from, source).is_some_and(|(_, stands_for)| is_of_pickle(&stands_for)) {
        return;
    }
    let bound = match name.kind() {
        "aliased_import" => name.child_by_field_name("alias"),
        _ => name.named_child(0),
    };
    otherwise.extend(bound.map(|bound| &source[bound.byte_range()]));
}

/// Whether the name is used other than to call it or to read a member of it. By any other use
/// it may get another value: an assignment, a parameter, `setattr`. So may `dumps` and `loads`
/// of the module that it names.
fn may_rebind(here: At, source: &[u8]) -> bool {
    let called = |at: At| {
        at.parent().is_some_and(|p| {
            p.node.kind() == "call" && p.node.child_by_field_name("function") == Some(at.node)
        })
    };
    let Some(parent) = here.parent() else {
        return true;
    };
    if parent.node.kind() != "attribute" {
        return !called(here);
    }
    let member = parent.node.child_by_field_name("attribute");
    member.is_some_and(|m| {
        matches!(
            &source[m.byte_range()],
            b"dumps" | b"loads" | b"__dict__" | b"__setattr__"
        )
    }) && !called(parent)
}

/// Whether the identifier is part of a pattern of `match`, which binds a name that stands alone.
fn is_in_a_pattern(here: At) -> bool {
    here.parent()
        .filter(|p| p.node.kind() == "dotted_name")
        .and_then(At::parent)
        .is_some_and(|above| {
            !matches!(
                above.node.kind(),
                "import_statement"
                    | "import_from_statement"
                    | "future_import_statement"
                    | "aliased_import"
                    | "relative_import"
            )
        })
}

/// What the node names, where nothing but an import from `pickle` can have bound its first name.
fn surely_of_pickle(node: Node, source: &[u8], python: &PythonNames) -> Option<String> {
    let chain = dotted(node, source)?;
    let head = chain.split('.').next()?.as_bytes();
    let meanings = python.bound.get(head)?;
    let sure = meanings.iter().all(|m| is_of_pickle(m))
        && !python.otherwise.contains(head)
        && !python.other_star;
    in_a_loading_module(&chain, &python.bound).filter(|_| sure)
}

/// Records what a name of an import stands for.
fn bind_a_loading_name<'s>(
    name: Node,
    from: Option<Node>,
    source: &'s [u8],
    bound: &mut Bound<'s>,
) {
    if let Some((known_as, stands_for)) = loading_name(name, from, source) {
        bound.entry(known_as).or_default().insert(stands_for);
    }
}

/// `a.b.c` as the names say it, whatever brackets, line breaks and comments stand between them.
fn dotted(mut node: Node, source: &[u8]) -> Option<String> {
    // Reading a chain again at each of its links takes time that grows with the square of it.
    if node.byte_range().len() > 4 * LONGEST {
        return None;
    }
    let mut parts = Vec::new();
    loop {
        match node.kind() {
            "identifier" => break,
            "attribute" => {
                parts.push(short_text(node.child_by_field_name("attribute")?, source));
                node = node.child_by_field_name("object")?;
            }
            "parenthesized_expression" => {
                let mut cursor = node.walk();
                let mut inside = node.named_children(&mut cursor);
                node = inside.find(|n| n.kind() != "comment")?;
            }
            _ => return None,
        }
        if parts.len() > PARTS {
            return None;
        }
    }
    parts.push(short_text(node, source));
    parts.reverse();
    Some(parts.join("."))
}

/// What the node names in a module that can load code.
fn names_a_loading(node: Node, source: &[u8], python: &PythonNames) -> Option<String> {
    match node.kind() {
        // Most nodes are a name that no import binds.
        "identifier" => {
            let name = std::str::from_utf8(&source[node.byte_range()]).ok()?;
            in_a_loading_module(name, &python.bound)
        }
        _ => in_a_loading_module(&dotted(node, source)?, &python.bound),
    }
}

/// What a chain such as `util.find_spec` names in a module that can load code.
fn in_a_loading_module(chain: &str, bound: &Bound) -> Option<String> {
    let (head, rest) = chain.split_at(chain.find('.').unwrap_or(chain.len()));
    if let Some(meanings) = bound.get(head.as_bytes()) {
        let mut all: Vec<String> = meanings.iter().map(|m| format!("{m}{rest}")).collect();
        // Of two meanings the one that loads counts, and of two that load the one that does by a
        // computed name.
        let at = (all.iter().position(|f| !only_looks(f) && !is_by_path(f)))
            .or_else(|| all.iter().position(|f| !only_looks(f)));
        return Some(all.swap_remove(at.unwrap_or(0)));
    }
    // `mid.pkgutil` is the module that another file imports. An attribute `imp` may be anything.
    let another = |at: usize| {
        let after = &chain[at + 1..];
        let name = after.split('.').next().unwrap_or_default();
        let is_one = name != "imp" && LOADING.contains(&name) || name == BACKPORT;
        is_one.then(|| without_backport(after))
    };
    chain.match_indices('.').find_map(|(at, _)| another(at))
}

/// Whether an import takes from such a module a name that the file does not use itself. It is
/// there for another file, and the reader of that one cannot tell what it is. What unpickles is
/// there for it also if the file reads it, where another file can take the name: `p.__name__` here
/// says nothing about `p.loads` there.
fn imports_for_another(node: Node, source: &[u8], python: &PythonNames) -> bool {
    let from = node.child_by_field_name("module_name");
    let mut cursor = node.walk();
    (node.children_by_field_name("name", &mut cursor)).any(|entry| {
        // A module under its own name is known by it in the other file too.
        let another_name = from.is_some() || entry.kind() == "aliased_import";
        let Some((known_as, stands_for)) = loading_name(entry, from, source) else {
            return false;
        };
        let known_there = std::str::from_utf8(known_as)
            .is_ok_and(|name| LOADING.contains(&name) || name == BACKPORT);
        let unpickles = matches!(
            stands_for.split('.').next(),
            Some("pickle" | "_pickle" | "shelve")
        );
        another_name
            && !known_there
            && (!python.used.contains(known_as)
                || unpickles && !is_a_functions_own(node, known_as, source))
            && !only_looks(&stands_for)
            // Their own rules find these by the name alone, or by what is asked of the answer.
            && !is_by_path(&stands_for)
            && stands_for != "importlib.util.find_spec"
    })
}

/// Whether the name that `import` binds is that of a function only, so that no other file can
/// take it. What a class body binds can be had as a member of the class.
fn is_a_functions_own(import: Node, name: &[u8], source: &[u8]) -> bool {
    let mut around = import.parent();
    while let Some(node) = around {
        match node.kind() {
            "class_definition" => return false,
            "function_definition" => return !declares_global(node, name, source),
            _ => around = node.parent(),
        }
    }
    false
}

fn declares_global(function: Node, name: &[u8], source: &[u8]) -> bool {
    let mut left = vec![function];
    while let Some(node) = left.pop() {
        let mut cursor = node.walk();
        if node.kind() == "global_statement" {
            let mut names = node.named_children(&mut cursor);
            if names.any(|n| &source[n.byte_range()] == name) {
                return true;
            }
        } else {
            left.extend(node.named_children(&mut cursor));
        }
    }
    false
}

/// The loaders that go by the path they are given.
fn is_by_path(name: &str) -> bool {
    matches!(
        name,
        "importlib.import_module" | "importlib.__import__" | "importlib.util.module_from_spec"
    )
}

/// Whether the member of such a module only looks, and gives nothing that loads. `reload` runs
/// again a module that whoever calls it holds already.
fn only_looks(name: &str) -> bool {
    let is_in = |module: &str| {
        name.strip_prefix(module)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    // A constant, and what every module says about itself.
    let last = name.rsplit_once('.').map_or("", |(_, last)| last);
    let is_constant = last.contains(|c: char| c.is_ascii_uppercase())
        && !last.contains(|c: char| c.is_ascii_lowercase());
    if is_constant || matches!(last, "__name__" | "__file__" | "__doc__" | "__version__") {
        return true;
    }
    // Of these only what is listed looks. The rest unpickles, or gives what does.
    let pickling = [
        "dump",
        "dumps",
        "Pickler",
        "_dump",
        "_dumps",
        "_Pickler",
        "PickleError",
        "PicklingError",
        "UnpicklingError",
        "PickleBuffer",
    ];
    // A pipe joins two parts of this program. The other side of the rest may be another one.
    let connecting = [
        "Pipe",
        "wait",
        "BufferTooShort",
        "AuthenticationError",
        "answer_challenge",
        "deliver_challenge",
    ];
    for (module, members) in [
        ("pickle", &pickling[..]),
        ("_pickle", &pickling[..]),
        ("shelve", &[]),
        ("multiprocessing.connection", &connecting[..]),
    ] {
        if is_in(module) {
            let member = name.get(module.len() + 1..).unwrap_or_default();
            return members.contains(&member.split('.').next().unwrap_or_default());
        }
    }
    // What a queue, a pipe or a pool gives was put in by this program.
    if is_in("multiprocessing") {
        return name != "multiprocessing";
    }
    // An entry point loads what it names, and whoever has all of the module can ask for one.
    let gives_entry_points = name == "importlib.metadata"
        || name.contains(".entry_points")
        || name.contains(".EntryPoint");
    is_in("importlib.metadata") && !gives_entry_points
        || is_in("importlib.resources")
        || matches!(
            name,
            "importlib.invalidate_caches"
                | "importlib.reload"
                | "importlib.util.resolve_name"
                | "importlib.util.cache_from_source"
                | "importlib.util.source_from_cache"
                | "imp.reload"
                | "pkgutil.iter_modules"
                | "pkgutil.extend_path"
                | "pkgutil.get_data"
                | "pydoc.getdoc"
        )
}

/// Whether the node is an argument of a call of one of `names`, or what such a call runs over.
fn is_asked_by(here: At, source: &[u8], names: &[&[u8]]) -> bool {
    let mut up = here.parent();
    if up.is_some_and(|up| up.node.kind() == "argument_list") {
        up = up.and_then(At::parent);
    }
    up.filter(|up| up.node.kind() == "call")
        .and_then(|call| call.node.child_by_field_name("function"))
        .is_some_and(|f| names.contains(&&source[f.byte_range()]))
}

/// Whether nothing is taken from what stands here but whether there is one, or where it is.
fn is_only_tested(here: At, source: &[u8]) -> bool {
    let Some(parent) = here.parent() else {
        return false;
    };
    let (node, above) = (here.node, parent.node);
    let is = |field: &str| above.child_by_field_name(field) == Some(node);
    let mut cursor = above.walk();
    match above.kind() {
        "expression_statement" | "not_operator" | "assert_statement" => true,
        "comparison_operator" => above
            .named_children(&mut cursor)
            .any(|c| c.kind() == "none"),
        "if_statement" | "elif_clause" | "while_statement" => is("condition"),
        "conditional_expression" => above.named_child(1) == Some(node),
        "boolean_operator" | "parenthesized_expression" => is_only_tested(parent, source),
        "argument_list" => is_asked_by(here, source, &[b"bool"]),
        "generator_expression" => {
            above.named_child(0) == Some(node) && is_asked_by(parent, source, &[b"all", b"any"])
        }
        "attribute" => {
            let member = above.child_by_field_name("attribute");
            is("object")
                && member.is_some_and(|m| {
                    matches!(
                        &source[m.byte_range()],
                        b"origin"
                            | b"name"
                            | b"parent"
                            | b"cached"
                            | b"has_location"
                            | b"submodule_search_locations"
                    )
                })
        }
        _ => false,
    }
}

/// Whether what such a module gives is handed on: used other than to call it, to read a member
/// of it, to name a class or a type, or to ask about a value.
fn is_handed_on(here: At, source: &[u8], python: &PythonNames, full: &str) -> bool {
    // One of several, in brackets or with `|`, is used as all of them are.
    let mut value = here;
    while let Some(up) = value
        .parent()
        .filter(|up| matches!(up.node.kind(), "tuple" | "binary_operator" | "as_pattern"))
    {
        value = up;
    }
    let Some(parent) = value.parent() else {
        return false;
    };
    let above = parent.node;
    match above.kind() {
        "call" if above.child_by_field_name("function") == Some(value.node) => return false,
        "except_clause" | "type" => return false,
        "function_definition" if above.child_by_field_name("name") == Some(value.node) => {
            return false;
        }
        "argument_list" => {
            let call = parent.parent().map(|call| call.node);
            // A subclass of a class that unpickles does so too.
            if call.is_some_and(|c| c.kind() == "class_definition") {
                return matches!(
                    full.rsplit('.').next(),
                    Some(
                        "Unpickler"
                            | "_Unpickler"
                            | "Shelf"
                            | "BsdDbShelf"
                            | "DbfilenameShelf"
                            | "Listener"
                            | "SocketListener"
                    )
                );
            }
            let asks = is_asked_by(value, source, &[b"isinstance", b"issubclass"]);
            if asks && above.named_child(0) != Some(value.node) {
                return false;
            }
        }
        _ => {}
    }
    keeps_a_loader_module(here, source, python)
}

/// Whether a Python node is what a call runs, or what an assignment sets.
fn is_run_or_set(here: At) -> bool {
    here.parent().is_some_and(|parent| {
        let field = match parent.node.kind() {
            "call" => "function",
            "assignment" => "left",
            _ => return false,
        };
        parent.node.child_by_field_name(field) == Some(here.node)
    })
}

/// Whether a load of such a module by its written name, as in `__import__("pkgutil")`, gives
/// more than what only looks.
fn gives_a_loading_module(here: At, source: &[u8], name: &str) -> bool {
    let read = here.parent().and_then(|p| {
        let member = p.node.child_by_field_name("attribute")?;
        std::str::from_utf8(&source[member.byte_range()]).ok()
    });
    let full = match read {
        Some(member) => format!("{name}.{member}"),
        None => name.to_owned(),
    };
    is_loading(name) && !only_looks(&full)
}

/// What the test tools give to load a module, as in `vi.importActual(..)`.
fn is_a_tools_loader(name: &str) -> bool {
    matches!(
        name,
        "importActual" | "importMock" | "requireActual" | "requireMock"
    )
}

/// The module that `node` loads: `require(..)`, `import(..)`, `import x = require(..)`,
/// `importlib.import_module(..)`, `__import__(..)`, `sys.modules`, a loader by itself, or the
/// module's own names.
fn loaded<'t>(
    here: At<'_, 't>,
    language: Language,
    source: &[u8],
    python: &PythonNames,
    at_top: bool,
) -> Option<Load<'t>> {
    let node = here.node;
    let text = |n: Node| short_text(n, source);
    let is_table = |n: Node| {
        // `mid.sys.modules` is the table that another file imports.
        python.tables.iter().any(|table| table == text(n))
            || source[n.byte_range()].ends_with(b".sys.modules")
    };
    // A comment between the brackets is no argument.
    let argument = |at: usize| {
        let arguments = node.child_by_field_name("arguments")?;
        let mut cursor = arguments.walk();
        let mut listed = arguments.named_children(&mut cursor);
        listed.by_ref().filter(|a| a.kind() != "comment").nth(at)
    };
    // A path by what is written for it.
    let load = |path: Node<'t>| match written(path, source) {
        Some(value) => Load::Written(value, path),
        None => Load::Computed,
    };
    match (language, node.kind()) {
        // `export { createRequire } from "module"` brings it like an import. Without a path the
        // name is one of the file, and counts where it stands.
        (Language::TypeScript, "import_statement" | "export_statement")
            if node.kind() == "import_statement"
                || node.child_by_field_name("source").is_some() =>
        {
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
            let loads = imports_a_loader(node, source) || imports_for_another(node, source, python);
            loads.then_some(Load::Loader)
        }
        (Language::TypeScript, "call_expression") => {
            let function = node.child_by_field_name("function")?;
            let loads = function.kind() == "import" || text(function) == "require";
            // A written path counts in any call.
            let by_a_tool = function
                .child_by_field_name("property")
                .is_some_and(|p| is_a_tools_loader(text(p)));
            if by_a_tool && argument(0).is_some_and(|a| written(a, source).is_none()) {
                return Some(Load::Loader);
            }
            argument(0).filter(|_| loads).map(load)
        }
        // `const { importActual } = vi`, also with another name for it.
        (Language::TypeScript, "shorthand_property_identifier_pattern" | "property_identifier")
            if is_a_tools_loader(text(node)) =>
        {
            let is_taken = node.kind() != "property_identifier"
                || here
                    .parent()
                    .is_some_and(|p| p.node.kind() == "pair_pattern");
            is_taken.then_some(Load::Loader)
        }
        (Language::TypeScript, "member_expression")
            if is_a_tools_loader(text(node.child_by_field_name("property")?)) =>
        {
            is_taken_as_value(here, source).then_some(Load::Loader)
        }
        // `module.require`, and what bundlers give to load each file that a pattern matches.
        (Language::TypeScript, "member_expression") => {
            let of = text(node.child_by_field_name("object")?);
            let member = text(node.child_by_field_name("property")?);
            let loads = of == "module" && member == "require"
                || of == "import.meta"
                    && (member.starts_with("glob") || member == "webpackContext");
            loads.then_some(Load::Loader)
        }
        (Language::Python, "call") => {
            let function = node.child_by_field_name("function")?;
            // Without an argument, `vars` and `locals` give the module's names only outside of a
            // function and a class.
            let arguments = node.child_by_field_name("arguments")?;
            let is_own = match text(function) {
                "globals" => true,
                "vars" | "locals" => at_top,
                _ => false,
            };
            if is_own && arguments.named_child_count() == 0 {
                return Some(Load::Own(arguments));
            }
            // What a loader of any kind is asked to load.
            let asked = function.child_by_field_name("attribute").map(text);
            if matches!(asked, Some("load_module" | "exec_module")) {
                return Some(Load::Loader);
            }
            // `unittest` loads what a test is named by, and `logging` what its settings name.
            let method = asked.unwrap_or_else(|| text(function));
            if loads_by_a_name(method) {
                return Some(Load::Loader);
            }
            // `mid.metadata.entry_points()`, where nothing here says what `mid.metadata` is.
            if method == "entry_points" {
                return Some(Load::Loader);
            }
            // A dictionary that is written here names what stands in it, as written names do.
            if method == "dictConfig" && argument(0).is_none_or(|a| a.kind() != "dictionary") {
                return Some(Load::Loader);
            }
            // A call of anything from a module that can load code loads by a computed name, unless
            // it only looks. What goes by the path it is given has its own rules below.
            // A module is not called: `self.pickle(x)` is a method.
            if let Some(full) = names_a_loading(function, source, python)
                && full.contains('.')
                && !is_by_path(&full)
            {
                // What comes out of `pickle.loads(pickle.dumps(x))` was put in right there. Both
                // names have to be those of `pickle`, and nothing may stand between them.
                let is_named = |f: Node, member: &str| {
                    surely_of_pickle(f, source, python)
                        .and_then(|name| name.split_once('.').map(|(_, m)| m == member))
                        .unwrap_or(false)
                };
                // A `loads` that stands for itself could be taken from here by another file.
                let round_trip = function.kind() == "attribute"
                    && is_named(function, "loads")
                    && argument(0)
                        .filter(|a| a.kind() == "call")
                        .and_then(|a| a.child_by_field_name("function"))
                        .is_some_and(|f| is_named(f, "dumps"));
                let looks = round_trip
                    || only_looks(&full)
                    || full.ends_with(".find_spec") && is_only_tested(here, source);
                // What only looks may still be a loader by another rule, as `x.getmodule` is.
                if !looks {
                    return Some(Load::Loader);
                }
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
            if source[function.byte_range()].ends_with(b"module_from_spec") {
                return Some(Load::Computed);
            }
            // `getattr(__builtins__, "__import__")` is the loader itself.
            let names_import = |n: Node| written(n, source).is_some_and(|n| n == "__import__");
            if text(function) == "getattr" && argument(1).is_some_and(names_import) {
                return Some(Load::Loader);
            }
            // It gives the module that a function or a class stands in, whichever that is.
            let named = &source[function.byte_range()];
            if named == b"getmodule" || named.ends_with(b".getmodule") {
                return Some(Load::Computed);
            }
            let loads = is_python_loader(&source[function.byte_range()]);
            let load = argument(0).filter(|_| loads).map(load)?;
            let Load::Written(path, at) = load else {
                return Some(load);
            };
            // `import_module(".plugins", "pkg")` is `pkg.plugins`. Without the second argument,
            // or with the file's own package, the path is relative to the file.
            let package = argument(1)
                .filter(|_| {
                    path.starts_with('.') && !is_builtin_import(&source[function.byte_range()])
                })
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
            // `__builtins__["__import__"]`, where the builtins are a dictionary.
            if !is_target && written(key, source).is_some_and(|key| key == "__import__") {
                return Some(Load::Loader);
            }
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
            if is_python_loader(&source[node.byte_range()])
                || &source[node.byte_range()] == b"inspect.getmodule"
                || is_named(&source[node.byte_range()], b"module_from_spec") =>
        {
            is_taken_as_value(here, source).then_some(Load::Loader)
        }
        // `dist.entry_points`, and a loader's method that is kept: what has them can load.
        (Language::Python, "attribute")
            if node.child_by_field_name("attribute").is_some_and(|a| {
                let name = text(a);
                matches!(
                    name,
                    "entry_points" | "load_module" | "exec_module" | "dictConfig"
                ) || loads_by_a_name(name)
            }) && !is_run_or_set(here) =>
        {
            Some(Load::Loader)
        }
        // `u = importlib.util` or `register(resolve_name)`: whoever has it can load.
        (Language::Python, "identifier" | "attribute")
            if names_a_loading(node, source, python)
                .is_some_and(|f| !only_looks(&f) && is_handed_on(here, source, python, &f)) =>
        {
            Some(Load::Loader)
        }
        // `register(sys)`
        (Language::Python, "identifier") if python.loaders.contains(&source[node.byte_range()]) => {
            keeps_a_loader_module(here, source, python).then_some(Load::Loader)
        }
        // The names of the module that defines a function or runs a frame, whichever that is.
        (Language::Python, "attribute")
            if node
                .child_by_field_name("attribute")
                .is_some_and(|a| matches!(text(a), "__globals__" | "f_globals")) =>
        {
            gives_names_of_any(here, source, python.has_builtins).then_some(Load::Loader)
        }
        (Language::Python, "attribute" | "identifier") if is_table(node) => {
            keeps_the_table(here, source).then_some(Load::Loader)
        }
        _ => None,
    }
}

/// Whether the argument and the string after it are a member for a function that hands on neither
/// the module nor anything that loads: one that asks about it, sets it or replaces it.
fn only_names_a_member(here: At, source: &[u8], python: &PythonNames) -> bool {
    let has_builtins = python.has_builtins;
    let Some(arguments) = here.parent() else {
        return false;
    };
    let first = arguments.node.named_child(0) == Some(here.node);
    let call = arguments.parent().filter(|_| first);
    let Some(function) = call.and_then(|call| call.node.child_by_field_name("function")) else {
        return false;
    };
    let member = here.node.next_named_sibling();
    let Some(member) = member.and_then(|m| written(m, source)) else {
        return false;
    };
    if matches!(&*member, "modules" | "__dict__") {
        return false;
    }
    let function = &source[function.byte_range()];
    match function {
        b"hasattr" | b"setattr" | b"delattr" => has_builtins,
        // What `getattr` gives is the member. A name may stand for two modules, and it is the
        // member that says which of them counts.
        b"getattr" => {
            has_builtins
                && !matches!(&*member, "import_module" | "__import__")
                && (names_a_loading(here.node, source, python).is_none()
                    || dotted(here.node, source)
                        .and_then(|chain| {
                            in_a_loading_module(&format!("{chain}.{member}"), &python.bound)
                        })
                        .is_none_or(|full| only_looks(&full)))
        }
        b"patch.object" => true,
        _ => [&b".patch.object"[..], b".setattr", b".delattr"]
            .iter()
            .any(|end| function.ends_with(end)),
    }
}

/// Whether `sys` or a module that can load code is used other than to read a member of it or to
/// name one of its members next to it, as in `patch.object(sys, "argv", ..)`.
fn keeps_a_loader_module(here: At, source: &[u8], python: &PythonNames) -> bool {
    let Some(parent) = here.parent() else {
        return false;
    };
    let (node, parent) = (here.node, parent.node);
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "attribute" | "parameters" | "lambda_parameters" | "typed_parameter" | "dotted_name"
        | "global_statement" | "nonlocal_statement" => false,
        "argument_list" => !only_names_a_member(here, source, python),
        "keyword_argument" | "default_parameter" | "typed_default_parameter" => !is("name"),
        "assignment" | "for_statement" | "for_in_clause" => !is("left"),
        _ => true,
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
    let starred = (node.children(&mut cursor)).any(|c| c.kind() == "wildcard_import");
    // `from multiprocessing import *` gives neither `Client` nor `Listener`.
    if starred
        && from
            .and_then(|f| std::str::from_utf8(f).ok())
            .is_some_and(|from| is_loading(from) && from != "multiprocessing")
    {
        return true;
    }
    (node.children_by_field_name("name", &mut cursor)).any(|entry| {
        let renamed = entry.kind() == "aliased_import";
        let name = match renamed {
            true => entry.child_by_field_name("name").map(text),
            false => Some(text(entry)),
        };
        match (from, name) {
            (None, Some(b"runpy")) => true,
            (None, Some(b"sys" | b"importlib" | b"importlib.util")) => renamed,
            (Some(b"builtins" | b"importlib"), Some(b"__import__"))
            | (Some(b"importlib"), Some(b"import_module"))
            | (Some(b"importlib.util"), Some(b"module_from_spec"))
            | (Some(b"logging.config"), Some(b"dictConfig" | b"fileConfig"))
            | (Some(b"inspect"), Some(b"getmodule"))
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

/// Whether the comparison only asks whether something is in `node`.
fn is_asked_about(node: Node, comparison: Node) -> bool {
    let count = comparison.child_count();
    let operator = count.checked_sub(2).and_then(|at| comparison.child(at));
    let asks = operator.is_some_and(|o| matches!(o.kind(), "in" | "not in"));
    asks && comparison.child(count.saturating_sub(1)) == Some(node)
}

/// Whether the mapping of a module's own names is used in another way than these, which pass
/// nothing on: as a statement, to set or delete a key, to read one key that is written out, which
/// is recorded as a use of that name, to ask whether a key is in it, and to update it.
fn gives_own_names(here: At, source: &[u8], has_builtins: bool) -> bool {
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
            let key = key.and_then(|k| written(k, source));
            // The key may be a module that the file imports, so what it gives is followed.
            let is_done = key.is_some_and(|k| {
                let is_dunder = k.starts_with("__") && k.ends_with("__");
                let read = At {
                    node: parent,
                    above: &here.above[..here.above.len() - 1],
                };
                is_done_with(read, is_dunder, source, has_builtins)
            });
            !is_target && !is_done
        }
        // `"x" in globals()`
        "comparison_operator" => !is_asked_about(node, parent),
        "attribute" => {
            let taken = parent.child_by_field_name("attribute");
            taken.is_none_or(|t| &source[t.byte_range()] != b"update")
        }
        _ => true,
    }
}

/// Whether the names of a module that is not known are used in another way than `gives_own_names`
/// lists. Reading a written key counts too: nothing records it as a use of that name there.
fn gives_names_of_any(here: At, source: &[u8], has_builtins: bool) -> bool {
    let node = here.node;
    let reads_a_key = here.parent().is_some_and(|p| {
        let is_target = p.parent().is_some_and(|above| {
            above.node.kind() == "delete_statement"
                || above.node.kind() == "assignment"
                    && above.node.child_by_field_name("left") == Some(p.node)
        });
        p.node.kind() == "subscript"
            && p.node.child_by_field_name("value") == Some(node)
            && !is_target
    });
    reads_a_key || gives_own_names(here, source, has_builtins)
}

/// Past the brackets and `await`s around a value.
fn without_brackets<'a, 't>(mut value: At<'a, 't>) -> At<'a, 't> {
    while let Some(parent) = value.parent()
        && matches!(
            parent.node.kind(),
            "await_expression" | "await" | "parenthesized_expression"
        )
    {
        value = parent;
    }
    value
}

/// Whether all that is read from `read`, itself read by a written name, is used up where it is
/// read. A member may be a module again. `is_dunder` says so of the name of `read`.
fn is_done_with(mut read: At, mut is_dunder: bool, source: &[u8], has_builtins: bool) -> bool {
    while let Some(next) = member_read(without_brackets(read), source, has_builtins) {
        (read, is_dunder) = next;
    }
    is_dunder || is_used_up(without_brackets(read))
}

/// What reads a written member of `value`: `value.name`, or in Python `getattr(value, "name")`.
/// Also whether the name has two underscores at each end.
fn member_read<'a, 't>(
    value: At<'a, 't>,
    source: &[u8],
    has_builtins: bool,
) -> Option<(At<'a, 't>, bool)> {
    let is_dunder = |name: &[u8]| name.starts_with(b"__") && name.ends_with(b"__");
    let is_whole = |name: &[u8]| matches!(name, b"__dict__" | b"__getattr__" | b"__getattribute__");
    let parent = value.parent()?;
    let node = parent.node;
    if matches!(node.kind(), "attribute" | "member_expression")
        && node.child_by_field_name("object") == Some(value.node)
    {
        let member = node
            .child_by_field_name("attribute")
            .or_else(|| node.child_by_field_name("property"))?;
        let name = &source[member.byte_range()];
        return (!is_whole(name)).then_some((parent, is_dunder(name)));
    }
    let is_argument = has_builtins && node.kind() == "argument_list";
    let call = parent.parent().filter(|_| is_argument)?;
    let function = call.node.child_by_field_name("function")?;
    if &source[function.byte_range()] != b"getattr" || node.named_child(0) != Some(value.node) {
        return None;
    }
    let name = written(node.named_child(1)?, source)?;
    let name = name.as_bytes();
    (!is_whole(name)).then_some((call, is_dunder(name)))
}

/// Whether nothing keeps what is read here: it is called, stands as a statement, or a pattern
/// takes written names out of it.
fn is_used_up(read: At) -> bool {
    let Some(parent) = read.parent() else {
        return false;
    };
    let is = |field: &str| parent.node.child_by_field_name(field) == Some(read.node);
    match parent.node.kind() {
        "call" | "call_expression" => is("function"),
        "new_expression" => is("constructor"),
        "expression_statement" => true,
        "variable_declarator" => {
            let pattern = parent.node.child_by_field_name("name");
            is("value") && pattern.is_some_and(|p| names_its_members(p, 0))
        }
        _ => false,
    }
}

/// Whether the module that `node` loads is kept as one value.
///
/// A module holds modules, and which one a name gives is not followed from a load. So what is
/// read from it has to be used up where it is read.
fn is_kept_whole(here: At, language: Language, source: &[u8], has_builtins: bool) -> bool {
    let node = here.node;
    // `import x = require(..)` is a name for what it loads.
    if node.kind() == "import_statement" {
        return true;
    }
    let value = without_brackets(here);
    // A statement of its own keeps no value.
    let parent = value.parent();
    if parent.is_some_and(|p| p.node.kind() == "expression_statement") {
        return false;
    }
    // Without `await`, `import(..)` gives a promise: `.then(f)` hands the module to `f`.
    let is_awaited = here.parent().map(|p| p.node).is_some_and(|mut p| {
        let mut above = here.above.iter().rev().skip(1);
        while p.kind() == "parenthesized_expression" {
            let Some(next) = above.next() else { break };
            p = *next;
        }
        p.kind().starts_with("await")
    });
    let is_promise = !is_awaited
        && node
            .child_by_field_name("function")
            .is_some_and(|f| f.kind() == "import");
    let is_read =
        is_only_read_from(value, language, source) || has_builtins && is_reflected(value, source);
    if is_promise || !is_read {
        return true;
    }
    member_read(value, source, has_builtins)
        .is_some_and(|(read, is_dunder)| !is_done_with(read, is_dunder, source, has_builtins))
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::modules;
    use crate::lang::Grammar;

    thread_local! {
        /// How many bytes of source have been read as text.
        pub static READ: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn exp_cov_002_a_long_chain_is_not_read_again_at_each_link() {
        const LINKS: usize = 2_000;
        let nested = |open: &str| format!("{}x{}", open.repeat(LINKS), ")".repeat(LINKS));
        let cases = [
            (Grammar::Python, format!("a{}\n", ".b()".repeat(LINKS))),
            (Grammar::Python, format!("a{}\n", ".b".repeat(LINKS))),
            (Grammar::Python, format!("a{}\n", ".modules".repeat(LINKS))),
            (Grammar::Python, format!("{}\n", nested("f(vars(), "))),
            (Grammar::TypeScript, format!("a{};\n", ".b()".repeat(LINKS))),
            (Grammar::TypeScript, format!("a{};\n", ".b".repeat(LINKS))),
            (Grammar::TypeScript, format!("{};\n", nested("f(require, "))),
        ];
        for (grammar, source) in cases {
            let tree = grammar.parser().parse(&source, None).unwrap();
            READ.with(|read| read.set(0));
            modules(tree.root_node(), grammar.language(), source.as_bytes());
            let read = READ.with(Cell::get);
            assert!(
                read <= 4 * source.len(),
                "{read} bytes read of a file of {}: {}",
                source.len(),
                &source[..40]
            );
        }
    }
}
