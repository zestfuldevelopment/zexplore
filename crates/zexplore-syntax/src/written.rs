//! Where a file writes a name, and what stands there.
//!
//! This checks the walkers of [`crate::lang`], so it shares nothing with them but the grammar: a
//! form that they do not know must not be unknown here for the same reason. It starts from the
//! text, and what it cannot place is [`What::Code`].
use crate::facts::{FileFacts, Language, Position};
use crate::lang::{Grammar, count_parse, extract};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use tree_sitter::{Node, Tree};

/// What stands where a name is written. Comments are left out, and so are strings that say more
/// than a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A string that is only the name or a path with it, as in `"Article"` or `"pkg.cli:main"`.
    /// Something may turn it into a use. In a Python annotation, any string with the name.
    Naming,
    /// Such a string where it names a member in TypeScript: `mod["parse"]`, `{ "parse": p }` in a
    /// pattern, or a name in an import or export.
    NamingMember,
    /// In the path of an import or re-export, from the start of the statement to its end. It says
    /// nothing about a symbol if the resolver read it.
    ImportPath { first: Position, last: Position },
    /// The name of a variable or parameter, where it gets its value.
    Declares,
    /// The name of a TypeScript type parameter, where it is declared.
    DeclaresType,
    /// A name that TypeScript reads as a type. No variable can stand for it.
    Type,
    /// A use that no local explains, whatever its name: a member that a pattern takes from an
    /// object, as in `const { parse } = config`, or the namespace in the type `config.Part`.
    Member,
    /// `{ parse }` in a TypeScript object, or in an assignment by a pattern: the variable and the
    /// key in one word.
    VariableAndKey,
    /// A form that the resolver does not follow, so that no record is enough: `export = parse`
    /// lets another file give it any name.
    NotFollowed,
    /// The name in a function signature without a body, such as an overload.
    Signature,
    /// The name of a member or of an argument, where the place itself does not say whose: a key,
    /// a member's declaration, a JSX attribute, a label or a Python keyword.
    Key,
    /// Anything else.
    Code,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The word, or for a string its text, with every escape decoded.
    pub name: String,
    /// Where the name starts, or for a string where its text starts.
    pub at: Position,
    pub what: What,
}

/// Every place that writes one of the names, in source order. `is_name` gets one whole word with
/// its escapes decoded, or the text of a string.
pub fn written(grammar: Grammar, source: &[u8], is_name: &dyn Fn(&str) -> bool) -> Vec<Written> {
    let tree = tree_of(grammar, source);
    let file = Source::new(grammar, source, &tree, is_name);
    let mut found: Vec<Found> = file.in_strings();
    found.extend(file.in_code());
    found.sort_by_key(|found| found.at);
    let found = found.into_iter();
    let mut found: Vec<Written> = found.map(|found| file.place(found)).collect();
    found.dedup();
    found
}

fn tree_of(grammar: Grammar, source: &[u8]) -> Tree {
    count_parse();
    let tree = grammar.parser().parse(source, None);
    tree.expect("a parser with a language and no time limit returns a tree")
}

/// How the name at a place is read from the bytes there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    /// A word in code, also one with escapes.
    Word,
    /// The local name of a TypeScript default import, which takes what is called `default`.
    DefaultImport,
    /// The text of a string. `raw` keeps its backslashes, and in an annotation its words are
    /// names too.
    String { raw: bool, annotated: bool },
}

/// A place as the index keeps it: where it is and how to read the name there, not the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub at: Position,
    /// How many bytes the word or the text takes.
    pub length: u32,
    pub what: What,
    pub text: Text,
}

/// What a file writes, in the form the index keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Filed {
    /// Under each name that a question can look for it by. The places of a name are in source
    /// order, each once.
    pub names: BTreeMap<String, Vec<Spot>>,
    /// In TypeScript, [`default_exports`].
    pub default_exports: Vec<Range<Position>>,
}

