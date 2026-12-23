//! Which file holds an index, and who may touch it (EXP-RES-006, EXP-RES-008).
//!
//! Another version of zexplore may use the same directory. So the name and the header give the
//! format version, a file of any other version keeps every byte, and a lock file beside each index
//! shows that it is in use. **The lock file's name and the way it is locked must never change:**
//! every later version relies on them.
use super::OpenError;
use crate::snapshot::Sha256;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Raised by any change to the tables or to what they mean.
pub const FORMAT: u32 = 1;
/// "zxpl". Marks an SQLite file as zexplore's.
pub const APPLICATION_ID: u32 = 0x7a78_706c;
/// Longest wait for another process.
pub const WAIT: Duration = Duration::from_secs(2);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How many digits of the digest in a name stand for the grant and the launcher's ignore rules. The
/// others stand for the rest, such as parser versions. So a name alone shows which indexes a caller
/// may read, and none of another grant is ever opened (EXP-ISO-001).
pub const ACCESS_DIGITS: usize = 32;
/// Names tried before giving up. Each one is taken by a file that must not be touched.
const NAMES: u32 = 100;

/// What the first bytes of a file say. Read without SQLite, because opening a database for writing
/// can change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Missing,
    /// A creation that was interrupted. It may be filled.
    Empty,
    Ours,
    /// Not to be touched, with the version if it is zexplore's.
    Other(Option<u32>),
}

fn content(path: &Path) -> std::io::Result<Content> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Content::Missing),
        meta => meta?,
    };
    if !meta.is_file() {
        return Ok(Content::Other(None));
    }
    let mut header = Vec::new();
    match File::open(path) {
        // Removed since the check above.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Content::Missing),
        file => file?.take(100).read_to_end(&mut header)?,
    };
    if header.is_empty() {
        return Ok(Content::Empty);
    }
    if header.len() < 100 || !header.starts_with(b"SQLite format 3\0") {
        return Ok(Content::Other(None));
    }
    let number = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().expect("four bytes"));
    Ok(match (number(68), number(60)) {
        (APPLICATION_ID, FORMAT) => Content::Ours,
        (APPLICATION_ID, version) if version != 0 => Content::Other(Some(version)),
        _ => Content::Other(None),
    })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// SQLite would replay a `-wal` file into a new database of the same name, so a name with
/// companions but no index is taken. So is one whose removal has not finished.
fn is_taken(path: &Path, content: Content) -> std::io::Result<bool> {
    let exists = |suffix| with_suffix(path, suffix).try_exists();
    Ok(match content {
        Content::Other(_) => true,
        Content::Ours => false,
        // SQLite's own journal of the interrupted creation is no obstacle.
        Content::Empty => exists("-wal")? || exists("-shm")? || exists(".removing")?,
        Content::Missing => {
            exists("-wal")? || exists("-shm")? || exists("-journal")? || exists(".removing")?
        }
    })
}

/// What is at a name, and whether an index may not be opened or made there.
fn look(path: &Path) -> std::io::Result<(Content, bool)> {
    let content = content(path)?;
    Ok((content, is_taken(path, content)?))
}

/// A shared lock that says "this index is in use". Close the index before dropping it.
#[derive(Debug)]
pub struct InUse(#[allow(dead_code, reason = "held for its lock")] Option<File>);

pub fn lock_path(index: &Path) -> PathBuf {
    with_suffix(index, ".lock")
}

fn cannot_write(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
    )
}

/// Takes the shared lock, creating the lock file where that is possible, and says whether this
/// process may write there. In a read-only location it changes nothing, and without a lock file
/// there it returns an empty lock.
fn lock(index: &Path, wait: Duration) -> Result<(InUse, bool), OpenError> {
    let path = lock_path(index);
    let writable = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path);
    let (file, writable) = match writable {
        Ok(file) => (file, true),
        Err(e) if cannot_write(&e) => match File::open(&path) {
            Ok(file) => (file, false),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok((InUse(None), false)),
            Err(e) => return Err(e.into()),
        },
        Err(e) => return Err(e.into()),
    };
    let start = Instant::now();
    loop {
        match file.try_lock_shared() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => return Err(OpenError::Locked),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    if writable {
        note_use(&file, SystemTime::now());
    }
    Ok((InUse(Some(file)), writable))
}

