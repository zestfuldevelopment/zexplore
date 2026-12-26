//! EXP-ACC-003/005, EXP-COV-002/003, EXP-DET-002.
use super::*;

pub(in super::super) fn callees_request(p: &Project, req: Value, depth: u64) -> Accepted {
    let mut accepted = p.accepted(req);
    let Query::References { name, path } = accepted.query else {
        unreachable!()
    };
    accepted.query = Query::Callees {
        name,
        path,
        depth: depth.try_into().unwrap(),
    };
    accepted
}

pub(super) fn outgoing(p: &Project, req: Value, depth: u64) -> QueryResult {
    let result = p.engine.answer("r1".into(), callees_request(p, req, depth));
    assert!(
        matches!(result.status, Status::Complete | Status::Partial),
        "{result:?}"
    );
    check_empty(&result);
    result
}

fn check_outgoing(labels: &Value, q: &Value, result: &QueryResult, score: &mut Score) {
    let depth = q["depth"].as_u64().unwrap();
    let complete = result.status == Status::Complete;
    let mut expanded = BTreeSet::from([q["subject"].as_str().unwrap().to_owned()]);
    let mut seen = BTreeSet::new();
    let mut sites = BTreeSet::new();
    for hit in hits(result) {
        let to = id(&hit.symbol);
        assert!(seen.insert(to.clone()) && !hit.sites.is_empty(), "{q}");
        if hit.depth < depth {
            expanded.insert(to.clone());
        }
        for call in &hit.sites {
            let site = &call.site;
            let from = format!("{}#{}", site.citation.path, site.from);
            assert_eq!(to, format!("{}#{}", site.to.path, site.to.qualified_name));
            assert_eq!(site.kind, EdgeKind::Calls);
            assert_eq!(site.citation, line(site.citation.path.clone(), site.at));
            assert!(site.evidence.producer.version.ends_with(&RULES[..12]));
            let edge = incoming(labels, &to)
                .into_iter()
                .find(|e| {
                    let pos = &e["site"];
                    e["from"] == from
                        && pos["file"] == site.citation.path
                        && pos["line"] == site.at.line
                        && pos["column"] == site.at.column
                })
                .unwrap_or_else(|| panic!("wrong site for {q}: {site:?}"));
            let key = (from, to.clone(), edge["id"].as_str().unwrap());
            assert!(sites.insert(key), "{q} repeats {site:?}");
            let class = site.evidence.class;
            if call.certainty == Certainty::Certain {
                assert_eq!(edge["to"], to, "{q}");
                assert!(class <= EvidenceClass::Syntactic);
                if class == EvidenceClass::Syntactic {
                    assert_eq!(edge["requires"], "syntax", "{q}");
                }
            }
            if edge["to"] == to {
                if edge["requires"] == "syntax" {
                    assert_eq!(call.certainty, Certainty::Certain, "{q}");
                }
                if depth == 1 {
                    *score.sites.entry(class).or_default() += 1;
                }
            }
        }
    }
    assert!(
        sites.iter().all(|(from, _, _)| expanded.contains(from)),
        "{q}"
    );
    for e in list(labels, "edges")
        .iter()
        .filter(|e| e["kind"] == "calls")
    {
        let from = e["from"].as_str().unwrap();
        if !expanded.contains(from) {
            continue;
        }
        if list(&q["expected"], "blockers").contains(&e["id"]) {
            let site = &e["site"];
            assert!(gaps(result).iter().any(|gap| matches!(gap,Gap::UnresolvedSites{sites,..} if sites.iter().any(|actual| {
                site["file"]==actual.citation.path && site["line"]==actual.at.line && site["column"]==actual.at.column
            }))), "{q} missing open site {e}, got {:?}",gaps(result));
        }
        let targets = e["to"]
            .as_str()
            .into_iter()
            .chain(list(e, "candidates").iter().map(|c| c.as_str().unwrap()));
        for to in targets {
            if complete || (e["to"] == to && e["requires"] == "syntax") {
                let key = (from.to_owned(), to.to_owned(), e["id"].as_str().unwrap());
                assert!(sites.contains(&key), "{q} missing {e}");
            }
        }
    }
}

fn by_id(p: &mut Project, labels: &Value, id: &Value, depth: u64, backwards: bool) -> QueryResult {
    let s = list(labels, "symbols")
        .iter()
        .find(|s| s["id"] == *id)
        .unwrap();
    let req = in_file(s["name"].as_str().unwrap(), s["file"].as_str().unwrap());
    p.engine.only_definition = Some(target(id));
    let result = if backwards {
        ask(p, req, depth)
    } else {
        outgoing(p, req, depth)
    };
    p.engine.only_definition = None;
    if s["requires"] == "syntax" {
        assert_eq!(subjects(&result), [id.as_str().unwrap()]);
    }
    result
}

fn pair(r: &QueryResult, other: &Value) -> Option<(u64, Certainty, EvidenceClass)> {
    hits(r)
        .iter()
        .find(|h| *other == id(&h.symbol))
        .map(|h| (h.depth, h.certainty, h.class))
}

