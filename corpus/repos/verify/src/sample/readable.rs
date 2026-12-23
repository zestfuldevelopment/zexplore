//! Which files zexplore can read (EXP-ACC-005). The copy that sample D asks
//! about holds only these. It goes by name, and by what the same document says about the bytes of
//! a data file.
//!
//! The list is the one published in `docs/design/graph-semantics.md`, under
//! "Data files". It is repeated here because this crate uses nothing of the
//! engine. A test compares it with the document.

/// Languages with a parser: the language, and whether `<` may open an element.
pub fn grammar(path: &str) -> Option<(&'static str, bool)> {
    match path.rsplit_once('.')?.1 {
        "rs" => Some(("rust", false)),
        "ts" | "mts" | "cts" => Some(("typescript", false)),
        "tsx" => Some(("typescript", true)),
        "py" | "pyi" => Some(("python", false)),
        _ => None,
    }
}

const EXTENSIONS: &str = "csv dic gitkeep keep md rst stderr stdout tsv txt typed cfg ini geojson \
    json jsonc jsonl lock toml yaml yml svg xml";

/// On the list as well, but not searched, so their bytes do not matter.
const NOT_SEARCHED: &str = "bmp ds_store eot gif ico jpeg jpg otf png tif tiff ttf webp woff woff2";

const NAMES: &str = "authors changelog codeowners contributing contributors readme .dockerignore \
    .eslintignore .git-blame-ignore-revs .gitattributes .gitignore .gitmodules .node-version \
    .npmignore .npmrc .nvmrc .prettierignore .python-version .coveragerc .editorconfig .flake8 \
    .prettierrc pipfile";

/// These can have a suffix, as in `LICENSE-MIT`.
const LICENCES: &str = "copying licence license notice";

fn has(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// Why the copy lacks a file, if it does. A file in a supported language stays
/// whatever it holds, because reading it is the engine's matter.
pub fn left_out(path: &str, bytes: &[u8]) -> Option<&'static str> {
    if !readable(path) {
        return Some("file");
    }
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    let searched = !extension.as_deref().is_some_and(|e| has(NOT_SEARCHED, e));
    if grammar(path).is_some() || !searched {
        return None;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Some("not UTF-8");
    };
    // UTF-16 text in ASCII letters is valid UTF-8 with a zero byte beside each letter.
    if bytes.contains(&0) {
        return Some("zero byte");
    }
    if text.starts_with("#!") {
        return Some("program");
    }
    let markup = ["svg", "xml"]
        .iter()
        .any(|e| extension.as_deref() == Some(e));
    (markup && !stands_alone(text)).then_some("XML with code or links")
}

/// The two published document types of SVG. Any other can add values from outside the file.
const SVG_TYPES: [&str; 2] = [
    r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.0//EN" "http://www.w3.org/TR/2001/REC-SVG-20010904/DTD/svg10.dtd">"#,
    r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#,
];

/// Whether XML or SVG holds no script, event handler or embedded HTML, and refers to no other
/// file. In doubt it says no.
fn stands_alone(text: &str) -> bool {
    let (mut rest, mut outside, mut styled) = (text, String::new(), false);
    while let Some(at) = rest.find('<') {
        outside.push_str(&rest[..at]);
        rest = &rest[at..];
        let closed_by = |open: &str, close: &str| {
            let inner = rest.strip_prefix(open)?;
            Some(inner.split_once(close))
        };
        if let Some(comment) = closed_by("<!--", "-->") {
            let Some((_, after)) = comment else {
                return false;
            };
            rest = after;
        } else if let Some(plain) = closed_by("<![CDATA[", "]]>") {
            let Some((plain, after)) = plain else {
                return false;
            };
            outside.push_str(plain);
            rest = after;
        } else if let Some(instruction) = closed_by("<?", "?>") {
            // Only the declaration of XML. Another one can load a file or run.
            match instruction {
                Some((what, after)) if what.starts_with("xml ") => rest = after,
                _ => return false,
            }
        } else {
            let Some(end) = tag_end(rest) else {
                return false;
            };
            let tag = &rest[..end];
            if !harmless(tag) {
                return false;
            }
            styled |= tag.to_lowercase().contains("style");
            rest = &rest[end..];
        }
    }
    outside.push_str(rest);
    !(styled && (outside.contains("&#") || loads(&outside)))
}

