//! Ordered key-value stores (redb and LMDB) behind one table layout.
use crate::model::*;
use crate::store::*;
use heed::CommitOrAbort;
use heed::types::Bytes;
use redb::{ReadableDatabase, ReadableTable, TableDefinition};
use std::collections::BTreeSet;
use std::path::Path;

const NAMES: [&str; 10] = [
    "meta",
    "files",
    "paths",
    "texts",
    "defs",
    "file_defs",
    "keys",
    "refs",
    "ref_keys",
    "callers",
];
const META: usize = 0;
const FILES: usize = 1;
const PATHS: usize = 2;
const TEXTS: usize = 3;
const DEFS: usize = 4;
const FILE_DEFS: usize = 5;
const KEYS: usize = 6;
const REFS: usize = 7;
const REF_KEYS: usize = 8;
const CALLERS: usize = 9;

type Visit<'v> = &'v mut dyn FnMut(&[u8], &[u8]);
trait KvRead {
    fn get(&self, t: usize, k: &[u8]) -> Res<Option<Vec<u8>>>;
    fn scan(&self, t: usize, prefix: &[u8], f: Visit) -> Res<()>;
}
trait KvWrite: KvRead {
    fn put(&mut self, t: usize, k: &[u8], v: &[u8]) -> Res<()>;
    fn del(&mut self, t: usize, k: &[u8]) -> Res<()>;
    fn clear(&mut self) -> Res<()>;
}

