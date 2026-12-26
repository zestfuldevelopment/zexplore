use super::*;
use crate::result::{CallHit, Certainty};
use records::resolved;

#[path = "callees_tests.rs"]
mod callees;

pub(super) use callees::callees_request;

pub(super) fn callers_request(project: &Project, request: Value, depth: u64) -> Accepted {
    let mut accepted = project.accepted(request);
    let Query::References { name, path } = accepted.query else {
        unreachable!()
    };
    accepted.query = Query::Callers {
        name,
        path,
        depth: depth.try_into().unwrap(),
    };
    accepted
}

fn ask(project: &Project, request: Value, depth: u64) -> QueryResult {
    let accepted = callers_request(project, request, depth);
    let result = project.engine.answer("r1".into(), accepted);
    assert!(
        matches!(result.status, Status::Complete | Status::Partial),
        "{result:?}"
    );
    result
}

fn hits(result: &QueryResult) -> &[CallHit] {
    match result.answer.as_ref().unwrap() {
        Answer::Callers { callers, .. } => callers,
        Answer::Callees { callees, .. } => callees,
        _ => panic!("expected a call query"),
    }
}

#[test]
fn exp_acc_003_diamond_alias_cycle_and_two_calls() {
    let p = resolved(
        "diamond",
        &[
            (
                "a.py",
                "from b import top\ndef parse(): top()\ndef parse_line(): pass\n",
            ),
            (
                "b.py",
                "from a import parse as read\ndef left(): read(); read()\ndef right(): read()\ndef top(): right(); left()\n",
            ),
        ],
    );
    for depth in 1..=3 {
        let result = ask(&p, references("parse"), depth);
        let names: Vec<_> = hits(&result)
            .iter()
            .map(|c| {
                assert_eq!(c.certainty, Certainty::Certain);
                (c.symbol.qualified_name.as_str(), c.depth, c.sites.len())
            })
            .collect();
        let expected = [
            ("left", 1, 2),
            ("right", 1, 1),
            ("top", 2, 2),
            ("parse", 3, 1),
        ];
        assert_eq!(names, &expected[..depth as usize + 1]);
    }
}

#[test]
fn exp_res_004_stops_a_depth_two_callers_query() {
    let app = "function load() {}
function loads() {}
function read() { load(); }
function run() { read(); }
";
    let project = resolved(
        "caller-budget",
        &[
            ("app.ts", app),
            (
                "other.ts",
                "function unrelated() {}
",
            ),
        ],
    );

    for scope in [None, Some(json!(["app.ts"]))] {
        let mut request = references("load");
        if let Some(scope) = scope {
            request["scope"] = scope;
        }
        let accepted = callers_request(&project, request, 2);
        let scoped = accepted.scope.is_some();
        check_call_budget(
            &project,
            accepted,
            &[("read", 1), ("run", 2)],
            if scoped { app.len() as u64 } else { 0 },
        );
    }
}

#[test]
fn exp_res_004_stops_a_depth_two_callees_query() {
    let project = resolved(
        "callee-budget",
        &[
            (
                "app.py",
                "def load(): pass\ndef loads(): pass\ndef read(): load()\nclass Shape:\n    def area(self): pass\ndef run(): read(); Shape()\n",
            ),
            ("other.py", "def unrelated(): pass\n"),
        ],
    );
    for scope in [None, Some(json!(["app.py"]))] {
        let mut request = references("run");
        if let Some(scope) = scope {
            request["scope"] = scope;
        }
        let accepted = callees::callees_request(&project, request, 2);
        check_call_budget(
            &project,
            accepted,
            &[("read", 1), ("Shape", 1), ("load", 2)],
            0,
        );
    }
}

