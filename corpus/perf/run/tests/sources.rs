//! The independent search and the source-only check.
mod common;
use common::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use zexplore_perf::leftout::{Kind, agrees, hits, without_definition};
use zexplore_perf::request::Operation::{Definitions, References, Search};
use zexplore_perf::scan::{LARGEST, search};

/// A new folder with these files, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &[u8])]) -> Folder {
        let root =
            std::env::temp_dir().join(format!("zexplore-perf-{name}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for (path, bytes) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        Folder(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn place(path: &str, line: u64, column: u64) -> (String, u64, u64) {
    (path.into(), line, column)
}

#[test]
fn exp_perf_001_the_search_lists_places_in_the_order_of_path_bytes() {
    let folder = Folder::new(
        "order",
        &[
            ("a/b.rs", b"x\n  xx xx\n"),
            ("a.rs", b"xx"),
            ("B.md", b"\xc3\xa9 xx\r\nxx"),
        ],
    );
    let found = search(&folder.0, "xx", 200).unwrap();
    let expected = [
        place("B.md", 1, 4),
        place("B.md", 2, 1),
        place("a.rs", 1, 1),
        place("a/b.rs", 2, 3),
        place("a/b.rs", 2, 6),
    ];
    assert_eq!(found, expected);
    assert_eq!(search(&folder.0, "xx", 2).unwrap(), expected[..2]);
    // Matches do not overlap.
    let folder = Folder::new("overlap", &[("a.rs", b"xxx")]);
    assert_eq!(search(&folder.0, "xx", 200).unwrap(), [place("a.rs", 1, 1)]);
}

#[test]
fn exp_perf_001_the_search_reads_what_the_contract_says() {
    let large = vec![b'n'; LARGEST as usize + 1];
    let folder = Folder::new(
        "kinds",
        &[
            ("wide.rs", b"\xff\xfeneedle"),
            ("data.bin", b"needle\0"),
            ("code.rs", b"needle\0"),
            ("latin.txt", b"\xe9 needle"),
            ("large.txt", &large),
        ],
    );
    let found = search(&folder.0, "needle", 200).unwrap();
    assert_eq!(found, [place("code.rs", 1, 1), place("latin.txt", 1, 3)]);
    // A file that is not UTF-8 is searched for ASCII only.
    let folder = Folder::new("ascii", &[("latin.txt", b"\xe9 \xc3\xa9")]);
    assert!(search(&folder.0, "é", 200).unwrap().is_empty());
}

fn kinds(path: &str, source: &str, name: &str) -> Vec<Kind> {
    hits(path, source, name).iter().map(|h| h.kind).collect()
}

#[test]
fn exp_perf_001_the_source_check_tells_a_definition_from_what_looks_like_one() {
    use Kind::*;
    assert_eq!(kinds("a.rs", "pub fn thing() {}", "thing"), [Definition]);
    assert_eq!(
        kinds("a.rs", "static mut thing: u8 = 0;", "thing"),
        [Definition]
    );
    assert_eq!(kinds("a.rs", "fn r#thing() {}", "thing"), [Definition]);
    assert_eq!(kinds("a.rs", "mod thing;", "thing"), [ModWithoutBody]);
    assert_eq!(kinds("a.rs", "mod thing {}", "thing"), [Definition]);
    assert_eq!(kinds("a.rs", "x: &'static str,", "str"), [StaticLifetime]);
    assert_eq!(kinds("a.rs", "// fn thing", "thing"), [Comment]);
    assert_eq!(kinds("a.rs", "  * struct thing", "thing"), [Comment]);
    assert_eq!(
        kinds("a.rs", "#[cfg(x)] fn thing() {}", "thing"),
        [Definition]
    );
    assert_eq!(kinds("a.py", "# class thing", "thing"), [Comment]);
    assert_eq!(kinds("a.py", "class thing:", "thing"), [Definition]);
    assert_eq!(kinds("a.ts", "function* thing() {}", "thing"), [Definition]);
    assert_eq!(
        kinds("a.ts", "export type thing = 1;", "thing"),
        [Definition]
    );
    assert_eq!(
        kinds("a.ts", "import { a, type thing } from 'x';", "thing"),
        [Import]
    );
    assert_eq!(
        kinds("a.ts", "export {\n  type thing,\n} from 'x';", "thing"),
        [Import]
    );
    assert_eq!(
        kinds("a.ts", "import type thing from 'x';", "thing"),
        [Import]
    );
    assert_eq!(
        kinds("a.ts", "const x = {\n}\ntype thing = 1", "thing"),
        [Definition]
    );
    // Only whole words, and only in a supported language.
    assert!(kinds("a.rs", "fn thing_2() {} xfn thing() {} fn $thing", "thing").is_empty());
    assert!(kinds("a.md", "fn thing", "thing").is_empty());
    let found = hits("a.rs", "\n\n  fn thing() {}  \n", "thing");
    assert_eq!(
        (found[0].line, found[0].text.as_str()),
        (3, "fn thing() {}")
    );
}

#[test]
fn exp_perf_001_only_the_source_leaves_a_request_out() {
    let mut requests = vec![
        request("d1", Definitions),
        request("r1", References),
        request("r2", References),
        request("s1", Search),
        request("d2", Definitions),
    ];
    requests[4].counted = false;
    let source = |path: &str, text: &str| (path.to_string(), text.to_string());
    let sources = [
        source("a.rs", "mod thing;"),
        source("b.rs", "fn thing() {}"),
    ];
    // `references` looks in its own file only.
    let found = without_definition(&requests, &sources);
    assert_eq!(found.keys().collect::<Vec<_>>(), ["r1", "r2"]);
    assert_eq!(found["r1"][0].kind, Kind::ModWithoutBody);
    let listed = |ids: &[&str]| -> BTreeMap<String, String> {
        ids.iter()
            .map(|id| (id.to_string(), "why".to_string()))
            .collect()
    };
    assert!(agrees(&listed(&["r1", "r2"]), &found, &requests).is_ok());
    let missing = agrees(&listed(&["r1"]), &found, &requests).unwrap_err();
    assert!(missing.contains("r2"), "{missing}");
    let extra = agrees(&listed(&["r1", "r2", "d1"]), &found, &requests).unwrap_err();
    assert!(extra.contains("d1"), "{extra}");
}
