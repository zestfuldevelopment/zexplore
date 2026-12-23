//! Measurements and crash checks. See README.md for the commands.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use storage_spike::{model::*, store::*};

mod real;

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
        println!(
            "{store}\t{scale}\t{metric}\t{}\t{p50:.3}\t{p95:.3}\t{max:.3}\tms",
            self.0.len()
        );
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
    Samples::take(
        3,
        Duration::from_secs(if scale == "L" { 0 } else { 20 }),
        |_| {
            dir = fresh_dir(root, kind, scale);
            timed(|| {
                open(kind, &dir, Mode::ReadWrite)
                    .unwrap()
                    .replace_all(&rows, 1)
                    .unwrap()
            })
            .1
        },
    )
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
    for (edited, rename, metric) in [
        (1, false, "update_1_file"),
        (10, false, "update_10_files"),
        (100, false, "update_100_files"),
        (1, true, "rename_1_symbol"),
    ] {
        Samples::take(30, budget, |_| {
            g += 1;
            let delta = make_delta(files, SEED, g, edited, rename);
            let t = timed(|| {
                s.write(&mut |tx| {
                    apply(tx, &delta, g);
                })
                .unwrap()
            })
            .1;
            deltas.push(delta);
            t
        })
        .row(kind, scale, metric);
    }
    value(
        kind,
        scale,
        "size_after_updates",
        dir_size(&dir) / 1024,
        "KiB",
    );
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
        let (result, t) = timed(|| {
            s.write(&mut |tx| {
                apply(tx, &delta, g);
            })
        });
        result?;
        if s.snapshot()?.generation()? < g {
            return Err(format!("generation {g} was committed and is not visible").into());
        }
        times.0.push(t);
        say(format!("P {g}"));
    }
    say(format!(
        "DONE {} {:.3} {:.3}",
        times.0.len(),
        times.at(0.5),
        times.at(0.95)
    ));
    Ok(())
}

fn rebuilt(files: usize, g: u64) -> Rows {
    let mut facts: Vec<_> = (0..files)
        .map(|i| make_file(i, files, SEED + g, 0))
        .collect();
    facts.extend(canaries(g));
    resolve_all(&facts)
}
/// Rebuilds until it is killed. The first rebuilds are prepared, so that most of the time goes into
/// writing. A fast machine can use them up before the kill, so more are made as needed.
fn child_rebuild(dir: &Path, kind: &str, files: usize) -> Res<()> {
    let mut s = open(kind, dir, Mode::ReadWrite)?;
    let start = match s.snapshot().and_then(|r| r.generation()) {
        Err(e) if e.is::<Unpublished>() => 0,
        g => g?,
    };
    let prepared: Vec<Rows> = (1..=30).map(|i| rebuilt(files, start + i)).collect();
    let more = (start + 31..start + 100_000).map(|g| rebuilt(files, g));
    for (g, rows) in (start + 1..).zip(prepared.into_iter().chain(more)) {
        say(format!("B {g}"));
        s.replace_all(&rows, g)?;
        say(format!("P {g}"));
    }
    Ok(())
}

