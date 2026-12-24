pub mod inner {
    pub mod sub { pub fn load() {} }
    pub mod sum { pub fn load() {} }
}
pub mod outer {
    pub fn sub() {}
    pub use crate::inner::*;
}
pub mod user {
    use crate::outer::*;
    pub fn f() { sub::load(); sum::load(); sub(); }
}
pub fn g() { crate::outer::sum::load(); }
pub mod one { pub mod both { pub fn load() {} } }
pub mod two { pub struct both; impl both { pub fn load() {} } }
pub mod either { pub use crate::one::*; pub use crate::two::*; }
pub mod chooser { use crate::either::*; pub fn h() { both::load(); } }