/// [`written`] for every name at once. A word is under itself, and a string under each name that
/// [`string_names`] takes from it.
pub(crate) fn filed(grammar: Grammar, source: &[u8], tree: &Tree, facts: &FileFacts) -> Filed {
    let file = Source::new(grammar, source, tree, &|_| true);
    let mut all = vec![];
    for found in file.in_strings() {
        let annotated = matches!(
            found.text,
            Text::String {
                annotated: true,
                ..
            }
        );
        let names = string_names(&found.name, annotated).filter(|name| !name.is_empty());
        let names: BTreeSet<String> = names.map(str::to_owned).collect();
        all.extend(names.into_iter().map(|name| (name, found.spot(&file))));
    }
    let code = file.in_code().into_iter();
    all.extend(code.map(|found| (found.name.clone(), found.spot(&file))));
    all.sort_by(|(x, at_x), (y, at_y)| (x, at_x.at).cmp(&(y, at_y.at)));
    all.dedup();
    let mut filed = Filed::default();
    for (name, spot) in all {
        filed.names.entry(name).or_default().push(spot);
    }
    if file.language == Language::TypeScript && has_default(source) {
        filed.default_exports = exported_by_default(facts, tree);
    }
    filed
}

/// The places among `spots` that [`written`] would give, read from the bytes there. A spot whose
/// bytes are no name that is asked for is left out, so that a row under a wrong key adds nothing.
pub fn at_spots(
    grammar: Grammar,
    source: &[u8],
    spots: &[Spot],
    is_name: &dyn Fn(&str) -> bool,
) -> Vec<Written> {
    if spots.is_empty() {
        return vec![];
    }
    let lines = line_starts(source);
    let read = |spot: &Spot| {
        let line = *lines.get(spot.at.line.checked_sub(1)? as usize)?;
        let start = line + spot.at.column.checked_sub(1)? as usize;
        let bytes = source.get(start..start + spot.length as usize)?;
        let text = String::from_utf8_lossy(bytes);
        let name = match spot.text {
            Text::DefaultImport => "default".to_owned(),
            Text::String { raw: true, .. } => text.into_owned(),
            Text::Word | Text::String { .. } => decode(&text, grammar.language()),
        };
        let is_asked = match spot.text {
            Text::String { annotated, .. } => string_names(&name, annotated).any(is_name),
            _ => is_name(&name),
        };
        is_asked.then_some(Written {
            name,
            at: spot.at,
            what: spot.what,
        })
    };
    let mut found: Vec<Written> = spots.iter().filter_map(read).collect();
    found.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
    found.dedup();
    found
}

fn line_starts(source: &[u8]) -> Vec<usize> {
    let line_ends = source.iter().enumerate().filter(|(_, b)| **b == b'\n');
    let after = line_ends.map(|(i, _)| i + 1);
    std::iter::once(0).chain(after).collect()
}

fn has_default(source: &[u8]) -> bool {
    source.windows(7).any(|word| word == b"default")
}

/// Where the names stand that a file makes its default export.
pub fn default_exports(grammar: Grammar, source: &[u8]) -> Vec<Range<Position>> {
    if !has_default(source) {
        return vec![];
    }
    exported_by_default(&extract(grammar, source), &tree_of(grammar, source))
}

fn exported_by_default(facts: &FileFacts, tree: &Tree) -> Vec<Range<Position>> {
    let exports = facts.exports.iter();
    let exports = exports.filter(|e| e.exported.text == "default");
    let only = |at: Position| {
        let column = at.column + 1;
        at..Position { column, ..at }
    };
    let mut places = default_values(tree);
    places.extend(exports.map(|e| only(e.local.at)));
    places
}

/// The names that a string may stand for: its whole text, the parts of one that is a path and,
/// where it is read as code, its words.
fn string_names(text: &str, annotated: bool) -> impl Iterator<Item = &str> {
    let is_separator = |c: char| matches!(c, '.' | '/' | ':' | '#' | '@' | '\\');
    let is_in_word = |c: char| c == '-' || !c.is_ascii() || in_word(c as u8);
    let is_path = text.chars().all(|c| is_separator(c) || is_in_word(c));
    let parts = is_path.then(|| text.split(is_separator));
    let words = annotated.then(|| text.split(move |c| !is_in_word(c) || c == '-'));
    let parts = parts.into_iter().flatten();
    std::iter::once(text)
        .chain(parts)
        .chain(words.into_iter().flatten())
}

