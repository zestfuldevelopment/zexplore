//! The resolver against the labelled fixtures: ZEXP-62. EXP-ACC-001, EXP-ACC-002 and
//! EXP-ACC-006.
//!
//! Edges are graded by "Grading" in docs/design/graph-semantics.md. A tool's target is matched
//! to a label by the position of its name, never by the text of its ID.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use common::{Memory, files_below};
use serde_json::Value;
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{Position, SymbolKind};
use zexplore_syntax::resolve::{Key, Resolved, resolve, resolve_on};

const FIXTURES: [&str; 16] = [
    "python-bindings-and-mentions",
    "python-broken-file",
    "python-lines-crlf",
    "python-lines-lf",
    "python-members",
    "python-renamed-value",
    "python-similar-names",
    "python-unknown-empty",
    "python-unsupported-file",
    "rust-paths-and-patterns",
    "rust-similar-names",
    "typescript-access-forms",
    "typescript-members",
    "typescript-similar-names",
    "typescript-star-exports",
    "typescript-typed-values",
];

/// Labels that the resolver does not find yet, and the ticket that changes that. The engine
/// changes and not the label, so this list only gets shorter. It is empty before the engine is
/// frozen for the accuracy sample.
const KNOWN_FAILURES: [(&str, &str); 1] = [("typescript-access-forms e12", "ZEXP-102")];

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fixtures")
}

fn json(path: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn position(v: &Value) -> Position {
    Position {
        line: v["line"].as_u64().unwrap() as u32,
        column: v["column"].as_u64().unwrap() as u32,
    }
}

type Place = (String, Position);

fn kind_name(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Calls => "calls",
        EdgeKind::References => "references",
        EdgeKind::Imports => "imports",
        EdgeKind::ReExports => "re_exports",
        EdgeKind::Implements => "implements",
        EdgeKind::Overrides => "overrides",
    }
}

/// Where the target's name is, and whether it is a module.
fn place_of(project: &Memory, target: &Target) -> (Place, bool) {
    let facts = &project.facts[&target.path];
    if target.qualified_name.is_empty() {
        let at = Position { line: 1, column: 1 };
        return ((target.path.clone(), at), true);
    }
    let definition = facts
        .definitions
        .iter()
        .find(|d| d.qualified_name == target.qualified_name)
        .unwrap_or_else(|| panic!("no such target: {target:?}"));
    let module = definition.kind == SymbolKind::Module;
    ((target.path.clone(), definition.name.at), module)
}

fn targets(edge: &Edge) -> Vec<&Target> {
    match &edge.outcome {
        Outcome::Exact { to } => vec![to],
        Outcome::Dispatch { to, candidates, .. } => std::iter::once(to).chain(candidates).collect(),
        Outcome::Unresolved { candidates, .. } => candidates.iter().collect(),
        Outcome::External => Vec::new(),
    }
}

/// The edge's one target, if it claims one.
fn claimed(edge: &Edge) -> Option<&Target> {
    match &edge.outcome {
        Outcome::Exact { to } | Outcome::Dispatch { to, .. } => Some(to),
        _ => None,
    }
}

fn shown(path: &str, edge: &Edge) -> String {
    let name = &edge.name;
    format!(
        "{path}:{}:{} {} {} {:?} {}",
        name.at.line,
        name.at.column,
        name.text,
        kind_name(edge.kind),
        edge.class,
        match &edge.outcome {
            Outcome::Exact { to } => format!("-> {}#{}", to.path, to.qualified_name),
            Outcome::Dispatch { to, .. } => format!("~> {}#{}", to.path, to.qualified_name),
            Outcome::External => "external".into(),
            Outcome::Unresolved { reason, .. } => format!("unresolved {reason:?}"),
        }
    )
}

#[derive(Default)]
struct Grade {
    correct: u32,
    inferred: Vec<String>,
    disclosed: Vec<String>,
    silent: Vec<String>,
    wrong: Vec<String>,
    overclaimed: Vec<String>,
}

