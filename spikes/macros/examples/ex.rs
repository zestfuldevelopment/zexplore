#![allow(dead_code, unused_imports, unused_macros)]
fn parse_config() -> i32 { 7 }
// 1. The name of a definition is an argument.
macro_rules! make { ($n:ident) => { fn $n() -> i32 { 1 } } }
make!(parse_config_fast);
// 2. A use is written inside a string.
const LIMIT: i32 = 5;
fn in_string() -> String { format!("{LIMIT}") }
// 3. The body of a macro uses the name, and the caller's file does not show it.
macro_rules! load { () => { parse_config() } }
fn in_body() -> i32 { load!() }
// 4. An import brings another macro with a standard name.
mod other { macro_rules! vec { ($($t:tt)*) => { crate::parse_config() } } pub(crate) use vec; }
mod user { use super::other::vec; pub fn hidden() -> i32 { vec![1, 2] } }
// 5. include! inserts code from another file.
include!("more.txt");
// 6. A standard derive defines a method that is not written.
#[derive(Clone)] struct Text;
// 7. A derive from another crate defines one function and calls another.
#[derive(pm::Load)] struct Any;
// 8. A standard macro inside a macro of the repository gets the name from its caller.
macro_rules! show { ($e:expr) => { println!("{}", $e) } }
fn main() {
    show!(parse_config());
    println!("{} {} {} {} {} {}", parse_config_fast(), in_string(), in_body(), user::hidden(), from_file(), load_fast());
    let _ = Text.clone();
}
