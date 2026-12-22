//! Logical facts, a deterministic synthetic graph, and the store-neutral update algorithm.
//!
//! The binding rule is a stand-in, not zexplore semantics (those belong to ZEXP-9): a reference
//! carries a lookup key, and it resolves only when exactly one definition answers to that key.

use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const RESOLVED: u8 = 1;
pub const AMBIGUOUS: u8 = 2;
pub const UNRESOLVED: u8 = 3;

/// What a parser reports for one file. Depends only on that file's bytes and the parser config.
#[derive(Clone, Debug, Default)]
pub struct FileFacts {
    pub path: String,
    pub defs: Vec<DefFact>,
    pub refs: Vec<RefFact>,
    /// Re-exports: another key for whatever `target` finds. They may chain.
    pub aliases: Vec<AliasFact>,
}
#[derive(Clone, Debug)]
pub struct AliasFact {
    pub key: String,
    pub target: String,
    pub line: u32,
}
#[derive(Clone, Debug)]
pub struct DefFact {
    pub qual: String,
    pub name: String,
    pub start: u32,
    pub end: u32,
}
#[derive(Clone, Debug)]
pub struct RefFact {
    /// Index of the enclosing definition in `FileFacts::defs`.
    pub from: usize,
    pub key: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub sym: u64,
    pub fid: u32,
    pub qual: u64,
    pub name: u64,
    pub start: u32,
    pub end: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub fid: u32,
    pub ord: u32,
    pub src: u64,
    pub key: u64,
    pub line: u32,
    pub class: u8,
    /// Zero when unresolved or ambiguous.
    pub target: u64,
}

/// A whole generation, as rows.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub files: Vec<(u32, String)>,
    pub texts: Vec<(u64, String)>,
    pub defs: Vec<Def>,
    pub refs: Vec<Ref>,
}

#[derive(Clone, Debug, Default)]
pub struct Delta {
    pub upserts: Vec<FileFacts>,
    pub deletes: Vec<String>,
}

/// An alias is stored as a definition row with an odd id, `qual` holding its own key and `name`
/// holding the key it points to. The key table then finds it from either side.
pub fn is_alias(sym: u64) -> bool {
    sym & 1 == 1
}

/// Never zero, so zero can mean "no target".
pub fn id64(parts: &[&[u8]]) -> u64 {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u32).to_le_bytes());
        h.update(p);
    }
    u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap()).max(1)
}
pub fn key_id(s: &str) -> u64 {
    id64(&[s.as_bytes()])
}

/// Definitions in order, then aliases.
fn def_rows(fid: u32, f: &FileFacts) -> Vec<Def> {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    let mut rows: Vec<Def> = f
        .defs
        .iter()
        .map(|d| {
            let dup = seen.entry(&d.qual).or_default();
            *dup += 1;
            Def {
                sym: id64(&[f.path.as_bytes(), d.qual.as_bytes(), &dup.to_le_bytes()]) & !1,
                fid,
                qual: key_id(&d.qual),
                name: key_id(&d.name),
                start: d.start,
                end: d.end,
            }
        })
        .collect();
    for (n, a) in f.aliases.iter().enumerate() {
        rows.push(Def {
            // The target is part of the id, so pointing an alias elsewhere changes its mapping.
            sym: id64(&[
                f.path.as_bytes(),
                a.key.as_bytes(),
                a.target.as_bytes(),
                &(n as u32).to_le_bytes(),
            ]) | 1,
            fid,
            qual: key_id(&a.key),
            name: key_id(&a.target),
            start: a.line,
            end: a.line,
        });
    }
    rows
}
fn key_texts(f: &FileFacts) -> impl Iterator<Item = (&str, &str)> {
    let defs = f.defs.iter().map(|d| (d.qual.as_str(), d.name.as_str()));
    defs.chain(
        f.aliases
            .iter()
            .map(|a| (a.key.as_str(), a.target.as_str())),
    )
}

/// Every definition a key can mean, following aliases. Cycles end the walk.
pub fn resolve(
    key: u64,
    syms: &mut dyn FnMut(u64) -> Vec<u64>,
    def: &mut dyn FnMut(u64) -> Def,
) -> Vec<u64> {
    let (mut found, mut seen, mut todo) = (BTreeSet::new(), BTreeSet::from([key]), vec![key]);
    while let Some(k) = todo.pop() {
        for s in syms(k) {
            if !is_alias(s) {
                found.insert(s);
                continue;
            }
            let a = def(s);
            if a.qual == k && seen.insert(a.name) {
                todo.push(a.name);
            }
        }
    }
    found.into_iter().collect()
}

