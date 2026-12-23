//! What every candidate store must offer.
use crate::model::*;
use std::path::Path;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub const KINDS: [&str; 6] = [
    "sqlite-full",
    "sqlite-normal",
    "sqlite-copy",
    "redb",
    "lmdb",
    "flat",
];

/// The index is sound and holds no generation. Only a store that has positively checked this may
/// return it. Damage, refusal and lock errors are something else.
#[derive(Debug)]
pub struct Unpublished;
/// The file needs a writer to repair it before anyone may read it.
#[derive(Debug)]
pub struct NeedsWriter;
/// One snapshot held rows from two generations.
#[derive(Debug)]
pub struct Mixed(String);
impl std::fmt::Display for Mixed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "mixed generations: {}", self.0)
    }
}
impl std::error::Error for Mixed {}
impl std::fmt::Display for Unpublished {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("no generation published")
    }
}
impl std::fmt::Display for NeedsWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a writer must repair the file first")
    }
}
impl std::error::Error for Unpublished {}
impl std::error::Error for NeedsWriter {}

#[derive(Clone, Debug)]
pub struct Caller {
    pub src: u64,
    pub fid: u32,
    pub line: u32,
    pub class: u8,
}

/// One consistent generation.
pub trait Reader {
    fn generation(&self) -> Res<u64>;
    fn syms_for_key(&self, key: u64) -> Res<Vec<u64>>;
    fn def(&self, sym: u64) -> Res<Option<Def>>;
    fn path(&self, fid: u32) -> Res<String>;
    fn callers(&self, target: u64) -> Res<Vec<Caller>>;
    /// Places that use this name and have no target. Only SQLite offers it.
    fn unresolved(&self, _key: u64) -> Res<Vec<(u32, u32)>> {
        Err("this store does not offer it".into())
    }
    fn export(&self) -> Res<Rows>;
}

pub trait Store {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>>;
    /// Runs `f` in one write transaction and publishes it durably.
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()>;
    /// Replaces everything with `rows` in one transaction, as a config change would.
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()>;
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    ReadWrite,
    ReadOnly,
}

/// Opens the store. A writable open creates it. `Ok` says nothing about a complete generation:
/// `Reader::generation` fails when none was published.
pub fn open(kind: &str, dir: &Path, mode: Mode) -> Res<Box<dyn Store>> {
    Ok(match kind {
        "sqlite-full" => Box::new(crate::sqlite::Wal::open(dir, mode, "FULL")?),
        "sqlite-normal" => Box::new(crate::sqlite::Wal::open(dir, mode, "NORMAL")?),
        "sqlite-immutable-on-live" => Box::new(crate::sqlite::Wal::open_immutable(dir)?),
        "sqlite-copy" | "sqlite-export" => Box::new(crate::sqlite::Copy::open(dir, mode)?),
        "redb" => Box::new(crate::kv::Redb::open(dir, mode)?),
        "lmdb" => Box::new(crate::kv::Lmdb::open(dir, mode)?),
        "flat" => Box::new(crate::flat::Flat::open(dir, mode)?),
        _ => return Err(format!("unknown store {kind}").into()),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub depth: u32,
    pub path: String,
    pub line: u32,
    pub symbol: u64,
    pub class: u8,
}

/// Definitions for a key as (path, start, end), ordered by path and line.
pub fn lookup(r: &dyn Reader, key: &str) -> Res<Vec<(String, u32, u32)>> {
    let mut out = Vec::new();
    let mut failed = None;
    let found = resolve(
        key_id(key),
        &mut |k| {
            r.syms_for_key(k).unwrap_or_else(|e| {
                failed = Some(e);
                vec![]
            })
        },
        &mut |s| {
            r.def(s)
                .ok()
                .flatten()
                .expect("an alias row for an alias id")
        },
    );
    if let Some(e) = failed {
        return Err(e);
    }
    for s in found {
        let d = r.def(s)?.ok_or("dangling symbol")?;
        out.push((r.path(d.fid)?, d.start, d.end));
    }
    out.sort();
    Ok(out)
}

/// Breadth-first callers. Order depends on paths and lines, never on internal ids, so the cut
/// made by `max_edges` is the same for a clean and an incremental build. True means truncated.
pub fn callers(r: &dyn Reader, target: u64, depth: u32, max_edges: usize) -> Res<(Vec<Hit>, bool)> {
    let mut seen = std::collections::HashSet::from([target]);
    let mut frontier = vec![target];
    let mut out = Vec::new();
    for level in 1..=depth {
        let mut next = Vec::new();
        for t in frontier {
            let mut hits = Vec::new();
            for c in r.callers(t)? {
                hits.push(Hit {
                    depth: level,
                    path: r.path(c.fid)?,
                    line: c.line,
                    symbol: c.src,
                    class: c.class,
                });
            }
            hits.sort();
            for h in hits {
                if out.len() == max_edges {
                    return Ok((out, true));
                }
                if seen.insert(h.symbol) {
                    next.push(h.symbol);
                }
                out.push(h);
            }
        }
        frontier = next;
    }
    Ok((out, false))
}

/// Error when the two canaries and the generation disagree.
pub fn check_canaries(r: &dyn Reader) -> Res<u64> {
    let g = r.generation()?;
    for p in CANARIES {
        let hit = lookup(r, &format!("canary::{p}"))?;
        if hit.len() != 1 || hit[0].1 as u64 != g {
            return Err(Mixed(format!("{g} against {hit:?}")).into());
        }
    }
    Ok(g)
}

pub fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok()?.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}
