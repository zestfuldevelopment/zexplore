//! Files that hold no code, and the names in them (EXP-COV-003).
//!
//! A data file calls nothing, but it can name a symbol: `tool = "pkg.cli:main"` runs `main`. So a
//! search for uses looks for the name here too. See "Data files" in docs/design/graph-semantics.md,
//! which publishes the list of files. Every search here may find too much, and never too little: a
//! name found by mistake makes an answer partial, and a missed one would make it wrong.
use std::collections::BTreeSet;
use unicode_ident::is_xid_continue;
use unicode_normalization::UnicodeNormalization;

/// The names in one data file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataNames {
    /// Every whole identifier in the file, in the form that [`identifiers`] gives it.
    pub names: BTreeSet<String>,
    /// False if a name could be there in a form that was not decoded.
    pub decoded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    /// Compared as written.
    Text,
    /// Settings that can insert one value into another, as in `%(name)s`.
    Ini,
    /// JSON, TOML and YAML, whose strings can hold escapes such as `\u0061`.
    Escapes,
    /// XML and SVG, with references such as `&#97;`. Some of them hold scripts.
    Markup,
    /// Images and fonts. They are not searched.
    Binary,
}

const EXTENSIONS: &[(Format, &[&str])] = &[
    (
        Format::Text,
        &[
            "csv", "dic", "keep", "gitkeep", "md", "rst", "stderr", "stdout", "tsv", "txt", "typed",
        ],
    ),
    (Format::Ini, &["cfg", "ini"]),
    (
        Format::Escapes,
        &[
            "geojson", "json", "jsonc", "jsonl", "lock", "toml", "yaml", "yml",
        ],
    ),
    (Format::Markup, &["svg", "xml"]),
    (
        Format::Binary,
        &[
            "bmp", "ds_store", "eot", "gif", "ico", "jpeg", "jpg", "otf", "png", "tif", "tiff",
            "ttf", "webp", "woff", "woff2",
        ],
    ),
];

/// Whole file names, in lower case. They come before the extension.
const NAMES: &[(Format, &[&str])] = &[
    (
        Format::Text,
        &[
            ".dockerignore",
            ".eslintignore",
            ".git-blame-ignore-revs",
            ".gitattributes",
            ".gitignore",
            ".gitmodules",
            ".node-version",
            ".npmignore",
            ".npmrc",
            ".nvmrc",
            ".prettierignore",
            ".python-version",
            "authors",
            "changelog",
            "codeowners",
            "contributing",
            "contributors",
            "readme",
        ],
    ),
    (Format::Ini, &[".coveragerc", ".editorconfig", ".flake8"]),
    (Format::Escapes, &[".prettierrc", "pipfile"]),
];

/// A licence often has a suffix and no extension, as in `LICENSE-MIT`.
const LICENCES: &[&str] = &["copying", "licence", "license", "notice"];

/// Text files by their extension that are programs.
const CODE: &[&str] = &["cmakelists.txt"];

fn format(path: &str) -> Option<Format> {
    let name = path.rsplit('/').next()?.to_lowercase();
    let find = |table: &[(Format, &[&str])], key: &str| {
        let row = table.iter().find(|(_, keys)| keys.contains(&key));
        row.map(|(format, _)| *format)
    };
    if CODE.contains(&name.as_str()) {
        return None;
    }
    find(NAMES, &name).or_else(|| match name.rsplit_once('.') {
        Some((_, extension)) => find(EXTENSIONS, extension),
        None => LICENCES
            .contains(&name.split('-').next()?)
            .then_some(Format::Text),
    })
}

/// Whether a file counts as a data file by its path. [`names`] can still find a script in it.
pub fn is_listed(path: &str) -> bool {
    format(path).is_some()
}

