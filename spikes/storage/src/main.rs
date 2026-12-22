//! Measurements and crash checks. See README.md for the commands.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use storage_spike::{model::*, store::*};

const SEED: u64 = 14;

fn files_in(scale: &str) -> usize {
    match scale {
        "XS" => 200,
        "S" => 1_000,
        "M" => 10_000,
        "L" => 50_000,
        _ => panic!("scale is XS, S, M or L"),
    }
}

struct Samples(Vec<Duration>);
impl Samples {
    /// Up to `n` samples, stopping early after `budget` once there are five.
    fn take(n: usize, budget: Duration, mut f: impl FnMut(usize) -> Duration) -> Samples {
        let start = Instant::now();
        let mut v = Vec::new();
        for i in 0..n {
            v.push(f(i));
            if start.elapsed() > budget && v.len() >= 5 {
                break;
            }
        }
        Samples(v)
    }
    fn at(&mut self, q: f64) -> f64 {
        self.0.sort();
        let i = ((self.0.len() as f64 * q).ceil() as usize).clamp(1, self.0.len()) - 1;
        self.0[i].as_secs_f64() * 1e3
    }
    fn row(&mut self, store: &str, scale: &str, metric: &str) {
        let (p50, p95, max) = (self.at(0.5), self.at(0.95), self.at(1.0));
        println!("{store}\t{scale}\t{metric}\t{}\t{p50:.3}\t{p95:.3}\t{max:.3}\tms", self.0.len());
    }
}
fn value(store: &str, scale: &str, metric: &str, v: impl std::fmt::Display, unit: &str) {
    println!("{store}\t{scale}\t{metric}\t1\t{v}\t\t\t{unit}");
}
fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed())
}

/// Symbols chosen the way references choose them, so popular ones come up more often.
fn query_keys(files: usize, n: usize) -> Vec<(String, String)> {
    let mut rng = Rng(99);
    (0..n)
        .map(|_| {
            let u = rng.unit();
            let t = ((u * u) * (files * DEFS_PER_FILE) as f64) as usize;
            // File `ti` may have been edited since, but edits keep names and only move lines.
            let f = make_file(t / DEFS_PER_FILE, files, SEED, 0);
            let d = &f.defs[t % DEFS_PER_FILE];
            (d.qual.clone(), d.name.clone())
        })
        .collect()
}

