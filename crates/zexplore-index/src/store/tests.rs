use super::place::{APPLICATION_ID, lock_path};
use super::*;
use crate::snapshot::{ContentState, WORKTREE_RULE};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime};

/// A new directory that is removed again.
pub(super) struct Dir(pub(super) PathBuf);
impl Dir {
    pub(super) fn new(name: &str) -> Dir {
        // Tests run at the same time, so the name alone does not keep them apart.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let (process, n) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("zx-store-{process}-{n}-{name}"));
        fs::create_dir(&dir).unwrap();
        Dir(dir)
    }
    pub(super) fn index(&self, more: &str) -> PathBuf {
        let digest = configuration();
        self.0
            .join(format!("index-v{FORMAT}-{}{more}.db", digest.as_str()))
    }
    /// The files and their bytes.
    fn all(&self) -> BTreeMap<String, Vec<u8>> {
        let files = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap());
        files
            .map(|e| {
                let name = e.file_name().into_string().unwrap();
                (name, fs::read(e.path()).unwrap())
            })
            .collect()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Takes the lock alone, soon after its last user closed it. A process that another test starts
/// has a copy of every open file until its program runs, and so keeps the lock a moment longer.
pub(super) fn lock_alone(lock: &File) {
    let end = Instant::now() + Duration::from_secs(5);
    while let Err(e) = lock.try_lock() {
        assert!(Instant::now() < end, "the lock is still held: {e}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(super) fn configuration() -> Sha256 {
    Sha256::try_from("c".repeat(64)).unwrap()
}
pub(super) fn snapshot(digit: &str) -> Snapshot {
    Snapshot {
        rule: WORKTREE_RULE.into(),
        digest: Sha256::try_from(digit.repeat(64)).unwrap(),
        configuration_digest: configuration(),
        uncommitted_changes: None,
        content_state: ContentState::Unknown,
        base: None,
    }
}
fn nothing(_: &Update) -> Result<(), OpenError> {
    Ok(())
}
pub(super) fn writer(dir: &Dir) -> Writer {
    Writer::open_within(&dir.0, &configuration(), Duration::from_millis(100)).unwrap()
}
fn read(dir: &Dir) -> Result<(u64, Snapshot), OpenError> {
    let mut reader = Reader::open(&dir.0, &configuration())?;
    let view = reader.view()?;
    Ok((view.number, view.snapshot))
}
fn beside(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}
/// An SQLite file with these two header fields and one table.
pub(super) fn sqlite_file(path: &Path, application_id: u32, version: u32) {
    let db = Connection::open(path).unwrap();
    db.pragma_update(None, "application_id", application_id)
        .unwrap();
    db.pragma_update(None, "user_version", version).unwrap();
    db.execute_batch("CREATE TABLE other(x); INSERT INTO other VALUES (1);")
        .unwrap();
}

#[test]
fn exp_res_001_a_reader_sees_one_whole_generation() {
    let dir = Dir::new("generation");
    let mut w = writer(&dir);
    assert_eq!(w.publish(&snapshot("1"), None, nothing).unwrap(), 1);
    let mut reader = Reader::open(&dir.0, &configuration()).unwrap();
    let held = reader.view().unwrap();
    assert_eq!(w.publish(&snapshot("2"), None, nothing).unwrap(), 2);
    assert_eq!((held.number, &held.snapshot), (1, &snapshot("1")));
    drop(held);
    let next = reader.view().unwrap();
    assert_eq!((next.number, &next.snapshot), (2, &snapshot("2")));

    // A change that fails publishes nothing.
    let failed = w.publish(&snapshot("3"), None, |update| {
        update.0.execute_batch("DELETE FROM generation").unwrap();
        Err(OpenError::Damaged("on purpose".into()))
    });
    assert!(failed.is_err());
    assert_eq!(read(&dir).unwrap(), (2, snapshot("2")));
}

#[test]
fn exp_cov_003_an_index_that_never_published_is_no_index() {
    let dir = Dir::new("unpublished");
    assert!(matches!(read(&dir), Err(OpenError::NoIndex)));
    assert_eq!(dir.all().len(), 0, "a reader creates nothing");
    drop(writer(&dir));
    assert!(matches!(read(&dir), Err(OpenError::NoIndex)));
    // An empty file is an interrupted creation, and may be filled.
    let dir = Dir::new("empty");
    File::create(dir.index("")).unwrap();
    assert!(matches!(read(&dir), Err(OpenError::NoIndex)));
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    assert_eq!(read(&dir).unwrap().0, 1);
    assert!(!dir.index("-2").exists());
}

#[test]
fn exp_plat_004_a_second_writer_gets_an_error_and_not_a_wrong_answer() {
    let dir = Dir::new("writers");
    let (mut first, mut second) = (writer(&dir), writer(&dir));
    first
        .publish(&snapshot("1"), None, |_| {
            let busy = second.publish(&snapshot("2"), None, nothing);
            assert!(matches!(busy, Err(OpenError::Locked)), "{busy:?}");
            assert!(matches!(read(&dir), Err(OpenError::NoIndex)));
            Ok::<_, OpenError>(())
        })
        .unwrap();
    assert_eq!(second.publish(&snapshot("2"), None, nothing).unwrap(), 2);
    assert_eq!(read(&dir).unwrap(), (2, snapshot("2")));
}

#[test]
fn exp_res_008_files_of_other_versions_keep_every_byte() {
    let dir = Dir::new("versions");
    sqlite_file(&dir.index(""), APPLICATION_ID, FORMAT + 1);
    sqlite_file(&dir.index("-2"), APPLICATION_ID, 0);
    sqlite_file(&dir.index("-3"), 0, FORMAT);
    fs::write(dir.index("-4"), "not a database").unwrap();
    let before = dir.all();

    // Without an index of its own, a reader says what it found and creates nothing.
    let found = read(&dir).unwrap_err();
    assert!(matches!(found, OpenError::Unusable { .. }), "{found:?}");
    assert_eq!(dir.all(), before);

    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    assert_eq!(read(&dir).unwrap(), (1, snapshot("1")));
    assert!(dir.index("-5").exists());
    let after = dir.all();
    for (name, bytes) in &before {
        assert!(after[name] == *bytes, "{name} changed");
    }
    // Its own index, lock and WAL files, and nothing beside the others.
    assert_eq!(after.len(), before.len() + 4, "{:?}", after.keys());
}

#[test]
fn exp_res_008_an_unusable_index_names_the_version_found() {
    let dir = Dir::new("unusable");
    sqlite_file(&dir.index(""), APPLICATION_ID, 7);
    let found = read(&dir).unwrap_err();
    assert!(matches!(found, OpenError::Unusable { version: Some(7) }));
}

#[test]
fn exp_res_008_a_file_of_unknown_kind_does_not_hide_the_version_found() {
    let dir = Dir::new("versions");
    sqlite_file(&dir.index(""), APPLICATION_ID, 7);
    fs::write(dir.index("-2"), "something else").unwrap();
    let found = read(&dir).unwrap_err();
    assert!(matches!(found, OpenError::Unusable { version: Some(7) }));
}

#[test]
fn exp_res_006_an_index_is_still_found_when_the_name_before_it_is_free_again() {
    for obstacle in ["", "-wal", "-shm", "-journal", ".removing"] {
        let dir = Dir::new(&format!("freed{obstacle}"));
        let first = beside(&dir.index(""), obstacle);
        fs::write(&first, "in the way").unwrap();
        writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
        assert!(dir.index("-2").exists());
        fs::remove_file(&first).unwrap();
        assert_eq!(read(&dir).unwrap(), (1, snapshot("1")), "{obstacle}");
        // The next update goes there too, so there are never two.
        let next = writer(&dir).publish(&snapshot("2"), None, nothing).unwrap();
        assert_eq!(next, 2, "{obstacle}");
        assert!(!dir.index("").exists());
        assert_eq!(read(&dir).unwrap(), (2, snapshot("2")), "{obstacle}");
    }
}

#[test]
fn exp_res_008_the_version_is_in_the_main_file_at_once() {
    let dir = Dir::new("header");
    let _open = writer(&dir);
    let header = fs::read(dir.index("")).unwrap();
    assert_eq!(header[60..64], FORMAT.to_be_bytes());
    assert_eq!(header[68..72], APPLICATION_ID.to_be_bytes());
}

#[test]
fn exp_res_006_a_build_uses_no_name_with_leftovers() {
    for suffix in ["-wal", "-shm", "-journal", ".removing"] {
        let dir = Dir::new(&format!("leftover{suffix}"));
        let leftover = beside(&dir.index(""), suffix);
        fs::write(&leftover, "leftover").unwrap();
        writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
        assert!(!dir.index("").exists() && dir.index("-2").exists());
        assert_eq!(fs::read(&leftover).unwrap(), b"leftover");
        assert_eq!(read(&dir).unwrap().0, 1);
    }
}

#[test]
fn exp_res_006_the_lock_shows_use_until_the_index_is_closed() {
    let dir = Dir::new("lock");
    let mut w = writer(&dir);
    w.publish(&snapshot("1"), None, nothing).unwrap();
    let reader = Reader::open(&dir.0, &configuration()).unwrap();
    let lock = File::open(lock_path(&dir.index(""))).unwrap();
    let busy = || matches!(lock.try_lock(), Err(TryLockError::WouldBlock));
    assert!(busy());
    drop(w);
    assert!(busy(), "a reader counts too");
    drop(reader);
    lock_alone(&lock);

    // Whoever holds it exclusively is removing the index: a bounded wait, and then an error.
    let blocked = Writer::open_within(&dir.0, &configuration(), Duration::from_millis(50));
    assert!(matches!(blocked, Err(OpenError::Locked)), "{blocked:?}");
}

#[test]
fn exp_res_006_an_index_removed_during_the_wait_is_gone() {
    let dir = Dir::new("removed");
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    let index = dir.index("");
    let lock = File::open(lock_path(&index)).unwrap();
    lock_alone(&lock);
    std::thread::scope(|s| {
        let waiting = s.spawn(|| read(&dir));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished());
        // The order of docs/architecture.md, "Cleaning up old indexes".
        fs::rename(&index, beside(&index, ".removing")).unwrap();
        for suffix in ["-wal", "-shm", ".removing"] {
            fs::remove_file(beside(&index, suffix)).unwrap();
        }
        lock.unlock().unwrap();
        assert!(matches!(waiting.join().unwrap(), Err(OpenError::NoIndex)));
    });
    writer(&dir).publish(&snapshot("2"), None, nothing).unwrap();
    assert_eq!(read(&dir).unwrap(), (1, snapshot("2")));
}

#[test]
fn exp_res_006_the_lock_file_comes_first() {
    let dir = Dir::new("first");
    // Stops the build after the lock: the index's own name cannot be locked yet.
    let index = dir.index("");
    let lock = File::create(lock_path(&index)).unwrap();
    lock.try_lock().unwrap();
    let blocked = Writer::open_within(&dir.0, &configuration(), Duration::from_millis(50));
    assert!(matches!(blocked, Err(OpenError::Locked)));
    // Windows refuses to read a file that is locked exclusively.
    lock.unlock().unwrap();
    assert_eq!(dir.all().len(), 1, "only the lock file");
}

#[test]
fn exp_res_006_last_use_advances_at_most_once_a_day() {
    let dir = Dir::new("last-use");
    drop(writer(&dir));
    let path = lock_path(&dir.index(""));
    let lock = File::options().write(true).open(&path).unwrap();
    let hour = Duration::from_secs(3600);
    let now = SystemTime::now();
    let last = || fs::metadata(&path).unwrap().modified().unwrap();
    for (set, advances) in [
        (now - 23 * hour, false),
        (now - 25 * hour, true),
        // The clock was moved back.
        (now + 48 * hour, false),
    ] {
        lock.set_modified(set).unwrap();
        let before = last();
        drop(writer(&dir));
        assert_eq!(last() > before, advances);
        assert!(last() >= before);
    }
}

#[cfg(unix)]
#[test]
fn exp_res_006_a_read_only_location_gains_no_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("read-only");
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    let lock = lock_path(&dir.index(""));
    let set = |mode| {
        for file in fs::read_dir(&dir.0).unwrap() {
            fs::set_permissions(file.unwrap().path(), PermissionsExt::from_mode(mode)).unwrap();
        }
        fs::set_permissions(
            &dir.0,
            PermissionsExt::from_mode(mode | (mode & 0o400) >> 2),
        )
        .unwrap();
    };
    for with_lock in [true, false] {
        fs::set_permissions(&dir.0, PermissionsExt::from_mode(0o700)).unwrap();
        if !with_lock {
            fs::remove_file(&lock).unwrap();
        }
        set(0o400);
        if File::create(dir.0.join("probe")).is_ok() {
            eprintln!("skipped: this user can write to a read-only directory");
            return;
        }
        let before = dir.all();
        let mut reader = Reader::open(&dir.0, &configuration()).unwrap();
        assert_eq!(reader.view().unwrap().number, 1);
        if with_lock {
            let other = File::open(&lock).unwrap();
            assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        }
        drop(reader);
        let refused = Writer::open(&dir.0, &configuration());
        assert!(matches!(refused, Err(OpenError::ReadOnly)), "{refused:?}");
        assert_eq!(dir.all(), before);
    }
    fs::set_permissions(&dir.0, PermissionsExt::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
#[test]
fn exp_res_008_without_write_access_the_version_found_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("read-only-version");
    sqlite_file(&dir.index(""), APPLICATION_ID, 7);
    let before = dir.all();
    let allow = |mode| fs::set_permissions(&dir.0, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    if File::create(dir.0.join("probe")).is_ok() {
        eprintln!("skipped: this user can write to a read-only directory");
        return;
    }
    let build = Writer::open(&dir.0, &configuration()).map(drop);
    let (read, after) = (read(&dir).map(drop), dir.all());
    allow(0o700);
    for found in [read, build] {
        assert!(
            matches!(found, Err(OpenError::Unusable { version: Some(7) })),
            "{found:?}"
        );
    }
    assert_eq!(after, before);
}

#[cfg(unix)]
#[test]
fn an_index_that_may_not_be_read_is_an_error_and_not_a_missing_one() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("unreadable");
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    let index = dir.index("");
    let allow = |mode| fs::set_permissions(&index, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    // Root may read it all the same.
    let expected = File::open(&index).is_err();
    let found = read(&dir);
    allow(0o600);
    match found {
        Err(OpenError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied),
        found => assert!(!expected, "{found:?}"),
    }
}

#[test]
fn a_damaged_index_is_not_an_empty_one() {
    let dir = Dir::new("damaged");
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(beside(&dir.index(""), suffix));
    }
    let mut bytes = fs::read(dir.index("")).unwrap();
    bytes.truncate(200);
    fs::write(dir.index(""), bytes).unwrap();
    let found = read(&dir).unwrap_err();
    assert!(matches!(found, OpenError::Damaged(_)), "{found:?}");
}

/// Two first builds at the same moment can leave two indexes: see "Known limit" in decision 0001.
#[test]
fn exp_res_006_readers_and_writers_agree_on_one_of_two_own_indexes() {
    let dir = Dir::new("two");
    fs::write(dir.index(""), "in the way").unwrap();
    writer(&dir).publish(&snapshot("2"), None, nothing).unwrap();
    fs::remove_file(dir.index("")).unwrap();
    // As if the other build had not seen the second one.
    let aside = Dir::new("aside");
    for suffix in ["", "-wal", "-shm"] {
        fs::rename(
            beside(&dir.index("-2"), suffix),
            aside.0.join(format!("db{suffix}")),
        )
        .unwrap();
    }
    drop(writer(&dir));
    for suffix in ["", "-wal", "-shm"] {
        fs::rename(
            aside.0.join(format!("db{suffix}")),
            beside(&dir.index("-2"), suffix),
        )
        .unwrap();
    }

    // Writers use the first. The second serves until something is published there, and never after.
    assert_eq!(read(&dir).unwrap(), (1, snapshot("2")));
    writer(&dir).publish(&snapshot("1"), None, nothing).unwrap();
    assert_eq!(read(&dir).unwrap(), (1, snapshot("1")));
    writer(&dir).publish(&snapshot("3"), None, nothing).unwrap();
    assert_eq!(read(&dir).unwrap(), (2, snapshot("3")));
}

#[test]
fn exp_iso_001_an_old_index_serves_only_for_the_same_access() {
    let dir = Dir::new("access");
    let named = |access: &str, rest: &str| {
        let digits = [
            access.repeat(ACCESS_DIGITS),
            rest.repeat(64 - ACCESS_DIGITS),
        ];
        Sha256::try_from(digits.concat()).unwrap()
    };
    let publish = |configuration: &Sha256, digit| {
        let mut writer = Writer::open(&dir.0, configuration).unwrap();
        writer.publish(&snapshot(digit), None, nothing).unwrap();
    };
    let served = |configuration: &Sha256| {
        let mut reader = Reader::open(&dir.0, configuration)?;
        let view = reader.view()?;
        Ok::<_, OpenError>(view.snapshot)
    };
    let (old, new) = (named("a", "1"), named("a", "2"));
    publish(&old, "1");
    let before = dir.all();
    assert_eq!(served(&new).unwrap(), snapshot("1"));

    // Another grant never sees it, and does not even touch its lock.
    let other = named("b", "1");
    let index = dir.0.join(format!("index-v{FORMAT}-{}.db", old.as_str()));
    let lock = File::open(lock_path(&index)).unwrap();
    lock_alone(&lock);
    assert!(matches!(served(&other), Err(OpenError::NoIndex)));
    lock.unlock().unwrap();

    // A new one that was begun and not finished does not take over yet.
    drop(Writer::open(&dir.0, &new).unwrap());
    assert_eq!(served(&new).unwrap(), snapshot("1"));
    publish(&new, "2");
    assert_eq!(served(&new).unwrap(), snapshot("2"));
    assert_eq!(served(&old).unwrap(), snapshot("1"));
    assert!(matches!(served(&other), Err(OpenError::NoIndex)));
    let after = dir.all();
    let main = index.file_name().unwrap().to_str().unwrap();
    assert_eq!(after[main], before[main]);
}
