//! How an answer was established (EXP-ACC-006).
//! See "Evidence classes for tools" in docs/design/graph-semantics.md.
use serde::{Deserialize, Serialize};

/// From strongest to weakest, so the class of a path is the maximum over its edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    CompilerConfirmed,
    Syntactic,
    Inferred,
    Unresolved,
}

/// The tool that made a claim, for example a grammar or an imported compiler index.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Producer {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Evidence {
    pub class: EvidenceClass,
    pub producer: Producer,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_acc_006_weakest_class_is_the_maximum() {
        use EvidenceClass::*;
        let path = [Syntactic, CompilerConfirmed, Inferred];
        assert_eq!(path.into_iter().max(), Some(Inferred));
        assert!(Unresolved > Inferred);
        assert_eq!(
            serde_json::to_string(&CompilerConfirmed).unwrap(),
            "\"compiler_confirmed\""
        );
    }

    #[test]
    fn exp_acc_006_evidence_needs_a_class_a_producer_and_a_version() {
        let whole = r#"{"class":"syntactic","producer":{"name":"tree-sitter-rust","version":"0"}}"#;
        assert!(serde_json::from_str::<Evidence>(whole).is_ok());
        for missing in [
            r#"{"producer":{"name":"tree-sitter-rust","version":"0"}}"#,
            r#"{"class":"syntactic"}"#,
            r#"{"class":"syntactic","producer":{"name":"tree-sitter-rust"}}"#,
        ] {
            assert!(
                serde_json::from_str::<Evidence>(missing).is_err(),
                "{missing}"
            );
        }
    }
}
