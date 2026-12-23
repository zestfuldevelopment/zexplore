#[macro_use]
mod m;
pub fn f() {
    vec![1];
    check!();
}
macro_rules! vec { () => {} }
macro_rules! check { () => {} }
