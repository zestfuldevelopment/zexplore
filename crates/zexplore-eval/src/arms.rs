//! The arm manifests of the screen and the pilot (EXP-COV-001).
//!
//! They are built into the runner, so a study cannot change an arm by
//! configuration. A study names only where the programs are on its host.

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::usage::Cli;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arm {
    pub id: String,
    pub cli: Cli,
    pub cli_version: String,
    pub model: String,
    pub effort: String,
    #[serde(default)]
    pub tools: Vec<String>,
    pub codex_sandbox: Option<String>,
    pub subagents: bool,
    pub timeout_secs: u64,
    /// The one difference from the baseline.
    pub tool: Option<Tool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// Names the study's directory for the tool, mounted at /opt/tools/<package>.
    pub package: String,
    /// What the tool's server must call itself. None is not checked.
    pub version: Option<String>,
    /// Name of the MCP server the agent sees.
    pub server: String,
    /// Path of the program below the package directory.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Start the server through the arm's wrapper script instead.
    #[serde(default)]
    pub wrapper: bool,
    pub index: Option<Index>,
    pub probe: Probe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    /// Arguments that build an index of /workspace.
    pub args: Vec<String>,
    /// The directory the build leaves in the workspace.
    pub dir: String,
}

/// The call that shows the tool can answer about this repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub tool: String,
    pub argument: String,
    pub send: Query,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    /// A line that defines something.
    Line,
    /// The name it defines.
    Name,
}

/// The wrapper of `CC-G`.
pub const CODEGRAPH_SERVE: &str = include_str!("../arms/codegraph-serve.sh");

const MANIFESTS: [&str; 4] = [
    include_str!("../arms/cc-0.json"),
    include_str!("../arms/cc-l.json"),
    include_str!("../arms/cc-g.json"),
    include_str!("../arms/cx-0.json"),
];

/// The arms of the pilot, in the protocol's order.
pub const PILOT: [&str; 4] = ["CC-0", "CC-L", "CC-G", "CX-0"];

/// Server and program names by which each added tool could be run.
const TOOL_NAMES: [(&str, &[&str]); 3] = [
    ("CC-L", &["search", "zexplore-search-control"]),
    ("CC-G", &["codegraph"]),
    ("CC-S", &["spannercg"]),
];

/// The arm named `id`, if this stage may run it.
pub fn get(id: &str) -> Result<Arm> {
    if id == "CC-S" {
        return Err(
            "CC-S is Blocked by the project owner's decision of 2026-12-22: \
                    nothing of SpannerCG is run"
                .into(),
        );
    }
    for text in MANIFESTS {
        let arm: Arm = serde_json::from_str(text).map_err(|e| format!("arm manifest: {e}"))?;
        if arm.id == id {
            return Ok(arm);
        }
    }
    Err(format!("{id:?} is not an arm of the screen or the pilot"))
}

impl Arm {
    /// Every added tool, none of which a session without tools may run.
    pub fn all_tools() -> Vec<String> {
        let names = TOOL_NAMES.iter().flat_map(|(_, names)| names.iter());
        names.map(ToString::to_string).collect()
    }

    /// Tools of other arms, whose use would contaminate a run of this one.
    pub fn other_tools(&self) -> Vec<String> {
        let others = TOOL_NAMES.iter().filter(|(arm, _)| *arm != self.id);
        others
            .flat_map(|(_, names)| names.iter().map(ToString::to_string))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_cov_001_arms_differ_only_in_the_added_tool() {
        let base = get("CC-0").unwrap();
        for id in ["CC-L", "CC-G"] {
            let arm = get(id).unwrap();
            assert!(arm.tool.is_some());
            let without = Arm {
                id: base.id.clone(),
                tool: None,
                ..arm
            };
            assert_eq!(without, base);
        }
        assert_eq!(get("CX-0").unwrap().tool, None);
        assert!(
            !get("CC-G")
                .unwrap()
                .other_tools()
                .contains(&"codegraph".into())
        );
        assert!(base.other_tools().contains(&"codegraph".into()));
    }

    #[test]
    fn exp_cov_001_a_blocked_or_unapproved_arm_is_refused() {
        assert!(get("CC-S").unwrap_err().contains("Blocked"));
        for id in ["CX-G", "CC-Z1", "cc-0"] {
            assert!(get(id).is_err(), "{id}");
        }
    }
}