#[test]
fn exp_acc_005_callees_against_every_label() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures");
    let read = |path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let floors = read(root.join("floors.json"));
    let mut scores = BTreeMap::<String, Score>::new();
    let mut count = 0;
    let mut complete = 0;
    let mut pairs = 0;
    let mut found = 0;
    for fixture in floors["fixtures"].as_object().unwrap().keys() {
        let folder = root.join(fixture);
        let labels = read(folder.join("labels.json"));
        let manifest = read(folder.join("manifest.json"));
        let language = manifest["languages"][0].as_str().unwrap();
        let floor = &floors["callees"]["languages"][language];
        let score = scores.entry(language.into()).or_default();
        let mut p = Project::empty(fixture);
        let mut updated = Project::empty(fixture);
        // Replace an earlier body at the same paths in the second index.
        for f in list(&manifest, "files") {
            let path = f["path"].as_str().unwrap();
            if let Some(g) = Grammar::from_path(path) {
                let previous = match g.language() {
                    Language::Python => "def prior(): prior()\n",
                    Language::Rust => "fn prior() { prior(); }\n",
                    Language::TypeScript => "function prior() { prior(); }\n",
                };
                updated.write(path, previous);
            }
        }
        updated.update();
        for f in list(&manifest, "files") {
            let path = f["path"].as_str().unwrap();
            let bytes = fs::read(folder.join("files").join(path)).unwrap();
            p.write(path, &bytes);
            updated.write(path, &bytes);
        }
        p.update();
        updated.update();
        let mut answers = BTreeMap::new();
        for q in list(&labels, "queries")
            .iter()
            .filter(|q| q["operation"] == "callees")
        {
            count += 1;
            let subject = &q["subject"];
            let depth = q["depth"].as_u64().unwrap();
            let s = list(&labels, "symbols")
                .iter()
                .find(|s| s["id"] == *subject)
                .unwrap();
            let req = in_file(s["name"].as_str().unwrap(), s["file"].as_str().unwrap());
            let ordinary = outgoing(&p, req, depth);
            if s["requires"] == "syntax" && !subject.as_str().unwrap().ends_with('#') {
                assert!(
                    subjects(&ordinary).iter().any(|id| subject == id),
                    "{fixture} {q}"
                );
            }
            if subjects(&ordinary).len() > 1 {
                assert!(gaps(&ordinary).contains(&Gap::SeveralSymbols));
                assert!(hits(&ordinary).is_empty());
            }
            let result = by_id(&mut p, &labels, subject, depth, false);
            complete += usize::from(result.status == Status::Complete);
            if subjects(&ordinary) == [subject.as_str().unwrap()] {
                assert_eq!(ordinary.answer, result.answer);
            }
            let again = by_id(&mut p, &labels, subject, depth, false);
            let bytes = |mut r: QueryResult| {
                r.usage.wall_ms = None;
                serde_json::to_vec(&r).unwrap()
            };
            assert_eq!(bytes(result.clone()), bytes(again), "{fixture} {q}");
            let changed = by_id(&mut updated, &labels, subject, depth, false);
            assert_eq!(result.answer, changed.answer, "{fixture} {q}");
            assert_eq!(result.completeness, changed.completeness, "{fixture} {q}");
            check_query(&labels, q, &result, floor, score);
            check_outgoing(&labels, q, &result, score);
            answers.insert((subject.as_str().unwrap(), depth), result);
        }
        for q in list(&labels, "queries")
            .iter()
            .filter(|q| q["operation"] == "callers")
        {
            let depth = q["depth"].as_u64().unwrap();
            let to = &q["subject"];
            let reverse = by_id(&mut p, &labels, to, depth, true);
            for hit in list(&q["expected"], "results") {
                let from = &hit["symbol"];
                let forward = &answers[&(from.as_str().unwrap(), depth)];
                let reached = pair(forward, to);
                assert_eq!(reached, pair(&reverse, from), "{fixture} {q} {hit}");
                if reached.is_some() {
                    found += 1;
                } else {
                    assert_eq!(forward.status, Status::Partial, "{fixture} {q} {hit}");
                    assert_eq!(reverse.status, Status::Partial, "{fixture} {q} {hit}");
                }
                pairs += 1;
            }
        }
    }
    assert_eq!((count, pairs), (194, 113));
    eprintln!(
        "{count} questions, {complete} complete, {found}/{pairs} pairs present in both directions, {} absent in both",
        pairs - found
    );
    check_floors("callees", &floors, scores);
}