/// What a killed writer said: the last generation it announced as published, and the one it had
/// begun and not finished. `committed` is the generation the store held when it started.
struct Said {
    published: u64,
    in_flight: Option<u64>,
}
fn said(lines: &str, committed: u64) -> Res<Said> {
    let mut s = Said {
        published: committed,
        in_flight: None,
    };
    // A kill can cut the last line short, so only complete lines count.
    for l in lines
        .split_inclusive('\n')
        .filter_map(|l| l.strip_suffix('\n'))
    {
        let (what, g) = l.split_once(' ').ok_or("unexpected writer output")?;
        let g: u64 = g.parse()?;
        match what {
            "B" if g == s.published + 1 && s.in_flight.is_none() => s.in_flight = Some(g),
            "P" if s.in_flight == Some(g) => {
                s = Said {
                    published: g,
                    in_flight: None,
                }
            }
            _ => return Err(format!("writer said {l:?} after generation {}", s.published).into()),
        }
    }
    Ok(s)
}
/// Starts a writer, waits until it has begun a write, kills it after `delay` and returns its output.
fn kill_after(args: &[&str], delay: Duration) -> Res<String> {
    let mut c = spawn(args);
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut lines = String::new();
    if out.read_line(&mut lines)? == 0 || !lines.starts_with("B ") {
        return Err(format!("the writer never began: {lines:?}, {:?}", c.wait()?).into());
    }
    std::thread::sleep(delay);
    if let Some(status) = c.try_wait()? {
        return Err(format!("the writer ended by itself: {status}").into());
    }
    c.kill()?;
    c.wait()?;
    out.read_to_string(&mut lines)?;
    Ok(lines)
}
/// The longest delay before a kill, in microseconds: `least`, or twice the slowest of three first
/// writes. Some stores take over 60 ms to commit on a slow disk. A shorter delay would then kill
/// every writer before its commit and test nothing after it.
fn kill_span(least: usize, args: impl Fn() -> Res<Vec<String>>) -> Res<usize> {
    let mut span = least;
    for _ in 0..3 {
        let args = args()?;
        let mut c = spawn(&args.iter().map(String::as_str).collect::<Vec<_>>());
        let mut out = BufReader::new(c.stdout.take().unwrap()).lines();
        let begun = out.next().ok_or("the writer never began")??;
        let start = Instant::now();
        let done = out.next().ok_or("the first write never finished")??;
        let took = start.elapsed().as_micros() as usize;
        c.kill()?;
        c.wait()?;
        if !begun.starts_with("B ") || !done.starts_with("P ") {
            return Err(format!("unexpected writer output: {begun:?}, {done:?}").into());
        }
        span = span.max(2 * took);
    }
    Ok(span)
}
/// Moves the oracle to generation `g` by the same edits that `child-write` makes.
fn advance(oracle: &mut Mem, files: usize, g: u64) {
    while oracle.generation < g {
        let next = oracle.generation + 1;
        apply(
            oracle,
            &make_delta(files, SEED, next, 10, next % 3 == 0),
            next,
        );
    }
}
fn read_all(kind: &str, dir: &Path, mode: Mode) -> Res<(u64, String)> {
    let s = open(kind, dir, mode)?;
    let r = s.snapshot()?;
    let g = check_canaries(&*r)?;
    Ok((g, digest(&r.export()?)))
}

/// LMDB readers on Windows can crash when a writer grows the file: a read-only open maps only the
/// size the file has at that moment (`mdb_env_map` in `mdb.c`). Only an access violation there is
/// that known failure. Every other way for a reader to die is unexpected.
fn known_reader_crash(kind: &str, status: std::process::ExitStatus) -> bool {
    cfg!(windows) && kind == "lmdb" && status.code() == Some(0xC000_0005_u32 as i32)
}

/// Kill the writer again and again while another process keeps reading. The reader checks two
/// canaries and one sampled caller query per snapshot, not every row. After the last kill every
/// row is compared with the oracle.
fn kill_with_reader(root: &Path, kind: &str) -> Res<()> {
    let files = files_in("XS");
    let dir = fresh_dir(root, kind, "kill-reader");
    seed(&dir, kind, "XS")?;
    let d = dir.to_str().unwrap();
    let span = kill_span(60_000, || {
        let dir = fresh_dir(root, kind, "kill-reader-timing");
        seed(&dir, kind, "XS")?;
        let args = [
            "child-write",
            dir.to_str().unwrap(),
            kind,
            "200",
            "10",
            "600",
        ];
        Ok(args.map(String::from).to_vec())
    })?;
    let mut rng = Rng(21);
    // The reader must be open before the first kill. redb refuses readers that arrive after one.
    let mut reader = Command::new(std::env::current_exe()?)
        .args(["child-read", d, kind, "200", "20"])
        .env("SPIKE_SAY_READY", "1")
        .stdout(Stdio::piped())
        .spawn()?;
    let mut reader_out = BufReader::new(reader.stdout.take().unwrap());
    let mut text = String::new();
    reader_out.read_line(&mut text)?;
    if text != "READY\n" {
        return Err(format!("{kind}: the reader could not open the index: {text:?}").into());
    }
    let start = Instant::now();
    let (mut kills, mut inside, mut last) = (
        0,
        0,
        Said {
            published: 1,
            in_flight: None,
        },
    );
    while start.elapsed() < Duration::from_secs(18) {
        let lines = kill_after(
            &["child-write", d, kind, "200", "10", "600"],
            Duration::from_micros(rng.below(span) as u64),
        )?;
        // The writer names its first generation from what it found, which must be one we expect.
        let first: u64 = lines
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("B "))
            .ok_or("no first write")?
            .parse()?;
        let found = first - 1;
        if found != last.published && Some(found) != last.in_flight {
            return Err(format!(
                "{kind}: writer found generation {found}, expected {} or {:?}",
                last.published, last.in_flight
            )
            .into());
        }
        last = said(&lines, found)?;
        inside += last.in_flight.is_some() as u32;
        kills += 1;
    }
    text.clear();
    reader_out.read_to_string(&mut text)?;
    let reader_status = reader.wait()?;
    let crashed = known_reader_crash(kind, reader_status);
    if crashed {
        text = "crashed - - crashed crashed crashed".into();
    }
    let v: Vec<&str> = text.split_whitespace().collect();
    let [n, _, _, errors, mixed, gens] = v[..] else {
        return Err(format!("{kind}: reader died: {reader_status}: {text:?}").into());
    };
    let (g, seen) = read_all(kind, &dir, Mode::ReadWrite)?;
    let mut oracle = Mem::load(resolve_all(&make_repo(files, SEED)), 1);
    advance(&mut oracle, files, g);
    let complete =
        seen == digest(&oracle.rows()) && (g == last.published || Some(g) == last.in_flight);
    println!(
        "{kind}\tlongest_delay_ms={}\tkills_beside_a_reader={kills}\tinside_write={inside}\treader_queries={n}\terrors={errors}\tmixed={mixed}\tgenerations_seen={gens}\tfinal_generation={g}\tfinal_rows_match_oracle={complete}",
        span / 1000
    );
    let reader_ok = reader_status.success()
        && errors == "0"
        && mixed == "0"
        && gens.parse::<u32>().is_ok_and(|n| n >= 10);
    if !(reader_ok || crashed) || inside == 0 || !complete {
        return Err(format!("{kind}: unexpected outcome beside a live reader").into());
    }
    Ok(())
}

