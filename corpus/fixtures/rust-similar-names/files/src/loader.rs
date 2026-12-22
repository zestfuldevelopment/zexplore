use crate::config::{self, parse_config};
use crate::{legacy, parse_legacy_config};

pub fn load(text: &str) -> usize {
    parse_config(text)
}

pub fn reload(text: &str) -> usize {
    config::parse_config(text)
}

pub fn start(text: &str) -> usize {
    load(text) + reload(text)
}

pub fn migrate(text: &str) -> usize {
    parse_legacy_config(text)
}

pub fn shadowed(text: &str) -> usize {
    let parse_config = |value: &str| value.len();
    parse_config(text)
}

pub fn load_all(lines: &[&str]) -> Vec<usize> {
    lines.iter().copied().map(parse_config).collect()
}

pub fn run(parser: fn(&str) -> usize, text: &str) -> usize {
    parser(text)
}

pub fn run_legacy(text: &str) -> usize {
    run(legacy::parse_config, text)
}

pub fn run_line(text: &str) -> usize {
    run(config::parse_config_line, text)
}
