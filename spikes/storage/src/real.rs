//! Times the SQLite store on the graph of a real repository, and what it costs to check that
//! repository's files for changes (ZEXP-55). The graph comes from `zx-parser-spike rows`.
use super::{Samples, fresh_dir, timed, value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use storage_spike::{model::*, store::*};

const STORE: &str = "sqlite-normal";
const INFERRED: u8 = 4;
const BUDGET: Duration = Duration::from_secs(4);

/// The expected content of the store. Index 0 is file ID 1.
struct Graph {
    paths: Vec<String>,
    texts: BTreeMap<u64, String>,
    defs: Vec<Vec<Def>>,
    refs: Vec<Vec<Ref>>,
}

impl Graph {
    fn read(rows: &Path) -> Res<Graph> {
        let mut g = Graph {
            paths: vec![],
            texts: BTreeMap::new(),
            defs: vec![],
            refs: vec![],
        };
        let mut syms = Vec::new();
        let mut seen: HashMap<u64, u32> = HashMap::new();
        for line in std::fs::read_to_string(rows)?.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f[..] {
                ["F", path] => {
                    g.paths.push(path.into());
                    g.defs.push(vec![]);
                    g.refs.push(vec![]);
                }
                ["D", file, qual, name, start, end] => {
                    let file: usize = file.parse()?;
                    let same = seen
                        .entry(id64(&[g.paths[file].as_bytes(), qual.as_bytes()]))
                        .or_default();
                    *same += 1;
                    let d = Def {
                        sym: id64(&[
                            g.paths[file].as_bytes(),
                            qual.as_bytes(),
                            &same.to_le_bytes(),
                        ]) & !1,
                        fid: file as u32 + 1,
                        qual: g.text(qual),
                        name: g.text(name),
                        start: start.parse()?,
                        end: end.parse()?,
                    };
                    syms.push(d.sym);
                    g.defs[file].push(d);
                }
                ["R", file, name, line, from, to, class] => {
                    let file: usize = file.parse()?;
                    let sym = |n: &str| -> Res<u64> {
                        Ok(if n == "-" {
                            0
                        } else {
                            syms[n.parse::<usize>()?]
                        })
                    };
                    let r = Ref {
                        fid: file as u32 + 1,
                        ord: g.refs[file].len() as u32,
                        src: sym(from)?,
                        key: g.text(name),
                        line: line.parse()?,
                        class: match class {
                            "syntactic" => RESOLVED,
                            "inferred" => INFERRED,
                            "unresolved" => UNRESOLVED,
                            _ => return Err(format!("class {class}").into()),
                        },
                        target: sym(to)?,
                    };
                    g.refs[file].push(r);
                }
                _ => return Err(format!("not a row: {line}").into()),
            }
        }
        Ok(g)
    }
    fn text(&mut self, s: &str) -> u64 {
        let id = key_id(s);
        let known = self.texts.entry(id).or_insert_with(|| s.into());
        assert_eq!(known, s, "64-bit key collision");
        id
    }
    fn rows(&self) -> Rows {
        let mut defs: Vec<Def> = self.defs.iter().flatten().cloned().collect();
        defs.sort_by_key(|d| d.sym);
        Rows {
            files: (1..).zip(self.paths.iter().cloned()).collect(),
            texts: self.texts.iter().map(|(k, t)| (*k, t.clone())).collect(),
            defs,
            refs: self.refs.iter().flatten().cloned().collect(),
        }
    }
    fn size(&self, file: usize) -> usize {
        self.defs[file].len() + self.refs[file].len()
    }
}

/// Definitions of a name as (path, first line, last line).
fn definitions(r: &dyn Reader, name: u64) -> Res<Vec<(String, u32, u32)>> {
    let mut out = Vec::new();
    for s in r.syms_for_key(name)? {
        let d = r.def(s)?.ok_or("dangling symbol")?;
        out.push((r.path(d.fid)?, d.start, d.end));
    }
    out.sort();
    Ok(out)
}

