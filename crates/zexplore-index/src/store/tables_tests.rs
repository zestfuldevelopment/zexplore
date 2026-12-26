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
use crate::worktree::Entry;
use std::collections::BTreeSet;
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{
    Declaration, Definition, Gaps, Language, Lines, Position, SymbolKind, Token,
};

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
        property: false,
        is_static: false,
        merged: Vec::new(),
        declarations: Vec::new(),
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
        lines: 40,
        definitions,
        scopes: Vec::new(),
        sites: Vec::new(),
        subscripted_bases: Default::default(),
        imports: Vec::new(),
        exports: vec![],
        assigned_members: Default::default(),
        modules: Default::default(),
        computed: Default::default(),
        closed: Default::default(),
        rebound: Default::default(),
        dataclasses: Default::default(),
        metadata_types: Default::default(),
        replaced_properties: Default::default(),
        patched_members: Default::default(),
        rewritten: Default::default(),
        replaced_modules: Default::default(),
        key_arguments: Default::default(),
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
        alias: None,
        from,
        outcome,
        class,
        whole: false,
        only_offered: false,
        open_for_escaped: false,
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
        entry: Entry::File {
            sha256: configuration(),
        },
        check_record: format!("record of {path}"),
    }
}
fn data(names: &BTreeSet<String>) -> Content<'_> {
    let decoded = true;
    Content::Data { names, decoded }
}
fn named(view: &View, name: &str) -> Vec<StoredSite> {
    view.open_sites(Open::Named(name), 99, |_| true)
        .unwrap()
        .rows
}
fn put(update: &Update, code: &[Code]) -> Result<(), OpenError> {
    for (path, facts, _) in code {
        update.put_file(&stored(path), Content::Code(facts))?;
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
        update.put_file(&stored("setup.cfg"), data(&["parse_config".into()].into()))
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
                all += &format!("{:?}\n", view.names(d.key, |_| true).unwrap());
                let sites = view.references(d.key).unwrap();
                all += &format!(
                    "{}#{} {:?} {sites:?}\n",
                    d.path, d.qualified_name, d.name.at
                );
            }
            all += &format!("{:?}\n", named(view, name));
            all += &format!("{:?}\n", view.data_files(name).unwrap());
        }
        all += &format!("{:?}\n", view.open_sites(Open::All, 99, |_| true).unwrap());
        all + &format!("{:?}", view.problem_files(99, |_| true).unwrap())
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
        let open = named(view, "parse_config");
        assert_eq!(shown(&open), ["src/plugin.py:2:12 Calls load"]);
        assert_eq!(open[0].class, EvidenceClass::Unresolved);
        assert_eq!(open[0].reason, Some(Reason::UntypedReceiver));
        assert_eq!(view.data_files("parse_config").unwrap(), ["setup.cfg"]);
        // Only the whole name counts.
        for name in ["parse", "Parse_config", "parse_config2"] {
            assert!(view.definitions(name).unwrap().is_empty());
            assert!(named(view, name).is_empty());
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
        update.put_file(&stored(after[0].0), Content::Code(&after[0].1))?;
        assert!(update.put_edges(after[3].0, &after[3].1, &after[3].2)?);
        assert!(!update.put_edges(after[2].0, &after[2].1, &after[2].2)?);
        update.put_file(&stored("setup.cfg"), data(&BTreeSet::new()))
    })
    .unwrap();
    writer(&new)
        .publish(&snapshot("2"), Some("context"), |update| {
            put(update, &after)?;
            update.put_file(&stored("setup.cfg"), data(&BTreeSet::new()))
        })
        .unwrap();
    assert_eq!(everything(&updated), everything(&new));
    // The definition that moved kept its row.
    let moved = with_view(&updated, |v| v.definitions("parse_config").unwrap());
    assert_eq!((moved[0].key, moved[0].name.at.line), (before[0].key, 30));
}