fn fresh_dir(root: &Path, kind: &str, tag: &str) -> PathBuf {
    let d = root.join(format!("{kind}-{tag}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn bench(root: &Path, kind: &str, scale: &str) -> Res<()> {
    let files = files_in(scale);
    let budget = Duration::from_secs(6);
    let rows = resolve_all(&make_repo(files, SEED));
    let mut dir = PathBuf::new();
    Samples::take(3, Duration::from_secs(if scale == "L" { 0 } else { 20 }), |_| {
        dir = fresh_dir(root, kind, scale);
        timed(|| open(kind, &dir, Mode::ReadWrite).unwrap().replace_all(&rows, 1).unwrap()).1
    })
    .row(kind, scale, "bulk_load");
    value(kind, scale, "size_after_load", dir_size(&dir) / 1024, "KiB");

    let keys = query_keys(files, 2000);
    Samples::take(50, budget, |i| {
        timed(|| {
            let s = open(kind, &dir, Mode::ReadOnly).unwrap();
            lookup(&*s.snapshot().unwrap(), &keys[i].0).unwrap()
        })
        .1
    })
    .row(kind, scale, "open_and_first_lookup");

    let mut s = open(kind, &dir, Mode::ReadWrite)?;
    let mut found = 0;
    for warm in [true, false] {
        let mut a = Samples::take(2000, budget, |i| {
            let k = if i % 2 == 0 { &keys[i].0 } else { &keys[i].1 };
            let (r, t) = timed(|| lookup(&*s.snapshot().unwrap(), k).unwrap());
            found += r.len();
            t
        });
        let mut edges = 0;
        let mut b = Samples::take(1000, budget, |i| {
            let (r, t) = timed(|| {
                let r = s.snapshot().unwrap();
                let sym = r.syms_for_key(key_id(&keys[i].0)).unwrap()[0];
                callers(&*r, sym, 3, 200).unwrap()
            });
            edges += r.0.len();
            t
        });
        if !warm {
            a.row(kind, scale, "lookup");
            b.row(kind, scale, "callers_depth3_max200");
            value(kind, scale, "edges_returned", edges, "edges");
        }
    }
    assert!(found > 0);

    let mut g = 1;
    let mut deltas = Vec::new();
    for (edited, rename, metric) in
        [(1, false, "update_1_file"), (10, false, "update_10_files"), (100, false, "update_100_files"), (1, true, "rename_1_symbol")]
    {
        Samples::take(30, budget, |_| {
            g += 1;
            let delta = make_delta(files, SEED, g, edited, rename);
            let t = timed(|| s.write(&mut |tx| { apply(tx, &delta, g); }).unwrap()).1;
            deltas.push(delta);
            t
        })
        .row(kind, scale, metric);
    }
    value(kind, scale, "size_after_updates", dir_size(&dir) / 1024, "KiB");
    // The measured path must also be the correct one.
    let mut oracle = Mem::load(rows, 1);
    for (i, delta) in deltas.iter().enumerate() {
        apply(&mut oracle, delta, i as u64 + 2);
    }
    let same = digest(&s.snapshot()?.export()?) == digest(&oracle.rows());
    value(kind, scale, "matches_oracle_after_updates", same, "");
    assert!(same);
    Ok(())
}

// ---- child processes ----

fn spawn(args: &[&str]) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}
fn say(s: impl std::fmt::Display) {
    let mut o = std::io::stdout().lock();
    writeln!(o, "{s}").unwrap();
    o.flush().unwrap();
}

/// Publishes generations until killed. `B n` is printed before a write and `P n` after it.
fn child_write(dir: &Path, kind: &str, files: usize, edited: usize, secs: f64) -> Res<()> {
    let mut s = open(kind, dir, Mode::ReadWrite)?;
    let mut times = Samples(Vec::new());
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        let g = s.snapshot()?.generation()? + 1;
        let delta = make_delta(files, SEED, g, edited, g % 3 == 0);
        say(format!("B {g}"));
        times.0.push(timed(|| s.write(&mut |tx| { apply(tx, &delta, g); })).1);
        say(format!("P {g}"));
    }
    say(format!("DONE {} {:.3} {:.3}", times.0.len(), times.at(0.5), times.at(0.95)));
    Ok(())
}

fn rebuilt(files: usize, g: u64) -> Rows {
    let mut facts: Vec<_> = (0..files).map(|i| make_file(i, files, SEED + g, 0)).collect();
    facts.extend(canaries(g));
    resolve_all(&facts)
}
fn child_rebuild(dir: &Path, kind: &str, files: usize) -> Res<()> {
    let mut s = open(kind, dir, Mode::ReadWrite)?;
    let mut g = s.snapshot().and_then(|r| r.generation()).unwrap_or(0);
    let next: Vec<Rows> = (1..=20).map(|i| rebuilt(files, g + i)).collect();
    for rows in next {
        g += 1;
        say(format!("B {g}"));
        s.replace_all(&rows, g)?;
        say(format!("P {g}"));
    }
    Ok(())
}

/// Kill the writer again and again while another process keeps reading. The reader must never see
/// an error, a mixed generation or an empty index.
fn kill_with_reader(root: &Path, kind: &str) -> Res<()> {
    let dir = fresh_dir(root, kind, "kill-reader");
    seed(&dir, kind, "XS")?;
    let d = dir.to_str().unwrap();
    let mut rng = Rng(21);
    let reader = spawn(&["child-read", d, kind, "200", "20"]);
    let start = Instant::now();
    let (mut kills, mut writer_failed) = (0, 0);
    while start.elapsed() < Duration::from_secs(18) {
        let mut c = spawn(&["child-write", d, kind, "200", "10", "600"]);
        let mut line = String::new();
        let mut out = BufReader::new(c.stdout.take().unwrap());
        if out.read_line(&mut line)? == 0 {
            writer_failed += 1;
        }
        std::thread::sleep(Duration::from_micros(rng.below(60_000) as u64));
        c.kill()?;
        c.wait()?;
        kills += 1;
    }
    let out = String::from_utf8(reader.wait_with_output()?.stdout)?;
    let v: Vec<&str> = out.split_whitespace().collect();
    let [n, _, _, errors, mixed, gens] = v[..] else { return Err(format!("{kind}: reader died: {out}").into()) };
    println!("{kind}\tkills_beside_a_reader={kills}\twriter_could_not_start={writer_failed}\treader_queries={n}\terrors={errors}\tmixed={mixed}\tgenerations_seen={gens}");
    Ok(())
}