fn grade(root: &Path, grade: &mut Grade) {
    let fixture = root.file_name().unwrap().to_str().unwrap();
    let labels = json(root.join("labels.json"));
    let project = Memory::read(&files_below(&root.join("files")));
    let resolved = resolve(&project);

    // Where each labelled symbol's name is.
    let symbols: BTreeMap<&str, Place> = labels["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (text(&s["id"]), (text(&s["file"]).into(), position(s))))
        .collect();
    let at_site: BTreeMap<Place, Vec<&Edge>> = resolved
        .iter()
        .flat_map(|(path, r)| r.edges.iter().map(move |e| ((path.clone(), e.name.at), e)))
        .fold(BTreeMap::new(), |mut map, (place, edge)| {
            map.entry(place).or_default().push(edge);
            map
        });
    let mut labelled: BTreeSet<(Place, &str)> = BTreeSet::new();
    let mut alias_tokens: BTreeMap<Place, Place> = BTreeMap::new();

    for label in labels["edges"].as_array().unwrap() {
        let site = &label["site"];
        let place: Place = (text(&site["file"]).into(), position(site));
        let kind = text(&label["kind"]);
        let id = format!("{fixture} {}", text(&label["id"]));
        labelled.insert((place.clone(), kind));
        let to = label["to"].as_str().map(|to| symbols[to].clone());
        let candidates: Vec<&Place> = label["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| &symbols[text(c)])
            .collect();
        if let (Some(alias), Some(to)) = (label["alias"].as_str(), &to) {
            let source = &project.sources[&place.0];
            let line = source.split(|b| *b == b'\n').nth(place.1.line as usize - 1);
            let line = String::from_utf8_lossy(line.unwrap());
            let after = place.1.column as usize - 1 + text(&site["text"]).len();
            // An alias that is the site's own token has no second one.
            if let Some(found) = line[after..].find(alias) {
                let column = (after + found) as u32 + 1;
                let at = Position {
                    line: place.1.line,
                    column,
                };
                alias_tokens.insert((place.0.clone(), at), to.clone());
            }
        }
        let here: Vec<&Edge> = at_site
            .get(&place)
            .into_iter()
            .flatten()
            .copied()
            .filter(|e| kind_name(e.kind) == kind)
            .collect();
        let types = text(&label["requires"]) != "syntax";
        let resolution = text(&label["resolution"]);
        let mut found = false;
        for edge in &here {
            for target in targets(edge) {
                let at = place_of(&project, target).0;
                let declared = matches!(resolution, "exact" | "dispatch");
                if Some(&at) != to.as_ref() && !candidates.contains(&&at) {
                    grade.wrong.push(format!("{id}: {}", shown(&place.0, edge)));
                } else if declared && claimed(edge) == Some(target) && Some(&at) == to.as_ref() {
                    found = true;
                    match edge.class {
                        EvidenceClass::Inferred => grade.inferred.push(id.clone()),
                        _ if types => grade.overclaimed.push(id.clone()),
                        _ => grade.correct += 1,
                    }
                }
            }
            if resolution == "unresolvable" {
                match (&edge.outcome, claimed(edge)) {
                    (Outcome::Unresolved { .. }, _) => {
                        found = true;
                        grade.correct += 1;
                    }
                    (_, Some(_)) if edge.class != EvidenceClass::Inferred => {
                        grade.wrong.push(format!("{id}: {}", shown(&place.0, edge)));
                    }
                    _ => {}
                }
            }
        }
        // An `external` label has no target that could be missing. A target in the snapshot is
        // wrong there, which the loop above notices.
        if !found && resolution != "external" {
            let disclosed = here
                .iter()
                .any(|e| matches!(e.outcome, Outcome::Unresolved { .. }));
            match disclosed {
                true => grade.disclosed.push(id),
                false => grade.silent.push(id),
            }
        }
    }

    // Every labelling here is exhaustive: a target anywhere else is a false positive.
    for (place, edges) in &at_site {
        for edge in edges {
            if labelled.contains(&(place.clone(), kind_name(edge.kind))) {
                continue;
            }
            let Some(target) = claimed(edge) else {
                continue;
            };
            let (at, module) = place_of(&project, target);
            if !module && alias_tokens.get(place) != Some(&at) {
                grade
                    .wrong
                    .push(format!("{fixture} unlabelled: {}", shown(&place.0, edge)));
            }
        }
    }
    // A name in a comment, a string or a hidden local has no edge of any kind.
    for matched in labels["text_matches"].as_array().unwrap() {
        let site = &matched["site"];
        let place: Place = (text(&site["file"]).into(), position(site));
        for edge in at_site.get(&place).into_iter().flatten() {
            grade
                .wrong
                .push(format!("{fixture} text match: {}", shown(&place.0, edge)));
        }
    }
}

#[test]
fn exp_acc_001_the_fixtures_have_no_wrong_and_no_overclaimed_edge() {
    let mut all = Grade::default();
    for fixture in FIXTURES {
        grade(&corpus().join(fixture), &mut all);
    }
    println!("correct {}", all.correct);
    println!("inferred {:?}", all.inferred);
    println!("missed, disclosed {:?}", all.disclosed);
    println!("missed, silent {:?}", all.silent);
    let known: BTreeSet<&str> = KNOWN_FAILURES.iter().map(|(id, _)| *id).collect();
    // A site that names two targets shows up as wrong too.
    let id = |wrong: &String| wrong.split(": ").next().unwrap().to_owned();
    all.wrong
        .retain(|wrong| !known.contains(id(wrong).as_str()));
    assert_eq!(all.wrong, [""; 0]);
    assert_eq!(all.overclaimed, [""; 0]);
    // Only what the floors let through may be missing or merely `inferred`: every one of these
    // needs types or macro expansion (corpus/fixtures/floors.json).
    let floors = json(corpus().join("floors.json"));
    let may: BTreeSet<String> = floors["languages"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|l| l["references"]["may_be_missed"].as_array().unwrap())
        .map(|v| text(v).replace(':', ""))
        .collect();
    let missing = all.inferred.iter().chain(&all.disclosed).chain(&all.silent);
    let missing: BTreeSet<&str> = missing.map(String::as_str).collect();
    for id in &missing {
        assert!(
            may.contains(*id) || known.contains(id),
            "{id} is labelled syntax"
        );
    }
    for id in known {
        assert!(
            missing.contains(id),
            "{id} is found now, so take it off the list"
        );
    }
}

#[test]
fn exp_acc_006_every_edge_has_the_class_that_its_outcome_allows() {
    for fixture in FIXTURES {
        let root = corpus().join(fixture).join("files");
        let project = Memory::read(&files_below(&root));
        for (path, resolved) in resolve(&project) {
            for edge in &resolved.edges {
                let unresolved = matches!(edge.outcome, Outcome::Unresolved { .. });
                assert_eq!(
                    edge.class == EvidenceClass::Unresolved,
                    unresolved,
                    "{}",
                    shown(&path, edge)
                );
                assert_ne!(edge.class, EvidenceClass::CompilerConfirmed);
            }
        }
    }
}

fn edges(resolved: &BTreeMap<String, Resolved>) -> Vec<String> {
    resolved
        .iter()
        .flat_map(|(path, r)| r.edges.iter().map(move |e| shown(path, e)))
        .collect()
}

#[test]
fn exp_det_001_the_order_of_the_files_changes_nothing() {
    for fixture in FIXTURES {
        let root = corpus().join(fixture).join("files");
        let mut project = Memory::read(&files_below(&root));
        let first = resolve(&project);
        assert!(!edges(&first).is_empty(), "{fixture}");
        for turn in 1..project.order.len() {
            project.order.rotate_left(1);
            project.order.swap(0, turn);
            assert_eq!(resolve(&project), first, "{fixture}");
        }
    }
}

#[test]
fn exp_det_001_the_number_of_threads_changes_nothing() {
    let same = |what: &str, project: &Memory| {
        let one = resolve_on(project, NonZeroUsize::MIN);
        assert_eq!(one.len(), project.order.len(), "{what}");
        for threads in [2, 3, 8, 64] {
            let many = resolve_on(project, NonZeroUsize::new(threads).unwrap());
            assert_eq!(many, one, "{what} on {threads} threads");
        }
        one
    };
    let mut roots: Vec<PathBuf> = FIXTURES.iter().map(|f| corpus().join(f)).collect();
    let cases = std::fs::read_dir(data("review-cases")).unwrap();
    roots.extend(cases.map(|case| case.unwrap().path()));
    for root in roots {
        let files = files_below(&root.join("files"));
        same(&root.to_string_lossy(), &Memory::read(&files));
    }
    assert!(same("nothing", &Memory::of(&[])).is_empty());

    // Each file binds `f` twice and is on one chain of imports that leads back to it. Whoever
    // asks first works that out for all, and it is noted for each.
    let names: Vec<String> = (0..12).map(|i| format!("m{i:02}.py")).collect();
    let source = |i: usize| {
        let next = (i + 1) % names.len();
        format!("def f():\n    pass\nimport m{next:02}\ndef f():\n    pass\nm{next:02}.f()\n")
    };
    let sources: Vec<String> = (0..names.len()).map(source).collect();
    let ring: Vec<(&str, &str)> = { names.iter().zip(&sources) }
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect();
    let ring = same("a ring", &Memory::of(&ring));
    for (path, resolved) in &ring {
        let asked = |key: &Key| matches!(key, Key::Cycle(_));
        assert!(resolved.lookups.keys().any(asked), "{path}");
    }
}

/// Each module passes `f` and `g` on from the next, for longer than a lookup follows.
#[test]
fn exp_det_001_an_answer_at_a_limit_does_not_depend_on_other_files() {
    const LINKS: usize = 80;
    let chain = |name: &dyn Fn(usize) -> String| {
        let mut files: Vec<(String, Vec<u8>)> = (0..LINKS)
            .map(|i| {
                let next = name(i + 1);
                let source = format!("from {next} import f, g\nf()\n");
                (format!("{}.py", name(i)), source.into_bytes())
            })
            .collect();
        let last = "def f():\n    pass\n\n\ndef g():\n    pass\n";
        files.push((format!("{}.py", name(LINKS)), last.into()));
        Memory::read(&files)
    };
    let up = |i: usize| format!("m{i:02}");
    let down = |i: usize| format!("m{:02}", LINKS - i);
    // What each file calls, by its place in the chain.
    let calls = |name: &dyn Fn(usize) -> String, threads| {
        let resolved = resolve_on(&chain(name), NonZeroUsize::new(threads).unwrap());
        let found = |i: usize| {
            let edges = &resolved[&format!("{}.py", name(i))].edges;
            let call = edges.iter().find(|e| e.kind == EdgeKind::Calls).unwrap();
            matches!(call.outcome, Outcome::Exact { .. })
        };
        (0..LINKS).map(found).collect::<Vec<bool>>()
    };
    let first = calls(&up, 1);
    assert!(!first[0], "the chain is too short to meet the limit");
    assert!(first[LINKS - 1]);
    for threads in [1, 2, 8] {
        assert_eq!(calls(&up, threads), first, "{threads} threads");
        assert_eq!(
            calls(&down, threads),
            first,
            "{threads} threads, last file first"
        );
    }
}

/// The edges of each use of `name` in `path`, without imports.
fn uses(files: &[(String, String)], path: &str, name: &str) -> Vec<(EdgeKind, Outcome)> {
    let files: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(path, source)| (path.clone(), source.clone().into_bytes()))
        .collect();
    let resolved = resolve(&Memory::read(&files));
    let edges = resolved[path].edges.iter();
    let found = edges.filter(|e| e.name.text == name && e.kind != EdgeKind::Imports);
    found.map(|e| (e.kind, e.outcome.clone())).collect()
}

/// The one use is unresolved, and may mean these.
fn is_open(found: &[(EdgeKind, Outcome)], among: &[&str]) -> bool {
    let [
        (
            _,
            Outcome::Unresolved {
                candidates,
                complete: false,
                ..
            },
        ),
    ] = found
    else {
        return false;
    };
    let named = candidates
        .iter()
        .map(|c| format!("{}#{}", c.path, c.qualified_name));
    named.eq(among.iter().copied())
}

/// `count` files that each pass everything on to the next, and the last one to `end`.
fn passing(
    count: usize,
    extension: &str,
    link: &dyn Fn(&str) -> String,
    end: &str,
) -> Vec<(String, String)> {
    let name = |i| format!("m{i:02}");
    let next = |i| {
        if i + 1 == count {
            end.to_string()
        } else {
            name(i + 1)
        }
    };
    let file = |i| (format!("{}.{extension}", name(i)), link(&next(i)));
    (0..count).map(file).collect()
}

/// One way ends at a limit and another finds the name. What was cut off may be what is meant.
#[test]
fn exp_cov_003_a_name_found_beside_a_limit_is_only_a_candidate() {
    let file = |path: &str, source: &str| (path.to_string(), source.to_string());
    let python = |count| {
        let mut files = passing(
            count,
            "py",
            &|next| format!("from {next} import *\n"),
            "last",
        );
        files.push(file("last.py", "def f():\n    pass\n"));
        files.push(file("other.py", "def f():\n    pass\n"));
        files.push(file(
            "use.py",
            "from other import *\nfrom m00 import *\nf()\n",
        ));
        uses(&files, "use.py", "f")
    };
    let found = python(80);
    assert!(is_open(&found, &["other.py#f"]), "{found:?}");
    // Both are seen where the chain is short.
    let found = python(3);
    assert!(is_open(&found, &["last.py#f", "other.py#f"]), "{found:?}");

    let mut files = passing(
        80,
        "ts",
        &|next| format!("export * from \"./{next}\";\n"),
        "last",
    );
    files.push(file("last.ts", "export function f() {}\n"));
    files.push(file("other.ts", "export function f() {}\n"));
    files.push(file(
        "index.ts",
        "export * from \"./m00\";\nexport * from \"./other\";\n",
    ));
    files.push(file("use.ts", "import { f } from \"./index\";\nf();\n"));
    let found = uses(&files, "use.ts", "f");
    assert!(is_open(&found, &["other.ts#f"]), "{found:?}");
}

/// A module met at the end of a long way is looked through again on a short one.
#[test]
fn exp_cov_003_a_limit_on_a_long_way_does_not_cut_a_short_one() {
    let file = |path: &str, source: &str| (path.to_string(), source.to_string());
    let mut cut = 0;
    for count in 40..80 {
        let mut files = passing(
            count,
            "py",
            &|next| format!("from {next} import *\n"),
            "near",
        );
        files.push(file("near.py", "from next import f\n"));
        files.push(file("next.py", "from last import f\n"));
        files.push(file("last.py", "def f():\n    pass\n"));
        files.push(file(
            "use.py",
            "from m00 import *\nfrom near import *\nf()\n",
        ));
        let found = uses(&files, "use.py", "f");
        let exact = matches!(&found[..], [(_, Outcome::Exact { to })] if to.path == "last.py");
        assert!(
            exact || is_open(&found, &["last.py#f"]),
            "{count}: {found:?}"
        );
        cut += usize::from(!exact);
    }
    assert!((1..40).contains(&cut), "{cut} of 40 met the limit");
}

/// What a class far below a method runs, and what a method far below replaces.
#[test]
fn exp_cov_003_a_limit_among_subtypes_leaves_a_call_open() {
    let file = |path: &str, source: &str| (path.to_string(), source.to_string());
    let below = |count: usize| {
        let mut deep = "class D0:\n    def f(self):\n        pass\n".to_string();
        for i in 1..=count {
            deep += &format!("class D{i}(D{}):\n    pass\n", i - 1);
        }
        vec![
            file("base.py", "class A:\n    def f(self):\n        pass\n"),
            file("deep.py", &deep),
            file(
                "both.py",
                &format!(
                    "from deep import D{count}\nfrom base import A\nclass X(D{count}, A):\n    pass\n"
                ),
            ),
            file(
                "use.py",
                "from base import A\ndef g(a: A):\n    a.f()\n    a.f()\n",
            ),
            file(
                "last.py",
                &format!(
                    "from deep import D{count}\nclass L(D{count}):\n    def f(self):\n        pass\n"
                ),
            ),
        ]
    };
    // What an `X` runs is `D0.f`, which comes before `A.f`.
    let found = uses(&below(3), "use.py", "f");
    let [(_, Outcome::Dispatch { candidates, .. }), _] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(candidates[0].qualified_name, "D0.f");
    // Also the second time, when the answer comes from the cache.
    let found = uses(&below(80), "use.py", "f");
    assert_eq!(found.len(), 2, "{found:?}");
    let open = |use_: &(EdgeKind, Outcome)| is_open(std::slice::from_ref(use_), &["base.py#A.f"]);
    assert!(found.iter().all(open), "{found:?}");

    let found = uses(&below(3), "last.py", "f");
    assert!(
        matches!(&found[..], [(EdgeKind::Overrides, Outcome::Exact { .. })]),
        "{found:?}"
    );
    let found = uses(&below(80), "last.py", "f");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].0 == EdgeKind::Overrides && is_open(&found, &[]),
        "{found:?}"
    );
}

