//! Names in files that hold no code (EXP-COV-003). `main` is always the name to find, and `domain`
//! the similar one that must not count.
use zexplore_index::data::{identifiers, is_listed, names};

fn holds(path: &str, text: &str, name: &str) -> bool {
    let found = names(path, text.as_bytes()).unwrap_or_else(|| panic!("{path} is not a data file"));
    assert!(found.decoded, "{path}: {text}");
    found.names.contains(name)
}

#[test]
fn exp_cov_003_a_name_counts_only_as_a_whole_identifier() {
    for (path, text) in [
        ("pyproject.toml", r#"tool = "pkg.cli:main""#),
        ("package.json", r#"{"main": 1}"#),
        ("docs/README.md", "Call `main()` first."),
        ("setup.cfg", "console_scripts =\n    tool = pkg.cli:main"),
        ("a.yml", "run: python -c 'import cli; cli.main()'"),
        ("a.xml", "<entry class='pkg.main'/>"),
        ("LICENSE-MIT", "main"),
    ] {
        assert!(holds(path, text, "main"), "{path}");
        let similar = text.replace("main", "domain");
        assert!(!holds(path, &similar, "main"), "{path}: {similar}");
    }
}

#[test]
fn exp_cov_003_escapes_are_decoded_in_json_toml_and_yaml() {
    for (path, text) in [
        ("a.json", r#"{"run": "pkg.cli:ma\u0069n"}"#),
        ("a.json", r#"{"ma\u0069n": 1}"#),
        // The escape before the name ends the letter `n` that stands next to it.
        ("a.json", r#"{"run": "\nmain"}"#),
        // Two backslashes are one, and the escape after them still counts.
        ("a.json", r#"{"run": "\\\u006dain"}"#),
        // Neither a comment nor an unfinished file hides the name.
        (
            "tsconfig.json",
            "// a \\ comment\n{\"run\": \"ma\\u0069n\", ",
        ),
        ("a.toml", r#"run = "ma\U00000069n""#),
        ("a.toml", "a = 'C:\\'\nrun = \"ma\\u0069n\""),
        ("a.toml", "run = \"\"\"ma\\\n    in\"\"\""),
        ("a.yaml", r#"run: "ma\x69n""#),
        ("a.yaml", "run: \"ma\\\r\n  in\""),
        // TOML drops spaces, tabs and line ends after the backslash, and no other white space.
        ("a.toml", "run = \"\"\"other\\\n\u{a0}ma\\u0069n\"\"\""),
    ] {
        assert!(holds(path, text, "main"), "{path}: {text}");
    }
    // Text that is no escape stays, and Markdown is compared as written.
    assert!(holds("a.toml", r"home = 'C:\users\main'", "main"));
    assert!(!holds("a.md", r"ma\u0069n", "main"));
    // A character above U+FFFF, in two halves.
    assert!(holds("a.json", r#""\ud835\udc65""#, "x"));
    // Halves that do not belong together are no reason to fail.
    assert!(holds("a.json", r#""\ud835\u0061 main \ud835""#, "main"));
}

#[test]
fn exp_cov_003_xml_is_read_as_xml_reads_it() {
    for text in [
        "<a run='ma&#105;n'/>",
        "<a>ma&#x69;n</a>",
        "<a>ma<!-- no -->in</a>",
        "<a>ma<b t='>'/>in</a>",
        "<a>ma<![CDATA[in]]></a>",
        "<a><![CDATA[<!--]]>ma&#105;n<!-- --></a>",
        "<?xml version='1.0'?><a>main &amp; more</a>",
        // The text of `b` is the name, whatever stands beside `b`.
        "<r><a>other</a><b>ma<i/>in</b></r>",
        "<r><b>ma<i/>in</b><a>other</a></r>",
        "<r>other<b>m<i>a</i>i<i>n</i></b>other</r>",
        "<r>other<!-- no -->ma&#105;n</r>",
    ] {
        assert!(holds("a.xml", text, "main"), "{text}");
    }
}

#[test]
fn exp_cov_003_a_picture_that_runs_or_loads_something_is_not_data() {
    for plain in [
        r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1"><path d="M0 0"/></svg>"#,
        r##"<svg><use xlink:href="#a"/><rect fill="url(#b)" style="fill:url('#b')"/></svg>"##,
        "<svg><style>.a { fill: url(#b); }</style><!-- <script> --></svg>",
        "<svg><image href='data:image/png;base64,AAAA'/></svg>",
        "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\"\n  \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\"><svg/>",
        "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.0//EN' 'http://www.w3.org/TR/2001/REC-SVG-20010904/DTD/svg10.dtd'><svg/>",
        "<!DOCTYPE svg><svg/>",
    ] {
        assert!(names("a.svg", plain.as_bytes()).is_some(), "{plain}");
    }
    for text in [
        "<svg><script>main()</script></svg>",
        "<svg><svg:script href='a.js'/></svg>",
        "<svg onload='main()'/>",
        "<svg><a\nONCLICK = 'main()'/></svg>",
        "<svg><a href='javascript:main()'/></svg>",
        "<svg><a href='java&#9;script:main()'/></svg>",
        "<svg><foreignObject/></svg>",
        "<svg><use href='other.svg#a'/></svg>",
        "<svg><image href='data:image/svg+xml,main'/></svg>",
        "<svg><style>@import 'a.css';</style></svg>",
        "<svg><rect style='fill:url(a.svg#b)'/></svg>",
        "<svg><rect id=a onclick=main()/></svg>",
        "<svg><xi:include href='#a'/></svg>",
        "<?xml-stylesheet href='a.xsl'?><svg/>",
        "<!DOCTYPE svg SYSTEM 'a.dtd'><svg/>",
        // The public name says SVG, and the file that is read is another one.
        "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.1//EN' 'local.dtd'><svg/>",
        "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.0//EN' 'http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd'><svg/>",
        "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.1//EN' 'http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd' [<!ATTLIST a b CDATA 'c'>]><svg/>",
        "<r xmlns:xsi='x' xsi:noNamespaceSchemaLocation='local.xsd'/>",
        "<r xmlns:xsi='x' xsi:schemaLocation='x local.xsd'/>",
        "<?php main(); ?>",
    ] {
        assert!(names("a.svg", text.as_bytes()).is_none(), "{text}");
    }
}

/// A name could be there and was not found, so an answer must not be complete.
#[test]
fn exp_cov_003_what_was_not_decoded_is_reported() {
    let utf16: Vec<u8> = "main".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let cases: [(&str, &[u8]); 16] = [
        ("a.txt", &utf16),
        ("a.md", b"caf\xe9"),
        ("a.yaml", b"run: !!binary bWFpbg=="),
        ("a.yaml", b"run: !<tag:yaml.org,2002:binary> bWFpbg=="),
        (
            "a.yaml",
            b"%TAG !y! tag:yaml.org,2002:\n--- !y!binary bWFpbg==",
        ),
        (
            "a.yaml",
            b"%TAG !y! tag:yaml.org,2002:bin\n--- !y!ary bWFpbg==",
        ),
        ("a.yaml", b"run: !!bin%61ry bWFpbg=="),
        // YAML and TOML read these differently.
        ("a.toml", b"run = \"\"\"ma\\  \n in\"\"\""),
        ("a.yaml", b"run: \"other\\\n\n  ma\\u0069n\""),
        ("a.yaml", b"run: \"ma\\\xe2\x80\xa8in\""),
        ("a.xml", b"<a>ma</a><b main"),
        ("a.xml", b"<!DOCTYPE a [<!ENTITY m \"ma\">]><a>&m;in</a>"),
        ("a.xml", b"<a>&m;in</a>"),
        ("setup.cfg", b"run = ma%(rest)s"),
        ("setup.cfg", b"run = %(rest)sin"),
        ("a.ini", b"run = %(a)s%(b)s"),
    ];
    for (path, bytes) in cases {
        let found = names(path, bytes).unwrap();
        assert!(
            !found.decoded,
            "{path}: {:?}",
            String::from_utf8_lossy(bytes)
        );
    }
    assert!(
        names("a.ini", b"format = %(asctime)s %(name)s: main")
            .unwrap()
            .decoded
    );
}

#[test]
fn exp_cov_003_only_listed_files_are_data() {
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "a/b/package.json",
        "README",
        "README.MD",
        "LICENSE",
        "LICENSE-APACHE",
        "LICENSE.txt",
        ".gitignore",
        ".github/CODEOWNERS",
        "py.typed",
        "a.PNG",
        ".DS_Store",
        "tests/fail.stderr",
    ] {
        assert!(is_listed(path), "{path}");
    }
    for path in [
        "a.ipynb",
        "a.html",
        "a.vue",
        "a.svelte",
        "a.mdx",
        "a.js",
        "a.mjs",
        "a.sh",
        "a.snap",
        "CMakeLists.txt",
        "Makefile",
        "Dockerfile",
        "justfile",
        "install",
        "a.po",
        "a.json5",
        "a.zip",
        "a.pdf",
        "a.rs",
        "a.py",
        "a.ts",
        "license-check.sh",
        "txt",
        "",
    ] {
        assert!(!is_listed(path), "{path}");
        assert_eq!(names(path, b"main"), None, "{path}");
    }
    assert_eq!(names("run.txt", b"#!/bin/sh\nmain"), None);
    assert_eq!(names("run.png", b"#!/bin/sh\nmain"), None);
    // A picture is not searched.
    let picture = names("a.png", b"main").unwrap();
    assert!(picture.names.is_empty() && picture.decoded);
}

#[test]
fn exp_cov_003_names_are_compared_in_one_unicode_form() {
    let is = |text: &str, expected: &[&str]| {
        let found: Vec<String> = identifiers(text).into_iter().collect();
        assert_eq!(found, expected, "{text}");
    };
    // Python reads the ligature as `fi`. An accent can be one character or two.
    is("\u{fb01}le", &["file"]);
    is("cafe\u{301}", &["caf\u{e9}"]);
    is("caf\u{e9}", &["caf\u{e9}"]);
    is("$on", &["$on", "on"]);
    is("${on}", &["$", "on"]);
    is("#secret", &["secret"]);
    is("foo-bar", &["bar", "foo"]);
    is(" .,", &[]);
}