/// The length of the tag at the start of a text. A `>` between quotes does not end it.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match quote {
            Some(open) if open == c => quote = None,
            None if c == '>' => return Some(at + 1),
            None if matches!(c, '"' | '\'') => quote = Some(c),
            _ => {}
        }
    }
    None
}

fn harmless(tag: &str) -> bool {
    if tag.starts_with("<!") {
        let words: Vec<&str> = tag.split_whitespace().collect();
        let known = words.join(" ").replace('\'', "\"");
        return SVG_TYPES.contains(&known.as_str()) || words.len() == 2 && !tag.contains('[');
    }
    let local = |name: &str| name.rsplit(':').next().unwrap_or("").to_lowercase();
    let inner = tag
        .trim_start_matches(['<', '/'])
        .trim_end_matches(['>', '/']);
    let end = inner.find(|c: char| c.is_whitespace() || c == '/');
    let (element, mut rest) = inner.split_at(end.unwrap_or(inner.len()));
    let runs = ["script", "foreignobject", "handler", "listener", "include"];
    if runs.contains(&local(element).as_str()) {
        return false;
    }
    while let Some((name, after)) = rest.split_once('=') {
        let name = local(name.trim().trim_start_matches('/'));
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
        let Some((value, next)) = quote.and_then(|quote| after[1..].split_once(quote)) else {
            return false;
        };
        let elsewhere = match name.as_str() {
            "href" | "src" => !inside(value),
            "schemalocation" | "nonamespaceschemalocation" => true,
            _ => false,
        };
        // A character written as a number could hide an address.
        if name.starts_with("on") || elsewhere || value.contains("&#") || loads(value) {
            return false;
        }
        rest = next;
    }
    true
}

/// Whether an address points into the same file.
fn inside(address: &str) -> bool {
    let address = address.trim().trim_matches(['"', '\'']);
    address.is_empty() || address.starts_with('#')
}

/// Whether a style loads another file.
fn loads(style: &str) -> bool {
    let style = style.to_lowercase();
    let mut addresses = style.split("url(").skip(1);
    style.contains("@import")
        || addresses.any(|rest| !inside(rest.split(')').next().unwrap_or(rest)))
}