pub fn bind(candidates: &[u64]) -> (u64, u8) {
    match candidates {
        [] => (0, UNRESOLVED),
        [one] => (*one, RESOLVED),
        _ => (0, AMBIGUOUS),
    }
}

/// A clean build.
pub fn resolve_all(facts: &[FileFacts]) -> Rows {
    let mut rows = Rows::default();
    let mut texts: BTreeMap<u64, String> = BTreeMap::new();
    let mut by_key: HashMap<u64, Vec<u64>> = HashMap::new();
    let mut per_file = Vec::with_capacity(facts.len());
    for (i, f) in facts.iter().enumerate() {
        let fid = i as u32 + 1;
        rows.files.push((fid, f.path.clone()));
        let defs = def_rows(fid, f);
        for (d, (qual, name)) in defs.iter().zip(key_texts(f)) {
            texts.entry(d.qual).or_insert_with(|| qual.into());
            texts.entry(d.name).or_insert_with(|| name.into());
            by_key.entry(d.qual).or_default().push(d.sym);
            if d.name != d.qual {
                by_key.entry(d.name).or_default().push(d.sym);
            }
        }
        per_file.push(defs);
    }
    let aliases: HashMap<u64, Def> = per_file
        .iter()
        .flatten()
        .filter(|d| is_alias(d.sym))
        .map(|d| (d.sym, d.clone()))
        .collect();
    let mut bound: HashMap<u64, (u64, u8)> = HashMap::new();
    for (i, f) in facts.iter().enumerate() {
        for (ord, r) in f.refs.iter().enumerate() {
            let key = key_id(&r.key);
            texts.entry(key).or_insert_with(|| r.key.clone());
            let (target, class) = *bound.entry(key).or_insert_with(|| {
                bind(&resolve(
                    key,
                    &mut |k| by_key.get(&k).cloned().unwrap_or_default(),
                    &mut |s| aliases[&s].clone(),
                ))
            });
            rows.refs.push(Ref {
                fid: i as u32 + 1,
                ord: ord as u32,
                src: per_file[i][r.from].sym,
                key,
                line: r.line,
                class,
                target,
            });
        }
    }
    rows.defs = per_file.into_iter().flatten().collect();
    rows.defs.sort_by_key(|d| d.sym);
    rows.texts = texts.into_iter().collect();
    rows
}

/// Mutations a store offers inside one write transaction.
pub trait Tx {
    fn file_id(&mut self, path: &str) -> Option<u32>;
    fn add_file(&mut self, path: &str) -> u32;
    fn del_file(&mut self, fid: u32, path: &str);
    fn put_text(&mut self, id: u64, text: &str);
    fn def(&mut self, sym: u64) -> Def;
    fn defs_of(&mut self, fid: u32) -> Vec<Def>;
    fn refs_of(&mut self, fid: u32) -> Vec<Ref>;
    fn put_def(&mut self, d: &Def);
    fn del_def(&mut self, d: &Def);
    fn put_ref(&mut self, r: &Ref);
    fn del_ref(&mut self, r: &Ref);
    fn syms_for_key(&mut self, key: u64) -> Vec<u64>;
    fn refs_for_key(&mut self, key: u64) -> Vec<Ref>;
    fn set_generation(&mut self, g: u64);
}

fn bind_key(tx: &mut dyn Tx, key: u64) -> (u64, u8) {
    let tx = std::cell::RefCell::new(tx);
    bind(&resolve(
        key,
        &mut |k| tx.borrow_mut().syms_for_key(k),
        &mut |s| tx.borrow_mut().def(s),
    ))
}

