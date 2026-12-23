//! What a resolver says about the uses of names in one file. The terms are those of
//! docs/design/graph-semantics.md.
use crate::evidence::EvidenceClass;
use crate::facts::{DefinitionId, Token};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Calls,
    References,
    Imports,
    ReExports,
    Implements,
    /// Never part of a references answer.
    Overrides,
}

/// A definition, by the pair that is unique in a snapshot. It stays the same when lines move, but
/// the `~2` of a repeated name can move to another definition when its file changes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Target {
    pub path: String,
    pub qualified_name: String,
}

/// Why no single target follows from the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotFound,
    Ambiguous,
    UntypedReceiver,
    ComputedName,
    FunctionValue,
    EvaluatedCode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Exact {
        to: Target,
    },
    /// `to` is declared, and one of the candidates may run instead. `complete` is true only if
    /// nothing else can.
    Dispatch {
        to: Target,
        candidates: Vec<Target>,
        complete: bool,
    },
    /// Outside the snapshot. This is resolved, not unknown.
    External,
    Unresolved {
        reason: Reason,
        candidates: Vec<Target>,
        complete: bool,
    },
}

/// One use of a name. A site has at most one edge of each kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub kind: EdgeKind,
    /// The token at the site.
    pub name: Token,
    /// The name that an import or re-export gives its target, if it is not the target's own name.
    /// An unresolved use of this name may reach the target too.
    pub alias: Option<Token>,
    /// The innermost function or method around the site, or `None` for the module.
    pub from: Option<DefinitionId>,
    pub outcome: Outcome,
    pub class: EvidenceClass,
}
