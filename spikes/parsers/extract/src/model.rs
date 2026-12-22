//! Facts taken from one file by syntax alone. Nothing here is compiler-confirmed.

use serde::Serialize;
use std::collections::HashMap;

/// 1-based line and 1-based UTF-8 byte column, as in the label schema (ZEXP-9).
#[derive(Clone, Debug, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Site {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DefKind {
    Module,
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    TypeAlias,
    Constant,
    Variable,
    Field,
    Macro,
}

#[derive(Clone, Debug, Serialize)]
pub struct Def {
    pub kind: DefKind,
    pub site: Site,
    /// Inclusive first and last line.
    pub extent: (u32, u32),
    /// Scope that declares the name.
    pub scope: usize,
    /// Scope holding the members of this definition, if it has any.
    pub body: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Module,
    Type,
    Function,
    Block,
}

#[derive(Clone, Debug)]
pub enum Binding {
    Def(usize),
    Import(usize),
    /// A parameter or local. `ty` is a written type annotation or constructor name.
    Local {
        ty: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub parent: Option<usize>,
    pub kind: ScopeKind,
    pub def: Option<usize>,
    /// For a Rust `impl` block or trait body: the type whose members these are.
    pub type_name: Option<String>,
    pub bases: Vec<String>,
    pub names: HashMap<String, Binding>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OccKind {
    Call,
    Reference,
    MacroCall,
}

#[derive(Clone, Debug)]
pub enum Qualifier {
    Bare,
    /// `a::b::name`, segments before the name.
    Path(Vec<String>),
    /// `self.name` or `this.name`.
    SelfRecv,
    /// `ident.name`.
    Ident(String),
    /// Anything else before the dot.
    Expr,
}

#[derive(Clone, Debug)]
pub struct Occurrence {
    pub kind: OccKind,
    pub site: Site,
    pub qualifier: Qualifier,
    pub scope: usize,
}

#[derive(Clone, Debug)]
pub struct Import {
    /// Name introduced here; `None` for a glob.
    pub local: Option<String>,
    /// Language-specific module specifier: `crate::a`, `./a`, `.a` or `pkg.a`.
    pub module: String,
    /// Member taken from the module; `None` when the module itself is bound.
    pub member: Option<String>,
    /// Position of the imported token, when there is one.
    pub site: Site,
    pub scope: usize,
    pub reexport: bool,
}

#[derive(Clone, Debug)]
pub struct FileFacts {
    pub path: String,
    pub defs: Vec<Def>,
    pub scopes: Vec<Scope>,
    pub occurrences: Vec<Occurrence>,
    pub imports: Vec<Import>,
    /// ERROR or MISSING nodes. Non-zero means the file's facts are partial.
    pub parse_errors: u32,
    /// `name(` sequences inside Rust macro arguments, which the grammar leaves unparsed.
    pub opaque_macro_calls: u32,
    /// Subtrees not visited because they nest too deeply. Non-zero means partial.
    pub truncated_subtrees: u32,
}
