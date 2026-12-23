//! Which declaration a name reaches from where it is used: ZEXP-61, input for EXP-ACC-002.

use zexplore_syntax::facts::{Binding, FileFacts, ScopeKind, Site, SiteKind};
use zexplore_syntax::lang::{Grammar, extract};

/// What `read` or `Read` means at a site: the nearest scope that binds it. A type's names are not seen
/// from the scopes inside it.
fn meaning(f: &FileFacts, site: &Site) -> &'static str {
    let mut scope = Some(site.scope);
    while let Some(id) = scope {
        let found = &f.scopes[id];
        // A Rust `let` is not seen before it ends.
        let seen = |b: &&Binding| !matches!(b, Binding::Local { from: Some(from), .. } if *from > site.name.at);
        if (found.kind != ScopeKind::Type || id == site.scope)
            && let Some(bound) = found.names.get(&site.name.text)
            && let Some(binding) = bound.iter().rfind(seen)
        {
            return match binding {
                Binding::Definition(_) => "def",
                Binding::Local { .. } => "local",
                Binding::Import(_) => "import",
            };
        }
        scope = found.parent;
    }
    "none"
}

/// The meaning of each call of `read`, in source order.
fn calls(grammar: Grammar, source: &str) -> Vec<&'static str> {
    let f = extract(grammar, source.as_bytes());
    assert_eq!(f.gaps.parse_errors, 0, "{source}");
    let mut sites: Vec<_> = f
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Call && s.name.text.eq_ignore_ascii_case("read"))
        .collect();
    sites.sort_by_key(|s| (s.name.at.line, s.name.at.column));
    sites.iter().map(|s| meaning(&f, s)).collect()
}

fn check(grammar: Grammar, before: &str, cases: &[(&str, &[&str])]) {
    for (body, expected) in cases {
        let source = format!("{before}{body}");
        assert_eq!(calls(grammar, &source), *expected, "{source}");
    }
}

#[test]
fn exp_acc_002_python_names_are_bound_where_python_binds_them() {
    let before = "def read():\n    pass\ndef run(items):\n";
    check(
        Grammar::Python,
        before,
        &[
            (
                "    a = lambda read: read()\n    return read()\n",
                &["local", "def"],
            ),
            (
                "    a = [read() for read in items]\n    return read()\n",
                &["local", "def"],
            ),
            (
                "    a = {read() for read in read()}\n    return read()\n",
                &["local", "def", "def"],
            ),
            (
                "    a = (x for x in items for read in x if read())\n    read()\n",
                &["local", "def"],
            ),
            (
                "    a = [(read := i) for i in items]\n    read()\n",
                &["local"],
            ),
            ("    if (read := items):\n        read()\n", &["local"]),
            ("    with items as read:\n        read()\n", &["local"]),
            (
                "    try:\n        pass\n    except E as read:\n        read()\n",
                &["local"],
            ),
            ("    global read\n    read = 1\n    read()\n", &["def"]),
            (
                "    match items:\n        case read:\n            read()\n",
                &["local"],
            ),
            (
                "    match items:\n        case [a, *read]:\n            read()\n",
                &["local"],
            ),
            (
                "    match items:\n        case {'k': 1, **read}:\n            read()\n",
                &["local"],
            ),
            (
                "    match items:\n        case P() as read:\n            read()\n",
                &["local"],
            ),
            (
                "    match items:\n        case P(read=c) if c:\n            read()\n",
                &["def"],
            ),
            (
                "    match items:\n        case read.value:\n            read()\n",
                &["def"],
            ),
        ],
    );
    check(
        Grammar::Python,
        "def read():\n    pass\n",
        &[
            ("def run(*read):\n    read()\n", &["local"]),
            ("def run(**read):\n    read()\n", &["local"]),
            ("def run(read=read()):\n    read()\n", &["def", "local"]),
        ],
    );
}

