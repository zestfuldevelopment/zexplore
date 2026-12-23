//! ZEXP-96: asks one operation for every defined name (or every n-th). Throwaway.
//! complete ROOT INDEX LABEL OUT OPERATION STEP THREADS [FOLDER]
use serde_json::{Value, json};
use std::{collections::{BTreeMap, BTreeSet}, io::Write, path::PathBuf, sync::Mutex};
use zexplore::{engine::Engine, request::Request, result::Status};
use zexplore_index::{update::{Allowed, Updater}, worktree::{Entry, Known, Scope, Worktree}};
use zexplore_syntax::lang::{Grammar, extract};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let worktree = || Worktree {
        root: PathBuf::from(&a[1]),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let updater = Updater { worktree: worktree(), index: PathBuf::from(&a[2]) };
    updater.update(Allowed::default()).unwrap();
    let engine = || Engine {
        worktree: worktree(),
        index: PathBuf::from(&a[2]),
        configuration: updater.configuration(),
    };
    let folder = a.get(8);
    let inside = |path: &str| folder.is_none_or(|f| f.split(',').any(|f| path == f || path.starts_with(&format!("{f}/"))));
    let mut names: BTreeMap<String, u64> = BTreeMap::new();
    let w = worktree();
    let listing = w.check(None, &mut Known::default()).unwrap();
    for (path, entry) in listing.entries.iter().filter(|(p, _)| inside(p)) {
        if let (Entry::File { sha256 }, Some(g)) = (entry, Grammar::from_path(path)) {
            for d in extract(g, &w.bytes(path, sha256).unwrap()).definitions {
                *names.entry(d.name.text).or_default() += 1;
            }
        }
    }
    let (step, threads): (usize, usize) = (a[6].parse().unwrap(), a[7].parse().unwrap());
    // 0: about 80 names.
    let step = if step == 0 { names.len().div_ceil(80).max(1) } else { step };
    let picked: Vec<_> = names.iter().step_by(step).collect();
    let out = Mutex::new(std::io::BufWriter::new(std::fs::File::create(&a[4]).unwrap()));
    std::thread::scope(|s| {
        for t in 0..threads {
            let (engine, picked, out, a) = (engine(), &picked, &out, &a);
            s.spawn(move || {
                for (name, definitions) in picked.iter().skip(t).step_by(threads) {
                    let mut request =
                        json!({"version": 1, "operation": a[5], "target": {"name": name}});
                    if let Some(f) = folder {
                        request["scope"] = json!(f.split(',').collect::<Vec<_>>());
                    }
                    let accepted = Request::parse(&request.to_string()).unwrap();
                    let r = engine.answer("t".into(), accepted.accept(&engine.worktree.grant).unwrap());
                    let complete = r.status == Status::Complete;
                    let r = serde_json::to_value(r).unwrap();
                    let gaps = r["completeness"]["reasons"].as_array().cloned();
                    // A failed answer has no reasons, and must not look like a plain partial one.
                    let gaps = gaps.unwrap_or_else(|| vec![json!({"code": format!("failed: {}", r["status"])})]);
                    let codes: BTreeSet<_> = gaps.iter().map(|g| g["code"].as_str().unwrap()).collect();
                    let line = json!({"name": name, "scope": a[3], "complete": complete, "reasons": codes,
                        "definitions": definitions, "gaps": gaps.iter().map(short).collect::<Vec<_>>(), "answer": if complete { r["answer"].clone() } else { json!(null) }, "places": 1});
                    writeln!(out.lock().unwrap(), "{line}").unwrap();
                }
            });
        }
    });
}

/// A reason without what is the same in every answer and long.
fn short(gap: &Value) -> Value {
    let mut gap = gap.clone();
    if let Some(files) = gap.get_mut("files").and_then(Value::as_array_mut) {
        files.retain(|f| f["name_found_as_text"] == json!(true));
    }
    if let Some(sites) = gap.get_mut("sites").and_then(Value::as_array_mut) {
        for s in sites {
            *s = json!(format!("{}:{}:{}", s["citation"]["path"].as_str().unwrap(), s["at"]["line"], s["at"]["column"]));
        }
    }
    gap
}