fn check_call_budget(project: &Project, accepted: Accepted, expected: &[(&str, u64)], extra: u64) {
    use std::sync::Arc;
    use std::time::Duration;

    let outgoing = matches!(accepted.query, Query::Callees { .. });
    let scoped = accepted.scope.is_some();
    let baseline = project.engine.answer("baseline".into(), accepted.clone());
    assert_eq!(baseline.status, Status::Complete, "{baseline:?}");
    assert_eq!(
        hits(&baseline)
            .iter()
            .map(|hit| (hit.symbol.qualified_name.as_str(), hit.depth))
            .collect::<Vec<_>>(),
        expected,
    );

    // Leave enough to compare the files. For scoped callers, also let local
    // coverage read app.ts so the byte limit stops coverage of the wider grant.
    let probe = Budget::until(None);
    let mut compared = None;
    assert!(
        project
            .engine
            .run_with_budget(&accepted, &probe, || compared = Some(probe.bytes_read()))
            .is_ok()
    );
    let compared = compared.unwrap();
    // For callees the next read checks the class at depth two.
    let bytes = compared + extra;
    assert!(compared > 0 && bytes < probe.bytes_read());
    PARSED_FOR_DEFAULT.take();
    CHECKING_CLASS.take();
    let budget = Budget::new(None, Some(bytes), None);
    let result = project.engine.answer_with_budget(
        "bytes".into(),
        accepted.clone(),
        Instant::now(),
        &budget,
    );
    assert_eq!(result.status, Status::Partial, "{result:?}");
    let parsed_files = PARSED_FOR_DEFAULT.take();
    assert!(
        gaps(&result).contains(&limit("bytes_read")),
        "{scoped}: {result:?}"
    );
    assert!(hits(&result).is_empty(), "{scoped}: {result:?}");
    assert_eq!(result.usage.bytes_read, Some(bytes), "{scoped}: {result:?}");
    assert_eq!(
        parsed_files.len(),
        usize::from(scoped && !outgoing),
        "{scoped}: {result:?}"
    );

    // For callees, checking the subject's citation reads app.py before the walk
    // can reach depth two, so a zero post-comparison byte budget stops first.
    assert!(!CHECKING_CLASS.take(), "{result:?}");

    // Stop after comparison, in incoming coverage or during class expansion.
    let reached = move || {
        if outgoing {
            CHECKING_CLASS.get()
        } else {
            PARSED_FOR_DEFAULT.with_borrow(|files| !files.is_empty())
        }
    };
    let started = Instant::now();
    let deadline = started + Duration::from_secs(2);
    let budget = Budget::new(
        Some(deadline),
        None,
        Some(Arc::new(move || {
            if reached() {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            false
        })),
    );
    let result =
        project
            .engine
            .answer_with_budget("wall".into(), accepted.clone(), started, &budget);
    assert!(reached(), "{result:?}");
    PARSED_FOR_DEFAULT.take();
    CHECKING_CLASS.take();
    assert_eq!(result.status, Status::Partial, "{result:?}");
    assert!(gaps(&result).contains(&limit("wall_ms")), "{result:?}");
    if outgoing {
        // Depth-two class checking runs after the depth-one and depth-two hits
        // in app.py were checked, so the wall stop retains those checked hits.
        assert_eq!(hits(&result), hits(&baseline), "{result:?}");
    } else {
        assert!(hits(&result).is_empty(), "{result:?}");
    }

    let budget = Budget::new(None, None, Some(Arc::new(reached)));
    let result =
        project
            .engine
            .answer_with_budget("cancelled".into(), accepted, Instant::now(), &budget);
    assert!(reached(), "{result:?}");
    PARSED_FOR_DEFAULT.take();
    CHECKING_CLASS.take();
    assert_eq!(result.status, Status::Cancelled, "{result:?}");
    assert!(result.answer.is_none());
}

fn id(s: &Symbol) -> String {
    format!("{}#{}", s.citation.path, s.qualified_name)
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn check_empty(result: &QueryResult) {
    let complete = result.status == Status::Complete;
    let empty = hits(result).is_empty();
    let proof = if complete {
        Empty::Verified
    } else {
        Empty::Unknown
    };
    assert_eq!(
        result.completeness.as_ref().unwrap().empty,
        empty.then_some(proof)
    );
    assert_eq!(
        result
            .notes
            .iter()
            .any(|n| n.code == NoteCode::NotProofOfUnused),
        empty && complete && matches!(result.answer, Some(Answer::Callers { .. }))
    );
}

fn incoming<'a>(labels: &'a Value, subject: &str) -> Vec<&'a Value> {
    list(labels, "edges")
        .iter()
        .filter(|e| {
            e["kind"] == "calls"
                && (e["to"] == subject || list(e, "candidates").iter().any(|c| c == subject))
        })
        .collect()
}

#[derive(Default, Debug)]
struct Score {
    sites: BTreeMap<EvidenceClass, usize>,
    certain: usize,
    possible: usize,
    complete: usize,
}

