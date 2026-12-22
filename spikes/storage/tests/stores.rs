//! Runs every candidate store against the same labelled fixture and the in-memory oracle.
use storage_spike::{model::*, paths, store::*};

struct Dir(std::path::PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("zexplore-spike-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(path: &str, defs: &[(&str, &str, u32)], refs: &[(usize, &str, u32)]) -> FileFacts {
    FileFacts {
        path: path.into(),
        defs: defs
            .iter()
            .map(|(q, n, l)| DefFact { qual: q.to_string(), name: n.to_string(), start: *l, end: l + 3 })
            .collect(),
        refs: refs.iter().map(|(f, k, l)| RefFact { from: *f, key: k.to_string(), line: *l }).collect(),
    }
}

/// Labels, written by hand before running any store:
/// - `json::parse_config` and `toml::parse_config` share a short name. `json::parse_configs`
///   differs by one letter.
/// - `json::parse_config` has two callers: `app::start` (app.rs:2) and `json::parse_configs`
///   (json.rs:12). `toml::parse_config` has one: `app::reload` (app.rs:7).
/// - app.rs:8 calls a bare `parse_config`. Two definitions answer, so the edge is ambiguous.
/// - app.rs:9 calls through a handler table. Nothing answers to it, so it is unresolved.
fn fixture() -> Vec<FileFacts> {
    vec![
        file("src/json.rs", &[("json::parse_config", "parse_config", 1), ("json::parse_configs", "parse_configs", 10)], &[(1, "json::parse_config", 12)]),
        file("src/toml.rs", &[("toml::parse_config", "parse_config", 1)], &[]),
        file(
            "src/app.rs",
            &[("app::start", "start", 1), ("app::reload", "reload", 6)],
            &[(0, "json::parse_config", 2), (1, "toml::parse_config", 7), (1, "parse_config", 8), (1, "handlers[name]", 9)],
        ),
    ]
}

fn sites(r: &dyn Reader, key: &str) -> Vec<(String, u32)> {
    let syms = r.syms_for_key(key_id(key)).unwrap();
    assert_eq!(syms.len(), 1, "{key}");
    let (hits, truncated) = callers(r, syms[0], 1, 100).unwrap();
    assert!(!truncated);
    hits.into_iter().map(|h| (h.path, h.line)).collect()
}
fn at(v: &[(&str, u32)]) -> Vec<(String, u32)> {
    v.iter().map(|(p, l)| (p.to_string(), *l)).collect()
}

fn for_each_store(tag: &str, facts: &[FileFacts], f: impl Fn(&str, &mut dyn Store)) {
    for kind in KINDS {
        let dir = Dir::new(&format!("{tag}-{kind}"));
        let mut s = open(kind, &dir.0, Mode::ReadWrite).unwrap();
        s.replace_all(&resolve_all(facts), 1).unwrap();
        f(kind, &mut *s);
    }
}

#[test]
fn exp_fresh_001_labelled_fixture_and_edits() {
    for_each_store("fixture", &fixture(), |kind, s| {
        {
            let r = s.snapshot().unwrap();
            assert_eq!(sites(&*r, "json::parse_config"), at(&[("src/app.rs", 2), ("src/json.rs", 12)]), "{kind}");
            assert_eq!(sites(&*r, "toml::parse_config"), at(&[("src/app.rs", 7)]), "{kind}");
            assert_eq!(lookup(&*r, "parse_config").unwrap().len(), 2, "{kind}");
            let class = |line| r.export().unwrap().refs.iter().find(|x| x.line == line).unwrap().class;
            assert_eq!((class(8), class(9)), (AMBIGUOUS, UNRESOLVED), "{kind}");
        }
        // Deleting toml.rs breaks one edge and settles the ambiguous one, in a file nobody edited.
        let gone = Delta { deletes: vec!["src/toml.rs".into()], ..Delta::default() };
        s.write(&mut |tx| { apply(tx, &gone, 2); }).unwrap();
        {
            let r = s.snapshot().unwrap();
            assert!(lookup(&*r, "toml::parse_config").unwrap().is_empty(), "{kind}");
            assert_eq!(sites(&*r, "json::parse_config"), at(&[("src/app.rs", 2), ("src/app.rs", 8), ("src/json.rs", 12)]), "{kind}");
        }
        // Renaming the definition leaves every caller unresolved rather than pointing at a ghost.
        let mut json = fixture().remove(0);
        json.defs[0] = DefFact { qual: "json::read_config".into(), name: "read_config".into(), start: 1, end: 4 };
        let renamed = Delta { upserts: vec![json], ..Delta::default() };
        s.write(&mut |tx| { apply(tx, &renamed, 3); }).unwrap();
        {
            let r = s.snapshot().unwrap();
            assert!(lookup(&*r, "json::parse_config").unwrap().is_empty(), "{kind}");
            assert!(sites(&*r, "json::read_config").is_empty(), "{kind}");
        }
        // Bringing both back must repair references that had found nothing.
        let back = Delta { upserts: fixture()[..2].to_vec(), ..Delta::default() };
        s.write(&mut |tx| { apply(tx, &back, 4); }).unwrap();
        let r = s.snapshot().unwrap();
        assert_eq!(digest(&r.export().unwrap()), digest(&resolve_all(&fixture())), "{kind}");
    });
}

/// Random edits, renames, deletions and additions. After each, every store must equal a clean
/// build, and a truncated query must return the same rows in the same order (EXP-DET-001).
#[test]
fn exp_det_002_incremental_equals_clean() {
    let n = 60;
    for_each_store("det", &make_repo(n, 5), |kind, s| {
        let mut now: std::collections::BTreeMap<String, FileFacts> =
            make_repo(n, 5).into_iter().map(|f| (f.path.clone(), f)).collect();
        let mut rng = Rng(11);
        for g in 2..=40 {
            let mut delta = make_delta(n, 5, g, 3, g % 2 == 0);
            if g % 4 == 0 {
                let victim = path_of(rng.below(n));
                delta.upserts.retain(|f| f.path != victim);
                delta.deletes.push(victim);
            }
            for p in &delta.deletes {
                now.remove(p);
            }
            for f in &delta.upserts {
                now.insert(f.path.clone(), f.clone());
            }
            s.write(&mut |tx| { apply(tx, &delta, g); }).unwrap();
            let r = s.snapshot().unwrap();
            assert_eq!(check_canaries(&*r).unwrap(), g);
            // Discovery order must not matter either, so the clean build sees files reversed.
            let facts: Vec<FileFacts> = now.values().rev().cloned().collect();
            let clean_rows = resolve_all(&facts);
            assert_eq!(digest(&r.export().unwrap()), digest(&clean_rows), "{kind} generation {g}");
            if g % 10 == 0 {
                let dir = Dir::new(&format!("clean-{kind}-{g}"));
                let mut c = open(kind, &dir.0, Mode::ReadWrite).unwrap();
                c.replace_all(&clean_rows, g).unwrap();
                let c = c.snapshot().unwrap();
                for f in now.values().step_by(9) {
                    let sym = clean_rows.defs.iter().find(|d| d.qual == key_id(&f.defs[0].qual)).unwrap().sym;
                    let q = |r: &dyn Reader| callers(r, sym, 3, 7).unwrap();
                    assert_eq!(q(&*r), q(&*c), "{kind} generation {g}");
                }
            }
        }
    });
}

#[test]
fn exp_plat_002_spellings_stay_distinct() {
    // e-acute as one code point and as two, a case pair, and a path with a space.
    let names = ["src/caf\u{e9}.rs", "src/cafe\u{301}.rs", "src/Main.rs", "src/main.rs", "my src/a.rs"];
    let facts: Vec<FileFacts> = names.iter().enumerate().map(|(i, p)| file(p, &[(&format!("m{i}::f"), "f", 1)], &[])).collect();
    for_each_store("paths", &facts, |kind, s| {
        let r = s.snapshot().unwrap();
        let mut got: Vec<String> = lookup(&*r, "f").unwrap().into_iter().map(|h| h.0).collect();
        got.sort();
        let mut want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(got, want, "{kind}");
    });
    let c = paths::collisions(names);
    assert_eq!(c, vec![vec!["src/cafe\u{301}.rs", "src/caf\u{e9}.rs"], vec!["src/Main.rs", "src/main.rs"]]);
}

#[test]
fn exp_res_001_no_generation_is_an_error_not_an_empty_answer() {
    for kind in KINDS {
        let dir = Dir::new(&format!("empty-{kind}"));
        drop(open(kind, &dir.0, Mode::ReadWrite).unwrap());
        let r = open(kind, &dir.0, Mode::ReadOnly).and_then(|s| s.snapshot()?.generation());
        assert!(r.is_err(), "{kind}: {r:?}");
    }
}
