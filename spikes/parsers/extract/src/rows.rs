//! Prints scoped facts for the storage spike as tab-separated rows, so that it can load the graph
//! of a real repository (ZEXP-55). Numbers refer to earlier rows, counted from 0.
//!
//! ```text
//! F path
//! D file name-with-containers name first-line last-line
//! R file name line enclosing-definition|- target-definition|- syntactic|inferred|unresolved
//! ```

use crate::model::{FileFacts, Scope, Site};
use crate::project::{self, Tree};
use crate::resolve::{Project, Tier};
use std::collections::HashMap;
use std::io::{self, Write};

/// `Outer.name`, from the scopes around a definition.
fn qualified(facts: &FileFacts, scope: usize, name: &str) -> String {
    let mut parts = vec![name];
    let mut at = Some(scope);
    while let Some(s) = at {
        let Scope {
            parent,
            def,
            type_name,
            ..
        } = &facts.scopes[s];
        if let Some(outer) = def
            .map(|d| facts.defs[d].site.text.as_str())
            .or(type_name.as_deref())
        {
            parts.push(outer);
        }
        at = *parent;
    }
    parts.reverse();
    parts.join(".")
}

pub fn write(tree: &Tree, out: &mut impl Write) -> io::Result<()> {
    let files: Vec<_> = tree
        .files
        .iter()
        .map(|f| (f.lang, project::parse_one(f)))
        .collect();
    let found = Project::new(&files, &tree.crates).analyze(Tier::Scoped);
    // A tab or line break in a name would break a row. None is expected.
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut defs: HashMap<&Site, usize> = HashMap::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for (f, (_, facts)) in files.iter().enumerate() {
        index.insert(&facts.path, f);
        writeln!(out, "F\t{}", clean(&facts.path))?;
    }
    for (f, (_, facts)) in files.iter().enumerate() {
        for d in &facts.defs {
            let n = defs.len();
            // One token can be found twice, for example as a field and a constructor parameter.
            if defs.contains_key(&d.site) {
                continue;
            }
            defs.insert(&d.site, n);
            let name = clean(&d.site.text);
            let qual = clean(&qualified(facts, d.scope, &d.site.text));
            let (first, last) = d.extent;
            writeln!(out, "D\t{f}\t{qual}\t{name}\t{first}\t{last}")?;
        }
    }
    let edges = found
        .edges
        .iter()
        .map(|e| (&e.site, &e.from, Some(&e.to), e.evidence));
    let open = found
        .unresolved
        .iter()
        .map(|u| (&u.site, &u.from, None, "unresolved"));
    let mut refs: Vec<_> = edges.chain(open).collect();
    refs.sort_by_key(|r| (index[r.0.file.as_str()], r.0.line, r.0.column));
    let number = |s: Option<&Site>| {
        s.and_then(|s| defs.get(s))
            .map_or("-".into(), usize::to_string)
    };
    for (site, from, to, class) in refs {
        let target = number(to);
        // A Rust `mod x;` is a target without being a definition of its own.
        let class = if target == "-" { "unresolved" } else { class };
        writeln!(
            out,
            "R\t{}\t{}\t{}\t{}\t{target}\t{class}",
            index[site.file.as_str()],
            clean(&site.text),
            site.line,
            number(from.as_ref()),
        )?;
    }
    out.flush()
}