/// Kill the writer at a random moment. Afterwards the store must hold the last published
/// generation or the one in flight, equal to the oracle in every row. On a first build it may
/// also hold nothing, if the store positively says so.
fn kill(root: &Path, kind: &str, mode: &str, rounds: usize) -> Res<()> {
    let files = files_in("XS");
    let dir = fresh_dir(root, kind, &format!("kill-{mode}"));
    let mut oracle = Mem::load(resolve_all(&make_repo(files, SEED)), 1);
    let first = mode == "first";
    if !first {
        open(kind, &dir, Mode::ReadWrite)?.replace_all(&oracle.rows(), 1)?;
    }
    let mut committed = if first { 0 } else { 1 };
    let writer = |dir: &Path| {
        let (d, f) = (dir.to_str().unwrap(), files.to_string());
        let args = match mode {
            "update" => vec!["child-write", d, kind, &f, "10", "600"],
            _ => vec!["child-rebuild", d, kind, &f],
        };
        args.into_iter().map(String::from).collect::<Vec<_>>()
    };
    let span = kill_span(if mode == "update" { 40_000 } else { 120_000 }, || {
        let dir = fresh_dir(root, kind, &format!("kill-{mode}-timing"));
        if !first {
            seed(&dir, kind, "XS")?;
        }
        Ok(writer(&dir))
    })?;
    let mut after_commit = 0;
    let mut rng = Rng(7);
    let (mut inside, mut kept_old, mut got_new, mut repaired, mut none) = (0, 0, 0, 0, 0);
    for round in 0..rounds {
        let fail =
            |why: String| -> Res<()> { Err(format!("{kind} {mode} round {round}: {why}").into()) };
        if first {
            fresh_dir(root, kind, "kill-first");
            committed = 0;
        }
        let args = writer(&dir);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let lines = kill_after(&args, Duration::from_micros(rng.below(span) as u64))?;
        let said = said(&lines, committed)?;
        after_commit += (said.published > committed) as u32;
        // A reader arrives first. Only a store that asks for a repair gets a writer. Any other
        // refusal, and any damage, fails the check.
        let got = read_all(kind, &dir, Mode::ReadOnly).or_else(|e| {
            if !e.is::<NeedsWriter>() {
                return Err(e);
            }
            repaired += 1;
            read_all(kind, &dir, Mode::ReadWrite)
        });
        inside += said.in_flight.is_some() as u32;
        let (g, seen) = match got {
            Ok(x) => x,
            Err(e) if e.is::<Unpublished>() && said.published == 0 => {
                none += 1;
                continue;
            }
            Err(e) => return fail(format!("unreadable: {e}")),
        };
        if said.in_flight == Some(g) {
            got_new += 1;
        } else if g == said.published {
            kept_old += said.in_flight.is_some() as u32;
        } else {
            return fail(format!(
                "generation {g}, published {}, in flight {:?}",
                said.published, said.in_flight
            ));
        }
        let want = if mode == "update" {
            advance(&mut oracle, files, g);
            digest(&oracle.rows())
        } else if g == 1 && !first {
            digest(&oracle.rows())
        } else {
            digest(&rebuilt(files, g))
        };
        if want != seen {
            return fail(format!("generation {g} is not complete"));
        }
        committed = g;
    }
    println!(
        "{kind}\t{mode}\trounds={rounds}\tkilled_inside_write={inside}\told_complete={kept_old}\tnew_complete={got_new}\tunpublished_confirmed={none}\tneeded_a_writer_to_repair={repaired}\tkilled_after_a_commit={after_commit}\tlongest_delay_ms={}",
        span / 1000
    );
    if inside == 0 || after_commit == 0 || inside != kept_old + got_new + none {
        return Err(format!(
            "{kind} {mode}: no kill landed inside a write or after a commit, or the counts disagree"
        )
        .into());
    }
    Ok(())
}

