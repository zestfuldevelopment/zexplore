//! EXP-COV-002, EXP-COV-003: takes away one record that the resolver did make, as if it did not
//! know the form, and asks for the places without a record. The place has to be among them.
//!
//! This finds a hole without anyone thinking of the form first. Each record goes in two ways: the
//! edge alone, and with it what the parser saw there. The names that the subject had only through
//! this record go too.
use super::*;
use crate::records::{Places, Subject, Wanted, without_record};
use std::collections::BTreeSet;
use std::sync::Mutex;
use zexplore_index::store::{StoredDefinition, StoredEdge, View};
use zexplore_index::update::{Allowed, Updater};
use zexplore_syntax::lang::extract_all;
use zexplore_syntax::written::{What, default_exports};

const SEED: &str = "zexp-100-left-out-1";

/// One record, and what is needed to take it away.
struct Case<'a> {
    path: &'a str,
    edge: usize,
    group: String,
    order: u64,
}

/// How many records were tried for each group, and the places that were excused.
#[derive(Default)]
struct Found {
    tried: BTreeMap<String, usize>,
    excused: BTreeMap<String, Vec<String>>,
}

/// The name that an import or export gives what the edge names, if it is another one.
fn alias(facts: &FileFacts, at: Position) -> Option<&str> {
    let import = facts.imports.iter().find(|i| {
        let token = i.member.as_ref().or(i.local_name.as_ref());
        token.is_some_and(|token| token.at == at)
            || i.local_name.as_ref().is_some_and(|name| name.at == at)
    });
    let export = facts.exports.iter().find(|e| e.local.at == at);
    import
        .and_then(|i| i.local_name.as_ref())
        .or(export.map(|e| &e.exported))
        .map(|token| token.text.as_str())
}

