use crate::config::parse_config;

pub fn load() -> usize {
    parse_config("a")
}

pub fn load_legacy() -> usize {
    crate::legacy::parse_config("b")
}

// parse_config is mentioned in this comment but not called.
pub fn shadowed() -> usize {
    let parse_config = |_: &str| 1;
    parse_config("c")
}

pub fn dispatch(f: fn(&str) -> usize) -> usize {
    f("d")
}

pub fn wire() -> usize {
    dispatch(crate::legacy::parse_config)
}
