//! Does a lock file make it safe to remove an index that other processes keep opening? (ZEXP-47)
//!
//! `removal-race <work dir> [seconds per case]` checks the lock itself, shows the fault with a
//! paused opener, then runs eight cases one after another: without and with the lock, removing the main file first or `-wal` first, and
//! rebuilding at once or after a gap. In each case three processes keep opening an index while a
//! fourth removes it and puts it back under the same name.
//!
//! The index holds generation 2 only in its `-wal` file, as after a killed writer. An answer of 1
//! is therefore an older generation, given without any error.
use rusqlite::{Connection, OpenFlags};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};
use storage_spike::{model::Rng, store::Res};

const OPENERS: usize = 3;
/// Widens the window between two deletions. A real cleanup would not wait.
const PAUSE: Duration = Duration::from_micros(500);
/// Long enough for openers of the removed index to finish before the next one appears.
const GAP_MS: &str = "60";
type Counts = BTreeMap<String, u64>;

fn part(dir: &Path, suffix: &str) -> PathBuf {
    dir.join(format!("index.db{suffix}"))
}
fn lock_file(dir: &Path) -> std::io::Result<File> {
    File::open(dir.join("index.lock"))
}
fn add(counts: &mut Counts, what: impl Into<String>) {
    *counts.entry(what.into()).or_default() += 1;
}
fn child(args: &[&str]) -> Res<Child> {
    Ok(Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?)
}

/// The main file with generation 1 and a `-wal` file with generation 2.
fn template(dir: &Path) -> Res<()> {
    let db = Connection::open(dir.join("live.db"))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
         CREATE TABLE t(generation INTEGER); INSERT INTO t VALUES(1);
         PRAGMA wal_checkpoint(TRUNCATE); UPDATE t SET generation=2;",
    )?;
    // Closing the connection would move generation 2 into the main file, so copy first.
    std::fs::copy(dir.join("live.db"), dir.join("template.db"))?;
    std::fs::copy(dir.join("live.db-wal"), dir.join("template.db-wal"))?;
    Ok(())
}

/// The main file appears last, so an index that exists is complete.
fn place(dir: &Path) -> Res<()> {
    for suffix in ["-wal", ""] {
        let new = dir.join(format!("new{suffix}"));
        std::fs::copy(dir.join(format!("template.db{suffix}")), &new)?;
        std::fs::rename(&new, part(dir, suffix))?;
    }
    Ok(())
}

fn read_generation(dir: &Path) -> rusqlite::Result<(i64, bool)> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE; // without CREATE
    let db = Connection::open_with_flags(part(dir, ""), flags)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let generation = db.query_row("SELECT generation FROM t", [], |r| r.get(0))?;
    let still_there = part(dir, "").exists();
    db.close().map_err(|(_, e)| e)?;
    Ok((generation, still_there))
}

fn opener(dir: &Path, locked: bool, seed: u64, end: Instant) -> Res<Counts> {
    let (mut counts, mut rng) = (Counts::new(), Rng(seed));
    while Instant::now() < end {
        sleep(Duration::from_secs_f64(rng.unit() * 0.02));
        let lock = lock_file(dir)?;
        if locked {
            lock.lock_shared()?;
        }
        // Look only now: a cleanup may have removed the index while this process waited.
        if !part(dir, "").exists() {
            add(&mut counts, "no index");
            continue;
        }
        match read_generation(dir) {
            Ok((generation, still_there)) => {
                add(&mut counts, if generation == 2 { "right" } else { "older" });
                if !still_there {
                    add(&mut counts, "removed while open");
                }
            }
            Err(e) => {
                add(&mut counts, "errors");
                add(&mut counts, format!("error: {e}"));
            }
        }
    }
    Ok(counts)
}

/// Removes the files in order and stops at the first one the system refuses to delete.
fn remove(dir: &Path, order: [&str; 3]) -> bool {
    for suffix in order {
        match std::fs::remove_file(part(dir, suffix)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return false,
            _ => sleep(PAUSE),
        }
    }
    true
}

