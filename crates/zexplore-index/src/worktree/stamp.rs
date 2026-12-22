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

/// The device of `root`, if an unchanged stamp there means unchanged bytes. That is so only where
/// the kernel says "ext4". ext2, ext3, network and overlay filesystems and an unknown type are read
/// in full. Another filesystem that is mounted below `root` has another device.
#[cfg(target_os = "linux")]
pub(crate) fn trusted_device(root: &Path) -> Option<u64> {
    let device = Stamp::of(&std::fs::metadata(root).ok()?).device;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let number = format!("{}:{}", libc::major(device), libc::minor(device));
    is_ext4(&mounts, &number).then_some(device)
}

/// Whether every mount of the device `number` is ext4, and there is one.
#[cfg(target_os = "linux")]
fn is_ext4(mounts: &str, number: &str) -> bool {
    // `<id> <parent> <major:minor> <root> <mount point> <options> [<tag>...] - <type> ...`
    let mut types = mounts.lines().filter_map(|line| {
        let (mount, filesystem) = line.split_once(" - ")?;
        let of_device = mount.split(' ').nth(2) == Some(number);
        of_device.then(|| filesystem.split(' ').next())
    });
    let first = types.next();
    first == Some(Some("ext4")) && types.all(|kind| kind == Some("ext4"))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn trusted_device(_: &Path) -> Option<u64> {
    None
}

/// Names this start of the machine. After a crash a file can have new bytes and its old time, so
/// what was read before a restart is not used again.
#[cfg(target_os = "linux")]
pub(crate) fn boot() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(id.trim().into())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn boot() -> Option<String> {
    None
}

impl Stamp {
    /// As text for a later process.
    pub fn save(&self) -> String {
        let Stamp {
            size,
            modified,
            changed,
            device,
            file,
            mode,
        } = self;
        format!("{size} {modified} {changed} {device} {file} {mode}")
    }

    pub fn load(text: &str) -> Option<Stamp> {
        let fields: Vec<&str> = text.split(' ').collect();
        let [size, modified, changed, device, file, mode] = fields[..] else {
            return None;
        };
        Some(Stamp {
            size: size.parse().ok()?,
            modified: modified.parse().ok()?,
            changed: changed.parse().ok()?,
            device: device.parse().ok()?,
            file: file.parse().ok()?,
            mode: mode.parse().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_fresh_004_only_a_settled_time_counts() {
        let mut stamp = Stamp::load("1 0 10000000000 1 1 33188").unwrap();
        let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
        assert!(stamp.is_settled(at(13)));
        assert!(!stamp.is_settled(at(12)));
        // The clock was put back after the change.
        assert!(!stamp.is_settled(at(5)));
        assert_eq!(Stamp::load(&stamp.save()), Some(stamp.clone()));
        stamp.changed += 1;
        assert_ne!(Stamp::load("1 0 10000000000 1 1 33188"), Some(stamp));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exp_fresh_004_only_ext4_is_trusted() {
        let mounts = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/a rw
23 22 0:22 / /tmp rw shared:2 - tmpfs tmpfs rw
24 22 8:1 / /old rw - ext3 /dev/b rw
25 22 0:50 / /merged rw - overlay overlay rw,lowerdir=/ - ext4
26 22 0:51 / /net rw - nfs4 host:/x rw
27 22 259:2 /home /bind rw shared:1 - ext4 /dev/a rw
28 22 8:2 / /a rw - ext4 /dev/c rw
29 22 8:2 / /b rw - ext2 /dev/c rw
";
        assert!(is_ext4(mounts, "259:2"));
        for other in ["0:22", "8:1", "0:50", "0:51", "8:2", "9:9", "59:2"] {
            assert!(!is_ext4(mounts, other), "{other}");
        }
        assert!(!is_ext4("", "259:2"));
    }
}
