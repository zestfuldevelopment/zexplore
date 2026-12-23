pub mod a;
pub mod b;
pub struct Query;
pub trait Make { fn make() {} }
pub fn parse<T: Make>() {}
pub fn f() {
    let _ = a::State::On;
    b::State::new();
    a::Context::<Query>::new();
    parse::<Query>();
}
pub fn g<State: Make>() {
    State::make();
}
pub mod inline { pub struct State; }
pub fn h() { let _ = inline::State; }
