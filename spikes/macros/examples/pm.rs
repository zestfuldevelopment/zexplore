extern crate proc_macro;
#[proc_macro_derive(Load)]
pub fn load(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    // Neither name is written where the derive is used.
    "pub fn load_fast() -> i32 { crate::parse_config() }".parse().unwrap()
}
#[proc_macro_derive(Clone)]
pub fn clone(_: proc_macro::TokenStream) -> proc_macro::TokenStream { "".parse().unwrap() }
#[proc_macro_attribute]
pub fn test(_: proc_macro::TokenStream, i: proc_macro::TokenStream) -> proc_macro::TokenStream { i }
