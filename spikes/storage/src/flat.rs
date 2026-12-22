//! Hand-written alternative: one immutable, sorted, memory-mapped file per generation.
//!
//! Publication creates a new name (`gen-<n>.seg`) and never replaces an existing file, because a
//! reader may hold the old one open and Windows can refuse to replace it. Readers list the
//! directory and take the highest generation.
use crate::model::*;
use crate::store::*;
use memmap2::Mmap;
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn file_name(g: u64, ext: &str) -> String {
    format!("gen-{g:016x}.{ext}")
}

pub fn newest(dir: &Path, ext: &str) -> Res<Option<(u64, PathBuf)>> {
    let mut best = None;
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let Some(g) = p
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("gen-")?.strip_suffix(ext)?.strip_suffix('.'))
            .and_then(|h| u64::from_str_radix(h, 16).ok())
        else {
            continue;
        };
        if best.as_ref().is_none_or(|(b, _)| g > *b) {
            best = Some((g, p));
        }
    }
    Ok(best)
}

/// One writer at a time. The operating system drops the lock if the writer dies.
pub fn write_lock(dir: &Path) -> Res<File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("write.lock"))?;
    let until = Instant::now() + Duration::from_millis(2000);
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(format!("index is locked by another writer: {e}").into()),
        }
    }
}

/// Sync, then give the file its final, unused name.
pub fn finish(dir: &Path, tmp: &Path, g: u64, ext: &str) -> Res<()> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(tmp)?
        .sync_all()?;
    let to = dir.join(file_name(g, ext));
    if to.exists() {
        return Err(format!("generation {g} already exists").into());
    }
    std::fs::rename(tmp, to)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

/// Best effort. On Windows an old file that a reader still holds stays until a later pass.
pub fn collect(dir: &Path, keep: u64, ext: &str) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("gen-") && n.ends_with(ext) && n < file_name(keep, ext) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

const MAGIC: u64 = 0x3147_4553_5058_455A;
const HEADER: usize = 9 * 8;
const FILE: usize = 16;
const TEXT: usize = 16;
const DEF: usize = 40;
const KEY: usize = 16;
const REF: usize = 40;
const CALLER: usize = 32;

fn write_segment(path: &Path, rows: &Rows, generation: u64) -> Res<()> {
    let mut strings = Vec::new();
    let mut put = |s: &str| {
        let at = (strings.len() as u32, s.len() as u32);
        strings.extend_from_slice(s.as_bytes());
        at
    };
    let mut w = BufWriter::with_capacity(1 << 20, File::create(path)?);
    let mut keys: Vec<(u64, u64)> = rows
        .defs
        .iter()
        .flat_map(|d| [(d.qual, d.sym), (d.name, d.sym)])
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut callers: Vec<&Ref> = rows.refs.iter().filter(|r| r.target != 0).collect();
    callers.sort_unstable_by_key(|r| (r.target, r.src, r.fid, r.ord));
    let counts = [
        rows.files.len(),
        rows.texts.len(),
        rows.defs.len(),
        keys.len(),
        rows.refs.len(),
        callers.len(),
    ];
    let body: usize = counts
        .iter()
        .zip([FILE, TEXT, DEF, KEY, REF, CALLER])
        .map(|(n, s)| n * s)
        .sum();
    for v in [MAGIC, generation]
        .into_iter()
        .chain(counts.map(|c| c as u64))
        .chain([(HEADER + body) as u64])
    {
        w.write_all(&v.to_le_bytes())?;
    }
    let four = |w: &mut BufWriter<File>, vs: &[u32]| {
        vs.iter().try_for_each(|v| w.write_all(&v.to_le_bytes()))
    };
    for (fid, p) in &rows.files {
        let (o, l) = put(p);
        four(&mut w, &[*fid, o, l, 0])?;
    }
    for (id, t) in &rows.texts {
        let (o, l) = put(t);
        w.write_all(&id.to_le_bytes())?;
        four(&mut w, &[o, l])?;
    }
    for d in &rows.defs {
        for v in [d.sym, d.qual, d.name] {
            w.write_all(&v.to_le_bytes())?;
        }
        four(&mut w, &[d.fid, d.start, d.end, 0])?;
    }
    for (k, s) in &keys {
        w.write_all(&k.to_le_bytes())?;
        w.write_all(&s.to_le_bytes())?;
    }
    for r in &rows.refs {
        for v in [r.src, r.key, r.target] {
            w.write_all(&v.to_le_bytes())?;
        }
        four(&mut w, &[r.fid, r.ord, r.line, r.class as u32])?;
    }
    for r in &callers {
        w.write_all(&r.target.to_le_bytes())?;
        w.write_all(&r.src.to_le_bytes())?;
        four(&mut w, &[r.fid, r.line, r.class as u32, 0])?;
    }
    w.write_all(&strings)?;
    w.into_inner()?.sync_all()?;
    Ok(())
}

