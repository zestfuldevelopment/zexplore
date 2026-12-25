//! The store used by several processes. A child is this test program again, with one ignored test
//! to run and its role in the environment. It talks in lines on its standard streams.
use super::place::{APPLICATION_ID, lock_path};
use super::tables_tests::{publish_stamped, stamp_of};
use super::tests::{Dir, configuration, lock_alone, sqlite_file, writer};
use super::*;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

const ROLE: &str = "ZEXPLORE_STORE_TEST_ROLE";
const PLACE: &str = "ZEXPLORE_STORE_TEST_DIR";

struct Other {
    child: Child,
    lines: BufReader<ChildStdout>,
    input: ChildStdin,
}
impl Other {
    fn start(role: &str, dir: &Dir) -> Other {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::process_tests::child",
                "--ignored",
                "--nocapture",
            ])
            .env(ROLE, role)
            .env(PLACE, &dir.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Other {
            lines: BufReader::new(child.stdout.take().unwrap()),
            input: child.stdin.take().unwrap(),
            child,
        }
    }
    /// The next line that the role wrote, without what the test harness prints.
    fn hear(&mut self) -> String {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(
                self.lines.read_line(&mut line).unwrap(),
                0,
                "the child ended"
            );
            if let Some((_, said)) = line.split_once("child: ") {
                return said.trim_end().into();
            }
        }
    }
    fn tell(&mut self) {
        self.input.write_all(b"go\n").unwrap();
        self.input.flush().unwrap();
    }
    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}
impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn say(what: impl std::fmt::Display) {
    println!("child: {what}");
    std::io::stdout().flush().unwrap();
}
fn wait_for_a_word() {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
}

/// An index of the next format, with the same configuration.
fn later(dir: &Path) -> PathBuf {
    let version = FORMAT + 1;
    dir.join(format!("index-v{version}-{}.db", configuration().as_str()))
}

/// The stamp of the published generation. Fails if its rows come from more than one.
fn stamp(dir: &Path) -> Result<u32, OpenError> {
    stamp_of(&Reader::open(dir, &configuration())?.view()?)
}

#[test]
#[ignore = "started by the other tests as a second process"]
fn child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os(PLACE).unwrap());
    let write = || Writer::open(&dir, &configuration()).unwrap();
    match role.as_str() {
        "stop inside a change" => {
            let mut w = write();
            let next = stamp(&dir).map_or(1, |s| s + 1);
            publish_stamped(&mut w, next, || {
                say("inside");
                wait_for_a_word();
            });
        }
        "publish without end" => {
            let mut w = write();
            let mut next = stamp(&dir).map_or(1, |s| s + 1);
            loop {
                publish_stamped(&mut w, next, || ());
                say(next);
                next += 1;
            }
        }
        "hold a view" => {
            let mut reader = Reader::open(&dir, &configuration()).unwrap();
            let view = reader.view().unwrap();
            say(stamp_of(&view).unwrap());
            wait_for_a_word();
            say(stamp_of(&view).unwrap());
            drop(view);
            say(stamp_of(&reader.view().unwrap()).unwrap());
            wait_for_a_word();
        }
        "open again and again" => {
            let (mut last, mut read) = (0, 0);
            say("ready");
            while !dir.join("stop").exists() {
                match stamp(&dir) {
                    Ok(now) => {
                        assert!(now >= last, "{now} came after {last}");
                        last = now;
                        read += 1;
                    }
                    Err(OpenError::NoIndex | OpenError::Locked) => {}
                    Err(e) => panic!("{e:?}"),
                }
                // Without a pause the others rarely leave the lock free for the removal.
                std::thread::sleep(Duration::from_millis(1));
            }
            say(read);
        }
        "a later version" => {
            let db = Connection::open(later(&dir)).unwrap();
            say("open");
            wait_for_a_word();
            db.execute_batch("INSERT INTO other VALUES (2)").unwrap();
            let rows: i64 = db
                .query_row("SELECT count(*) FROM other", [], |r| r.get(0))
                .unwrap();
            say(rows);
        }
        "a later version that stays open" => {
            let index = Dir::index_in(&dir, "");
            let lock = File::open(lock_path(&index)).unwrap();
            lock.lock_shared().unwrap();
            let db = Connection::open(&index).unwrap();
            let rows = || -> i64 {
                db.query_row("SELECT count(*) FROM other", [], |r| r.get(0))
                    .unwrap()
            };
            say(rows());
            wait_for_a_word();
            say(rows());
        }
        _ => panic!("no role {role}"),
    }
}