/// Big-endian, so byte order is numeric order.
#[derive(Default)]
struct B(Vec<u8>);
impl B {
    fn q(mut self, v: u64) -> B {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn d(mut self, v: u32) -> B {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
}
fn b() -> B {
    B(Vec::with_capacity(32))
}
fn q(v: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(v[o..o + 8].try_into().unwrap())
}
fn d(v: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(v[o..o + 4].try_into().unwrap())
}
fn def_of(sym: u64, v: &[u8]) -> Def {
    Def {
        sym,
        qual: q(v, 0),
        name: q(v, 8),
        fid: d(v, 16),
        start: d(v, 20),
        end: d(v, 24),
    }
}
fn ref_of(k: &[u8], v: &[u8]) -> Ref {
    Ref {
        fid: d(k, 0),
        ord: d(k, 4),
        src: q(v, 0),
        key: q(v, 8),
        target: q(v, 16),
        line: d(v, 24),
        class: v[28],
    }
}
fn def_kv(x: &Def) -> (Vec<u8>, Vec<u8>) {
    (
        b().q(x.sym).0,
        b().q(x.qual).q(x.name).d(x.fid).d(x.start).d(x.end).0,
    )
}
fn ref_kv(r: &Ref) -> (Vec<u8>, Vec<u8>) {
    let mut v = b().q(r.src).q(r.key).q(r.target).d(r.line).0;
    v.push(r.class);
    (b().d(r.fid).d(r.ord).0, v)
}
fn caller_kv(r: &Ref) -> (Vec<u8>, Vec<u8>) {
    let mut v = b().d(r.line).0;
    v.push(r.class);
    (b().q(r.target).q(r.src).d(r.fid).d(r.ord).0, v)
}

struct KvTx<W>(W);
impl<W: KvWrite> KvTx<W> {
    fn load(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        self.0.clear()?;
        // Tables one at a time, each in key order.
        for (fid, p) in &rows.files {
            self.0.put(FILES, &b().d(*fid).0, p.as_bytes())?;
        }
        let mut paths: Vec<_> = rows.files.iter().collect();
        paths.sort_by(|x, y| x.1.cmp(&y.1));
        for (fid, p) in paths {
            self.0.put(PATHS, p.as_bytes(), &b().d(*fid).0)?;
        }
        for (k, t) in &rows.texts {
            self.0.put(TEXTS, &b().q(*k).0, t.as_bytes())?;
        }
        let mut sets: [Vec<Vec<u8>>; 3] = Default::default();
        for x in &rows.defs {
            let (k, v) = def_kv(x);
            self.0.put(DEFS, &k, &v)?;
            sets[0].push(b().d(x.fid).q(x.sym).0);
            sets[1].push(b().q(x.qual).q(x.sym).0);
            sets[1].push(b().q(x.name).q(x.sym).0);
        }
        let mut callers = Vec::new();
        for r in &rows.refs {
            let (k, v) = ref_kv(r);
            self.0.put(REFS, &k, &v)?;
            sets[2].push(b().q(r.key).d(r.fid).d(r.ord).0);
            if r.target != 0 {
                callers.push(caller_kv(r));
            }
        }
        for (t, mut set) in [FILE_DEFS, KEYS, REF_KEYS].into_iter().zip(sets) {
            set.sort_unstable();
            set.dedup();
            for k in set {
                self.0.put(t, &k, b"")?;
            }
        }
        callers.sort_unstable();
        for (k, v) in callers {
            self.0.put(CALLERS, &k, &v)?;
        }
        self.0.put(META, b"generation", &b().q(generation).0)
    }
}
fn keys_of<R: KvRead>(r: &R, t: usize, prefix: &[u8]) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    r.scan(t, prefix, &mut |k, _| v.push(k.to_vec())).unwrap();
    v
}
impl<W: KvWrite> Tx for KvTx<W> {
    fn file_id(&mut self, path: &str) -> Option<u32> {
        self.0
            .get(PATHS, path.as_bytes())
            .unwrap()
            .map(|v| d(&v, 0))
    }
    fn add_file(&mut self, path: &str) -> u32 {
        let next = self.0.get(META, b"next_file").unwrap().map(|v| d(&v, 0));
        let fid = next.unwrap_or_else(|| {
            keys_of(&self.0, FILES, b"")
                .last()
                .map_or(1, |k| d(k, 0) + 1)
        });
        self.0.put(META, b"next_file", &b().d(fid + 1).0).unwrap();
        self.0.put(FILES, &b().d(fid).0, path.as_bytes()).unwrap();
        self.0.put(PATHS, path.as_bytes(), &b().d(fid).0).unwrap();
        fid
    }
    fn del_file(&mut self, fid: u32, path: &str) {
        self.0.del(FILES, &b().d(fid).0).unwrap();
        self.0.del(PATHS, path.as_bytes()).unwrap();
    }
    fn put_text(&mut self, id: u64, text: &str) {
        let k = b().q(id).0;
        match self.0.get(TEXTS, &k).unwrap() {
            Some(t) => assert_eq!(t, text.as_bytes(), "64-bit key collision"),
            None => self.0.put(TEXTS, &k, text.as_bytes()).unwrap(),
        }
    }
    fn def(&mut self, sym: u64) -> Def {
        def_of(sym, &self.0.get(DEFS, &b().q(sym).0).unwrap().unwrap())
    }
    fn defs_of(&mut self, fid: u32) -> Vec<Def> {
        let keys = keys_of(&self.0, FILE_DEFS, &b().d(fid).0);
        keys.iter()
            .map(|k| {
                let sym = q(k, 4);
                def_of(sym, &self.0.get(DEFS, &b().q(sym).0).unwrap().unwrap())
            })
            .collect()
    }
    fn refs_of(&mut self, fid: u32) -> Vec<Ref> {
        let mut out = Vec::new();
        self.0
            .scan(REFS, &b().d(fid).0, &mut |k, v| out.push(ref_of(k, v)))
            .unwrap();
        out
    }
    fn put_def(&mut self, x: &Def) {
        let (k, v) = def_kv(x);
        self.0.put(DEFS, &k, &v).unwrap();
        self.0
            .put(FILE_DEFS, &b().d(x.fid).q(x.sym).0, b"")
            .unwrap();
        for key in BTreeSet::from([x.qual, x.name]) {
            self.0.put(KEYS, &b().q(key).q(x.sym).0, b"").unwrap();
        }
    }
    fn del_def(&mut self, x: &Def) {
        self.0.del(DEFS, &b().q(x.sym).0).unwrap();
        self.0.del(FILE_DEFS, &b().d(x.fid).q(x.sym).0).unwrap();
        for key in BTreeSet::from([x.qual, x.name]) {
            self.0.del(KEYS, &b().q(key).q(x.sym).0).unwrap();
        }
    }
    fn put_ref(&mut self, r: &Ref) {
        let (k, v) = ref_kv(r);
        self.0.put(REFS, &k, &v).unwrap();
        self.0
            .put(REF_KEYS, &b().q(r.key).d(r.fid).d(r.ord).0, b"")
            .unwrap();
        if r.target != 0 {
            let (k, v) = caller_kv(r);
            self.0.put(CALLERS, &k, &v).unwrap();
        }
    }
    fn del_ref(&mut self, r: &Ref) {
        self.0.del(REFS, &b().d(r.fid).d(r.ord).0).unwrap();
        self.0
            .del(REF_KEYS, &b().q(r.key).d(r.fid).d(r.ord).0)
            .unwrap();
        if r.target != 0 {
            self.0.del(CALLERS, &caller_kv(r).0).unwrap();
        }
    }
    fn syms_for_key(&mut self, key: u64) -> Vec<u64> {
        keys_of(&self.0, KEYS, &b().q(key).0)
            .iter()
            .map(|k| q(k, 8))
            .collect()
    }
    fn refs_for_key(&mut self, key: u64) -> Vec<Ref> {
        keys_of(&self.0, REF_KEYS, &b().q(key).0)
            .iter()
            .map(|k| ref_of(&k[8..], &self.0.get(REFS, &k[8..]).unwrap().unwrap()))
            .collect()
    }
    fn set_generation(&mut self, g: u64) {
        self.0.put(META, b"generation", &b().q(g).0).unwrap();
    }
}

struct KvSnap<R>(R);
fn utf8(v: Vec<u8>) -> String {
    String::from_utf8_lossy(&v).into_owned()
}
impl<R: KvRead> Reader for KvSnap<R> {
    fn generation(&self) -> Res<u64> {
        if let Some(g) = self.0.get(META, b"generation")? {
            return Ok(q(&g, 0));
        }
        // LMDB creates its tables before the first generation. They must all still be empty.
        for t in 0..NAMES.len() {
            let mut rows = 0;
            self.0.scan(t, b"", &mut |_, _| rows += 1)?;
            if rows > 0 {
                return Err(format!("{} has rows and no generation", NAMES[t]).into());
            }
        }
        Err(Unpublished.into())
    }
    fn syms_for_key(&self, key: u64) -> Res<Vec<u64>> {
        let mut out = Vec::new();
        self.0
            .scan(KEYS, &b().q(key).0, &mut |k, _| out.push(q(k, 8)))?;
        Ok(out)
    }
    fn def(&self, sym: u64) -> Res<Option<Def>> {
        Ok(self.0.get(DEFS, &b().q(sym).0)?.map(|v| def_of(sym, &v)))
    }
    fn path(&self, fid: u32) -> Res<String> {
        Ok(utf8(
            self.0.get(FILES, &b().d(fid).0)?.ok_or("dangling file")?,
        ))
    }
    fn callers(&self, target: u64) -> Res<Vec<Caller>> {
        let mut out = Vec::new();
        self.0.scan(CALLERS, &b().q(target).0, &mut |k, v| {
            out.push(Caller {
                src: q(k, 8),
                fid: d(k, 16),
                line: d(v, 0),
                class: v[4],
            })
        })?;
        Ok(out)
    }
    fn export(&self) -> Res<Rows> {
        let mut r = Rows::default();
        self.0.scan(FILES, b"", &mut |k, v| {
            r.files.push((d(k, 0), utf8(v.into())))
        })?;
        self.0.scan(TEXTS, b"", &mut |k, v| {
            r.texts.push((q(k, 0), utf8(v.into())))
        })?;
        self.0
            .scan(DEFS, b"", &mut |k, v| r.defs.push(def_of(q(k, 0), v)))?;
        self.0
            .scan(REFS, b"", &mut |k, v| r.refs.push(ref_of(k, v)))?;
        Ok(r)
    }
}

// ---- redb ----

type Slice = &'static [u8];
fn table(i: usize) -> TableDefinition<'static, Slice, Slice> {
    TableDefinition::new(NAMES[i])
}
fn scan_redb<T: ReadableTable<Slice, Slice>>(t: &T, prefix: &[u8], f: Visit) -> Res<()> {
    for e in t.range(prefix..)? {
        let (k, v) = e?;
        if !k.value().starts_with(prefix) {
            break;
        }
        f(k.value(), v.value());
    }
    Ok(())
}
struct RedbW<'t>(Vec<redb::Table<'t, Slice, Slice>>);
impl KvRead for RedbW<'_> {
    fn get(&self, t: usize, k: &[u8]) -> Res<Option<Vec<u8>>> {
        Ok(self.0[t].get(k)?.map(|v| v.value().to_vec()))
    }
    fn scan(&self, t: usize, prefix: &[u8], f: Visit) -> Res<()> {
        scan_redb(&self.0[t], prefix, f)
    }
}
impl KvWrite for RedbW<'_> {
    fn put(&mut self, t: usize, k: &[u8], v: &[u8]) -> Res<()> {
        self.0[t].insert(k, v)?;
        Ok(())
    }
    fn del(&mut self, t: usize, k: &[u8]) -> Res<()> {
        self.0[t].remove(k)?;
        Ok(())
    }
    fn clear(&mut self) -> Res<()> {
        for t in &mut self.0 {
            t.retain(|_, _| false)?;
        }
        Ok(())
    }
}
struct RedbR(Vec<redb::ReadOnlyTable<Slice, Slice>>);
impl KvRead for RedbR {
    fn get(&self, t: usize, k: &[u8]) -> Res<Option<Vec<u8>>> {
        Ok(self.0[t].get(k)?.map(|v| v.value().to_vec()))
    }
    fn scan(&self, t: usize, prefix: &[u8], f: Visit) -> Res<()> {
        scan_redb(&self.0[t], prefix, f)
    }
}

