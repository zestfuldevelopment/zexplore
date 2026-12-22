//! Reads a SCIP index as untrusted input. Starts no producer.

use crate::model::{DefKind, Site};
use crate::resolve::{Analysis, Edge, EdgeKind};
use protobuf::{Enum, Message};
use scip::types::{Index, PositionEncoding, SymbolRole};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub const MAX_INDEX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Default, Serialize)]
pub struct Info {
    pub tool: String,
    pub tool_version: String,
    pub index_bytes: u64,
    pub documents: usize,
    pub documents_with_embedded_text: usize,
    pub position_encodings: Vec<String>,
    pub occurrences: usize,
    pub definitions: usize,
    pub enclosing_ranges: usize,
    pub import_roles: usize,
    pub implementation_relationships: usize,
    pub rejected_paths: usize,
    pub missing_files: usize,
    pub out_of_range: usize,
    /// Occurrences whose range ends on a later line. They are not read.
    pub multiline_ranges: usize,
}

pub struct Read {
    pub info: Info,
    /// Definition sites of non-local symbols, and of locals the caller accepts.
    pub analysis: Analysis,
}

/// Only plain relative paths that stay inside the snapshot.
pub fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains('\\')
        && !p.contains(':')
        && p.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

/// Byte offset in `line` of a column given in the document's code units.
fn byte_column(line: &str, column: usize, encoding: PositionEncoding) -> Option<usize> {
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        if units >= column {
            return (units == column).then_some(byte);
        }
        units += match encoding {
            PositionEncoding::UTF8CodeUnitOffsetFromLineStart => ch.len_utf8(),
            PositionEncoding::UTF32CodeUnitOffsetFromLineStart => 1,
            _ => ch.len_utf16(),
        };
    }
    (units == column).then_some(line.len())
}

/// Parameters and namespaces are not symbols in the label sense.
fn is_symbol(symbol: &str) -> bool {
    use scip::types::descriptor::Suffix;
    if symbol.starts_with("local ") {
        return true;
    }
    let Ok(parsed) = scip::symbol::parse_symbol(symbol) else {
        return false;
    };
    let last = parsed
        .descriptors
        .last()
        .map(|d| d.suffix.enum_value_or_default());
    !matches!(
        last,
        Some(Suffix::Parameter | Suffix::TypeParameter | Suffix::Namespace | Suffix::Meta) | None
    )
}

/// `syntax_defs` are definition sites found by the parser. A local symbol is kept
/// only when it points at one of them, which drops ordinary local variables.
pub fn read(index_path: &Path, root: &Path, syntax_defs: &HashSet<Site>) -> Result<Read, String> {
    let size = std::fs::metadata(index_path)
        .map_err(|e| e.to_string())?
        .len();
    if size > MAX_INDEX_BYTES {
        return Err(format!(
            "index is {size} bytes, over the {MAX_INDEX_BYTES} byte limit"
        ));
    }
    let bytes = std::fs::read(index_path).map_err(|e| e.to_string())?;
    let index = Index::parse_from_bytes(&bytes).map_err(|e| format!("not a SCIP index: {e}"))?;
    let mut info = Info {
        tool: index.metadata.tool_info.name.clone(),
        tool_version: index.metadata.tool_info.version.clone(),
        index_bytes: size,
        documents: index.documents.len(),
        ..Default::default()
    };
    let mut encodings = HashSet::new();
    let mut defs: HashMap<(String, String), Site> = HashMap::new();
    let mut uses: Vec<((String, String), Site, bool)> = Vec::new();
    for doc in &index.documents {
        let path = &doc.relative_path;
        if !safe_path(path) {
            info.rejected_paths += 1;
            continue;
        }
        let full = root.join(path);
        // A link in the snapshot must not lead the reader outside it.
        let inside = full
            .canonicalize()
            .ok()
            .zip(root.canonicalize().ok())
            .is_some_and(|(f, r)| f.starts_with(r));
        let Some(source) = inside
            .then(|| std::fs::read_to_string(&full).ok())
            .flatten()
        else {
            info.missing_files += 1;
            continue;
        };
        info.documents_with_embedded_text += usize::from(!doc.text.is_empty());
        let encoding = doc.position_encoding.enum_value_or_default();
        encodings.insert(format!("{encoding:?}"));
        let lines: Vec<&str> = source.split('\n').collect();
        info.implementation_relationships += doc
            .symbols
            .iter()
            .flat_map(|s| &s.relationships)
            .filter(|r| r.is_implementation)
            .count();
        for occ in &doc.occurrences {
            info.occurrences += 1;
            info.enclosing_ranges += usize::from(!occ.enclosing_range.is_empty());
            let (line, start, end) = match occ.range.as_slice() {
                [l, s, e] => (*l, *s, *e),
                [l, s, end_line, e] if end_line == l => (*l, *s, *e),
                [_, _, _, _] => {
                    info.multiline_ranges += 1;
                    continue;
                }
                _ => {
                    info.out_of_range += 1;
                    continue;
                }
            };
            let span = usize::try_from(line)
                .ok()
                .and_then(|l| lines.get(l))
                .and_then(|text| {
                    let a = byte_column(text, usize::try_from(start).ok()?, encoding)?;
                    let b = byte_column(text, usize::try_from(end).ok()?, encoding)?;
                    text.get(a..b).map(|t| (a, t))
                });
            let Some((column, text)) = span else {
                info.out_of_range += 1;
                continue;
            };
            let site = Site {
                file: path.clone(),
                line: line as u32 + 1,
                column: column as u32 + 1,
                text: text.to_string(),
            };
            if !is_symbol(&occ.symbol) {
                continue;
            }
            // Local symbol names are only unique within their document.
            let scope = if occ.symbol.starts_with("local ") {
                path.clone()
            } else {
                String::new()
            };
            let key = (scope, occ.symbol.clone());
            if occ.symbol_roles & SymbolRole::Definition.value() != 0 {
                info.definitions += 1;
                defs.entry(key).or_insert(site);
            } else {
                let import = occ.symbol_roles & SymbolRole::Import.value() != 0;
                info.import_roles += usize::from(import);
                uses.push((key, site, import));
            }
        }
    }
    info.position_encodings = encodings.into_iter().collect();
    info.position_encodings.sort();
    let keep = |key: &(String, String), site: &Site| {
        !key.1.starts_with("local ") || syntax_defs.contains(site)
    };
    let symbols = defs
        .iter()
        .filter(|(k, s)| keep(k, s))
        .map(|(_, s)| (DefKind::Variable, s.clone()))
        .collect();
    let mut analysis = Analysis {
        symbols,
        ..Default::default()
    };
    for (key, site, import) in uses {
        if let Some(to) = defs.get(&key).filter(|to| keep(&key, to)) {
            let kind = if import {
                EdgeKind::Imports
            } else {
                EdgeKind::References
            };
            analysis.edges.push(Edge {
                kind,
                from: None,
                site,
                to: to.clone(),
                evidence: "compiler_confirmed",
            });
        }
    }
    analysis.symbols.sort_by(|a, b| a.1.cmp(&b.1));
    analysis
        .edges
        .sort_by(|a, b| (a.kind, &a.site, &a.to).cmp(&(b.kind, &b.site, &b.to)));
    Ok(Read { info, analysis })
}