#[test]
fn exp_res_001_a_writer_killed_inside_a_change_publishes_nothing() {
    let dir = Dir::new("killed-inside");
    // The first build of all, and then an update.
    let mut first = Other::start("stop inside a change", &dir);
    assert_eq!(first.hear(), "inside");
    assert!(matches!(stamp(&dir.0), Err(OpenError::NoIndex)));
    first.kill();
    assert!(matches!(stamp(&dir.0), Err(OpenError::NoIndex)));

    publish_stamped(&mut writer(&dir), 1, || ());
    let mut second = Other::start("stop inside a change", &dir);
    assert_eq!(second.hear(), "inside");
    assert_eq!(
        stamp(&dir.0).unwrap(),
        1,
        "a reader does not wait for a writer"
    );
    second.kill();
    assert_eq!(stamp(&dir.0).unwrap(), 1);
    publish_stamped(&mut writer(&dir), 2, || ());
    assert_eq!(stamp(&dir.0).unwrap(), 2);
}

#[test]
fn exp_res_001_a_writer_killed_at_any_moment_leaves_a_whole_generation() {
    let dir = Dir::new("killed");
    let mut last = 0;
    for round in 0..25 {
        let mut other = Other::start("publish without end", &dir);
        let mut said: u32 = other.hear().parse().unwrap();
        // Another moment of the writer's work in each round.
        let until = Instant::now() + Duration::from_micros(700 * round);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        other.kill();
        let mut line = String::new();
        while other.lines.read_line(&mut line).unwrap() > 0 {
            if let Some(n) = line
                .strip_prefix("child: ")
                .and_then(|n| n.trim().parse().ok())
            {
                said = n;
            }
            line.clear();
        }
        // What the writer reported is there, and at most the one that it was committing.
        let found = stamp(&dir.0).unwrap();
        assert!((said..=said + 1).contains(&found), "{found} after {said}");
        assert!(found > last);
        last = found;
        let db = Connection::open(dir.index("")).unwrap();
        let check = |r: &rusqlite::Row| r.get::<_, String>(0);
        let found = db.pragma_query_value(None, "integrity_check", check);
        assert_eq!(found.unwrap(), "ok");
    }
}

#[test]
fn exp_res_001_a_view_in_another_process_does_not_change() {
    let dir = Dir::new("held");
    let mut w = writer(&dir);
    publish_stamped(&mut w, 1, || ());
    let mut other = Other::start("hold a view", &dir);
    assert_eq!(other.hear(), "1");
    for next in 2..=30 {
        publish_stamped(&mut w, next, || ());
    }
    assert_eq!(stamp(&dir.0).unwrap(), 30);
    other.tell();
    assert_eq!(other.hear(), "1", "the view that was open");
    assert_eq!(other.hear(), "30", "the next view");

    // Its lock shows that the index is in use, until the process ends in any way.
    drop(w);
    let lock = File::open(lock_path(&dir.index(""))).unwrap();
    assert!(lock.try_lock().is_err());
    other.kill();
    lock_alone(&lock);
}

#[test]
fn exp_res_006_removal_never_disturbs_a_process_that_opens_the_index() {
    let dir = Dir::new("race");
    publish_stamped(&mut writer(&dir), 1, || ());
    let mut others: Vec<_> = (0..3)
        .map(|_| Other::start("open again and again", &dir))
        .collect();
    others
        .iter_mut()
        .for_each(|o| assert_eq!(o.hear(), "ready"));
    let index = dir.index("");
    let lock = File::open(lock_path(&index)).unwrap();
    let mut next = 2;
    for removed in 0..40 {
        // Only a standstill ends the test, so each wait has a limit of its own. The longest one
        // measured on hosted Windows was 0.35 s. All 40 rounds took from 11 to over 30 s there,
        // nearly all of it for the new indexes, so a limit for all would test the disk.
        let end = Instant::now() + Duration::from_secs(30);
        while lock.try_lock().is_err() {
            assert!(Instant::now() < end, "no lock after {removed} removals");
            std::thread::yield_now();
        }
        // The order of docs/architecture.md, "Cleaning up old indexes".
        let part = |suffix: &str| PathBuf::from(format!("{}{suffix}", index.display()));
        fs::rename(&index, part(".removing")).unwrap();
        for suffix in ["-wal", "-shm", ".removing"] {
            fs::remove_file(part(suffix)).unwrap();
        }
        lock.unlock().unwrap();
        // At once in one round, and after a pause in the next, so that openers find nothing.
        if removed % 2 == 1 {
            std::thread::sleep(Duration::from_millis(60));
        }
        let mut w = Writer::open(&dir.0, &configuration()).unwrap();
        for _ in 0..2 {
            publish_stamped(&mut w, next, || ());
            next += 1;
        }
    }
    File::create(dir.0.join("stop")).unwrap();
    for other in &mut others {
        let read: u32 = other.hear().parse().unwrap();
        assert!(read > 0);
        assert!(other.child.wait().unwrap().success());
    }
}

