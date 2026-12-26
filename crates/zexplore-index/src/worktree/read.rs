//! Reading one file, and noticing when it changes meanwhile.
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

use sha2::{Digest, Sha256 as Hasher};

use super::stamp::{self, Stamp};
use crate::budget::Budget;
use crate::snapshot::Sha256;

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub(crate) fn sha256(bytes: &[u8]) -> Sha256 {
    Sha256::try_from(hex(&Hasher::digest(bytes))).expect("a digest is hexadecimal")
}

/// The name that Git would give these bytes.
pub(crate) enum ObjectHasher {
    Sha1(sha1::Sha1),
    Sha256(Hasher),
}

impl ObjectHasher {
    pub fn new(format: &str, length: u64) -> Option<ObjectHasher> {
        let mut hasher = match format {
            "sha1" => ObjectHasher::Sha1(sha1::Sha1::new()),
            "sha256" => ObjectHasher::Sha256(Hasher::new()),
            _ => return None,
        };
        hasher.update(format!("blob {length}\0").as_bytes());
        Some(hasher)
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            ObjectHasher::Sha1(hasher) => hasher.update(bytes),
            ObjectHasher::Sha256(hasher) => hasher.update(bytes),
        }
    }

    fn finish(self) -> String {
        match self {
            ObjectHasher::Sha1(hasher) => hex(&hasher.finalize()),
            ObjectHasher::Sha256(hasher) => hex(&hasher.finalize()),
        }
    }
}

pub(crate) fn object_name(format: &str, bytes: &[u8]) -> Option<String> {
    let mut hasher = ObjectHasher::new(format, bytes.len() as u64)?;
    hasher.update(bytes);
    Some(hasher.finish())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Contents {
    pub sha256: Sha256,
    /// Git's name for the same bytes, if it was asked for.
    pub object: Option<String>,
    pub stamp: Stamp,
    /// Whether an equal stamp later means equal bytes.
    pub settled: bool,
}

/// Opens a regular file and nothing else. A link that replaced the file is not followed, and a
/// pipe does not block.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::other("not a regular file"))
    }
}

struct CheckedRead<'a, R> {
    input: R,
    budget: Option<&'a Budget>,
}

impl<R: Read> Read for CheckedRead<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self.budget {
            Some(budget) => budget.read(&mut self.input, bytes),
            None => self.input.read(bytes),
        }
    }
}

pub(crate) fn bytes(path: &Path, budget: Option<&Budget>) -> io::Result<Vec<u8>> {
    let mut file = open(path)?;
    let expected = file.metadata()?.len();
    let mut bytes = Vec::new();
    let input = &mut file;
    CheckedRead { input, budget }
        .take(expected)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != expected || file.metadata()?.len() != expected {
        return Err(io::Error::other("file size changed during the read"));
    }
    Ok(bytes)
}

fn read_once(
    path: &Path,
    format: Option<&str>,
    budget: Option<&Budget>,
) -> io::Result<Option<Contents>> {
    let now = SystemTime::now();
    let mut file = open(path)?;
    let flushed = stamp::flush_mapped_writes(&file);
    let before = file.metadata()?;
    let (stamp, expected) = (Stamp::of(&before), before.len());
    let mut object = format.and_then(|format| ObjectHasher::new(format, expected));
    let (mut hasher, mut length) = (Hasher::new(), 0);
    let mut buffer = [0; 1 << 14];
    let input = &mut file;
    let mut read = CheckedRead { input, budget }.take(expected);
    loop {
        let n = match read.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        length += n as u64;
        hasher.update(&buffer[..n]);
        if let Some(object) = &mut object {
            object.update(&buffer[..n]);
        }
    }
    let steady = length == expected && Stamp::of(&file.metadata()?) == stamp;
    Ok(steady.then(|| Contents {
        sha256: Sha256::try_from(hex(&hasher.finalize())).expect("a digest is hexadecimal"),
        object: object.map(ObjectHasher::finish),
        settled: flushed && stamp.is_settled(now),
        stamp,
    }))
}

/// `None` if the file could not be read, or kept changing while it was read.
pub(crate) fn contents(
    path: &Path,
    format: Option<&str>,
    budget: Option<&Budget>,
) -> Option<Contents> {
    (0..3)
        .find_map(|_| read_once(path, format, budget).transpose())?
        .ok()
}

/// The target as text. Windows writes `\`, and one link has to give one digest on every host.
pub(crate) fn link_target(path: &Path) -> Option<Vec<u8>> {
    let target = std::fs::read_link(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(target.into_os_string().into_vec())
    }
    #[cfg(not(unix))]
    {
        Some(target.to_str()?.replace('\\', "/").into_bytes())
    }
}
