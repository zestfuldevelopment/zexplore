//! Which `definitions` and `references` requests ask for a name that is no symbol. This is decided
//! from the source alone, never from an answer.
use crate::request::Request;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Definition,
    /// `type X` inside an import or export.
    Import,
    /// `mod x;`, whose body is another file.
    ModWithoutBody,
    /// `&'static str`, read as `static str`.
    StaticLifetime,
    Comment,
}

/// A line where a defining word stands before the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub kind: Kind,
    pub path: String,
    pub line: u64,
    pub text: String,
}

/// The lines of one file. A file in no supported language has none.
pub fn hits(_path: &str, _source: &str, _name: &str) -> Vec<Hit> {
    todo!()
}

/// The counted requests without a definition on any line, each with the lines that the scan would
/// have seen. `sources` are pairs of path and text.
pub fn without_definition(
    _requests: &[Request],
    _sources: &[(String, String)],
) -> BTreeMap<String, Vec<Hit>> {
    todo!()
}

/// Fails unless the list of one repository names exactly the requests that the source shows.
pub fn agrees(
    _listed: &BTreeMap<String, String>,
    _found: &BTreeMap<String, Vec<Hit>>,
    _requests: &[Request],
) -> Result<(), String> {
    todo!()
}