/// Replace the facts of the files in `delta`, then rebind every reference, in any file, whose
/// lookup key now maps to something else. A key is dirty when its set of definitions or aliases
/// changed, or when it leads to a dirty key through aliases. This includes references that
/// previously found nothing.
/// Returns how many references outside the edited files were rebound.
pub fn apply(tx: &mut dyn Tx, delta: &Delta, generation: u64) -> usize {
    let mut before: BTreeSet<(u64, u64)> = BTreeSet::new();
    let mut after: BTreeSet<(u64, u64)> = BTreeSet::new();
    let mut drop_facts = |tx: &mut dyn Tx, fid: u32| {
        for d in tx.defs_of(fid) {
            before.insert((d.qual, d.sym));
            before.insert((d.name, d.sym));
            tx.del_def(&d);
        }
        for r in tx.refs_of(fid) {
            tx.del_ref(&r);
        }
    };
    for path in &delta.deletes {
        if let Some(fid) = tx.file_id(path) {
            drop_facts(tx, fid);
            tx.del_file(fid, path);
        }
    }
    let mut placed = Vec::new();
    for f in &delta.upserts {
        let fid = match tx.file_id(&f.path) {
            Some(fid) => {
                drop_facts(tx, fid);
                fid
            }
            None => tx.add_file(&f.path),
        };
        let defs = def_rows(fid, f);
        for (d, (qual, name)) in defs.iter().zip(key_texts(f)) {
            tx.put_text(d.qual, qual);
            tx.put_text(d.name, name);
            tx.put_def(d);
            after.insert((d.qual, d.sym));
            after.insert((d.name, d.sym));
        }
        placed.push((f, fid, defs));
    }
    for (f, fid, defs) in &placed {
        for (ord, r) in f.refs.iter().enumerate() {
            let key = key_id(&r.key);
            tx.put_text(key, &r.key);
            let (target, class) = bind_key(tx, key);
            tx.put_ref(&Ref {
                fid: *fid,
                ord: ord as u32,
                src: defs[r.from].sym,
                key,
                line: r.line,
                class,
                target,
            });
        }
    }
    let mut dirty: BTreeSet<u64> = before
        .symmetric_difference(&after)
        .map(|(k, _)| *k)
        .collect();
    let mut todo: Vec<u64> = dirty.iter().copied().collect();
    while let Some(k) = todo.pop() {
        for s in tx.syms_for_key(k) {
            if is_alias(s) {
                let a = tx.def(s);
                if a.name == k && dirty.insert(a.qual) {
                    todo.push(a.qual);
                }
            }
        }
    }
    let mut rebound = 0;
    for key in dirty {
        let (target, class) = bind_key(tx, key);
        for r in tx.refs_for_key(key) {
            if (r.target, r.class) != (target, class) {
                tx.del_ref(&r);
                tx.put_ref(&Ref { target, class, ..r });
                rebound += 1;
            }
        }
    }
    tx.set_generation(generation);
    rebound
}

/// Digest of the facts a query can observe. Ignores internal ids and row order.
pub fn digest(rows: &Rows) -> String {
    let path: HashMap<u32, &str> = rows.files.iter().map(|(f, p)| (*f, p.as_str())).collect();
    let text: HashMap<u64, &str> = rows.texts.iter().map(|(k, t)| (*k, t.as_str())).collect();
    let mut lines: Vec<String> = rows.files.iter().map(|(_, p)| format!("F {p}")).collect();
    let label: HashMap<u64, String> = rows
        .defs
        .iter()
        .map(|d| (d.sym, format!("{}#{}", path[&d.fid], text[&d.qual])))
        .collect();
    for d in &rows.defs {
        lines.push(format!(
            "D {} {} {}-{}",
            label[&d.sym], text[&d.name], d.start, d.end
        ));
    }
    for r in &rows.refs {
        let target = if r.target == 0 {
            "-"
        } else {
            &label[&r.target]
        };
        lines.push(format!(
            "R {} {:08} {} {} {} {} {target}",
            path[&r.fid], r.ord, label[&r.src], text[&r.key], r.line, r.class
        ));
    }
    lines.sort_unstable();
    let mut h = blake3::Hasher::new();
    for l in &lines {
        h.update(l.as_bytes());
        h.update(b"\n");
    }
    h.finalize().to_hex()[..16].to_string()
}

