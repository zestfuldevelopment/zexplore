//! Which `definitions` and `references` requests ask for a name that is no symbol. This is decided
//! from the source alone, never from an answer.
use crate::request::{Operation, Request};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Definition,
    /// `type X` inside an import or export.
    Import,
    /// `mod x;`, whose body is another file.
    ModWithoutBody,
    /// `&'static str`, read as `static str`.
    StaticLifetime,
    Comment,
}

/// A line where a defining word stands before the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub kind: Kind,
    pub path: String,
    pub line: u64,
    pub text: String,
}

/// The words before a defined name, by the ending of the file's name.
fn keywords(ending: &str) -> &'static [&'static str] {
    match ending {
        "rs" => &[
            "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "union",
        ],
        "ts" | "tsx" | "mts" | "cts" => &[
            "function",
            "class",
            "interface",
            "type",
            "enum",
            "namespace",
            "const",
            "let",
            "var",
        ],
        "py" | "pyi" => &["def", "class"],
        _ => &[],
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// `text` without the white space at its end, if it has some there.
fn before_space(text: &str) -> Option<&str> {
    let trimmed = text.trim_end();
    (trimmed.len() < text.len()).then_some(trimmed)
}

/// `text` without the word `word` and the white space behind it.
fn before_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let before = before_space(text)?.strip_suffix(word)?;
    (!before.ends_with(is_word)).then_some(before)
}

/// The defining word before a name, and where it begins. `head` is all that is before the name.
/// Between them there may be `mut` or `r#`, and `function` may have a `*`.
fn defining_word(head: &str, keywords: &[&'static str]) -> Option<(usize, &'static str)> {
    let head = match head.strip_suffix("r#") {
        Some(head) => head,
        None => match before_word(head, "mut") {
            Some(before) if before.ends_with(char::is_whitespace) => before,
            _ => head,
        },
    };
    let mut head = before_space(head)?;
    if keywords.contains(&"function") {
        let without = head.strip_suffix('*').map(str::trim_end);
        head = without.filter(|h| h.ends_with("function")).unwrap_or(head);
    }
    keywords.iter().find_map(|word| {
        let before = head.strip_suffix(word)?;
        (!before.ends_with(is_word)).then_some((before.len(), *word))
    })
}

/// `head` ends where the braces of an `import` or `export` list begin.
fn opens_a_list(head: &str) -> bool {
    let mut head = head;
    // A default name and a comma may stand before the braces.
    if let Some(before) = head.trim_end().strip_suffix(',') {
        let before = before.trim_end();
        let without = before.trim_end_matches(is_word);
        if without.len() < before.len() {
            head = without;
        }
    }
    let Some(head) = before_space(head) else {
        return false;
    };
    let head = before_word_at_end(head, "type").unwrap_or(head);
    head.ends_with("import") || head.ends_with("export")
}

/// `text` without the word at its very end and the white space before that word.
fn before_word_at_end<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    before_space(text.strip_suffix(word)?)
}

/// `import type name from` or `export type name,`.
fn imports_a_type(line: &str, name: &str) -> bool {
    let after = |line: &str, word: &str| -> Option<String> {
        let rest = line.strip_prefix(word)?;
        let trimmed = rest.trim_start();
        (trimmed.len() < rest.len()).then(|| trimmed.to_string())
    };
    let list = after(line, "import").or_else(|| after(line, "export"));
    let Some(rest) = list.and_then(|rest| after(&rest, "type")) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(name) else {
        return false;
    };
    let rest = rest.trim_start();
    rest.starts_with(',') || rest.starts_with("from")
}

/// The lines of one file. A file in no supported language has none.
pub fn hits(path: &str, source: &str, name: &str) -> Vec<Hit> {
    let ending = path.rsplit_once('.').map_or("", |(_, e)| e);
    let keywords = keywords(ending);
    if keywords.is_empty() || name.is_empty() {
        return vec![];
    }
    let source = source.replace("\r\n", "\n");
    let mut found = vec![];
    for (at, _) in source.match_indices(name) {
        let end = at + name.len();
        if source[end..].starts_with(is_word) {
            continue;
        }
        let Some((start, word)) = defining_word(&source[..at], keywords) else {
            continue;
        };
        let line_start = source[..start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = source[end..].find('\n').map_or(source.len(), |i| end + i);
        let text = source[line_start..line_end].trim();
        let is_comment = ["//", "*", "/*"].iter().any(|s| text.starts_with(s))
            || (text.starts_with('#') && !text.starts_with("#["));
        let mut kind = Kind::Definition;
        if ending.ends_with("ts") || ending == "tsx" {
            if word == "type" {
                let open = source[..start].rfind('{');
                let in_braces = open > source[..start].rfind('}');
                if open.is_some_and(|open| in_braces && opens_a_list(&source[..open]))
                    || imports_a_type(text, name)
                {
                    kind = Kind::Import;
                }
            }
        } else if ending == "rs" {
            if word == "mod" && source[end..].trim_start().starts_with(';') {
                kind = Kind::ModWithoutBody;
            }
            if word == "static" && source[..start].ends_with('\'') {
                kind = Kind::StaticLifetime;
            }
        }
        if is_comment {
            kind = Kind::Comment;
        }
        found.push(Hit {
            kind,
            path: path.into(),
            line: source[..start].matches('\n').count() as u64 + 1,
            text: text.into(),
        });
    }
    found
}

/// The counted requests without a definition on any line, each with the lines that the scan would
/// have seen. `sources` are pairs of path and text.
pub fn without_definition(
    requests: &[Request],
    sources: &[(String, String)],
) -> BTreeMap<String, Vec<Hit>> {
    let mut found = BTreeMap::new();
    for request in requests {
        if !request.counted || request.operation == Operation::Search {
            continue;
        }
        let target = &request.body["target"];
        let name = target["name"].as_str().unwrap_or("");
        // A request with a path asks about the symbol that this file defines.
        let path = target["path"].as_str();
        let lines: Vec<Hit> = sources
            .iter()
            .filter(|(file, _)| path.is_none_or(|path| path == file))
            .flat_map(|(file, source)| hits(file, source, name))
            .collect();
        if lines.iter().all(|hit| hit.kind != Kind::Definition) {
            found.insert(request.id.clone(), lines);
        }
    }
    found
}

/// Fails unless the list of one repository names exactly the requests that the source shows.
pub fn agrees(
    listed: &BTreeMap<String, String>,
    found: &BTreeMap<String, Vec<Hit>>,
    requests: &[Request],
) -> Result<(), String> {
    let ids = requests.iter().map(|r| &r.id);
    let wrong: Vec<String> = ids
        .filter_map(
            |id| match (listed.contains_key(id), found.contains_key(id)) {
                (true, false) => Some(format!("{id} is left out, but the source defines its name")),
                (false, true) => Some(format!("{id} is not left out, and its name is no symbol")),
                _ => None,
            },
        )
        .collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}
