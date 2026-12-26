//! EXP-COV-004. Check the labelled inputs and floors before running any engine.
//! A case can change a file after indexing or stop a query at a named step.
//! These are variations on a project, not new static syntax inventories.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use zexplore_eval::digest;

const LABELS: &[u8] = include_bytes!("../../../corpus/fixtures/written-places.json");
const FLOORS: &[u8] = include_bytes!("../../../corpus/fixtures/floors.json");

fn list(v: &Value) -> &[Value] {
    v.as_array().unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn cases(labels: &Value) -> BTreeMap<String, Value> {
    let mut cases = BTreeMap::new();
    for changes in list(&labels["cases"]) {
        let mut case = labels["defaults"].clone();
        for (key, value) in changes.as_object().unwrap() {
            case[key] = value.clone();
        }
        if let Some(extra) = changes["add"].as_array() {
            case["files"]
                .as_array_mut()
                .unwrap()
                .extend_from_slice(extra);
        }
        let id = text(&changes["id"]).to_owned();
        assert!(cases.insert(id.clone(), case).is_none(), "{id}");
    }
    cases
}

#[test]
fn exp_cov_004_require_every_answer_and_every_check() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let floors: Value = serde_json::from_slice(FLOORS).unwrap();
    let floor = &floors["written_places"];
    assert_eq!(floor["labels_sha256"], digest::sha256(LABELS));
    assert_eq!(
        floor["at_most"],
        json!({
            "wrong": 0, "missing": 0, "false_beside_complete": 0,
            "outside_grant": 0, "changed_legacy_answer": 0, "misleading_text": 0
        })
    );
    let cases = cases(&labels);
    assert_eq!(labels["requirement"], "EXP-COV-004");
    for operation in ["references", "callers"] {
        let mut yes = 0;
        let mut no = 0;
        for case in cases.values() {
            let operations = list(&case["operations"]);
            assert!(
                operations == ["references", "callers"]
                    || operations == ["callers"]
                    || operations == ["references"]
            );
            if operations.iter().any(|op| op == operation) {
                if case["accounted_for"].as_bool().unwrap() {
                    yes += 1;
                } else {
                    no += 1;
                }
            }
        }
        assert!(yes > 0 && no > 0);
        assert_eq!(
            floor[operation],
            json!({"questions": yes + no, "true": yes, "false": no})
        );
    }
}

#[test]
fn exp_cov_004_a_legacy_complete_result_says_nothing_about_written_places() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let legacy = &labels["legacy"];
    let source = &cases(&labels)[text(&legacy["case"])];
    assert!(list(&source["operations"]).contains(&legacy["operation"]));
    assert_eq!(source["accounted_for"], true);
    assert_eq!(
        legacy["result_fields"],
        json!({"version": 1, "status": "complete"})
    );
    assert_eq!(legacy["expected"], "unknown");
    assert_eq!(legacy["earns_credit"], false);
}

/// One occurrence per repeated line. Derive the group and the first
/// omitted positions from the source, independently of the floor counts.
fn check_group(files: &Value, case: &Value) -> usize {
    let group = &case["group"];
    let key = text(&group["file"]);
    assert_eq!(case["files"], json!([key]));
    let file = &files[key];
    let count = file["repeat"]["count"].as_u64().unwrap() as usize;
    let first = list(&file["lines"]).len() + 1;
    let line = text(&file["repeat"]["line"]);
    let column = line.find("parse").unwrap() + 1;
    let limit = case["limits"]["mentions"].as_u64().unwrap() as usize;
    assert!(count > limit);
    let (kind, shown) = match line {
        "# notes on parse" => ("comment", count),
        "'please parse this'" => ("string", count),
        "'parse'" => ("string", limit),
        _ => panic!("unexpected source in {key}"),
    };
    assert_eq!(
        group,
        &json!({
            "kind": kind, "possible_use": kind == "string", "total": count, "shown": shown,
            "file": key, "first_line": first, "last_line": first + shown - 1, "column": column
        })
    );
    let missing = count - shown;
    let places = (first + shown..first + count)
        .take(20)
        .map(|line| json!([key, line, column]))
        .collect::<Vec<_>>();
    assert_eq!(
        case["first"].as_array().map_or(&[][..], Vec::as_slice),
        places
    );
    assert_eq!(case["lower_bound"], false);
    assert_eq!(
        case["status"],
        if missing == 0 { "complete" } else { "partial" }
    );
    missing
}