pub struct Segment {
    map: Mmap,
    counts: [usize; 6],
    starts: [usize; 6],
    strings: usize,
    generation: u64,
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
const SIZES: [usize; 6] = [FILE, TEXT, DEF, KEY, REF, CALLER];

impl Segment {
    fn open(path: &Path) -> Res<Segment> {
        // Safe only because a published segment is never written again.
        let map = unsafe { Mmap::map(&File::open(path)?)? };
        if map.len() < HEADER || u64_at(&map, 0) != MAGIC {
            return Err("not a segment".into());
        }
        let counts: [usize; 6] = std::array::from_fn(|i| u64_at(&map, 16 + i * 8) as usize);
        let mut at = HEADER;
        let starts = std::array::from_fn(|i| {
            let s = at;
            at += counts[i] * SIZES[i];
            s
        });
        let strings = u64_at(&map, 64) as usize;
        if strings != at || map.len() < strings {
            return Err("truncated segment".into());
        }
        Ok(Segment {
            generation: u64_at(&map, 8),
            counts,
            starts,
            strings,
            map,
        })
    }
    fn rec(&self, table: usize, i: usize) -> &[u8] {
        let o = self.starts[table] + i * SIZES[table];
        &self.map[o..o + SIZES[table]]
    }
    /// First record whose leading u64 is at least `key`.
    fn lower(&self, table: usize, key: u64) -> usize {
        let (mut lo, mut hi) = (0, self.counts[table]);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if u64_at(self.rec(table, mid), 0) < key {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        lo
    }
    fn matching(&self, table: usize, key: u64) -> impl Iterator<Item = &[u8]> {
        (self.lower(table, key)..self.counts[table])
            .map(move |i| self.rec(table, i))
            .take_while(move |r| u64_at(r, 0) == key)
    }
    fn text(&self, off: u32, len: u32) -> String {
        let o = self.strings + off as usize;
        String::from_utf8_lossy(&self.map[o..o + len as usize]).into_owned()
    }
    fn def_at(&self, r: &[u8]) -> Def {
        Def {
            sym: u64_at(r, 0),
            qual: u64_at(r, 8),
            name: u64_at(r, 16),
            fid: u32_at(r, 24),
            start: u32_at(r, 28),
            end: u32_at(r, 32),
        }
    }
}
impl Reader for Rc<Segment> {
    fn generation(&self) -> Res<u64> {
        Ok(self.generation)
    }
    fn syms_for_key(&self, key: u64) -> Res<Vec<u64>> {
        Ok(self.matching(3, key).map(|r| u64_at(r, 8)).collect())
    }
    fn def(&self, sym: u64) -> Res<Option<Def>> {
        Ok(self.matching(2, sym).next().map(|r| self.def_at(r)))
    }
    fn path(&self, fid: u32) -> Res<String> {
        let (mut lo, mut hi) = (0, self.counts[0]);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if u32_at(self.rec(0, mid), 0) < fid {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        let r = self.rec(0, lo);
        Ok(self.text(u32_at(r, 4), u32_at(r, 8)))
    }
    fn callers(&self, target: u64) -> Res<Vec<Caller>> {
        Ok(self
            .matching(5, target)
            .map(|r| Caller {
                src: u64_at(r, 8),
                fid: u32_at(r, 16),
                line: u32_at(r, 20),
                class: u32_at(r, 24) as u8,
            })
            .collect())
    }
    fn export(&self) -> Res<Rows> {
        let all = |t: usize| (0..self.counts[t]).map(move |i| self.rec(t, i));
        Ok(Rows {
            files: all(0)
                .map(|r| (u32_at(r, 0), self.text(u32_at(r, 4), u32_at(r, 8))))
                .collect(),
            texts: all(1)
                .map(|r| (u64_at(r, 0), self.text(u32_at(r, 8), u32_at(r, 12))))
                .collect(),
            defs: all(2).map(|r| self.def_at(r)).collect(),
            refs: all(4)
                .map(|r| Ref {
                    src: u64_at(r, 0),
                    key: u64_at(r, 8),
                    target: u64_at(r, 16),
                    fid: u32_at(r, 24),
                    ord: u32_at(r, 28),
                    line: u32_at(r, 32),
                    class: u32_at(r, 36) as u8,
                })
                .collect(),
        })
    }
}

pub struct Flat {
    dir: PathBuf,
    mode: Mode,
    current: RefCell<Option<Rc<Segment>>>,
}
impl Flat {
    pub fn open(dir: &Path, mode: Mode) -> Res<Flat> {
        Ok(Flat {
            dir: dir.into(),
            mode,
            current: RefCell::new(None),
        })
    }
    fn latest(&self) -> Res<Rc<Segment>> {
        let mut last = None;
        for _ in 0..100 {
            let (g, p) = newest(&self.dir, "seg")?.ok_or(Unpublished)?;
            if let Some(s) = self.current.borrow().as_ref().filter(|s| s.generation == g) {
                return Ok(s.clone());
            }
            // A writer may collect this file between the listing and the open. List again.
            match Segment::open(&p) {
                Ok(s) => {
                    let s = Rc::new(s);
                    *self.current.borrow_mut() = Some(s.clone());
                    return Ok(s);
                }
                Err(e) => last = Some(e),
            }
        }
        Err(format!("a published generation cannot be opened: {last:?}").into())
    }
    fn publish(&self, rows: &Rows, g: u64) -> Res<()> {
        assert!(self.mode == Mode::ReadWrite);
        let tmp = self.dir.join("next.tmp");
        write_segment(&tmp, rows, g)?;
        finish(&self.dir, &tmp, g, "seg")?;
        self.latest()?;
        collect(&self.dir, g, "seg");
        Ok(())
    }
}
impl Store for Flat {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>> {
        Ok(Box::new(self.latest()?))
    }
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()> {
        let _lock = write_lock(&self.dir)?;
        let s = self.latest()?;
        let mut m = Mem::load(s.export()?, s.generation);
        f(&mut m);
        self.publish(&m.rows(), m.generation)
    }
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        let _lock = write_lock(&self.dir)?;
        self.publish(rows, generation)
    }
}
