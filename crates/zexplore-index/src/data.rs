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
    /// JSON and TOML, whose strings can hold escapes such as `\u0061`.
    Escapes,
    /// The same, with tags that can say that a string is Base64.
    Yaml,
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
        &["geojson", "json", "jsonc", "jsonl", "toml"],
    ),
    (Format::Yaml, &["lock", "yaml", "yml"]),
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
    (Format::Escapes, &["pipfile"]),
    (Format::Yaml, &[".prettierrc"]),
];

/// The document types of SVG 1.0 and 1.1, which add no name of a program.
const SVG_TYPES: &[&str] = &[
    r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.0//EN" "http://www.w3.org/TR/2001/REC-SVG-20010904/DTD/svg10.dtd">"#,
    r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#,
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
    if bytes.starts_with(b"#!") {
        return None;
    }
    if format == Format::Binary {
        return Some(DataNames {
            names: BTreeSet::new(),
            decoded: true,
        });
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
        Format::Escapes | Format::Yaml => {
            if text.contains('\\') {
                let (text, clear) = unescape(&text);
                found.names.extend(identifiers(&text));
                found.decoded &= clear;
            }
            found.decoded &= format == Format::Escapes || !may_hold_base64(&text);
        }
        Format::Markup => {
            let markup = Markup::read(&text);
            if markup.code {
                return None;
            }
            found.names.extend(identifiers(&markup.text));
            found.names.extend(identifiers(&markup.without_tags));
            found.decoded &= !markup.unclear && markup.names_across_tags(&mut found.names);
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
    let mut found: BTreeSet<&str> = text.split(|c| !is_in_name(c)).collect();
    let parts: Vec<&str> = found.iter().flat_map(|name| name.split('$')).collect();
    found.extend(parts);
    found.remove("");
    let form = |name: &str| match name.is_ascii() {
        true => name.to_owned(),
        false => name.nfkc().collect(),
    };
    found.into_iter().map(form).collect()
}

/// Whether a character outside ASCII can stand for a part of an ASCII name: the form that
/// [`identifiers`] compares has a letter, a digit, `_` or `$` of ASCII in it.
pub fn may_spell_ascii(c: char) -> bool {
    let mut normal = std::iter::once(c).nfkc();
    normal.any(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
}

/// Whether a character can stand in a name. Zero-width joiners can in TypeScript.
pub fn is_in_name(c: char) -> bool {
    is_xid_continue(c) || matches!(c, '$' | '\u{200c}' | '\u{200d}')
}

/// Whether a YAML file may say that a string is Base64. The tag for that has several spellings, and
/// a directive can give it any other name.
fn may_hold_base64(text: &str) -> bool {
    let mut tags = text.split('!').skip(1);
    text.contains("%TAG")
        || tags.any(|rest| {
            let tag = rest.split_whitespace().next().unwrap_or("");
            tag.contains("binary") || tag.contains('%')
        })
}

/// Whether an inserted value touches a name, so that the two form another one: `ma%(rest)s`.
fn joins_values(text: &str) -> bool {
    [("%(", ")s"), ("${", "}")].iter().any(|(open, close)| {
        text.match_indices(open).any(|(at, _)| {
            let after = text[at..]
                .find(close)
                .map(|end| &text[at + end + close.len()..]);
            text[..at].chars().next_back().is_some_and(is_in_name)
                || after.is_some_and(|rest| rest.starts_with(is_in_name) || rest.starts_with(open))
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
            // With spaces before the line end or an empty line after it, TOML joins the lines and
            // YAML does not.
            clear &= line.len() == rest.len();
            let next = line.strip_prefix("\r\n").unwrap_or(&line[1..]);
            let next = next.trim_start_matches([' ', '\t']);
            clear &= !next.starts_with(['\n', '\r']);
            rest = next.trim_start_matches([' ', '\t', '\n', '\r']);
            continue;
        }
        // Older YAML ends a line at these too.
        clear &= !matches!(kind, '\u{85}' | '\u{2028}' | '\u{2029}');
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
    /// Where something was left out of `without_tags`.
    cuts: Vec<usize>,
    /// The file has a script, an event handler or embedded HTML, or refers to another file.
    code: bool,
    /// The file declares an entity, uses one that XML does not define, or ends inside a tag.
    unclear: bool,
}

impl Markup {
    fn read(text: &str) -> Markup {
        let mut markup = Markup {
            unclear: text.contains("<!ENTITY"),
            ..Markup::default()
        };
        let mut rest = text;
        while let Some(at) = rest.find('<') {
            markup.add(&rest[..at], true);
            rest = &rest[at..];
            markup.cuts.push(markup.without_tags.len());
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = past(comment, "-->");
            } else if let Some(plain) = rest.strip_prefix("<![CDATA[") {
                let end = plain.find("]]>").unwrap_or(plain.len());
                markup.text.push_str(&plain[..end]);
                markup.without_tags.push_str(&plain[..end]);
                markup.cuts.push(markup.without_tags.len());
                rest = past(plain, "]]>");
            } else if let Some(instruction) = rest.strip_prefix("<?") {
                // `<?xml-stylesheet` loads another file, and `<?php` runs.
                markup.code |= !instruction.starts_with("xml ");
                rest = past(instruction, "?>");
            } else {
                let end = tag_end(rest).unwrap_or_else(|| {
                    markup.unclear = true;
                    rest.len()
                });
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
        self.unclear |= !known;
        self.text.push_str(&decoded);
        if outside_tags {
            self.without_tags.push_str(&decoded);
        }
    }

    /// Adds every name that starts or ends at a tag. In `<a>other</a><b>ma<i/>in</b>` the text of
    /// `b` is `main`, and the whole text reads `othermain`. It does not work out which parts belong
    /// to one element, and adds all of them. False if there are too many.
    fn names_across_tags(&self, names: &mut BTreeSet<String>) -> bool {
        const MOST: usize = 32;
        let text = &self.without_tags;
        let mut cuts = self.cuts.as_slice();
        while let Some(&first) = cuts.first() {
            let start = text[..first].rfind(|c| !is_in_name(c));
            let start = start.map_or(0, |at| {
                at + text[at..].chars().next().map_or(0, char::len_utf8)
            });
            let end = text[first..]
                .find(|c| !is_in_name(c))
                .map_or(text.len(), |at| first + at);
            let here = cuts.partition_point(|cut| *cut <= end);
            let mut ends: Vec<usize> = cuts[..here].to_vec();
            cuts = &cuts[here..];
            ends.extend([start, end]);
            ends.sort_unstable();
            ends.dedup();
            if ends.len() > MOST {
                return false;
            }
            for (at, from) in ends.iter().enumerate() {
                for to in &ends[at + 1..] {
                    names.extend(identifiers(&text[*from..*to]));
                }
            }
        }
        true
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

/// The length of the tag at the start of a text, if it ends. A `>` between quotes does not end it.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(at + 1),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    None
}

/// Whether a tag runs a script, embeds HTML, handles an event or refers to another file. In doubt it
/// does. So does a document type outside the file, because it can add values, except for the two
/// that are known.
fn runs_code(tag: &str) -> bool {
    if tag.starts_with("<!") {
        let outside = tag.contains("SYSTEM") || tag.contains("PUBLIC");
        let words: Vec<&str> = tag.split_ascii_whitespace().collect();
        return outside && !SVG_TYPES.contains(&words.join(" ").replace('\'', "\"").as_str());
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
        let refers = matches!(name.as_str(), "href" | "src") && !stays_inside(&value)
            || matches!(
                name.as_str(),
                "schemalocation" | "nonamespaceschemalocation"
            );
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
