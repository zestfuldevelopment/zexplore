//! SQLite, two ways: one WAL database updated in place, and one immutable file per generation.
use crate::model::*;
use crate::store::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use std::cell::RefCell;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v INTEGER) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS file(fid INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS name(id INTEGER PRIMARY KEY, text TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS def(sym INTEGER PRIMARY KEY, fid INTEGER, qual INTEGER, name INTEGER, start INTEGER, end INTEGER);
CREATE TABLE IF NOT EXISTS defkey(key INTEGER, sym INTEGER, PRIMARY KEY(key, sym)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ref(fid INTEGER, ord INTEGER, src INTEGER, key INTEGER, line INTEGER, class INTEGER, target INTEGER, PRIMARY KEY(fid, ord)) WITHOUT ROWID;";
const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS def_file ON def(fid);
CREATE INDEX IF NOT EXISTS ref_key ON ref(key);
CREATE INDEX IF NOT EXISTS ref_target ON ref(target, src, line, class) WHERE target != 0;";

fn def_row(r: &Row) -> rusqlite::Result<Def> {
    Ok(Def {
        sym: r.get::<_, i64>(0)? as u64,
        fid: r.get(1)?,
        qual: r.get::<_, i64>(2)? as u64,
        name: r.get::<_, i64>(3)? as u64,
        start: r.get(4)?,
        end: r.get(5)?,
    })
}
fn ref_row(r: &Row) -> rusqlite::Result<Ref> {
    Ok(Ref {
        fid: r.get(0)?,
        ord: r.get(1)?,
        src: r.get::<_, i64>(2)? as u64,
        key: r.get::<_, i64>(3)? as u64,
        line: r.get(4)?,
        class: r.get(5)?,
        target: r.get::<_, i64>(6)? as u64,
    })
}

struct Txn<'c>(&'c Connection);
impl Txn<'_> {
    fn run(&self, sql: &str, p: impl rusqlite::Params) {
        self.0
            .prepare_cached(sql)
            .and_then(|mut s| s.execute(p))
            .expect(sql);
    }
    fn all<T>(
        &self,
        sql: &str,
        p: impl rusqlite::Params,
        f: fn(&Row) -> rusqlite::Result<T>,
    ) -> Vec<T> {
        let mut s = self.0.prepare_cached(sql).expect(sql);
        let rows = s.query_map(p, f).expect(sql);
        rows.collect::<Result<_, _>>().expect(sql)
    }
}
impl Tx for Txn<'_> {
    fn file_id(&mut self, path: &str) -> Option<u32> {
        self.all("SELECT fid FROM file WHERE path=?", [path], |r| r.get(0))
            .pop()
    }
    fn add_file(&mut self, path: &str) -> u32 {
        self.run("INSERT INTO file(path) VALUES(?)", [path]);
        self.0.last_insert_rowid() as u32
    }
    fn del_file(&mut self, fid: u32, _: &str) {
        self.run("DELETE FROM file WHERE fid=?", [fid]);
    }
    fn put_text(&mut self, id: u64, text: &str) {
        self.run(
            "INSERT OR IGNORE INTO name VALUES(?,?)",
            params![id as i64, text],
        );
    }
    fn def(&mut self, sym: u64) -> Def {
        self.all(
            "SELECT sym,fid,qual,name,start,end FROM def WHERE sym=?",
            [sym as i64],
            def_row,
        )
        .remove(0)
    }
    fn defs_of(&mut self, fid: u32) -> Vec<Def> {
        self.all(
            "SELECT sym,fid,qual,name,start,end FROM def WHERE fid=?",
            [fid],
            def_row,
        )
    }
    fn refs_of(&mut self, fid: u32) -> Vec<Ref> {
        self.all(
            "SELECT fid,ord,src,key,line,class,target FROM ref WHERE fid=?",
            [fid],
            ref_row,
        )
    }
    fn put_def(&mut self, d: &Def) {
        self.run(
            "INSERT INTO def VALUES(?,?,?,?,?,?)",
            params![
                d.sym as i64,
                d.fid,
                d.qual as i64,
                d.name as i64,
                d.start,
                d.end
            ],
        );
        for k in [d.qual, d.name] {
            self.run(
                "INSERT OR IGNORE INTO defkey VALUES(?,?)",
                [k as i64, d.sym as i64],
            );
        }
    }
    fn del_def(&mut self, d: &Def) {
        self.run("DELETE FROM def WHERE sym=?", [d.sym as i64]);
        for k in [d.qual, d.name] {
            self.run(
                "DELETE FROM defkey WHERE key=? AND sym=?",
                [k as i64, d.sym as i64],
            );
        }
    }
    fn put_ref(&mut self, r: &Ref) {
        self.run(
            "INSERT INTO ref VALUES(?,?,?,?,?,?,?)",
            params![
                r.fid,
                r.ord,
                r.src as i64,
                r.key as i64,
                r.line,
                r.class,
                r.target as i64
            ],
        );
    }
    fn del_ref(&mut self, r: &Ref) {
        self.run("DELETE FROM ref WHERE fid=? AND ord=?", [r.fid, r.ord]);
    }
    fn syms_for_key(&mut self, key: u64) -> Vec<u64> {
        self.all("SELECT sym FROM defkey WHERE key=?", [key as i64], |r| {
            Ok(r.get::<_, i64>(0)? as u64)
        })
    }
    fn refs_for_key(&mut self, key: u64) -> Vec<Ref> {
        self.all(
            "SELECT fid,ord,src,key,line,class,target FROM ref WHERE key=?",
            [key as i64],
            ref_row,
        )
    }
    fn set_generation(&mut self, g: u64) {
        self.run(
            "INSERT OR REPLACE INTO meta VALUES('generation',?)",
            [g as i64],
        );
    }
}

