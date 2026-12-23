//! A text search beside the extractor, over the fixtures and the cases of the reviews. Every
//! place that writes the name of a symbol must have a record: a definition, a use or an import.
//! A place without one fails, unless it is one of the kinds below (ZEXP-99).

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::{Memory, files_below};
use zexplore_syntax::facts::{Binding, FileFacts, Language, Qualifier, SymbolKind};
use zexplore_syntax::resolve::resolve;

/// The kind of node and of its parent that may have no record, and why.
const WITHOUT_RECORD: &[(Language, &str, &str, &str)] = &[
    (
        Language::Rust,
        "identifier",
        "token_tree",
        "a macro's input is not expanded, so the answer has `unexpanded_macros`",
    ),
    (
        Language::Rust,
        "identifier",
        "lifetime",
        "a lifetime names no item",
    ),
    (
        Language::Rust,
        "identifier",
        "label",
        "the label of a loop names no item",
    ),
    (
        Language::TypeScript,
        "identifier",
        "function_signature",
        "an overload of the function below it, to be listed with its declarations (ZEXP-95)",
    ),
    (
        Language::Python,
        "identifier",
        "dotted_name",
        "a part of the path of an import that the resolver has read",
    ),
    (
        Language::Python,
        "identifier",
        "keyword_argument",
        "the name of a parameter at a call, which is no symbol",
    ),
    (
        Language::TypeScript,
        "property_identifier",
        "pair",
        "a key of a new object, which declares no symbol",
    ),
    (
        Language::TypeScript,
        "property_identifier",
        "property_signature",
        "a member of a type written in place, which is no symbol",
    ),
];

/// Where each written name of a symbol of the project has neither a record nor a reason.
fn unrecorded(root: &Path) -> Vec<String> {
    let project = Memory::read(&files_below(root));
    let names: BTreeSet<&str> = project
        .facts
        .values()
        .flat_map(|f| f.definitions.iter().map(|d| d.name.text.as_str()))
        .collect();
    let resolved = resolve(&project);
    let mut found = Vec::new();
    for (path, facts) in &project.facts {
        let source = &project.sources[path];
        let mut recorded = recorded(facts);
        // A write is a use only where it has a link.
        let linked: BTreeSet<(u32, u32)> = resolved.get(path).map_or_else(BTreeSet::new, |r| {
            let edges = r.edges.iter().map(|e| e.name.at);
            edges.map(|at| (at.line, at.column)).collect()
        });
        let rebinding: BTreeSet<(u32, u32)> = facts
            .sites
            .iter()
            .filter(|s| {
                matches!(
                    s.qualifier,
                    Qualifier::Write | Qualifier::Global { write: true }
                )
            })
            .map(|s| (s.name.at.line, s.name.at.column))
            .filter(|at| !linked.contains(at))
            .collect();
        recorded.retain(|at| !rebinding.contains(at));
        let own = own_names(facts);
        let locals = locals(facts);
        let grammar = match path.rsplit_once('.').map(|p| p.1) {
            Some("rs") => tree_sitter_rust::LANGUAGE,
            Some("py" | "pyi") => tree_sitter_python::LANGUAGE,
            Some("tsx" | "jsx" | "js") => tree_sitter_typescript::LANGUAGE_TSX,
            _ => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        };
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&grammar.into()).unwrap();
        let tree = parser.parse(source, None).unwrap();
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            let mut cursor = node.walk();
            stack.extend(node.children(&mut cursor));
            if node.named_child_count() > 0 || !node.kind().ends_with("identifier") {
                continue;
            }
            let Ok(text) = std::str::from_utf8(&source[node.byte_range()]) else {
                continue;
            };
            // A local or a parameter of the file has the name, so the place may mean that.
            if !names.contains(text) || locals.contains(text) {
                continue;
            }
            let start = node.start_position();
            let at = (start.row as u32 + 1, start.column as u32 + 1);
            let parent = node.parent().map_or("", |p| p.kind());
            let allowed = WITHOUT_RECORD.iter().any(|(language, kind, of, _)| {
                *language == facts.language && *kind == node.kind() && *of == parent
            }) && stands_so(node);
            let allowed = allowed || facts.language == Language::Python && overload(node, source);
            // It rebinds the file's own name: `run = None` where `run` is an import, a
            // function, a class or a type alias of the file. What is written there is none of
            // those, and what it is beside them cannot be told.
            let allowed = allowed || rebinding.contains(&at) && own.contains(text);
            if !allowed && !recorded.contains(&at) {
                let kind = node.kind();
                found.push(format!(
                    "{path}:{}:{} {text}, {kind} in {parent}",
                    at.0, at.1
                ));
            }
        }
    }
    found
}

