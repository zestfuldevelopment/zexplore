//! EXP-COST-004: the control arm's tool, driven over stdio as an agent does.

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Repo(PathBuf);

impl Repo {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(root.canonicalize().unwrap())
    }

    fn send(&self, lines: &[String]) -> Vec<Value> {
        let mut server = Command::new(env!("CARGO_BIN_EXE_zexplore-search-control"))
            .arg(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = server.stdin.take().unwrap();
        stdin.write_all(lines.join("\n").as_bytes()).unwrap();
        drop(stdin);
        let out = server.wait_with_output().unwrap();
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The tool's text and whether it reported an error.
    fn call(&self, arguments: Value) -> (String, bool) {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "search_literal", "arguments": arguments}});
        let result = self.send(&[request.to_string()])[0]["result"].clone();
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        (text, result["isError"].as_bool().unwrap())
    }

    fn find(&self, text: &str) -> String {
        let (found, failed) = self.call(json!({ "text": text }));
        assert!(!failed, "{found}");
        found
    }
}

#[test]
fn exp_cost_004_results_are_literal_sorted_and_have_context() {
    let repo = Repo::new(
        "plain",
        &[
            ("b.rs", "x\n"),
            (
                "a/z.rs",
                "1\n2\n3\n4\nfoo.bar(\n6\n7\n8\n9\n10\n11\n12\n13\nfoo.bar(\r\n15",
            ),
            ("a.rs", "foo.bar(\nfoo.bar(\nFOO.BAR(\nfooxbar(\n"),
        ],
    );
    let expected = "\
a.rs:1:foo.bar(
a.rs:2:foo.bar(
a.rs-3-FOO.BAR(
a.rs-4-fooxbar(
--
a/z.rs-2-2
a/z.rs-3-3
a/z.rs-4-4
a/z.rs:5:foo.bar(
a/z.rs-6-6
a/z.rs-7-7
a/z.rs-8-8
--
a/z.rs-11-11
a/z.rs-12-12
a/z.rs-13-13
a/z.rs:14:foo.bar(
a/z.rs-15-15
";
    assert_eq!(repo.find("foo.bar("), expected);
    assert_eq!(repo.find("absent"), "No matches.\n");
}

#[test]
fn exp_cost_004_repeated_queries_are_byte_identical() {
    let files: Vec<_> = (0..300)
        .map(|i| (format!("d{}/f{i}.rs", i % 7), "needle\n"))
        .collect();
    let files: Vec<_> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let repo = Repo::new("repeat", &files);
    let first = repo.find("needle");
    for _ in 0..10 {
        assert_eq!(repo.find("needle"), first);
    }
}

#[test]
fn exp_cost_004_output_stops_at_200_matches_and_says_so() {
    let notice = "[Output cut at 200 matches. There are more.]\n";
    let exact = Repo::new("exact", &[("a.txt", &"hit\n".repeat(200))]);
    let found = exact.find("hit");
    assert_eq!(found.matches(":hit").count(), 200);
    assert!(!found.contains("cut"), "200 matches are complete");

    let over = Repo::new(
        "over",
        &[
            ("a.txt", &"hit\n".repeat(150)),
            ("b.txt", &"hit\n".repeat(51)),
        ],
    );
    let found = over.find("hit");
    assert_eq!(found.matches(":hit").count(), 200);
    assert!(
        found.ends_with(&format!("b.txt:50:hit\n{notice}")),
        "{found}"
    );
}

#[test]
fn exp_cost_004_output_stops_at_32000_bytes_and_says_so() {
    let notice = "[Output cut at 32000 bytes. There is more.]\n";
    // Many lines, and one line that is too long by itself. The accents check
    // that a cut never splits a character.
    let many = format!("hit {}\n", "é".repeat(500)).repeat(100);
    for (name, text) in [
        ("lines", many),
        ("line", format!("hit {}\n", "é".repeat(40_000))),
    ] {
        let found = Repo::new(name, &[("a.txt", &text)]).find("hit");
        assert!(
            found.len() <= 32_000 && found.len() > 31_000,
            "{}",
            found.len()
        );
        assert!(found.ends_with(notice));
        assert!(!found.contains('\u{fffd}'));
    }
}

/// Every reply keeps the limit, not just those that list matches.
#[test]
fn exp_cost_004_the_byte_limit_holds_for_every_reply() {
    let repo = Repo::new("replies", &[("a.rs", "hit\n")]);
    let long = "é".repeat(20_000);
    let (text, failed) = repo.call(json!({"text": "A.b", "path_prefix": "a".repeat(32_000)}));
    assert_eq!(
        text,
        "No searchable file has a path starting with path_prefix.\n"
    );
    assert!(!failed);
    let mut unknown = json!({"text": "hit"});
    unknown[&long] = json!(1);
    for arguments in [
        json!({"text": long}),
        json!({"text": "hit", "path_prefix": long}),
        json!({"text": "hit", "path_prefix": format!("../{long}")}),
        json!({"text": {"a": long}}),
        json!(long),
        unknown.clone(),
    ] {
        let (text, _) = repo.call(arguments);
        assert!(text.len() <= 32_000, "{}", text.len());
        assert!(!text.contains('\u{fffd}'));
    }
    let (text, failed) = repo.call(unknown);
    assert!(failed && text.ends_with("[Output cut at 32000 bytes. There is more.]\n"));
}

#[test]
fn exp_cost_004_a_prefix_selects_paths_and_stays_inside() {
    let repo = Repo::new(
        "inside",
        &[
            ("src/a.rs", "hit\n"),
            ("src2/b.rs", "hit\n"),
            ("c.rs", "hit\n"),
        ],
    );
    let within = |prefix: &str| repo.call(json!({"text": "hit", "path_prefix": prefix}));
    assert_eq!(within("src/").0, "src/a.rs:1:hit\n");
    assert_eq!(within("./src/").0, "src/a.rs:1:hit\n");
    assert_eq!(
        within(&format!("{}/src/", repo.0.display())).0,
        "src/a.rs:1:hit\n"
    );
    assert_eq!(within("src").0, "src/a.rs:1:hit\n--\nsrc2/b.rs:1:hit\n");
    assert_eq!(within(".").0, within("").0);
    assert!(within("nowhere/").0.starts_with("No searchable file"));
    std::fs::write(repo.0.parent().unwrap().join("outside.txt"), "hit SECRET\n").unwrap();
    for outside in ["..", "../", "src/../../", "/etc/", "C:/", "../outside.txt"] {
        let (text, failed) = within(outside);
        assert!(failed && !text.contains("SECRET"), "{outside}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn exp_cost_004_links_do_not_lead_outside() {
    use std::os::unix::fs::symlink;
    let outside = Repo::new("link-target", &[("secret.txt", "hit SECRET\n")]);
    let repo = Repo::new("links", &[("a.rs", "hit\n")]);
    symlink(&outside.0, repo.0.join("dir")).unwrap();
    symlink(outside.0.join("secret.txt"), repo.0.join("file.txt")).unwrap();
    assert_eq!(repo.find("hit"), "a.rs:1:hit\n");
    for prefix in ["dir/", "dir", "file.txt", "dir/secret.txt"] {
        let (text, _) = repo.call(json!({"text": "hit", "path_prefix": prefix}));
        assert!(!text.contains("SECRET"), "{prefix}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_reported_and_the_rest_is_searched() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new("unread", &[("a.rs", "hit\n"), ("shut/b.rs", "hit\n")]);
    let mode =
        |m| std::fs::set_permissions(repo.0.join("shut"), PermissionsExt::from_mode(m)).unwrap();
    mode(0o000);
    let readable = std::fs::read_dir(repo.0.join("shut")).is_ok(); // As root.
    let found = repo.find("hit");
    mode(0o755);
    if !readable {
        assert_eq!(
            found,
            "a.rs:1:hit\n[1 files or folders could not be read.]\n"
        );
    }
}

#[test]
fn files_are_chosen_as_ripgrep_does() {
    let repo = Repo::new(
        "chosen",
        &[
            (".gitignore", "built/\n"),
            ("built/x.js", "hit\n"),
            (".hidden", "hit\n"),
            ("binary", "\0hit\n"),
            ("a.rs", "hit\n"),
        ],
    );
    assert_eq!(repo.find("hit"), "a.rs:1:hit\n");
}

#[test]
fn bad_arguments_are_tool_errors() {
    let repo = Repo::new("bad", &[("a.rs", "hit\n")]);
    for arguments in [
        json!({}),
        json!({"text": ""}),
        json!({"text": "a\nb"}),
        json!({"text": 1}),
        json!({"text": "hit", "regex": true}),
    ] {
        assert!(repo.call(arguments.clone()).1, "{arguments}");
    }
}

#[test]
fn the_protocol_handshake_offers_one_tool_and_the_agreed_guidance() {
    let repo = Repo::new("hello", &[("a.rs", "x\n")]);
    let request = |id: u32, method: &str, params: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
    };
    let replies = repo.send(&[
        request(1, "initialize", json!({"protocolVersion": "2025-06-18"})),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        request(2, "tools/list", json!({})),
        request(3, "resources/list", json!({})),
        "not json".into(),
        request(4, "ping", json!({})),
    ]);
    assert_eq!(replies.len(), 5, "a notification gets no reply");
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        replies[0]["result"]["instructions"],
        "Use `search_literal` first when you need to find code in this repository."
    );
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(
        (tools.len(), &tools[0]["name"]),
        (1, &json!("search_literal"))
    );
    assert_eq!(replies[2]["error"]["code"], -32601);
    assert_eq!(replies[3]["error"]["code"], -32700);
    assert_eq!(replies[4]["result"], json!({}));
}