/// From where to where the names stand that a TypeScript file makes its default export in an
/// expression, as `go` in `export default g.go`. A value that is only made with a name, as in
/// `export default go()`, is something else.
fn default_values(tree: &Tree) -> Vec<Range<Position>> {
    let (mut found, mut next) = (vec![], vec![]);
    let mut nodes = vec![tree.root_node()];
    while let Some(node) = nodes.pop() {
        // Only a namespace or a module declaration holds another export.
        if let ("export_statement", Some(value)) = (node.kind(), node.child_by_field_name("value"))
        {
            next.push(value);
        }
        nodes.extend(node.named_children(&mut node.walk()));
    }
    while let Some(node) = next.pop() {
        let field = |name| node.child_by_field_name(name);
        match node.kind() {
            "identifier" => found.push(node),
            "member_expression" => found.extend(field("property")),
            "subscript_expression" => found.extend(field("index")),
            "ternary_expression" => {
                next.extend(field("consequence").into_iter().chain(field("alternative")))
            }
            "assignment_expression" => next.extend(field("right")),
            "instantiation_expression" => next.extend(field("function").or(node.named_child(0))),
            "parenthesized_expression"
            | "binary_expression"
            | "sequence_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression"
            | "await_expression" => next.extend(node.named_children(&mut node.walk())),
            _ => {}
        }
    }
    let position = |point: tree_sitter::Point| Position {
        line: point.row as u32 + 1,
        column: point.column as u32 + 1,
    };
    let place = |node: Node| position(node.start_position())..position(node.end_position());
    found.into_iter().map(place).collect()
}

/// A file with the escapes of its language decoded all at once. A name that [`written`] finds only
/// by decoding a string or an identifier is in it.
pub fn unescaped(grammar: Grammar, source: &[u8]) -> String {
    decode(&String::from_utf8_lossy(source), grammar.language())
}

/// A text of any kind with the escapes of JavaScript decoded.
pub fn without_escapes(text: &str) -> String {
    decode(text, Language::TypeScript)
}

/// A place in the source: where the name starts and how many bytes it takes there, the name and
/// what it is.
struct Found {
    at: usize,
    length: usize,
    name: String,
    what: What,
    text: Text,
}

impl Found {
    fn spot(&self, source: &Source) -> Spot {
        Spot {
            at: source.position(self.at),
            length: self.length as u32,
            what: self.what,
            text: self.text,
        }
    }
}

struct Source<'a> {
    source: &'a [u8],
    /// Where each line starts.
    lines: Vec<usize>,
    language: Language,
    root: Node<'a>,
    nodes: Nodes<'a>,
    is_name: &'a dyn Fn(&str) -> bool,
}

/// The tree, walked once. `Node::parent` and `Node::descendant_for_byte_range` both start at the
/// root each time, which is too slow where every word of a file is asked for.
struct Nodes<'a> {
    /// By the node's id.
    parents: HashMap<usize, Node<'a>>,
    /// Every node, each before what is in it, so that where they start never goes back.
    all: Vec<Node<'a>>,
    root: Node<'a>,
}

impl<'a> Nodes<'a> {
    fn new(root: Node<'a>) -> Nodes<'a> {
        let (mut parents, mut all) = (HashMap::new(), vec![]);
        let (mut cursor, mut above) = (root.walk(), vec![]);
        loop {
            let node = cursor.node();
            if let Some(parent) = above.last() {
                parents.insert(node.id(), *parent);
            }
            all.push(node);
            if cursor.goto_first_child() {
                above.push(node);
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return Nodes { parents, all, root };
                }
                above.pop();
            }
        }
    }

    fn up(&self, node: Node<'a>) -> Option<Node<'a>> {
        self.parents.get(&node.id()).copied()
    }

    /// The smallest node that has all of these bytes.
    fn around(&self, start: usize, end: usize) -> Node<'a> {
        // The last one that starts no later is that node, or lies in it.
        let after = self.all.partition_point(|node| node.start_byte() <= start);
        let mut node = after.checked_sub(1).map_or(self.root, |i| self.all[i]);
        while node.start_byte() > start || node.end_byte() < end || node.end_byte() <= start {
            match self.up(node) {
                Some(parent) => node = parent,
                None => break,
            }
        }
        node
    }
}

