pub mod bench;
pub mod lang;
pub mod model;
pub mod project;
pub mod resolve;
pub mod rows;
pub mod scip_read;
pub mod score;

use resolve::{Analysis, Project, Tier};

/// Parse every file of a loaded tree and resolve it under one policy.
pub fn analyze(tree: &project::Tree, tier: Tier) -> Analysis {
    let files: Vec<_> = tree
        .files
        .iter()
        .map(|f| (f.lang, project::parse_one(f)))
        .collect();
    Project::new(&files, &tree.crates).analyze(tier)
}