/// Kill the writer at a random moment, then require the last published generation or the one
/// being written, complete to the last fact.
fn kill(root: &Path, kind: &str, mode: &str, rounds: usize) -> Res<()> {
    let files = files_in("XS");
    let dir = fresh_dir(root, kind, &format!("kill-{mode}"));
    let mut oracle = Mem::load(resolve_all(&make_repo(files, SEED)), 1);
    if mode != "first" {
        open(kind, &dir, Mode::ReadWrite)?.replace_all(&oracle.rows(), 1)?;
    }
    let mut rng = Rng(7);
    let (mut inside, mut kept_old, mut got_new, mut refused, mut none) = (0, 0, 0, 0, 0);
    for round in 0..rounds {
        if mode == "first" {
            fresh_dir(root, kind, "kill-first");
        }
        let d = dir.to_str().unwrap();
        let f = files.to_string();
        let mut c = match mode {
            "update" => spawn(&["child-write", d, kind, &f, "10", "600"]),
            _ => spawn(&["child-rebuild", d, kind, &f]),
        };
        let mut out = BufReader::new(c.stdout.take().unwrap());
        let mut seen = String::new();
        out.read_line(&mut seen)?; // the first write has begun
        let span = if mode == "update" { 40_000 } else { 120_000 };
        std::thread::sleep(Duration::from_micros(rng.below(span) as u64));
        c.kill()?;
        c.wait()?;
        out.read_to_string(&mut seen)?;
        let (mut begun, mut published) = (0u64, 0u64);
        for l in seen.lines() {
            match l.split_once(' ') {
                Some(("B", g)) => begun = g.parse().unwrap_or(begun),
                Some(("P", g)) => published = g.parse().unwrap_or(published),
                _ => {}
            }
        }
        // A reader arrives first. Some stores need a writer to repair the file.
        let read = |m: Mode| -> Res<(u64, String)> {
            let s = open(kind, &dir, m)?;
            let r = s.snapshot()?;
            let g = check_canaries(&*r)?;
            Ok((g, digest(&r.export()?)))
        };
        let got = read(Mode::ReadOnly).or_else(|e| {
            if mode != "first" || published > 0 {
                refused += 1;
                if refused == 1 {
                    eprintln!("{kind} {mode} round {round}: reader refused after the kill: {e}");
                }
            }
            read(Mode::ReadWrite)
        });
        let (g, seen_digest) = match got {
            Ok(x) => x,
            Err(_) if mode == "first" && published == 0 => {
                none += 1;
                inside += 1;
                continue;
            }
            Err(e) => return Err(format!("{kind} {mode} round {round}: unreadable: {e}").into()),
        };
        if begun > published {
            inside += 1;
            if g == begun { got_new += 1 } else { kept_old += 1 }
        }
        if g != begun && published != 0 && g != published {
            return Err(format!("{kind} {mode} round {round}: generation {g}, begun {begun}, published {published}").into());
        }
        let want = if mode == "update" {
            while oracle.generation < g {
                let next = oracle.generation + 1;
                apply(&mut oracle, &make_delta(files, SEED, next, 10, next % 3 == 0), next);
            }
            digest(&oracle.rows())
        } else if g == 1 && mode == "rebuild" {
            digest(&oracle.rows())
        } else {
            digest(&rebuilt(files, g))
        };
        if want != seen_digest {
            return Err(format!("{kind} {mode} round {round}: generation {g} is not complete").into());
        }
    }
    println!(
        "{kind}\t{mode}\trounds={rounds}\tkilled_inside_write={inside}\told_complete={kept_old}\tnew_complete={got_new}\tno_generation_reported={none}\treader_refused_until_writer_opened={refused}\tincomplete=0"
    );
    Ok(())
}