/// Everything a references answer needs: the definitions of the name, each place that resolves to
/// one of them, and each place with this name and no target, which makes the answer partial.
fn references(r: &dyn Reader, name: u64) -> Res<(usize, usize, usize)> {
    let mut paths: HashMap<u32, String> = HashMap::new();
    let mut path = |fid| -> Res<String> {
        if let Some(p) = paths.get(&fid) {
            return Ok(p.clone());
        }
        let p = r.path(fid)?;
        paths.insert(fid, p.clone());
        Ok(p)
    };
    let (mut found, mut open) = (Vec::new(), Vec::new());
    let subjects = r.syms_for_key(name)?;
    for s in &subjects {
        let d = r.def(*s)?.ok_or("dangling symbol")?;
        path(d.fid)?;
        for c in r.callers(*s)? {
            found.push((path(c.fid)?, c.line, c.src, c.class));
        }
    }
    for (fid, line) in r.unresolved(name)? {
        open.push((path(fid)?, line));
    }
    found.sort();
    open.sort();
    Ok((subjects.len(), found.len(), open.len()))
}

/// Replaces every row of one file, as if all of them had changed.
fn replace_file(tx: &mut dyn Tx, fid: u32, defs: &[Def], refs: &[Ref]) {
    for d in tx.defs_of(fid) {
        tx.del_def(&d);
    }
    for r in tx.refs_of(fid) {
        tx.del_ref(&r);
    }
    defs.iter().for_each(|d| tx.put_def(d));
    refs.iter().for_each(|r| tx.put_ref(r));
}

/// Adds a line at the top of a file and stores the result. Symbols keep their IDs, so no other
/// file changes.
fn shift(s: &mut dyn Store, g: &mut Graph, file: usize, generation: u64) -> Duration {
    for d in &mut g.defs[file] {
        d.start += 1;
        d.end += 1;
    }
    g.refs[file].iter_mut().for_each(|r| r.line += 1);
    let (defs, refs) = (&g.defs[file], &g.refs[file]);
    timed(|| {
        s.write(&mut |tx| {
            replace_file(tx, file as u32 + 1, defs, refs);
            tx.set_generation(generation);
        })
        .unwrap()
    })
    .1
}

/// Renames one definition, or changes it back. Every reference to it loses or regains its target.
fn rename(
    s: &mut dyn Store,
    g: &mut Graph,
    at: (usize, usize),
    users: &Users,
    gen_: u64,
) -> Duration {
    let away = g.defs[at.0][at.1].name == users.name;
    let new = if away {
        g.text(&format!("{}_renamed", g.texts[&users.name]))
    } else {
        users.name
    };
    let text = g.texts[&new].clone();
    g.defs[at.0][at.1].name = new;
    let mut others = Vec::new();
    for &(f, n) in &users.at {
        let r = &mut g.refs[f][n];
        let old = r.clone();
        (r.target, r.class) = if away {
            (0, UNRESOLVED)
        } else {
            (users.sym, users.class[&(f, n)])
        };
        if f != at.0 {
            others.push((old, r.clone()));
        }
    }
    let (defs, refs) = (&g.defs[at.0], &g.refs[at.0]);
    timed(|| {
        s.write(&mut |tx| {
            tx.put_text(new, &text);
            replace_file(tx, at.0 as u32 + 1, defs, refs);
            for (old, new) in &others {
                tx.del_ref(old);
                tx.put_ref(new);
            }
            tx.set_generation(gen_);
        })
        .unwrap()
    })
    .1
}
struct Users {
    sym: u64,
    name: u64,
    at: Vec<(usize, usize)>,
    class: HashMap<(usize, usize), u8>,
}

fn git(repo: &Path, args: &[&str]) -> Res<Vec<u8>> {
    let out = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
    }
    Ok(out.stdout)
}