/// In-memory store. The oracle for every other store, and the working set for `flat`.
#[derive(Default)]
pub struct Mem {
    pub generation: u64,
    pub files: BTreeMap<u32, String>,
    pub ids: HashMap<String, u32>,
    pub texts: HashMap<u64, String>,
    pub defs: HashMap<u64, Def>,
    pub file_defs: HashMap<u32, Vec<u64>>,
    pub keys: HashMap<u64, Vec<u64>>,
    pub refs: BTreeMap<(u32, u32), Ref>,
    pub ref_keys: HashMap<u64, BTreeSet<(u32, u32)>>,
}

impl Mem {
    pub fn load(rows: Rows, generation: u64) -> Mem {
        let mut m = Mem {
            generation,
            ..Mem::default()
        };
        for (fid, p) in rows.files {
            m.ids.insert(p.clone(), fid);
            m.files.insert(fid, p);
        }
        m.texts = rows.texts.into_iter().collect();
        for d in &rows.defs {
            m.put_def(d);
        }
        for r in &rows.refs {
            m.put_ref(r);
        }
        m
    }
    pub fn rows(&self) -> Rows {
        let mut defs: Vec<Def> = self.defs.values().cloned().collect();
        defs.sort_by_key(|d| d.sym);
        let mut texts: Vec<_> = self.texts.iter().map(|(k, t)| (*k, t.clone())).collect();
        texts.sort();
        Rows {
            files: self.files.iter().map(|(f, p)| (*f, p.clone())).collect(),
            texts,
            defs,
            refs: self.refs.values().cloned().collect(),
        }
    }
}

impl Tx for Mem {
    fn file_id(&mut self, path: &str) -> Option<u32> {
        self.ids.get(path).copied()
    }
    fn add_file(&mut self, path: &str) -> u32 {
        let fid = self.files.keys().next_back().map_or(1, |f| f + 1);
        self.files.insert(fid, path.into());
        self.ids.insert(path.into(), fid);
        fid
    }
    fn del_file(&mut self, fid: u32, path: &str) {
        self.files.remove(&fid);
        self.ids.remove(path);
    }
    fn put_text(&mut self, id: u64, text: &str) {
        let t = self.texts.entry(id).or_insert_with(|| text.into());
        assert_eq!(t, text, "64-bit key collision");
    }
    fn def(&mut self, sym: u64) -> Def {
        self.defs[&sym].clone()
    }
    fn defs_of(&mut self, fid: u32) -> Vec<Def> {
        let ids = self.file_defs.get(&fid).cloned().unwrap_or_default();
        ids.iter().map(|s| self.defs[s].clone()).collect()
    }
    fn refs_of(&mut self, fid: u32) -> Vec<Ref> {
        self.refs
            .range((fid, 0)..=(fid, u32::MAX))
            .map(|(_, r)| r.clone())
            .collect()
    }
    fn put_def(&mut self, d: &Def) {
        self.defs.insert(d.sym, d.clone());
        self.file_defs.entry(d.fid).or_default().push(d.sym);
        for k in BTreeSet::from([d.qual, d.name]) {
            self.keys.entry(k).or_default().push(d.sym);
        }
    }
    fn del_def(&mut self, d: &Def) {
        self.defs.remove(&d.sym);
        self.file_defs
            .get_mut(&d.fid)
            .unwrap()
            .retain(|s| *s != d.sym);
        for k in BTreeSet::from([d.qual, d.name]) {
            self.keys.get_mut(&k).unwrap().retain(|s| *s != d.sym);
        }
    }
    fn put_ref(&mut self, r: &Ref) {
        self.refs.insert((r.fid, r.ord), r.clone());
        self.ref_keys
            .entry(r.key)
            .or_default()
            .insert((r.fid, r.ord));
    }
    fn del_ref(&mut self, r: &Ref) {
        self.refs.remove(&(r.fid, r.ord));
        self.ref_keys
            .get_mut(&r.key)
            .unwrap()
            .remove(&(r.fid, r.ord));
    }
    fn syms_for_key(&mut self, key: u64) -> Vec<u64> {
        self.keys.get(&key).cloned().unwrap_or_default()
    }
    fn refs_for_key(&mut self, key: u64) -> Vec<Ref> {
        let at = self.ref_keys.get(&key).cloned().unwrap_or_default();
        at.iter().map(|k| self.refs[k].clone()).collect()
    }
    fn set_generation(&mut self, g: u64) {
        self.generation = g;
    }
}