#[test]
fn exp_cov_002_an_outside_helper_can_call_into_a_broken_file() {
    let p = resolved(
        "outside-broken",
        &[
            ("a.py", "from b import g\ndef f(): g()\n"),
            ("b.py", "import broken\ndef g(): broken.load()\n"),
            ("broken.py", "def load(\n"),
        ],
    );
    let all = outgoing(&p, in_file("f", "a.py"), 2);
    assert_eq!(all.status, Status::Partial);
    assert!(codes(&all).contains(&"parse_errors".to_string()));
    assert!(hits(&all).iter().any(|h| id(&h.symbol) == "b.py#g"));
    assert_eq!(unresolved(&all), (vec!["b.py:2:17".into()], 1));

    let req = with(in_file("f", "a.py"), "scope", json!(["a.py"]));
    let narrow = outgoing(&p, req, 2);
    assert_eq!(narrow.status, Status::Partial);
    assert!(hits(&narrow).is_empty());
    assert_eq!(codes(&narrow), ["outside_scope"]);
    let (sites, total) = outside_scope(&narrow);
    assert_eq!((sites.len(), total), (1, 1));
    assert_eq!(sites[0].citation.path, "a.py");
    assert_eq!(
        sites[0].at,
        Position {
            line: 2,
            column: 10
        }
    );
    let text = serde_json::to_string(&narrow).unwrap();
    assert!(!text.contains("b.py") && !text.contains("broken"));
}

#[test]
fn exp_cov_002_expand_only_current_symbols_inside_the_scope() {
    let p = resolved(
        "scope",
        &[
            ("a.py", "from b import middle\ndef top(): middle()\n"),
            ("b.py", "def middle(): nested()\ndef nested(): pass\n"),
            ("README.md", "top middle nested\n"),
        ],
    );
    let all = outgoing(&p, references("top"), 2);
    assert_eq!(all.status, Status::Complete);
    assert_eq!(hits(&all).len(), 2);
    let scope = with(references("top"), "scope", json!(["a.py"]));
    for depth in [1, 2] {
        let narrow = outgoing(&p, scope.clone(), depth);
        assert_eq!(narrow.status, Status::Partial);
        assert!(hits(&narrow).is_empty());
        assert_eq!(codes(&narrow), ["outside_scope"]);
        let (sites, total) = outside_scope(&narrow);
        assert_eq!((sites.len(), total), (1, 1));
        assert_eq!(sites[0].citation.path, "a.py");
        assert_eq!(
            sites[0].at,
            Position {
                line: 2,
                column: 12
            }
        );
        let text = serde_json::to_string(&narrow).unwrap();
        assert!(!text.contains("b.py") && !text.contains("middle"));
    }
    p.write("b.py", "def middle(): pass\n");
    let changed = outgoing(&p, references("top"), 2);
    assert!(hits(&changed).is_empty());
    assert_eq!(codes(&changed), ["stale_files"]);
    let hidden = outgoing(&p, scope, 2);
    assert_eq!(codes(&hidden), ["stale_files"]);
    assert!(!serde_json::to_string(&hidden).unwrap().contains("b.py"));
}

#[test]
fn exp_cov_002_zexp_186_file_gaps_leave_outgoing_uncertainty_separate() {
    let source = "def load(callback): callback()\ndef loads(): pass\ndef run(): load(loads)\n";
    for (file, reason) in [
        (Some(("script.sh", "true\n")), "unsupported_files"),
        (Some(("broken.py", "def (\n")), "parse_errors"),
        (None, "skipped_files"),
    ] {
        let mut files = vec![("a.py", source)];
        files.extend(file);
        let p = resolved(reason, &files);
        let mut request = in_file("run", "a.py");
        if file.is_none() {
            request = with(request, "scope", json!(["a.py", "missing.py"]));
        }

        let direct = outgoing(&p, request.clone(), 1);
        assert_eq!(direct.status, Status::Partial, "{reason}");
        assert_eq!(codes(&direct), [reason]);
        assert_eq!(hits(&direct).len(), 1);
        let hit = &hits(&direct)[0];
        assert_eq!(id(&hit.symbol), "a.py#load");
        assert_eq!(hit.sites[0].site.evidence.class, EvidenceClass::Syntactic);

        let expanded = outgoing(&p, request, 2);
        assert_eq!(expanded.status, Status::Partial, "{reason}");
        assert_eq!(codes(&expanded), [reason, "unresolved_sites"]);
        assert_eq!(unresolved(&expanded), (vec!["a.py:1:21".into()], 1));
    }

    let p = resolved(
        "inferred-with-unsupported-file",
        &[
            ("a.py", "import service\ndef run(): service.load()\n"),
            ("service.py", "def load(): pass\ndef loads(): pass\n"),
            ("patch.py", "import service\nservice.load = service.loads\n"),
            ("script.sh", "true\n"),
        ],
    );
    let inferred = outgoing(&p, in_file("run", "a.py"), 1);
    assert_eq!(inferred.status, Status::Partial);
    assert_eq!(codes(&inferred), ["unsupported_files", "unresolved_sites"]);
    let [hit] = hits(&inferred) else {
        panic!("{inferred:?}");
    };
    assert_eq!(id(&hit.symbol), "service.py#load");
    let [call] = hit.sites.as_slice() else {
        panic!("{hit:?}");
    };
    assert_eq!(call.site.evidence.class, EvidenceClass::Inferred);
    assert_eq!(unresolved(&inferred), (vec!["a.py:2:20".into()], 1));
}