/// Text inside a string or a comment, where no word is code.
fn is_text(node: Node) -> bool {
    // `string` is also the keyword of a type.
    node.is_named()
        && (node.kind().contains("comment")
            || matches!(
                node.kind(),
                "string"
                    | "template_string"
                    | "template_literal_type"
                    | "regex"
                    | "jsx_text"
                    | "hash_bang_line"
                    | "string_literal"
                    | "raw_string_literal"
                    | "char_literal"
            ))
}
/// Code inside a string.
fn is_code_in_text(node: Node) -> bool {
    matches!(
        node.kind(),
        "interpolation" | "template_substitution" | "template_type"
    )
}

/// Whether the name in Python is declared by `def f[T]`, `class C[T]` or `type A[T] = ..`, also with
/// a star or a bound. `list[T]` has the same kind of node and uses the name.
fn is_type_parameter<'a>(tree: &Nodes<'a>, name: Node<'a>) -> bool {
    let mut node = name;
    // The name is the first thing in its parameter, and a bound comes after it.
    while let Some(parent) = tree.up(node) {
        if parent.kind() == "type_parameter" {
            let Some(of) = tree.up(parent) else {
                return false;
            };
            return match of.kind() {
                "function_definition" | "class_definition" => true,
                "generic_type" => tree.up(of).is_some_and(|left| {
                    let alias = tree.up(left);
                    alias.is_some_and(|alias| {
                        alias.kind() == "type_alias_statement" && is_field(alias, "left", left)
                    })
                }),
                _ => false,
            };
        }
        let is_first = parent.named_child(0).is_some_and(|c| c.id() == node.id());
        let is_part = matches!(parent.kind(), "type" | "constrained_type" | "splat_type");
        if !is_first || !is_part {
            return false;
        }
        node = parent;
    }
    false
}

fn is_field(parent: Node, name: &str, node: Node) -> bool {
    parent.child_by_field_name(name) == Some(node)
}

/// A byte that can stand in a name. The tree says what is code, so any character outside ASCII
/// counts, except a space.
fn in_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || !b.is_ascii()
}