fn child_read(dir: &Path, kind: &str, files: usize, secs: f64) -> Res<()> {
    let keys = query_keys(files, 500);
    let mut s = Some(open(kind, dir, Mode::ReadOnly)?);
    // A CLI opens the index afresh for every query. An MCP server keeps it open.
    let reopen = std::env::var_os("SPIKE_REOPEN").is_some();
    let mut times = Samples(Vec::new());
    let (mut errors, mut mixed) = (0, 0);
    let mut gens = std::collections::BTreeSet::new();
    let end = Instant::now() + Duration::from_secs_f64(secs);
    let mut i = 0;
    while Instant::now() < end {
        i += 1;
        let t = Instant::now();
        if reopen {
            drop(s.take()); // LMDB allows one handle per process
            match open(kind, dir, Mode::ReadOnly) {
                Ok(new) => s = Some(new),
                Err(e) => {
                    errors += 1;
                    if errors == 1 {
                        eprintln!("{kind} reader: {e}");
                    }
                    continue;
                }
            }
        }
        let one = || -> Res<(u64, u64)> {
            let r = s.as_ref().unwrap().snapshot()?;
            let g = r.generation()?;
            let hit = r.syms_for_key(key_id(&keys[i % 500].0))?;
            if let Some(sym) = hit.first() {
                for h in callers(&*r, *sym, 2, 100)?.0 {
                    r.def(h.symbol)?.ok_or("caller has no definition")?;
                }
            }
            Ok((g, check_canaries(&*r).unwrap_or(0)))
        };
        match one() {
            Ok((a, b)) if a == b => {
                gens.insert(a);
            }
            Ok(_) => mixed += 1,
            Err(e) => {
                errors += 1;
                if errors == 1 {
                    eprintln!("{kind} reader: {e}");
                }
            }
        }
        times.0.push(t.elapsed());
    }
    say(format!("{} {:.3} {:.3} {errors} {mixed} {}", times.0.len(), times.at(0.5), times.at(0.95), gens.len()));
    Ok(())
}

/// Readers and one writer, each its own process, on the store left behind by `bench`.
fn concurrent(root: &Path, kind: &str, scale: &str, readers: usize) -> Res<()> {
    let dir = root.join(format!("{kind}-{scale}"));
    let (d, f) = (dir.to_str().unwrap(), files_in(scale).to_string());
    let writer = spawn(&["child-write", d, kind, &f, "10", "6"]);
    std::thread::sleep(Duration::from_millis(500));
    let kids: Vec<_> = (0..readers).map(|_| spawn(&["child-read", d, kind, &f, "5"])).collect();
    let (mut n, mut errors, mut mixed, mut gens) = (0, 0, 0, 0);
    let (mut p50, mut p95) = (Vec::new(), Vec::new());
    for k in kids {
        let out = String::from_utf8(k.wait_with_output()?.stdout)?;
        let v: Vec<f64> = out.split_whitespace().map(|x| x.parse().unwrap()).collect();
        if v.len() != 6 {
            errors += 1;
            continue;
        }
        n += v[0] as usize;
        p50.push(v[1]);
        p95.push(v[2]);
        errors += v[3] as usize;
        mixed += v[4] as usize;
        gens = gens.max(v[5] as usize);
    }
    let w = String::from_utf8(writer.wait_with_output()?.stdout)?;
    let w = w.lines().last().unwrap_or("").to_string();
    p50.sort_by(f64::total_cmp);
    p95.sort_by(f64::total_cmp);
    println!(
        "{kind}\t{scale}\treaders={readers}\tqueries={n}\tmedian_of_reader_p50_ms={:.3}\tworst_reader_p95_ms={:.3}\terrors={errors}\tmixed={mixed}\tgenerations_seen={gens}\twriter[n p50 p95]={}",
        p50.get(p50.len() / 2).unwrap_or(&f64::NAN),
        p95.last().unwrap_or(&f64::NAN),
        w.trim_start_matches("DONE ")
    );
    Ok(())
}