#[test]
fn exp_acc_002_rust_names_are_bound_where_rust_binds_them() {
    check(
        Grammar::Rust,
        "fn read() {}\n",
        &[
            (
                "fn run() { if let Some(read) = x { read(); } else { read(); } read(); }",
                &["local", "def", "def"],
            ),
            (
                "fn run() { if let Some(read) = read() { read(); } }",
                &["def", "local"],
            ),
            (
                "fn run() { while let Some(read) = read() { read(); } }",
                &["def", "local"],
            ),
            (
                "fn run() { v.map(|(read, b)| read()); read(); }",
                &["local", "def"],
            ),
            (
                "fn run() { v.map(|read| read()); read(); }",
                &["local", "def"],
            ),
            (
                "fn run() { for read in read() { read(); } }",
                &["def", "local"],
            ),
            (
                "fn run() { match x { Some(y) if y > read() => {} _ => {} } }",
                &["def"],
            ),
            (
                "fn run() { match x { Some(read) if read() => {} _ => {} } }",
                &["local"],
            ),
            (
                "fn first() { let read = read().unwrap(); read(); }",
                &["def", "local"],
            ),
            (
                "fn f() { read(); let read = 1; { read(); } }",
                &["def", "local"],
            ),
            (
                "fn f() { let Some(read) = read() else { return read() }; read(); }",
                &["def", "def", "local"],
            ),
            (
                "fn chain(x: bool) { if x && let Some(read) = read() { read(); } read(); }",
                &["def", "local", "def"],
            ),
            (
                "fn f() { if let Some(a) = b && let Some(read) = read() && read() {} }",
                &["def", "local"],
            ),
            ("fn Read() {} fn run(Read: fn()) { Read(); }", &["local"]),
            (
                "fn Read() {} fn run() { let Read = x; Read(); }",
                &["local"],
            ),
            ("fn run(S { read, b }: S) { read(); }", &["local"]),
        ],
    );
}

/// Whether a bare name in a pattern is a constant or variant, or a new local, is not
/// something one file can tell.
#[test]
fn exp_acc_002_a_bare_rust_pattern_may_name_a_constant() {
    let source = "use e::Red;\nfn f(c: C) { match c { Red => {} mut Blue => {} Green @ Other => {} } }\n\
                  fn g(Read: u32) { let x = Read; }\n";
    let f = extract(Grammar::Rust, source.as_bytes());
    assert_eq!(f.gaps.parse_errors, 0);
    let flag = |name: &str| {
        f.scopes
            .iter()
            .filter_map(|s| s.names.get(name))
            .flatten()
            .find_map(|b| match b {
                Binding::Local { or_constant, .. } => Some(*or_constant),
                _ => None,
            })
            .unwrap()
    };
    for (name, expected) in [
        ("Red", true),
        ("Blue", false),
        ("Green", false),
        ("Other", true),
        ("Read", false),
        ("x", false),
    ] {
        assert_eq!(flag(name), expected, "{name}");
    }
    // The pattern's own name is a site, so that the variant it may be gets its reference.
    assert!(
        f.sites
            .iter()
            .any(|s| s.name.text == "Red" && s.name.at.line == 2)
    );
}

#[test]
fn exp_acc_002_typescript_names_are_bound_where_typescript_binds_them() {
    check(
        Grammar::TypeScript,
        "function read() {}\n",
        &[
            (
                "function run() { const read = () => 1; read(); }",
                &["local"],
            ),
            (
                "function run() { for (let read = 0;;) { read(); } read(); }",
                &["local", "def"],
            ),
            ("function run() { for (read of xs) {} read(); }", &["def"]),
            ("const X = class { read() {} }; read();", &["def"]),
            (
                "const z = function read() { read(); }; read();",
                &["local", "def"],
            ),
            (
                "switch (a) { case 1: { const read = b; read(); } } read();",
                &["local", "def"],
            ),
        ],
    );
    // The local arrow is not a definition. The module's is, and so is a namespace's constant.
    let f = extract(
        Grammar::TypeScript,
        b"const a = () => 1;\nfunction run() { const b = () => a(); const c = function () {}; }\n\
          namespace N { export const d = () => 1; }\n",
    );
    let names: Vec<_> = f.definitions.iter().map(|d| d.name.text.as_str()).collect();
    assert_eq!(names, ["a", "run", "d"]);
}
