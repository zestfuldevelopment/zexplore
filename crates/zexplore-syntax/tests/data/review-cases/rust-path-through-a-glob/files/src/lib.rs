pub mod outer { pub mod mid {
    pub mod leaf { pub struct Item; pub struct Itex; }
} }
mod plain {
    use crate::outer::mid::*;
    fn i(e: leaf::Itex) {}
}
pub mod sys {
    #[cfg(windows)]
    pub mod doc { pub use mio::windows as pipes; }
    #[cfg(not(windows))]
    pub mod doc { pub mod pipes { pub struct Pipe; pub struct Pipf; } }
}
mod either {
    use crate::sys::doc::*;
    fn j(p: pipes::Pipe) {}
}