/// The same where a method reads the name on its own object, which can be one of a class below.
#[test]
fn exp_cov_003_a_limit_among_subtypes_leaves_a_read_on_self_open() {
    let file = |path: &str, source: &str| (path.to_string(), source.to_string());
    let read = |count: usize| {
        let mut deep = "class D0:\n    def f(self):\n        pass\n".to_string();
        for i in 1..=count {
            deep += &format!("class D{i}(D{}):\n    pass\n", i - 1);
        }
        let base = "class A:\n    def f(self):\n        pass\n    def g(self):\n        h = self.f\n        i = self.f\n";
        let both = format!(
            "from deep import D{count}\nfrom base import A\nclass X(D{count}, A):\n    pass\n"
        );
        let files = [
            file("base.py", base),
            file("deep.py", &deep),
            file("both.py", &both),
        ];
        uses(&files, "base.py", "f")
    };
    let found = read(3);
    let [(_, Outcome::Dispatch { candidates, .. }), _] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(candidates[0].qualified_name, "D0.f");
    // Also the second time, when the answer comes from the cache.
    let found = read(80);
    assert_eq!(found.len(), 2, "{found:?}");
    let open = |use_: &(EdgeKind, Outcome)| is_open(std::slice::from_ref(use_), &["base.py#A.f"]);
    assert!(found.iter().all(open), "{found:?}");
}