#[test]
fn exp_cov_003_the_limit_counts_the_subject_each_symbol_and_each_call() {
    let p = resolved(
        "limits",
        &[("a.py", "def parse(): pass\ndef run(): parse(); parse()\n")],
    );
    for n in 0..=4 {
        let r = outgoing(
            &p,
            with(references("run"), "limits", json!({"results":n})),
            1,
        );
        assert_eq!(r.status == Status::Complete, n == 4);
        assert_eq!(gaps(&r).contains(&limit("results")), n < 4);
        assert_eq!(subjects(&r).len(), usize::from(n > 0));
        assert_eq!(hits(&r).len(), usize::from(n >= 3));
        if let [hit] = hits(&r) {
            assert_eq!(hit.sites.len(), n - 2);
        }
    }
    let timed = outgoing(
        &p,
        with(references("run"), "limits", json!({"wall_ms":0})),
        1,
    );
    assert!(gaps(&timed).contains(&limit("wall_ms")));
    assert_eq!(
        codes(&outgoing(&p, references("absent"), 1)),
        ["subject_not_found"]
    );
}

#[test]
fn exp_acc_003_defaults_decorators_and_nested_bodies() {
    let p = resolved(
        "owners",
        &[(
            "a.py",
            concat!(
                "def track(f): return f\ndef make(): pass\ndef visit(): pass\n",
                "def outer():\n    @track\n    def inner(x=make()):\n",
                "        return lambda: visit()\n    return inner\n"
            ),
        )],
    );
    let targets = |name| {
        hits(&outgoing(&p, references(name), 1))
            .iter()
            .map(|h| id(&h.symbol))
            .collect::<Vec<_>>()
    };
    assert_eq!(targets("outer"), ["a.py#track"]);
    assert_eq!(targets("inner"), ["a.py#make", "a.py#visit"]);
}

#[test]
fn exp_cov_002_open_calls_inside_a_candidate_block_only_when_expanded() {
    let src = "def outer(f): f()\ndef middle(g): g()\n";
    let call = |owner: &str, line, column, name, candidates| {
        edge(
            "calls",
            owner,
            ("a.py", line, column, name),
            json!({"resolution":"unresolvable","reason":"function_value","candidates":candidates,"candidates_complete":true}),
        )
    };
    let p = Project::new(
        "possible",
        &[("a.py", src)],
        &[
            call("a.py#outer", 1, 15, "f", json!(["a.py#middle"])),
            call("a.py#middle", 2, 16, "g", json!([])),
        ],
    );
    for depth in [1, 2] {
        let r = outgoing(&p, references("outer"), depth);
        assert_eq!(hits(&r)[0].certainty, Certainty::Possible);
        let [Gap::UnresolvedSites { sites, total }] = gaps(&r) else {
            panic!("{r:?}")
        };
        assert_eq!(*total, depth);
        assert_eq!(sites.len() as u64, depth);
    }
}

/// EXP-ISO-001. A missing import and an import from a withheld file
/// have to give the same answer under a grant of a.py alone.
#[test]
fn exp_iso_001_a_callee_beyond_the_grant_is_unresolved() {
    let files = [
        ("a.py", "from b import middle\ndef top(): middle()\n"),
        ("b.py", "def middle(): pass\n"),
    ];
    let mut previous = None;
    for count in [2, 1] {
        let p = records::resolved_in_grant(
            "callee-grant",
            &files[..count],
            Scope::paths(&["a.py"]).unwrap(),
        );
        let result = outgoing(&p, references("top"), 1);
        assert!(hits(&result).is_empty());
        assert_eq!(result.status, Status::Partial, "{result:?}");
        assert_eq!(codes(&result), ["unresolved_sites"]);
        assert_eq!(unresolved(&result), (vec!["a.py:2:12".into()], 1));
        let text = serde_json::to_string(&result).unwrap();
        assert!(!text.contains("b.py") && !text.contains("middle"));
        let answer = (result.answer, result.completeness);
        if let Some(before) = previous {
            assert_eq!(answer, before);
        }
        previous = Some(answer);
    }
}

/// EXP-ACC-003, EXP-COV-002. Two possible targets at one place count
/// once. The unresolved call and the boundary are independent reasons.
#[test]
fn exp_cov_002_possible_callees_outside_scope_count_once_per_call() {
    let p = Project::new(
        "possible-scope",
        &[
            ("a.py", "def outer(f): f()\n"),
            ("b.py", "def other(): pass\ndef otherwise(): pass\n"),
        ],
        &[edge(
            "calls",
            "a.py#outer",
            ("a.py", 1, 15, "f"),
            json!({"resolution":"unresolvable","reason":"function_value",
                "candidates":["b.py#other","b.py#otherwise"],"candidates_complete":true}),
        )],
    );
    let all = outgoing(&p, references("outer"), 1);
    assert_eq!(hits(&all).len(), 2);
    assert!(
        hits(&all)
            .iter()
            .all(|h| h.certainty == Certainty::Possible)
    );
    let scope = with(references("outer"), "scope", json!(["a.py"]));
    let narrow = outgoing(&p, scope, 1);
    assert!(hits(&narrow).is_empty());
    assert_eq!(codes(&narrow), ["unresolved_sites", "outside_scope"]);
    let (sites, total) = outside_scope(&narrow);
    assert_eq!((sites.len(), total), (1, 1));
    assert_eq!(sites[0].citation.path, "a.py");
    assert_eq!(
        sites[0].at,
        Position {
            line: 1,
            column: 15
        }
    );
    let text = serde_json::to_string(&narrow).unwrap();
    assert!(!text.contains("b.py") && !text.contains("other"));
}

