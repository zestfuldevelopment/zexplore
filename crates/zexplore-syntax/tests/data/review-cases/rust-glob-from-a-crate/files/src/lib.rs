pub mod fallback { pub mod sub { pub fn load() {} } pub mod sum { pub fn load() {} } }
pub mod outer { pub fn sub() {} pub use mio::*; }
pub mod further { pub use crate::outer::*; }
pub fn f() {
    use crate::fallback::*;
    {
        use crate::outer::*;
        sub::load();
        sum::load();
        sub();
    }
    {
        use crate::further::*;
        sub::load();
        sub();
    }
    sub::load();
}
pub fn g() { outer::sub::load(); outer::sub(); further::sub::load(); outer::other(); }
