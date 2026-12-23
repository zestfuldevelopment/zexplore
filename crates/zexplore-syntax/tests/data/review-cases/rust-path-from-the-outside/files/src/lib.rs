pub mod kinds {
    pub enum State { On }
    pub mod deep { pub struct Query; pub struct Quern; }
}
use ::kinds::State;
use ::kinds::{State::On};
use kinds::deep::{self as d};
fn f(opt: Option<u8>) {
    match opt { None::<d::Query> => {} _ => {} }
    let q: d::Quern;
}
