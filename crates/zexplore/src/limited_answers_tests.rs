use super::*;

const LEAF: &str = "def load(): return 1\ndef loads(): return 2\n";
const DIRECT: &str = "from leaf import load\ndef one(): return load()\ndef alias(): return load()\ndef hold(): return load\n";
const DIAMOND: &str = "from a import one, alias\ndef two(): return one() + alias()\n";
const SHORTCUT: &str =
    "from b import two\nfrom leaf import load\ndef three(): return two() + load()\n";
const DEEP: &str = "from b import two\ndef final_call(): return two()\n";

/// The diamond reaches two through one and alias. Three has a longer path
/// through two and a direct call. Loads is a different symbol. All call
/// targets are written names, with no dynamic edge for the parser to guess.
fn labelled_chain() -> Project {
    records::resolved(
        "limited-answers",
        &[
            ("leaf.py", LEAF),
            ("a.py", DIRECT),
            ("b.py", DIAMOND),
            ("c.py", SHORTCUT),
            ("d.py", DEEP),
        ],
    )
}

fn requests(p: &Project) -> [Accepted; 4] {
    [
        callers::callers_request(p, references("load"), 3),
        callers::callees_request(p, references("three"), 3),
        p.accepted(references("load")),
        p.accepted(search("load()")),
    ]
}

fn labelled_full(p: &Project, accepted: &Accepted) -> Answer {
    let full = p.engine.answer("full".into(), accepted.clone());
    assert_eq!(full.status, Status::Complete, "{full:?}");
    let answer = full.answer.unwrap();
    match &answer {
        Answer::Callers {
            subjects,
            callers,
            values,
        } => {
            assert_eq!(
                subjects
                    .iter()
                    .map(|s| s.qualified_name.as_str())
                    .collect::<Vec<_>>(),
                ["load"]
            );
            assert_eq!(
                callers
                    .iter()
                    .map(|h| (h.symbol.qualified_name.as_str(), h.depth))
                    .collect::<Vec<_>>(),
                [
                    ("one", 1),
                    ("alias", 1),
                    ("three", 1),
                    ("two", 2),
                    ("final_call", 3)
                ],
            );
            assert_eq!(values.len(), 1);
            assert_eq!(values[0].from, "hold");
        }
        Answer::Callees { subjects, callees } => {
            assert_eq!(
                subjects
                    .iter()
                    .map(|s| s.qualified_name.as_str())
                    .collect::<Vec<_>>(),
                ["three"]
            );
            assert_eq!(
                callees
                    .iter()
                    .map(|h| (h.symbol.qualified_name.as_str(), h.depth))
                    .collect::<Vec<_>>(),
                [("two", 1), ("load", 1), ("one", 2), ("alias", 2)],
            );
        }
        Answer::References { subjects, sites } => {
            assert_eq!(subjects.len(), 1);
            assert_eq!(sites.len(), 6);
        }
        Answer::Search { matches } => assert_eq!(matches.len(), 4),
        _ => unreachable!(),
    }
    answer
}

fn in_order<T: PartialEq>(limited: &[T], full: &[T]) -> bool {
    let mut full = full.iter();
    limited
        .iter()
        .all(|item| full.any(|candidate| candidate == item))
}

fn cited_files(answer: &Answer) -> BTreeSet<&str> {
    fn add_symbol<'a>(files: &mut BTreeSet<&'a str>, s: &'a Symbol) {
        files.insert(s.citation.path.as_str());
        for d in &s.declarations {
            files.insert(d.citation.path.as_str());
        }
    }
    let mut files = BTreeSet::new();
    match answer {
        Answer::Definitions { symbols } => {
            for s in symbols {
                add_symbol(&mut files, s);
            }
        }
        Answer::References { subjects, sites } => {
            for s in subjects {
                add_symbol(&mut files, s);
            }
            for site in sites {
                files.insert(site.citation.path.as_str());
            }
        }
        Answer::Callers {
            subjects,
            callers,
            values,
        } => {
            for s in subjects {
                add_symbol(&mut files, s);
            }
            for hit in callers {
                add_symbol(&mut files, &hit.symbol);
                for site in &hit.sites {
                    files.insert(site.site.citation.path.as_str());
                }
            }
            for value in values {
                files.insert(value.citation.path.as_str());
            }
        }
        Answer::Callees { subjects, callees } => {
            for s in subjects {
                add_symbol(&mut files, s);
            }
            for hit in callees {
                add_symbol(&mut files, &hit.symbol);
                for site in &hit.sites {
                    files.insert(site.site.citation.path.as_str());
                }
            }
        }
        Answer::Search { matches } => {
            for m in matches {
                files.insert(m.citation.path.as_str());
            }
        }
    }
    files
}