/// Opened in the multi-process mode added in redb 4, because several agents share one index.
pub enum Redb {
    Writer(redb::Database),
    Reader(redb::ReadOnlyDatabase),
}
impl Redb {
    pub fn open(dir: &Path, mode: Mode) -> Res<Redb> {
        let p = dir.join("index.redb");
        let mut builder = redb::Database::builder();
        builder.set_concurrency_mode(redb::ConcurrencyMode::MultiWriter);
        Ok(match mode {
            Mode::ReadWrite => Redb::Writer(builder.create(p)?),
            Mode::ReadOnly if !p.try_exists()? => return Err(Unpublished.into()),
            Mode::ReadOnly => match builder.open_read_only(p) {
                Err(redb::DatabaseError::RepairAborted) => return Err(NeedsWriter.into()),
                r => Redb::Reader(r?),
            },
        })
    }
    fn txn(&self, f: &mut dyn FnMut(&mut KvTx<RedbW>) -> Res<()>) -> Res<()> {
        let Redb::Writer(db) = self else {
            return Err("opened read-only".into());
        };
        let until = std::time::Instant::now() + std::time::Duration::from_millis(2000);
        let txn = loop {
            match db.try_begin_write() {
                Ok(t) => break t,
                Err(redb::TransactionError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(5))
                }
                Err(e) => return Err(e.into()),
            }
        };
        {
            let tables = (0..NAMES.len())
                .map(|i| txn.open_table(table(i)))
                .collect::<Result<_, _>>()?;
            f(&mut KvTx(RedbW(tables)))?;
        }
        txn.commit()?;
        Ok(())
    }
}
impl Store for Redb {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>> {
        let txn = match self {
            Redb::Writer(db) => db.begin_read()?,
            Redb::Reader(db) => db.begin_read()?,
        };
        // The tables and the first generation commit together, so either all exist or none.
        if txn.list_tables()?.next().is_none() {
            return Err(Unpublished.into());
        }
        let tables = (0..NAMES.len())
            .map(|i| txn.open_table(table(i)))
            .collect::<Result<_, _>>()?;
        Ok(Box::new(KvSnap(RedbR(tables))))
    }
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()> {
        self.txn(&mut |t| {
            f(t);
            Ok(())
        })
    }
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        self.txn(&mut |t| t.load(rows, generation))
    }
}