/// What a query pays to learn whether files changed, on one thread and with a warm page cache.
fn disk_check(id: &str, repo: &Path) -> Res<()> {
    let list = String::from_utf8(git(repo, &["ls-files", "-z"])?)?;
    let paths: Vec<_> = list.split_terminator('\0').map(|p| repo.join(p)).collect();
    let mut bytes = 0;
    for p in &paths {
        let m = p.symlink_metadata()?;
        bytes += if m.is_file() { m.len() } else { 0 };
    }
    value(STORE, id, "tracked_files", paths.len(), "files");
    value(STORE, id, "tracked_size", bytes / 1024, "KiB");
    Samples::take(21, BUDGET, |_| {
        timed(|| {
            for p in &paths {
                let m = p.symlink_metadata().unwrap();
                std::hint::black_box((m.len(), m.modified().unwrap()));
            }
        })
        .1
    })
    .row(STORE, id, "check_size_and_time");
    Samples::take(21, BUDGET, |_| {
        let (out, t) = timed(|| git(repo, &["status", "--porcelain", "-z"]).unwrap());
        assert!(out.is_empty(), "{id} has changes");
        t
    })
    .row(STORE, id, "check_git_status");
    Samples::take(21, BUDGET, |_| {
        timed(|| {
            for p in &paths {
                if p.symlink_metadata().unwrap().is_file() {
                    std::hint::black_box(Sha256::digest(std::fs::read(p).unwrap()));
                }
            }
        })
        .1
    })
    .row(STORE, id, "check_full_hash");
    Ok(())
}

