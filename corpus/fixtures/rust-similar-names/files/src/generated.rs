macro_rules! define_parser {
    ($name:ident) => {
        pub fn $name(text: &str) -> usize {
            crate::legacy::parse_config(text)
        }
    };
}

define_parser!(parse_config_fast);

pub fn use_generated(text: &str) -> usize {
    parse_config_fast(text)
}

pub fn describe(text: &str) -> String {
    format!("{}", crate::config::parse_config(text))
}