fn check_sites(
    labels: &Value,
    question: &str,
    subject: &str,
    depth: u64,
    result: &QueryResult,
    score: &mut Score,
) {
    let complete = result.status == Status::Complete;
    check_empty(result);
    let mut expanded = BTreeSet::from([subject.to_owned()]);
    let mut actual = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for caller in hits(result) {
        let from = id(&caller.symbol);
        assert!(seen.insert(from.clone()), "{question} repeats {from}");
        assert!(!caller.sites.is_empty());
        if caller.depth < depth {
            expanded.insert(from.clone());
        }
        for call in &caller.sites {
            let site = &call.site;
            let to = format!("{}#{}", site.to.path, site.to.qualified_name);
            assert_eq!(site.kind, EdgeKind::Calls);
            assert_eq!(site.from, caller.symbol.qualified_name);
            assert_eq!(
                site.citation,
                line(caller.symbol.citation.path.clone(), site.at)
            );
            let edge = incoming(labels, &to)
                .into_iter()
                .find(|e| {
                    let place = &e["site"];
                    e["from"] == from
                        && place["file"] == site.citation.path
                        && place["line"] == site.at.line
                        && place["column"] == site.at.column
                })
                .unwrap_or_else(|| panic!("{question} wrong caller {from} -> {to} {site:?}"));
            let key = (to.clone(), edge["id"].as_str().unwrap());
            assert!(actual.insert(key.clone()), "{question} duplicate {key:?}");
            let class = site.evidence.class;
            assert!(!site.evidence.producer.name.is_empty());
            assert!(site.evidence.producer.version.ends_with(&RULES[..12]));
            if call.certainty == Certainty::Certain {
                assert_eq!(edge["to"], to, "{question} {edge}");
                assert!(class <= EvidenceClass::Syntactic);
                assert!(
                    class != EvidenceClass::Syntactic || edge["requires"] == "syntax",
                    "{question} {edge}"
                );
            }
            if edge["to"] == to && edge["requires"] == "syntax" {
                assert_eq!(call.certainty, Certainty::Certain, "{question} {edge}");
            }
            if depth == 1 && edge["to"] == to {
                *score.sites.entry(class).or_default() += 1;
            }
        }
    }
    for (to, _) in &actual {
        assert!(expanded.contains(to), "{question} unexpanded target {to}");
    }
    for to in expanded {
        for edge in incoming(labels, &to) {
            if complete || (edge["to"] == to && edge["requires"] == "syntax") {
                let key = (to.clone(), edge["id"].as_str().unwrap());
                assert!(
                    actual.contains(&key),
                    "{question} missing {edge} ({:?})",
                    result.status
                );
            }
        }
    }
}

fn check_query(
    labels: &Value,
    query: &Value,
    result: &QueryResult,
    floor: &Value,
    score: &mut Score,
) {
    let expected = &query["expected"];
    let question = format!(
        "{}: {}",
        labels["corpus"].as_str().unwrap(),
        query["id"].as_str().unwrap()
    );
    let complete = result.status == Status::Complete;
    if !complete
        && list(&floor["complete_answers"], "of")
            .iter()
            .any(|id| id == &question)
    {
        eprintln!("{question} missed complete. Gaps {:?}", gaps(result));
    }
    if complete {
        assert_eq!(
            expected["completeness"], "complete",
            "{question} false complete"
        );
        if list(&floor["complete_answers"], "of")
            .iter()
            .any(|id| id == &question)
        {
            score.complete += 1;
        }
    }
    let mut found = BTreeSet::new();
    let mut previous = None;
    for hit in hits(result) {
        let key = (hit.depth, &hit.symbol.citation.path, hit.symbol.name_at);
        assert!(previous.is_none_or(|p| p <= key));
        previous = Some(key);
        let from = id(&hit.symbol);
        let answer = list(expected, "results")
            .iter()
            .find(|r| r["symbol"] == from)
            .unwrap_or_else(|| panic!("{question} wrong result {from}"));
        assert_eq!(answer["depth"], hit.depth, "{question} {from}");
        match hit.certainty {
            Certainty::Certain => {
                assert_eq!(answer["certainty"], "certain", "{question} {from}");
                score.certain += 1;
            }
            Certainty::Possible => {
                if answer["certainty"] == "possible" {
                    score.possible += 1;
                } else {
                    assert!(!complete, "{question} {from}");
                }
            }
        }
        found.insert(from);
    }
    if complete {
        assert_eq!(
            found.len(),
            list(expected, "results").len(),
            "{question} missing result"
        );
    }
}

