//! Searching files for text as it is written. Nothing here knows a language, so a match is not
//! evidence of an edge (EXP-ACC-002).
use memchr::{memchr_iter, memmem, memrchr};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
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
    // `start` is where the line begins. What is before `seen` was looked at already.
    let (mut line, mut start, mut seen) = (1, 0, 0);
    let matches = text.find_iter(bytes).take(most);
    let place = matches.map(|at| {
        line += memchr_iter(b'\n', &bytes[seen..at]).count() as u32;
        if let Some(end) = memrchr(b'\n', &bytes[seen..at]) {
            start = seen + end + 1;
        }
        seen = at;
        Position {
            line,
            column: (at - start) as u32 + 1,
        }
    });
    place.collect()
}

/// Names to look for as whole words. A name such as `foo-bar` has two, and a file has to have both.
#[derive(Default)]
pub struct Names {
    ascii: Vec<Vec<memmem::Finder<'static>>>,
    /// Python takes several spellings for one name, so these are compared in one form.
    other: Vec<BTreeSet<String>>,
}

impl Names {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a String>) -> Names {
        let mut found = Names::default();
        for name in names {
            let words = identifiers(name);
            if name.is_ascii() {
                let finder = |word: &String| memmem::Finder::new(word).into_owned();
                found.ascii.push(words.iter().map(finder).collect());
            } else {
                found.other.push(words);
            }
        }
        found
    }

    /// Whether the text has one of them. `None` if it could have one that would not be found.
    pub fn are_in(&self, bytes: &[u8]) -> Option<bool> {
        let encoding = Encoding::of(bytes, false);
        if matches!(encoding, Encoding::Wide | Encoding::Binary) {
            return None;
        }
        let has = |word: &memmem::Finder| {
            let mut matches = word.find_iter(bytes);
            matches.any(|at| is_word(bytes, at, at + word.needle().len()))
        };
        let has_all = |name: &Vec<_>| !name.is_empty() && name.iter().all(has);
        if self.ascii.iter().any(has_all) {
            return Some(true);
        }
        if self.other.is_empty() {
            return Some(false);
        }
        let in_text = identifiers(std::str::from_utf8(bytes).ok()?);
        let has_all = |name: &BTreeSet<_>| !name.is_empty() && name.is_subset(&in_text);
        Some(self.other.iter().any(has_all))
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
    until: Option<Instant>,
    look: impl Fn(&str, &[u8]) -> T + Sync,
) -> Vec<Looked<T>> {
    let is_late = || until.is_some_and(|until| Instant::now() >= until);
    let one = |(path, sha256): &(String, &Sha256)| {
        if is_late() {
            return Looked::Late;
        }
        let on_disk = std::fs::symlink_metadata(worktree.root.join(path));
        if on_disk.is_ok_and(|on_disk| on_disk.len() > LARGEST) {
            return Looked::TooLarge;
        }
        match worktree.bytes_until(path, sha256, until) {
            Some(bytes) if !is_late() => Looked::At(look(path, &bytes)),
            _ if is_late() => Looked::Late,
            _ => Looked::Changed,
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

    /// No limit can end the search of a file, so it must not look at the whole line again for each
    /// match.
    #[test]
    fn exp_res_004_many_matches_on_one_long_line_take_little_time() {
        let started = std::time::Instant::now();
        let line = vec![b'a'; 1 << 17];
        let found = places(&line, &memmem::Finder::new("a"), usize::MAX);
        assert_eq!(found.len(), line.len());
        let last = found.last().unwrap();
        assert_eq!((last.line, last.column), (1, 1 << 17));
        assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
    }

    /// Python takes these spellings for one name.
    #[test]
    fn exp_cov_003_a_name_is_found_in_every_unicode_spelling() {
        let has = |name: &str, text: &str| Names::new([&name.to_string()]).are_in(text.as_bytes());
        let (micro, mu) = ("\u{b5}s", "\u{3bc}s");
        let (composed, combining) = ("\u{e9}t\u{e9}", "e\u{301}te\u{301}");
        for (a, b) in [(micro, mu), (composed, combining), ("\u{211d}", "R")] {
            assert_eq!(has(a, &format!("x {a}.y")), Some(true), "{a}");
            assert_eq!(has(a, &format!("x {b}.y")), Some(true), "{a} as {b}");
            assert_eq!(has(a, &format!("x{a} {b}2")), Some(false), "{a}");
        }
        assert_eq!(has("a-\u{b5}s", "\u{b5}s and a"), Some(true));
        assert_eq!(has("a-\u{b5}s", "\u{b5}s"), Some(false));
    }

    #[test]
    fn exp_cov_002_a_file_that_cannot_be_read_as_text_was_not_searched() {
        let names =
            |names: &[&str]| Names::new(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        for bytes in [&b"\0run"[..], b"\xff\xfer\0u\0n\0"] {
            for name in ["+", "run", "\u{e9}"] {
                assert_eq!(names(&[name]).are_in(bytes), None, "{name}");
            }
        }
        assert_eq!(names(&["+"]).are_in(b"a + b"), Some(false));
        assert_eq!(names(&["run"]).are_in(b"\xe9 runs"), Some(false));
        // In Latin-1 one of the names can be found and the other cannot.
        assert_eq!(names(&["run", "\u{e9}"]).are_in(b"\xe9 run"), Some(true));
        assert_eq!(names(&["run", "\u{e9}"]).are_in(b"\xe9 runs"), None);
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
