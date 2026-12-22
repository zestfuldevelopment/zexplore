//! The old format.

pub fn parse_config(text: &str) -> usize {
    text.len()
}

pub fn check(text: &str) -> bool {
    // parse_config("in a comment") is not a call.
    let label = "parse_config(text)";
    parse_config(text) < label.len()
}