/// A class that binds a name twice has what the last one brings, unless a limit cut that short.
#[test]
fn exp_cov_003_a_member_bound_again_beside_a_limit_is_only_a_candidate() {
    let file = |path: &str, source: &str| (path.to_string(), source.to_string());
    let member = |count| {
        let star = |next: &str| format!("from {next} import *\n");
        let mut files = passing(count, "py", &star, "last");
        files.push(file("last.py", "def f():\n    pass\n"));
        files.push(file("other.py", "def f():\n    pass\n"));
        files.push(file("both.py", "from other import *\nfrom m00 import *\n"));
        let class = "class C:\n    def f(self):\n        pass\n    from both import f\n";
        files.push(file("c.py", class));
        files.push(file("use.py", "from c import C\nC.f\n"));
        uses(&files, "use.py", "f")
    };
    for (count, among) in [(3, &["last.py#f", "other.py#f"][..]), (80, &["other.py#f"])] {
        let found = member(count);
        assert!(is_open(&found, among), "{count}: {found:?}");
    }
}

/// `count` files that pass on what `a.ts` exports, that file, and `b.ts`, which finds the class `A`
/// as `Far` through all of them and as `A` directly.
fn far_and_near(count: usize, a: &str, b: &str) -> Vec<(String, String)> {
    let star = |next: &str| format!("export * from \"./{next}\";\n");
    let mut files = passing(count, "ts", &star, "a");
    files.push(("a.ts".into(), a.into()));
    let imports = "import { A as Far } from \"./m00\";\nimport { A } from \"./a\";\n";
    files.push(("b.ts".into(), format!("{imports}{b}")));
    files
}

/// A class can implement the class that it also extends. Only the second makes its members those
/// of a `this`, and a limit can hide it.
#[test]
fn exp_cov_003_a_limit_on_what_a_class_extends_leaves_a_read_on_this_open() {
    let a = "export class A {\n  f() {}\n  g() {\n    const h = this.f;\n  }\n}\n";
    let b = "export class B extends Far implements A {\n  f() {}\n  g() {}\n}\n";
    let found = uses(&far_and_near(3, a, b), "a.ts", "f");
    let [(_, Outcome::Dispatch { candidates, .. })] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(candidates[0].qualified_name, "B.f");
    let found = uses(&far_and_near(80, a, b), "a.ts", "f");
    assert!(is_open(&found, &["a.ts#A.f"]), "{found:?}");
}

/// A base can put another function in a method's place, and a limit can hide the base.
#[test]
fn exp_cov_003_a_limit_on_a_base_that_replaces_a_method_leaves_its_call_open() {
    let a = "export class A {\n  constructor(other: any) {\n    (this as any).f = other;\n    this.f = other;\n  }\n  f() {}\n}\n";
    let b = "export class B extends Far {\n  f() {}\n  g() {\n    this.f();\n  }\n}\n";
    for count in [3, 80] {
        let found = uses(&far_and_near(count, a, b), "b.ts", "f");
        let calls: Vec<_> = { found.into_iter() }
            .filter(|(kind, _)| *kind == EdgeKind::Calls)
            .collect();
        let [(_, Outcome::Unresolved { candidates, .. })] = &calls[..] else {
            panic!("{count}: {calls:?}");
        };
        assert_eq!(candidates[0].qualified_name, "B.f", "{count}");
    }
}

/// The tables of subtypes and of `impl` blocks leave out what a limit hides. The name in the
/// header says so.
#[test]
fn exp_cov_003_a_base_or_a_trait_behind_a_limit_is_an_open_place() {
    let files = far_and_near(80, "export class A {}\n", "class B extends Far {}\n");
    let found = uses(&files, "b.ts", "Far");
    assert!(is_open(&found, &[]), "{found:?}");

    let header = "use crate::m00::f as Far;\nstruct S;\nimpl Far for S {}\nimpl Far {}\n";
    let mut files = passing(80, "rs", &|n| format!("pub use crate::{n}::f;\n"), "last");
    files.push(("last.rs".into(), "pub trait f {}\n".into()));
    files.push(("own.rs".into(), header.into()));
    let modules = files.iter().map(|(path, _)| path.trim_end_matches(".rs"));
    let lib = modules.map(|m| format!("mod {m};\n")).collect();
    files.push(("lib.rs".into(), lib));
    let mut files: Vec<_> = { files.into_iter() }
        .map(|(path, source)| (format!("src/{path}"), source))
        .collect();
    let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    files.push(("Cargo.toml".into(), manifest.into()));
    let found = uses(&files, "src/own.rs", "Far");
    let open = |use_: &(EdgeKind, Outcome)| is_open(std::slice::from_ref(use_), &[]);
    assert!(found.len() == 2 && found.iter().all(open), "{found:?}");
}

