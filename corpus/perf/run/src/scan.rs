//! An exact search of the same files, which shares no code with the engine. The rules for what
//! can be searched are those of `search` in docs/architecture.md.
use memchr::memmem;
use std::path::Path;

/// A larger file is not searched.
pub const LARGEST: u64 = 16 << 20;

/// A path with `/`, a line and a byte column, both from 1.
pub type Place = (String, u64, u64);

/// Every file below `root` with its path relative to it, sorted by the bytes of the path. Links are
/// left out.
pub fn files(root: &Path) -> Result<Vec<String>, String> {
    let (mut folders, mut found) = (vec![(root.to_path_buf(), String::new())], vec![]);
    while let Some((folder, within)) = folders.pop() {
        let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
        for entry in std::fs::read_dir(&folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            let name = name.to_str().ok_or("a file name is not text")?;
            // Joined with `/` here, so that the paths are those of an answer on every host.
            let path = format!("{within}{name}");
            let kind = entry.file_type().map_err(failed)?;
            if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The first `most` places of `text`, in the order of the files.
pub fn search(root: &Path, text: &str, most: usize) -> Result<Vec<Place>, String> {
    let finder = memmem::Finder::new(text);
    let mut places = vec![];
    for path in files(root)? {
        if places.len() >= most {
            break;
        }
        let file = root.join(&path);
        let failed = |e: std::io::Error| format!("{}: {e}", file.display());
        if std::fs::metadata(&file).map_err(failed)?.len() > LARGEST {
            continue;
        }
        let bytes = std::fs::read(&file).map_err(failed)?;
        if !can_search(&path, &bytes, text) {
            continue;
        }
        let (mut line, mut start, mut seen) = (1, 0, 0);
        for at in finder.find_iter(&bytes).take(most - places.len()) {
            let between = &bytes[seen..at];
            line += between.iter().filter(|b| **b == b'\n').count() as u64;
            if let Some(end) = between.iter().rposition(|b| *b == b'\n') {
                start = seen + end + 1;
            }
            seen = at;
            places.push((path.clone(), line, (at - start) as u64 + 1));
        }
    }
    Ok(places)
}

/// The files that hold code, by the ending of their name.
pub const CODE: [&str; 7] = ["rs", "ts", "mts", "cts", "tsx", "py", "pyi"];

/// Nothing is found in UTF-16 or UTF-32 with a byte order mark, or in a file with a zero byte that
/// holds no code. Only ASCII text is found in one that is not UTF-8.
fn can_search(path: &str, bytes: &[u8], text: &str) -> bool {
    let marks: [&[u8]; 3] = [b"\xff\xfe", b"\xfe\xff", b"\0\0\xfe\xff"];
    if marks.iter().any(|mark| bytes.starts_with(mark)) {
        return false;
    }
    let is_code = path
        .rsplit_once('.')
        .is_some_and(|(_, e)| CODE.contains(&e));
    if !is_code && bytes.contains(&0) {
        return false;
    }
    text.is_ascii() || std::str::from_utf8(bytes).is_ok()
}