#[test]
fn exp_cov_002_outside_scope_lists_the_first_sites_and_counts_them_all() {
    let count = LISTED + 2;
    let source = format!(
        "from b import middle\ndef top():\n{}",
        "    middle()\n".repeat(count)
    );
    let p = resolved(
        "many-outside",
        &[("a.py", &source), ("b.py", "def middle(): pass\n")],
    );
    let scope = with(references("top"), "scope", json!(["a.py"]));
    let narrow = outgoing(&p, scope, 1);
    let (sites, total) = outside_scope(&narrow);
    assert_eq!((sites.len(), total), (LISTED, count as u64));
    for (i, site) in sites.iter().enumerate() {
        assert_eq!(site.citation.path, "a.py");
        assert_eq!(
            site.at,
            Position {
                line: i as u32 + 3,
                column: 5
            }
        );
    }
}

/// EXP-ISO-001, EXP-COV-003. The index records both library imports
/// and builtins as external. Only a whole grant can rely on that here.
#[test]
fn exp_cov_003_external_calls_under_a_restricted_grant_stay_open() {
    let files = [("a.py", "def top(items): return len(items)\n")];
    let whole = resolved("builtin", &files);
    let complete = outgoing(&whole, references("top"), 1);
    assert!(hits(&complete).is_empty());
    assert_eq!(complete.status, Status::Complete);
    let restricted =
        records::resolved_in_grant("builtin-grant", &files, Scope::paths(&["a.py"]).unwrap());
    let limited = outgoing(&restricted, references("top"), 1);
    assert!(hits(&limited).is_empty());
    assert_eq!(codes(&limited), ["unresolved_sites"]);
    assert_eq!(unresolved(&limited), (vec!["a.py:1:24".into()], 1));
}

