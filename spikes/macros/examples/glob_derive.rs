mod a { pub use pm::Clone; }
mod b { use super::a::*; #[derive(Clone)] pub struct T; }
fn main() {}
