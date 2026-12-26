//! The committed list, the left-out names and the lock file.
use std::collections::BTreeMap;
use zexplore_perf::request::{Operation, read};

const LIST: &str = include_str!("../../queries.json");
const LEFT_OUT: &str = include_str!("../../left-out.json");

#[test]
fn exp_perf_001_the_left_out_names_are_counted_requests_and_50_remain() {
    let left: BTreeMap<String, String> = serde_json::from_str(LEFT_OUT).unwrap();
    let repositories = read(LIST).unwrap();
    assert_eq!(repositories.len(), 9);
    let mut named = 0;
    for repository in &repositories {
        assert_eq!((repository.warmup.len(), repository.timed.len()), (10, 75));
        let mut remain = 0;
        for request in &repository.timed {
            if left.contains_key(&request.id) {
                assert!(request.counted, "{}", request.id);
                assert_ne!(request.operation, Operation::Search, "{}", request.id);
                named += 1;
            } else if request.counted {
                remain += 1;
            }
        }
        assert!(remain >= 50, "{}: {remain}", repository.id);
    }
    assert_eq!(named, left.len(), "a name is in no list");
}

fn versions(lock: &str) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in lock.split("[[package]]").skip(1) {
        let field = |name: &str| {
            let line = package.lines().find(|l| l.starts_with(name)).unwrap();
            line.split('"').nth(1).unwrap().to_string()
        };
        found
            .entry(field("name = "))
            .or_default()
            .push(field("version = "));
    }
    found
}

/// The timed engine is built from the same versions as the product.
#[test]
fn exp_perf_001_the_lock_takes_every_version_from_the_root_lock() {
    let root = versions(include_str!("../../../../Cargo.lock"));
    let own = versions(include_str!("../Cargo.lock"));
    for (name, found) in &own {
        if name == "zexplore-perf" {
            continue;
        }
        let known = root
            .get(name)
            .unwrap_or_else(|| panic!("{name} is not in the root lock"));
        assert!(
            found.iter().all(|v| known.contains(v)),
            "{name} {found:?}, root {known:?}"
        );
    }
    for name in ["tree-sitter", "tree-sitter-rust", "rusqlite", "zexplore"] {
        assert!(own.contains_key(name), "{name}");
    }
}
