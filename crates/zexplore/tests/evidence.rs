//! EXP-ACC-006: every definition and reference that the engine returns for the fixtures has one
//! evidence class, a producer and a version, and a name-only match that is called `syntactic` fails
//! the same check (ZEXP-68).
mod support;

use serde_json::{Value, json};
use std::collections::BTreeSet;
use support::*;
use zexplore_index::worktree::Scope;

const CLASSES: [&str; 4] = ["compiler_confirmed", "syntactic", "inferred", "unresolved"];

/// The version that the build takes a package in.
fn locked(package: &str) -> &'static str {
    let lock = include_str!("../../../Cargo.lock");
    let (_, after) = lock
        .split_once(&format!("name = \"{package}\"\n"))
        .or_else(|| lock.split_once(&format!("name = \"{package}\"\r\n")))
        .unwrap();
    after.split('"').nth(1).unwrap()
}

/// The grammar that reads a file, with its pinned version.
fn parser_of(path: &str) -> Option<(&'static str, &'static str)> {
    let name = match path.rsplit_once('.')?.1 {
        "rs" => "tree-sitter-rust",
        "py" => "tree-sitter-python",
        "ts" | "tsx" => "tree-sitter-typescript",
        _ => return None,
    };
    Some((name, locked(name)))
}

fn keys(value: &Value) -> Vec<&str> {
    let keys = value.as_object().into_iter().flat_map(|o| o.keys());
    keys.map(String::as_str).collect()
}

/// The class of an item's evidence, if it has one class and names this producer and version.
fn class_of<'a>(item: &'a Value, producer: &str, version: &str) -> Result<&'a str, String> {
    let evidence = &item["evidence"];
    if keys(evidence) != ["class", "producer"] || keys(&evidence["producer"]) != ["name", "version"]
    {
        return Err(format!("evidence {evidence}"));
    }
    let class = evidence["class"].as_str();
    let class = class.filter(|class| CLASSES.contains(class));
    let class = class.ok_or_else(|| format!("no one class: {evidence}"))?;
    let expected = json!({"name": producer, "version": version});
    if evidence["producer"] != expected {
        return Err(format!("producer {} for {expected}", evidence["producer"]));
    }
    Ok(class)
}

/// The labelled symbol that a returned one is, by its place.
fn labelled<'a>(fixture: &'a Fixture, symbol: &Value) -> Option<&'a Value> {
    fixture.list("symbols").iter().find(|label| {
        label["file"] == symbol["citation"]["path"]
            && label["line"] == symbol["name_at"]["line"]
            && label["column"] == symbol["name_at"]["column"]
    })
}

/// Inspects every item of one answer, as a caller gets it. `Ok` has the number of definitions and
/// of references that were inspected.
fn inspect(fixture: &Fixture, answer: &Value) -> Result<(usize, usize), String> {
    let rules = &zexplore_index::RULES[..12];
    let list = |key: &str| answer[key].as_array().map_or(&[][..], Vec::as_slice);
    let definitions: Vec<&Value> = list("symbols").iter().chain(list("subjects")).collect();
    for symbol in &definitions {
        let path = symbol["citation"]["path"].as_str().ok_or("no path")?;
        let (parser, version) = parser_of(path).ok_or("a definition in no language")?;
        let class = class_of(symbol, parser, &format!("{version} rules {rules}"))?;
        let label = labelled(fixture, symbol).ok_or("a definition that no label has")?;
        if class == "syntactic" && label["requires"] != "syntax" {
            return Err(format!(
                "{}: too strong for {}",
                label["id"], label["requires"]
            ));
        }
    }
    for site in list("sites") {
        let path = site["citation"]["path"].as_str().ok_or("no path")?;
        let (parser, version) = parser_of(path).ok_or("a reference in no language")?;
        let own = env!("CARGO_PKG_VERSION");
        let version = format!("{own} {parser} {version} rules {rules}");
        let class = class_of(site, "zexplore-resolver", &version)?;
        if class != "syntactic" {
            continue;
        }
        let subject = usize::try_from(site["to"].as_u64().ok_or("no subject")?).unwrap();
        let subject = list("subjects").get(subject).ok_or("no subject")?;
        let subject = &labelled(fixture, subject).ok_or("an unlabelled subject")?["id"];
        // Only a labelled edge to this symbol may be called `syntactic`. A match of the name alone
        // is no such edge, whatever the answer says.
        let is_edge = fixture.list("edges").iter().any(|edge| {
            let at = &edge["site"];
            matches!(edge["resolution"].as_str(), Some("exact" | "dispatch"))
                && edge["requires"] == "syntax"
                && edge["to"] == *subject
                && at["file"] == site["citation"]["path"]
                && at["line"] == site["at"]["line"]
                && at["column"] == site["at"]["column"]
        });
        if !is_edge {
            return Err(format!("syntactic by name only: {path} at {}", site["at"]));
        }
    }
    Ok((definitions.len(), list("sites").len()))
}