/// EXP-ACC-003/005, EXP-COV-002/003. Check the real resolver against
/// frozen source labels. Score a call site once per declared target and
/// distinct callers once per listed question.
#[test]
fn exp_acc_005_callers_against_every_label() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let read = |path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let floors = read(root.join("floors.json"));
    let mut scores = BTreeMap::<String, Score>::new();
    let mut folders: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    folders.sort();
    assert_eq!(folders.len(), 20);
    let mut count = 0;
    for folder in folders {
        let labels = read(folder.join("labels.json"));
        let manifest = read(folder.join("manifest.json"));
        let language = manifest["languages"][0].as_str().unwrap();
        let floor = &floors["callers"]["languages"][language];
        let score = scores.entry(language.into()).or_default();
        let fixture = labels["corpus"].as_str().unwrap();
        let mut p = Project::empty(fixture);
        for f in list(&manifest, "files") {
            let path = f["path"].as_str().unwrap();
            p.write(path, fs::read(folder.join("files").join(path)).unwrap());
        }
        p.update();
        for s in list(&labels, "symbols") {
            let subject = s["id"].as_str().unwrap();
            let name = s["name"].as_str().unwrap();
            let req = in_file(name, s["file"].as_str().unwrap());
            p.engine.only_definition = None;
            let ordinary = ask(&p, req.clone(), 1);
            let candidates = subjects(&ordinary);
            if !subject.ends_with('#') && s["requires"] == "syntax" {
                assert!(
                    candidates.iter().any(|id| id == subject),
                    "{fixture} {subject}"
                );
            }
            if candidates.len() > 1 {
                assert!(gaps(&ordinary).contains(&Gap::SeveralSymbols));
                assert!(hits(&ordinary).is_empty());
                check_empty(&ordinary);
            }
            let exact = subjects(&ordinary) == [subject];
            p.engine.only_definition = (!exact).then(|| target(&s["id"]));
            let direct = if exact {
                ordinary
            } else {
                ask(&p, req.clone(), 1)
            };
            let refs = p.engine.answer("r1".into(), p.accepted(req.clone()));
            assert_eq!(subjects(&direct), subjects(&refs));
            if s["requires"] == "syntax" {
                assert_eq!(subjects(&direct), [subject], "{fixture}");
            }
            if refs.status != Status::Complete && direct.status == Status::Complete {
                assert_eq!(refs.status, Status::Partial);
                assert_eq!(
                    sites(&refs),
                    ["imports src/uses.ts:2:23", "references src/uses.ts:4:31"]
                );
                assert!(
                    matches!(&direct.answer,Some(Answer::Callers{values,..}) if values.is_empty())
                );
                // Square has only an import and a parameter annotation.
                assert_eq!(
                    (fixture, subject),
                    ("typescript-members", "src/shapes.ts#Square"),
                    "{:?}",
                    gaps(&refs)
                );
            }
            let context = format!("{fixture} {subject}");
            check_sites(&labels, &context, subject, 1, &direct, score);
            for query in list(&labels, "queries")
                .iter()
                .filter(|q| q["operation"] == "callers" && q["subject"] == subject)
            {
                count += 1;
                let depth = query["depth"].as_u64().unwrap();
                let result = ask(&p, req.clone(), depth);
                if depth > 1 {
                    check_sites(&labels, &context, subject, depth, &result, score);
                }
                // EXP-DET-002. Timing is the sole variable field.
                let bytes = |mut r: QueryResult| {
                    r.usage.wall_ms = None;
                    serde_json::to_vec(&r).unwrap()
                };
                let again = if depth == 1 {
                    direct.clone()
                } else {
                    ask(&p, req.clone(), depth)
                };
                assert_eq!(bytes(result.clone()), bytes(again), "{context}");
                check_query(&labels, query, &result, floor, score);
            }
        }
    }
    assert_eq!(count, 51);
    check_floors("callers", &floors, scores);
}

fn check_floors(operation: &str, floors: &Value, scores: BTreeMap<String, Score>) {
    let mut below = vec![];
    for (language, score) in scores {
        let floor = &floors[operation]["languages"][&language];

        assert!(
            score
                .sites
                .get(&EvidenceClass::Syntactic)
                .copied()
                .unwrap_or_default()
                >= number(&floor["sites"]["required"]) as usize
        );
        let queries = &floor["queries"];
        let required = number(&floor["complete_answers"]["at_least"]) as usize;
        eprintln!(
            "{language} sites {:?} / {}, certain {}/{}, possible {}/{}, complete {}/{required}",
            score.sites,
            floor["sites"]["labelled"],
            score.certain,
            queries["certain"],
            score.possible,
            queries["possible"],
            score.complete
        );
        if score.complete < required {
            below.push(format!(
                "{language} complete {} of {required}",
                score.complete
            ));
        }
    }
    assert!(below.is_empty(), "below {operation} floors: {below:?}");
}