fn child_read(dir: &Path, kind: &str, files: usize, secs: f64) -> Res<()> {
    let keys = query_keys(files, 500);
    let mut s = Some(open(kind, dir, Mode::ReadOnly)?);
    if std::env::var_os("SPIKE_SAY_READY").is_some() {
        s.as_ref().unwrap().snapshot()?;
        say("READY");
    }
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
            Ok((g, check_canaries(&*r)?))
        };
        match one() {
            Ok((a, b)) if a == b => {
                gens.insert(a);
            }
            Ok(_) => mixed += 1,
            Err(e) if e.is::<Mixed>() => mixed += 1,
            Err(e) => {
                errors += 1;
                if errors == 1 {
                    eprintln!("{kind} reader: {e}");
                }
            }
        }
        times.0.push(t.elapsed());
    }
    say(format!(
        "{} {:.3} {:.3} {errors} {mixed} {}",
        times.0.len(),
        times.at(0.5),
        times.at(0.95),
        gens.len()
    ));
    Ok(())
}

/// Readers and one writer, each its own process, on the store left behind by `bench`.
fn concurrent(root: &Path, kind: &str, scale: &str, readers: usize) -> Res<()> {
    let dir = root.join(format!("{kind}-{scale}"));
    let (d, f) = (dir.to_str().unwrap(), files_in(scale).to_string());
    let size_before = dir_size(&dir) / 1024;
    let writer = spawn(&["child-write", d, kind, &f, "10", "6"]);
    std::thread::sleep(Duration::from_millis(500));
    let kids: Vec<_> = (0..readers)
        .map(|_| spawn(&["child-read", d, kind, &f, "5"]))
        .collect();
    let (mut n, mut errors, mut mixed, mut gens, mut crashes) = (0, 0, 0, 0, 0);
    let (mut p50, mut p95) = (Vec::new(), Vec::new());
    for k in kids {
        let out = k.wait_with_output()?;
        crashes += known_reader_crash(kind, out.status) as usize;
        if !out.status.success() {
            eprintln!("{kind}: a reader ended with {}", out.status);
        }
        let out = String::from_utf8(out.stdout)?;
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
    let out = writer.wait_with_output()?;
    let writer_ok = out.status.success();
    let w = String::from_utf8(out.stdout)?;
    let w = w.lines().last().unwrap_or("").to_string();
    p50.sort_by(f64::total_cmp);
    p95.sort_by(f64::total_cmp);
    println!(
        "{kind}\t{scale}\treaders={readers}\tqueries={n}\tmedian_of_reader_p50_ms={:.3}\tworst_reader_p95_ms={:.3}\terrors={errors}\tmixed={mixed}\tgenerations_seen={gens}\twriter[n p50 p95]={}\treaders_crashed={crashes}\tKiB_before={size_before}\tKiB_after={}",
        p50.get(p50.len() / 2).unwrap_or(&f64::NAN),
        p95.last().unwrap_or(&f64::NAN),
        w.trim_start_matches("DONE "),
        dir_size(&dir) / 1024
    );
    // A crashed reader has no result line, so it is also counted once in `errors`.
    if errors + mixed > crashes
        || (gens < 2 && crashes < readers)
        || p50.len() + crashes != readers
        || !writer_ok
        || !w.starts_with("DONE ")
    {
        return Err(format!("{kind}: unexpected outcome with {readers} readers").into());
    }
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
    value(
        "sqlite-export",
        scale,
        "export_size",
        dir_size(&to) / 1024,
        "KiB",
    );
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
        s.write(&mut |tx| {
            apply(tx, &delta, g);
        })?;
        s.export(to)?;
        storage_spike::flat::collect(to, g, "db");
        n += 1;
    }
    say(format!("DONE {n} - -"));
    Ok(())
}
fn seed(dir: &Path, kind: &str, scale: &str) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    open(kind, dir, Mode::ReadWrite)?
        .replace_all(&resolve_all(&make_repo(files_in(scale), SEED)), 1)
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
    assert_eq!(line, "HELD\n");
    for g in 2..=201 {
        let delta = make_delta(files, SEED, g, 10, false);
        failed += s
            .write(&mut |tx| {
                apply(tx, &delta, g);
            })
            .is_err() as u32;
    }
    let during = dir_size(&dir);
    line.clear();
    writeln!(c.stdin.take().unwrap())?;
    out.read_line(&mut line)?;
    c.wait()?;
    for g in 202..=203 {
        let delta = make_delta(files, SEED, g, 10, false);
        s.write(&mut |tx| {
            apply(tx, &delta, g);
        })?;
    }
    drop(s);
    println!(
        "{kind}\theld_snapshot={}\tfailed_writes={failed}\tKiB_start={}\tKiB_while_held={}\tKiB_after_release_and_close={}",
        line.trim(),
        start / 1024,
        during / 1024,
        dir_size(&dir) / 1024
    );
    if line.trim() != "SAME" || failed > 0 {
        return Err(format!("{kind}: the held snapshot changed or writes failed").into());
    }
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
/// A second writer that already has the index open should report contention within a bound
/// (EXP-PLAT-004 "explicit retry"). LMDB does not, and that is the recorded expectation.
fn contend(root: &Path, kind: &str) -> Res<()> {
    let dir = fresh_dir(root, kind, "contend");
    let mut s = open(kind, &dir, Mode::ReadWrite)?;
    s.replace_all(&resolve_all(&make_repo(files_in("XS"), SEED)), 1)?;
    let mut c = spawn(&["child-hold-write", dir.to_str().unwrap(), kind]);
    let mut line = String::new();
    BufReader::new(c.stdout.take().unwrap()).read_line(&mut line)?;
    let (read, rt) = timed(|| s.snapshot().and_then(|r| check_canaries(&*r)));
    let (r, t) = timed(|| s.write(&mut |tx| tx.set_generation(99)));
    let bounded = r.is_err() && t < Duration::from_secs(4);
    let read_ok = matches!(read, Ok(1));
    println!(
        "{kind}\tread_during_write={read:?} in {:.1}ms\tsecond_writer_after_ms={:.0}\tresult={}",
        rt.as_secs_f64() * 1e3,
        t.as_secs_f64() * 1e3,
        r.map_or_else(
            |e| format!("error: {e}"),
            |_| "waited, then succeeded".into()
        )
    );
    if !read_ok || bounded == (kind == "lmdb") || !c.wait()?.success() {
        return Err(format!("{kind}: unexpected outcome under contention").into());
    }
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
        let writer = if leftovers {
            Some(s)
        } else {
            drop(s);
            None
        };
        let set = |dir_mode: u32, file_mode: u32| -> Res<()> {
            for e in std::fs::read_dir(&dir)? {
                std::fs::set_permissions(e?.path(), PermissionsExt::from_mode(file_mode))?;
            }
            Ok(std::fs::set_permissions(
                &dir,
                PermissionsExt::from_mode(dir_mode),
            )?)
        };
        set(0o555, 0o444)?;
        let out =
            spawn(&["child-read", dir.to_str().unwrap(), kind, "200", "0.2"]).wait_with_output()?;
        let v = String::from_utf8(out.stdout)?;
        let v: Vec<&str> = v.split_whitespace().collect();
        let ok = out.status.success() && v.len() == 6 && v[0] != "0" && v[3] == "0" && v[4] == "0";
        println!("{kind}\twriter_running={leftovers}\tread_only_directory_readable={ok}");
        set(0o755, 0o644)?;
        drop(writer);
        // LMDB must write to its lock file. The others are expected to work.
        if ok == (kind == "lmdb") {
            return Err(format!("{kind}: unexpected outcome in a read-only directory").into());
        }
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
        let body: String = (0..rng.below(400) + 50)
            .map(|n| format!("let value_{n} = {};\n", rng.below(1000)))
            .collect();
        std::fs::write(p, body)?;
    }
    let budget = Duration::from_secs(8);
    Samples::take(30, budget, |_| {
        timed(|| {
            paths
                .iter()
                .map(|p| p.symlink_metadata().unwrap().len())
                .sum::<u64>()
        })
        .1
    })
    .row("worktree", scale, "stat_every_file");
    fn walk(d: &Path) -> usize {
        let entries = std::fs::read_dir(d).unwrap().map(|e| e.unwrap());
        entries
            .map(|e| {
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path())
                } else {
                    e.metadata().unwrap().len().min(1) as usize
                }
            })
            .sum()
    }
    Samples::take(30, budget, |_| {
        let (n, t) = timed(|| walk(&dir));
        assert_eq!(n, files);
        t
    })
    .row("worktree", scale, "walk_and_stat");
    Samples::take(30, budget, |_| {
        timed(|| {
            paths.iter().for_each(|p| {
                assert_ne!(
                    blake3::hash(&std::fs::read(p).unwrap()).as_bytes(),
                    &[0; 32]
                )
            })
        })
        .1
    })
    .row("worktree", scale, "read_and_hash_every_file");
    Ok(())
}

