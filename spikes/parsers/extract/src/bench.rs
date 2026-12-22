//! Timing and incremental-reparse measurements. Single host; not comparable across hosts.

use crate::lang::{self, Lang};
use crate::project::{self, SourceFile};
use crate::resolve::{Project, Tier};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::Instant;
use tree_sitter::{InputEdit, Node, Point, Tree};

// Both follow protocol §4.8.
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        0.0
    } else {
        (v[(n - 1) / 2] + v[n / 2]) / 2.0
    }
}

fn p95(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        0.0
    } else {
        v[(v.len() * 95).div_ceil(100) - 1]
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|l| {
        l.strip_prefix("VmHWM:")?
            .trim()
            .strip_suffix(" kB")?
            .parse()
            .ok()
    })
}

fn parse_all(files: &[&SourceFile]) {
    for f in files {
        black_box(f.lang.parser().parse(&f.bytes, None));
    }
}

/// Insert one comment line at the start of the middle line and reparse.
fn edited(file: &SourceFile) -> (Vec<u8>, InputEdit) {
    let lines: Vec<usize> = std::iter::once(0)
        .chain(
            file.bytes
                .iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i + 1),
        )
        .collect();
    let row = lines.len() / 2;
    let at = lines[row];
    let text: &[u8] = if file.lang == Lang::Python {
        b"# edit\n"
    } else {
        b"// edit\n"
    };
    let mut bytes = file.bytes.clone();
    bytes.splice(at..at, text.iter().copied());
    let start = Point { row, column: 0 };
    let edit = InputEdit {
        start_byte: at,
        old_end_byte: at,
        new_end_byte: at + text.len(),
        start_position: start,
        old_end_position: start,
        new_end_position: Point {
            row: row + 1,
            column: 0,
        },
    };
    (bytes, edit)
}

/// Every node, in order: kind, byte range, positions, and error flags.
fn same_tree(a: &Tree, b: &Tree) -> bool {
    let (mut x, mut y) = (a.walk(), b.walk());
    let shape = |n: Node| {
        let flags = (n.is_named(), n.is_missing(), n.is_error(), n.child_count());
        (n.kind_id(), n.range(), flags)
    };
    // A cursor walk, not recursion: trees of hostile input can be very deep.
    loop {
        if shape(x.node()) != shape(y.node()) {
            return false;
        }
        if x.goto_first_child() {
            y.goto_first_child();
            continue;
        }
        loop {
            if x.goto_next_sibling() {
                y.goto_next_sibling();
                break;
            }
            if !x.goto_parent() {
                return true;
            }
            y.goto_parent();
        }
    }
}

fn incremental(files: &[&SourceFile]) -> Value {
    let step = (files.len() / 200).max(1);
    let (mut full, mut again, mut sampled, mut differ, mut differ_on_clean) =
        (Vec::new(), Vec::new(), 0, 0, 0);
    for f in files.iter().step_by(step) {
        let mut parser = f.lang.parser();
        let Some(mut old) = parser.parse(&f.bytes, None) else {
            continue;
        };
        let (bytes, edit) = edited(f);
        old.edit(&edit);
        let t = Instant::now();
        let new = parser.parse(&bytes, Some(&old)).expect("incremental parse");
        again.push(ms(t));
        let t = Instant::now();
        let fresh = f.lang.parser().parse(&bytes, None).expect("full parse");
        full.push(ms(t));
        sampled += 1;
        if !same_tree(&new, &fresh) {
            differ += 1;
            differ_on_clean += u32::from(!fresh.root_node().has_error());
        }
    }
    json!({
        "files_sampled": sampled,
        "full_reparse_ms_median": median(full.clone()), "full_reparse_ms_p95": p95(full),
        "incremental_ms_median": median(again.clone()), "incremental_ms_p95": p95(again),
        "trees_differing_from_fresh_parse": differ,
        "of_which_fresh_parse_had_no_errors": differ_on_clean,
    })
}