fn check_call_hits(limited: &[crate::result::CallHit], full: &[crate::result::CallHit]) -> usize {
    let mut previous = None;
    for hit in limited {
        let index = full
            .iter()
            .position(|full_hit| full_hit.symbol == hit.symbol)
            .unwrap();
        assert!(previous.is_none_or(|previous| previous < index));
        previous = Some(index);
        let full_hit = &full[index];
        assert_eq!(hit.depth, full_hit.depth, "{}", hit.symbol.qualified_name);
        assert!((hit.certainty, hit.class) >= (full_hit.certainty, full_hit.class));
        assert!(!hit.sites.is_empty());
        assert!(in_order(&hit.sites, &full_hit.sites));
    }
    limited.len()
}

/// Return the number of uses kept, independently of the subjects.
fn check_subset(limited: &Answer, full: &Answer) -> usize {
    match (limited, full) {
        (
            Answer::Callers {
                subjects,
                callers,
                values,
            },
            Answer::Callers {
                subjects: all_subjects,
                callers: all_callers,
                values: all_values,
            },
        ) => {
            assert!(
                subjects
                    .iter()
                    .all(|subject| all_subjects.contains(subject))
            );
            assert!(in_order(values, all_values));
            check_call_hits(callers, all_callers)
        }
        (
            Answer::Callees { subjects, callees },
            Answer::Callees {
                subjects: all_subjects,
                callees: all_callees,
            },
        ) => {
            assert!(
                subjects
                    .iter()
                    .all(|subject| all_subjects.contains(subject))
            );
            check_call_hits(callees, all_callees)
        }
        (
            Answer::References { subjects, sites },
            Answer::References {
                subjects: all_subjects,
                sites: all_sites,
            },
        ) => {
            assert!(all_subjects.starts_with(subjects));
            assert!(sites.iter().all(|site| site.to < subjects.len()));
            assert!(in_order(sites, all_sites));
            sites.len()
        }
        (
            Answer::Search { matches },
            Answer::Search {
                matches: all_matches,
            },
        ) => {
            assert!(in_order(matches, all_matches));
            matches.len()
        }
        _ => panic!("answer changed operation"),
    }
}

#[test]
fn exp_res_004_zexp_196_every_result_cut_keeps_exact_depths() {
    let p = labelled_chain();
    for accepted in requests(&p) {
        let full = labelled_full(&p, &accepted);
        let size = match &full {
            Answer::Callers {
                subjects,
                callers,
                values,
            } => {
                subjects.len()
                    + values.len()
                    + callers.iter().map(|h| 1 + h.sites.len()).sum::<usize>()
            }
            Answer::Callees { subjects, callees } => {
                subjects.len() + callees.iter().map(|h| 1 + h.sites.len()).sum::<usize>()
            }
            Answer::References { subjects, sites } => subjects.len() + sites.len(),
            Answer::Search { matches } => matches.len(),
            _ => unreachable!(),
        };
        for results in 0..size {
            let mut accepted = accepted.clone();
            accepted.limits.results = Some(results as u64);
            let result = p.engine.answer("limit".into(), accepted);
            assert_eq!(result.status, Status::Partial, "{results}: {result:?}");
            assert!(
                gaps(&result).contains(&limit("results")),
                "{results}: {result:?}"
            );
            check_subset(result.answer.as_ref().unwrap(), &full);
        }
    }
}

