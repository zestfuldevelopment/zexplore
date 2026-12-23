//! Searching files for text as it is written. Nothing here knows a language, so a match is not
//! evidence of an edge (EXP-ACC-002).
use memchr::{memchr_iter, memmem, memrchr};
use std::sync::atomic::{AtomicUsize, Ordering};
use zexplore_index::data::{identifiers, is_in_name};
use zexplore_index::snapshot::Sha256;
use zexplore_index::worktree::Worktree;
use zexplore_syntax::facts::Position;

/// A larger file is not searched.
pub const LARGEST: u64 = 16 << 20;

/// How the bytes of a file can be read as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// Only ASCII text can be found in it.
    Other,
    /// UTF-16 or UTF-32 with a byte order mark. It is text, and nothing can be found in it.
    Wide,
    /// It has a zero byte, so it is not text.
    Binary,
}

impl Encoding {
    /// A zero byte is allowed in source code.
    pub fn of(bytes: &[u8], is_code: bool) -> Encoding {
        let marks: [&[u8]; 3] = [b"\xff\xfe", b"\xfe\xff", b"\0\0\xfe\xff"];
        if marks.iter().any(|mark| bytes.starts_with(mark)) {
            Encoding::Wide
        } else if !is_code && bytes.contains(&0) {
            Encoding::Binary
        } else if std::str::from_utf8(bytes).is_ok() {
            Encoding::Utf8
        } else {
            Encoding::Other
        }
    }

    /// Whether text that is in the file would be found.
    pub fn can_find(self, text: &str) -> bool {
        match self {
            Encoding::Utf8 => true,
            Encoding::Other => text.is_ascii(),
            Encoding::Wide | Encoding::Binary => false,
        }
    }
}

/// Where the text is, from the start of the file, at most `most` times. Matches do not overlap.
pub fn places(bytes: &[u8], text: &memmem::Finder, most: usize) -> Vec<Position> {
    let (mut line, mut start) = (1, 0);
    let matches = text.find_iter(bytes).take(most);
    let place = matches.map(|at| {
        line += memchr_iter(b'\n', &bytes[start..at]).count() as u32;
        if let Some(end) = memrchr(b'\n', &bytes[start..at]) {
            start += end + 1;
        }
        Position {
            line,
            column: (at - start) as u32 + 1,
        }
    });
    place.collect()
}

/// Names to look for as whole words. A name such as `foo-bar` has two, and a file has to have both.
pub struct Names(Vec<Vec<memmem::Finder<'static>>>);

impl Names {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a String>) -> Names {
        let words = |name: &'a String| {
            let words = identifiers(name).into_iter();
            words
                .map(|word| memmem::Finder::new(&word).into_owned())
                .collect()
        };
        Names(names.into_iter().map(words).collect())
    }

    /// Whether the text has one of them. `None` if it could have one that would not be found.
    pub fn are_in(&self, bytes: &[u8]) -> Option<bool> {
        let encoding = Encoding::of(bytes, false);
        let mut words = self.0.iter().flatten();
        let can_find = |word: &memmem::Finder| {
            let word = std::str::from_utf8(word.needle()).expect("it was made from text");
            encoding.can_find(word)
        };
        if !words.all(can_find) {
            return None;
        }
        let has = |word: &memmem::Finder| {
            let mut matches = word.find_iter(bytes);
            matches.any(|at| is_word(bytes, at, at + word.needle().len()))
        };
        let has_all = |name: &Vec<_>| !name.is_empty() && name.iter().all(has);
        Some(self.0.iter().any(has_all))
    }
}

/// Whether no name goes on before or after these bytes. `$` also separates names, as in a shell
/// script.
fn is_word(bytes: &[u8], first: usize, end: usize) -> bool {
    // A character has at most four bytes.
    let before = String::from_utf8_lossy(&bytes[first.saturating_sub(4)..first]);
    let after = String::from_utf8_lossy(&bytes[end..bytes.len().min(end + 4)]);
    let goes_on = |c: Option<char>| c.is_some_and(|c| c != '$' && is_in_name(c));
    !goes_on(before.chars().next_back()) && !goes_on(after.chars().next())
}

/// What became of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Looked<T> {
    At(T),
    TooLarge,
    /// These are not the bytes that were indexed any more.
    Changed,
    /// The time was up before its turn.
    Late,
}

/// Looks at the bytes of files, on up to eight threads. The results are in the order of the files.
pub fn look_at<T: Send>(
    worktree: &Worktree,
    files: &[(String, &Sha256)],
    is_late: impl Fn() -> bool + Sync,
    look: impl Fn(&str, &[u8]) -> T + Sync,
) -> Vec<Looked<T>> {
    let one = |(path, sha256): &(String, &Sha256)| {
        if is_late() {
            return Looked::Late;
        }
        let on_disk = std::fs::symlink_metadata(worktree.root.join(path));
        if on_disk.is_ok_and(|on_disk| on_disk.len() > LARGEST) {
            return Looked::TooLarge;
        }
        match worktree.bytes(path, sha256) {
            Some(bytes) => Looked::At(look(path, &bytes)),
            None => Looked::Changed,
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    if threads == 1 || files.len() < 64 {
        return files.iter().map(one).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let turns = std::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)));
        let mine = turns.map_while(|i| files.get(i).map(|file| (i, one(file))));
        mine.collect::<Vec<_>>()
    };
    let mut done: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let parts = threads.into_iter();
        let parts = parts.map(|part| part.join().expect("the work does not panic"));
        parts.flatten().collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, looked)| looked).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(bytes: &[u8], text: &str) -> Vec<(u32, u32)> {
        let places = places(bytes, &memmem::Finder::new(text), 9);
        places.iter().map(|p| (p.line, p.column)).collect()
    }

    #[test]
    fn exp_plat_003_places_count_lines_and_bytes() {
        assert_eq!(
            at(b"ab ab\r\n\n\xc3\xa9ab\nab", "ab"),
            [(1, 1), (1, 4), (3, 3), (4, 1)]
        );
        assert_eq!(at(b"aaaaa", "aa"), [(1, 1), (1, 3)]);
        assert_eq!(at(b"A\na", "a"), [(2, 1)]);
        assert_eq!(at("x\n\u{4e2d}\u{e9}".as_bytes(), "\u{e9}"), [(2, 4)]);
        assert_eq!(at(b"", "a"), []);
    }

    #[test]
    fn exp_cov_003_a_name_is_found_as_a_whole_word() {
        let has = |name: &str, bytes: &[u8]| Names::new([&name.to_string()]).are_in(bytes);
        for text in [
            "run",
            "x run",
            "$run",
            "a-run.b",
            "run$",
            "runs run",
            "\u{2026}run\u{2026}",
        ] {
            assert_eq!(has("run", text.as_bytes()), Some(true), "{text}");
        }
        for text in ["", "runs", "_run", "\u{e9}run", "run\u{e9}", "Run"] {
            assert_eq!(has("run", text.as_bytes()), Some(false), "{text}");
        }
        assert_eq!(has("foo-bar", b"foo-bar"), Some(true));
        assert_eq!(has("foo-bar", b"foo"), Some(false));
        // Latin-1 is not decoded, and neither are UTF-16 and binary files.
        assert_eq!(has("run", b"\xe9 run"), Some(true));
        assert_eq!(has("\u{e9}t\u{e9}", b"\xe9t\xe9"), None);
        assert_eq!(has("run", b"\xff\xfer\0u\0n\0"), None);
        assert_eq!(has("run", b"\0run"), None);
    }
}
