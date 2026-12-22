//! Scores an analysis against source-read labels (label schema version 1, ZEXP-9).

use crate::model::Site;
use crate::resolve::Analysis;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type At = (String, u32, u32);

fn at(site: &Value) -> Option<At> {
    Some((
        site["file"].as_str()?.into(),
        site["line"].as_u64()? as u32,
        site["column"].as_u64()? as u32,
    ))
}

fn of(site: &Site) -> At {
    (site.file.clone(), site.line, site.column)
}

fn show(a: &At) -> String {
    format!("{}:{}:{}", a.0, a.1, a.2)
}

#[derive(Default)]
struct Count {
    expected: usize,
    true_positive: usize,
    false_positive: usize,
    misses: Vec<Value>,
    wrong: Vec<Value>,
}

impl Count {
    fn json(&self) -> Value {
        let ratio = |n: usize, d: usize| {
            if d == 0 {
                Value::Null
            } else {
                json!((n as f64 / d as f64 * 1000.0).round() / 1000.0)
            }
        };
        json!({
            "expected": self.expected,
            "true_positive": self.true_positive,
            "false_positive": self.false_positive,
            "false_negative": self.misses.len(),
            "precision": ratio(self.true_positive, self.true_positive + self.false_positive),
            "recall": ratio(self.true_positive, self.expected),
            "misses": self.misses,
            "wrong": self.wrong,
        })
    }
}

/// Edge kinds the analysis can emit. Labels of other kinds are reported as unsupported.
const KINDS: [&str; 4] = ["calls", "references", "imports", "re_exports"];

pub fn score(labels: &Value, analysis: &Analysis) -> Value {
    let exhaustive = labels["labelling"] == "exhaustive";
    let empty = Vec::new();
    let array = |k: &str| labels[k].as_array().unwrap_or(&empty);

    let mut symbol_at: HashMap<&str, At> = HashMap::new();
    let mut symbols = Count::default();
    let found: HashSet<At> = analysis.symbols.iter().map(|(_, s)| of(s)).collect();
    let mut labelled_files = HashSet::new();
    let mut declared = HashSet::new();
    for s in array("symbols") {
        let (Some(id), Some(pos)) = (s["id"].as_str(), at(s)) else {
            continue;
        };
        labelled_files.insert(pos.0.clone());
        symbol_at.insert(id, pos.clone());
        declared.insert(pos.clone());
        for d in s["declarations"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(at)
        {
            declared.insert(d);
        }
        // A file module has no name token for a parser to find.
        if s["kind"] == "module" && !found.contains(&pos) {
            continue;
        }
        symbols.expected += 1;
        if found.contains(&pos) {
            symbols.true_positive += 1;
        } else {
            symbols
                .misses
                .push(json!({"id": id, "at": show(&pos), "requires": s["requires"]}));
        }
    }
    if exhaustive {
        for pos in found
            .iter()
            .filter(|p| labelled_files.contains(&p.0) && !declared.contains(*p))
        {
            symbols.false_positive += 1;
            symbols.wrong.push(json!({"at": show(pos)}));
        }
    }

    let mut got: BTreeMap<(&str, At), Vec<At>> = BTreeMap::new();
    for e in &analysis.edges {
        let kind = match e.kind {
            crate::resolve::EdgeKind::Calls => "calls",
            crate::resolve::EdgeKind::References => "references",
            crate::resolve::EdgeKind::Imports => "imports",
            crate::resolve::EdgeKind::ReExports => "re_exports",
        };
        got.entry((kind, of(&e.site))).or_default().push(of(&e.to));
    }

    let mut kinds: BTreeMap<String, Count> = BTreeMap::new();
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let (mut abstained, mut claimed_unresolvable) = (0, 0);
    let mut graded: HashSet<(&str, At)> = HashSet::new();
    for edge in array("edges") {
        let (Some(kind), Some(pos)) = (edge["kind"].as_str(), at(&edge["site"])) else {
            continue;
        };
        let Some(kind) = KINDS.iter().find(|k| **k == kind).copied() else {
            *unsupported.entry(kind.to_string()).or_default() += 1;
            continue;
        };
        graded.insert((kind, pos.clone()));
        let targets = got.get(&(kind, pos.clone())).cloned().unwrap_or_default();
        let count = kinds.entry(kind.to_string()).or_default();
        let want = edge["to"].as_str().and_then(|id| symbol_at.get(id));
        let id = &edge["id"];
        match want {
            Some(want) => {
                count.expected += 1;
                if targets.contains(want) {
                    count.true_positive += 1;
                } else {
                    count.misses.push(json!({"edge": id, "site": show(&pos), "resolution": edge["resolution"], "requires": edge["requires"]}));
                }
                for t in targets.iter().filter(|t| *t != want) {
                    count.false_positive += 1;
                    count
                        .wrong
                        .push(json!({"edge": id, "site": show(&pos), "to": show(t)}));
                }
            }
            // External or unresolvable: the only right answer is no edge.
            None => {
                if targets.is_empty() {
                    abstained += 1;
                } else {
                    claimed_unresolvable += 1;
                    for t in &targets {
                        count.false_positive += 1;
                        count.wrong.push(json!({"edge": id, "site": show(&pos), "to": show(t), "label": edge["resolution"]}));
                    }
                }
            }
        }
    }
    let decoys: HashSet<At> = array("text_matches")
        .iter()
        .filter_map(|t| at(&t["site"]))
        .collect();
    let targets_labelled: HashSet<&At> = symbol_at.values().collect();
    for ((kind, pos), targets) in &got {
        if graded.contains(&(*kind, pos.clone())) {
            continue;
        }
        for t in targets {
            let decoy = decoys.contains(pos) && targets_labelled.contains(t);
            if decoy || (exhaustive && targets_labelled.contains(t)) {
                let count = kinds.entry(kind.to_string()).or_default();
                count.false_positive += 1;
                count
                    .wrong
                    .push(json!({"site": show(pos), "to": show(t), "decoy": decoy}));
            }
        }
    }
    json!({
        "corpus": labels["corpus"],
        "labelling": labels["labelling"],
        "symbols": symbols.json(),
        "edges": kinds.iter().map(|(k, c)| (k.clone(), c.json())).collect::<serde_json::Map<_, _>>(),
        "no_target_sites": {"abstained": abstained, "claimed_a_target": claimed_unresolvable},
        "label_kinds_not_emitted": unsupported,
    })
}