// EXP-ACC-003, EXP-COV-002. In Python and Node, make reaches helper
// implicitly, except for py-body where helper runs as the class is defined.
// The written calls end at Shape going out and at the method (or module)
// coming back. Agreement between the two walks alone misses this gap.
#[test]
fn exp_cov_002_implicit_construction() {
    // Case, file, source, direct caller of helper, class and method gap sites.
    let cases = [
        (
            "py-init",
            "a.py",
            "def helper(): pass\nclass Shape:\n    def __init__(self): helper()\ndef make(): return Shape()\ndef helper_line(): pass\n",
            "Shape.__init__",
            "2:7",
            "3:9",
        ),
        (
            "py-new",
            "a.py",
            "def helper(): pass\nclass Shape:\n    def __new__(cls):\n        helper()\n        return object.__new__(cls)\ndef make(): return Shape()\ndef helper_line(): pass\n",
            "Shape.__new__",
            "2:7",
            "3:9",
        ),
        (
            "py-inherit",
            "a.py",
            "def helper(): pass\nclass Base:\n    def __init__(self): helper()\nclass Shape(Base):\n    pass\ndef make(): return Shape()\ndef helper_line(): pass\n",
            "Base.__init__",
            "4:7",
            "3:9",
        ),
        (
            "py-post",
            "a.py",
            "from dataclasses import dataclass\ndef helper(): pass\n@dataclass\nclass Shape:\n    x: int\n    def __post_init__(self): helper()\ndef make(): return Shape(1)\ndef helper_line(): pass\n",
            "Shape.__post_init__",
            "4:7",
            "6:9",
        ),
        (
            "py-body",
            "a.py",
            "def helper(): return 1\nclass Shape:\n    x = helper()\ndef make(): return Shape()\ndef helper_line(): pass\n",
            "",
            "2:7",
            "",
        ),
        (
            "ts-ctor",
            "a.ts",
            "function helper() {}\nclass Shape { constructor() { helper(); } }\nexport function make() { return new Shape(); }\nfunction helper_line() {}\n",
            "Shape.constructor",
            "2:7",
            "2:15",
        ),
        (
            "ts-field",
            "a.ts",
            "function helper() { return 1; }\nclass Shape { x = helper(); }\nexport function make() { return new Shape(); }\nfunction helper_line() {}\n",
            "",
            "2:7",
            "",
        ),
        (
            "ts-super",
            "a.ts",
            "function helper() {}\nclass Base { constructor() { helper(); } }\nclass Shape extends Base { constructor() { super(); } }\nexport function make() { return new Shape(); }\nfunction helper_line() {}\n",
            "Base.constructor",
            "3:7",
            "2:14",
        ),
        // ZEXP-195. The with statement and property read still add no
        // edges. The reverse walk does flag __enter__ as a special method.
        (
            "py-with",
            "a.py",
            "def helper(): pass\nclass Shape:\n    def __enter__(self): helper()\n    def __exit__(self, *a): pass\ndef make():\n    s = Shape()\n    with s: pass\ndef helper_line(): pass\n",
            "Shape.__enter__",
            "",
            "3:9",
        ),
        (
            "py-prop",
            "a.py",
            "def helper(): pass\nclass Shape:\n    @property\n    def area(self): return helper()\ndef make(s: Shape): return s.area\ndef helper_line(): pass\n",
            "Shape.area",
            "",
            "",
        ),
    ];
    for (case, path, source, caller, class_gap, method_gap) in cases {
        let mut p = resolved(case, &[(path, source)]);
        let check = |r: &QueryResult,
                     expected: Option<&str>,
                     missing: &str,
                     partial: bool,
                     site: &str,
                     depth| {
            let names: Vec<_> = hits(r)
                .iter()
                .map(|h| (h.symbol.qualified_name.as_str(), h.depth))
                .collect();
            assert_eq!(
                names,
                expected.map(|name| (name, 1)).as_slice(),
                "{case} depth {depth}"
            );
            assert_eq!(
                r.status,
                if partial {
                    Status::Partial
                } else {
                    Status::Complete
                },
                "{case} depth {depth}, missing {missing}"
            );
            if partial && !site.is_empty() {
                assert_eq!(
                    unresolved(r),
                    (vec![format!("{path}:{site}")], 1),
                    "{case} depth {depth}"
                );
            }
        };
        for depth in 1..=3 {
            let out = outgoing(&p, references("make"), depth);
            let back = ask(&p, references("helper"), depth);
            check(
                &out,
                (case != "py-prop").then_some("Shape"),
                "helper",
                depth > 1 && !class_gap.is_empty(),
                class_gap,
                depth,
            );
            check(
                &back,
                Some(caller),
                "make",
                depth > 1 && (caller.is_empty() || !method_gap.is_empty()),
                method_gap,
                depth,
            );
        }
        if !class_gap.is_empty() {
            check(
                &outgoing(&p, references("Shape"), 1),
                None,
                "helper",
                true,
                class_gap,
                1,
            );
        }
        if let Some((_, method)) = caller.split_once('.')
            && !method_gap.is_empty()
        {
            p.engine.only_definition = Some(target(&json!(format!("{path}#{caller}"))));
            check(
                &ask(&p, references(method), 1),
                None,
                "make",
                true,
                method_gap,
                1,
            );
        }
    }
}

#[test]
fn exp_cov_002_implicit_construction_proof() {
    for (case, path, source, complete) in [
        ("plain", "a.py", "class Shape: pass\n", true),
        (
            "other-method",
            "a.py",
            "class Shape:\n    def area(self): return calculate()\n",
            true,
        ),
        ("simple", "a.ts", "export class Shape {}\n", true),
        (
            "typed",
            "a.ts",
            "class Shape {\n    x: number = 1;\n}\n",
            true,
        ),
        (
            "meta",
            "a.py",
            "class Meta(type): pass\nclass Shape(metaclass=Meta): pass\n",
            false,
        ),
        (
            "alias",
            "a.py",
            "def setup(self): pass\nclass Shape:\n    __init__ = setup\n",
            false,
        ),
        (
            "decorated",
            "a.py",
            "def replace(cls): return cls\n@replace\nclass Shape: pass\n",
            false,
        ),
        (
            "data",
            "a.py",
            "from dataclasses import dataclass\n@dataclass\nclass Shape:\n    x: int = 0\n",
            true,
        ),
        (
            "shadow",
            "a.py",
            "def dataclass(cls): return cls\n@dataclass\nclass Shape: pass\n",
            false,
        ),
        (
            "rebound",
            "a.py",
            "from dataclasses import dataclass\nfrom other import dataclass\n@dataclass\nclass Shape: pass\n",
            false,
        ),
        (
            "factory",
            "a.py",
            "from dataclasses import dataclass\nfrom dataclasses import field\n@dataclass\nclass Shape:\n    x: list = field(default_factory=list)\n",
            false,
        ),
        (
            "inherits",
            "a.ts",
            "class Base {}\nclass Shape extends Base {}\n",
            false,
        ),
        (
            "field",
            "a.ts",
            "function get() { return 1; }\nclass Shape {\n    x = get();\n}\n",
            false,
        ),
    ] {
        let p = resolved(case, &[(path, source)]);
        let r = outgoing(&p, references("Shape"), 1);
        assert_eq!(r.status == Status::Complete, complete, "{case} {r:?}");
        if !complete {
            assert_eq!(codes(&r), ["unresolved_sites"], "{case}");
        }
    }
}

