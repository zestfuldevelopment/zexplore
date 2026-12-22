//! What the filesystem says about a file without reading it, and when that is enough.
//!
//! An edit can keep a file's size, and a program can put the time of the last write back. It
//! cannot put back the time of the last change (`ctime`) by ordinary means. That leaves one way to
//! hide an edit: a write through a memory mapping. Only on Linux with ext4 did tests show how to
//! make every such write visible. On macOS (APFS), Windows (NTFS) and tmpfs one left size, times
//! and file ID as they were. So everywhere but on ext4 a file is read each time (EXP-FRESH-004).
use std::fs::{File, Metadata};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Two edits this close together can have one time.
const SETTLED: Duration = Duration::from_secs(2);

/// Compared only for equality.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    size: u64,
    /// Nanoseconds since 1970.
    modified: i128,
    /// 0 where the standard library does not offer it.
    changed: i128,
    device: u64,
    file: u64,
    mode: u32,
}

impl Stamp {
    /// Whether the last change was long enough before `read` that any later edit has another time.
    /// A time in the future never is.
    pub fn is_settled(&self, read: SystemTime) -> bool {
        let read = read.duration_since(UNIX_EPOCH).unwrap_or_default();
        let latest = read.saturating_sub(SETTLED).as_nanos();
        i128::try_from(latest).is_ok_and(|latest| self.changed < latest)
    }

    pub fn is_executable(&self) -> bool {
        self.mode & 0o100 != 0
    }

    #[cfg(unix)]
    pub fn of(metadata: &Metadata) -> Stamp {
        use std::os::unix::fs::MetadataExt;
        let nanos =
            |seconds: i64, rest: i64| i128::from(seconds) * 1_000_000_000 + i128::from(rest);
        Stamp {
            size: metadata.size(),
            modified: nanos(metadata.mtime(), metadata.mtime_nsec()),
            changed: nanos(metadata.ctime(), metadata.ctime_nsec()),
            device: metadata.dev(),
            file: metadata.ino(),
            mode: metadata.mode(),
        }
    }

    #[cfg(not(unix))]
    pub fn of(metadata: &Metadata) -> Stamp {
        let modified = metadata.modified().ok();
        let since = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        Stamp {
            size: metadata.len(),
            modified: since.map_or(0, |since| since.as_nanos().cast_signed()),
            changed: 0,
            device: 0,
            file: 0,
            mode: 0,
        }
    }

    /// Without following a link.
    pub fn of_path(path: &Path) -> Option<Stamp> {
        Some(Stamp::of(&std::fs::symlink_metadata(path).ok()?))
    }

    /// Whether the file at `path`, on `device`, still has this stamp.
    pub fn still_holds(&self, path: &Path, device: Option<u64>) -> bool {
        device == Some(self.device) && Stamp::of_path(path).as_ref() == Some(self)
    }
}

/// Makes the next write through a memory mapping set a new time, and returns whether that worked.
/// The kernel sets one only when a clean page becomes dirty, so a program that keeps a dirty page
/// could change it again unseen. Writing the dirty pages out makes them clean.
#[cfg(target_os = "linux")]
pub(crate) fn flush_mapped_writes(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let flags = libc::SYNC_FILE_RANGE_WAIT_BEFORE
        | libc::SYNC_FILE_RANGE_WRITE
        | libc::SYNC_FILE_RANGE_WAIT_AFTER;
    // SAFETY: the file is open. A length of 0 means up to its end.
    unsafe { libc::sync_file_range(file.as_raw_fd(), 0, 0, flags) == 0 }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn flush_mapped_writes(_: &File) -> bool {
    false
}

/// The device of `root`, if an unchanged stamp there means unchanged bytes. Another filesystem
/// that is mounted below `root` has another device.
#[cfg(target_os = "linux")]
pub(crate) fn trusted_device(root: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(root.as_os_str().as_bytes()).ok()?;
    let mut status = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in NUL and `status` has room for the result.
    let failed = unsafe { libc::statfs(path.as_ptr(), status.as_mut_ptr()) };
    if failed != 0 {
        return None;
    }
    // SAFETY: the call succeeded, so it wrote the result.
    let kind = unsafe { status.assume_init() }.f_type;
    let device = Stamp::of(&std::fs::metadata(root).ok()?).device;
    (kind == libc::EXT4_SUPER_MAGIC).then_some(device)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn trusted_device(_: &Path) -> Option<u64> {
    None
}
