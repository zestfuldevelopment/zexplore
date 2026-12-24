pub mod sys {
    #[cfg(windows)]
    pub mod doc { pub use mio::windows as pipes; pub use mio::go; }
    #[cfg(not(windows))]
    pub mod doc { pub mod pipes { pub struct Pipe; pub struct Pipf; } pub fn go() {} pub fn gone() {} }
}
pub mod mid { pub use crate::sys::doc::*; }
mod through {
    use crate::mid::*;
    fn j(p: pipes::Pipe) { go(); gone(); }
}
fn k(p: mid::pipes::Pipe) { mid::go(); mid::gone(); sys::doc::go(); }
mod direct {
    use crate::sys::doc::*;
    fn l() { go(); gone(); }
}
mod plain {
    use mio::*;
    use crate::own::*;
    fn m() { ours(); }
}
pub mod own { pub fn ours() {} }
mod split {
    #[cfg(windows)]
    use mio::*;
    #[cfg(not(windows))]
    use crate::own::*;
    fn n() { ours(); }
}
