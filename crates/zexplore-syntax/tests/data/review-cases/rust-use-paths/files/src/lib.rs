pub mod a;
pub mod kinds {
    pub enum State { On }
    pub enum Stated { On }
    pub mod deep { pub struct Item; }
}
pub use a::Thing;
use kinds::State::On;
use kinds::{Stated as Other, deep::Item};
use kinds::deep::*;
