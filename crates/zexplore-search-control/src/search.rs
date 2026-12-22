//! Fixed-string search with ripgrep's libraries.

use grep_regex::RegexMatcherBuilder;
use grep_searcher::{
    BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkContextKind, SinkMatch,
};
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

pub const MAX_MATCHES: usize = 200;
pub const MAX_BYTES: usize = 32_000;
const CONTEXT: usize = 3;
/// Kept free for the closing notices, which count towards `MAX_BYTES`.
const RESERVED: usize = 200;

/// Searches the files below `root` whose relative path starts with `prefix`.
///
/// A match is a matching line. Lines read `path:line:text`, or `path-line-text`
/// for context, with `--` between groups, as ripgrep prints them.
pub fn search(root: &Path, text: &str, prefix: Option<&str>) -> Result<String, String> {
    if text.is_empty() {
        return Err("text is empty".into());
    }
    if text.contains(['\n', '\r']) {
        return Err("text must be on one line".into());
    }
    let prefix = relative(root, prefix.unwrap_or(""))?;
    let matcher = RegexMatcherBuilder::new()
        .fixed_strings(true)
        .line_terminator(Some(b'\n'))
        .build(text)
        .map_err(|e| format!("text cannot be searched for: {e}"))?;
    let (files, mut unread) = files(root, &prefix);
    if files.is_empty() && unread == 0 {
        return Ok("No searchable file has a path starting with path_prefix.\n".into());
    }

    let mut searcher = SearcherBuilder::new()
        .line_number(true)
        .before_context(CONTEXT)
        .after_context(CONTEXT)
        .binary_detection(BinaryDetection::quit(0))
        .build();
    let mut out = Output::default();
    for (name, path) in files {
        out.path = name;
        out.last_line = None;
        out.pending.clear();
        if searcher.search_path(&matcher, &path, &mut out).is_err() {
            unread += 1;
        }
        if out.cut.is_some() {
            break;
        }
    }
    let Output {
        mut text,
        matches,
        cut,
        ..
    } = out;
    if matches == 0 && cut.is_none() {
        text.push_str("No matches.\n");
    }
    if unread > 0 {
        text.push_str(&format!("[{unread} files or folders could not be read.]\n"));
    }
    match cut {
        Some(Cut::Matches) => {
            text.push_str(&format!(
                "[Output cut at {MAX_MATCHES} matches. There are more.]\n"
            ));
        }
        Some(Cut::Bytes) => {
            close(&mut text);
        }
        None => {}
    }
    Ok(text)
}

/// At most `room` bytes from the start of `text`, never splitting a character.
fn start(text: &str, room: usize) -> &str {
    let mut end = room.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn close(text: &mut String) {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "[Output cut at {MAX_BYTES} bytes. There is more.]\n"
    ));
}

/// Applies the byte limit to text that did not come from [`search`], such as
/// an error that repeats part of the request.
pub fn bounded(text: String) -> String {
    if text.len() <= MAX_BYTES {
        return text;
    }
    let mut text = start(&text, MAX_BYTES - RESERVED).to_string();
    close(&mut text);
    text
}

/// The prefix relative to the root. It is compared with paths found below the
/// root and never opened, so it cannot lead anywhere else.
fn relative(root: &Path, prefix: &str) -> Result<String, String> {
    let given = prefix.replace('\\', "/");
    let root = slashes(root);
    let rest = match given.strip_prefix(&root) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.trim_start_matches('/'),
        _ => given.as_str(),
    };
    let mut rest = rest;
    while let Some(shorter) = rest.strip_prefix("./") {
        rest = shorter;
    }
    let rest = if rest == "." { "" } else { rest };
    let absolute = rest.starts_with('/') || rest.as_bytes().get(1) == Some(&b':');
    if absolute || rest.split('/').any(|part| part == "..") {
        return Err("path_prefix must stay inside the repository".into());
    }
    Ok(rest.into())
}

fn slashes(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// Regular files in path order. Links are not followed. As in ripgrep, hidden
/// files and files listed in the repository's own ignore files are left out.
/// Settings from outside the repository are not used.
///
/// Also returns how many entries could not be read.
fn files(root: &Path, prefix: &str) -> (Vec<(String, PathBuf)>, usize) {
    let walk = WalkBuilder::new(root)
        .follow_links(false)
        .parents(false)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .build();
    let (mut found, mut unread) = (Vec::new(), 0);
    for entry in walk {
        let Ok(entry) = entry else {
            unread += 1;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.into_path();
        let name = slashes(path.strip_prefix(root).unwrap_or(&path));
        if name.starts_with(prefix) {
            found.push((name, path));
        }
    }
    found.sort();
    (found, unread)
}

enum Cut {
    Matches,
    Bytes,
}

#[derive(Default)]
struct Output {
    text: String,
    matches: usize,
    cut: Option<Cut>,
    path: String,
    /// Last line printed from this file.
    last_line: Option<u64>,
    /// Lines before a match, held back until that match is printed.
    pending: Vec<(u64, String)>,
}

impl Output {
    /// Adds one line. False once the output is full.
    fn line(&mut self, number: u64, mark: char, text: &str) -> bool {
        let joined = self.last_line.is_some_and(|last| last + 1 == number);
        let gap = if joined || self.text.is_empty() {
            ""
        } else {
            "--\n"
        };
        let line = format!("{gap}{}{mark}{number}{mark}{text}\n", self.path);
        self.last_line = Some(number);
        let room = MAX_BYTES - RESERVED - self.text.len();
        if line.len() <= room {
            self.text.push_str(&line);
            return true;
        }
        self.text.push_str(start(&line, room));
        self.cut = Some(Cut::Bytes);
        false
    }
}

fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches(['\n', '\r'])
        .into()
}

impl Sink for Output {
    type Error = std::io::Error;

    fn matched(&mut self, _: &Searcher, found: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        if self.matches == MAX_MATCHES {
            self.cut = Some(Cut::Matches);
            return Ok(false);
        }
        for (number, text) in std::mem::take(&mut self.pending) {
            if !self.line(number, '-', &text) {
                return Ok(false);
            }
        }
        self.matches += 1;
        let number = found.line_number().unwrap_or(0);
        Ok(self.line(number, ':', &shown(found.bytes())))
    }

    fn context(&mut self, _: &Searcher, line: &SinkContext<'_>) -> Result<bool, Self::Error> {
        let (number, text) = (line.line_number().unwrap_or(0), shown(line.bytes()));
        if matches!(line.kind(), SinkContextKind::Before) {
            self.pending.push((number, text));
            return Ok(true);
        }
        Ok(self.line(number, '-', &text))
    }
}