impl<'a> Source<'a> {
    fn new(
        grammar: Grammar,
        source: &'a [u8],
        tree: &'a Tree,
        is_name: &'a dyn Fn(&str) -> bool,
    ) -> Source<'a> {
        Source {
            source,
            lines: line_starts(source),
            language: grammar.language(),
            root: tree.root_node(),
            nodes: Nodes::new(tree.root_node()),
            is_name,
        }
    }

    fn place(&self, found: Found) -> Written {
        let Found { at, name, what, .. } = found;
        let at = self.position(at);
        Written { name, at, what }
    }

    fn position(&self, at: usize) -> Position {
        let line = self.lines.partition_point(|start| *start <= at);
        Position {
            line: line as u32,
            column: (at - self.lines[line - 1]) as u32 + 1,
        }
    }

    fn import_path(&self, statement: Node) -> What {
        What::ImportPath {
            first: self.position(statement.start_byte()),
            last: self.position(statement.end_byte()),
        }
    }

    fn text(&self, node: Node) -> &[u8] {
        &self.source[node.byte_range()]
    }

    fn in_code(&self) -> Vec<Found> {
        let mut found = Vec::new();
        let mut end = 0;
        while let Some(skip) = self.source[end..].iter().position(|b| in_word(*b)) {
            let start = end + skip;
            let rest = &self.source[start..];
            end = start + rest.iter().position(|b| !in_word(*b)).unwrap_or(rest.len());
            let Ok(text) = std::str::from_utf8(&self.source[start..end]) else {
                continue;
            };
            for word in text.split(|c: char| c.is_whitespace() || c == '\u{feff}') {
                // The words are parts of `text`.
                let at = start + (word.as_ptr() as usize - text.as_ptr() as usize);
                if word.is_empty() {
                    continue;
                }
                // The sign is a part of a private member's name, and `read` is another member.
                let private = self.language == Language::TypeScript
                    && at.checked_sub(1).map(|before| self.source[before]) == Some(b'#');
                let end = at + word.len();
                if private {
                    let word = format!("#{word}");
                    if (self.is_name)(&word) {
                        found.extend(self.code(&word, at - 1, end));
                    }
                } else if (self.is_name)(word) {
                    found.extend(self.code(word, at, end));
                }
            }
        }
        if self.language == Language::TypeScript {
            found.extend(self.escaped_names());
            if (self.is_name)("default") {
                found.extend(self.default_imports());
            }
        }
        found
    }

    /// `import x from "./a"` takes what `./a` calls `default`.
    fn default_imports(&self) -> Vec<Found> {
        let mut found = Vec::new();
        let mut cursor = self.root.walk();
        let mut statements = self.root.children(&mut cursor).collect::<Vec<_>>();
        while let Some(node) = statements.pop() {
            if !matches!(
                node.kind(),
                "import_statement" | "import_clause" | "ERROR" | "ambient_declaration"
            ) {
                continue;
            }
            for child in node.children(&mut node.walk()) {
                if node.kind() == "import_clause" && child.kind() == "identifier" {
                    found.push(Found {
                        at: child.start_byte(),
                        length: child.byte_range().len(),
                        name: "default".into(),
                        what: What::Code,
                        text: Text::DefaultImport,
                    });
                }
                statements.push(child);
            }
        }
        found
    }

    /// `p\u0061rse` is `parse` in TypeScript, also outside a string.
    fn escaped_names(&self) -> Vec<Found> {
        let mut found = Vec::new();
        let escapes = self.source.windows(2).enumerate();
        for (at, _) in escapes.filter(|(_, two)| *two == b"\\u") {
            let leaf = self.nodes.around(at, at + 2);
            if !leaf.kind().ends_with("identifier") {
                continue;
            }
            let name = decode(&String::from_utf8_lossy(self.text(leaf)), self.language);
            if (self.is_name)(&name) {
                found.extend(self.code(&name, leaf.start_byte(), leaf.end_byte()));
            }
        }
        found
    }

    /// What a word is, unless it stands in text.
    fn code(&self, name: &str, start: usize, end: usize) -> Option<Found> {
        let leaf = self.nodes.around(start, end);
        let mut above = Some(leaf);
        while let Some(node) = above {
            if is_code_in_text(node) {
                break;
            }
            if is_text(node) {
                return None;
            }
            above = self.nodes.up(node);
        }
        // The parser did not see the word as one name.
        let whole = leaf.byte_range() == (start..end);
        // A keyword, as `function` or `from`. The grammar also takes `print >> f` for a statement
        // of Python 2, where `print` is a name.
        if whole && !leaf.is_named() && !matches!(leaf.kind(), "print" | "exec") {
            return None;
        }
        let what = match self.language {
            _ if !whole => What::Code,
            Language::Python => self.python(leaf),
            Language::TypeScript => typescript(&self.nodes, leaf),
            Language::Rust => What::Code,
        };
        Some(Found {
            at: start,
            length: end - start,
            name: name.into(),
            what,
            text: Text::Word,
        })
    }

    fn python(&self, leaf: Node<'a>) -> What {
        if is_type_parameter(&self.nodes, leaf) {
            return What::Declares;
        }
        let mut node = leaf;
        while let Some(parent) = self.nodes.up(node) {
            let is = |field| is_field(parent, field, node);
            match parent.kind() {
                "pattern_list"
                | "tuple_pattern"
                | "list_pattern"
                | "list_splat_pattern"
                | "dictionary_splat_pattern"
                | "as_pattern_target" => node = parent,
                "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause"
                    if is("left") =>
                {
                    return What::Declares;
                }
                "named_expression" | "default_parameter" | "typed_default_parameter"
                    if is("name") =>
                {
                    return What::Declares;
                }
                "typed_parameter" if !is("type") => return What::Declares,
                "parameters" | "lambda_parameters" => return What::Declares,
                "as_pattern" | "except_clause" if is("alias") => return What::Declares,
                "keyword_argument" if is("name") => return What::Key,
                "dotted_name" => return self.dotted_name(parent),
                _ => return What::Code,
            }
        }
        What::Code
    }

    /// `a.b` in an import or in a `case`.
    fn dotted_name(&self, name: Node<'a>) -> What {
        let Some(mut parent) = self.nodes.up(name) else {
            return What::Code;
        };
        // `case name:` binds it, and `case a.name:` compares with it.
        if parent.kind() == "case_pattern" && name.named_child_count() == 1 {
            return What::Declares;
        }
        let mut node = name;
        while matches!(parent.kind(), "relative_import" | "aliased_import") {
            node = parent;
            let Some(above) = self.nodes.up(parent) else {
                return What::Code;
            };
            parent = above;
        }
        let is_path = match parent.kind() {
            "import_statement" => true,
            "import_from_statement" => is_field(parent, "module_name", node),
            _ => false,
        };
        match is_path {
            true => self.import_path(parent),
            false => What::Code,
        }
    }

    /// Each string that may stand for a name, and whether it is read as code.
    fn in_strings(&self) -> Vec<Found> {
        let mut found = Vec::new();
        let mut cursor = self.root.walk();
        loop {
            let node = cursor.node();
            if is_text(node) {
                found.extend(self.string(node));
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return found;
                }
            }
        }
    }

    /// The text of the string, if it may stand for one of the names.
    fn string(&self, node: Node<'a>) -> Option<Found> {
        let quotes = match (self.language, node.kind()) {
            (Language::Python, "string") => {
                let first = node.child(0).filter(|n| n.kind() == "string_start")?;
                let last = node.child(node.child_count().checked_sub(1)?);
                let last = last.filter(|n| n.kind() == "string_end")?;
                (first.end_byte(), last.start_byte())
            }
            (Language::TypeScript, "string" | "template_string") => {
                (node.start_byte() + 1, node.end_byte().checked_sub(1)?)
            }
            _ => return None,
        };
        let (start, end) = quotes;
        // One that is put together from parts has no text yet.
        let mut cursor = node.walk();
        if node.children(&mut cursor).any(is_code_in_text) || self.is_in_all(node) {
            return None;
        }
        let text = String::from_utf8_lossy(self.source.get(start..end)?);
        let prefix = &self.source[node.start_byte()..start];
        let is_raw = self.language == Language::Python && prefix.iter().any(|b| b | 32 == b'r');
        let text = match is_raw {
            true => text.into_owned(),
            false => decode(&text, self.language),
        };
        let annotated = is_annotation(&self.nodes, node);
        let names = string_names(&text, annotated).any(self.is_name);
        let statement = self.nodes.up(node).filter(|parent| {
            let kinds = [
                "import_statement",
                "export_statement",
                "import_require_clause",
            ];
            kinds.contains(&parent.kind()) && is_field(*parent, "source", node)
        });
        let what = match statement {
            Some(statement) => self.import_path(statement),
            None if self.language == Language::TypeScript && names_member(&self.nodes, node) => {
                What::NamingMember
            }
            None => What::Naming,
        };
        names.then_some(Found {
            at: start,
            length: end - start,
            name: text,
            what,
            text: Text::String {
                raw: is_raw,
                annotated,
            },
        })
    }

    /// Whether it stands in the list `__all__` of a Python module. That only says what a glob
    /// import brings, which the resolver follows.
    fn is_in_all(&self, node: Node<'a>) -> bool {
        let mut above = self.nodes.up(node);
        while let Some(node) = above {
            match node.kind() {
                "list" | "tuple" | "binary_operator" | "parenthesized_expression" => {}
                "assignment" | "augmented_assignment" => {
                    let left = node.child_by_field_name("left");
                    return left.is_some_and(|left| self.text(left) == b"__all__");
                }
                _ => return false,
            }
            above = self.nodes.up(node);
        }
        false
    }
}