/// Records the last use as the modification time, at most once a day and never backwards. It is a
/// hint, so a failure does not matter.
fn note_use(file: &File, now: SystemTime) {
    let last = file.metadata().and_then(|m| m.modified());
    if last.is_ok_and(|last| now.duration_since(last).is_ok_and(|age| age >= DAY)) {
        let _ = file.set_modified(now);
    }
}

#[derive(Debug)]
pub struct Place {
    pub path: PathBuf,
    pub in_use: InUse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Read,
    Build,
}

/// The indexes for the same grant and the same ignore rules from the launcher, newest first.
pub fn with_same_access(dir: &Path, configuration: &Sha256) -> std::io::Result<Vec<PathBuf>> {
    let start = format!(
        "index-v{FORMAT}-{}",
        &configuration.as_str()[..ACCESS_DIGITS]
    );
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        entries => entries?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let is_one = |name: &str| name.starts_with(&start) && name.ends_with(".db");
        if name.to_str().is_some_and(is_one) {
            let path = entry.path();
            // The main file changes only at a checkpoint.
            let changed = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
            let newest = changed(&path).max(changed(&with_suffix(&path, "-wal")));
            found.push((newest, path));
        }
    }
    found.sort();
    Ok(found.into_iter().rev().map(|(_, path)| path).collect())
}

/// Takes the lock of an index that is there now, without waiting.
pub fn enter(path: &Path) -> Result<Option<Place>, OpenError> {
    if content(path)? != Content::Ours {
        return Ok(None);
    }
    let (in_use, _) = lock(path, Duration::ZERO)?;
    let path = path.to_path_buf();
    // It may have been removed before this process had the lock.
    Ok((content(&path)? == Content::Ours).then_some(Place { path, in_use }))
}

/// Finds the index of this format and configuration, or for [`Purpose::Build`] a free name for
/// one, and locks it. Every other file stays as it is.
pub fn find(
    dir: &Path,
    configuration: &Sha256,
    purpose: Purpose,
    wait: Duration,
) -> Result<Place, OpenError> {
    let name = |n: u32| {
        let more = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let digest = configuration.as_str();
        dir.join(format!("index-v{FORMAT}-{digest}{more}.db"))
    };
    // An index can have any of the names. What kept it from an earlier one may be gone by now.
    for path in (1..=NAMES).map(name) {
        // Without the lock this is only a hint, and so is a refusal (see below).
        match content(&path) {
            Ok(Content::Ours) => {}
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {}
            Ok(_) => continue,
            Err(e) => return Err(e.into()),
        }
        let (in_use, writable) = lock(&path, wait)?;
        if content(&path)? == Content::Ours {
            if purpose == Purpose::Build && !writable {
                return Err(OpenError::ReadOnly);
            }
            return Ok(Place { path, in_use });
        }
    }

    let mut other: Option<Option<u32>> = None;
    for path in (1..=NAMES).map(name) {
        // Without the lock this is only a hint. Windows refuses to open a file that is being
        // removed, and then the look below decides.
        let mut before = match look(&path) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied => None,
            found => Some(found?),
        };
        loop {
            if let Some((content, taken)) = before {
                if taken {
                    if let Content::Other(version) = content {
                        other = Some(version.or(other.flatten()));
                    }
                    break;
                }
                if purpose == Purpose::Read && content != Content::Ours {
                    return Err(match other {
                        Some(version) => OpenError::Unusable { version },
                        None => OpenError::NoIndex,
                    });
                }
            }
            let (in_use, writable) = lock(&path, wait)?;
            if purpose == Purpose::Build && !writable {
                let ours = before.is_some_and(|(content, _)| content == Content::Ours);
                return Err(match other {
                    Some(version) if !ours => OpenError::Unusable { version },
                    _ => OpenError::ReadOnly,
                });
            }
            // Cleanup may have removed the index before this process had the lock. From here on
            // it cannot.
            let after = Some(look(&path)?);
            if after == before && !matches!(after, Some((_, true))) {
                return Ok(Place { path, in_use });
            }
            before = after;
        }
    }
    Err(OpenError::Unusable {
        version: other.flatten(),
    })
}
