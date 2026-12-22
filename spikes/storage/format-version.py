# Checks how SQLite stores a format version. Usage: python3 format-version.py <empty work directory>
import sqlite3,os,struct,hashlib,sys,tempfile
print("sqlite",sqlite3.sqlite_version); d=tempfile.mkdtemp(dir=sys.argv[1]); p=d+"/i.db"
hdr=lambda q:(lambda b:(struct.unpack(">I",b[60:64])[0],struct.unpack(">I",b[68:72])[0],b[18]))(open(q,"rb").read(100))
state=lambda:{f:(hashlib.sha256(open(d+"/"+f,"rb").read()).hexdigest()[:8],os.stat(d+"/"+f).st_mtime_ns) for f in sorted(os.listdir(d))}
# rollback undoes the version together with the schema
c=sqlite3.connect(p,isolation_level=None); c.execute("begin immediate"); c.execute("pragma application_id=0x5a455850"); c.execute("pragma user_version=7"); c.execute("create table t(a)"); c.execute("rollback")
print("after rollback",c.execute("pragma user_version").fetchone(),c.execute("select count(*) from sqlite_schema").fetchone())
# stamp first, in rollback-journal mode, then switch to WAL
c.execute("begin immediate"); c.execute("pragma application_id=0x5a455850"); c.execute("pragma user_version=7"); c.execute("commit"); c.execute("pragma journal_mode=wal"); c.execute("pragma wal_autocheckpoint=0")
c.execute("create table t(a)"); c.execute("insert into t values(1)")
print("raw header with an uncheckpointed WAL (version, app id, 2=WAL)",hdr(p), "wal bytes",os.path.getsize(p+"-wal"))
a=state(); h=hdr(p); print("reading 100 raw bytes changed files:",state()!=a)
c.execute("vacuum into ?",(d+"/x.db",)); print("export header",hdr(d+"/x.db"))
# the opposite order: stamp while already in WAL
q=d+"/j.db"; e=sqlite3.connect(q,isolation_level=None); e.execute("pragma journal_mode=wal"); e.execute("pragma wal_autocheckpoint=0"); e.execute("pragma user_version=7"); print("stamped after WAL, raw header",hdr(q))