/// A crate in which each of `count` modules passes `f` on from the next, the last from `last`.
/// Gives the uses of `f` in a module, imports included.
fn passing_crate(count: usize, others: &[(&str, &str)]) -> impl Fn(&str) -> Vec<Outcome> + use<> {
    let mut files = passing(
        count,
        "rs",
        &|next| format!("pub use crate::{next}::f;\n"),
        "last",
    );
    let others = others
        .iter()
        .map(|(path, source)| (path.to_string(), source.to_string()));
    files.extend(others);
    files.push(("last.rs".into(), "pub fn f() {}\n".into()));
    let modules = files.iter().map(|(path, _)| path.trim_end_matches(".rs"));
    let lib = modules.map(|m| format!("mod {m};\n")).collect();
    files.push(("lib.rs".into(), lib));
    let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let mut sources = vec![("Cargo.toml".to_string(), manifest.as_bytes().to_vec())];
    let source = |(path, source): (String, String)| (format!("src/{path}"), source.into_bytes());
    sources.extend(files.into_iter().map(source));
    let resolved = resolve(&Memory::read(&sources));
    move |path| {
        let edges = resolved[path].edges.iter().filter(|e| e.name.text == "f");
        edges.map(|e| e.outcome.clone()).collect()
    }
}

/// A Rust import can bring in a function and a macro of one name. The index takes only one edge
/// of a kind without a target at one place.
#[test]
fn exp_cov_003_an_import_of_two_symbols_beside_a_limit_is_one_open_place() {
    let other = "macro_rules! f {\n    () => {};\n}\npub(crate) use f;\npub fn f() {}\n";
    let both = "#[cfg(a)]\npub use crate::m00::f;\n#[cfg(not(a))]\npub use crate::other::f;\n";
    let uses = passing_crate(
        80,
        &[
            ("other.rs", other),
            ("both.rs", both),
            ("user.rs", "use crate::both::f;\n"),
            ("plain.rs", "use crate::other::f;\n"),
        ],
    );
    let plain = uses("src/plain.rs");
    let exact = |o: &Outcome| matches!(o, Outcome::Exact { .. });
    assert!(plain.len() == 2 && plain.iter().all(exact), "{plain:?}");
    let user = uses("src/user.rs");
    let [Outcome::Unresolved { candidates, .. }] = &user[..] else {
        panic!("{user:?}");
    };
    assert_eq!(candidates.len(), 2, "{user:?}");
    assert!(candidates.iter().all(|c| c.path == "src/other.rs"));
}

/// Each module asks the next for a function and for a macro. What an answer depends on may not
/// double with every module.
#[test]
fn exp_cov_002_a_long_chain_of_rust_imports_ends() {
    let uses = passing_crate(
        30,
        &[("user.rs", "use crate::m00::f;\nfn g() {\n    f()\n}\n")],
    );
    let found = uses("src/user.rs");
    let exact = |o: &Outcome| matches!(o, Outcome::Exact { to } if to.path == "src/last.rs");
    assert!(found.len() == 2 && found.iter().all(exact), "{found:?}");
}

/// A use whose lookup met a limit has a record that says it is unresolved. It is never left out,
/// and never said to be outside the snapshot.
#[test]
fn exp_cov_002_a_use_beyond_a_limit_is_unresolved_and_not_silent() {
    const LINKS: usize = 80;
    let chain = |first: &str, link: &dyn Fn(usize) -> String, last: &str, rest: &str| {
        let mut files: Vec<(String, Vec<u8>)> = (0..LINKS)
            .map(|i| (format!("m{i:02}.py"), link(i + 1).into_bytes()))
            .collect();
        files.push((format!("m{LINKS}.py"), last.into()));
        files.push(("use.py".into(), first.into()));
        files.push(("other.py".into(), rest.into()));
        resolve(&Memory::read(&files))
    };
    let of = |resolved: &BTreeMap<String, Resolved>, path: &str, name: &str| {
        let edges = resolved[path].edges.iter();
        let found = edges.filter(|e| e.name.text == name && e.kind != EdgeKind::Imports);
        found.map(|e| e.outcome.clone()).collect::<Vec<_>>()
    };
    let unresolved = |found: &[Outcome]| {
        found.len() == 1
            && matches!(
                found[0],
                Outcome::Unresolved {
                    complete: false,
                    ..
                }
            )
    };

    // By name.
    let named = chain(
        "from m00 import f\nf()\n",
        &|next| format!("from m{next:02} import f\n"),
        "def f():\n    pass\n",
        "from m79 import f\nf()\n",
    );
    assert!(unresolved(&of(&named, "use.py", "f")));
    assert!(matches!(
        of(&named, "other.py", "f")[..],
        [Outcome::Exact { .. }]
    ));
    let import = &named["use.py"].edges;
    let import = import.iter().find(|e| e.kind == EdgeKind::Imports).unwrap();
    assert!(unresolved(std::slice::from_ref(&import.outcome)));

    // By `*`, with a name that Python has as well.
    let starred = chain(
        "from m00 import *\nopen()\n",
        &|next| format!("from m{next:02} import *\n"),
        "def open():\n    pass\n",
        "open()\n",
    );
    assert!(unresolved(&of(&starred, "use.py", "open")));
    assert_eq!(of(&starred, "other.py", "open"), [Outcome::External]);

    // By inheritance.
    let inherited = chain(
        "from m00 import C\nclass D(C):\n    def run(self):\n        self.f()\n        return self.f\n",
        &|next| format!("import m{next:02}\nclass C(m{next:02}.C):\n    pass\n"),
        "class C:\n    def f(self):\n        pass\n",
        "from m79 import C\nclass D(C):\n    def run(self):\n        self.f()\n",
    );
    let found = of(&inherited, "use.py", "f");
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().all(|f| unresolved(std::slice::from_ref(f))),
        "{found:?}"
    );
    assert_eq!(of(&inherited, "other.py", "f").len(), 1);

    // A cycle is no limit: every way round it was tried.
    let cycle = Memory::of(&[
        ("a.py", "from b import *\nopen()\n"),
        ("b.py", "from a import *\nopen()\n"),
    ]);
    let cycle = resolve(&cycle);
    assert_eq!(of(&cycle, "a.py", "open"), [Outcome::External]);
    assert_eq!(of(&cycle, "b.py", "open"), [Outcome::External]);
}