/// The direct dynamic call is possible. The longer path through middle
/// is certain and upgrades outer as well, one level later.
pub(super) fn paths_with_different_certainty() -> Project {
    let code = "def parse(): pass\ndef middle(): parse()\ndef run(f): f(); middle()\ndef outer(): run(parse)\n";
    let call = |from: &str, line, column, name: &str, rest| {
        edge(
            "calls",
            &format!("a.py#{from}"),
            ("a.py", line, column, name),
            rest,
        )
    };
    let edges = [
        call("middle", 2, 15, "parse", exact("a.py#parse")),
        call(
            "run",
            3,
            13,
            "f",
            json!({"resolution":"unresolvable","reason":"function_value","candidates":["a.py#parse"],"candidates_complete":true}),
        ),
        call("run", 3, 18, "middle", exact("a.py#middle")),
        call("outer", 4, 14, "run", exact("a.py#run")),
        edge(
            "references",
            "a.py#outer",
            ("a.py", 4, 18, "parse"),
            exact("a.py#parse"),
        ),
    ];
    Project::new("longer", &[("a.py", code)], &edges)
}

#[test]
fn exp_acc_003_a_better_path_does_not_replace_the_shortest_distance() {
    let p = paths_with_different_certainty();
    for depth in 1..=3 {
        let forward = callees::outgoing(&p, references("run"), depth);
        let parse = hits(&forward)
            .iter()
            .find(|h| id(&h.symbol) == "a.py#parse")
            .unwrap();
        assert_eq!(parse.depth, 1);
        assert_eq!(parse.sites.len(), if depth == 1 { 1 } else { 2 });
        assert_eq!(
            parse.certainty,
            if depth == 1 {
                Certainty::Possible
            } else {
                Certainty::Certain
            }
        );
        assert_eq!(forward.status, Status::Partial);
        let result = ask(&p, references("parse"), depth);
        assert_eq!(result.status, Status::Partial);
        for (name, minimum) in [("run", 1), ("outer", 2)] {
            let found = hits(&result)
                .iter()
                .find(|c| c.symbol.qualified_name == name);
            if depth < minimum {
                assert!(found.is_none());
                continue;
            }
            let hit = found.unwrap();
            assert_eq!(hit.depth, minimum);
            let expected = if depth == minimum {
                (Certainty::Possible, EvidenceClass::Unresolved)
            } else {
                (Certainty::Certain, EvidenceClass::Syntactic)
            };
            assert_eq!((hit.certainty, hit.class), expected);
        }
    }
}

#[test]
fn exp_cov_003_handing_a_value_on_is_not_a_call() {
    let p = resolved(
        "handoff",
        &[(
            "a.py",
            "def parse(x): return x\ndef batch(xs): return map(parse, xs)\n",
        )],
    );
    let r = ask(&p, references("parse"), 1);
    let Some(Answer::Callers {
        callers, values, ..
    }) = &r.answer
    else {
        panic!()
    };
    assert!(callers.is_empty());
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].from, "batch");
    assert_eq!(
        values[0].at,
        Position {
            line: 2,
            column: 27
        }
    );
    assert_eq!(r.status, Status::Complete, "{:?}", gaps(&r));
    check_empty(&r);
}

#[test]
fn exp_cov_002_only_proven_type_places_are_left_out_of_value_uses() {
    let p = resolved(
        "type",
        &[(
            "a.ts",
            "enum Mode { A }\nlet m: Mode = Mode.A;\ntype K = typeof Mode;\n",
        )],
    );
    let r = ask(&p, references("Mode"), 1);
    let Some(Answer::Callers {
        callers, values, ..
    }) = &r.answer
    else {
        panic!()
    };
    assert!(callers.is_empty());
    assert_eq!(
        values
            .iter()
            .map(|v| (v.at.line, v.at.column))
            .collect::<Vec<_>>(),
        [(2, 15), (3, 17)]
    );
}

#[test]
fn exp_cov_003_limits_count_the_subject_caller_and_each_site() {
    let p = resolved(
        "limited",
        &[("a.py", "def parse(): pass\nparse(); parse()\n")],
    );
    for limit in 0..=4 {
        let req = with(references("parse"), "limits", json!({"results":limit}));
        let r = ask(&p, req, 1);
        check_empty(&r);
        assert_eq!(r.status == Status::Complete, limit == 4);
        assert_eq!(codes(&r).contains(&"limit_reached".to_owned()), limit < 4);
        assert_eq!(subjects(&r).len(), usize::from(limit > 0));
        assert_eq!(hits(&r).len(), usize::from(limit >= 3));
        if let [file] = hits(&r) {
            assert_eq!(id(&file.symbol), "a.py#");
            assert_eq!(file.sites.len(), limit - 2);
        }
    }
    let timed = ask(
        &p,
        with(references("parse"), "limits", json!({"wall_ms":0})),
        1,
    );
    assert!(gaps(&timed).contains(&limit("wall_ms")));
    check_empty(&timed);
}

