//! EXP-ACC-003/005, EXP-COV-002/003, EXP-DET-002.
use super::*;

pub(super) fn outgoing(p: &Project, req: Value, depth: u64) -> QueryResult {
    let mut accepted = p.accepted(req);
    let Query::References { name, path } = accepted.query else {
        unreachable!()
    };
    accepted.query = Query::Callees {
        name,
        path,
        depth: depth.try_into().unwrap(),
    };
    let result = p.engine.answer("r1".into(), accepted);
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
    assert_eq!((count, pairs), (169, 106));
    eprintln!(
        "{count} questions, {found}/{pairs} pairs present in both directions, {} absent in both",
        pairs - found
    );
    check_floors("callees", &floors, scores);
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
    let narrow = outgoing(&p, scope.clone(), 2);
    assert_eq!(narrow.status, Status::Complete);
    assert!(hits(&narrow).is_empty());
    p.write("b.py", "def middle(): pass\n");
    let changed = outgoing(&p, references("top"), 2);
    assert!(hits(&changed).is_empty());
    assert_eq!(codes(&changed), ["stale_files"]);
    let hidden = outgoing(&p, scope, 2);
    assert_eq!(codes(&hidden), ["stale_files"]);
    assert!(!serde_json::to_string(&hidden).unwrap().contains("b.py"));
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
