//! The labelled fixture has two functions called `parse_config`:
//!
//! | Site | Names |
//! | --- | --- |
//! | `src/main.py` 1:20, import | `src/config.py#parse_config` |
//! | `src/main.py` 4:5, call in `run` | `src/config.py#parse_config` |
//! | `src/old.py` 1:20, import | `src/legacy.py#parse_config` |
//! | `src/old.py` 3:1, call in the module | `src/legacy.py#parse_config` |
//! | `src/plugin.py` 2:12, call in `load` | not known: `tool.parse_config()` with an untyped `tool` |
//!
//! `setup.cfg` has no code and contains the name.
use super::tests::{Dir, configuration, snapshot, writer};
use super::*;
use std::collections::BTreeSet;
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{Definition, Gaps, Language, Lines, Position, SymbolKind, Token};

type Code = (&'static str, FileFacts, Vec<Edge>);

fn token(text: &str, line: u32, column: u32) -> Token {
    let at = Position { line, column };
    Token {
        text: text.into(),
        at,
    }
}
fn function(name: &str, line: u32) -> Definition {
    Definition {
        kind: SymbolKind::Function,
        name: token(name, line, 5),
        qualified_name: name.into(),
        extent: Lines {
            first: line,
            last: line + 1,
        },
        scope: 0,
        body: None,
    }
}
fn facts(definitions: Vec<Definition>) -> FileFacts {
    FileFacts {
        language: Language::Python,
        definitions,
        scopes: Vec::new(),
        sites: Vec::new(),
        imports: Vec::new(),
        gaps: Gaps::default(),
    }
}
fn target(path: &str, name: &str) -> Target {
    Target {
        path: path.into(),
        qualified_name: name.into(),
    }
}
fn edge(kind: EdgeKind, line: u32, column: u32, from: Option<usize>, outcome: Outcome) -> Edge {
    let class = match outcome {
        Outcome::Unresolved { .. } => EvidenceClass::Unresolved,
        _ => EvidenceClass::Syntactic,
    };
    Edge {
        kind,
        name: token("parse_config", line, column),
        from,
        outcome,
        class,
    }
}
fn exact(path: &str) -> Outcome {
    let to = target(path, "parse_config");
    Outcome::Exact { to }
}
fn untyped(candidates: &[&str]) -> Outcome {
    Outcome::Unresolved {
        reason: Reason::UntypedReceiver,
        candidates: candidates
            .iter()
            .map(|path| target(path, "parse_config"))
            .collect(),
        complete: false,
    }
}
fn code() -> Vec<Code> {
    use EdgeKind::{Calls, Imports};
    let both = ["src/legacy.py", "src/config.py"];
    vec![
        (
            "src/config.py",
            facts(vec![function("parse_config", 3)]),
            vec![],
        ),
        (
            "src/legacy.py",
            facts(vec![function("parse_config", 7)]),
            vec![],
        ),
        (
            "src/main.py",
            facts(vec![function("run", 3)]),
            vec![
                edge(Calls, 4, 5, Some(0), exact("src/config.py")),
                edge(Imports, 1, 20, None, exact("src/config.py")),
            ],
        ),
        (
            "src/old.py",
            facts(vec![]),
            vec![
                edge(Imports, 1, 20, None, exact("src/legacy.py")),
                edge(Calls, 3, 1, None, exact("src/legacy.py")),
            ],
        ),
        (
            "src/plugin.py",
            facts(vec![function("load", 1)]),
            vec![edge(Calls, 2, 12, Some(0), untyped(&both))],
        ),
    ]
}
fn stored(path: &str) -> StoredFile {
    StoredFile {
        path: path.into(),
        sha256: Some(configuration()),
        check_record: format!("record of {path}"),
    }
}
fn put(update: &Update, code: &[Code]) -> Result<(), OpenError> {
    for (path, facts, _) in code {
        update.put_file(&stored(path), Some(facts))?;
    }
    for (path, facts, edges) in code {
        update.put_edges(path, facts, edges)?;
    }
    Ok(())
}
fn build(dir: &Dir, code: &[Code]) -> Writer {
    let mut w = writer(dir);
    w.publish(&snapshot("1"), Some("context"), |update| {
        put(update, code)?;
        update.put_file(&stored("setup.cfg"), None)?;
        update.put_data_names("setup.cfg", &BTreeSet::from(["parse_config".into()]))
    })
    .unwrap();
    w
}
/// `path:line:column kind from`, for every site.
fn shown(sites: &[StoredSite]) -> Vec<String> {
    let show = |s: &StoredSite| {
        let (at, from) = (s.name.at, s.from.as_deref().unwrap_or("module"));
        format!("{}:{}:{} {:?} {from}", s.path, at.line, at.column, s.kind)
    };
    sites.iter().map(show).collect()
}
fn with_view<T>(dir: &Dir, ask: impl FnOnce(&View) -> T) -> T {
    let mut reader = Reader::open(&dir.0, &configuration()).unwrap();
    let view = reader.view().unwrap();
    ask(&view)
}
/// All that a reader can learn, without the keys.
fn everything(dir: &Dir) -> String {
    with_view(dir, |view| {
        let mut all = format!("{:?}\n{:?}\n", view.files().unwrap(), view.facts().unwrap());
        for name in ["parse_config", "run", "load"] {
            for d in view.definitions(name).unwrap() {
                let sites = view.references(d.key).unwrap();
                all += &format!(
                    "{}#{} {:?} {sites:?}\n",
                    d.path, d.qualified_name, d.name.at
                );
            }
            all += &format!("{:?}\n", view.open_sites(name).unwrap());
            all += &format!("{:?}\n", view.data_files(name).unwrap());
        }
        all
    })
}

#[test]
fn exp_acc_001_two_functions_of_one_name_keep_their_own_references() {
    let dir = Dir::new("names");
    build(&dir, &code());
    with_view(&dir, |view| {
        let found = view.definitions("parse_config").unwrap();
        let at: Vec<_> = found
            .iter()
            .map(|d| (d.path.as_str(), d.name.at.line, d.extent.last))
            .collect();
        assert_eq!(at, [("src/config.py", 3, 4), ("src/legacy.py", 7, 8)]);
        let references = |n: usize| shown(&view.references(found[n].key).unwrap());
        assert_eq!(
            references(0),
            [
                "src/main.py:1:20 Imports module",
                "src/main.py:4:5 Calls run"
            ]
        );
        assert_eq!(
            references(1),
            [
                "src/old.py:1:20 Imports module",
                "src/old.py:3:1 Calls module"
            ]
        );
        // The unknown one belongs to neither, and is not lost.
        let open = view.open_sites("parse_config").unwrap();
        assert_eq!(shown(&open), ["src/plugin.py:2:12 Calls load"]);
        assert_eq!(open[0].class, EvidenceClass::Unresolved);
        assert_eq!(view.data_files("parse_config").unwrap(), ["setup.cfg"]);
        // Only the whole name counts.
        for name in ["parse", "Parse_config", "parse_config2"] {
            assert!(view.definitions(name).unwrap().is_empty());
            assert!(view.open_sites(name).unwrap().is_empty());
            assert!(view.data_files(name).unwrap().is_empty());
        }
    });
}

#[test]
fn exp_det_001_answers_follow_path_bytes_and_leave_overrides_out() {
    let dir = Dir::new("order");
    let paths = [
        "src/a/b.py",
        "src/a-b.py",
        "src/B.py",
        "src/é.py",
        "src/a.py",
    ];
    let mut code = vec![("t.py", facts(vec![function("parse_config", 1)]), vec![])];
    for path in paths {
        let edges = vec![
            edge(EdgeKind::References, 10, 1, None, exact("t.py")),
            edge(EdgeKind::Calls, 9, 30, None, exact("t.py")),
            edge(EdgeKind::Calls, 9, 4, None, exact("t.py")),
            edge(EdgeKind::Overrides, 1, 1, None, exact("t.py")),
        ];
        code.push((path, facts(vec![]), edges));
    }
    build(&dir, &code);
    let mut sorted = paths;
    sorted.sort_unstable();
    let expected: Vec<_> = sorted
        .iter()
        .flat_map(|p| {
            ["9:4 Calls", "9:30 Calls", "10:1 References"].map(|s| format!("{p}:{s} module"))
        })
        .collect();
    with_view(&dir, |view| {
        let key = view.definitions("parse_config").unwrap()[0].key;
        assert_eq!(shown(&view.references(key).unwrap()), expected);
    });
}

#[test]
fn exp_res_001_an_update_gives_the_same_answers_as_a_new_build() {
    let (updated, new) = (Dir::new("updated"), Dir::new("new"));
    let mut w = build(&updated, &code());
    let before = with_view(&updated, |v| v.definitions("parse_config").unwrap());

    // config.py moves its function down and main.py is untouched; old.py is deleted; plugin.py
    // now calls the legacy function; a data file loses the name.
    let mut after = code();
    after[0].1 = facts(vec![function("load", 1), function("parse_config", 30)]);
    after[4].2 = vec![edge(EdgeKind::Calls, 5, 1, Some(0), exact("src/legacy.py"))];
    after.remove(3);
    w.publish(&snapshot("2"), Some("context"), |update| {
        update.remove_file("src/old.py")?;
        update.put_file(&stored(after[0].0), Some(&after[0].1))?;
        assert!(update.put_edges(after[3].0, &after[3].1, &after[3].2)?);
        assert!(!update.put_edges(after[2].0, &after[2].1, &after[2].2)?);
        update.put_data_names("setup.cfg", &BTreeSet::new())
    })
    .unwrap();
    writer(&new)
        .publish(&snapshot("2"), Some("context"), |update| {
            put(update, &after)?;
            update.put_file(&stored("setup.cfg"), None)
        })
        .unwrap();
    assert_eq!(everything(&updated), everything(&new));
    // The definition that moved kept its row.
    let moved = with_view(&updated, |v| v.definitions("parse_config").unwrap());
    assert_eq!((moved[0].key, moved[0].name.at.line), (before[0].key, 30));
}

#[test]
fn exp_res_001_an_update_that_contradicts_itself_publishes_nothing() {
    let dir = Dir::new("rejected");
    let mut w = build(&dir, &code());
    let before = everything(&dir);
    let (config, main) = (&code()[0], &code()[2]);
    type Change<'a> = Box<dyn Fn(&Update) -> Result<(), OpenError> + 'a>;
    let same = |n| {
        edge(
            EdgeKind::Calls,
            1,
            1,
            None,
            exact(["src/config.py", "src/legacy.py"][n]),
        )
    };
    let changes: Vec<(&str, Change)> = vec![
        ("a target is removed", Box::new(|u| u.remove_file(config.0))),
        (
            "a target loses its name",
            Box::new(|u| u.put_file(&stored(config.0), Some(&facts(vec![function("other", 3)])))),
        ),
        (
            "a candidate is removed",
            Box::new(|u| {
                u.remove_file("src/old.py")?;
                u.remove_file("src/legacy.py")
            }),
        ),
        (
            "the target is not there",
            Box::new(|u| {
                let edges = [edge(EdgeKind::Calls, 1, 1, None, exact("src/none.py"))];
                u.put_edges(main.0, &main.1, &edges).map(drop)
            }),
        ),
        (
            "the source is not there",
            Box::new(|u| {
                let edges = [edge(EdgeKind::Calls, 1, 1, Some(9), exact(config.0))];
                u.put_edges(main.0, &main.1, &edges).map(drop)
            }),
        ),
        (
            "two edges of one kind at one site",
            Box::new(|u| u.put_edges(main.0, &main.1, &[same(0), same(1)]).map(drop)),
        ),
        (
            "two definitions of one name",
            Box::new(|u| {
                let twice = facts(vec![
                    function("parse_config", 3),
                    function("parse_config", 9),
                ]);
                u.put_file(&stored(config.0), Some(&twice))
            }),
        ),
        (
            "an unknown file",
            Box::new(|u| u.remove_file("src/none.py")),
        ),
    ];
    for (what, change) in &changes {
        let result = w.publish(&snapshot("2"), None, change);
        assert!(
            matches!(result, Err(OpenError::Rejected(_))),
            "{what}: {result:?}"
        );
        assert_eq!(everything(&dir), before, "{what}");
    }
    assert_eq!(
        w.publish(&snapshot("2"), None, |_| Ok::<_, OpenError>(()))
            .unwrap(),
        2
    );
}

#[test]
fn exp_cov_003_a_file_without_facts_keeps_no_edges() {
    let dir = Dir::new("unread");
    let mut w = build(&dir, &code());
    w.publish(&snapshot("2"), None, |update| {
        update.put_file(&stored("src/main.py"), None)?;
        update.put_file(&stored("src/plugin.py"), None)
    })
    .unwrap();
    with_view(&dir, |view| {
        let key = view.definitions("parse_config").unwrap()[0].key;
        assert!(view.references(key).unwrap().is_empty());
        assert!(view.open_sites("parse_config").unwrap().is_empty());
        assert!(view.definitions("run").unwrap().is_empty());
        let paths: Vec<_> = view.facts().unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(paths, ["src/config.py", "src/legacy.py", "src/old.py"]);
        assert_eq!(view.files().unwrap().len(), 6, "the file is still listed");
        assert_eq!(view.check_context().unwrap(), None);
    });
}

#[test]
fn every_outcome_and_kind_can_be_stored() {
    use EdgeKind::*;
    let dir = Dir::new("outcomes");
    let some = || vec![target("src/config.py", "parse_config")];
    let mut outcomes = vec![(exact("src/config.py"), false), (Outcome::External, false)];
    for complete in [true, false] {
        let (to, candidates) = (target("src/legacy.py", "parse_config"), some());
        let dispatch = Outcome::Dispatch {
            to,
            candidates,
            complete,
        };
        outcomes.push((dispatch, !complete));
        for reason in [
            Reason::NotFound,
            Reason::Ambiguous,
            Reason::UntypedReceiver,
            Reason::ComputedName,
            Reason::FunctionValue,
            Reason::EvaluatedCode,
        ] {
            let candidates = some();
            let unresolved = Outcome::Unresolved {
                reason,
                candidates,
                complete,
            };
            outcomes.push((unresolved, !complete));
        }
    }
    let kinds = [Calls, References, Imports, ReExports, Implements, Overrides];
    let mut edges = Vec::new();
    let mut open = Vec::new();
    for (n, (outcome, is_open)) in outcomes.iter().enumerate() {
        for kind in kinds {
            let line = n as u32 + 1;
            edges.push(edge(kind, line, 1, None, outcome.clone()));
            if *is_open {
                open.push(format!("src/main.py:{line}:1 {kind:?} module"));
            }
        }
    }
    let mut code = code();
    code[2].2 = edges.clone();
    build(&dir, &code);
    with_view(&dir, |view| {
        let mut found = shown(&view.open_sites("parse_config").unwrap());
        found.retain(|s| s.starts_with("src/main.py"));
        assert_eq!(found, open);
        assert_eq!(view.facts().unwrap()[2].1, code[2].1);
    });
    // Reading them back gives the same rows, so storing them again changes nothing.
    let mut w = writer(&dir);
    w.publish(&snapshot("2"), None, |update| {
        assert!(!update.put_edges("src/main.py", &code[2].1, &edges)?);
        edges.pop();
        assert!(update.put_edges("src/main.py", &code[2].1, &edges)?);
        Ok::<_, OpenError>(())
    })
    .unwrap();
}
