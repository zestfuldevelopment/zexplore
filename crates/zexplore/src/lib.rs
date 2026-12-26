//! The request and result contract of zexplore, and the query engine behind it.
//! See "zexplore request and result contract" in docs/architecture.md.

pub mod engine;
mod records;
pub mod request;
pub mod result;
pub mod supervise;
mod text;
mod unread;