fn cleaner(
    dir: &Path,
    locked: bool,
    order: [&str; 3],
    rebuild_after: Duration,
    end: Instant,
) -> Res<Counts> {
    let (mut counts, mut rng) = (Counts::new(), Rng(9));
    while Instant::now() < end {
        let lock = lock_file(dir)?;
        if locked {
            lock.lock_shared()?; // as any version that builds an index
        }
        place(dir)?;
        drop(lock);
        sleep(Duration::from_secs_f64(rng.unit() * 0.01));
        loop {
            let lock = lock_file(dir)?;
            let free = match locked.then(|| lock.try_lock()) {
                Some(Err(TryLockError::WouldBlock)) => false,
                Some(Err(TryLockError::Error(e))) => return Err(e.into()),
                _ => true,
            };
            if !free {
                add(&mut counts, "kept, in use");
            } else if remove(dir, order) {
                add(&mut counts, "removals");
                // An opener without the lock can put companions back.
                for suffix in ["-wal", "-shm"] {
                    if part(dir, suffix).exists() {
                        add(&mut counts, "companions left");
                    }
                }
                break;
            } else {
                add(&mut counts, "deletion refused");
            }
            drop(lock);
            sleep(Duration::from_micros(300));
        }
        // Without the lock an opener may still hold or recreate these. Start the next round clean.
        sleep(rebuild_after);
        while !locked && !remove(dir, ["", "-wal", "-shm"]) {
            sleep(Duration::from_millis(1));
        }
    }
    Ok(counts)
}

fn finish(c: Child) -> Res<Counts> {
    let out = c.wait_with_output()?;
    if !out.status.success() {
        return Err(format!("a process of the test failed: {}", out.status).into());
    }
    let text = String::from_utf8(out.stdout)?;
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(n, what)| (what.to_string(), n.parse().unwrap()))
        .collect())
}

fn case(root: &Path, mode: &str, first: &str, gap: &str, secs: &str) -> Res<Counts> {
    let dir = root.join(format!("{mode}-{first}-{gap}"));
    std::fs::create_dir(&dir)?;
    template(&dir)?;
    File::create(dir.join("index.lock"))?;
    let d = dir.to_str().ok_or("work directory is not UTF-8")?;
    let mut children = vec![child(&["clean", d, mode, first, gap, secs])?];
    for seed in 1..=OPENERS {
        children.push(child(&["open", d, mode, &seed.to_string(), secs])?);
    }
    let mut total = Counts::new();
    for c in children {
        for (what, n) in finish(c)? {
            *total.entry(what).or_default() += n;
        }
    }
    Ok(total)
}