/// Producers differ on where a token ends (scip-python spans `a as b`), so sites
/// are joined on where it starts.
type Start<'a> = (&'a str, u32, u32);

fn start(site: &Site) -> Start<'_> {
    (&site.file, site.line, site.column)
}

/// SCIP has no call role. Take the kind of each site, and its enclosing
/// definition, from the syntax analysis of the same snapshot.
pub fn with_call_sites(scip: &Analysis, syntax: &Analysis) -> Analysis {
    let mut at: HashMap<Start, (EdgeKind, &Option<Site>)> = HashMap::new();
    for e in &syntax.edges {
        at.insert(start(&e.site), (e.kind, &e.from));
    }
    for u in &syntax.unresolved {
        at.entry(start(&u.site)).or_insert((u.kind, &u.from));
    }
    let edges = scip
        .edges
        .iter()
        .map(|e| {
            let mut e = e.clone();
            if let Some((kind, from)) = at.get(&start(&e.site)) {
                (e.kind, e.from) = (*kind, (*from).clone());
            }
            e
        })
        .collect();
    Analysis {
        symbols: scip.symbols.clone(),
        edges,
        unresolved: Vec::new(),
    }
}

/// Agreement at every call site the parser found. Real repositories have no
/// labels, so this is agreement between two tools, not precision or recall.
pub fn compare_calls(scip: &Analysis, syntax: &Analysis, sites: bool) -> serde_json::Value {
    let mut compiler: HashMap<Start, Vec<Start>> = HashMap::new();
    for e in &scip.edges {
        compiler
            .entry(start(&e.site))
            .or_default()
            .push(start(&e.to));
    }
    let mut resolved: BTreeMap<Start, Start> = BTreeMap::new();
    for e in syntax.edges.iter().filter(|e| e.kind == EdgeKind::Calls) {
        resolved.insert(start(&e.site), start(&e.to));
    }
    let (mut same, mut neither) = (0, 0);
    let (mut different, mut syntax_only) = (Vec::new(), Vec::new());
    let mut scip_only: BTreeMap<&str, usize> = BTreeMap::new();
    for (site, to) in &resolved {
        match compiler.get(site) {
            Some(targets) if targets.contains(to) => same += 1,
            Some(targets) => different.push((site, to, &targets[0])),
            None => syntax_only.push(site),
        }
    }
    for u in syntax
        .unresolved
        .iter()
        .filter(|u| u.kind == EdgeKind::Calls)
    {
        if compiler.contains_key(&start(&u.site)) {
            *scip_only.entry(u.reason).or_default() += 1;
        } else {
            neither += 1;
        }
    }
    let unresolved_by_syntax: usize = scip_only.values().sum();
    let mut out = serde_json::json!({
        "total": resolved.len() + unresolved_by_syntax + neither,
        "both_same_target": same,
        "both_different_target": different.len(),
        "syntax_only": syntax_only.len(),
        "scip_only_by_syntax_reason": scip_only,
        "neither_has_a_project_target": neither,
    });
    if sites {
        // Positions only: (file, line, byte column).
        out["different_sites"] = serde_json::json!(different);
        out["syntax_only_sites"] = serde_json::json!(syntax_only);
    }
    out
}
