//! One walker per language over a shared builder.

mod python;
mod rust;
mod typescript;

use crate::model::*;
use std::collections::HashMap;
use tree_sitter::{Node, Parser, Tree};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    Python,
}

impl Lang {
    pub fn from_path(path: &str) -> Option<Lang> {
        match path.rsplit_once('.')?.1 {
            "rs" => Some(Lang::Rust),
            "ts" | "mts" | "cts" => Some(Lang::TypeScript),
            "tsx" => Some(Lang::Tsx),
            "py" | "pyi" => Some(Lang::Python),
            _ => None,
        }
    }

    pub fn family(self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::TypeScript | Lang::Tsx => "typescript",
            Lang::Python => "python",
        }
    }

    pub fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
        }
    }

    pub fn parser(self) -> Parser {
        let mut parser = Parser::new();
        parser
            .set_language(&self.grammar())
            .expect("grammar ABI is supported");
        parser
    }
}

pub fn count_errors(tree: &Tree) -> u32 {
    let mut n = 0;
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            n += 1;
        }
        if node.has_error() {
            let mut cursor = node.walk();
            stack.extend(node.children(&mut cursor));
        }
    }
    n
}

pub fn extract(lang: Lang, path: &str, source: &[u8], tree: &Tree) -> FileFacts {
    let mut b = Builder {
        src: source,
        facts: FileFacts {
            path: path.to_string(),
            defs: Vec::new(),
            scopes: vec![new_scope(None, ScopeKind::Module)],
            occurrences: Vec::new(),
            imports: Vec::new(),
            parse_errors: count_errors(tree),
            opaque_macro_calls: 0,
            truncated_subtrees: 0,
        },
    };
    let root = tree.root_node();
    // Depth is bounded so hostile nesting cannot exhaust the stack.
    match lang {
        Lang::Rust => rust::walk(&mut b, root, 0, 0),
        Lang::TypeScript | Lang::Tsx => typescript::walk(&mut b, root, 0, 0),
        Lang::Python => python::walk(&mut b, root, 0, 0),
    }
    b.facts
}

pub(crate) const MAX_DEPTH: u32 = 400;

fn new_scope(parent: Option<usize>, kind: ScopeKind) -> Scope {
    Scope {
        parent,
        kind,
        def: None,
        type_name: None,
        bases: Vec::new(),
        names: HashMap::new(),
    }
}

pub(crate) struct Builder<'a> {
    src: &'a [u8],
    pub facts: FileFacts,
}

impl Builder<'_> {
    pub fn text(&self, node: Node) -> String {
        String::from_utf8_lossy(&self.src[node.byte_range()]).into_owned()
    }

    pub fn site(&self, node: Node) -> Site {
        let p = node.start_position();
        Site {
            file: self.facts.path.clone(),
            line: p.row as u32 + 1,
            column: p.column as u32 + 1,
            text: self.text(node),
        }
    }

    pub fn scope(&mut self, parent: usize, kind: ScopeKind) -> usize {
        self.facts.scopes.push(new_scope(Some(parent), kind));
        self.facts.scopes.len() - 1
    }

    /// Record a definition named by `name`, declared in `scope`, spanning `whole`.
    pub fn def(&mut self, kind: DefKind, name: Node, whole: Node, scope: usize) -> usize {
        let site = self.site(name);
        let text = site.text.clone();
        let id = self.facts.defs.len();
        self.facts.defs.push(Def {
            kind,
            site,
            extent: (
                whole.start_position().row as u32 + 1,
                whole.end_position().row as u32 + 1,
            ),
            scope,
            body: None,
        });
        self.facts.scopes[scope]
            .names
            .insert(text, Binding::Def(id));
        id
    }

    /// Give definition `def` its own member scope.
    pub fn body(&mut self, def: usize, kind: ScopeKind) -> usize {
        let scope = self.scope(self.facts.defs[def].scope, kind);
        self.facts.scopes[scope].def = Some(def);
        self.facts.defs[def].body = Some(scope);
        scope
    }

    pub fn local(&mut self, scope: usize, name: Node, ty: Option<String>) {
        let text = self.text(name);
        self.facts.scopes[scope]
            .names
            .insert(text, Binding::Local { ty });
    }

    pub fn occurrence(&mut self, kind: OccKind, name: Node, qualifier: Qualifier, scope: usize) {
        let site = self.site(name);
        self.facts.occurrences.push(Occurrence {
            kind,
            site,
            qualifier,
            scope,
        });
    }

    pub fn import(
        &mut self,
        local: Option<String>,
        module: String,
        member: Option<String>,
        at: Node,
        scope: usize,
        reexport: bool,
    ) {
        let id = self.facts.imports.len();
        if let Some(name) = &local {
            self.facts.scopes[scope]
                .names
                .insert(name.clone(), Binding::Import(id));
        }
        let site = self.site(at);
        self.facts.imports.push(Import {
            local,
            module,
            member,
            site,
            scope,
            reexport,
        });
    }
}

pub(crate) fn children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}