/// Tries up to `most` records of each group: a language, a kind of edge and where the name stands.
fn leave_out(root: &Path, name: &str, most: usize) -> Found {
    let project = Project::empty(name);
    let worktree = |root: &Path| Worktree {
        root: root.into(),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let updater = Updater {
        worktree: worktree(root),
        index: project.engine.index.clone(),
    };
    updater.update(Allowed::default()).unwrap();
    let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
    let view = reader.view().unwrap();
    let read = |path: &str| fs::read(root.join(path)).unwrap();
    let files = view.files().unwrap().into_iter().map(|file| file.path);
    let files: Vec<_> = files
        .filter_map(|path| Some((Grammar::from_path(&path)?, read(&path), path)))
        .collect();
    let sources: Vec<_> = files.iter().map(|(g, bytes, _)| (*g, &bytes[..])).collect();
    let facts: BTreeMap<String, FileFacts> = (files.iter().map(|(_, _, path)| path.clone()))
        .zip(extract_all(&sources))
        .collect();
    let edges: BTreeMap<&str, Vec<StoredEdge>> = facts
        .keys()
        .map(|path| (path.as_str(), view.edges(path).unwrap()))
        .collect();
    let mut subjects = BTreeMap::new();
    for (path, facts) in &facts {
        for d in &facts.definitions {
            let stored = view.definition(path, &d.qualified_name).unwrap();
            subjects.extend(stored.map(|stored| (stored.key, stored)));
        }
    }

    // Where a file makes the symbol its default export. Without that record it still has the name
    // `default` if another place does the same.
    let mut as_default: BTreeMap<_, BTreeSet<(&str, Position)>> =
        subjects.keys().map(|key| (*key, BTreeSet::new())).collect();
    for (grammar, bytes, path) in &files {
        if grammar.language() != Language::TypeScript {
            continue;
        }
        let exported = default_exports(*grammar, bytes);
        if exported.is_empty() {
            continue;
        }
        let own = subjects.values().filter(|s| s.path == *path);
        let uses = edges[path.as_str()]
            .iter()
            .filter_map(|e| Some((e.to?, e.at)));
        for (key, at) in own.map(|s| (s.key, s.name.at)).chain(uses) {
            if let Some(places) = as_default.get_mut(&key)
                && exported.iter().any(|place| place.contains(&at))
            {
                places.insert((path, at));
            }
        }
    }

    let mut groups: BTreeMap<String, Vec<Case>> = BTreeMap::new();
    for (path, edges) in &edges {
        let grammar = Grammar::from_path(path).unwrap();
        let bytes = read(path);
        // What stands at each place, whatever its name.
        let all = zexplore_syntax::written::written(grammar, &bytes, &|_| true);
        let what: BTreeMap<Position, What> = all.into_iter().map(|w| (w.at, w.what)).collect();
        for (i, edge) in edges.iter().enumerate() {
            let known = edge.to.is_some_and(|to| subjects.contains_key(&to));
            if edge.kind == EdgeKind::Overrides || edge.open || !known {
                continue;
            }
            let what = what.get(&edge.at).map(|what| match what {
                What::ImportPath { .. } => "ImportPath".into(),
                what => format!("{what:?}"),
            });
            let what = what.unwrap_or_else(|| "nothing written".into());
            let line = bytes.split(|b| *b == b'\n').nth(edge.at.line as usize - 1);
            let before = &line.unwrap_or(b"")[..edge.at.column as usize - 1];
            let what = match before.trim_ascii_start() {
                start if start.starts_with(b"@") || start.starts_with(b"#[") => {
                    what + " in a decorator"
                }
                start if start.ends_with(b".") => what + " after a dot",
                _ => what,
            };
            let group = format!("{:?} {:?} {what}", grammar.language(), edge.kind);
            let id = format!("{SEED} {path} {} {} {i}", edge.at.line, edge.at.column);
            // FNV-1a, so that the choice is the same everywhere.
            let order = id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
            let case = Case {
                path,
                edge: i,
                group: group.clone(),
                order,
            };
            groups.entry(group).or_default().push(case);
        }
    }
    let mut cases = Vec::new();
    for (_, mut group) in groups {
        group.sort_by_key(|case| case.order);
        group.truncate(most);
        cases.extend(group);
    }

    let found = Mutex::new(Found::default());
    let try_one = |view: &View, case: &Case| {
        let (path, all) = (case.path, &edges[case.path]);
        let edge = &all[case.edge];
        let subject: &StoredDefinition = &subjects[&edge.to.unwrap()];
        let mut names: BTreeSet<String> =
            (view.names(subject.key, |_| true).unwrap().into_iter()).collect();
        // The names that only this record gives.
        if let Some(alias) = alias(&facts[path], edge.at)
            && alias != subject.name.text
        {
            let others = facts.iter().any(|(other, facts)| {
                edges[other.as_str()].iter().enumerate().any(|(i, e)| {
                    e.to == edge.to
                        && (other != path || i != case.edge)
                        && self::alias(facts, e.at) == Some(alias)
                })
            });
            if !others {
                names.remove(alias);
            }
        }
        if as_default[&subject.key]
            .iter()
            .any(|at| *at != (path, edge.at))
        {
            names.insert("default".into());
        }
        let about = Subject::new(view, subject).unwrap();
        let bytes = read(path);
        let left: Vec<StoredEdge> = all.iter().filter(|e| *e != edge).cloned().collect();
        let mut excused = vec![];
        let grammar = Grammar::from_path(path).unwrap();
        let mut places = Wanted::new(&names).places(grammar, &bytes);
        for what in ["the edge", "the facts too"] {
            if what == "the facts too"
                && let Some(places) = &mut places
            {
                forget(places, edge.at);
            }
            let is_named = places.as_ref().is_some_and(|places| {
                without_record(places, &left, &about, &|| true).contains(&edge.at)
            });
            if !is_named {
                excused.push(what);
            }
        }
        let mut found = found.lock().unwrap();
        *found.tried.entry(case.group.clone()).or_default() += 1;
        if !excused.is_empty() {
            let line = String::from_utf8_lossy(&bytes);
            let line = line.split('\n').nth(edge.at.line as usize - 1);
            let line: String = line.unwrap_or("").trim().chars().take(110).collect();
            let place = format!(
                "{path}:{}:{} {} -> {:?} {} | {line}",
                edge.at.line,
                edge.at.column,
                excused.join(" and "),
                subject.kind,
                subject.qualified_name
            );
            found
                .excused
                .entry(case.group.clone())
                .or_default()
                .push(place);
        }
    };
    std::thread::scope(|scope| {
        let threads = 4;
        for t in 0..threads {
            let (cases, try_one, updater) = (&cases, &try_one, &updater);
            scope.spawn(move || {
                let mut reader = Reader::open(&updater.index, &updater.configuration()).unwrap();
                let view = reader.view().unwrap();
                for case in cases.iter().skip(t).step_by(threads) {
                    try_one(&view, case);
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// Takes away what the parser saw at a place, as if it did not know the form.
fn forget(places: &mut Places, at: Position) {
    let facts = &mut places.facts;
    facts.sites.retain(|site| site.name.at != at);
    facts.exports.retain(|e| e.local.at != at);
    // The scopes name an import by its number, so it stays without its names.
    for import in &mut facts.imports {
        let token = import.member.as_ref().or(import.local_name.as_ref());
        if token.is_some_and(|token| token.at == at) {
            import.member = None;
            import.local_name = None;
        }
    }
}

fn report(found: &Found, name: &str) {
    for (group, tried) in &found.tried {
        let excused = found.excused.get(group).map_or(0, Vec::len);
        println!("{name}: {group}: {tried} tried, {excused} excused");
    }
    for place in found.excused.values().flatten() {
        println!("{name}:   {place}");
    }
}

#[test]
fn exp_cov_003_no_record_can_be_left_out_unseen() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut roots: Vec<PathBuf> = vec![];
    for parent in [
        "corpus/fixtures",
        "crates/zexplore-syntax/tests/data/review-cases",
    ] {
        for entry in fs::read_dir(root.join(parent)).unwrap() {
            roots.push(entry.unwrap().path().join("files"));
        }
    }
    roots.retain(|path| path.is_dir());
    roots.sort();
    let mut all = Found::default();
    for (i, root) in roots.iter().enumerate() {
        let found = leave_out(root, &format!("left-out-{i}"), usize::MAX);
        for (group, tried) in found.tried {
            *all.tried.entry(group).or_default() += tried;
        }
        for (group, places) in found.excused {
            all.excused.entry(group).or_default().extend(places);
        }
    }
    report(&all, "fixtures");
    assert!(all.tried.values().sum::<usize>() > 100);
    assert!(all.excused.is_empty(), "{:#?}", all.excused);
}

/// The same for real code. `ZEXPLORE_REPOSITORIES` names a directory with one checkout for each,
/// and `ZEXPLORE_MOST` the number of records for each group.
#[test]
#[ignore = "needs checkouts of the pinned repositories"]
fn exp_cov_003_no_record_of_a_pinned_repository_can_be_left_out_unseen() {
    let root = PathBuf::from(std::env::var("ZEXPLORE_REPOSITORIES").unwrap());
    let most = std::env::var("ZEXPLORE_MOST").map_or(100, |most| most.parse().unwrap());
    let mut excused = 0;
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let found = leave_out(&entry.path(), &name, most);
        report(&found, &name);
        excused += found.excused.len();
    }
    assert_eq!(excused, 0);
}
