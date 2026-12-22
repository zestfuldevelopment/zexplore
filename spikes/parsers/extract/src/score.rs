//! Scores an analysis against source-read labels (label schema version 1, ZEXP-9),
//! following the grading table in docs/design/graph-semantics.md. Queries and
//! completeness claims are not scored: this spike answers no queries.

use crate::model::Site;
use crate::project::Tree;
use crate::resolve::{Analysis, EdgeKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type At = (String, u32, u32);
/// Definition reached, enclosing definition of the site, evidence class.
type Target = (At, Option<At>, &'static str);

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
    /// Misses the tool reported as unresolved. The rest are silent.
    disclosed_misses: usize,
    /// Right target, claimed `syntactic` where the label needs types or expansion.
    overclaimed: usize,
    /// Right target from the wrong enclosing symbol, which would misreport a caller.
    wrong_from: usize,
    /// Extra targets that are labelled candidates of the site, so not wrong.
    candidate_targets: usize,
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
            "disclosed_misses": self.disclosed_misses,
            "overclaimed_evidence": self.overclaimed,
            "wrong_enclosing_symbol": self.wrong_from,
            "candidate_targets": self.candidate_targets,
            "misses": self.misses,
            "wrong": self.wrong,
        })
    }
}

/// Edge kinds the analysis can emit. Labels of other kinds are reported as unsupported.
const KINDS: [&str; 4] = ["calls", "references", "imports", "re_exports"];

/// Where each labelled `alias` is written, with the symbol its edge leads to. The
/// labels give it no column: like the schema checker, take its first occurrence
/// after the site token on the same line.
fn alias_tokens<'a>(edges: &'a [Value], tree: &Tree) -> HashMap<At, &'a str> {
    edges
        .iter()
        .filter_map(|edge| {
            let alias = edge["alias"].as_str().filter(|a| !a.is_empty())?;
            let (file, line, column) = at(&edge["site"])?;
            let after = (column as usize).checked_sub(1)? + edge["site"]["text"].as_str()?.len();
            let source = &tree.files.iter().find(|f| f.path == file)?.bytes;
            let row = source
                .split(|b| *b == b'\n')
                .nth((line as usize).checked_sub(1)?)?;
            let found = row
                .get(after..)?
                .windows(alias.len())
                .position(|w| w == alias.as_bytes())?;
            let token = (file, line, (after + found) as u32 + 1);
            Some((token, edge["to"].as_str()?))
        })
        .collect()
}

