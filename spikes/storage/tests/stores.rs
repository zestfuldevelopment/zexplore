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
            .map(|(q, n, l)| DefFact {
                qual: q.to_string(),
                name: n.to_string(),
                start: *l,
                end: l + 3,
            })
            .collect(),
        refs: refs
            .iter()
            .map(|(f, k, l)| RefFact {
                from: *f,
                key: k.to_string(),
                line: *l,
            })
            .collect(),
        aliases: vec![],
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
        file(
            "src/json.rs",
            &[
                ("json::parse_config", "parse_config", 1),
                ("json::parse_configs", "parse_configs", 10),
            ],
            &[(1, "json::parse_config", 12)],
        ),
        file(
            "src/toml.rs",
            &[("toml::parse_config", "parse_config", 1)],
            &[],
        ),
        file(
            "src/app.rs",
            &[("app::start", "start", 1), ("app::reload", "reload", 6)],
            &[
                (0, "json::parse_config", 2),
                (1, "toml::parse_config", 7),
                (1, "parse_config", 8),
                (1, "handlers[name]", 9),
            ],
        ),
    ]
}

fn sites(r: &dyn Reader, key: &str) -> Vec<(String, u32)> {
    let mut syms = r.syms_for_key(key_id(key)).unwrap();
    syms.retain(|s| !is_alias(*s));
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
            assert_eq!(
                sites(&*r, "json::parse_config"),
                at(&[("src/app.rs", 2), ("src/json.rs", 12)]),
                "{kind}"
            );
            assert_eq!(
                sites(&*r, "toml::parse_config"),
                at(&[("src/app.rs", 7)]),
                "{kind}"
            );
            assert_eq!(lookup(&*r, "parse_config").unwrap().len(), 2, "{kind}");
            let class = |line| {
                r.export()
                    .unwrap()
                    .refs
                    .iter()
                    .find(|x| x.line == line)
                    .unwrap()
                    .class
            };
            assert_eq!((class(8), class(9)), (AMBIGUOUS, UNRESOLVED), "{kind}");
        }
        // Deleting toml.rs breaks one edge and settles the ambiguous one, in a file nobody edited.
        let gone = Delta {
            deletes: vec!["src/toml.rs".into()],
            ..Delta::default()
        };
        s.write(&mut |tx| {
            apply(tx, &gone, 2);
        })
        .unwrap();
        {
            let r = s.snapshot().unwrap();
            assert!(
                lookup(&*r, "toml::parse_config").unwrap().is_empty(),
                "{kind}"
            );
            assert_eq!(
                sites(&*r, "json::parse_config"),
                at(&[("src/app.rs", 2), ("src/app.rs", 8), ("src/json.rs", 12)]),
                "{kind}"
            );
        }
        // Renaming the definition leaves every caller unresolved rather than pointing at a ghost.
        let mut json = fixture().remove(0);
        json.defs[0] = DefFact {
            qual: "json::read_config".into(),
            name: "read_config".into(),
            start: 1,
            end: 4,
        };
        let renamed = Delta {
            upserts: vec![json],
            ..Delta::default()
        };
        s.write(&mut |tx| {
            apply(tx, &renamed, 3);
        })
        .unwrap();
        {
            let r = s.snapshot().unwrap();
            assert!(
                lookup(&*r, "json::parse_config").unwrap().is_empty(),
                "{kind}"
            );
            assert!(sites(&*r, "json::read_config").is_empty(), "{kind}");
        }
        // Bringing both back must repair references that had found nothing.
        let back = Delta {
            upserts: fixture()[..2].to_vec(),
            ..Delta::default()
        };
        s.write(&mut |tx| {
            apply(tx, &back, 4);
        })
        .unwrap();
        let r = s.snapshot().unwrap();
        assert_eq!(
            digest(&r.export().unwrap()),
            digest(&resolve_all(&fixture())),
            "{kind}"
        );
    });
}

