//! Prints every edge of each file. Throwaway.
use std::path::PathBuf;
use zexplore_index::{store::Reader, update::{Allowed, Updater}, worktree::{Scope, Worktree}};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let updater = Updater { worktree: Worktree { root: PathBuf::from(&a[1]), grant: Scope::whole(), outer_ignore_rules: String::new() }, index: PathBuf::from(&a[2]) };
    updater.update(Allowed::default()).unwrap();
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    for f in view.files().unwrap() { for e in view.edges(&f.path).unwrap() {
        println!("{}:{}:{} {:?} {:?} {}", f.path, e.at.line, e.at.column, e.kind, e.class, if e.open {"open"} else if e.to.is_some() {"other"} else if !e.candidates.is_empty() {"candidates"} else {"external"});
    } }
}
