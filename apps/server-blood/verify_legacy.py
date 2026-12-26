"""Data of older versions: JSON files from before the database, databases of every earlier form and of a later one.
Usage: python3 verify_legacy.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import http.client, json, os, pathlib, random, re, shutil, socket, sqlite3, subprocess, sys, time
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); r = random.Random(7); good = bad = 0; PW = "correct horse battery"; NOW = int(time.time()); (work / "bin").mkdir(); (work / "library").mkdir()
def mode(p): return oct(p.stat().st_mode & 0o777) if os.environ.get("BLOOD_ON") != "windows" else ""
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1600], flush=True)
class Server:
    def __init__(s, kind, home, extra=""): s.kind, s.home, s.exe, s.extra, s.tok = kind, home, rust if kind == "rust" else blood, extra, None
    def start(s, wait=True):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {work / 'library'}\ndata_dir = {s.home / 'data'}\nlibation_auto_refresh_hours = 0\n{s.extra}"); s.log = open(s.home / "log", "a")
        s.p = subprocess.Popen([s.exe], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log); t = time.time()
        while time.time() - t < 30:
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return True
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            if s.p.poll() is not None: return False
            time.sleep(.03)
        return False
    def ask(s, m, p, b=None, key=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=30); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {key}"} if key else {})}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf-8", "replace")
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
def said(x):
    """Without fields that say nothing: the servers differ in writing those down. That Rust reads ours is checked apart."""
    if isinstance(x, dict): return {k: v for k, v in ((k, said(v)) for k, v in x.items()) if v is not False and v not in (None, [], {})}
    return [said(v) for v in x] if isinstance(x, list) else x
def rows(home):
    """Everything in a database, without what only says when it was made."""
    d = sqlite3.connect(home / "data" / "operalibre.db"); out = {}
    for (t,) in d.execute("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%'").fetchall():
        c = [x[1] for x in d.execute(f"PRAGMA table_info({t})")]; out[t] = sorted(json.dumps(dict(zip(c, [said(json.loads(v)) if t == "documents" and k == "payload" or (k in ("payload", "recording") and v) else v for k, v in zip(c, x)])), sort_keys=True) for x in d.execute(f"SELECT * FROM {t}"))
    d.close(); out["documents"] = [x for x in out.get("documents", []) if json.loads(x)["payload"]]; out["sessions"] = [x for x in out.get("sessions", []) if json.loads(x)["created_at"] < NOW - 20]; return out
def gap(a, b): return [f"{t}: only rust {[x for x in a.get(t, []) if x not in b.get(t, [])][:2]} only blood {[x for x in b.get(t, []) if x not in a.get(t, [])][:2]}" for t in {**a, **b} if a.get(t, []) != b.get(t, [])]
def pair(name, fill, extra="", then=None):
    """Starts both servers on the same old data and compares what they made of it."""
    out = []
    for kind in ("rust", "blood"):
        h = work / f"{re.sub(r'[^a-z0-9]+', '-', name)}-{kind}"; (h / "data").mkdir(parents=True); fill(h); s = Server(kind, h, extra.replace("HOME", str(h))); up = s.start(); got = then(s) if then and up else None; s.stop(); s.log.close(); out.append((up, got, {str(p.relative_to(h / "data")): mode(p) if p.is_dir() else (re.sub(r"\d{9,}", "N", p.read_text()) if p.suffix == ".json" else "") for p in sorted((h / "data").rglob("*")) if p.suffix not in (".lock", ".db", ".pid", ".db-wal", ".db-shm") and p.name not in ("server-id", "library-identities.json", "server.pid", "scan-reading") and p.parent.name not in ("covers",) and p.name not in ("covers", "download-temp", "libation-accounts", "sync", "sync-work")}, (h / "log").read_text()))
    R, B = out; homes = [work / f"{re.sub(r'[^a-z0-9]+', '-', name)}-{k}" for k in ("rust", "blood")]; d = [] if not (R[0] and B[0]) else gap(*(rows(h) for h in homes))
    d = [x for x in d if not x.startswith("audio_analysis")]; f = [k for k in {**R[2], **B[2]} if R[2].get(k) != B[2].get(k)]
    check(f"{name}: {'started' if B[0] else 'refused'}{f', {B[1]}' if B[1] else ''}", R[0] == B[0] and R[1] == B[1] and not d and not f, [R[0], B[0], R[1], B[1]] + d[:4] + [(k, str(R[2].get(k))[:200], str(B[2].get(k))[:200]) for k in f[:3]] + [B[3][-400:]]); return homes
# Real accounts, made by the Rust server, written the old way.
h = work / "seed"; (h / "data").mkdir(parents=True); s = Server("rust", h); s.start(); tok = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]; [s.ask("POST", "/api/users", {"username": n, "password": PW, "isAdmin": n == "Bea"}, tok) for n in ("Bea", "Cy")]; toks = {n: s.ask("POST", "/api/auth/login", {"username": n, "password": PW})[1]["token"] for n in ("Ann", "Bea", "Cy")}; media = s.ask("GET", "/api/auth/me", key=toks["Bea"])[1]; s.stop(); d = sqlite3.connect(h / "data/operalibre.db"); U = [dict(zip(("id", "username", "passwordHash", "isAdmin", "isOwner", "createdAt"), x)) for x in d.execute("SELECT id, username, password_hash, is_admin, is_owner, created_at FROM users ORDER BY created_at, rowid")]; d.close(); [u.update(isAdmin=bool(u["isAdmin"]), isOwner=bool(u["isOwner"])) for u in U]; ids = {u["username"]: u["id"] for u in U}
def place(b, at, **k): return {"bookId": b, "trackId": "t" + b, "positionSeconds": at, "bookPositionSeconds": at * 2, "durationSeconds": r.choice([None, 100.5]), "updatedAt": str(1700000000000 + int(at)), **k}
def old(version=1, users=None, **over):
    def fill(h):
        r.seed(7); P = {f"user:{ids[n]}:book:b{i}": place(f"b{i}", i * 1.5) for n in ids for i in range(4)}; P[f"user:{ids['Ann']}:book:b1"]["finishedOverride"] = True; P[f"user:{ids['Cy']}:book:b2"]["recording"] = {"id": "x", "sequence": 3}; P["nonsense"] = place("b9", 1); P[f"user:a:book:b:book:c"] = place("zz", 1)
        f = {"progress.json": P, "progress.backups.json": {f"user:{ids['Ann']}:book:b1": [place("b1", 3), place("b1", 2)]}, "book-settings.json": {f"user:{ids['Ann']}:book:b1": {"volumeGain": 2.5}}, "users.json": {"permissions_version": version, "users": users or [{**u, "libationAccess": "approval", "shareProgress": u["username"] != "Cy", **({"allowedBookIds": ["b1", "b2"]} if u["username"] == "Cy" else {})} for u in U]}, "sessions.json": {t: {"user_id": ids[n], "created_at": NOW - 100} for n, t in toks.items()}, "activity.json": {ids["Ann"]: {"2024-01-02": 60.5, "__operalibre_position_baseline__": 99999}}, "metadata-overrides.json": {"b1": {"title": "Mine", "tags": [{"name": "x"}]}}, "libation-requests.json": {"requests": []}, "libation-refreshes.json": {"lastSuccessfulScan": 5}, "libation-accounts.json": {"accounts": []}, **over}
        for n, v in f.items():
            if v is not None: p = (h / "data" / n); p.parent.mkdir(parents=True, exist_ok=True); p.write_text(v if isinstance(v, str) else json.dumps(v))
    return fill
def who(s): return [(n, *(lambda x: (x[0], {k: v for k, v in x[1].items() if k not in ("mediaToken",)} if isinstance(x[1], dict) else x[1]))(s.ask("GET", "/api/auth/me", key=t))) for n, t in toks.items()]
def short(s): w = who(s); return [(n, st, d.get("isOwner"), d.get("isAdmin")) for n, st, d in w] + [s.ask("POST", "/api/auth/login", {"username": "Cy", "password": PW})[0]]
homes = pair("everything", old(), then=short); check("the tokens are gone from the files", not (homes[1] / "data/sessions.json").exists() and not any(t in p.read_text(errors="replace") for t in toks.values() for p in homes[1].rglob("*.json")))
for k, h2 in zip(("rust", "blood"), homes): s = Server(k, h2); (h2 / "data/progress.json").write_text(json.dumps({f"user:{ids['Ann']}:book:b1": place("b1", 999)})); s.start(); s.stop()
check("a file that turns up later changes nothing", not gap(*map(rows, homes)) and not re.search(r"\b999\.0\b", "".join(rows(homes[1])["progress"])), gap(*map(rows, homes))[:2])
bare = [{k: v for k, v in u.items() if k != "isOwner"} for u in U]; pair("before there were owners", old(0, bare), then=short); pair("before there were administrators either", old(0, [{**u, "isAdmin": False} for u in bare]), then=short); pair("no accounts", old(1, []) if False else (lambda h: old()(h) or (h / "data/users.json").write_text('{"users":[]}'))); pair("empty files", old(**{k: "" for k in ("activity.json", "progress.backups.json", "book-settings.json", "libation-requests.json", "metadata-overrides.json")}), then=short); pair("only places", old(**{k: None for k in ("users.json", "sessions.json", "activity.json", "progress.backups.json", "book-settings.json", "libation-requests.json", "libation-refreshes.json", "libation-accounts.json", "metadata-overrides.json")}))
pair("files elsewhere", lambda h: (old()(h), (h / "x").mkdir(), [(h / "data" / a).rename(h / "x" / b) for a, b in (("progress.json", "p.json"), ("progress.backups.json", "p.backups.json"), ("users.json", "u.json"), ("activity.json", "a.json"), ("metadata-overrides.json", "m.json"))])[0], "progress_file = HOME/x/p.json\nusers_file = HOME/x/u.json\nactivity_file = HOME/x/a.json\nmetadata_overrides_file = HOME/x/m.json\n", short)
for n in ("progress.json", "users.json", "sessions.json", "metadata-overrides.json", "activity.json"): pair(f"damaged {n}", old(**{n: "{nope"}))
# A database that an import left half done is thrown away; one that is in use is not.
def half(h): old()(h); shutil.copy(work / "seed/data/operalibre.db", h / "data/operalibre.db"); d = sqlite3.connect(h / "data/operalibre.db"); d.execute("DELETE FROM documents WHERE name = 'json-import-complete'"); d.commit(); d.close()
pair("an import cut short", half, then=short); pair("a database and old files", lambda h: (old()(h), shutil.copy(work / "seed/data/operalibre.db", h / "data/operalibre.db"))[0], then=short)
# Earlier forms of the database.
def form(v):
    def fill(h):
        p = h / "data/operalibre.db"; shutil.copy(work / "seed/data/operalibre.db", p); d = sqlite3.connect(p); d.execute("INSERT OR REPLACE INTO progress VALUES (?, 'b', 't', 1, 2, NULL, '1700000000000', NULL, NULL)", (ids["Ann"],)); d.execute("INSERT INTO book_settings (user_id, book_id, volume_gain) VALUES (?, 'b', 2)", (ids["Ann"],))
        if v < 5: d.execute("ALTER TABLE book_settings DROP COLUMN manual"); d.execute("ALTER TABLE book_settings DROP COLUMN auto_volume")
        if v < 4: d.execute("ALTER TABLE progress DROP COLUMN recording")
        if v < 3: d.execute("DELETE FROM sessions"); [d.execute("INSERT INTO sessions VALUES (?, ?, ?, ?)", (t, ids[n], NOW - 50, "media-" + n)) for n, t in toks.items()]
        if v < 2: d.execute("ALTER TABLE users DROP COLUMN announce_finishes"); d.execute("ALTER TABLE users DROP COLUMN notify_finishes")
        d.execute("UPDATE schema_version SET version = ?", (v,)); d.execute("CREATE INDEX IF NOT EXISTS progress_book ON progress (book_id)"); d.commit(); d.close()
    return fill
back = work / "everything-blood"; before = rows(back); s = Server("rust", back); up = s.start(); w = short(s) if up else None; s.stop(); check("Rust carries on with what was taken over here", up and w and w[0][1:] == (200, True, True) and not gap(before, rows(back)), [up, w] + gap(before, rows(back))[:3] + [(back / "log").read_text()[-400:]])
for v in (1, 2, 3, 4, 5, 6): h2 = pair(f"a database of form {v}", form(v), then=short)
check("one from a newer version is left as it was", rows(h2[1])["schema_version"] == ['{"version": 6}'] and "newer OperaLibre" in (h2[1] / "log").read_text(), (h2[1] / "log").read_text()[-300:])
# Older JSON and no import marker do not make a future database an interrupted import.
future = work / "newer-with-files"; (future / "data").mkdir(parents=True)
form(6)(future); old()(future)
db_path = future / "data/operalibre.db"
db = sqlite3.connect(db_path)
db.executescript("DELETE FROM documents WHERE name='json-import-complete'; CREATE TABLE opened(at INTEGER); INSERT INTO opened VALUES(42);")
db.close()
original = db_path.read_bytes()
s = Server("blood", future); up = s.start(); s.stop(); s.log.close()
check("newer data wins over a missing import marker", not up and "newer OperaLibre" in (future / "log").read_text() and db_path.read_bytes() == original and (future / "data/sessions.json").exists() and not (future / "data/backup-pre-sqlite").exists(), (future / "log").read_text()[-300:])
# A database Blood made is safe with Rust, whatever old files lie beside it.
h = work / "ours"; (h / "data").mkdir(parents=True); s = Server("blood", h); s.start(); t = s.ask("POST", "/api/auth/setup", {"username": "Zed", "password": PW})[1]["token"]; s.stop(); old()(h); s = Server("rust", h); s.start(); check("Rust keeps a database made here", s.ask("GET", "/api/auth/me", key=t)[1].get("username") == "Zed", s.ask("GET", "/api/auth/me", key=t)); s.stop()
# The way back: the same database written out as the old files by both, and read in again by the other server.
FILES = ["progress.json", "progress.backups.json", "book-settings.json", "users.json", "sessions.json", "activity.json", "metadata-overrides.json", "libation-requests.json", "libation-refreshes.json", "libation-accounts.json"]
def export(kind, name, source, extra="", prepare=None):
    h = work / f"back-{name}-{kind}"; (h / "data").mkdir(parents=True)
    if source: [shutil.copy(p, h / "data" / p.name) for p in (source / "data").glob("operalibre.db*")]
    if prepare: prepare(h)
    c = h / "server.config"; c.write_text(f"port = 1\nlibrary_root = {work / 'library'}\ndata_dir = {h / 'data'}\n{extra.replace('HOME', str(h))}"); x = subprocess.run([rust if kind == "rust" else blood, "--export-json"], env={"PATH": str(work / "bin"), "HOME": str(h), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=h, capture_output=True, text=True, timeout=60)
    return h, x, {p.relative_to(h).as_posix(): (json.loads(p.read_text()), mode(p)) for p in h.rglob("*.json") if p.name != "library-identities.json"}
def tidy(d): return {k: (said(v), m) for k, (v, m) in d.items()}
h, x, files = export("blood", "future", future)
check("export refuses a newer database before writing anything", x.returncode == 1 and "newer OperaLibre" in x.stderr and not files and (h / "data/operalibre.db").read_bytes() == original, x.stderr)
earlier = work / "before-export"; (earlier / "data").mkdir(parents=True); form(4)(earlier)
db = sqlite3.connect(earlier / "data/operalibre.db")
db.executescript("DELETE FROM documents WHERE name='json-import-complete'; CREATE TABLE opened(at INTEGER); INSERT INTO opened VALUES(42); CREATE TABLE operalibre_wal_probe(at INTEGER); INSERT INTO operalibre_wal_probe VALUES(43);")
db.execute("INSERT INTO clips VALUES (?, 'kept', 'b', 1, 2, 'clip', NULL, '1', '2')", (ids["Ann"],))
db.commit()
db.close()
h, x, files = export("blood", "earlier", earlier)
db = sqlite3.connect(h / "data/operalibre.db")
check("export upgrades old book settings and keeps the database authoritative", x.returncode == 0 and files.get("data/book-settings.json", [{}])[0] and db.execute("SELECT version FROM schema_version").fetchone() == (5,) and db.execute("SELECT payload FROM documents WHERE name='json-import-complete'").fetchone() == ("true",), x.stderr)
check("starting the WAL leaves unrelated tables intact", all(db.execute("SELECT at FROM " + name).fetchall() == [(number,)] for name, number in (("opened", 42), ("operalibre_wal_probe", 43))))
db.close()
# The rollback format omits clips and cannot round-trip already hashed session keys.
before = rows(h)
for kind in ("blood", "rust"):
    s = Server(kind, h)
    try:
        up = s.start()
        signed_in = up and s.ask("GET", "/api/auth/me", key=toks["Ann"])[0] == 200
    finally:
        s.stop(); s.log.close()
    after = rows(h)
    check(f"{kind} keeps the session and data absent from the JSON on restart", signed_in and all(after.get(k) == before[k] for k in ("clips", "opened", "operalibre_wal_probe")) and not (h / "data/backup-pre-sqlite").exists())

def pending(h):
    (h / "x").mkdir()
    (h / "x/old.json").write_text('{"preserve": 42}')
h, x, files = export("blood", "pending", earlier, "progress_file = HOME/x/old.json\n", pending)
db = sqlite3.connect(h / "data/operalibre.db")
check("export cannot overwrite the only pending import or mark it complete", x.returncode == 1 and "import" in x.stderr and list(files) == ["x/old.json"] and (h / "x/old.json").read_text() == '{"preserve": 42}' and not db.execute("SELECT 1 FROM documents WHERE name='json-import-complete'").fetchone() and db.execute("SELECT version FROM schema_version").fetchone() == (4,), x.stderr)
db.close()
for name, source in (("full", homes[0]), ("plain", work / "seed")):
    R, B = export("rust", name, source), export("blood", name, source); a, b = tidy(R[2]), tidy(B[2])
    check(f"export, {name}: the same files", R[1].returncode == B[1].returncode == 0 and len(b) == 10 and a == b, [R[1].returncode, B[1].returncode, B[1].stderr[-200:], sorted(b)] + [(k, str(a.get(k))[:300], str(b.get(k))[:300]) for k in {**a, **b} if a.get(k) != b.get(k)][:4])
    said_so = [re.search(r"Exported (\d+) records", x[1].stdout) for x in (R, B)]; check(f"export, {name}: the same count", all(said_so) and said_so[0][1] == said_so[1][1], [R[1].stdout, B[1].stdout])
    check(f"export, {name}: nothing left over, the database is kept", not list(B[0].rglob("*.tmp-export")) and rows(B[0]) == rows(source), "")
    for kind, h in (("blood", R[0]), ("rust", B[0])):
        aside = h / "aside"; aside.mkdir(); [p.rename(aside / p.name) for p in (h / "data").glob("operalibre.db*")]; s = Server(kind, h); up = s.start(); w = short(s) if up and name == "full" else None; s.stop(); shown = rows(h) if up else {}
        ours = {t: v for t, v in rows(source).items() if t in ("users", "progress", "activity", "metadata", "book_access")}; check(f"export, {name}: {kind} starts from the other's files", up and {t: shown.get(t) for t in ours} == ours, gap(ours, {t: shown.get(t, []) for t in ours})[:3])
x = export("blood", "none", None); check("export without a database", x[1].returncode == 1 and "no database" in x[1].stderr and not x[2], x[1].stderr)
R, B = (export(k, "elsewhere", homes[0], "progress_file = HOME/x/p.json\nusers_file = HOME/x/u.json\n") for k in ("rust", "blood")); check("export to files elsewhere", R[1].returncode == B[1].returncode and tidy(R[2]) == tidy(B[2]) and (B[1].returncode or "x/p.backups.json" in B[2]), [R[1].stderr[-200:], B[1].stderr[-200:], sorted(R[2]), sorted(B[2])])
print(f"{good} ok, {bad} failed"); sys.exit(bool(bad))