#[test]
fn exp_cov_002_implicit_construction_local_dataclass_is_not_the_builtin() {
    let p = resolved(
        "local-dataclass",
        &[
            (
                "a.py",
                "from dataclasses import dataclass\n@dataclass\nclass Shape:\n    x: int = 0\n",
            ),
            ("dataclasses.py", "def dataclass(cls): return cls\n"),
        ],
    );
    let r = outgoing(&p, references("Shape"), 1);
    assert_eq!(r.status, Status::Partial);
    assert_eq!(unresolved(&r), (vec!["a.py:3:7".into()], 1));
}

#[test]
fn exp_cov_002_replaced_constructor() {
    let shape = "class Shape:\n    pass\ndef make(): return Shape()\n";
    let setup = "def helper(): pass\ndef helper_line(): pass\ndef setup(self): helper()\n";
    for change in [
        "Shape.__init__ = setup",
        "setattr(Shape, \"__init__\", setup)",
    ] {
        for separate in [false, true] {
            let p = Project::empty("replace-constructor");
            if separate {
                p.write("shape.py", shape);
                p.write(
                    "patch.py",
                    format!("from shape import Shape\n{setup}{change}\n"),
                );
            } else {
                p.write("shape.py", format!("{shape}{setup}{change}\n"));
            }
            p.update();
            for scoped in [false, true] {
                let mut q = references("make");
                if scoped {
                    q["scope"] = json!(["shape.py"]);
                }
                let r = outgoing(&p, q, 2);
                assert_eq!(
                    hits(&r)
                        .iter()
                        .map(|h| h.symbol.qualified_name.as_str())
                        .collect::<Vec<_>>(),
                    ["Shape"]
                );
                let case = format!("{change}, separate={separate}, scoped={scoped}");
                assert_eq!(r.status, Status::Partial, "{case} misses setup and helper");
                assert_eq!(unresolved(&r), (vec!["shape.py:1:7".into()], 1), "{case}");
                if scoped {
                    assert!(!serde_json::to_string(&r).unwrap().contains("patch.py"));
                }
            }
        }
    }
}

#[test]
fn exp_fresh_004_replaced_constructor_follows_updates_and_the_grant() {
    let mut p = resolved(
        "replace-update",
        &[
            (
                "shape.py",
                "class Shape: pass\ndef make(): return Shape()\n",
            ),
            ("patch.py", "from shape import Shape\n"),
        ],
    );
    let check = |p: &Project, status| {
        assert_eq!(outgoing(p, references("make"), 1).status, Status::Complete);
        assert_eq!(outgoing(p, references("make"), 2).status, status);
        assert_eq!(outgoing(p, references("Shape"), 1).status, status);
    };
    check(&p, Status::Complete);
    for (name, status) in [
        ("__new__", Status::Partial),
        ("__post_init__", Status::Partial),
        ("__setattr__", Status::Partial),
        ("area", Status::Complete),
        ("__init__", Status::Partial),
    ] {
        p.write(
            "patch.py",
            format!("from shape import Shape\ndef setup(self): pass\nShape.{name} = setup\n"),
        );
        p.update();
        check(&p, status);
    }
    p.force_a_grant_on_a_wider_index(Scope::paths(&["shape.py"]).unwrap());
    check(&p, Status::Complete);
}

/// EXP-ACC-003, EXP-COV-002. make calls target by name, never target_line.
/// The wrapper runs inner and helper, which the written edges cannot reach.
#[test]
fn exp_cov_002_decorated_function_is_open_only_when_expanded() {
    let p = resolved(
        "decorated-target",
        &[(
            "a.py",
            concat!(
                "def helper(): pass\ndef wrap(fn):\n    def inner():\n",
                "        helper()\n        return fn()\n    return inner\n",
                "@wrap\ndef target(): pass\ndef make(): return target()\ndef target_line(): pass\n"
            ),
        )],
    );
    let direct = outgoing(&p, references("make"), 1);
    assert_eq!(direct.status, Status::Complete);
    assert_eq!(hits(&direct).len(), 1);
    assert_eq!(id(&hits(&direct)[0].symbol), "a.py#target");
    assert_eq!(hits(&direct)[0].certainty, Certainty::Certain);
    for (name, depth) in [("make", 2), ("target", 1)] {
        let r = outgoing(&p, references(name), depth);
        assert_eq!(r.status, Status::Partial, "{name} {:?}", gaps(&r));
        assert!(
            gaps(&r)
                .iter()
                .any(|g| matches!(g, Gap::UnresolvedSites {sites,..}
            if sites.iter().any(|s| s.at == Position {line:7,column:1})))
        );
    }
    assert_eq!(
        outgoing(&p, references("target_line"), 1).status,
        Status::Complete
    );
}