#[test]
fn exp_res_004_zexp_196_byte_cuts_keep_checked_uses() {
    let p = labelled_chain();
    for accepted in requests(&p) {
        let full = labelled_full(&p, &accepted);
        let probe = Budget::until(None);
        let mut compared = None;
        assert!(
            p.engine
                .run_with_budget(&accepted, &probe, || {
                    compared = Some(probe.bytes_read());
                })
                .is_ok()
        );
        let compared = compared.unwrap();
        let total = probe.bytes_read();
        let full_count = check_subset(&full, &full);
        let mut partial_with_uses = false;
        for bytes in compared..total {
            let budget = Budget::new(None, Some(bytes), None);
            let result = p.engine.answer_with_budget(
                "bytes".into(),
                accepted.clone(),
                Instant::now(),
                &budget,
            );
            assert_eq!(result.status, Status::Partial, "{bytes}: {result:?}");
            assert!(
                gaps(&result).contains(&limit("bytes_read")),
                "{bytes}: {result:?}"
            );
            let answer = result.answer.as_ref().unwrap();
            let needed: u64 = cited_files(answer)
                .into_iter()
                .map(|path| {
                    fs::metadata(p.engine.worktree.root.join(path))
                        .unwrap()
                        .len()
                })
                .sum();
            assert!(
                needed <= bytes - compared,
                "cited unchecked bytes at {bytes} (compared {compared}, needed {needed}): {answer:?}"
            );
            let count = check_subset(answer, &full);
            partial_with_uses |= 0 < count && count < full_count;
        }
        assert!(
            partial_with_uses,
            "no cut retained any checked uses for {:?}",
            accepted.query
        );
    }
}

/// The file comparison runs on the initial clock value. After it, the
/// deadline can fall at any one of the answer's budget checks.
fn wall_cut(
    p: &Project,
    accepted: &Accepted,
    cut: usize,
    at_check: impl Fn(usize) + Send + Sync + 'static,
) -> (Answered, usize) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    let answering = Arc::new(AtomicBool::new(false));
    let checks = Arc::new(AtomicUsize::new(0));
    let start = Instant::now();
    let deadline = start + Duration::from_secs(1);
    let budget = Budget::until(Some(deadline)).with_test_clock({
        let answering = Arc::clone(&answering);
        let checks = Arc::clone(&checks);
        move || {
            if answering.load(Ordering::Relaxed) {
                let step = checks.fetch_add(1, Ordering::Relaxed);
                at_check(step);
                if step >= cut {
                    return deadline;
                }
            }
            start
        }
    });
    let answered = p.engine.run_with_budget(accepted, &budget, || {
        answering.store(true, Ordering::Relaxed);
    });
    let count = checks.load(Ordering::Relaxed);
    (answered.ok().expect("the engine answered"), count)
}

fn check_every_wall_cut(p: &Project, accepted: &Accepted, full: &Answer) -> bool {
    let ((_, checked, reasons), count) = wall_cut(p, accepted, usize::MAX, |_| {});
    assert_eq!(&checked, full);
    assert!(!reasons.contains(&limit("wall_ms")));
    let full_count = check_subset(full, full);
    let mut partial_with_uses = false;
    let mut weaker = false;
    for cut in 0..count {
        let ((_, limited, gaps), checks) = wall_cut(p, accepted, cut, |_| {});
        assert_eq!(checks, cut + 1, "{:?}", accepted.query);
        assert!(
            gaps.contains(&limit("wall_ms")),
            "{cut}: {:?}",
            accepted.query
        );
        let kept = check_subset(&limited, full);
        partial_with_uses |= 0 < kept && kept < full_count;
        match (&limited, full) {
            (Answer::Callers { callers, .. }, Answer::Callers { callers: all, .. })
            | (
                Answer::Callees {
                    callees: callers, ..
                },
                Answer::Callees { callees: all, .. },
            ) => {
                weaker |= callers.iter().any(|hit| {
                    all.iter().any(|full_hit| {
                        hit.symbol == full_hit.symbol && hit.certainty > full_hit.certainty
                    })
                });
            }
            _ => {}
        }
    }
    assert!(
        partial_with_uses,
        "no wall cut retained any uses for {:?}",
        accepted.query
    );
    eprintln!("{count} wall cuts checked for {:?}", accepted.query);
    weaker
}

