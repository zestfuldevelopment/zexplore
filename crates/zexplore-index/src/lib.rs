//! The files of one worktree: which bytes an answer describes, and the index over them.

/// The digest of the code that decides what an index holds: this crate, the extractor, the resolver
/// and `Cargo.lock`. Two builds with one version number can have different rules, and this tells
/// them apart.
pub const RULES: &str = env!("ZEXPLORE_RULES");

pub mod budget;
pub mod data;
#[cfg(test)]
mod scratch;
#[cfg(test)]
mod scratch_tests;
pub mod snapshot;
pub mod store;
pub mod update;
pub mod worktree;
