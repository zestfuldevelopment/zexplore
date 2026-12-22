//! What the filesystem says about a file without reading it, and when that is enough.
//!
//! An edit can keep a file's size, and a program can put the time of the last write back. It
//! cannot put back the time of the last change (`ctime`, or `ChangeTime` on NTFS) by ordinary
//! means. A stamp therefore includes that time, and is compared only for equality.
use std::fs::File;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Two edits this close together can have one time.
const SETTLED: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    size: u64,
    /// Nanoseconds since 1970.
    modified: i128,
    changed: i128,
    pub device: u64,
    file: u128,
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
    fn of(metadata: &std::fs::Metadata) -> Stamp {
        use std::os::unix::fs::MetadataExt;
        let nanos =
            |seconds: i64, rest: i64| i128::from(seconds) * 1_000_000_000 + i128::from(rest);
        Stamp {
            size: metadata.size(),
            modified: nanos(metadata.mtime(), metadata.mtime_nsec()),
            changed: nanos(metadata.ctime(), metadata.ctime_nsec()),
            device: metadata.dev(),
            file: metadata.ino().into(),
            mode: metadata.mode(),
        }
    }

    #[cfg(unix)]
    pub fn of_file(file: &File) -> io::Result<Stamp> {
        Ok(Stamp::of(&file.metadata()?))
    }

    /// Without following a link.
    #[cfg(unix)]
    pub fn of_path(path: &Path) -> io::Result<Stamp> {
        Ok(Stamp::of(&std::fs::symlink_metadata(path)?))
    }

    /// A directory listing on Windows can lag behind the file, so this asks the file itself.
    #[cfg(windows)]
    pub fn of_path(path: &Path) -> io::Result<Stamp> {
        Stamp::of_file(&super::read::open(path)?)
    }

    #[cfg(windows)]
    pub fn of_file(file: &File) -> io::Result<Stamp> {
        use windows_sys::Win32::Storage::FileSystem as fs;
        // 100 ns steps between 1601 and 1970.
        const EPOCH: i128 = 116_444_736_000_000_000;
        let nanos = |ticks: i64| (i128::from(ticks) - EPOCH) * 100;
        let basic: fs::FILE_BASIC_INFO = windows::information(file, fs::FileBasicInfo)?;
        let id: fs::FILE_ID_INFO = windows::information(file, fs::FileIdInfo)?;
        Ok(Stamp {
            size: file.metadata()?.len(),
            modified: nanos(basic.LastWriteTime),
            changed: nanos(basic.ChangeTime),
            device: id.VolumeSerialNumber,
            file: u128::from_le_bytes(id.FileId.Identifier),
            mode: 0,
        })
    }
}

/// Makes the next write through a memory mapping set a new time. The kernel sets one only when a
/// clean page becomes dirty, so a program that keeps a dirty page could change it again unseen.
/// Writing the dirty pages out makes them clean. Returns whether that worked.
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
    true
}

/// The device of `root`, if its filesystem is one on which a stamp was tested to show every edit
/// that the tests make. On any other, such as tmpfs, a write through a memory mapping can leave
/// the whole stamp as it was, so nothing there is taken from an earlier reading.
pub(crate) fn trusted_device(root: &Path) -> Option<u64> {
    let known = matches!(filesystem(root)?.as_str(), "ext4" | "apfs" | "NTFS");
    known.then(|| device(root)).flatten()
}

#[cfg(unix)]
fn device(root: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(std::fs::metadata(root).ok()?.dev())
}

#[cfg(unix)]
fn status(root: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let root = std::ffi::CString::new(root.as_os_str().as_bytes()).ok()?;
    let mut status = std::mem::MaybeUninit::uninit();
    // SAFETY: `root` ends in NUL and `status` has room for the result.
    let failed = unsafe { libc::statfs(root.as_ptr(), status.as_mut_ptr()) };
    // SAFETY: the call succeeded, so it wrote the result.
    (failed == 0).then(|| unsafe { status.assume_init() })
}

#[cfg(target_os = "linux")]
pub(crate) fn filesystem(root: &Path) -> Option<String> {
    let kind = status(root)?.f_type;
    // ext2 and ext3 have the same number. Linux mounts all three with the ext4 driver.
    let name = if kind == libc::EXT4_SUPER_MAGIC {
        "ext4".into()
    } else {
        format!("{kind:#x}")
    };
    Some(name)
}

#[cfg(target_os = "macos")]
pub(crate) fn filesystem(root: &Path) -> Option<String> {
    let name = status(root)?.f_fstypename;
    let bytes = name.iter().take_while(|c| **c != 0).map(|c| *c as u8);
    String::from_utf8(bytes.collect()).ok()
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn filesystem(root: &Path) -> Option<String> {
    let _ = status(root);
    None
}

#[cfg(windows)]
use windows::{device, filesystem};

#[cfg(windows)]
mod windows {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem as fs;

    /// `T` must be the structure that `class` asks for.
    pub fn information<T: Default>(
        file: &File,
        class: fs::FILE_INFO_BY_HANDLE_CLASS,
    ) -> io::Result<T> {
        let mut value = T::default();
        let size = u32::try_from(size_of::<T>()).expect("a small structure");
        // SAFETY: the handle is open, and the call writes at most `size` bytes to `value`.
        let ok = unsafe {
            let to = (&raw mut value).cast();
            fs::GetFileInformationByHandleEx(file.as_raw_handle(), class, to, size)
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(value)
        }
    }

    fn directory(root: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(fs::FILE_FLAG_BACKUP_SEMANTICS);
        options.open(root)
    }

    pub fn device(root: &Path) -> Option<u64> {
        let id: fs::FILE_ID_INFO = information(&directory(root).ok()?, fs::FileIdInfo).ok()?;
        Some(id.VolumeSerialNumber)
    }

    pub fn filesystem(root: &Path) -> Option<String> {
        let root = directory(root).ok()?;
        let mut name = [0u16; 64];
        let none = std::ptr::null_mut();
        // SAFETY: the handle is open, `name` has 64 places and the other outputs are not wanted.
        let ok = unsafe {
            fs::GetVolumeInformationByHandleW(
                root.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                none,
                none,
                none,
                name.as_mut_ptr(),
                64,
            )
        };
        let end = name.iter().position(|c| *c == 0)?;
        (ok != 0).then(|| String::from_utf16_lossy(&name[..end]))
    }
}