/// A database in WAL mode that keeps its companion files when it is closed, as an index does.
fn another_index(path: &Path, application_id: u32, version: u32) {
    sqlite_file(path, application_id, version);
    let db = Connection::open(path).unwrap();
    let mode: String = db
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    let mut keep = 1;
    db.file_control(None::<&str>, FileControl::PersistWal(&mut keep))
        .unwrap();
    db.execute_batch("INSERT INTO other VALUES (2)").unwrap();
}

/// Every file of the directory with its bytes.
fn files(dir: &Path) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
    let entries = fs::read_dir(dir).unwrap().map(Result::unwrap);
    entries
        .map(|e| (e.file_name(), fs::read(e.path()).unwrap()))
        .collect()
}

/// EXP-RES-008: indexes of a newer, an older, a missing and an unrecognised version, one of them
/// open in a second process. A build beside them changes no byte of them or of their companion
/// files, and its own index gives what was published.
#[test]
fn exp_res_008_a_build_beside_four_other_versions_changes_none_of_them() {
    let dir = Dir::new("four");
    another_index(&dir.index(""), APPLICATION_ID, FORMAT + 1);
    another_index(&dir.index("-2"), APPLICATION_ID, FORMAT - 1);
    another_index(&dir.index("-3"), APPLICATION_ID, 0);
    for suffix in ["", "-wal", "-shm"] {
        let path = format!("{}{suffix}", dir.index("-4").display());
        fs::write(path, "not a database").unwrap();
    }
    // The newer and the older version also under the names that they give their own indexes.
    for version in [FORMAT + 1, FORMAT - 1] {
        let name = format!("index-v{version}-{}.db", configuration().as_str());
        another_index(&dir.0.join(name), APPLICATION_ID, version);
    }
    File::create(lock_path(&dir.index(""))).unwrap();
    let mut other = Other::start("a later version that stays open", &dir);
    assert_eq!(other.hear(), "2");

    let before = files(&dir.0);
    assert!(before.len() >= 4 * 3, "{:?}", before.keys());
    let mut w = writer(&dir);
    publish_stamped(&mut w, 1, || ());
    assert_eq!(stamp(&dir.0).unwrap(), 1);
    publish_stamped(&mut w, 2, || ());
    assert_eq!(stamp(&dir.0).unwrap(), 2);
    drop(w);
    assert!(dir.index("-5").exists());

    let after = files(&dir.0);
    for (name, bytes) in &before {
        assert!(after[name] == *bytes, "{name:?} changed");
    }
    // Its own index, lock and WAL files, and nothing beside the others.
    assert_eq!(after.len(), before.len() + 4, "{:?}", after.keys());
    other.tell();
    assert_eq!(other.hear(), "2", "the second process still reads its own");
}

#[test]
fn exp_res_008_two_versions_work_side_by_side() {
    let dir = Dir::new("versions");
    let later = later(&dir.0);
    sqlite_file(&later, APPLICATION_ID, FORMAT + 1);
    let mut other = Other::start("a later version", &dir);
    assert_eq!(other.hear(), "open");
    let before = fs::read(&later).unwrap();
    publish_stamped(&mut writer(&dir), 1, || ());
    assert_eq!(stamp(&dir.0).unwrap(), 1);
    assert_eq!(fs::read(&later).unwrap(), before);
    other.tell();
    assert_eq!(
        other.hear(),
        "2",
        "the later version still reads and writes its own"
    );
}
