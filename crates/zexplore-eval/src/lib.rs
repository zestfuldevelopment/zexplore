//! Evaluation runner for zexplore (EXP-COV-001, EXP-COST-001, EXP-PLAT-001).

pub mod control;
pub mod corpus;
pub mod digest;
pub mod git;
pub mod grading;
pub mod host;
pub mod labels;
pub mod proxy;
pub mod sandbox;
pub mod seal;
pub mod secrets;
pub mod send;
pub mod session;
pub mod transcript;
pub mod usage;

/// Errors are messages for a person. Callers add the file or run they concern.
pub type Result<T> = std::result::Result<T, String>;