/// Whether a string in TypeScript stands where a member or an export is named.
fn names_member<'a>(tree: &Nodes<'a>, node: Node<'a>) -> bool {
    let Some(parent) = tree.up(node) else {
        return false;
    };
    let is = |field| is_field(parent, field, node);
    match parent.kind() {
        "subscript_expression" => is("index"),
        "pair_pattern" => is("key"),
        "import_specifier" | "export_specifier" | "namespace_export" => true,
        // `Any["parse"]`
        "literal_type" => (tree.up(parent)).is_some_and(|above| above.kind() == "lookup_type"),
        _ => false,
    }
}

/// Whether a string stands in a Python annotation, where it is read as code.
fn is_annotation<'a>(tree: &Nodes<'a>, node: Node<'a>) -> bool {
    let mut above = tree.up(node);
    while let Some(node) = above {
        match node.kind() {
            "type" => return true,
            "block" | "module" | "interpolation" => return false,
            _ => above = tree.up(node),
        }
    }
    false
}

fn typescript<'a>(tree: &Nodes<'a>, leaf: Node<'a>) -> What {
    match leaf.kind() {
        "statement_identifier" => return What::Key,
        // `({ parse } = o)` writes a variable and reads a member.
        "shorthand_property_identifier_pattern" if is_assigned(tree, leaf) => {
            return What::VariableAndKey;
        }
        "shorthand_property_identifier_pattern" => return What::Member,
        "shorthand_property_identifier" => return What::VariableAndKey,
        _ => {}
    }
    let other = match leaf.kind() {
        "type_identifier" => What::Type,
        _ => What::Code,
    };
    let mut node = leaf;
    while let Some(parent) = tree.up(node) {
        let is = |field| is_field(parent, field, node);
        match parent.kind() {
            "object_pattern" | "array_pattern" | "rest_pattern" => node = parent,
            "assignment_pattern" | "object_assignment_pattern" if is("left") => node = parent,
            "pair_pattern" if is("value") => node = parent,
            "type_parameter" | "mapped_type_clause" if is("name") => return What::DeclaresType,
            "variable_declarator" | "index_signature" | "function_expression" if is("name") => {
                return What::Declares;
            }
            "required_parameter" | "optional_parameter" if is("pattern") || is("name") => {
                return What::Declares;
            }
            "arrow_function" | "catch_clause" if is("parameter") => return What::Declares,
            // Without `const`, `let` or `var` it writes to a variable from elsewhere.
            "for_in_statement" if is("left") && parent.child_by_field_name("kind").is_some() => {
                return What::Declares;
            }
            "function_signature" if is("name") => return What::Signature,
            "pair_pattern" if is("key") => return What::Member,
            "pair" if is("key") => return What::Key,
            "nested_identifier" | "nested_type_identifier" if other == What::Code => {
                return What::Member;
            }
            "export_statement" if has_equals_sign(parent) => return What::NotFollowed,
            "property_signature"
            | "method_signature"
            | "abstract_method_signature"
            | "public_field_definition"
            | "method_definition"
                if is("name") =>
            {
                return What::Key;
            }
            "jsx_attribute" if leaf.kind() == "property_identifier" => return What::Key,
            _ => return other,
        }
    }
    other
}

