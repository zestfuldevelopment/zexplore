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

/// A definition, by the pair that is unique in a snapshot. An empty name is the file's own module. It stays the same when lines move, but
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

/// One use of a name. A token can have several edges, also of one kind if their targets differ:
/// `{ name }` in a literal uses the variable and the field.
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
    /// Whether the name is written here for all that it stands for, so that a module is passed
    /// on with all that it offers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    /// This call by a computed name can reach only what the module that it reads from offers, and
    /// the candidates are all of that. So it is open to those only (ZEXP-116). Nothing else sets
    /// it: a list of candidates that is complete for another reason does not say this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_offered: bool,
    /// This site names a member that other code replaces, so a subject that escapes as a value
    /// can be reached here even though the declared target is known (ZEXP-198).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open_for_escaped: bool,
}