/// Random edits, renames, deletions and additions. After each, every store must equal a clean
/// build, and a truncated query must return the same rows in the same order (EXP-DET-001).
#[test]
fn exp_det_002_incremental_equals_clean() {
    let n = 60;
    // A file that is never edited calls eight re-exports, which are pointed elsewhere at random.
    let key = |i: usize, d: usize| make_file(i, n, 5, 0).defs[d].qual.clone();
    let facade = |rng: &mut Rng| {
        let pairs: Vec<(String, String)> = (0..8)
            .map(|i| {
                let to = if rng.below(4) == 0 {
                    format!("api::k{}", rng.below(8))
                } else {
                    key(rng.below(n), rng.below(6))
                };
                (format!("api::k{i}"), to)
            })
            .collect();
        alias(
            "src/api.rs",
            &pairs
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect::<Vec<_>>(),
        )
    };
    let mut start = make_repo(n, 5);
    start.push(facade(&mut Rng(1)));
    let calls: Vec<String> = (0..8).map(|i| format!("api::k{i}")).collect();
    let calls: Vec<(usize, &str, u32)> = calls
        .iter()
        .enumerate()
        .map(|(i, k)| (0, k.as_str(), i as u32 + 2))
        .collect();
    start.push(file(
        "src/importer.rs",
        &[("importer::main", "main", 1)],
        &calls,
    ));
    for_each_store("det", &start, |kind, s| {
        let mut now: std::collections::BTreeMap<String, FileFacts> =
            start.iter().map(|f| (f.path.clone(), f.clone())).collect();
        let mut rng = Rng(11);
        for g in 2..=40 {
            let mut delta = make_delta(n, 5, g, 3, g % 2 == 0);
            if g % 3 == 0 {
                delta.upserts.push(facade(&mut rng));
            }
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
            s.write(&mut |tx| {
                apply(tx, &delta, g);
            })
            .unwrap();
            let r = s.snapshot().unwrap();
            assert_eq!(check_canaries(&*r).unwrap(), g);
            // Discovery order must not matter either, so the clean build sees files reversed.
            let facts: Vec<FileFacts> = now.values().rev().cloned().collect();
            let clean_rows = resolve_all(&facts);
            assert_eq!(
                digest(&r.export().unwrap()),
                digest(&clean_rows),
                "{kind} generation {g}"
            );
            if g % 10 == 0 {
                let dir = Dir::new(&format!("clean-{kind}-{g}"));
                let mut c = open(kind, &dir.0, Mode::ReadWrite).unwrap();
                c.replace_all(&clean_rows, g).unwrap();
                let c = c.snapshot().unwrap();
                for f in now.values().step_by(9) {
                    let sym = clean_rows
                        .defs
                        .iter()
                        .find(|d| d.qual == key_id(&f.defs[0].qual))
                        .unwrap()
                        .sym;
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
    let names = [
        "src/caf\u{e9}.rs",
        "src/cafe\u{301}.rs",
        "src/Main.rs",
        "src/main.rs",
        "my src/a.rs",
    ];
    let facts: Vec<FileFacts> = names
        .iter()
        .enumerate()
        .map(|(i, p)| file(p, &[(&format!("m{i}::f"), "f", 1)], &[]))
        .collect();
    for_each_store("paths", &facts, |kind, s| {
        let r = s.snapshot().unwrap();
        let mut got: Vec<String> = lookup(&*r, "f").unwrap().into_iter().map(|h| h.0).collect();
        got.sort();
        let mut want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(got, want, "{kind}");
    });
    let c = paths::collisions(names);
    assert_eq!(
        c,
        vec![
            vec!["src/cafe\u{301}.rs", "src/caf\u{e9}.rs"],
            vec!["src/Main.rs", "src/main.rs"]
        ]
    );
}

#[test]
fn exp_res_001_no_generation_is_an_error_not_an_empty_answer() {
    for kind in KINDS {
        let dir = Dir::new(&format!("empty-{kind}"));
        drop(open(kind, &dir.0, Mode::ReadWrite).unwrap());
        let r = open(kind, &dir.0, Mode::ReadOnly).and_then(|s| s.snapshot()?.generation());
        assert!(r.is_err_and(|e| e.is::<Unpublished>()), "{kind}");
    }
}

fn alias(path: &str, pairs: &[(&str, &str)]) -> FileFacts {
    let aliases = pairs.iter().enumerate().map(|(i, (k, t))| AliasFact {
        key: k.to_string(),
        target: t.to_string(),
        line: i as u32 + 1,
    });
    FileFacts {
        path: path.into(),
        aliases: aliases.collect(),
        ..FileFacts::default()
    }
}

/// `importer.rs` calls `api::run`, a re-export of `facade::run`, which re-exports `a::run`. The
/// facade is then pointed at `b::run`. Its own names do not change and the importer is not edited,
/// so only the mapping says that the call now reaches `b::run`.
#[test]
fn exp_fresh_001_retargeted_re_export_rebinds_an_unchanged_importer() {
    let base = |facade: &[(&str, &str)]| {
        vec![
            file("src/a.rs", &[("a::run", "run", 1)], &[]),
            file("src/b.rs", &[("b::run", "run", 1)], &[]),
            alias("src/facade.rs", facade),
            alias("src/api.rs", &[("api::run", "facade::run")]),
            file(
                "src/importer.rs",
                &[("importer::main", "main", 1)],
                &[(0, "api::run", 2)],
            ),
        ]
    };
    let to_a = [("facade::run", "a::run")];
    // Retarget, break, form a cycle, restore, and offer both targets at once (ambiguous).
    let steps: [&[(&str, &str)]; 5] = [
        &[("facade::run", "b::run")],
        &[("facade::run", "c::missing")],
        &[("facade::run", "api::run")],
        &to_a,
        &[("facade::run", "a::run"), ("facade::run", "b::run")],
    ];
    for_each_store("alias", &base(&to_a), |kind, s| {
        assert_eq!(
            sites(&*s.snapshot().unwrap(), "a::run"),
            at(&[("src/importer.rs", 2)]),
            "{kind}"
        );
        for (i, step) in steps.iter().enumerate() {
            let g = i as u64 + 2;
            let delta = Delta {
                upserts: vec![alias("src/facade.rs", step)],
                ..Delta::default()
            };
            s.write(&mut |tx| {
                apply(tx, &delta, g);
            })
            .unwrap();
            let r = s.snapshot().unwrap();
            assert_eq!(
                digest(&r.export().unwrap()),
                digest(&resolve_all(&base(step))),
                "{kind} step {i}"
            );
            if i == 0 {
                assert_eq!(
                    sites(&*r, "b::run"),
                    at(&[("src/importer.rs", 2)]),
                    "{kind}"
                );
                assert!(sites(&*r, "a::run").is_empty(), "{kind}");
            }
        }
    });
}

/// A writer that cannot get the lock must fail and must never announce a publication.
#[test]
fn exp_plat_004_blocked_writer_does_not_claim_to_publish() {
    std::thread::scope(|scope| {
        for kind in KINDS {
            scope.spawn(move || {
                let dir = Dir::new(&format!("blocked-{kind}"));
                let mut s = open(kind, &dir.0, Mode::ReadWrite).unwrap();
                s.replace_all(&resolve_all(&make_repo(200, 14)), 1).unwrap();
                s.write(&mut |tx| {
                    tx.set_generation(2);
                    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_storage-spike"))
                        .args([
                            "child-write",
                            dir.0.to_str().unwrap(),
                            kind,
                            "200",
                            "10",
                            "0.1",
                        ])
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .unwrap();
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    // LMDB and redb are still waiting to open the file. The others have given up.
                    let waits = ["lmdb", "redb"].contains(&kind);
                    let gave_up = child.try_wait().unwrap();
                    assert_eq!(gave_up.is_none(), waits, "{kind}: {gave_up:?}");
                    let _ = child.kill();
                    let out = child.wait_with_output().unwrap();
                    let said = String::from_utf8(out.stdout).unwrap();
                    assert_eq!(said.contains("B 2"), !waits, "{kind}: {said}");
                    assert!(
                        !said.contains("P ") && !said.contains("DONE"),
                        "{kind}: {said}"
                    );
                    assert!(!out.status.success(), "{kind}");
                })
                .unwrap();
                assert_eq!(s.snapshot().unwrap().generation().unwrap(), 2, "{kind}");
            });
        }
    });
}