/// Publishes a finished copy of the live SQLite index and reports what that costs.
fn export(root: &Path, scale: &str) -> Res<()> {
    let from = root.join(format!("sqlite-full-{scale}"));
    let to = fresh_dir(root, "export", scale);
    let s = storage_spike::sqlite::Wal::open(&from, Mode::ReadWrite, "FULL")?;
    Samples::take(10, Duration::from_secs(20), |_| {
        fresh_dir(root, "export", scale);
        timed(|| s.export(&to).unwrap()).1
    })
    .row("sqlite-export", scale, "export_generation");
    value("sqlite-export", scale, "export_size", dir_size(&to) / 1024, "KiB");
    Ok(())
}
/// Exports again after every change, as a host would for sandboxes that mount `to` read-only.
fn child_export_loop(from: &Path, to: &Path, files: usize, secs: f64) -> Res<()> {
    let mut s = storage_spike::sqlite::Wal::open(from, Mode::ReadWrite, "FULL")?;
    let end = Instant::now() + Duration::from_secs_f64(secs);
    let mut n = 0;
    while Instant::now() < end {
        let g = s.snapshot()?.generation()? + 1;
        let delta = make_delta(files, SEED, g, 10, false);
        s.write(&mut |tx| { apply(tx, &delta, g); })?;
        s.export(to)?;
        storage_spike::flat::collect(to, g, "db");
        n += 1;
    }
    say(format!("DONE {n} - -"));
    Ok(())
}
fn seed(dir: &Path, kind: &str, scale: &str) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    open(kind, dir, Mode::ReadWrite)?.replace_all(&resolve_all(&make_repo(files_in(scale), SEED)), 1)
}

fn child_hold(dir: &Path, kind: &str) -> Res<()> {
    let s = open(kind, dir, Mode::ReadOnly)?;
    let r = s.snapshot()?;
    let before = (check_canaries(&*r)?, digest(&r.export()?));
    say("HELD");
    std::io::stdin().read_line(&mut String::new())?;
    let after = check_canaries(&*r).and_then(|g| Ok((g, digest(&r.export()?))));
    say(match after {
        Ok(a) if a == before => "SAME".into(),
        Ok(_) => "CHANGED".into(),
        Err(e) => format!("UNREADABLE: {e}"),
    });
    Ok(())
}
/// A reader process keeps one snapshot while the writer publishes 200 generations.
fn held(root: &Path, kind: &str) -> Res<()> {
    let files = files_in("S");
    let dir = fresh_dir(root, kind, "held");
    let mut s = open(kind, &dir, Mode::ReadWrite)?;
    s.replace_all(&resolve_all(&make_repo(files, SEED)), 1)?;
    let start = dir_size(&dir);
    let mut c = spawn(&["child-hold", dir.to_str().unwrap(), kind]);
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line)?;
    let mut failed = 0;
    for g in 2..=201 {
        let delta = make_delta(files, SEED, g, 10, false);
        failed += s.write(&mut |tx| { apply(tx, &delta, g); }).is_err() as u32;
    }
    let during = dir_size(&dir);
    line.clear();
    writeln!(c.stdin.take().unwrap())?;
    out.read_line(&mut line)?;
    c.wait()?;
    for g in 202..=203 {
        let delta = make_delta(files, SEED, g, 10, false);
        s.write(&mut |tx| { apply(tx, &delta, g); })?;
    }
    drop(s);
    println!(
        "{kind}\theld_snapshot={}\tfailed_writes={failed}\tKiB_start={}\tKiB_while_held={}\tKiB_after_release_and_close={}",
        line.trim(),
        start / 1024,
        during / 1024,
        dir_size(&dir) / 1024
    );
    Ok(())
}

