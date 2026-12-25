//! What one source file states, taken from its bytes alone, and how those facts resolve.
//!
//! This crate opens no files and knows no database. Callers pass bytes in, and the resolver will
//! ask for other files' definitions through a trait. `tests/dependencies.rs` keeps SQLite out.

mod closed;
mod computed;
pub mod edges;
pub mod evidence;
pub mod facts;
pub mod lang;
mod passed_on;
pub mod resolve;
pub mod written;
