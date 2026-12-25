//! An exact search of the same files, which shares no code with the engine. The rules for what
//! can be searched are those of `search` in docs/architecture.md.
use std::path::Path;

/// A larger file is not searched.
pub const LARGEST: u64 = 16 << 20;

/// A path with `/`, a line and a byte column, both from 1.
pub type Place = (String, u64, u64);

/// Every file below `root` with its path relative to it, sorted by the bytes of the path. Links are
/// left out.
pub fn files(_root: &Path) -> Result<Vec<String>, String> {
    todo!()
}

/// The first `most` places of `text`, in the order of the files.
pub fn search(_root: &Path, _text: &str, _most: usize) -> Result<Vec<Place>, String> {
    todo!()
}