/// Every answer about definitions or references, of every fixture.
fn answers() -> Vec<(Fixture, Vec<(Value, Value)>)> {
    let of = |fixture: Fixture| {
        let project = Project::new(&fixture.name, &fixture.files);
        project.update(&Scope::whole());
        let asked = fixture.questions().into_iter();
        let answers = asked
            .filter(|request| request["operation"] != "search")
            .map(|request| {
                let answer = project.ask(&request).answer.unwrap();
                (request, serde_json::to_value(answer).unwrap())
            })
            .collect();
        (fixture, answers)
    };
    fixtures().into_iter().map(of).collect()
}

#[test]
fn exp_acc_006_every_definition_and_reference_has_one_class_a_producer_and_a_version() {
    let (mut definitions, mut references) = (0, 0);
    let (mut wrong, mut producers) = (vec![], BTreeSet::new());
    for (fixture, answers) in answers() {
        for (request, answer) in answers {
            match inspect(&fixture, &answer) {
                Ok((d, r)) => (definitions, references) = (definitions + d, references + r),
                Err(why) => wrong.push(format!("{} {request}: {why}", fixture.name)),
            }
            for key in ["symbols", "subjects", "sites"] {
                for item in answer[key].as_array().into_iter().flatten() {
                    let producer = &item["evidence"]["producer"];
                    let version = producer["version"].as_str().unwrap_or_default();
                    let parser = version.split(" rules").next().unwrap_or_default();
                    producers.insert(format!("{} {parser}", producer["name"]));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // So that the test cannot pass for want of items: the three parsers, and the resolver with each.
    assert!(
        definitions > 200 && references > 200,
        "{definitions} {references}"
    );
    assert_eq!(producers.len(), 6, "{producers:?}");
}

/// The method's mutation: a match of the name alone, added to a real answer as `syntactic`.
#[test]
fn exp_acc_006_a_name_only_match_marked_syntactic_fails_the_check() {
    let mut mutated = 0;
    for (fixture, answers) in answers() {
        for (request, answer) in answers {
            let Some(first) = answer["sites"].as_array().and_then(|sites| sites.first()) else {
                continue;
            };
            // Places where the name is written and the labels give it no certain target: comments
            // and strings, and uses that nothing but the name ties to it.
            let written = fixture.list("text_matches").iter();
            let edges = fixture.list("edges").iter();
            let open = edges.filter(|edge| edge["resolution"] == "unresolvable");
            let name = &request["target"]["name"];
            // A place can hold a certain edge too: `handlers[name]()` reads `handlers` and calls
            // something unknown there.
            let certain = |site: &Value| {
                fixture.list("edges").iter().any(|edge| {
                    edge["site"] == *site
                        && matches!(edge["resolution"].as_str(), Some("exact" | "dispatch"))
                })
            };
            let places = written
                .chain(open)
                .filter(|place| place["site"]["text"] == *name && !certain(&place["site"]));
            for place in places {
                let site = &place["site"];
                let mut added = first.clone();
                added["at"] = json!({"line": site["line"], "column": site["column"]});
                added["citation"] = json!({"path": site["file"],
                    "lines": {"first": site["line"], "last": site["line"]}});
                // It has the producer that a real reference from this file would have.
                let (parser, version) = parser_of(site["file"].as_str().unwrap()).unwrap();
                let version = format!(
                    "{} {parser} {version} rules {}",
                    env!("CARGO_PKG_VERSION"),
                    &zexplore_index::RULES[..12]
                );
                added["evidence"]["producer"]["version"] = json!(version);
                added["evidence"]["class"] = json!("syntactic");
                let mut answer = answer.clone();
                answer["sites"].as_array_mut().unwrap().push(added);
                let why = inspect(&fixture, &answer)
                    .expect_err(&format!("{} {request} {place}", fixture.name));
                assert!(why.starts_with("syntactic by name only"), "{why}");
                // Called what it is, the same place passes.
                let added = answer["sites"].as_array_mut().unwrap().last_mut().unwrap();
                added["evidence"]["class"] = json!("inferred");
                inspect(&fixture, &answer).unwrap();
                mutated += 1;
            }
        }
    }
    assert!(mutated > 10, "{mutated}");
}

/// The inspection refuses each way in which an item can lack one of the three.
#[test]
fn exp_acc_006_an_item_without_a_class_a_producer_or_a_version_fails_the_check() {
    let fixture = fixture("rust-similar-names");
    let project = Project::new(&fixture.name, &fixture.files);
    project.update(&Scope::whole());
    let request = references("parse_config");
    let answer = serde_json::to_value(project.ask(&request).answer.unwrap()).unwrap();
    let (definitions, sites) = inspect(&fixture, &answer).unwrap();
    assert!(definitions > 0 && sites > 0);
    for list in ["subjects", "sites"] {
        for (place, value) in [
            ("/evidence", json!(null)),
            ("/evidence/class", json!(null)),
            ("/evidence/class", json!("certain")),
            ("/evidence/class", json!(["syntactic", "inferred"])),
            ("/evidence/producer", json!(null)),
            ("/evidence/producer/name", json!("")),
            ("/evidence/producer/version", json!("")),
            ("/evidence/producer/version", json!("0.0.0")),
        ] {
            let mut answer = answer.clone();
            let item = &mut answer[list][0];
            *item.pointer_mut(place).unwrap() = value.clone();
            assert!(
                inspect(&fixture, &answer).is_err(),
                "{list} {place} {value}"
            );
        }
    }
}