/// `untyped` is for SCIP alone, which has no call role: every labelled kind is
/// then graded as a reference.
pub fn score(labels: &Value, tree: &Tree, analysis: &Analysis, untyped: bool) -> Value {
    let exhaustive = labels["labelling"] == "exhaustive";
    let empty = Vec::new();
    let array = |k: &str| labels[k].as_array().unwrap_or(&empty);

    // A symbol may be matched at any of its declarations, such as an overload signature.
    let mut symbol_at: HashMap<&str, Vec<At>> = HashMap::new();
    // Edges to modules are not labelled and are left out of the counts.
    let mut module_at: HashSet<At> = HashSet::new();
    let mut symbols = Count::default();
    let found: HashSet<At> = analysis.symbols.iter().map(|(_, s)| of(s)).collect();
    let mut labelled_files = HashSet::new();
    let mut declared = HashSet::new();
    for s in array("symbols") {
        let (Some(id), Some(pos)) = (s["id"].as_str(), at(s)) else {
            continue;
        };
        labelled_files.insert(pos.0.clone());
        let mut places = vec![pos.clone()];
        places.extend(
            s["declarations"]
                .as_array()
                .unwrap_or(&empty)
                .iter()
                .filter_map(at),
        );
        declared.extend(places.iter().cloned());
        if s["kind"] == "module" {
            module_at.insert(pos.clone());
        }
        let seen = places.iter().any(|p| found.contains(p));
        symbol_at.insert(id, places);
        // A file module has no name token for a parser to find.
        if s["kind"] == "module" && !seen {
            continue;
        }
        symbols.expected += 1;
        if seen {
            symbols.true_positive += 1;
        } else {
            symbols
                .misses
                .push(json!({"id": id, "at": show(&pos), "requires": s["requires"]}));
        }
    }
    if exhaustive {
        let mut extra: Vec<&At> = found
            .iter()
            .filter(|p| labelled_files.contains(&p.0) && !declared.contains(*p))
            .collect();
        extra.sort();
        for pos in extra {
            symbols.false_positive += 1;
            symbols.wrong.push(json!({"at": show(pos)}));
        }
    }

    let mut got: BTreeMap<(&str, At), Vec<Target>> = BTreeMap::new();
    for e in &analysis.edges {
        let kind = match e.kind {
            _ if untyped => "references",
            EdgeKind::Calls => "calls",
            EdgeKind::References => "references",
            EdgeKind::Imports => "imports",
            EdgeKind::ReExports => "re_exports",
        };
        got.entry((kind, of(&e.site))).or_default().push((
            of(&e.to),
            e.from.as_ref().map(of),
            e.evidence,
        ));
    }
    let disclosed: HashSet<At> = analysis.unresolved.iter().map(|u| of(&u.site)).collect();
    // A file module has no name token, so a tool reports no enclosing definition there.
    let modules: HashSet<&str> = array("symbols")
        .iter()
        .filter(|s| s["kind"] == "module")
        .filter_map(|s| s["id"].as_str())
        .collect();

    let mut kinds: BTreeMap<String, Count> = BTreeMap::new();
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let (mut abstained, mut claimed_unresolvable, mut inferred_candidates) = (0, 0, 0);
    let mut graded: HashSet<(&str, At)> = HashSet::new();
    // `implements` and `overrides` sites are not emitted as such. A reference
    // there to the labelled target names it correctly.
    let mut other_kind: HashSet<(At, At)> = HashSet::new();
    for edge in array("edges") {
        let (Some(kind), Some(pos)) = (edge["kind"].as_str(), at(&edge["site"])) else {
            continue;
        };
        let Some(mut kind) = KINDS.iter().find(|k| **k == kind).copied() else {
            *unsupported.entry(kind.to_string()).or_default() += 1;
            for to in edge["to"]
                .as_str()
                .and_then(|id| symbol_at.get(id))
                .into_iter()
                .flatten()
            {
                other_kind.insert((pos.clone(), to.clone()));
            }
            continue;
        };
        if untyped {
            kind = "references";
        }
        graded.insert((kind, pos.clone()));
        let targets = got.get(&(kind, pos.clone())).cloned().unwrap_or_default();
        let count = kinds.entry(kind.to_string()).or_default();
        let want = edge["to"].as_str().and_then(|id| symbol_at.get(id));
        let candidates: HashSet<&At> = edge["candidates"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|c| symbol_at.get(c.as_str()?))
            .flatten()
            .collect();
        let id = &edge["id"];
        match want {
            Some(want) => {
                count.expected += 1;
                if let Some((_, from, evidence)) = targets.iter().find(|t| want.contains(&t.0)) {
                    count.true_positive += 1;
                    let needs_more =
                        matches!(edge["requires"].as_str(), Some("types" | "expansion"));
                    count.overclaimed += usize::from(needs_more && *evidence == "syntactic");
                    if let (false, Some(source)) = (untyped, edge["from"].as_str()) {
                        let expected = (!modules.contains(source))
                            .then(|| symbol_at.get(source))
                            .flatten();
                        let right = match (from, expected) {
                            (Some(f), Some(places)) => places.contains(f),
                            (None, None) => true,
                            _ => false,
                        };
                        count.wrong_from += usize::from(!right);
                    }
                } else {
                    count.disclosed_misses += usize::from(disclosed.contains(&pos));
                    count.misses.push(json!({"edge": id, "site": show(&pos), "resolution": edge["resolution"], "requires": edge["requires"]}));
                }
                for (t, ..) in targets
                    .iter()
                    .filter(|t| !want.contains(&t.0) && !module_at.contains(&t.0))
                {
                    if candidates.contains(t) {
                        count.candidate_targets += 1;
                    } else {
                        count.false_positive += 1;
                        count
                            .wrong
                            .push(json!({"edge": id, "site": show(&pos), "to": show(t)}));
                    }
                }
            }
            // External or unresolvable: no edge, or labelled candidates as `inferred`.
            None => {
                let mut ok = true;
                for (t, _, evidence) in &targets {
                    if *evidence == "inferred" && candidates.contains(t) {
                        inferred_candidates += 1;
                    } else {
                        ok = false;
                        count.false_positive += 1;
                        count.wrong.push(json!({"edge": id, "site": show(&pos), "to": show(t), "label": edge["resolution"]}));
                    }
                }
                if targets.is_empty() {
                    abstained += 1;
                } else if !ok {
                    claimed_unresolvable += 1;
                }
            }
        }
    }
    let decoys: HashSet<At> = array("text_matches")
        .iter()
        .filter_map(|t| at(&t["site"]))
        .collect();
    let targets_labelled: HashSet<&At> = symbol_at
        .values()
        .flatten()
        .filter(|p| !module_at.contains(*p))
        .collect();
    let aliases = alias_tokens(array("edges"), tree);
    for ((kind, pos), targets) in &got {
        if graded.contains(&(*kind, pos.clone())) {
            continue;
        }
        for (t, ..) in targets {
            // At an alias token the aliased symbol is neither right nor wrong
            // (ZEXP-9 ruling); any other target is wrong.
            if let Some(to) = aliases.get(pos) {
                if !symbol_at.get(to).is_some_and(|places| places.contains(t)) {
                    let count = kinds.entry(kind.to_string()).or_default();
                    count.false_positive += 1;
                    count
                        .wrong
                        .push(json!({"site": show(pos), "to": show(t), "alias_of": to}));
                }
                continue;
            }
            if *kind == "references" && other_kind.contains(&(pos.clone(), t.clone())) {
                continue;
            }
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
        "no_target_sites": {"abstained": abstained, "claimed_a_wrong_target": claimed_unresolvable, "inferred_candidate_edges": inferred_candidates},
        "label_kinds_not_emitted": unsupported,
    })
}