#[test]
fn exp_cov_002_expanded_names_and_only_current_files_in_scope_count() {
    let p = resolved(
        "expanded",
        &[
            ("a.py", "def parse(): pass\ndef run(): parse()\n"),
            ("b.py", "from a import run\ndef launch(): run()\n"),
            ("README.md", "run\n"),
        ],
    );
    let one = ask(&p, references("parse"), 1);
    assert_eq!(one.status, Status::Complete);
    let two = ask(&p, references("parse"), 2);
    assert_eq!(hits(&two).len(), 2);
    assert_eq!(codes(&two), ["name_in_data_file"]);
    let subset = with(references("parse"), "scope", json!(["a.py"]));
    // launch is exactly at the limit at depth two. Only depth three
    // would expand it and therefore needs the outside_scope reason.
    let only = ask(&p, subset.clone(), 2);
    assert_eq!(only.status, Status::Complete);
    assert_eq!(hits(&only).len(), 1);
    let deeper = ask(&p, subset.clone(), 3);
    assert_eq!(hits(&deeper), hits(&only));
    assert_eq!(codes(&deeper), ["outside_scope"]);
    // The omitted call and the README mentioning run are distinct.
    assert_eq!(outside_scope(&deeper), (&[][..], 2));
    p.write("b.py", "from a import run\n");
    let changed = ask(&p, references("parse"), 2);
    assert_eq!(changed.status, Status::Partial);
    assert_eq!(hits(&changed).len(), 1);
    for depth in [2, 3] {
        let omitted = ask(&p, subset.clone(), depth);
        assert_eq!(codes(&omitted), ["stale_files", "outside_scope"]);
        assert!(!serde_json::to_string(&omitted).unwrap().contains("b.py"));
    }
}

#[test]
fn exp_cov_002_metadata_keeps_a_call_under_another_name_open() {
    for decorator in ["", "@inject()"] {
        let ts = format!(
            "declare function inject(): any;\nclass Parser {{}}\n{decorator} class A {{ constructor(p: Parser) {{}} }}\nfunction unknown(f: any) {{ f(); }}\n"
        );
        let p = resolved("metadata", &[("a.ts", &ts)]);
        let r = ask(&p, references("Parser"), 1);
        let Some(Answer::Callers {
            callers, values, ..
        }) = &r.answer
        else {
            panic!()
        };
        assert!(callers.is_empty());
        assert_eq!(values.len(), usize::from(!decorator.is_empty()));
        assert_eq!(
            r.status == Status::Complete,
            decorator.is_empty(),
            "{:?}",
            gaps(&r)
        );
        check_empty(&r);
    }
}

#[test]
fn exp_cov_002_implements_is_a_type_and_extends_reads_a_class_value() {
    for clause in ["implements", "extends"] {
        let ts = format!(
            "class Parser {{}}\nclass A {clause} Parser {{}}\nfunction unknown(f: any) {{ f(); }}\n"
        );
        let p = resolved("heritage", &[("a.ts", &ts)]);
        let refs = p.ask(references("Parser"));
        assert_eq!(refs.status, Status::Partial);
        let result = ask(&p, references("Parser"), 1);
        assert!(hits(&result).is_empty());
        assert_eq!(
            result.status == Status::Complete,
            clause == "implements",
            "{clause} {:?}",
            gaps(&result)
        );
        check_empty(&result);
    }
}