fn child_hold_write(dir: &Path, kind: &str) -> Res<()> {
    let mut s = open(kind, dir, Mode::ReadWrite)?;
    s.write(&mut |tx| {
        apply(tx, &make_delta(files_in("XS"), SEED, 2, 1, false), 2);
        say("HELD");
        std::thread::sleep(Duration::from_secs(6));
    })
}
/// A second writer should report contention within a bound (EXP-PLAT-004 "explicit retry").
fn contend(root: &Path, kind: &str) -> Res<()> {
    let dir = fresh_dir(root, kind, "contend");
    let mut s = open(kind, &dir, Mode::ReadWrite)?;
    s.replace_all(&resolve_all(&make_repo(files_in("XS"), SEED)), 1)?;
    let mut c = spawn(&["child-hold-write", dir.to_str().unwrap(), kind]);
    let mut line = String::new();
    BufReader::new(c.stdout.take().unwrap()).read_line(&mut line)?;
    let (read, rt) = timed(|| s.snapshot().and_then(|r| check_canaries(&*r)));
    let (r, t) = timed(|| s.write(&mut |tx| tx.set_generation(99)));
    println!(
        "{kind}\tread_during_write={read:?} in {:.1}ms\tsecond_writer_after_ms={:.0}\tresult={}",
        rt.as_secs_f64() * 1e3,
        t.as_secs_f64() * 1e3,
        r.map_or_else(|e| format!("error: {e}"), |_| "waited, then succeeded".into())
    );
    c.wait()?;
    Ok(())
}

/// A sandboxed agent may be allowed to read the index directory and not to write it.
#[cfg(unix)]
fn readonly(root: &Path, kind: &str) -> Res<()> {
    use std::os::unix::fs::PermissionsExt;
    for leftovers in [false, true] {
        let dir = fresh_dir(root, kind, "readonly");
        let mut s = open(kind, &dir, Mode::ReadWrite)?;
        s.replace_all(&resolve_all(&make_repo(files_in("XS"), SEED)), 1)?;
        // Either the writer closed cleanly, or it is still running.
        let writer = if leftovers { Some(s) } else { drop(s); None };
        let set = |dir_mode: u32, file_mode: u32| -> Res<()> {
            for e in std::fs::read_dir(&dir)? {
                std::fs::set_permissions(e?.path(), PermissionsExt::from_mode(file_mode))?;
            }
            Ok(std::fs::set_permissions(&dir, PermissionsExt::from_mode(dir_mode))?)
        };
        set(0o555, 0o444)?;
        let out = spawn(&["child-read", dir.to_str().unwrap(), kind, "200", "0.2"]).wait_with_output()?;
        let v = String::from_utf8(out.stdout)?;
        let ok = out.status.success() && v.split_whitespace().nth(3) == Some("0");
        println!("{kind}\twriter_running={leftovers}\tread_only_directory_readable={ok}");
        set(0o755, 0o644)?;
        drop(writer);
    }
    Ok(())
}
#[cfg(not(unix))]
fn readonly(_: &Path, kind: &str) -> Res<()> {
    println!("{kind}\tnot implemented on this platform");
    Ok(())
}

/// What it costs to notice uncommitted edits: metadata for every file, and a hash of every file.
fn scan(root: &Path, scale: &str) -> Res<()> {
    let files = files_in(scale);
    let dir = fresh_dir(root, "tree", scale);
    let mut rng = Rng(3);
    let paths: Vec<PathBuf> = (0..files).map(|i| dir.join(path_of(i))).collect();
    for p in &paths {
        std::fs::create_dir_all(p.parent().unwrap())?;
        let body: String = (0..rng.below(400) + 50).map(|n| format!("let value_{n} = {};\n", rng.below(1000))).collect();
        std::fs::write(p, body)?;
    }
    let budget = Duration::from_secs(8);
    Samples::take(30, budget, |_| {
        timed(|| paths.iter().map(|p| p.symlink_metadata().unwrap().len()).sum::<u64>()).1
    })
    .row("worktree", scale, "stat_every_file");
    fn walk(d: &Path) -> usize {
        let entries = std::fs::read_dir(d).unwrap().map(|e| e.unwrap());
        entries
            .map(|e| if e.file_type().unwrap().is_dir() { walk(&e.path()) } else { e.metadata().unwrap().len().min(1) as usize })
            .sum()
    }
    Samples::take(30, budget, |_| {
        let (n, t) = timed(|| walk(&dir));
        assert_eq!(n, files);
        t
    })
    .row("worktree", scale, "walk_and_stat");
    Samples::take(30, budget, |_| {
        timed(|| paths.iter().for_each(|p| assert_ne!(blake3::hash(&std::fs::read(p).unwrap()).as_bytes(), &[0; 32]))).1
    })
    .row("worktree", scale, "read_and_hash_every_file");
    Ok(())
}