/// SQLite gives a new row the number of a deleted one if that was the highest. The edges to the
/// deleted definition would then lead to the new one, and the update would look consistent.
#[test]
fn exp_res_001_a_new_definition_never_takes_the_place_of_a_removed_one() {
    let last = "src/target.py";
    for (what, outcome) in [
        ("target", exact(last)),
        ("candidate", untyped(&["src/config.py", last])),
    ] {
        let dir = Dir::new(&format!("reused-{what}"));
        // Its definitions have the highest numbers, because it is put last.
        let mut code = code();
        code[2].2 = vec![edge(EdgeKind::Calls, 4, 5, Some(0), outcome)];
        code.push((last, facts(vec![function("parse_config", 3)]), vec![]));
        let mut w = build(&dir, &code);
        let before = everything(&dir);
        let other = facts(vec![function("unrelated", 3)]);
        type Change<'a> = &'a dyn Fn(&Update) -> Result<(), OpenError>;
        let changes: [(&str, Change); 2] = [
            ("the file is replaced by another", &|u| {
                u.remove_file(last)?;
                u.put_file(&stored("src/other.py"), Content::Code(&other))
            }),
            ("the name goes, and another file is added", &|u| {
                u.put_file(&stored(last), Content::Code(&facts(vec![])))?;
                u.put_file(&stored("src/other.py"), Content::Code(&other))
            }),
        ];
        for (how, change) in changes {
            let result = w.publish(&snapshot("2"), None, change);
            assert!(
                matches!(result, Err(OpenError::Rejected(_))),
                "{what}, {how}: {result:?}"
            );
            assert_eq!(everything(&dir), before, "{what}, {how}");
        }
    }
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
            Box::new(|u| {
                u.put_file(
                    &stored(config.0),
                    Content::Code(&facts(vec![function("other", 3)])),
                )
            }),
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
            "two edges of one kind and target",
            Box::new(|u| u.put_edges(main.0, &main.1, &[same(0), same(0)]).map(drop)),
        ),
        (
            "two definitions of one name",
            Box::new(|u| {
                let twice = facts(vec![
                    function("parse_config", 3),
                    function("parse_config", 9),
                ]);
                u.put_file(&stored(config.0), Content::Code(&twice))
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
        update.put_file(&stored("src/main.py"), Content::Unread)?;
        update.put_file(&stored("src/plugin.py"), Content::Unsupported)
    })
    .unwrap();
    with_view(&dir, |view| {
        let key = view.definitions("parse_config").unwrap()[0].key;
        assert!(view.references(key).unwrap().is_empty());
        assert!(named(view, "parse_config").is_empty());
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
        // Only a dispatch is settled by knowing all its candidates.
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
            outcomes.push((unresolved, true));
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
        let mut found = shown(&view.open_sites(Open::All, 99, |_| true).unwrap().rows);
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

#[test]
fn exp_cov_003_an_unresolved_site_is_open_even_if_all_its_candidates_are_known() {
    let dir = Dir::new("open");
    let unresolved = |reason| Outcome::Unresolved {
        reason,
        candidates: vec![target("src/config.py", "parse_config")],
        complete: true,
    };
    let other = |line, reason| {
        let mut edge = edge(EdgeKind::Calls, line, 1, None, unresolved(reason));
        edge.name.text = "handlers".into();
        edge
    };
    let mut code = code();
    code[2].2 = vec![
        edge(EdgeKind::Calls, 1, 1, None, unresolved(Reason::Ambiguous)),
        other(2, Reason::ComputedName),
        other(3, Reason::EvaluatedCode),
        other(4, Reason::FunctionValue),
        // This one has the name too, and is listed only among those for any subject.
        edge(
            EdgeKind::Calls,
            5,
            1,
            None,
            unresolved(Reason::ComputedName),
        ),
    ];
    build(&dir, &code);
    with_view(&dir, |view| {
        let ask = |which, limit| {
            let First { total, rows } = view.open_sites(which, limit, |_| true).unwrap();
            let at: Vec<_> = rows
                .iter()
                .map(|s| format!("{}:{} {:?}", s.path, s.name.at.line, s.reason.unwrap()))
                .collect();
            (total, at.join(", "))
        };
        let named = "src/main.py:1 Ambiguous, src/plugin.py:2 UntypedReceiver";
        assert_eq!(ask(Open::Named("parse_config"), 9), (2, named.into()));
        let any = "src/main.py:2 ComputedName, src/main.py:3 EvaluatedCode, \
                   src/main.py:5 ComputedName";
        assert_eq!(ask(Open::ForAnySubject, 9), (3, any.into()));
        let all = "src/main.py:1 Ambiguous, src/main.py:2 ComputedName, \
                   src/main.py:3 EvaluatedCode, src/main.py:4 FunctionValue, \
                   src/main.py:5 ComputedName, \
                   src/plugin.py:2 UntypedReceiver";
        assert_eq!(ask(Open::All, 9), (6, all.into()));
        // A limit shortens the list and not the total.
        let first = "src/main.py:1 Ambiguous";
        assert_eq!(ask(Open::All, 1), (6, first.into()));
        assert_eq!(ask(Open::Named("parse_config"), 1), (2, first.into()));
        assert_eq!(ask(Open::ForAnySubject, 0), (3, String::new()));
    });
}

/// EXP-COV-003: a call by a computed name whose receiver shows all it can run is open to those
/// only. A similarly named function beside the candidate is not held open by it.
#[test]
fn exp_cov_003_a_call_that_is_open_to_its_candidates_only_is_listed_under_them() {
    let dir = Dir::new("only");
    let mut call = edge(
        EdgeKind::Calls,
        2,
        1,
        None,
        Outcome::Unresolved {
            reason: Reason::ComputedName,
            candidates: vec![target("src/config.py", "parse_config")],
            complete: true,
        },
    );
    call.only_offered = true;
    let mut code = code();
    code[2].2 = vec![call];
    build(&dir, &code);
    with_view(&dir, |view| {
        let total = |which| view.open_sites(which, 9, |_| true).unwrap().total;
        let found = view.definitions("parse_config").unwrap();
        let candidate = found.iter().find(|d| d.path == "src/config.py");
        let other = found.iter().find(|d| d.path != "src/config.py");
        let (candidate, other) = (candidate.unwrap().key, other.unwrap().key);
        assert_eq!(total(Open::ForAnySubject), 0);
        assert_eq!(total(Open::Among(Some(candidate))), 1);
        assert_eq!(total(Open::Among(Some(other))), 0);
        assert_eq!(total(Open::Among(None)), 1);
    });
}

#[test]
fn exp_cov_003_totals_count_the_places_in_the_files_asked_for() {
    let dir = Dir::new("in-files");
    let open = |kind, line, reason| {
        let candidates = vec![];
        let outcome = Outcome::Unresolved {
            reason,
            candidates,
            complete: false,
        };
        edge(kind, line, 1, None, outcome)
    };
    use EdgeKind::{Calls, References};
    let mut code = code();
    // Line 1 has two open edges at one token, of different kinds.
    code[2].2 = vec![
        open(Calls, 1, Reason::EvaluatedCode),
        open(References, 1, Reason::ComputedName),
        open(Calls, 2, Reason::ComputedName),
        open(Calls, 3, Reason::Ambiguous),
        open(References, 3, Reason::NotFound),
    ];
    let mut w = build(&dir, &code);
    let ask = |which, limit, only: &str| {
        with_view(&dir, |view| {
            let found = view.open_sites(which, limit, |path| path.starts_with(only));
            let First { total, rows } = found.unwrap();
            let at: Vec<_> = rows
                .iter()
                .map(|s| format!("{}:{} {:?}", s.path, s.name.at.line, s.kind))
                .collect();
            (total, at.join(", "))
        })
    };
    let main = "src/main.py:1 Calls, src/main.py:1 References, src/main.py:2 Calls";
    assert_eq!(ask(Open::All, 2, "src/main"), (3, main.into()));
    assert_eq!(ask(Open::ForAnySubject, 9, ""), (2, main.into()));
    let named = "src/main.py:3 Calls, src/main.py:3 References";
    assert_eq!(ask(Open::Named("parse_config"), 1, ""), (2, named.into()));
    let plugin = "src/plugin.py:2 Calls";
    for which in [Open::All, Open::Named("parse_config")] {
        assert_eq!(ask(which, 9, "src/plugin"), (1, plugin.into()));
        assert_eq!(ask(which, 9, "tests/"), (0, String::new()));
    }

    // The totals follow every change of a file.
    let (path, facts, edges) = &code[2];
    let mut number = 1;
    let mut after = |change: &dyn Fn(&Update) -> Result<(), OpenError>| {
        number += 1;
        let snapshot = snapshot(&number.to_string());
        w.publish(&snapshot, None, change).unwrap();
        ask(Open::All, 0, "").0
    };
    assert_eq!(
        after(&|u| u.put_file(&stored(path), Content::Code(facts))),
        4
    );
    assert_eq!(
        after(&|u| u.put_edges(path, facts, &edges[..2]).map(drop)),
        2
    );
    assert_eq!(after(&|u| u.put_edges(path, facts, edges).map(drop)), 4);
    assert_eq!(
        after(&|u| u.put_file(&stored(path), Content::Unsupported)),
        1
    );
    assert_eq!(after(&|u| u.remove_file("src/plugin.py")), 0);
}

#[test]
fn exp_cov_003_an_alias_is_a_name_of_its_target_only() {
    let dir = Dir::new("alias");
    let mut code = code();
    code[2].2[1].alias = Some(token("load_config", 1, 36));
    code[3].2[0].alias = Some(token("old_config", 1, 36));
    let mut w = build(&dir, &code);
    let names = || {
        with_view(&dir, |view| {
            let found = view.definitions("parse_config").unwrap();
            found
                .iter()
                .map(|d| view.names(d.key, |_| true).unwrap())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        names(),
        [
            ["load_config", "parse_config"],
            ["old_config", "parse_config"]
        ]
    );
    // A new alias at the same site is a change.
    code[2].2[1].alias = Some(token("read_config", 1, 36));
    w.publish(&snapshot("2"), None, |update| {
        assert!(update.put_edges(code[2].0, &code[2].1, &code[2].2)?);
        Ok::<_, OpenError>(())
    })
    .unwrap();
    assert_eq!(names()[0], ["parse_config", "read_config"]);
}

#[test]
fn exp_cov_003_files_that_were_not_understood_are_named() {
    let dir = Dir::new("problems");
    let some = Gaps {
        parse_errors: 2,
        depth_cutoffs: 0,
        possible_macro_calls: 1,
    };
    let names = BTreeSet::from(["parse_config".to_string()]);
    let mut gaps = facts(vec![]);
    gaps.gaps = some.clone();
    let mut w = build(&dir, &code());
    assert_eq!(
        with_view(&dir, |v| v.problem_files(9, |_| true).unwrap().total),
        0
    );
    w.publish(&snapshot("2"), None, |update| {
        update.put_file(&stored("z.rs"), Content::Code(&gaps))?;
        update.put_file(
            &stored("b.toml"),
            Content::Data {
                names: &names,
                decoded: false,
            },
        )?;
        update.put_file(&stored("c.vue"), Content::Unsupported)?;
        update.put_file(&stored("a.py"), Content::Unread)
    })
    .unwrap();
    let rows = vec![
        ("a.py".to_string(), Problem::Unread),
        ("b.toml".to_string(), Problem::UndecodedData),
        ("c.vue".to_string(), Problem::Unsupported),
        ("z.rs".to_string(), Problem::Gaps(some)),
    ];
    with_view(&dir, |view| {
        let found = view.problem_files(9, |_| true).unwrap();
        assert_eq!(
            found,
            First {
                total: 4,
                rows: rows.clone()
            }
        );
        let found = view.problem_files(1, |_| true).unwrap();
        assert_eq!(
            found,
            First {
                total: 4,
                rows: rows[..1].to_vec()
            }
        );
        let found = view.problem_files(1, |path| path > "b").unwrap();
        assert_eq!((found.total, &found.rows[..]), (3, &rows[1..2]));
        // What was found in a file that could not be decoded still counts.
        assert_eq!(
            view.data_files("parse_config").unwrap(),
            ["b.toml", "setup.cfg"]
        );
    });
    // A file that is repaired is no longer named.
    w.publish(&snapshot("3"), None, |update| {
        update.put_file(&stored("z.rs"), Content::Code(&facts(vec![])))
    })
    .unwrap();
    assert_eq!(
        with_view(&dir, |v| v.problem_files(9, |_| true).unwrap().total),
        3
    );
}

#[test]
fn exp_acc_001_one_token_can_use_two_symbols() {
    let dir = Dir::new("two-roles");
    let (one, two) = (exact("src/config.py"), exact("src/legacy.py"));
    let mut code = code();
    code[2].2 = vec![
        edge(EdgeKind::References, 4, 5, Some(0), one.clone()),
        edge(EdgeKind::References, 4, 5, Some(0), two.clone()),
    ];
    let mut w = build(&dir, &code);
    let uses = |name: &str| {
        with_view(&dir, |view| {
            let key = view.definition(name, "parse_config").unwrap().unwrap().key;
            shown(&view.references(key).unwrap())
        })
    };
    let site = "src/main.py:4:5 References run".to_string();
    assert_eq!(uses("src/config.py"), std::slice::from_ref(&site));
    assert!(uses("src/legacy.py").contains(&site));
    w.publish(&snapshot("2"), None, |update| {
        let (path, facts, edges) = &code[2];
        assert!(!update.put_edges(path, facts, edges)?);
        assert!(update.put_edges(path, facts, &edges[1..])?);
        Ok::<_, OpenError>(())
    })
    .unwrap();
    assert!(uses("src/config.py").is_empty());
    assert!(uses("src/legacy.py").contains(&site));
}

#[test]
fn exp_acc_001_a_file_is_a_module_that_only_its_path_finds() {
    let dir = Dir::new("modules");
    let mut code = code();
    let to = target("src/legacy.py", "");
    let mut import = edge(EdgeKind::Imports, 2, 8, None, Outcome::Exact { to });
    import.name.text = "legacy".into();
    import.alias = Some(token("old", 2, 18));
    code[2].2.push(import);
    build(&dir, &code);
    with_view(&dir, |view| {
        let module = view.definition("src/legacy.py", "").unwrap().unwrap();
        assert_eq!((module.kind, module.name.at.line), (SymbolKind::Module, 1));
        assert_eq!((module.extent.first, module.extent.last), (1, 40));
        let uses = shown(&view.references(module.key).unwrap());
        assert_eq!(uses, ["src/main.py:2:8 Imports module"]);
        assert_eq!(view.names(module.key, |_| true).unwrap(), ["old"]);
        // An alias in another file is not given to someone who may not see that file (EXP-ISO-001).
        let elsewhere = view.names(module.key, |path| path != "src/main.py");
        assert!(elsewhere.unwrap().is_empty());
        // No token names it.
        assert!(view.definitions("").unwrap().is_empty());
        assert!(view.definitions("legacy").unwrap().is_empty());
        // Data files have none, and what is not there is not an error.
        for (path, name) in [
            ("setup.cfg", ""),
            ("src/none.py", ""),
            ("src/main.py", "none"),
        ] {
            assert_eq!(view.definition(path, name).unwrap(), None);
        }
    });
}

const STAMPED: u32 = 40;

/// Publishes a generation whose every row carries this number, and calls `inside` before the
/// commit, when half of the files are written.
pub(super) fn publish_stamped(w: &mut Writer, stamp: u32, inside: impl FnOnce()) {
    let mut inside = Some(inside);
    let code = facts(vec![function("parse_config", stamp)]);
    let edges = |path: &str| [edge(EdgeKind::Calls, stamp, 1, Some(0), exact(path))];
    w.publish(&snapshot("1"), Some(&stamp.to_string()), |update| {
        for n in 0..STAMPED {
            let path = format!("{n}.py");
            update.put_file(&stored(&path), Content::Code(&code))?;
            update.put_edges(&path, &code, &edges(&path))?;
            if n == STAMPED / 2 {
                inside.take().unwrap()();
            }
        }
        Ok::<_, OpenError>(())
    })
    .unwrap();
}

/// The number that every row of the view carries. Fails if they differ or a row is missing.
pub(super) fn stamp_of(view: &View) -> Result<u32, OpenError> {
    let stamp: u32 = view.check_context()?.unwrap().parse().unwrap();
    let found = view.definitions("parse_config")?;
    assert_eq!(found.len(), STAMPED as usize);
    for d in found {
        assert_eq!(d.name.at.line, stamp);
        let sites = view.references(d.key)?;
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].name.at.line, stamp);
    }
    Ok(stamp)
}

#[test]
fn exp_acc_001_the_other_places_that_declare_a_symbol_follow_an_update() {
    let dir = Dir::new("declarations");
    let at = |line| Declaration {
        at: Position { line, column: 5 },
        extent: Lines {
            first: line,
            last: line + 1,
        },
    };
    let mut w = writer(&dir);
    // A setter is added, moves and goes away again.
    for (n, declarations) in [vec![], vec![at(3), at(9)], vec![at(20)], vec![]]
        .into_iter()
        .enumerate()
    {
        let mut value = function("value", 1);
        value.declarations = declarations.clone();
        let facts = facts(vec![value, function("values", 30)]);
        w.publish(&snapshot(&n.to_string()), None, |update| {
            update.put_file(&stored("box.py"), Content::Code(&facts))
        })
        .unwrap();
        with_view(&dir, |view| {
            let found = |name| view.definitions(name).unwrap().remove(0).declarations;
            assert_eq!(found("value"), declarations);
            assert_eq!(found("values"), []);
        });
    }
}

/// Every edge of the file is there, with what may run instead, and none of another file.
#[test]
fn exp_cov_003_the_edges_of_a_file_are_listed_with_their_candidates() {
    let dir = Dir::new("edges");
    let mut code = code();
    let to = |path| target(path, "parse_config");
    let dispatch = Outcome::Dispatch {
        to: to("src/config.py"),
        candidates: vec![to("src/legacy.py"), to("src/config.py")],
        complete: true,
    };
    code[2].2 = vec![
        edge(EdgeKind::References, 4, 5, Some(0), exact("src/legacy.py")),
        edge(EdgeKind::References, 4, 5, Some(0), exact("src/config.py")),
        edge(EdgeKind::Calls, 4, 5, Some(0), dispatch),
        edge(EdgeKind::Calls, 2, 1, None, Outcome::External),
        edge(EdgeKind::Overrides, 3, 5, Some(0), exact("src/legacy.py")),
    ];
    build(&dir, &code);
    with_view(&dir, |view| {
        let key = |path, name| view.definition(path, name).unwrap().unwrap().key;
        let (config, legacy) = (
            key("src/config.py", "parse_config"),
            key("src/legacy.py", "parse_config"),
        );
        let edges = view.edges("src/main.py").unwrap();
        let shown: Vec<_> = edges
            .iter()
            .map(|e| (e.at.line, e.kind, e.to, e.candidates.clone(), e.open))
            .collect();
        let mut both = vec![config, legacy];
        both.sort();
        use EdgeKind::{Calls, Overrides, References};
        // Two edges of one token and kind are in the order in which they were put.
        assert_eq!(
            shown,
            [
                (2, Calls, None, vec![], false),
                (3, Overrides, Some(legacy), vec![], false),
                (4, Calls, Some(config), both.clone(), false),
                (4, References, Some(legacy), vec![], false),
                (4, References, Some(config), vec![], false),
            ]
        );
        let open = &view.edges("src/plugin.py").unwrap()[0];
        assert_eq!((open.to, &open.candidates, open.open), (None, &both, true));
        assert_eq!(open.class, EvidenceClass::Unresolved);
        assert!(view.edges("src/config.py").unwrap().is_empty());
        assert!(view.edges("absent.py").unwrap().is_empty());

        let run = key("src/main.py", "run");
        assert_eq!(view.overridden(run).unwrap(), [legacy]);
        assert!(view.overridden(legacy).unwrap().is_empty());
    });
}

#[test]
fn exp_cov_002_a_place_that_passes_a_module_on_is_kept_with_its_edge() {
    let dir = Dir::new("whole");
    let (legacy, config) = (target("src/legacy.py", ""), target("src/config.py", ""));
    let to = Outcome::Exact { to: legacy.clone() };
    let read = edge(EdgeKind::References, 2, 8, None, to);
    let mut code = code();
    code[2].1.modules.computed_loads = vec![Position { line: 3, column: 1 }];
    code[2].2 = vec![read.clone()];
    let mut w = build(&dir, &code);
    let passed_on = |path: &str| {
        with_view(&dir, |view| {
            let module = view.definition(path, "").unwrap().unwrap().key;
            shown(&view.passed_on(module).unwrap())
        })
    };
    let loads = || with_view(&dir, |view| view.computed_loads().unwrap());
    let load = ("src/main.py".to_owned(), Position { line: 3, column: 1 });
    assert_eq!(passed_on("src/legacy.py"), Vec::<String>::new());
    assert_eq!(loads(), [load]);

    // Only `whole` changes: `legacy.go` became `run(legacy)` at the same place.
    let whole = Edge {
        whole: true,
        ..read.clone()
    };
    w.publish(&snapshot("2"), None, |update| {
        assert!(update.put_edges("src/main.py", &code[2].1, std::slice::from_ref(&whole))?);
        Ok::<_, OpenError>(())
    })
    .unwrap();
    let site = "src/main.py:2:8 References module".to_owned();
    assert_eq!(passed_on("src/legacy.py"), std::slice::from_ref(&site));

    // A module that is only a candidate counts too.
    let either = Edge {
        outcome: Outcome::Unresolved {
            reason: Reason::Ambiguous,
            candidates: vec![legacy, config],
            complete: false,
        },
        class: EvidenceClass::Unresolved,
        ..whole
    };
    code[2].1.modules.computed_loads = Vec::new();
    w.publish(&snapshot("3"), None, |update| {
        update.put_file(&stored("src/main.py"), Content::Code(&code[2].1))?;
        update.put_edges("src/main.py", &code[2].1, &[either])?;
        Ok::<_, OpenError>(())
    })
    .unwrap();
    assert_eq!(passed_on("src/legacy.py"), std::slice::from_ref(&site));
    assert_eq!(passed_on("src/config.py"), [site]);
    assert!(loads().is_empty());
}

/// EXP-ACC-003, EXP-COV-002. A call may reach the subject even when it
/// names something else. A reference at the same token must stay separate.
#[test]
fn exp_acc_003_incoming_calls_distinguish_declared_and_candidate_targets() {
    let dir = Dir::new("incoming");
    let mut files = code();
    let current = target("src/config.py", "parse_config");
    let legacy = target("src/legacy.py", "parse_config");
    let dispatch = Outcome::Dispatch {
        to: current.clone(),
        candidates: vec![current, legacy],
        complete: true,
    };
    let mut inferred = edge(EdgeKind::Calls, 4, 22, Some(0), exact("src/config.py"));
    inferred.class = EvidenceClass::Inferred;
    files[2].2.extend([
        edge(EdgeKind::Calls, 5, 5, Some(0), dispatch),
        edge(EdgeKind::References, 5, 5, Some(0), exact("src/legacy.py")),
        inferred,
    ]);
    build(&dir, &files);
    with_view(&dir, |view| {
        let key = |file| view.definition(file, "parse_config").unwrap().unwrap().key;
        let current = key("src/config.py");
        let legacy = key("src/legacy.py");
        let calls = view.incoming_calls(current, |_| true).unwrap();
        let sites: Vec<_> = calls.iter().map(|c| c.site.clone()).collect();
        assert_eq!(
            shown(&sites),
            [
                "src/main.py:4:5 Calls run",
                "src/main.py:4:22 Calls run",
                "src/main.py:5:5 Calls run",
                "src/plugin.py:2:12 Calls load",
            ]
        );
        assert_eq!(sites[1].class, EvidenceClass::Inferred);
        assert_eq!(sites[3].reason, Some(Reason::UntypedReceiver));
        let flags: Vec<_> = calls.iter().map(|c| (c.declared, c.open)).collect();
        assert_eq!(
            flags,
            [(true, false), (true, false), (true, false), (false, true)]
        );

        let calls = view
            .incoming_calls(legacy, |p| p != "src/plugin.py")
            .unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].site, sites[2]);
        assert!(!calls[0].declared && !calls[0].open);
        assert!(calls[1].declared);
        assert_eq!(calls[1].site.path, "src/old.py");
        assert_eq!(calls[1].site.from, None);
        assert!(view.incoming_calls(current, |_| false).unwrap().is_empty());

        let outgoing = |path, name| {
            let owner = view.definition(path, name).unwrap().unwrap();
            view.outgoing_calls(&owner, false).unwrap()
        };
        let run = outgoing("src/main.py", "run");
        let dispatch: Vec<_> = run
            .iter()
            .filter(|(c, _)| c.site.name.at.line == 5)
            .collect();
        assert_eq!(dispatch.len(), 2);
        assert_eq!(dispatch[0].1, Some(target("src/config.py", "parse_config")));
        assert!(dispatch[0].0.declared);
        assert_eq!(
            dispatch[1],
            &(
                calls[0].clone(),
                Some(target("src/legacy.py", "parse_config"))
            )
        );
        let module = outgoing("src/old.py", "");
        assert_eq!(module[0].0, calls[1]);
        let plugin = outgoing("src/plugin.py", "load");
        assert!(plugin.iter().any(|(c, t)| c.open && t.is_none()));
        assert!(plugin.iter().any(|(c, t)| c.open
            && !c.declared
            && t.as_ref().is_some_and(|t| t.path == "src/config.py")));
    });
}

#[test]
fn exp_cov_002_open_for_escaped_is_visible_to_all_and_outgoing_only() {
    let dir = Dir::new("open-for-escaped");
    let code = vec![
        ("src/mod.py", facts(vec![function("f", 1)]), vec![]),
        (
            "src/app.py",
            facts(vec![function("make", 1)]),
            vec![Edge {
                kind: EdgeKind::Calls,
                name: token("f", 2, 5),
                alias: None,
                from: Some(0),
                outcome: Outcome::Exact {
                    to: target("src/mod.py", "f"),
                },
                class: EvidenceClass::Inferred,
                whole: false,
                only_offered: false,
                open_for_escaped: true,
            }],
        ),
    ];
    let mut w = build(&dir, &code);

    with_view(&dir, |view| {
        let f = view.definition("src/mod.py", "f").unwrap().unwrap();
        let make = view.definition("src/app.py", "make").unwrap().unwrap();

        // Open::Named, Open::ForAnySubject, and Open::Among must not return OPEN_FOR_ESCAPED.
        assert!(
            view.open_sites(Open::Named("f"), 10, |_| true)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(
            view.open_sites(Open::ForAnySubject, 10, |_| true)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(
            view.open_sites(Open::Among(None), 10, |_| true)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(
            view.open_sites(Open::Among(Some(f.key)), 10, |_| true)
                .unwrap()
                .rows
                .is_empty()
        );

        // Open::All DOES return it, and counts it in total.
        let all = view.open_sites(Open::All, 10, |_| true).unwrap();
        assert_eq!(all.total, 1);
        assert_eq!(all.rows.len(), 1);
        assert_eq!(all.rows[0].path, "src/app.py");
        assert_eq!(all.rows[0].name.at, Position { line: 2, column: 5 });

        // StoredEdge keeps `open: false` (so records.rs treats it as recorded) and sets `open_for_escaped: true`.
        let stored = view.edges("src/app.py").unwrap();
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].open);
        assert!(stored[0].open_for_escaped);

        // outgoing_calls marks the call as open so callees(make) cites it.
        let out = view.outgoing_calls(&make, false).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].0.open);
    });

    // Incremental update clearing open_for_escaped is detected and persisted.
    let closed = Edge {
        open_for_escaped: false,
        ..code[1].2[0].clone()
    };
    w.publish(&snapshot("2"), None, |update| {
        assert!(update.put_edges("src/app.py", &code[1].1, &[closed])?);
        Ok::<_, OpenError>(())
    })
    .unwrap();
    with_view(&dir, |view| {
        assert!(
            view.open_sites(Open::All, 10, |_| true)
                .unwrap()
                .rows
                .is_empty()
        );
        let stored = view.edges("src/app.py").unwrap();
        assert!(!stored[0].open && !stored[0].open_for_escaped);
    });
}