#[test]
fn exp_acc_001_a_lookup_is_recorded_for_the_site_that_made_it() {
    let project = Memory::read(&files_below(&corpus().join("rust-similar-names/files")));
    let resolved = resolve(&project);
    let loader = &resolved["src/loader.rs"];
    for edge in &loader.edges {
        // Computed and indirect calls, and fields by name alone, look nothing up.
        let looked = loader.lookups.values().any(|at| at.contains(&edge.name.at));
        assert!(
            looked || edge.class == EvidenceClass::Unresolved,
            "{edge:?}"
        );
    }
    assert!(!loader.lookups.is_empty());
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

#[test]
fn exp_acc_001_path_aliases_and_package_names_reach_the_right_function() {
    let mut all = Grade::default();
    grade(&data("typescript-aliases"), &mut all);
    assert_eq!(all.wrong, [""; 0]);
    assert_eq!(all.disclosed, [""; 0]);
    assert_eq!(all.silent, [""; 0]);
    // The two that only a convention reaches.
    assert_eq!(
        all.inferred,
        ["typescript-aliases e9", "typescript-aliases e10"]
    );
    // The package that is not in the snapshot reaches neither function.
    let project = Memory::read(&files_below(&data("typescript-aliases").join("files")));
    let resolved = resolve(&project);
    let outside = &resolved["packages/app/src/outside.ts"].edges;
    assert_eq!(outside.len(), 2);
    assert!(outside.iter().all(|e| e.outcome == Outcome::External));
    // What was read to find the modules is recorded, for the configuration digest.
    let load = &resolved["packages/app/src/load.ts"].lookups;
    for read in ["packages/app/tsconfig.json", "tsconfig.base.json"] {
        assert!(load.contains_key(&Key::File(read.into())), "{read}");
    }
}

/// The edges of one file as short lines.
fn of(files: &[(&str, &str)], path: &str) -> Vec<String> {
    let resolved = resolve(&Memory::of(files));
    resolved[path]
        .edges
        .iter()
        .map(|e| {
            let shown = shown(path, e);
            shown.split_once(' ').unwrap().1.to_string()
        })
        .collect()
}

#[test]
fn exp_acc_001_two_declarations_of_one_name_give_no_edge() {
    let python =
        "if x:\n    def read():\n        pass\nelse:\n    def read():\n        pass\nread()\n";
    assert_eq!(
        of(&[("a.py", python)], "a.py"),
        ["read calls Unresolved unresolved Ambiguous"]
    );
    let rust = "#[cfg(unix)]\nfn read() {}\n#[cfg(windows)]\nfn read() {}\nfn f() { read(); }\n";
    assert_eq!(
        of(&[("src/lib.rs", rust)], "src/lib.rs"),
        ["read calls Unresolved unresolved Ambiguous"]
    );
}

#[test]
fn exp_acc_001_globs_and_reexports_that_go_round_end() {
    let typescript = [
        (
            "a.ts",
            "export * from './b';\nexport { x as y } from './b';\n",
        ),
        (
            "b.ts",
            "export * from './a';\nexport { y as x } from './a';\n",
        ),
        ("c.ts", "import { x, z } from './a';\nx(); z();\n"),
    ];
    assert_eq!(
        of(&typescript, "c.ts"),
        [
            "x imports Unresolved unresolved NotFound",
            "z imports Unresolved unresolved NotFound",
            "x calls Unresolved unresolved NotFound",
            "z calls Unresolved unresolved NotFound",
        ]
    );
    let python = [
        ("p/__init__.py", "from .a import *\n"),
        ("p/a.py", "from .b import *\n"),
        (
            "p/b.py",
            "from .a import *\nfrom . import *\ndef real():\n    pass\n",
        ),
        ("c.py", "from p import real, absent\nreal()\nabsent()\n"),
    ];
    assert_eq!(
        of(&python, "c.py"),
        [
            "real imports Syntactic -> p/b.py#real",
            "absent imports Unresolved unresolved NotFound",
            "real calls Syntactic -> p/b.py#real",
            "absent calls Unresolved unresolved NotFound",
        ]
    );
    let rust = [
        ("src/lib.rs", "mod a;\nmod b;\nfn f() { a::x(); }\n"),
        ("src/a.rs", "pub use crate::b::*;\n"),
        ("src/b.rs", "pub use crate::a::*;\npub use crate::b::x;\n"),
    ];
    assert_eq!(
        of(&rust, "src/lib.rs"),
        ["x calls Unresolved unresolved NotFound"]
    );
}

/// Source that refers to itself in every way that a lookup follows.
#[test]
fn exp_cov_002_hostile_input_ends() {
    let cases: [&[(&str, &str)]; 4] = [
        &[(
            "a.py",
            "class A(B):\n    def f(self):\n        self.g()\nclass B(A):\n    def f(self):\n        self.h.i()\nclass C(C):\n    pass\nC.x\nA.B.C.D()\n",
        )],
        &[(
            "a.ts",
            "import a = require('./a');\nexport { a as a } from './a';\nclass A extends A.B implements A { m() { this.n(); super.m(); } }\nA.A.A.A();\ninterface I extends I {}\n",
        )],
        &[
            ("src/lib.rs", "mod a;\nuse a::a;\nuse self::b::b;\n"),
            (
                "src/a.rs",
                "mod a;\nuse super::a;\nuse crate::*;\ntrait T: T { fn f(&self) { Self::g(); self.f(); } }\nimpl Self for Self { fn g(x: Self::Y) { x.z(); } }\nimpl T for T {}\n",
            ),
            ("src/a/a.rs", "mod a;\nuse super::super::super::super::x;\n"),
        ],
        &[("x.rs", "mod x;\nuse x::x;\nfn f() { x::x::x(); }\n")],
    ];
    for files in cases {
        resolve(&Memory::of(files));
    }
    // Many modules that each import every other by glob: there are far too many ways through
    // to follow them all.
    let names: Vec<String> = (0..60).map(|i| format!("m{i}.py")).collect();
    let body: String = (0..60).map(|i| format!("from m{i} import *\n")).collect();
    let body = body + "absent()\n";
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), body.as_str())).collect();
    assert_eq!(resolve(&Memory::of(&files)).len(), 60);
}