/// Can a file be renamed over, or deleted, while something holds it? (EXP-PLAT-004)
fn replace(root: &Path) -> Res<()> {
    use storage_spike::store::open as open_store;
    let show =
        |r: std::io::Result<()>| r.map_or_else(|e| format!("refused ({e})"), |_| "allowed".into());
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
                "mmap" => {
                    map = Some(unsafe { memmap2::Mmap::map(&std::fs::File::open(&target)?)? })
                }
                kind => {
                    let kind = if kind == "sqlite" {
                        "sqlite-full"
                    } else {
                        kind
                    };
                    let mut s = open_store(kind, &dir, Mode::ReadWrite)?;
                    s.replace_all(&resolve_all(&make_repo(5, SEED)), 1)?;
                    store = Some(s);
                    target = dir.join(match holder {
                        "sqlite" => "index.db",
                        "redb" => "index.redb",
                        _ => "data.mdb",
                    });
                }
            }
            let r = if op == "delete" {
                std::fs::remove_file(&target)
            } else {
                std::fs::rename(&new, &target)
            };
            let mut still_old = String::from("-");
            if let Some(f) = &mut file {
                let mut b = [0];
                f.read_exact(&mut b)?;
                still_old = (b[0] == b'o').to_string();
            }
            if let Some(m) = &map {
                still_old = (m[0] == b'o').to_string();
            }
            println!(
                "{holder}\t{op}\t{}\tholder_still_sees_old_bytes={still_old}",
                show(r)
            );
            drop(store);
        }
    }
    Ok(())
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let kinds = |k: &str| -> Vec<String> {
        KINDS
            .iter()
            .filter(|x| k == "all" || k == **x)
            .map(|x| x.to_string())
            .collect()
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
        ["real", root, id, repo, rows] => real::run(Path::new(root), id, Path::new(repo), Path::new(rows)),
        ["scan", root, scale] => scan(Path::new(root), scale),
        ["export", root, scale] => export(Path::new(root), scale),
        ["seed", dir, k, scale] => seed(Path::new(dir), k, scale),
        ["child-export-loop", from, to, f, s] => child_export_loop(Path::new(from), Path::new(to), f.parse()?, s.parse()?),
        ["child-write", d, k, f, e, s] => child_write(Path::new(d), k, f.parse()?, e.parse()?, s.parse()?),
        ["child-rebuild", d, k, f] => child_rebuild(Path::new(d), k, f.parse()?),
        ["child-read", d, k, f, s] => child_read(Path::new(d), k, f.parse()?, s.parse()?),
        ["child-hold", d, k] => child_hold(Path::new(d), k),
        ["child-hold-write", d, k] => child_hold_write(Path::new(d), k),
        _ => Err("usage: bench|kill|kill-with-reader|concurrent|held|contend|readonly|replace|scan|real, see README.md".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::said;

    #[test]
    fn writer_output_is_not_taken_on_trust() {
        let ok = |lines, committed| {
            said(lines, committed)
                .map(|s| (s.published, s.in_flight))
                .ok()
        };
        assert_eq!(ok("B 2\nP 2\nB 3\n", 1), Some((2, Some(3))));
        assert_eq!(
            ok("B 2\nP", 1),
            Some((1, Some(2))),
            "a line cut short by the kill"
        );
        assert_eq!(ok("P 2\n", 1), None, "published without beginning");
        assert_eq!(ok("B 3\n", 1), None, "skipped a generation");
        assert_eq!(ok("B 2\nB 3\n", 1), None, "began twice");
    }
}