/// Indexes are built after the rows, which is faster than maintaining them.
fn insert_all(c: &Connection, rows: &Rows, generation: u64) -> Res<()> {
    let mut t = Txn(c);
    c.execute_batch(
        "DROP TABLE IF EXISTS meta; DROP TABLE IF EXISTS file; DROP TABLE IF EXISTS name;
         DROP TABLE IF EXISTS def; DROP TABLE IF EXISTS defkey; DROP TABLE IF EXISTS ref;",
    )?;
    c.execute_batch(TABLES)?;
    for (fid, p) in &rows.files {
        t.run("INSERT INTO file VALUES(?,?)", params![fid, p]);
    }
    // Key order as SQLite sees it, so that the B-trees are filled left to right.
    let mut texts: Vec<_> = rows.texts.iter().collect();
    texts.sort_by_key(|(k, _)| *k as i64);
    for (k, s) in texts {
        t.run("INSERT INTO name VALUES(?,?)", params![*k as i64, s]);
    }
    let mut defs: Vec<_> = rows.defs.iter().collect();
    defs.sort_by_key(|d| d.sym as i64);
    let mut keys: Vec<(i64, i64)> = Vec::with_capacity(defs.len() * 2);
    for d in defs {
        t.run(
            "INSERT INTO def VALUES(?,?,?,?,?,?)",
            params![
                d.sym as i64,
                d.fid,
                d.qual as i64,
                d.name as i64,
                d.start,
                d.end
            ],
        );
        keys.push((d.qual as i64, d.sym as i64));
        keys.push((d.name as i64, d.sym as i64));
    }
    keys.sort_unstable();
    keys.dedup();
    for (k, s) in keys {
        t.run("INSERT INTO defkey VALUES(?,?)", [k, s]);
    }
    for r in &rows.refs {
        t.put_ref(r);
    }
    c.execute_batch(INDEXES)?;
    t.set_generation(generation);
    Ok(())
}