#[test]
fn exp_acc_002_a_comment_a_string_and_a_hidden_local_are_no_edge() {
    let python = "def parse():\n    pass\ndef f():\n    # parse()\n    x = \"parse()\"\n    parse = lambda: 1\n    return parse()\ndef g(parse):\n    return parse()\n";
    assert_eq!(
        of(&[("a.py", python)], "a.py"),
        // A parameter's call runs a function that the source does not name.
        ["parse calls Unresolved unresolved FunctionValue"]
    );
}

#[test]
fn exp_acc_006_every_file_names_the_producer_and_version_of_its_edges() {
    let resolved = resolve(&Memory::of(&[("a.rs", ""), ("b.tsx", ""), ("c.py", "")]));
    for (path, grammar) in [
        ("a.rs", "tree-sitter-rust"),
        ("b.tsx", "tree-sitter-typescript"),
        ("c.py", "tree-sitter-python"),
    ] {
        let producer = &resolved[path].producer;
        assert_eq!(producer.name, "zexplore-resolver");
        assert!(producer.version.contains(grammar), "{path}");
    }
}

#[test]
fn exp_acc_001_a_type_parameter_is_not_the_type_of_the_same_name() {
    let rust = "pub struct Item;\nimpl Item { pub fn new() -> Item { Item } }\nfn f<Item: Default>(x: Item) -> Item { Item::default() }\n";
    let edges = of(&[("src/lib.rs", rust)], "src/lib.rs");
    // Only the `impl` block's own uses reach the struct.
    let reaching = edges.iter().filter(|e| e.ends_with("src/lib.rs#Item"));
    assert!(reaching.clone().count() > 0);
    let resolved = resolve(&Memory::of(&[("src/lib.rs", rust)]));
    for edge in &resolved["src/lib.rs"].edges {
        if edge.name.at.line == 3 {
            assert_eq!(claimed(edge), None, "{edge:?}");
        }
    }
    let typescript = "export class Item {}\nexport type A<Item> = Item[];\nexport function f<Item>(x: Item): Item { return x; }\nexport let g: <Item>(x: Item) => Item;\n";
    assert_eq!(of(&[("a.ts", typescript)], "a.ts"), [""; 0]);
}

#[test]
fn exp_acc_001_a_name_that_may_be_in_the_repository_is_not_external() {
    let toml = "[package]\nname = \"demo\"\n[dependencies]\nserde = \"1\"\n";
    let lib = "cfg_any! { pub mod hidden; pub struct Gate; }\npub mod user;\n";
    let user = "use crate::hidden::Thing;\nfn f() {\n    Thing::make();\n    Gate::open();\n    serde::to();\n    Vec::new();\n}\n";
    let files = [
        ("Cargo.toml", toml),
        ("src/lib.rs", lib),
        ("src/user.rs", user),
        ("src/hidden.rs", "pub struct Thing;\n"),
    ];
    let edges = of(&files, "src/user.rs");
    let external = |name: &str| {
        edges
            .iter()
            .filter(|e| e.starts_with(&format!("{name} calls ")))
            .map(|e| e.ends_with(" external"))
            .collect::<Vec<_>>()
    };
    assert_eq!(external("make"), [false], "{edges:?}");
    assert_eq!(external("open"), [false], "{edges:?}");
    assert_eq!(external("to"), [true], "{edges:?}");
}

/// A name in an import can be a string. `loads` is similar to `load` and is not meant.
#[test]
fn exp_acc_001_an_imported_name_can_be_a_string() {
    let first = "export function load() {}\nexport function loads() {}\n";
    let between = "export { \"load\" as \"other name\" } from \"./a\";\n";
    let user = "import { \"load\" as f } from \"./a\";\nimport { \"other name\" as g } from \"./b\";\nf();\ng();\n";
    let files = [("a.ts", first), ("b.ts", between), ("c.ts", user)];
    let edges = of(&files, "c.ts");
    let calls: Vec<_> = edges.iter().filter(|e| e.contains(" calls ")).collect();
    let want = [
        "f calls Syntactic -> a.ts#load",
        "g calls Syntactic -> a.ts#load",
    ];
    assert_eq!(calls, want, "{edges:?}");
}

#[test]
fn exp_acc_001_super_is_looked_up_in_the_base_class() {
    let python = "class Base:\n    def save(self):\n        pass\nclass Child(Base):\n    def save(self):\n        super().save()\n";
    let edges = of(&[("a.py", python)], "a.py");
    let want = "save calls Syntactic -> a.py#Base.save";
    assert!(edges.iter().any(|e| e.ends_with(want)), "{edges:?}");
}

#[test]
fn exp_acc_001_a_field_of_a_field_is_not_a_field_of_the_first() {
    let typescript = "export interface B { n: number }\nexport interface A { b: B; x: number }\nexport function f(a: A) { return a.b.x; }\nexport class K { b: B; x: number; g() { return this.b.x; } }\n";
    let rust = "pub struct B;\nimpl B { pub fn go(&self) {} }\npub struct A { b: B }\nimpl A { pub fn go(&self) {} pub fn f(&self) { self.b.go(); } }\npub fn g(a: A) { a.b.go(); }\n";
    for (path, source, name) in [("a.ts", typescript, "x"), ("src/lib.rs", rust, "go")] {
        let edges = of(&[(path, source)], path);
        let uses: Vec<&String> = edges
            .iter()
            .filter(|e| e.starts_with(&format!("{name} ")))
            .collect();
        assert!(!uses.is_empty(), "{edges:?}");
        assert!(uses.iter().all(|e| e.contains("unresolved")), "{edges:?}");
    }
}

#[test]
fn exp_acc_001_a_method_does_not_hide_a_builtin_from_its_neighbours() {
    let python = "class C:\n    def tuple(self):\n        return tuple([1])\n";
    let edges = of(&[("a.py", python)], "a.py");
    assert!(
        edges.iter().any(|e| e == "tuple calls Syntactic external"),
        "{edges:?}"
    );
}

/// Passes today because `a.js` is not read. It guards the day that it is.
#[test]
fn exp_acc_001_a_js_specifier_means_the_ts_file_when_a_js_and_a_ts_both_exist() {
    let files = [
        ("a.ts", "export function read() {}\n"),
        ("a.js", "export function read() {}\n"),
        (
            "b.ts",
            "import { read } from './a.js';\nexport function f() { read(); }\n",
        ),
    ];
    let edges = of(&files, "b.ts");
    let want = "read calls Syntactic -> a.ts#read";
    assert!(edges.iter().any(|e| e.ends_with(want)), "{edges:?}");
}