/// Can a file be renamed over, or deleted, while something holds it? (EXP-PLAT-004)
fn replace(root: &Path) -> Res<()> {
    use storage_spike::store::open as open_store;
    let show = |r: std::io::Result<()>| r.map_or_else(|e| format!("refused ({e})"), |_| "allowed".into());
    for holder in ["nothing", "std::fs::File", "mmap", "sqlite", "redb", "lmdb"] {
        for op in ["rename_over", "delete"] {
            let dir = fresh_dir(root, "replace", "probe");
            let (new, mut target) = (dir.join("new"), dir.join("target"));
            std::fs::write(&new, vec![b'n'; 8192])?;
            std::fs::write(&target, vec![b'o'; 8192])?;
            let mut file = None;
            let mut map = None;
            let mut store = None;
            match holder {
                "nothing" => {}
                "std::fs::File" => file = Some(std::fs::File::open(&target)?),
                "mmap" => map = Some(unsafe { memmap2::Mmap::map(&std::fs::File::open(&target)?)? }),
                kind => {
                    let kind = if kind == "sqlite" { "sqlite-full" } else { kind };
                    let mut s = open_store(kind, &dir, Mode::ReadWrite)?;
                    s.replace_all(&resolve_all(&make_repo(5, SEED)), 1)?;
                    store = Some(s);
                    target = dir.join(match holder { "sqlite" => "index.db", "redb" => "index.redb", _ => "data.mdb" });
                }
            }
            let r = if op == "delete" { std::fs::remove_file(&target) } else { std::fs::rename(&new, &target) };
            let mut still_old = String::from("-");
            if let Some(f) = &mut file {
                let mut b = [0];
                f.read_exact(&mut b)?;
                still_old = (b[0] == b'o').to_string();
            }
            if let Some(m) = &map {
                still_old = (m[0] == b'o').to_string();
            }
            println!("{holder}\t{op}\t{}\tholder_still_sees_old_bytes={still_old}", show(r));
            drop(store);
        }
    }
    Ok(())
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let kinds = |k: &str| -> Vec<String> {
        KINDS.iter().filter(|x| k == "all" || k == **x).map(|x| x.to_string()).collect()
    };
    let each = |k: &str, f: &dyn Fn(&str) -> Res<()>| kinds(k).iter().try_for_each(|k| f(k));
    match a[..] {
        ["bench", root, k, scale] => each(k, &|k| bench(Path::new(root), k, scale)),
        ["kill", root, k, mode, n] => each(k, &|k| kill(Path::new(root), k, mode, n.parse()?)),
        ["kill-with-reader", root, k] => each(k, &|k| kill_with_reader(Path::new(root), k)),
        ["concurrent", root, k, scale, n] => each(k, &|k| concurrent(Path::new(root), k, scale, n.parse()?)),
        ["held", root, k] => each(k, &|k| held(Path::new(root), k)),
        ["contend", root, k] => each(k, &|k| contend(Path::new(root), k)),
        ["readonly", root, k] => each(k, &|k| readonly(Path::new(root), k)),
        ["replace", root] => replace(Path::new(root)),
        ["scan", root, scale] => scan(Path::new(root), scale),
        ["export", root, scale] => export(Path::new(root), scale),
        ["seed", dir, k, scale] => seed(Path::new(dir), k, scale),
        ["child-export-loop", from, to, f, s] => child_export_loop(Path::new(from), Path::new(to), f.parse()?, s.parse()?),
        ["child-write", d, k, f, e, s] => child_write(Path::new(d), k, f.parse()?, e.parse()?, s.parse()?),
        ["child-rebuild", d, k, f] => child_rebuild(Path::new(d), k, f.parse()?),
        ["child-read", d, k, f, s] => child_read(Path::new(d), k, f.parse()?, s.parse()?),
        ["child-hold", d, k] => child_hold(Path::new(d), k),
        ["child-hold-write", d, k] => child_hold_write(Path::new(d), k),
        _ => Err("usage: bench|kill|kill-with-reader|concurrent|held|contend|readonly|replace|scan, see README.md".into()),
    }
}