/// Whether a listed pair of node and parent stands where its reason holds: a dotted name only
/// in an import, and a property signature only in a type written in place, not in an
/// interface.
fn stands_so(node: tree_sitter::Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let mut above = std::iter::successors(parent.parent(), |p| p.parent());
    match parent.kind() {
        "dotted_name" => above.any(|p| p.kind().starts_with("import_")),
        "property_signature" => above.next().is_some_and(|p| p.kind() == "object_type"),
        _ => true,
    }
}

/// The name of a Python `@overload` signature: like a TypeScript one, an overload of the
/// function below it, to be listed with its declarations (ZEXP-95).
fn overload(name: tree_sitter::Node, source: &[u8]) -> bool {
    let function = name.parent().filter(|p| p.kind() == "function_definition");
    let signature = function.filter(|f| f.child_by_field_name("name") == Some(name));
    let Some(decorated) = signature.and_then(|f| f.parent()) else {
        return false;
    };
    let mut cursor = decorated.walk();
    decorated
        .children(&mut cursor)
        .any(|c| c.kind() == "decorator" && source[c.byte_range()].ends_with(b"overload"))
}

fn recorded(facts: &FileFacts) -> BTreeSet<(u32, u32)> {
    let sites = facts.sites.iter().map(|s| s.name.at);
    let definitions = facts.definitions.iter().map(|d| d.name.at);
    let imports = facts.imports.iter().flat_map(|i| {
        let tokens = i.member.iter().chain(&i.local_name).map(|t| t.at);
        tokens.chain([i.at])
    });
    let all = sites.chain(definitions).chain(imports);
    all.map(|at| (at.line, at.column)).collect()
}

/// The names that the file binds by an import, a function, a class or a type alias.
fn own_names(facts: &FileFacts) -> BTreeSet<&str> {
    let imported = facts.imports.iter().filter_map(|i| i.local_name.as_ref());
    let defined = facts
        .definitions
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                SymbolKind::Function | SymbolKind::Class | SymbolKind::TypeAlias
            )
        })
        .map(|d| &d.name);
    imported.chain(defined).map(|t| t.text.as_str()).collect()
}

fn locals(facts: &FileFacts) -> BTreeSet<&str> {
    let names = facts.scopes.iter().flat_map(|s| &s.names);
    names
        .filter(|(_, bound)| bound.iter().any(|b| matches!(b, Binding::Local { .. })))
        .map(|(name, _)| name.as_str())
        .collect()
}

#[test]
fn exp_cov_002_every_written_name_of_a_symbol_has_a_record() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut roots: Vec<PathBuf> = Vec::new();
    for set in [
        here.join("../../corpus/fixtures"),
        here.join("tests/data/review-cases"),
    ] {
        let entries = std::fs::read_dir(set).unwrap();
        roots.extend(entries.map(|e| e.unwrap().path().join("files")));
    }
    roots.retain(|r| r.is_dir());
    roots.sort();
    assert!(roots.len() > 30, "the fixtures were not found: {roots:?}");
    let missing: Vec<String> = roots
        .iter()
        .flat_map(|root| {
            let case = root.parent().unwrap().file_name().unwrap();
            let case = case.to_string_lossy().into_owned();
            unrecorded(root)
                .into_iter()
                .map(move |place| format!("{case}/{place}"))
        })
        .collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