/// An edge as the `expected.txt` of a case writes it, without its column, and with the other
/// targets that it names.
fn line_of(path: &str, edge: &Edge) -> String {
    let shown = shown(path, edge);
    let (place, rest) = shown.split_once(' ').unwrap();
    let place = place.rsplit_once(':').unwrap().0;
    let others = match &edge.outcome {
        Outcome::Dispatch { candidates, .. } | Outcome::Unresolved { candidates, .. } => candidates,
        _ => return format!("{place} {rest}"),
    };
    let others: Vec<String> = others
        .iter()
        .map(|t| format!("{}#{}", t.path, t.qualified_name))
        .collect();
    match others.is_empty() {
        true => format!("{place} {rest}"),
        false => format!("{place} {rest} [{}]", others.join(", ")),
    }
}

fn name_of(line: &str) -> Option<&str> {
    line.split(' ').nth(1)
}

/// The place and name of a line: `a.py:4 m`.
fn site_of(line: &str) -> String {
    line.split(' ').take(2).collect::<Vec<_>>().join(" ")
}

/// Each case that the review of PR 71 found, and its relatives in the other languages: two
/// similarly named symbols, and in `expected.txt` the answer at each site that matters. A
/// line that ends in `none` says that there is no edge. An edge for one of the listed names
/// at a place that is not listed fails the case too.
#[test]
fn exp_acc_001_each_case_of_the_review_gives_its_labelled_answer() {
    let mut cases: Vec<_> = std::fs::read_dir(data("review-cases"))
        .unwrap()
        .map(|c| c.unwrap().path())
        .collect();
    cases.sort();
    let mut wrong = Vec::new();
    for case in &cases {
        let expected = std::fs::read_to_string(case.join("expected.txt")).unwrap();
        let expected: Vec<&str> = expected.lines().filter(|l| !l.starts_with('#')).collect();
        let sites: BTreeSet<String> = expected.iter().map(|l| site_of(l)).collect();
        // Anything about one of these names must be listed, wherever it is.
        let names: BTreeSet<&str> = expected.iter().filter_map(|l| name_of(l)).collect();
        let resolved = resolve(&Memory::read(&files_below(&case.join("files"))));
        let mut found: Vec<String> = resolved
            .iter()
            .flat_map(|(path, r)| r.edges.iter().map(move |e| line_of(path, e)))
            .filter(|line| {
                sites.contains(&site_of(line)) || name_of(line).is_some_and(|n| names.contains(n))
            })
            .collect();
        let mut wanted: Vec<&str> = expected
            .into_iter()
            .filter(|l| !l.ends_with(" none"))
            .collect();
        found.sort();
        wanted.sort();
        if found != wanted {
            let name = case.file_name().unwrap().to_string_lossy();
            wrong.push(format!("{name}\n  got {found:#?}\n  want {wanted:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn exp_acc_001_the_lookups_name_every_type_below_and_every_file_a_mod_could_be() {
    let files = [
        (
            "a.py",
            "class Base:\n    def m(self): pass\n    def one(self): self.m()\n    \
             def two(self): self.m()\n",
        ),
        ("b.py", "from a import Base\nclass Mid(Base): pass\n"),
        ("c.py", "from b import Mid\nclass Leaf(Mid): pass\n"),
        ("src/lib.rs", "mod sub;\n"),
        ("pkg/__init__.py", ""),
        ("pkg/use.py", "from . import sub\n"),
        ("main.ts", "import { f } from './sub';\n"),
        (
            "up.ts",
            "export class Up {\n  static run() { this.load(); }\n  static load() {}\n}\n",
        ),
        (
            "low.ts",
            "import { Up } from './up';\nclass Low extends Up {}\nclass Lowest extends Low {}\n",
        ),
        // A call through a written type is `inferred`, and an assignment would still change it.
        (
            "t.py",
            "from a import Base\ndef use(x: Base):\n    x.two()\n",
        ),
    ];
    let resolved = resolve(&Memory::of(&files));
    // Both calls, though the second is answered from what the first worked out.
    let leaf = &resolved["a.py"].lookups[&Key::Members("Leaf".into())];
    assert_eq!(leaf.len(), 2, "{leaf:?}");
    // `this` in a static method can be any class below.
    for below in ["Up", "Low", "Lowest"] {
        let lookups = &resolved["up.ts"].lookups;
        assert!(
            lookups.contains_key(&Key::Members(below.into())),
            "{below}: {lookups:?}"
        );
    }
    for path in ["src/sub.rs", "src/sub/mod.rs"] {
        let lookups = &resolved["src/lib.rs"].lookups;
        assert!(lookups.contains_key(&Key::File(path.into())), "{lookups:?}");
    }
    let replaced = &resolved["t.py"].lookups;
    assert!(
        replaced.contains_key(&Key::Replaced("two".into())),
        "{replaced:?}"
    );
    // The same for a module that a Python or TypeScript import does not find.
    for (from, path) in [("pkg/use.py", "pkg/sub.py"), ("main.ts", "sub.ts")] {
        let lookups = &resolved[from].lookups;
        assert!(lookups.contains_key(&Key::File(path.into())), "{lookups:?}");
    }
}

#[test]
fn exp_acc_001_an_annotation_belongs_to_its_function() {
    let source = "class Config: pass\nclass Other: pass\ndef load(x: Config) -> Other:\n    pass\n";
    let project = Memory::of(&[("a.py", source)]);
    let resolved = resolve(&project);
    let facts = &project.facts["a.py"];
    let from = |name: &str| {
        let edge = resolved["a.py"].edges.iter().find(|e| e.name.text == name);
        edge.and_then(|e| e.from)
            .map(|d| facts.definitions[d].qualified_name.as_str())
    };
    assert_eq!(from("Config"), Some("load"));
    assert_eq!(from("Other"), Some("load"));
}

#[test]
fn exp_acc_001_a_default_value_belongs_to_its_function() {
    let project = Memory::of(&[
        (
            "a.py",
            "LIMIT = 1\nLIMITS = 2\ndef load(x=LIMIT):\n    LIMIT = 3\n\ndef loads(y: int = LIMITS):\n    pass\n",
        ),
        (
            "b.ts",
            "export const LIMIT = 1;\nexport const LIMITS = 2;\n\
             export function load(x = LIMIT) {}\nexport function loads({ y = LIMITS }: any) {}\n",
        ),
    ]);
    let resolved = resolve(&project);
    for path in ["a.py", "b.ts"] {
        let facts = &project.facts[path];
        for (name, function) in [("LIMIT", "load"), ("LIMITS", "loads")] {
            let mut edges = resolved[path].edges.iter();
            let edge = edges.find(|e| e.name.text == name).expect(name);
            let from = edge
                .from
                .map(|d| facts.definitions[d].qualified_name.as_str());
            assert_eq!(from, Some(function), "{path} {name}");
            // Python reads it outside the body, so the body's local is not it.
            assert!(
                matches!(edge.outcome, Outcome::Exact { .. }),
                "{path} {name}"
            );
        }
    }
}