// ---- LMDB ----

type HeedDb = heed::Database<'static, Bytes, Bytes>;
struct LmdbW<'e, 't> {
    txn: &'t mut heed::RwTxn<'e>,
    dbs: Vec<HeedDb>,
}
struct LmdbR<'e> {
    txn: heed::RoTxn<'e, heed::WithoutTls>,
    dbs: Vec<HeedDb>,
}
fn scan_lmdb(db: &HeedDb, txn: &heed::RoTxn, prefix: &[u8], f: Visit) -> Res<()> {
    if prefix.is_empty() {
        for e in db.iter(txn)? {
            let (k, v) = e?;
            f(k, v);
        }
    } else {
        for e in db.prefix_iter(txn, prefix)? {
            let (k, v) = e?;
            f(k, v);
        }
    }
    Ok(())
}
impl KvRead for LmdbW<'_, '_> {
    fn get(&self, t: usize, k: &[u8]) -> Res<Option<Vec<u8>>> {
        Ok(self.dbs[t].get(self.txn, k)?.map(|v| v.to_vec()))
    }
    fn scan(&self, t: usize, prefix: &[u8], f: Visit) -> Res<()> {
        scan_lmdb(&self.dbs[t], self.txn, prefix, f)
    }
}
impl KvWrite for LmdbW<'_, '_> {
    fn put(&mut self, t: usize, k: &[u8], v: &[u8]) -> Res<()> {
        Ok(self.dbs[t].put(self.txn, k, v)?)
    }
    fn del(&mut self, t: usize, k: &[u8]) -> Res<()> {
        self.dbs[t].delete(self.txn, k)?;
        Ok(())
    }
    fn clear(&mut self) -> Res<()> {
        for db in &self.dbs {
            db.clear(self.txn)?;
        }
        Ok(())
    }
}
impl KvRead for LmdbR<'_> {
    fn get(&self, t: usize, k: &[u8]) -> Res<Option<Vec<u8>>> {
        Ok(self.dbs[t].get(&self.txn, k)?.map(|v| v.to_vec()))
    }
    fn scan(&self, t: usize, prefix: &[u8], f: Visit) -> Res<()> {
        scan_lmdb(&self.dbs[t], &self.txn, prefix, f)
    }
}
pub struct Lmdb {
    env: heed::Env<heed::WithoutTls>,
    dbs: Vec<HeedDb>,
}
impl Lmdb {
    pub fn open(dir: &Path, mode: Mode) -> Res<Lmdb> {
        if mode == Mode::ReadOnly && !dir.join("data.mdb").try_exists()? {
            return Err(Unpublished.into());
        }
        let mut o = heed::EnvOpenOptions::new().read_txn_without_tls();
        o.map_size(8 << 30)
            .max_dbs(NAMES.len() as u32)
            .max_readers(256);
        if mode == Mode::ReadOnly {
            unsafe { o.flags(heed::EnvFlags::READ_ONLY) };
        }
        let env = unsafe { o.open(dir)? };
        let dbs = if mode == Mode::ReadWrite {
            env.create_databases_and_commit(env.write_txn()?, |o, txn| -> Res<_> {
                let mut dbs = [const { None }; NAMES.len()];
                for (db, n) in dbs.iter_mut().zip(NAMES) {
                    *db = Some(o.create_database::<Bytes, Bytes>(txn, Some(n))?);
                }
                Ok(CommitOrAbort::<_, ()>::Commit(dbs))
            })?
        } else {
            env.open_databases_and_commit(env.read_txn()?, |o, txn| -> Res<_> {
                let mut dbs = [const { None }; NAMES.len()];
                for (db, n) in dbs.iter_mut().zip(NAMES) {
                    *db = o.open_database::<Bytes, Bytes>(txn, Some(n))?;
                }
                Ok(CommitOrAbort::<_, ()>::Commit(dbs))
            })?
        }
        .unwrap_commit();
        if dbs.iter().all(Option::is_none) {
            return Err(Unpublished.into());
        }
        let dbs = dbs
            .into_iter()
            .collect::<Option<Vec<HeedDb>>>()
            .ok_or("some tables are missing")?;
        Ok(Lmdb { env, dbs })
    }
}
impl Store for Lmdb {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>> {
        Ok(Box::new(KvSnap(LmdbR {
            txn: self.env.read_txn()?,
            dbs: self.dbs.clone(),
        })))
    }
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()> {
        let mut txn = self.env.write_txn()?;
        f(&mut KvTx(LmdbW {
            txn: &mut txn,
            dbs: self.dbs.clone(),
        }));
        Ok(txn.commit()?)
    }
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        let mut txn = self.env.write_txn()?;
        KvTx(LmdbW {
            txn: &mut txn,
            dbs: self.dbs.clone(),
        })
        .load(rows, generation)?;
        Ok(txn.commit()?)
    }
}
