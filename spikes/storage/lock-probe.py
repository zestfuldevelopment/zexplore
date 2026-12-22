"""Which users of an index can another process see through SQLite's own locks? (ZEXP-47, Linux)

Usage: python3 lock-probe.py <empty work dir>

F_GETLK reports a conflicting lock without taking one. The question is asked for an exclusive lock
on every byte of the main file and of -shm, while another process is in the state named.
"""
import fcntl, os, platform, sqlite3, struct, subprocess, sys

FLOCK = "hhqqi4x"  # struct flock on 64-bit Linux
USER = """
import sqlite3, sys
db = sqlite3.connect(sys.argv[1], uri=True)
assert db.execute("SELECT g FROM t").fetchone() == (1,)
if sys.argv[2] == "close": db.close()
print("ready", flush=True)
sys.stdin.read()
"""

def held(path):
    if not os.path.exists(path):
        return "no file"
    fd = os.open(path, os.O_RDWR)
    try:
        ask = struct.pack(FLOCK, fcntl.F_WRLCK, os.SEEK_SET, 0, 0, 0)
        kind = struct.unpack(FLOCK, fcntl.fcntl(fd, fcntl.F_GETLK, ask))[0]
        return "free" if kind == fcntl.F_UNLCK else "in use"
    finally:
        os.close(fd)

work = sys.argv[1]
assert sys.platform == "linux" and not os.listdir(work)
print(f"SQLite {sqlite3.sqlite_version}, Python {platform.python_version()}, {platform.machine()}")
print("other process\tmain file\t-shm\tdeletion")
for name, query, then in [
    ("open read-write, idle", "mode=rw", "keep"),
    ("open read-only, idle", "mode=ro", "keep"),
    ("closed after its query", "mode=rw", "close"),
    ("open with immutable=1", "mode=ro&immutable=1", "keep"),
]:
    path = os.path.join(work, name.replace(" ", "-").replace(",", "") + ".db")
    db = sqlite3.connect(path)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("CREATE TABLE t(g)")
    db.execute("INSERT INTO t VALUES(1)")
    db.commit()
    db.close()
    user = subprocess.Popen([sys.executable, "-c", USER, f"file:{path}?{query}", then],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    assert user.stdout.readline() == "ready\n"
    row = [name, held(path), held(path + "-shm")]
    try:
        os.unlink(path)
        row.append("allowed")
    except OSError as e:
        row.append(f"refused ({e.strerror})")
    user.communicate("")
    print("\t".join(row))