fn exclusive_is_free(dir: &Path) -> Res<bool> {
    match lock_file(dir)?.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// What the cleanup rule expects of the lock, one step at a time with other processes.
fn lock_checks(root: &Path) -> Res<bool> {
    let dir = root.join("lock");
    std::fs::create_dir(&dir)?;
    template(&dir)?;
    place(&dir)?;
    File::create(dir.join("index.lock"))?;
    let d = dir.to_str().ok_or("work directory is not UTF-8")?;
    let mut ok = true;
    let mut check = |what: &str, passed: bool| {
        println!("lock\t{}\t{what}", if passed { "ok" } else { "FAILED" });
        ok &= passed;
    };
    let hold = || -> Res<Child> {
        let mut c = child(&["hold", d])?;
        let mut line = String::new();
        BufReader::new(c.stdout.as_mut().unwrap()).read_line(&mut line)?;
        if line.trim() == "holding" {
            Ok(c)
        } else {
            Err("the holder did not start".into())
        }
    };
    check(
        "free before anyone uses the index",
        exclusive_is_free(&dir)?,
    );
    let (mut a, mut b) = (hold()?, hold()?);
    check(
        "two processes share it, exclusive refused",
        !exclusive_is_free(&dir)?,
    );
    let day = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let set = OpenOptions::new()
        .write(true)
        .open(dir.join("index.lock"))
        .and_then(|f| f.set_modified(day));
    let seen = std::fs::metadata(dir.join("index.lock"))?.modified()?;
    check(
        "time of last use can be set while it is shared",
        set.is_ok() && seen == day,
    );
    let deleted = std::fs::remove_file(part(&dir, ""));
    println!(
        "lock\tnote\tdeleting an index that another process has open: {}",
        deleted.map_or_else(|e| format!("refused ({e})"), |()| "allowed".into())
    );
    drop(a.stdin.take()); // lets it close the index and exit
    a.wait()?;
    check(
        "one closed, one left, exclusive refused",
        !exclusive_is_free(&dir)?,
    );
    b.kill()?;
    b.wait()?;
    // Windows may release the lock of a killed process a little later.
    let start = Instant::now();
    let mut free = exclusive_is_free(&dir)?;
    while !free && start.elapsed() < Duration::from_secs(5) {
        sleep(Duration::from_millis(10));
        free = exclusive_is_free(&dir)?;
    }
    check("the last one was killed, exclusive granted", free);
    Ok(ok)
}

/// The same fault without chance: stop an opener at a chosen point, remove the index, go on.
/// The exclusive lock makes both impossible, because the opener would hold the shared one.
fn paused_opener(root: &Path) -> Res<bool> {
    let mut faults = 0;
    for point in ["found, not opened", "opened, not read"] {
        let dir = root.join(point.replace(", ", "-").replace(' ', "-"));
        std::fs::create_dir(&dir)?;
        template(&dir)?;
        place(&dir)?;
        let open =
            || Connection::open_with_flags(part(&dir, ""), OpenFlags::SQLITE_OPEN_READ_WRITE);
        let early = (point == "opened, not read").then(open).transpose()?;
        let removed = remove(&dir, ["", "-wal", "-shm"]);
        let answer = early
            .map_or_else(open, Ok)
            .and_then(|db| db.query_row("SELECT generation FROM t", [], |r| r.get::<_, i64>(0)));
        faults += usize::from(!matches!(answer, Ok(2)));
        println!(
            "paused\t{point}\tremoval {}\t{}",
            if removed { "allowed" } else { "refused" },
            match answer {
                Ok(2) => "right".into(),
                Ok(n) => format!("older: generation {n}"),
                Err(e) => format!("error: {e}"),
            }
        );
    }
    Ok(faults == 2)
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let until = |secs: &str| -> Res<Instant> {
        Ok(Instant::now() + Duration::from_secs_f64(secs.parse()?))
    };
    let print = |counts: Counts| counts.iter().for_each(|(what, n)| println!("{n}\t{what}"));
    match args[..] {
        ["open", dir, mode, seed, secs] => {
            let counts = opener(Path::new(dir), mode == "lock", seed.parse()?, until(secs)?)?;
            print(counts);
        }
        ["clean", dir, mode, first, gap, secs] => {
            let order = match first {
                "main-first" => ["", "-wal", "-shm"],
                _ => ["-wal", "-shm", ""],
            };
            print(cleaner(
                Path::new(dir),
                mode == "lock",
                order,
                Duration::from_millis(gap.parse()?),
                until(secs)?,
            )?);
        }
        ["hold", dir] => {
            let lock = lock_file(Path::new(dir))?;
            lock.lock_shared()?;
            let db = Connection::open(part(Path::new(dir), ""))?;
            db.query_row("SELECT generation FROM t", [], |r| r.get::<_, i64>(0))?;
            println!("holding");
            std::io::stdin().read_to_end(&mut Vec::new())?;
        }
        [root] | [root, _] => {
            let secs = args.get(1).copied().unwrap_or("7");
            let root = Path::new(root).join("removal-race");
            std::fs::create_dir_all(root.parent().unwrap())?;
            std::fs::create_dir(&root).map_err(|e| format!("{}: {e}", root.display()))?;
            println!(
                "{} {}, SQLite {}, {OPENERS} openers, {secs} s per case, {} us pause after each deletion",
                std::env::consts::OS,
                std::env::consts::ARCH,
                rusqlite::version(),
                PAUSE.as_micros()
            );
            let mut ok = lock_checks(&root)?;
            // Only Linux is known to allow the removal, so elsewhere this is a record.
            ok &= paused_opener(&root)? || !cfg!(target_os = "linux");
            println!(
                "case\tremovals\tright\terrors\tolder\tremoved while open\tkept, in use\tdeletion refused\tcompanions left"
            );
            for mode in ["none", "lock"] {
                for (first, gap) in [
                    ("main-first", "0"),
                    ("main-first", GAP_MS),
                    ("wal-first", "0"),
                    ("wal-first", GAP_MS),
                ] {
                    let c = case(&root, mode, first, gap, secs)?;
                    let n = |what: &str| c.get(what).copied().unwrap_or(0);
                    println!(
                        "{mode} {first}, rebuilt after {gap} ms\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        n("removals"),
                        n("right"),
                        n("errors"),
                        n("older"),
                        n("removed while open"),
                        n("kept, in use"),
                        n("deletion refused"),
                        n("companions left")
                    );
                    for (what, n) in c.iter().filter(|(what, _)| what.starts_with("error: ")) {
                        println!("  {n} x {what}");
                    }
                    let fault = n("errors") + n("older") > 0;
                    let ran = n("removals") > 0 && n("right") > 0;
                    if mode == "lock" {
                        let clean = !fault
                            && n("removed while open") == 0
                            && n("deletion refused") == 0
                            && n("companions left") == 0;
                        if !(ran && clean && n("kept, in use") > 0) {
                            println!("  FAILED: the lock did not protect the index");
                            ok = false;
                        }
                    } else if !fault {
                        println!("  no fault without the lock");
                        // Elsewhere the system may protect open files by itself, so only record it.
                        ok &= !cfg!(target_os = "linux");
                    }
                }
            }
            if !ok {
                println!("FAILED");
                std::process::exit(1);
            }
            println!("ok");
        }
        _ => return Err("usage: removal-race <work dir> [seconds per case]".into()),
    }
    Ok(())
}
