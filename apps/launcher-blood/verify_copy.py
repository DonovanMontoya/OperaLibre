#!/usr/bin/env python3
"""Compares the launcher's copy of a database with what SQLite itself reads. Usage: verify_copy.py COPYPROBE [COUNT] [SEED]"""
import os, pathlib, random, shutil, sqlite3, subprocess, sys, tempfile, threading, time

probe, count, r = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 400, random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-copy-")); good = bad = 0


def check(name, ok, seen=""):
    global good, bad
    if ok: good += 1
    else:
        bad += 1
        if bad < 12: print("FAIL", name, str(seen)[:400])


def dump(path):
    """Everything in a database and its version, or None when SQLite refuses it."""
    try:
        d = sqlite3.connect(path)
        try:
            if d.execute("PRAGMA integrity_check").fetchone()[0] != "ok": return None
            row = d.execute("SELECT version FROM schema_version").fetchone()
            return "\n".join(d.iterdump()), row and row[0]
        finally: d.close()
    except sqlite3.Error: return None


pairs = []
for n in range(count):
    a, raw = work / f"{n}.db", work / f"{n}-raw.db"; d = sqlite3.connect(a, isolation_level=None)
    d.execute(f"PRAGMA page_size={r.choice([512, 1024, 4096, 4096, 8192, 65536])}")
    if r.random() < .3: d.execute(f"PRAGMA auto_vacuum={r.choice(['full', 'incremental'])}")
    wal = r.random() < .85; d.execute(f"PRAGMA journal_mode={'wal' if wal else 'delete'}"); d.execute("PRAGMA wal_autocheckpoint=0")
    tables = r.randrange(0, 60)
    for t in range(tables): d.execute(f"CREATE TABLE t{t} (a INTEGER PRIMARY KEY, b, c{', ' + ', '.join(f'column_{i} TEXT' for i in range(r.randrange(1, 200))) if r.random() < .1 else ''})")
    d.execute(r.choice(["CREATE TABLE schema_version (version INTEGER NOT NULL)", "create table Schema_Version(version)", "CREATE TABLE IF NOT EXISTS schema_version (\n version INTEGER\n)"]))
    version = r.choice([0, 1, 2, 4, 5, 127, 128, -1, -200, 40000, 1 << 23, 1 << 31, 1 << 40, -(1 << 62), 1 << 62])
    if r.random() < .97: d.execute("INSERT INTO schema_version VALUES (?)", (version,))
    for _ in range(r.randrange(8)):
        if tables:
            d.execute("BEGIN"); t = r.randrange(tables)
            for _ in range(r.randrange(200)): d.execute(f"INSERT INTO t{t} (b, c) VALUES (?, ?)", (r.randrange(1 << 40), os.urandom(r.choice([3, 90, 900, 9000])) if r.random() < .5 else "x" * r.randrange(300)))
            if r.random() < .3: d.execute(f"DELETE FROM t{t} WHERE a % 3 = 0")
            d.execute("COMMIT")
        k = r.random()
        if k < .15: d.execute("PRAGMA wal_checkpoint(PASSIVE)")
        elif k < .25: d.execute("PRAGMA wal_checkpoint(RESTART)")
        elif k < .3: d.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        elif k < .35: d.execute("VACUUM")
        elif k < .5: d.execute("UPDATE schema_version SET version = version")
    # A transaction that is never finished: its pages may be in the log already.
    if wal and tables and r.random() < .3:
        d.execute("PRAGMA cache_size=5"); d.execute("BEGIN"); [d.execute("INSERT INTO t0 (b) VALUES (?)", (os.urandom(3000),)) for _ in range(60)]
    for end in ("", "-wal"):
        if pathlib.Path(f"{a}{end}").exists(): shutil.copy(f"{a}{end}", f"{raw}{end}")
    d.close()
    log = pathlib.Path(f"{raw}-wal")
    if log.exists() and log.stat().st_size > 100 and r.random() < .3:
        b = bytearray(log.read_bytes())
        if r.random() < .5: b = b[:r.randrange(len(b))]
        else: b[r.randrange(len(b))] ^= 1 << r.randrange(8)
        log.write_bytes(b)
    if r.random() < .1:
        with open(raw, "r+b") as f: f.seek(r.randrange(100, max(101, raw.stat().st_size))); f.write(os.urandom(r.choice([1, 4, 60])))
    pairs.append((raw, work / f"{n}-out.db"))
before = {p: (p.read_bytes(), (pathlib.Path(f"{p}-wal").read_bytes() if pathlib.Path(f"{p}-wal").exists() else None)) for p, _ in pairs}
out = subprocess.run([probe, *(str(x) for p in pairs for x in p)], capture_output=True, text=True, timeout=600)
lines = out.stdout.splitlines(); check("it survives them all", out.returncode == 0 and len(lines) == count, out.stderr[-300:])
refused = 0
for (raw, made), said in zip(pairs, lines):
    now = (raw.read_bytes(), (pathlib.Path(f"{raw}-wal").read_bytes() if pathlib.Path(f"{raw}-wal").exists() else None))
    check(f"{raw.name} is not changed", now == before[raw])
    truth = dump(raw)
    if truth is None: refused += 1; continue  # SQLite cannot read it whole either: only no crash is asked.
    if truth[1] is None: check(f"{raw.name} without a version", said.startswith("failed: "), said); continue
    check(f"{raw.name} version", said == f"{truth[1]} {truth[1]}", (said, truth[1]))
    check(f"{raw.name} copy", made.exists() and not pathlib.Path(f"{made}-wal").exists() and dump(made) == truth, said)

# Copied while another program writes and checkpoints: each copy must be a state that really was.
live = work / "live.db"; d = sqlite3.connect(live, isolation_level=None); d.executescript("PRAGMA journal_mode=wal; PRAGMA synchronous=off; CREATE TABLE schema_version (version); INSERT INTO schema_version VALUES (1); CREATE TABLE a (n); CREATE TABLE b (n, x); INSERT INTO a VALUES (0)")
stop = False
def write():
    e = sqlite3.connect(live, isolation_level=None); n = 0; q = random.Random(5)
    while not stop:
        n += 1; e.execute("BEGIN"); e.execute("UPDATE a SET n = ?", (n,)); e.execute("INSERT INTO b VALUES (?, ?)", (n, os.urandom(q.randrange(4000)))); e.execute("COMMIT")
        if q.random() < .05: e.execute(f"PRAGMA wal_checkpoint({q.choice(['PASSIVE', 'TRUNCATE'])})")
        time.sleep(.002)
    e.close()
w = threading.Thread(target=write); w.start(); time.sleep(.3); whole = busy = 0
for i in range(60):
    said = subprocess.run([probe, str(live), str(work / f"live-{i}.db")], capture_output=True, text=True).stdout.strip()
    if "keeps writing" in said: busy += 1; continue
    c = sqlite3.connect(work / f"live-{i}.db"); a, top, many = c.execute("SELECT (SELECT n FROM a), (SELECT coalesce(max(n), 0) FROM b), (SELECT count(*) FROM b)").fetchone()
    check(f"live copy {i}", said == "1 1" and a == top == many and c.execute("PRAGMA integrity_check").fetchone()[0] == "ok", (said, a, top, many)); whole += 1; c.close()
stop = True; w.join(); d.close(); check("most live copies succeed", whole >= 40, (whole, busy))
shutil.rmtree(work)
print(f"{good} ok, {bad} failed ({refused} of {count} databases SQLite itself could not read; {whole} live copies, {busy} given up)")
sys.exit(bad > 0)