/// Compare complete words at one-based byte columns. A label for parse
/// must fail if it points at the beginning of parse_all.
fn word<'a>(files: &'a Value, case: &Value, at: &Value) -> &'a str {
    let index = |i: usize| usize::try_from(at[i].as_u64().unwrap() - 1).unwrap();
    assert!(list(&case["files"]).contains(&at[0]));
    let file = &files[text(&at[0])];
    let lines = list(&file["lines"]);
    let line = match lines.get(index(1)) {
        Some(line) => text(line),
        None => {
            let repeat = &file["repeat"];
            assert!(index(1) - lines.len() < repeat["count"].as_u64().unwrap() as usize);
            text(&repeat["line"])
        }
    };
    let col = index(2);
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    assert!(!line[..col].ends_with(part));
    let rest = &line[col..];
    &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())]
}

#[test]
fn exp_cov_004_the_labelled_words_and_counts_match_the_source() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let files = &labels["files"];
    let cases = cases(&labels);
    for (id, case) in &cases {
        assert_eq!(case["rules_version"], 1);
        assert_eq!(case["text"], "written_places_only");
        for key in ["uses", "first", "other_places"] {
            if let Some(places) = case[key].as_array() {
                let name = if case["depth"] == 2 { "load" } else { "parse" };
                for place in places {
                    let spelling = place[3].as_str().unwrap_or(name);
                    assert_eq!(word(files, case, place), spelling, "{id}");
                }
            }
        }
        for key in ["type_use", "declaration", "possible_use", "candidate"] {
            if !case[key].is_null() {
                assert_eq!(word(files, case, &case[key]), "parse", "{id}");
            }
        }
        if !case["possible_use"].is_null() || !case["candidate"].is_null() {
            assert_eq!(case["if_omitted"], false, "{id}");
        }
        if let Some(mentions) = case["mentions"].as_array() {
            let mut found = vec![];
            for at in mentions {
                let kind = text(&at[3]);
                assert!(matches!(kind, "comment" | "string" | "data"));
                assert_eq!(at[4], kind != "comment");
                found.push(word(files, case, at));
            }
            match id.as_str() {
                "alias" => assert_eq!(found, ["read", "get"]),
                "mentions" => assert_eq!(found, ["parse", "parse", "parse"]),
                "py-import-as" | "default-import" => assert_eq!(found, ["read"]),
                "py-patch" | "py-all" => assert_eq!(found, ["parse"]),
                _ => panic!("unexpected mentions in {id}"),
            }
        }
        let missing = if case["group"].is_object() {
            check_group(files, case)
        } else {
            case["first"].as_array().map_or(0, Vec::len)
        };
        assert_eq!(case["unaccounted"], missing);
        let uncertain = !case["counts_complete"].as_bool().unwrap()
            || case["lower_bound"].as_bool().unwrap()
            || ["unsearched", "undecoded", "changed"]
                .iter()
                .any(|key| case[key].as_u64().unwrap_or(0) > 0)
            || !case["unmeasured"].is_null();
        assert_eq!(case["accounted_for"], missing == 0 && !uncertain, "{id}");
    }
    for (id, count) in [
        ("passed-value", 4),
        ("chosen-value", 4),
        ("alias", 5),
        ("type-only", 4),
        ("overload", 2),
        ("mentions", 2),
    ] {
        let uses = list(&cases[id]["uses"]);
        assert!(uses.starts_with(list(&cases["pair"]["uses"])), "{id}");
        assert_eq!(uses.len(), count, "{id}");
    }
    let refs = &cases["override-references"];
    let calls = &cases["override"];
    assert_eq!(refs["operations"], json!(["references"]));
    assert_eq!(calls["operations"], json!(["callers"]));
    assert_eq!(refs["first"], json!([calls["candidate"]]));
    assert_eq!(refs["accounted_for"], false);
    assert_eq!(calls["accounted_for"], true);
    assert_eq!(cases["many-comments"]["group"]["shown"], 1001);
    assert_eq!(cases["many-messages"]["group"]["shown"], 1001);
    assert_eq!(cases["many-strings"]["unaccounted"], 701);
    assert_eq!(cases["pair"]["callers"], json!(["load"]));
    assert_eq!(cases["pair"]["exclude_callers"], json!(["load_all"]));
    assert_eq!(cases["runtime-name"]["reason"], "unresolved_sites");
    assert_eq!(cases["runtime-name"]["status"], "partial");
    assert_eq!(cases["runtime-name"]["accounted_for"], true);
    assert_eq!(cases["image"]["accounted_for"], true);
    assert_eq!(cases["image"]["not_covered"], 1);
    assert_eq!(cases["shell"]["unsearched"], 1);
    assert_eq!(cases["shell"]["accounted_for"], false);
    assert_eq!(cases["shell-absent"]["accounted_for"], true);
    assert_eq!(cases["shell-absent"]["status"], "partial");
    assert_eq!(cases["shell-escape"]["accounted_for"], false);
    assert_eq!(cases["shell-escape"]["undecoded"], 1);
    for id in ["empty-quotes", "backslash", "quoted", "continuation"] {
        let case = &cases[&format!("shell-{id}")];
        let lines = list(&files[id]["lines"]);
        let joined = lines
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join("\n")
            .replace("\\\n", "")
            .replace(['\\', '"', '\''], "");
        assert_eq!(joined, "#!/bin/sh\necho parse");
        assert_eq!(case["unsearched"], 1);
        assert_eq!(case["accounted_for"], false);
    }
    for (id, marker) in [
        ("hex", r"\x72"),
        ("short-unicode", r"\u0072"),
        ("long-unicode", r"\U00000072"),
        ("percent", "%72"),
        ("entity", "&#114;"),
    ] {
        assert!(text(&files[id]["lines"][1]).contains(marker));
        let case = &cases[&format!("shell-{id}")];
        assert_eq!(case["undecoded"], 1);
        assert_eq!(case["accounted_for"], false);
    }
    for id in cases.keys().filter(|id| id.starts_with("shell")) {
        assert_eq!(cases[id]["not_covered"], 0);
    }
    assert_eq!(cases["unreadable"]["unsearched"], 1);
    assert_eq!(cases["bad-toml"]["undecoded"], 1);
    assert_eq!(cases["changed"]["changed"], 1);
    assert_eq!(cases["enumeration-cut"]["counts_complete"], false);
    assert_eq!(cases["mentions-cut"]["lower_bound"], true);
    assert_eq!(cases["unmeasured"]["status"], "partial");
    assert_eq!(cases["unmeasured"]["accounted_for"], false);
}