#[test]
fn exp_res_004_zexp_196_every_wall_cut_keeps_exact_depths() {
    let p = labelled_chain();
    for accepted in requests(&p) {
        let full = labelled_full(&p, &accepted);
        check_every_wall_cut(&p, &accepted, &full);
    }

    let p = callers::paths_with_different_certainty();
    let accepted = callers::callers_request(&p, references("parse"), 3);
    let result = p.engine.answer("full".into(), accepted.clone());
    assert_eq!(result.status, Status::Partial);
    assert!(check_every_wall_cut(
        &p,
        &accepted,
        result.answer.as_ref().unwrap()
    ));

    let accepted = callers::callees_request(&p, references("run"), 2);
    let result = p.engine.answer("full".into(), accepted.clone());
    assert_eq!(result.status, Status::Partial);
    assert!(check_every_wall_cut(
        &p,
        &accepted,
        result.answer.as_ref().unwrap()
    ));
}

#[test]
fn exp_res_002_zexp_196_a_cancelled_request_returns_no_answer() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    let p = labelled_chain();
    for accepted in requests(&p) {
        let full = labelled_full(&p, &accepted);
        let (_, count) = wall_cut(&p, &accepted, usize::MAX, |_| {});
        let cancel_at = count / 2;
        assert!(cancel_at > 0, "{:?}", accepted.query);
        let cancelled = Arc::new(AtomicBool::new(false));
        let checks = Arc::new(AtomicUsize::new(0));
        let start = Instant::now();
        let budget = Budget::new(
            Some(start + Duration::from_secs(60)),
            None,
            Some(Arc::new({
                let cancelled = Arc::clone(&cancelled);
                move || cancelled.load(Ordering::Relaxed)
            })),
        )
        .with_test_clock({
            let cancelled = Arc::clone(&cancelled);
            let checks = Arc::clone(&checks);
            move || {
                if checks.fetch_add(1, Ordering::Relaxed) >= cancel_at {
                    cancelled.store(true, Ordering::Relaxed);
                }
                start
            }
        });
        let result = p
            .engine
            .answer_with_budget("cancel".into(), accepted.clone(), start, &budget);
        assert_eq!(result.status, Status::Cancelled, "{result:?}");
        assert!(result.answer.is_none(), "{result:?}");
        assert!(check_subset(&full, &full) > 0);
    }
}

#[test]
fn exp_fresh_004_zexp_196_a_wall_stop_does_not_reuse_citations_across_a_restart() {
    let p = labelled_chain();
    let accepted = p.accepted(references("load"));
    let ((_, full, _), count) = wall_cut(&p, &accepted, usize::MAX, |_| {});
    let first_site = (0..count).find(|&cut| {
        let ((_, answer, _), _) = wall_cut(&p, &accepted, cut, |_| {});
        matches!(answer, Answer::References { sites, .. } if sites.first().is_some_and(|site| site.citation.path == "a.py"))
    }).unwrap();

    let changed = || {
        let a = p.engine.worktree.root.join("a.py");
        let c = p.engine.worktree.root.join("c.py");
        move |step| {
            if step == first_site {
                // The first citation in a.py was already checked. A later
                // citation in c.py discovers a change and forces a restart.
                fs::write(&a, "def one(): return 0\n").unwrap();
                fs::write(&c, "def three(): return 0\n").unwrap();
            }
        }
    };
    let (_, restarted_checks) = wall_cut(&p, &accepted, usize::MAX, changed());
    p.write("a.py", DIRECT);
    p.write("c.py", SHORTCUT);
    let ((_, limited, gaps), _) = wall_cut(&p, &accepted, restarted_checks - 1, changed());
    assert!(gaps.contains(&limit("wall_ms")), "{gaps:?}");
    assert!(
        gaps.iter().any(|gap| matches!(gap, Gap::StaleFiles { paths, .. } if paths.iter().any(|path| path == "c.py"))),
        "{gaps:?}"
    );
    assert_eq!(check_subset(&limited, &full), 0, "{limited:?}");
}
