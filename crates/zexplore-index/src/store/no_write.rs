//! Takes write access to a test's directory away: on Unix by the mode, on Windows by a rule that
//! denies everyone. The tests of the store include this file, and so do the tests of the engine.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// The directory has no write access until this is dropped.
pub struct NoWrite {
    dir: PathBuf,
    files: bool,
}

impl NoWrite {
    /// With `files`, the files that are in the directory cannot be written either. `None` if this
    /// user can write all the same, as root on Unix can.
    pub fn of(dir: &Path, files: bool) -> Option<NoWrite> {
        let there: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        deny(dir, &there, files);
        let guard = NoWrite {
            dir: dir.into(),
            files,
        };
        let probe = dir.join("probe");
        let writes = |path: &PathBuf| File::options().write(true).open(path).is_ok();
        if File::create(&probe).is_err() && !(files && there.iter().any(writes)) {
            return Some(guard);
        }
        drop(guard);
        let _ = fs::remove_file(probe);
        // A rule that does not hold would let the test pass without testing anything.
        if cfg!(windows) {
            panic!("writing is still possible");
        }
        eprintln!("skipped: this user can write to a read-only directory");
        None
    }
}

impl Drop for NoWrite {
    fn drop(&mut self) {
        allow(&self.dir, self.files);
    }
}

#[cfg(unix)]
fn mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(unix)]
fn deny(dir: &Path, there: &[PathBuf], files: bool) {
    for path in there.iter().filter(|_| files) {
        mode(path, 0o400).unwrap();
    }
    mode(dir, 0o500).unwrap();
}

// No panic here: it runs while a failed test unwinds.
#[cfg(unix)]
fn allow(dir: &Path, files: bool) {
    let _ = mode(dir, 0o700);
    if files {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let _ = mode(&entry.path(), 0o600);
        }
    }
}

#[cfg(windows)]
fn icacls(dir: &Path, how: &str, rule: &str) -> bool {
    let run = std::process::Command::new("icacls")
        .arg(dir)
        .args([how, rule])
        .output();
    run.is_ok_and(|out| out.status.success())
}

/// `S-1-1-0` is Everyone, also an administrator. Denied are adding and removing files, and with
/// `files` also writing to them and to their times, which they inherit.
#[cfg(windows)]
fn deny(dir: &Path, _: &[PathBuf], files: bool) {
    let rule = if files {
        "*S-1-1-0:(OI)(CI)(WD,AD,WEA,WA,DE,DC)"
    } else {
        "*S-1-1-0:(WD,AD,DC)"
    };
    assert!(icacls(dir, "/deny", rule), "icacls /deny {rule}");
}

#[cfg(windows)]
fn allow(dir: &Path, _: bool) {
    let _ = icacls(dir, "/remove:d", "*S-1-1-0");
}