pub fn run(tree: &project::Tree, reps: usize, threads: usize) -> Value {
    let mut langs: BTreeMap<&str, Vec<&SourceFile>> = BTreeMap::new();
    for f in &tree.files {
        langs.entry(f.lang.family()).or_default().push(f);
    }
    let mut report = serde_json::Map::new();
    for (lang, files) in &langs {
        let bytes: usize = files.iter().map(|f| f.bytes.len()).sum();
        let lines: usize = files
            .iter()
            .map(|f| f.bytes.iter().filter(|b| **b == b'\n').count())
            .sum();
        let (mut hash, mut parse, mut extract, mut parallel) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut errors, mut error_files, mut opaque, mut defs, mut occs, mut imports) =
            (0u64, 0, 0u64, 0, 0, 0);
        let mut truncated_files = 0;
        for rep in 0..reps {
            let t = Instant::now();
            for f in files {
                black_box(Sha256::digest(&f.bytes));
            }
            hash.push(ms(t));
            let t = Instant::now();
            parse_all(files);
            parse.push(ms(t));
            let t = Instant::now();
            for f in files {
                let facts = project::parse_one(f);
                if rep == 0 {
                    errors += u64::from(facts.parse_errors);
                    error_files += usize::from(facts.parse_errors > 0);
                    opaque += u64::from(facts.opaque_macro_calls);
                    truncated_files += usize::from(facts.truncated_subtrees > 0);
                    defs += facts.defs.len();
                    occs += facts.occurrences.len();
                    imports += facts.imports.len();
                }
            }
            extract.push(ms(t));
            let t = Instant::now();
            std::thread::scope(|s| {
                for chunk in 0..threads {
                    let files = &files;
                    s.spawn(move || {
                        for f in files.iter().skip(chunk).step_by(threads) {
                            black_box(project::parse_one(f));
                        }
                    });
                }
            });
            parallel.push(ms(t));
        }
        report.insert(
            lang.to_string(),
            json!({
                "files": files.len(), "bytes": bytes, "lines": lines,
                "sha256_all_ms_median": median(hash),
                "parse_1_thread_ms_median": median(parse),
                "parse_extract_1_thread_ms_median": median(extract),
                "parse_extract_n_threads_ms_median": median(parallel),
                "files_with_parse_errors": error_files, "error_nodes": errors,
                "definitions": defs, "occurrences": occs, "imports": imports,
                "opaque_macro_calls": opaque, "files_with_depth_truncation": truncated_files,
                "incremental": incremental(files),
            }),
        );
    }
    let facts: Vec<_> = tree
        .files
        .iter()
        .map(|f| (f.lang, project::parse_one(f)))
        .collect();
    let project = Project::new(&facts, &tree.crates);
    let mut resolution = serde_json::Map::new();
    for (name, tier) in [("name", Tier::Name), ("scoped", Tier::Scoped)] {
        let t = Instant::now();
        let a = project.analyze(tier);
        resolution.insert(
            name.into(),
            json!({"ms": ms(t), "edges": a.edges.len(), "unresolved": a.unresolved.len()}),
        );
    }
    json!({
        "reps": reps, "threads": threads, "skipped_over_size_limit": tree.skipped_large.len(),
        "languages": report, "resolution": resolution, "peak_rss_kib": peak_rss_kib(),
        "parser_versions": {"tree-sitter": "0.27.3", "tree-sitter-rust": "0.24.2",
            "tree-sitter-typescript": "0.23.2", "tree-sitter-python": "0.25.0"},
    })
}

/// Parse a file and report only what a caller needs to flag partial coverage.
pub fn errors_in(file: &SourceFile) -> u32 {
    file.lang
        .parser()
        .parse(&file.bytes, None)
        .map(|t| lang::count_errors(&t))
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::{Lang, median, p95, same_tree};

    #[test]
    fn exp_perf_002_tree_comparison_sees_ranges() {
        let parse = |s: &str| Lang::Rust.parser().parse(s, None).unwrap();
        let (a, b) = (parse("fn a() {}"), parse("fn abc() {}"));
        assert_eq!(a.root_node().to_sexp(), b.root_node().to_sexp());
        assert!(!same_tree(&a, &b));
        assert!(same_tree(&a, &parse("fn a() {}")));
    }

    /// Protocol §4.8: the median of an even count is the mean of the middle two,
    /// the 95th percentile the value at position ceil(0.95 n) in ascending order.
    #[test]
    fn exp_perf_002_quantiles_follow_the_protocol() {
        let upto = |n: u32| (1..=n).rev().map(f64::from).collect::<Vec<_>>();
        assert_eq!((median(upto(2)), p95(upto(2))), (1.5, 2.0));
        assert_eq!((median(upto(5)), p95(upto(5))), (3.0, 5.0));
        assert_eq!((median(upto(40)), p95(upto(40))), (20.5, 38.0));
        assert_eq!((median(upto(100)), p95(upto(100))), (50.5, 95.0));
    }
}