/// Whether the pattern around `name` gets a value by an assignment, not by a declaration.
fn is_assigned<'a>(tree: &Nodes<'a>, name: Node<'a>) -> bool {
    let mut node = name;
    while let Some(parent) = tree.up(node) {
        let is = |field| is_field(parent, field, node);
        match parent.kind() {
            "object_pattern" | "array_pattern" | "rest_pattern" => {}
            "assignment_pattern" | "object_assignment_pattern" if is("left") => {}
            "pair_pattern" if is("value") => {}
            "assignment_expression" => return is("left"),
            "for_in_statement" => {
                return is("left") && parent.child_by_field_name("kind").is_none();
            }
            _ => return false,
        }
        node = parent;
    }
    false
}

/// `export = parse`
fn has_equals_sign(export: Node) -> bool {
    let mut cursor = export.walk();
    export
        .children(&mut cursor)
        .any(|child| child.kind() == "=")
}

/// Stands for a character outside ASCII that is only named, as in Python's `\N{BULLET}`. A word
/// with it may be any name that has such a character.
pub const NAMED: char = '\u{10ffff}';

/// The character that Python's `\N{..}` stands for.
fn named(name: &str) -> char {
    const DIGITS: [&str; 10] = [
        "ZERO", "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT", "NINE",
    ];
    let name = name.to_ascii_uppercase();
    let letter = |rest: &str| match rest.as_bytes() {
        [letter] => Some(*letter),
        _ => None,
    };
    let small = name.strip_prefix("LATIN SMALL LETTER ").and_then(letter);
    let capital = name.strip_prefix("LATIN CAPITAL LETTER ").and_then(letter);
    let digit = name.strip_prefix("DIGIT ");
    let digit = digit.and_then(|digit| DIGITS.iter().position(|d| *d == digit));
    match (small, capital, digit) {
        (Some(letter), ..) => letter.to_ascii_lowercase().into(),
        (_, Some(letter), _) => letter.into(),
        (.., Some(digit)) => (b'0' + digit as u8).into(),
        _ if name == "LOW LINE" => '_',
        _ => NAMED,
    }
}

