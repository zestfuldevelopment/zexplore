//! Times the listing of one worktree. `cargo run --release --example change_check -- <dir>`
use std::time::Instant;
use zexplore_index::worktree::{Known, Scope, Worktree};

fn main() {
    let root = std::env::args_os().nth(1).expect("a worktree");
    let worktree = Worktree {
        root: root.into(),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let mut known = Known::default();
    let start = Instant::now();
    let first = worktree.check(None, &mut known).expect("a listing");
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!("first pass: {ms:.1} ms, {} files read", known.files_read);
    println!("{} entries, {:?}", first.entries.len(), first.content_state);
    for (what, warm) in [("check", true), ("read every byte", false)] {
        let mut ms = Vec::new();
        for _ in 0..50 {
            let start = Instant::now();
            let listing = if warm {
                worktree.check(None, &mut known)
            } else {
                known = Known::default();
                worktree.check(None, &mut known)
            };
            ms.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(listing.expect("a listing"), first);
        }
        ms.sort_by(f64::total_cmp);
        println!(
            "{what}: median {:.1} ms, p95 {:.1}, min {:.1}, max {:.1}, {} files read",
            ms[24], ms[47], ms[0], ms[49], known.files_read
        );
    }
}
