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
use kinds::{deep::{self as e}};
use crate::{kinds::{deep::{self}}};
fn g(q: e::Query, r: deep::Quern) {}
pub mod outer { pub mod mid { pub mod leaf { pub struct Item; pub struct Itex; } } }
use outer::{mid::{leaf::{self, Item}}};
use crate::{outer::{mid::{leaf::{self as f, Itex as G}}}};
fn h(a: leaf::Item, b: f::Itex, c: Item, d: G) {}
mod globbed {
    use crate::{outer::{mid::{*}}};
    fn i(e: leaf::Itex) {}
}
