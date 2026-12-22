//! Synthetic fixture. Two functions share the name of the parser.

pub mod config;
pub mod generated;
pub mod legacy;
pub mod loader;
pub mod source;

pub use config::parse_config;
pub use legacy::parse_config as parse_legacy_config;