/// The names in a data file, or `None` if the file is not one: its path is not on the list, it is
/// XML or SVG that runs something or refers to another file, or it starts with `#!`.
pub fn names(path: &str, bytes: &[u8]) -> Option<DataNames> {
    let format = format(path)?;
    if format == Format::Binary {
        return Some(DataNames {
            names: BTreeSet::new(),
            decoded: true,
        });
    }
    if bytes.starts_with(b"#!") {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    // UTF-16 text in ASCII letters is valid UTF-8 with a NUL beside each letter.
    let mut found = DataNames {
        names: BTreeSet::new(),
        decoded: matches!(text, std::borrow::Cow::Borrowed(_)) && !bytes.contains(&0),
    };
    found.names.extend(identifiers(&text));
    match format {
        Format::Text | Format::Binary => {}
        Format::Ini => found.decoded &= !joins_values(&text),
        Format::Escapes => {
            if text.contains('\\') {
                let (text, clear) = unescape(&text);
                found.names.extend(identifiers(&text));
                found.decoded &= clear;
            }
            // YAML can hold a string as Base64.
            found.decoded &= !text.contains("!!binary") && !text.contains("2002:binary");
        }
        Format::Markup => {
            let markup = Markup::read(&text);
            if markup.code {
                return None;
            }
            found.names.extend(identifiers(&markup.text));
            found.names.extend(identifiers(&markup.without_tags));
            found.decoded &= !markup.unknown_entity;
        }
    }
    Some(found)
}

/// The whole identifiers in a text, in Unicode form NFKC. Python compares names in that form, and in
/// the other languages it can only match too much.
///
/// `$` belongs to a name in TypeScript and separates names in most data files, so `$a` gives both
/// `$a` and `a`. To look a symbol up, take the identifiers of its name. A file may use the symbol if
/// it has all of them. A name such as `foo-bar` has two.
pub fn identifiers(text: &str) -> BTreeSet<String> {
    // Zero-width joiners can stand inside a TypeScript name.
    let inside = |c: char| is_xid_continue(c) || matches!(c, '$' | '\u{200c}' | '\u{200d}');
    let mut found: BTreeSet<&str> = text.split(|c| !inside(c)).collect();
    let parts: Vec<&str> = found.iter().flat_map(|name| name.split('$')).collect();
    found.extend(parts);
    found.remove("");
    let form = |name: &str| match name.is_ascii() {
        true => name.to_owned(),
        false => name.nfkc().collect(),
    };
    found.into_iter().map(form).collect()
}

fn in_name(c: Option<char>) -> bool {
    c.is_some_and(|c| is_xid_continue(c) || c == '$')
}

/// Whether an inserted value touches a name, so that the two form another one: `ma%(rest)s`.
fn joins_values(text: &str) -> bool {
    [("%(", ")s"), ("${", "}")].iter().any(|(open, close)| {
        text.match_indices(open).any(|(at, _)| {
            let after = text[at..]
                .find(close)
                .map(|end| &text[at + end + close.len()..]);
            in_name(text[..at].chars().next_back())
                || after.is_some_and(|rest| in_name(rest.chars().next()) || rest.starts_with(open))
        })
    })
}

/// Decodes the escapes of JSON, TOML and YAML everywhere in a text, also outside strings that can
/// hold them. That is safe, because a quote or a line end always stands between a backslash that is
/// plain text and the next string. So a broken file needs no parser, and neither do comments.
///
/// The flag is false if the formats read an escape differently.
fn unescape(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut clear = true;
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let Some(kind) = rest.chars().next() else {
            break;
        };
        // A backslash at the end of a line joins the next line to this one.
        let line = rest.trim_start_matches([' ', '\t']);
        if line.starts_with(['\n', '\r']) {
            // With spaces before the line end, TOML joins the lines and YAML does not.
            clear &= line.len() == rest.len();
            rest = line.trim_start();
            continue;
        }
        let after = &rest[kind.len_utf8()..];
        let digits = match kind {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            // Every other escape stands for a character that is in no name.
            _ => {
                out.push(' ');
                rest = after;
                continue;
            }
        };
        let Some((unit, mut tail)) = hex(after, digits) else {
            out.push('\\');
            continue;
        };
        let mut code = unit;
        // JSON writes a character above U+FFFF as two halves.
        if (0xD800..0xDC00).contains(&unit)
            && let Some((low, end)) = tail.strip_prefix("\\u").and_then(|low| hex(low, 4))
            && (0xDC00..0xE000).contains(&low)
        {
            code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
            tail = end;
        }
        out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
        rest = tail;
    }
    out.push_str(rest);
    (out, clear)
}

fn hex(text: &str, digits: usize) -> Option<(u32, &str)> {
    let number = text.get(..digits)?;
    let valid = number.bytes().all(|b| b.is_ascii_hexdigit());
    Some((
        u32::from_str_radix(number, 16).ok().filter(|_| valid)?,
        &text[digits..],
    ))
}

/// What a reader of XML makes of a text.
#[derive(Default)]
struct Markup {
    /// The text and tags without comments, with references decoded.
    text: String,
    /// The same without tags, because `ma<b/>in` reads as `main`.
    without_tags: String,
    /// The file has a script, an event handler or embedded HTML, or refers to another file.
    code: bool,
    /// The file declares an entity, or uses one that XML does not define.
    unknown_entity: bool,
}

