//! Evaluation runner for zexplore (EXP-COV-001, EXP-COST-001, EXP-PLAT-001).

pub mod account;
pub mod arms;
pub mod control;
pub mod corpus;
pub mod cost;
pub mod digest;
pub mod freeze;
pub mod git;
pub mod go_ahead;
pub mod grading;
pub mod health;
pub mod host;
pub mod labels;
pub mod ledger;
pub mod limits;
pub mod proxy;
pub mod report;
pub mod sandbox;
pub mod schedule;
pub mod score;
pub mod seal;
pub mod secrets;
pub mod select;
pub mod send;
pub mod session;
pub mod study;
pub mod study_cli;
pub mod transcript;
pub mod usage;

/// Errors are messages for a person. Callers add the file or run they concern.
pub type Result<T> = std::result::Result<T, String>;