/// EXP-ACC-003, EXP-COV-002/003, ZEXP-181. Only the second expansion
/// examines Shape.create. A project decorator can keep that method, as
/// can a named getattr read even when the wrapper itself is the builtin.
#[test]
fn exp_cov_003_method_wrapper_proof_is_local_to_the_expanded_caller() {
    for (decorator, read, expected) in [
        ("staticmethod", "", Status::Complete),
        ("classmethod", "", Status::Complete),
        ("keep", "", Status::Partial),
        (
            "staticmethod",
            "saved = getattr(Shape, 'create')",
            Status::Partial,
        ),
    ] {
        let code = format!(
            "def unknown(f): return f()
def keep(f): return f
def parse(): return 1
class Shape:
    @{decorator}
    def create(*args): return parse()
    def creates(self): pass
def make(): return Shape.create()
{read}
"
        );
        let p = resolved("method-wrapper", &[("shapes.py", &code)]);
        let direct = ask(&p, references("parse"), 1);
        assert_eq!(
            direct.status,
            Status::Complete,
            "{decorator} {read} {:?}",
            gaps(&direct)
        );
        assert_eq!(hits(&direct).len(), 1);
        assert_eq!(id(&hits(&direct)[0].symbol), "shapes.py#Shape.create");
        let two = ask(&p, references("parse"), 2);
        assert_eq!(
            hits(&two)
                .iter()
                .map(|c| (c.symbol.qualified_name.as_str(), c.depth))
                .collect::<Vec<_>>(),
            [("Shape.create", 1), ("make", 2)]
        );
        assert_eq!(two.status, expected, "{decorator} {read} {:?}", gaps(&two));
        if expected == Status::Partial {
            let unknown = gaps(&two).iter().any(|gap| {
                matches!(gap, Gap::UnresolvedSites { sites, .. }
                    if sites.iter().any(|s| s.at.line == 1))
            });
            assert!(unknown, "{decorator} {read} {:?}", gaps(&two));
        }
    }
}

/// EXP-ACC-003, EXP-COV-002, EXP-ISO-001. The second caller is back in
/// scope, but finding it would require expanding a caller outside it.
#[test]
fn exp_cov_002_callers_cannot_skip_an_intermediate_caller_outside_scope() {
    let p = resolved(
        "callers-scope",
        &[
            ("a.py", "def parse(): pass\nfrom b import g\ndef h(): g()\n"),
            ("b.py", "from a import parse\ndef g(): parse()\n"),
        ],
    );
    let all = ask(&p, references("parse"), 2);
    assert_eq!(
        hits(&all)
            .iter()
            .map(|hit| (id(&hit.symbol), hit.depth))
            .collect::<Vec<_>>(),
        [("b.py#g".to_owned(), 1), ("a.py#h".to_owned(), 2)]
    );
    let request = with(references("parse"), "scope", json!(["a.py"]));
    let one = ask(&p, request.clone(), 1);
    assert!(hits(&one).is_empty());
    assert_eq!(one.status, Status::Complete, "{:?}", gaps(&one));
    let two = ask(&p, request, 2);
    assert!(hits(&two).is_empty());
    assert_eq!(two.status, Status::Partial, "{:?}", gaps(&two));
    assert_eq!(codes(&two), ["outside_scope"]);
    assert_eq!(outside_scope(&two), (&[][..], 1));
    check_empty(&two);
    assert!(!serde_json::to_string(&two).unwrap().contains("b.py"));
}

fn outside_scope(result: &QueryResult) -> (&[TextMatch], u64) {
    gaps(result)
        .iter()
        .find_map(|gap| match gap {
            Gap::OutsideScope { sites, total } => Some((sites.as_slice(), *total)),
            _ => None,
        })
        .expect("outside_scope")
}

#[test]
fn exp_iso_001_a_caller_beyond_the_grant_does_not_count() {
    let files = [
        ("a.py", "def parse(): pass\n"),
        ("b.py", "from a import parse\ndef withheld(): parse()\n"),
    ];
    for count in [1, 2] {
        let p = records::resolved_in_grant(
            "caller-grant",
            &files[..count],
            Scope::paths(&["a.py"]).unwrap(),
        );
        let request = with(references("parse"), "scope", json!(["a.py"]));
        let result = ask(&p, request, 2);
        assert_eq!(result.status, Status::Complete, "{:?}", gaps(&result));
        assert!(hits(&result).is_empty());
        assert!(gaps(&result).is_empty());
    }
}

/// EXP-ISO-001. A path from h to parse through a withheld g is not
/// a path in the grant. The visible import alone cannot prove the path.
#[test]
fn exp_iso_001_withheld_intermediate_caller_is_indistinguishable_from_missing() {
    let files = [
        ("a.py", "def parse(): pass\nfrom b import g\ndef h(): g()\n"),
        ("b.py", "from a import parse\ndef g(): parse()\n"),
    ];
    let mut previous = None;
    for count in [1, 2] {
        let p = records::resolved_in_grant(
            "intermediate-grant",
            &files[..count],
            Scope::paths(&["a.py"]).unwrap(),
        );
        let result = ask(&p, references("parse"), 2);
        assert!(hits(&result).is_empty());
        assert_eq!(result.status, Status::Complete, "{:?}", gaps(&result));
        assert!(gaps(&result).is_empty());
        check_empty(&result);
        let text = serde_json::to_string(&result).unwrap();
        assert!(!text.contains("b.py"));
        let answer = (result.answer, result.completeness);
        if let Some(before) = previous {
            assert_eq!(answer, before);
        }
        previous = Some(answer);
    }
}