impl Markup {
    fn read(text: &str) -> Markup {
        let mut markup = Markup {
            unknown_entity: text.contains("<!ENTITY"),
            ..Markup::default()
        };
        let mut rest = text;
        while let Some(at) = rest.find('<') {
            markup.add(&rest[..at], true);
            rest = &rest[at..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = past(comment, "-->");
            } else if let Some(plain) = rest.strip_prefix("<![CDATA[") {
                let end = plain.find("]]>").unwrap_or(plain.len());
                markup.text.push_str(&plain[..end]);
                markup.without_tags.push_str(&plain[..end]);
                rest = past(plain, "]]>");
            } else if let Some(instruction) = rest.strip_prefix("<?") {
                // `<?xml-stylesheet` loads another file, and `<?php` runs.
                markup.code |= !instruction.starts_with("xml ");
                rest = past(instruction, "?>");
            } else {
                let end = tag_end(rest);
                markup.code |= runs_code(&rest[..end]);
                markup.add(&rest[..end], false);
                rest = &rest[end..];
            }
        }
        markup.add(rest, true);
        markup.code |= style_leaves(&markup.without_tags);
        markup
    }

    fn add(&mut self, raw: &str, outside_tags: bool) {
        let (decoded, known) = decode(raw);
        self.unknown_entity |= !known;
        self.text.push_str(&decoded);
        if outside_tags {
            self.without_tags.push_str(&decoded);
        }
    }
}

/// Decodes the references of XML. The flag is false if one is not defined by XML itself.
fn decode(raw: &str) -> (String, bool) {
    let mut decoded = String::with_capacity(raw.len());
    let mut known = true;
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let Some((name, after)) = rest.split_once(';') else {
            known = false;
            break;
        };
        let number = name
            .strip_prefix('#')
            .and_then(|n| match n.strip_prefix('x') {
                Some(n) => u32::from_str_radix(n, 16).ok(),
                None => n.parse().ok(),
            });
        if let Some(c) = number.and_then(char::from_u32) {
            decoded.push(c);
        } else {
            known &= matches!(name, "amp" | "lt" | "gt" | "quot" | "apos");
            decoded.push(' ');
        }
        rest = after;
    }
    decoded.push_str(rest);
    (decoded, known)
}

fn past<'a>(text: &'a str, end: &str) -> &'a str {
    text.split_once(end).map_or("", |(_, rest)| rest)
}

/// The length of the tag at the start of a text. A `>` between quotes does not end it.
fn tag_end(text: &str) -> usize {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return at + 1,
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    text.len()
}

/// Whether a tag runs a script, embeds HTML, handles an event or refers to another file. In doubt it
/// does. A document type is not one of them: an entity from it is reported where it is used.
fn runs_code(tag: &str) -> bool {
    if tag.starts_with("<!") {
        return false;
    }
    let local = |name: &str| name.rsplit(':').next().unwrap_or(name).to_lowercase();
    let mut rest = tag.trim_start_matches(['<', '/']);
    let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '/' | '>'));
    let (element, attributes) = rest.split_at(end.unwrap_or(rest.len()));
    let elements = ["script", "foreignobject", "handler", "listener", "include"];
    if elements.contains(&local(element).as_str()) {
        return true;
    }
    rest = attributes;
    while let Some((name, after)) = rest.split_once('=') {
        let name = local(name.trim().trim_start_matches('/'));
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            // XML requires quotes.
            return true;
        };
        let Some((value, next)) = after[1..].split_once(quote) else {
            return true;
        };
        let value = decode(value).0;
        let refers = matches!(name.as_str(), "href" | "src") && !stays_inside(&value);
        if name.starts_with("on") || refers || style_leaves(&value) {
            return true;
        }
        rest = next;
    }
    false
}

/// Whether an address points into the same file or holds a plain picture itself.
fn stays_inside(address: &str) -> bool {
    let address: String = address.split_ascii_whitespace().collect();
    let address = address.to_ascii_lowercase();
    let picture = address.strip_prefix("data:image/");
    address.is_empty()
        || address.starts_with('#')
        || picture.is_some_and(|kind| !kind.starts_with("svg"))
}

/// Whether a style loads another file.
fn style_leaves(style: &str) -> bool {
    let style = style.to_ascii_lowercase();
    let mut addresses = style.split("url(").skip(1);
    style.contains("@import")
        || addresses.any(|rest| {
            let address = rest.split(')').next().unwrap_or(rest);
            !stays_inside(address.trim().trim_matches(['"', '\'']))
        })
}
