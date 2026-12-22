//! Observed host and filesystem behaviour (EXP-PLAT-001).

use serde::Serialize;
use std::path::Path;

use crate::Result;

#[derive(Debug, Clone, Serialize)]
pub struct Host {
    pub os: &'static str,
    pub arch: &'static str,
    pub filesystem: Filesystem,
}

/// Measured in a scratch directory. `None` means the probe could not decide.
#[derive(Debug, Clone, Serialize)]
pub struct Filesystem {
    pub case_sensitive: Option<bool>,
    pub unicode_preserving: Option<bool>,
    /// True when NFC and NFD spellings name two different files.
    pub unicode_distinct: Option<bool>,
    pub symlinks: Option<bool>,
}

/// Probes the filesystem holding `scratch`, which must exist and be writable.
pub fn observe(scratch: &Path) -> Result<Host> {
    let dir = TempDir::new_in(scratch)?;
    let root = dir.path();
    let write = |name: &str| std::fs::write(root.join(name), name).is_ok();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();

    let case_sensitive = write("Case").then(|| read("case").is_none());
    let (nfc, nfd) = ("\u{e9}.txt", "e\u{301}.txt");
    let wrote = write(nfc);
    let unicode_preserving = wrote.then(|| {
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_str() == Some(nfc))
    });
    let unicode_distinct = wrote.then(|| read(nfd).is_none());
    Ok(Host {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        filesystem: Filesystem {
            case_sensitive,
            unicode_preserving,
            unicode_distinct,
            symlinks: probe_symlink(root),
        },
    })
}

#[cfg(unix)]
fn probe_symlink(root: &Path) -> Option<bool> {
    Some(std::os::unix::fs::symlink("Case", root.join("link")).is_ok())
}

#[cfg(windows)]
fn probe_symlink(root: &Path) -> Option<bool> {
    Some(std::os::windows::fs::symlink_file("Case", root.join("link")).is_ok())
}

#[cfg(not(any(unix, windows)))]
fn probe_symlink(_root: &Path) -> Option<bool> {
    None
}

/// A private directory removed on drop.
pub struct TempDir(std::path::PathBuf);

impl TempDir {
    pub fn new() -> Result<Self> {
        Self::new_in(&std::env::temp_dir())
    }

    pub fn new_in(parent: &Path) -> Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = parent.join(format!(
            "zexplore-eval-{}-{nanos:x}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