#[path = "call_scope_tests.rs"]
mod scope;

/// EXP-COV-002, EXP-ACC-003. setup calls helper, never helper_line. make
/// calls Shape, which runs setup through a hook, without naming setup.
#[test]
fn exp_cov_002_stored_constructor_value() {
    for change in [
        "S = Shape\nS.__init__ = setup",
        "Shape.__init__ = setup",
        "setattr(Shape, '__init__', setup)",
    ] {
        let patch = format!(
            "from shape import Shape\ndef helper(): pass\ndef helper_line(): pass\ndef setup(self): helper()\n{change}\n"
        );
        let p = resolved(
            "stored-constructor",
            &[
                (
                    "shape.py",
                    "class Shape: pass\ndef make(): return Shape()\n",
                ),
                ("patch.py", &patch),
            ],
        );
        for (name, depth) in [("helper", 2), ("setup", 1)] {
            let r = ask(&p, references(name), depth);
            assert_eq!(r.status, Status::Partial, "{change} {name} {:?}", gaps(&r));
            let at = Position {
                line: patch.lines().count() as u32,
                column: change.lines().last().unwrap().find("setup").unwrap() as u32 + 1,
            };
            assert!(
                gaps(&r)
                    .iter()
                    .any(|g| matches!(g,Gap::UnresolvedSites{sites,..}
                if sites.iter().any(|s| s.citation.path=="patch.py" && s.at==at))),
                "{change} {name} {:?}",
                gaps(&r)
            );
        }
    }
}

/// EXP-ISO-001. The value in patch.py can turn make into a caller in scope.
/// A grant excluding the patch must reveal neither the write nor its effect.
#[test]
fn exp_iso_001_stored_constructor_outside_scope() {
    let files = [
        (
            "shape.py",
            "class Shape: pass\ndef make(): return Shape()\ndef setup(self): pass\ndef setup_line(self): pass\n",
        ),
        (
            "patch.py",
            "from shape import Shape, setup\nS = Shape\nS.__init__ = setup\n",
        ),
    ];
    let mut p = resolved("outside-constructor", &files);
    let req = with(references("setup"), "scope", json!(["shape.py"]));
    let r = ask(&p, req, 1);
    assert_eq!(r.status, Status::Partial);
    assert!(!serde_json::to_string(&r).unwrap().contains("patch.py"));
    assert!(
        gaps(&r)
            .iter()
            .any(|g| matches!(g, Gap::UnresolvedSites{sites,..}
        if sites.iter().any(|s| s.citation.path == "shape.py" && s.at.line == 3)))
    );
    let granted = Scope::paths(&["shape.py"]).unwrap();
    p.force_a_grant_on_a_wider_index(granted);
    let r = ask(&p, references("setup"), 1);
    assert_eq!(r.status, Status::Complete, "{:?}", gaps(&r));
}

/// EXP-FRESH-004. A plain value use alone is insufficient. A hook write
/// elsewhere in the grant changes its coverage until the write is removed.
#[test]
fn exp_fresh_004_stored_constructor_changed_elsewhere() {
    let p = resolved(
        "changed-constructor",
        &[
            (
                "shape.py",
                "class Shape: pass\ndef setup(self): pass\nsaved = setup\n",
            ),
            ("patch.py", "from shape import Shape, saved\n"),
        ],
    );
    let req = with(references("setup"), "scope", json!(["shape.py"]));
    for (write, status) in [
        ("", Status::Complete),
        ("Shape.__init__ = saved", Status::Partial),
        ("", Status::Complete),
    ] {
        p.write(
            "patch.py",
            format!("from shape import Shape, saved\n{write}\n"),
        );
        p.update();
        let r = ask(&p, req.clone(), 1);
        assert_eq!(r.status, status, "{write} {:?}", gaps(&r));
        if status == Status::Partial {
            assert!(!serde_json::to_string(&r).unwrap().contains("patch.py"));
            assert!(
                gaps(&r)
                    .iter()
                    .any(|g| matches!(g,Gap::UnresolvedSites{sites,..}
                if sites.iter().any(|s| s.citation.path=="shape.py" && s.at.line==3)))
            );
        }
    }
}