/// The name in `{..}` at the start of the text, if it can be the name of a character.
fn character_name(text: &str) -> Option<&str> {
    let inside = text.strip_prefix('{')?;
    let in_name = |c: char| c.is_ascii_alphanumeric() || c == ' ' || c == '-';
    let end = inside.find(|c| !in_name(c))?;
    inside[end..].starts_with('}').then(|| &inside[..end])
}

/// The text that a string or a name stands for.
fn decode(text: &str, language: Language) -> String {
    let python = language == Language::Python;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        out.push_str(before);
        let Some(kind) = after.chars().next() else {
            return out + "\\";
        };
        let body = &after[kind.len_utf8()..];
        let digits = |text: &str, most: usize, radix| {
            let is_digit = |c: &char| c.is_digit(radix);
            text.chars().take(most).take_while(is_digit).count()
        };
        // The number and how much of `body` it takes.
        let number = match kind {
            'x' => Some((&body[..digits(body, 2, 16)], 16, 0)),
            // An escape that has no end takes nothing after it along, wherever a `}` comes next.
            'u' if !python && body.starts_with('{') => {
                let end = 1 + digits(&body[1..], usize::MAX, 16);
                let is_closed = body[end..].starts_with('}');
                is_closed.then(|| (&body[1..end], 16, 2))
            }
            'u' => Some((&body[..digits(body, 4, 16)], 16, 0)),
            'U' if python => Some((&body[..digits(body, 8, 16)], 16, 0)),
            '0'..='7' => Some((&after[..digits(after, 3, 8)], 8, 0)),
            _ => None,
        };
        if let Some((digits, radix, around)) = number {
            let c = u32::from_str_radix(digits, radix).ok();
            rest = match radix {
                8 => &after[digits.len()..],
                _ => &body[digits.len() + around..],
            };
            // Two halves of UTF-16 are one character, and one half is in no name.
            let low = rest.strip_prefix("\\u").and_then(|rest| rest.get(..4));
            let low = low.and_then(|low| u16::from_str_radix(low, 16).ok());
            let pair = c.and_then(|c| u16::try_from(c).ok()).zip(low);
            let pair = pair.and_then(|(high, low)| String::from_utf16(&[high, low]).ok());
            match (c.and_then(char::from_u32), pair) {
                (Some(c), _) => out.push(c),
                (None, Some(pair)) => {
                    out.push_str(&pair);
                    rest = &rest[6..];
                }
                (None, None) => out.push(char::REPLACEMENT_CHARACTER),
            }
            continue;
        }
        rest = body;
        match kind {
            '\n' | '\u{2028}' | '\u{2029}' => {}
            '\r' => rest = body.strip_prefix('\n').unwrap_or(body),
            'n' | 'r' | 't' | 'b' | 'f' | 'v' => out.push(' '),
            'a' if python => out.push(' '),
            // Likewise `\N{` without the name of a character and its `}`.
            'N' if python && character_name(body).is_some() => {
                let name = character_name(body).unwrap_or_default();
                out.push(named(name));
                rest = &body[name.len() + 2..];
            }
            '\\' | '\'' | '"' => out.push(kind),
            // Python keeps the backslash before any other character.
            _ if python => out.extend(['\\', kind]),
            _ => out.push(kind),
        }
    }
    out + rest
}