// Independent check of the short ASCII shell examples. Try each reading
// of an escape, using NUL for a letter of the name and space for a break.
fn could_spell(source: &str, name: &str, escapes: &regex::Regex) -> bool {
    let Some(found) = escapes.find(source) else {
        return source
            .split(|c: char| c != '\0' && c != '_' && !c.is_ascii_alphanumeric())
            .any(|word| {
                word.len() == name.len()
                    && word
                        .bytes()
                        .zip(name.bytes())
                        .all(|(c, n)| c == 0 || c == n)
            });
    };
    let token = found.as_str();
    let read = |len: usize, as_text: &str| {
        let mut next = source.to_owned();
        next.replace_range(found.start()..found.start() + len, as_text);
        could_spell(&next, name, escapes)
    };
    if let Some(tail) = token.strip_prefix('\\') {
        // Removing the backslash keeps the literal letter or digits.
        if read(1, "") {
            return true;
        }
        if tail.is_empty() {
            return false;
        }
        // A backslash, a letter and braces is one escape, while keeping the
        // reading of the letter without the braces.
        if tail.ends_with('}') {
            return [2, token.len()]
                .into_iter()
                .any(|len| read(len, " ") || read(len, "\0"));
        }
        // A letter alone may be an escape, including x, u and U.
        (2..=token.len()).any(|len| read(len, " ") || read(len, "\0"))
    } else {
        read(token.len(), " ") || read(token.len(), "\0")
    }
}