/// SplitMix64. Enough for a reproducible graph.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub const DEFS_PER_FILE: usize = 20;
pub const REFS_PER_FILE: usize = 100;
pub const CANARIES: [&str; 2] = ["aaa/canary.rs", "zzz/canary.rs"];

const VERBS: [&str; 24] = [
    "parse", "load", "store", "open", "close", "build", "render", "encode", "decode", "merge",
    "split", "resolve", "index", "visit", "apply", "check", "flush", "read", "write", "send",
    "poll", "retry", "format", "bind",
];

pub fn path_of(i: usize) -> String {
    format!("crates/c{}/src/m{}/file_{i}.rs", i % 40, i % 400)
}
/// Each file has 18 unique function names and 2 drawn from a small shared pool.
fn def_name(i: usize, d: usize) -> String {
    if d < 2 {
        format!("{}_common", VERBS[(i + d * 7) % VERBS.len()])
    } else {
        format!("{}_{i}_{d}", VERBS[d])
    }
}
fn qual_name(i: usize, d: usize) -> String {
    format!("c{}::m{}::file_{i}::{}", i % 40, i % 400, def_name(i, d))
}

/// `version` moves lines and changes which symbols are referenced, as an edit to a body would.
pub fn make_file(i: usize, files: usize, seed: u64, version: u64) -> FileFacts {
    let mut rng = Rng(seed
        ^ (i as u64).wrapping_mul(0x1000_0000_01B3)
        ^ version.wrapping_mul(0xD6E8_FEB8_6659_FD93));
    let shift = (version % 50) as u32;
    let defs = (0..DEFS_PER_FILE)
        .map(|d| {
            let start = 1 + shift + d as u32 * 30;
            DefFact {
                qual: qual_name(i, d),
                name: def_name(i, d),
                start,
                end: start + 25,
            }
        })
        .collect();
    let refs = (0..REFS_PER_FILE)
        .map(|r| {
            let from = r % DEFS_PER_FILE;
            // Squaring favours low indexes: a few symbols collect thousands of callers.
            let u = rng.unit();
            let t = ((u * u) * (files * DEFS_PER_FILE) as f64) as usize;
            let (ti, td) = (t / DEFS_PER_FILE, t % DEFS_PER_FILE);
            let key = match rng.below(100) {
                0..70 => qual_name(ti, td),
                70..90 => def_name(ti, td),
                _ => format!("external_{}::call", rng.below(2000)),
            };
            RefFact {
                from,
                key,
                line: 2 + shift + from as u32 * 30 + (r / DEFS_PER_FILE) as u32,
            }
        })
        .collect();
    FileFacts {
        path: path_of(i),
        defs,
        refs,
        aliases: vec![],
    }
}

/// Two files whose only definition starts on line `generation`. A reader that ever sees them
/// disagree has mixed two generations.
pub fn canaries(generation: u64) -> Vec<FileFacts> {
    CANARIES
        .iter()
        .map(|p| FileFacts {
            path: p.to_string(),
            defs: vec![DefFact {
                qual: format!("canary::{p}"),
                name: format!("canary::{p}"),
                start: generation as u32,
                end: generation as u32,
            }],
            ..FileFacts::default()
        })
        .collect()
}

pub fn make_repo(files: usize, seed: u64) -> Vec<FileFacts> {
    let mut v: Vec<FileFacts> = (0..files).map(|i| make_file(i, files, seed, 0)).collect();
    v.extend(canaries(1));
    v
}

/// The edit that takes generation `g - 1` to `g`: body edits, plus one renamed definition when
/// `rename` is set.
pub fn make_delta(files: usize, seed: u64, g: u64, edited: usize, rename: bool) -> Delta {
    let mut rng = Rng(seed ^ g.wrapping_mul(0xA076_1D64_78BD_642F));
    let mut chosen = BTreeSet::new();
    while chosen.len() < edited.min(files) {
        chosen.insert(rng.below(files));
    }
    let mut upserts = canaries(g);
    for (n, i) in chosen.into_iter().enumerate() {
        let mut f = make_file(i, files, seed, g);
        if rename && n == 0 {
            let d = &mut f.defs[5];
            d.name = format!("{}_renamed_{g}", d.name);
            d.qual = format!("{}_renamed_{g}", d.qual);
        }
        upserts.push(f);
    }
    Delta {
        upserts,
        deletes: vec![],
    }
}