struct Snap<C: Deref<Target = Connection>> {
    c: C,
    in_txn: bool,
}
impl<C: Deref<Target = Connection>> Drop for Snap<C> {
    fn drop(&mut self) {
        if self.in_txn {
            let _ = self.c.execute_batch("COMMIT");
        }
    }
}
impl<C: Deref<Target = Connection>> Reader for Snap<C> {
    fn generation(&self) -> Res<u64> {
        // The schema and the first generation commit together, so an empty schema means neither.
        let tables: i64 = self
            .c
            .prepare_cached("SELECT count(*) FROM sqlite_schema")?
            .query_row([], |r| r.get(0))?;
        if tables == 0 {
            return Err(Unpublished.into());
        }
        let g: i64 = self
            .c
            .prepare_cached("SELECT v FROM meta WHERE k='generation'")?
            .query_row([], |r| r.get(0))?;
        Ok(g as u64)
    }
    fn syms_for_key(&self, key: u64) -> Res<Vec<u64>> {
        let mut s = self
            .c
            .prepare_cached("SELECT sym FROM defkey WHERE key=?")?;
        let v = s.query_map([key as i64], |r| Ok(r.get::<_, i64>(0)? as u64))?;
        Ok(v.collect::<Result<_, _>>()?)
    }
    fn def(&self, sym: u64) -> Res<Option<Def>> {
        let mut s = self
            .c
            .prepare_cached("SELECT sym,fid,qual,name,start,end FROM def WHERE sym=?")?;
        Ok(s.query_row([sym as i64], def_row).optional()?)
    }
    fn path(&self, fid: u32) -> Res<String> {
        Ok(self
            .c
            .prepare_cached("SELECT path FROM file WHERE fid=?")?
            .query_row([fid], |r| r.get(0))?)
    }
    fn callers(&self, target: u64) -> Res<Vec<Caller>> {
        let mut s = self
            .c
            .prepare_cached("SELECT src,fid,line,class FROM ref WHERE target=? AND target!=0")?;
        let v = s.query_map([target as i64], |r| {
            Ok(Caller {
                src: r.get::<_, i64>(0)? as u64,
                fid: r.get(1)?,
                line: r.get(2)?,
                class: r.get(3)?,
            })
        })?;
        Ok(v.collect::<Result<_, _>>()?)
    }
    fn unresolved(&self, key: u64) -> Res<Vec<(u32, u32)>> {
        let mut s = self
            .c
            .prepare_cached("SELECT fid,line FROM ref WHERE key=? AND target=0")?;
        let v = s.query_map([key as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(v.collect::<Result<_, _>>()?)
    }
    fn export(&self) -> Res<Rows> {
        let t = Txn(&self.c);
        Ok(Rows {
            files: t.all("SELECT fid,path FROM file ORDER BY fid", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            }),
            texts: t.all("SELECT id,text FROM name", [], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get(1)?))
            }),
            defs: t.all("SELECT sym,fid,qual,name,start,end FROM def", [], def_row),
            refs: t.all(
                "SELECT fid,ord,src,key,line,class,target FROM ref",
                [],
                ref_row,
            ),
        })
    }
}

fn connect(path: &Path, mode: Mode) -> Res<Connection> {
    let flags = match mode {
        Mode::ReadWrite => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        Mode::ReadOnly => OpenFlags::SQLITE_OPEN_READ_ONLY,
    };
    let c = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    c.busy_timeout(Duration::from_millis(2000))?;
    c.set_prepared_statement_cache_capacity(64);
    c.execute_batch("PRAGMA cache_size=-65536;")?;
    Ok(c)
}

/// Opens a file that nobody will ever write again: no locks, no journal, no shared memory.
fn connect_immutable(path: &Path) -> Res<Connection> {
    let mut p = path.to_str().ok_or("path is not UTF-8")?.replace('\\', "/");
    for (c, e) in [("%", "%25"), ("?", "%3f"), ("#", "%23")] {
        p = p.replace(c, e);
    }
    if !p.starts_with('/') && p.contains(':') {
        p.insert(0, '/'); // file:///C:/...
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = Connection::open_with_flags(format!("file:{p}?immutable=1"), flags)?;
    c.set_prepared_statement_cache_capacity(64);
    c.execute_batch("PRAGMA cache_size=-65536;")?;
    Ok(c)
}

/// Leaves the -wal and -shm files in place on close. Without them, a process that may not write
/// to the directory cannot open the database at all.
fn persist_wal(c: &Connection) -> Res<()> {
    let mut on: std::ffi::c_int = 1;
    // The handle is live for the call, and this opcode reads and writes one int.
    let rc = unsafe {
        rusqlite::ffi::sqlite3_file_control(
            c.handle(),
            std::ptr::null(),
            rusqlite::ffi::SQLITE_FCNTL_PERSIST_WAL,
            (&raw mut on).cast(),
        )
    };
    if rc == rusqlite::ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(format!("persist WAL: {rc}").into())
    }
}