#[test]
fn exp_cov_002_decorated_methods_and_classes() {
    for (path, src, line, column) in [
        (
            "a.py",
            "@wrap\nclass Shape:\n    def size(self): pass\n",
            1,
            1,
        ),
        (
            "a.py",
            "class Shape:\n    @missing\n    def size(self): pass\n",
            2,
            5,
        ),
        (
            "a.py",
            "from vendor import retry\ndef helper(): pass\n@retry(on_error=helper)\ndef size(): pass\n",
            3,
            1,
        ),
        (
            "a.py",
            "def property(f): return f\nclass Shape:\n    @property\n    def size(self): pass\n",
            3,
            5,
        ),
        ("a.ts", "class Shape {\n  @wrap\n  size() {}\n}\n", 2, 3),
        (
            "a.ts",
            "class Shape {\n  @wrap get size() { return 1 }\n}\n",
            2,
            3,
        ),
        (
            "a.ts",
            "@wrap\nexport class Shape {\n  size() {}\n}\n",
            1,
            1,
        ),
    ] {
        let p = resolved("decorated-method", &[(path, src)]);
        let r = outgoing(&p, references("size"), 1);
        assert_eq!(r.status, Status::Partial, "{src} {:?}", gaps(&r));
        assert!(
            gaps(&r)
                .iter()
                .any(|g| matches!(g, Gap::UnresolvedSites {sites,..}
            if sites.iter().any(|s| s.at == Position {line,column}))),
            "{src} {:?}",
            gaps(&r)
        );
    }
}

#[test]
fn exp_cov_002_decorated_proven_wrappers() {
    for src in [
        "from functools import lru_cache\n@lru_cache\ndef size(): pass\n",
        "from functools import lru_cache\n@lru_cache()\ndef size(): pass\n",
        "from functools import lru_cache\n@lru_cache(maxsize=20)\ndef size(): pass\n",
        "class Shape:\n    @classmethod\n    def size(cls): pass\n",
        "class Shape:\n    @staticmethod\n    def size(): pass\n",
        "class Shape:\n    @property\n    def size(self): pass\n    @size.setter\n    def size(self, x): pass\n",
    ] {
        let p = resolved("proven-method", &[("a.py", src)]);
        let r = outgoing(&p, references("size"), 1);
        assert_eq!(r.status, Status::Complete, "{src} {:?}", gaps(&r));
    }
}

/// EXP-COV-002. A comment between TypeScript overloads cannot decorate a function.
#[test]
fn exp_cov_002_ordinary_overloaded_function_has_no_decorator() {
    let p = resolved(
        "ordinary-overload",
        &[(
            "a.ts",
            concat!(
                "export function size(x: number): number;\n",
                "// @internal\nexport function size(x: number) { return x }\n"
            ),
        )],
    );
    assert_eq!(outgoing(&p, references("size"), 1).status, Status::Complete);
}

/// EXP-ACC-003, EXP-COV-002. make still calls choose, never choose_line.
/// A registered implementation may call helper without an edge from choose.
#[test]
fn exp_cov_002_dispatch_decorators_may_run_other_bodies() {
    for (import, decorator, registration) in [
        (
            "from functools import singledispatch",
            "singledispatch",
            "@choose.register(int)\ndef other(x): helper()",
        ),
        (
            "from functools import singledispatch as dispatch",
            "dispatch",
            "def other(x): helper()\nchoose.register(int, other)",
        ),
        ("import functools as ft", "ft.singledispatch", ""),
    ] {
        let code = format!(
            "{import}\ndef helper(): pass\n@{decorator}\ndef choose(x): pass\ndef choose_line(x): pass\n{registration}\ndef make(): choose(1)\n"
        );
        let p = resolved("dispatch-wrapper", &[("a.py", &code)]);
        let direct = outgoing(&p, references("make"), 1);
        assert_eq!(direct.status, Status::Complete);
        assert_eq!(hits(&direct)[0].certainty, Certainty::Certain);
        for (name, depth) in [("make", 2), ("choose", 1)] {
            let r = outgoing(&p, references(name), depth);
            assert_eq!(r.status, Status::Partial, "{code}");
            assert!(gaps(&r).iter().any(
                |g| matches!(g,Gap::UnresolvedSites{sites,..} if sites.iter().any(|s|s.at.line==3))
            ));
        }
    }
    let p = resolved(
        "method-dispatch",
        &[(
            "a.py",
            "from functools import singledispatchmethod as dispatch\nclass Shape:\n    @dispatch\n    def choose(self, x): pass\n",
        )],
    );
    assert_eq!(
        outgoing(&p, references("choose"), 1).status,
        Status::Partial
    );
}

/// EXP-COV-002. External code can look up a callback by its qualified path.
#[test]
fn exp_cov_002_external_decorator_string_paths() {
    for (expr, status) in [
        ("retry(on_error='app.helper')", Status::Partial),
        ("retry(on_error='app:helper')", Status::Partial),
        ("patch('app.helper')", Status::Partial),
        ("retry('/users')", Status::Complete),
        ("retry('GET')", Status::Complete),
    ] {
        let code = format!(
            "from vendor import retry, patch\ndef helper(): pass\n@{expr}\ndef choose(): pass\ndef choose_line(): pass\n"
        );
        let p = resolved("string-path", &[("app.py", &code)]);
        let r = outgoing(&p, references("choose"), 1);
        assert_eq!(r.status, status, "{expr} {:?}", gaps(&r));
    }
}