fn readable(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    if grammar(path).is_some() || has(NAMES, &name) {
        return true;
    }
    match name.rsplit_once('.') {
        Some((_, extension)) => {
            name != "cmakelists.txt" && (has(EXTENSIONS, extension) || has(NOT_SEARCHED, extension))
        }
        None => has(LICENCES, name.split('-').next().unwrap_or("")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn exp_acc_005_the_list_is_the_published_one() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let text = std::fs::read_to_string(root.join("docs/design/graph-semantics.md")).unwrap();
        let table = text.split("**The list.**").nth(1).unwrap();
        let rows = table
            .lines()
            .skip_while(|line| !line.starts_with("| ---"))
            .skip(1)
            .take_while(|line| line.starts_with('|'));
        let (mut extensions, mut names) = (BTreeSet::new(), BTreeSet::new());
        let mut not_searched = BTreeSet::new();
        for row in rows {
            let cells: Vec<&str> = row.split('|').collect();
            let extensions = match cells[1].trim() {
                "Not searched" => &mut not_searched,
                _ => &mut extensions,
            };
            for (cell, found) in [(cells[2], extensions), (cells[3], &mut names)] {
                found.extend(cell.split('`').skip(1).step_by(2).map(str::to_lowercase));
            }
        }
        // Two examples in the table are not entries.
        assert!(extensions.remove("cmakelists.txt") && names.remove("license-mit"));
        let set = |list: &str| -> BTreeSet<String> {
            list.split_whitespace().map(str::to_string).collect()
        };
        assert_eq!(extensions, set(EXTENSIONS));
        assert_eq!(not_searched, set(NOT_SEARCHED));
        assert_eq!(names, set(&format!("{NAMES} {LICENCES}")));
    }

    #[test]
    fn exp_acc_005_files_are_judged_by_name() {
        for path in [
            "a.rs",
            "b/c.tsx",
            "d.pyi",
            "LICENSE-MIT",
            "e/README",
            "f.MD",
            ".npmrc",
        ] {
            assert!(readable(path), "{path}");
        }
        for path in [
            "a.js",
            "b.sh",
            "Makefile",
            "CMakeLists.txt",
            "c.html",
            "d.ipynb",
            "x-LICENSE",
        ] {
            assert!(!readable(path), "{path}");
        }
    }

    #[test]
    fn exp_acc_005_a_data_file_must_be_text() {
        let png = b"\x89PNG\r\n";
        for path in ["file_png.txt", "LICENSE", "a.JSON", "b.svg"] {
            assert_eq!(left_out(path, png), Some("not UTF-8"), "{path}");
            assert_eq!(left_out(path, "é".as_bytes()), None, "{path}");
        }
        // Not searched, or read by a parser.
        for path in ["logo.png", "LOGO.PNG", "a.py", "b.ts"] {
            assert_eq!(left_out(path, png), None, "{path}");
        }
        assert_eq!(left_out("a.js", png), Some("file"));
        assert_eq!(left_out("run.txt", b"#!/bin/sh\n"), Some("program"));
        assert_eq!(left_out("a.txt", b"p\0a\0"), Some("zero byte"));
        assert_eq!(left_out("run.py", b"#!/usr/bin/python\n"), None);
    }

    #[test]
    fn exp_acc_005_xml_with_code_or_links_is_left_out() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"";
        for plain in [
            format!("{svg}><use xlink:href=\"#a\" fill=\"url(#b)\"/></svg>"),
            "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
             \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\"><svg/>"
                .into(),
            "<a><description c=\"parse\">parse_config, one script</description></a>".into(),
            "<?xml version=\"1.0\"?><!-- <script> --><doc>one = 1, url(a)</doc>".into(),
            format!("{svg}><a style=\"fill:url('#b')\" fill='url(\"#b\")' b=\"x > y\"/></svg>"),
            format!("{svg}><style><![CDATA[a {{ fill: url(#b) }}]]></style></svg>"),
            "<!DOCTYPE note><note/>".into(),
        ] {
            assert_eq!(left_out("a.xml", plain.as_bytes()), None, "{plain}");
        }
        for linked in [
            format!("{svg} onload=\"parse()\"/>"),
            format!("{svg} onload = \"parse()\"/>"),
            "<svg id=\"a\"onload=\"parse()\"/>".into(),
            "<svg/onload=\"parse()\"/>".into(),
            "<svg onload=parse()/>".into(),
            "<?php parse(); ?><svg/>".into(),
            "<?xml-stylesheet href=\"a.xsl\"?><svg/>".into(),
            "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://example.invalid/a.dtd\"><svg/>"
                .into(),
            "<!DOCTYPE svg [<!ENTITY a \"parse\">]><svg/>".into(),
            format!("{svg}><style>@import 'a.css';</style></svg>"),
            format!("{svg}><style>&#64;import 'a.css';</style></svg>"),
            format!("{svg}><a style=\"fill: URL(b.svg#a)\"/></svg>"),
            format!("{svg}><a style=\"fill: &#117;rl(b.svg#a)\"/></svg>"),
            format!("{svg}><x:Script>parse()</x:Script></svg>"),
            format!("{svg}><a b=\"c"),
            "<a><!-- no end".into(),
            format!("{svg}><script>parse()</script></svg>"),
            format!("{svg}><use href = \"b.svg#a\"/></svg>"),
            "<a xsi:schemaLocation=\"b c.xsd\"/>".into(),
            "<!DOCTYPE a SYSTEM \"a.dtd\"><a/>".into(),
        ] {
            let why = Some("XML with code or links");
            assert_eq!(left_out("a.svg", linked.as_bytes()), why, "{linked}");
            // The same words in another format mean nothing.
            assert_eq!(left_out("a.md", linked.as_bytes()), None, "{linked}");
        }
    }
}