pub fn run(root: &Path, id: &str, repo: &Path, rows: &Path) -> Res<()> {
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let load = || load().split(' ').next().unwrap_or("").to_string();
    value(STORE, id, "host_load_before", load(), "");
    disk_check(id, repo)?;

    let mut g = Graph::read(rows)?;
    let all = g.rows();
    let unresolved = all.refs.iter().filter(|r| r.target == 0).count();
    for (metric, n) in [
        ("indexed_files", all.files.len()),
        ("definitions", all.defs.len()),
        ("references", all.refs.len()),
        ("references_without_target", unresolved),
    ] {
        value(STORE, id, metric, n, "rows");
    }
    let mut dir = Default::default();
    Samples::take(3, BUDGET, |_| {
        dir = fresh_dir(root, STORE, id);
        timed(|| {
            let mut s = open(STORE, &dir, Mode::ReadWrite).unwrap();
            s.replace_all(&all, 1).unwrap()
        })
        .1
    })
    .row(STORE, id, "bulk_load");
    let size = std::fs::metadata(dir.join("index.db"))?.len();
    value(STORE, id, "database_size", size / 1024, "KiB");

    // Names with a definition here, drawn as often as the code uses them.
    let defined: std::collections::HashSet<u64> = all.defs.iter().map(|d| d.name).collect();
    let used: Vec<u64> = all
        .refs
        .iter()
        .map(|r| r.key)
        .filter(|k| defined.contains(k))
        .collect();
    let mut rng = Rng(55);
    let names: Vec<u64> = (0..2000).map(|_| used[rng.below(used.len())]).collect();
    let mut uses: HashMap<u64, usize> = HashMap::new();
    used.iter().for_each(|k| *uses.entry(*k).or_default() += 1);
    let top = *uses.iter().max_by_key(|(k, n)| (**n, **k)).unwrap().0;

    // As a new process would: nothing prepared and an empty SQLite cache.
    Samples::take(100, BUDGET, |i| {
        timed(|| {
            let s = open(STORE, &dir, Mode::ReadOnly).unwrap();
            references(&*s.snapshot().unwrap(), names[i]).unwrap()
        })
        .1
    })
    .row(STORE, id, "open_and_first_references");

    // What each answer has to contain, counted from the parser's rows without the store.
    let mut expected: HashMap<u64, (usize, usize, usize)> = HashMap::new();
    let name_of: HashMap<u64, u64> = all.defs.iter().map(|d| (d.sym, d.name)).collect();
    for d in &all.defs {
        expected.entry(d.name).or_default().0 += 1;
    }
    for r in &all.refs {
        if r.target == 0 {
            expected.entry(r.key).or_default().2 += 1;
        } else {
            expected.entry(name_of[&r.target]).or_default().1 += 1;
        }
    }

    let mut s = open(STORE, &dir, Mode::ReadWrite)?;
    for warm in [true, false] {
        let mut d = Samples::take(names.len(), BUDGET, |i| {
            let (r, t) = timed(|| definitions(&*s.snapshot().unwrap(), names[i]).unwrap());
            assert_eq!(r.len(), expected[&names[i]].0);
            t
        });
        let mut r = Samples::take(names.len(), BUDGET, |i| {
            let (r, t) = timed(|| references(&*s.snapshot().unwrap(), names[i]).unwrap());
            assert_eq!(r, expected[&names[i]]);
            t
        });
        if !warm {
            d.row(STORE, id, "query_definitions");
            r.row(STORE, id, "query_references");
        }
    }
    let (subjects, found, open_) = references(&*s.snapshot()?, top)?;
    println!(
        "# {id}: most used name `{}`: {subjects} definitions, {found} resolved uses, {open_} without target",
        g.texts[&top]
    );
    Samples::take(50, BUDGET, |_| {
        timed(|| references(&*s.snapshot().unwrap(), top).unwrap()).1
    })
    .row(STORE, id, "references_most_used_name");

    // Edits. Files with facts, evenly spread over the repository.
    let mut generation = 1;
    let mut next = || {
        generation += 1;
        generation
    };
    let files: Vec<usize> = (0..g.paths.len()).filter(|f| g.size(*f) > 0).collect();
    let n = files.len().min(200);
    Samples::take(n, BUDGET, |i| {
        shift(&mut *s, &mut g, files[i * files.len() / n], next())
    })
    .row(STORE, id, "store_edit_of_one_file");
    let largest = *files.iter().max_by_key(|f| g.size(**f)).unwrap();
    value(STORE, id, "largest_file", g.size(largest), "rows");
    Samples::take(20, BUDGET, |_| shift(&mut *s, &mut g, largest, next())).row(
        STORE,
        id,
        "store_edit_of_largest_file",
    );

    // The definition with the most resolved uses.
    let mut by_sym: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
    for (f, refs) in g.refs.iter().enumerate() {
        for (n, r) in refs.iter().enumerate().filter(|(_, r)| r.target != 0) {
            by_sym.entry(r.target).or_default().push((f, n));
        }
    }
    let (sym, at) = by_sym
        .into_iter()
        .max_by_key(|(s, v)| (v.len(), *s))
        .unwrap();
    let place = (0..g.defs.len())
        .find_map(|f| Some((f, g.defs[f].iter().position(|d| d.sym == sym)?)))
        .unwrap();
    let users = Users {
        sym,
        name: g.defs[place.0][place.1].name,
        class: at
            .iter()
            .map(|&(f, n)| ((f, n), g.refs[f][n].class))
            .collect(),
        at,
    };
    value(STORE, id, "uses_of_renamed_symbol", users.at.len(), "rows");
    // An odd number, so that the check below sees the renamed state.
    Samples::take(11, BUDGET, |_| {
        rename(&mut *s, &mut g, place, &users, next())
    })
    .row(STORE, id, "store_rename_of_most_used_symbol");

    // The timed path must also be the correct one.
    let r = s.snapshot()?;
    let (mut stored, expected) = (r.export()?, g.rows());
    stored.defs.sort_by_key(|d| d.sym);
    stored.refs.sort_by_key(|r| (r.fid, r.ord));
    let mut texts: Vec<_> = std::mem::take(&mut stored.texts);
    texts.sort();
    let same = stored.files == expected.files
        && texts == expected.texts
        && stored.defs == expected.defs
        && stored.refs == expected.refs;
    value(STORE, id, "matches_expected_rows_after_edits", same, "");
    assert!(same);
    value(STORE, id, "host_load_after", load(), "");
    Ok(())
}
