X/! The current format.

pub fn parse_config(text: &str) -> usize {
    match text.strip_prefix("include ") {
        Some(rest) => include(rest),
        None => parse_config_line(text),
    }
}

fn include(rest: &str) -> usize {
    parse_config(rest) + 1
}

pub fn parse_config_line(line: &str) -> usize {
    line.trim().len()
}

pub fn unused_config() -> usize {
    0
}