#[test]
fn exp_cov_004_only_a_possible_whole_name_is_undecoded() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let cases = cases(&labels);
    let escapes = regex::Regex::new(
        r"\\(?:[a-zA-Z]\{[^}\r\n]+\}|[xuU][0-9a-fA-F]+|[0-9]+|[a-zA-Z])?|%[0-9a-fA-F]{2}|&#(?:[0-9]+|[xX][0-9a-fA-F]+);",
    )
    .unwrap();
    let strip = |s: &str| {
        let base = s.replace("\\\r\n", "").replace("\\\n", "");
        let kept = base.replace(['"', '\''], "");
        let dropped = base
            .replace("$'", "")
            .replace("$\"", "")
            .replace(['"', '\''], "");
        [kept, dropped]
    };
    // The tab has a literal boundary too. These checks exercise the
    // third pass independently, even when an earlier pass also matches.
    assert!(could_spell(r"parse\tx", "parse", &escapes));
    assert!(could_spell(r"x\x20parse", "parse", &escapes));
    assert!(could_spell(r"pa\Zse", "parse", &escapes));
    assert!(could_spell(r"pa\u{72}se", "parse", &escapes));
    assert!(could_spell(r"pa\x{72}se", "parse", &escapes));
    assert!(could_spell(
        r"pa\N{LATIN SMALL LETTER R}se",
        "parse",
        &escapes
    ));
    assert!(could_spell(r"x\n{parse}", "parse", &escapes));
    assert!(!could_spell(r"pa\u{rse}", "parse", &escapes));
    assert!(!could_spell("pa%72ses", "parse", &escapes));
    let escaped_kept_dollar = strip(r#""pa\x72se$"x"#);
    assert!(could_spell(&escaped_kept_dollar[0], "parse", &escapes));
    assert!(!could_spell(&escaped_kept_dollar[1], "parse", &escapes));
    let escaped_dropped_dollar = strip(r"pa$'\x72'se");
    assert!(!could_spell(&escaped_dropped_dollar[0], "parse", &escapes));
    assert!(could_spell(&escaped_dropped_dollar[1], "parse", &escapes));
    for id in [
        "sed",
        "percent-prefix",
        "longer-word",
        "all-escaped",
        "newline",
        "tab",
        "space-percent",
        "space-octal",
        "newline-other",
        "percent-other",
        "braced-unicode",
        "dollar-quoted",
        "dollar-empty-quotes",
        "dollar-end-quote",
    ] {
        let case = &cases[&format!("shell-{id}")];
        assert_eq!(case["add"], json!([id]));
        assert_eq!(case["status"], "partial");
        assert_eq!(case["reason"], "unsupported_files");
        assert!(case["unsearched"].is_u64() && case["undecoded"].is_u64());
    }
    for (id, case) in cases.iter().filter(|(id, _)| id.starts_with("shell")) {
        let file = text(&case["add"][0]);
        let lines = list(&labels["files"][file]["lines"]);
        let source = lines.iter().map(text).collect::<Vec<_>>().join("\n");
        let name = text(&case["name"]);
        assert!(source.is_ascii() && name.is_ascii());
        let literal = |s: &str| {
            s.split(|c: char| c != '_' && !c.is_ascii_alphanumeric())
                .any(|word| word == name)
        };
        let variants = strip(&source);
        let seen = literal(&source)
            || variants
                .iter()
                .any(|joined| literal(&joined.replace('\\', "")));
        let possible = variants
            .iter()
            .any(|joined| could_spell(joined, name, &escapes));
        assert_eq!(
            case["unsearched"].as_u64().unwrap_or(0),
            u64::from(seen),
            "{id}"
        );
        assert_eq!(
            case["undecoded"].as_u64().unwrap_or(0),
            u64::from(!seen && possible),
            "{id}"
        );
        assert_eq!(case["accounted_for"], !seen && !possible, "{id}");
        assert_eq!(case["lower_bound"], seen || possible, "{id}");
    }
}

#[test]
fn exp_cov_004_another_parse_is_neither_a_use_nor_a_gap() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let cases = cases(&labels);
    for id in [
        "same-name",
        "py-same-name",
        "shadowed",
        "py-shadowed",
        "object-key",
        "known-receiver",
    ] {
        let case = &cases[id];
        assert_eq!(case["accounted_for"], true);
        assert!(!list(&case["other_places"]).is_empty());
        if let Some(target) = case["path"].as_str() {
            assert!(list(&case["files"]).iter().any(|f| f == target));
            for place in list(&case["other_places"]) {
                assert_ne!(place[0], target);
            }
        }
        for caller in list(&case["callers"]) {
            assert!(!list(&case["exclude_callers"]).contains(caller));
        }
    }
}

#[test]
fn exp_iso_001_only_covered_paths_in_scope_and_grant_enter_the_digest() {
    let labels: Value = serde_json::from_slice(LABELS).unwrap();
    let cases = cases(&labels);
    let covered = |case: &Value| {
        let mut paths = BTreeSet::new();
        for file in list(&case["files"]) {
            let path = text(&labels["files"][text(file)]["path"]);
            assert!(paths.insert(path), "duplicate path {path}");
        }
        paths.retain(|path| {
            !path.ends_with(".gif")
                && ["scope", "grant"].iter().all(|key| {
                    case[key]
                        .as_str()
                        .is_none_or(|dir| path.starts_with(&format!("{dir}/")))
                })
        });
        paths
    };
    for case in cases.values() {
        let paths = covered(case);
        let languages: BTreeSet<_> = paths
            .iter()
            .filter_map(|path| match path.rsplit_once('.')?.1 {
                "ts" => Some("typescript"),
                "py" => Some("python"),
                _ => None,
            })
            .collect();
        assert_eq!(json!(languages), case["languages"]);
        if let Some(measured) = case["measured"].as_array() {
            let missing: Vec<_> = languages
                .into_iter()
                .filter(|language| !measured.iter().any(|m| text(m) == *language))
                .collect();
            assert_eq!(json!(missing), case["unmeasured"]);
        }
        if let Some(hidden) = case["hide"].as_array() {
            for key in hidden {
                assert!(list(&case["files"]).contains(key));
                assert!(!paths.contains(text(&labels["files"][text(key)]["path"])));
            }
        }
        for key in ["same_digest_as", "same_answer_as", "different_digest_from"] {
            if let Some(other) = case[key].as_str() {
                assert_eq!(
                    paths == covered(&cases[other]),
                    key != "different_digest_from",
                    "{case}"
                );
            }
        }
    }
}