pub struct Wal(Connection);
impl Wal {
    pub fn open(dir: &Path, mode: Mode, sync: &str) -> Res<Wal> {
        if mode == Mode::ReadOnly && !dir.join("index.db").try_exists()? {
            return Err(Unpublished.into());
        }
        let c = connect(&dir.join("index.db"), mode)?;
        if mode == Mode::ReadWrite {
            c.execute_batch(&format!(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous={sync}; PRAGMA journal_size_limit=4194304;"
            ))?;
            if std::env::var_os("SPIKE_NO_PERSIST_WAL").is_none() {
                persist_wal(&c)?;
            }
        }
        Ok(Wal(c))
    }
}
impl Wal {
    /// Deliberately wrong when a writer is active: `immutable` on a database that changes.
    pub fn open_immutable(dir: &Path) -> Res<Wal> {
        Ok(Wal(connect_immutable(&dir.join("index.db"))?))
    }
    /// Writes the current generation to `to` as one finished file, for a read-only mount.
    pub fn export(&self, to: &Path) -> Res<u64> {
        let g = self.snapshot()?.generation()?;
        let tmp = to.join("next.tmp");
        let _ = std::fs::remove_file(&tmp);
        self.0
            .execute("VACUUM INTO ?", [tmp.to_str().ok_or("path is not UTF-8")?])?;
        let got = Snap {
            c: &connect_immutable(&tmp)?,
            in_txn: false,
        }
        .generation()?;
        // The writer may have published between the two statements. The file's own answer wins.
        crate::flat::finish(to, &tmp, got.max(g), "db")?;
        Ok(got)
    }
}
impl Store for Wal {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>> {
        self.0.execute_batch("BEGIN")?;
        let s = Snap {
            c: &self.0,
            in_txn: true,
        };
        // The snapshot starts at the first read, not at BEGIN.
        self.0
            .query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
        Ok(Box::new(s))
    }
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()> {
        self.0.execute_batch("BEGIN IMMEDIATE")?;
        f(&mut Txn(&self.0));
        self.0.execute_batch("COMMIT")?;
        Ok(())
    }
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        self.0.execute_batch("BEGIN IMMEDIATE")?;
        insert_all(&self.0, rows, generation)?;
        self.0.execute_batch("COMMIT")?;
        Ok(())
    }
}

/// Each generation is a finished file with a new name. Nothing is ever replaced.
pub struct Copy {
    dir: PathBuf,
    current: RefCell<Option<(u64, Rc<Connection>)>>,
    mode: Mode,
}
impl Copy {
    pub fn open(dir: &Path, mode: Mode) -> Res<Copy> {
        Ok(Copy {
            dir: dir.into(),
            current: RefCell::new(None),
            mode,
        })
    }
    fn latest(&self) -> Res<(u64, Rc<Connection>)> {
        let mut last = None;
        for _ in 0..100 {
            let (g, p) = crate::flat::newest(&self.dir, "db")?.ok_or(Unpublished)?;
            if let Some(c) = self.current.borrow().as_ref().filter(|c| c.0 == g) {
                return Ok(c.clone());
            }
            match connect_immutable(&p) {
                Ok(c) => {
                    let c = (g, Rc::new(c));
                    *self.current.borrow_mut() = Some(c.clone());
                    return Ok(c);
                }
                Err(e) => last = Some(e),
            }
        }
        Err(format!("a published generation cannot be opened: {last:?}").into())
    }
    fn publish(
        &self,
        g: u64,
        from: Option<PathBuf>,
        f: &mut dyn FnMut(&Connection) -> Res<()>,
    ) -> Res<()> {
        assert!(self.mode == Mode::ReadWrite);
        let tmp = self.dir.join("next.tmp");
        let _ = std::fs::remove_file(&tmp);
        if let Some(p) = from {
            std::fs::copy(p, &tmp)?;
        }
        let c = connect(&tmp, Mode::ReadWrite)?;
        // Nobody can see this file yet, so it needs no journal, only one sync at the end.
        c.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; BEGIN")?;
        f(&c)?;
        c.execute_batch("COMMIT")?;
        c.close().map_err(|(_, e)| e)?;
        crate::flat::finish(&self.dir, &tmp, g, "db")?;
        self.latest()?;
        crate::flat::collect(&self.dir, g, "db");
        Ok(())
    }
}
impl Store for Copy {
    fn snapshot<'a>(&'a self) -> Res<Box<dyn Reader + 'a>> {
        Ok(Box::new(Snap {
            c: self.latest()?.1,
            in_txn: false,
        }))
    }
    fn write(&mut self, f: &mut dyn FnMut(&mut dyn Tx)) -> Res<()> {
        let _lock = crate::flat::write_lock(&self.dir)?;
        let g = self.latest()?.0;
        let from = self.dir.join(crate::flat::file_name(g, "db"));
        self.publish(g + 1, Some(from), &mut |c| {
            f(&mut Txn(c));
            Ok(())
        })
    }
    fn replace_all(&mut self, rows: &Rows, generation: u64) -> Res<()> {
        let _lock = crate::flat::write_lock(&self.dir)?;
        self.publish(generation, None, &mut |c| insert_all(c, rows, generation))
    }
}
