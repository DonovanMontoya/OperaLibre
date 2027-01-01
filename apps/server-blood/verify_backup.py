"""Backup, restore and deletion. Both servers start from the same data, restore each other's files, and are killed mid-restore.
Usage: python3 verify_backup.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, copy, http.client, json, os, pathlib, random, re, shutil, signal, socket, sqlite3, subprocess, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); from processes import kids
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(3); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:700], flush=True)
tone = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=100", "-b:a", "16k", str(tone)], check=True); audio = tone.read_bytes()
class Server:
    def __init__(s, kind): s.kind, s.home = kind, work / kind; s.lib = s.home / "library"; s.db = s.home / "data" / "operalibre.db"; s.p = None; atexit.register(s.stop)
    def start(s, wrap=(), ready=True):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); s.log = open(s.home / "log", "a")
        s.p = subprocess.Popen([*wrap, rust if s.kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log, start_new_session=bool(wrap)); s.group = bool(wrap)
        for _ in range(600):
            try:
                if s.ask("GET", "/api/health", token="")[1]["ready"] or not ready: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        sys.exit("did not start " + (s.home / "log").read_text()[-500:])
    def ask(s, m, p, b=None, token=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); t = T["ann"] if token is None else token
        try: c.request(m, p, json.dumps(b) if b is not None and not isinstance(b, bytes) else b, {"Content-Type": "application/json", "X-Forwarded-For": "127.0.0.1", **({"Authorization": f"Bearer {t}"} if t else {}), **h})
        except (BrokenPipeError, ConnectionResetError): pass
        x = c.getresponse(); d = x.read(); c.close(); s.head = {k.lower(): v for k, v in x.getheaders()}
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf8", "replace")
    def stop(s):
        if s.p and s.p.poll() is None: (os.killpg(s.p.pid, signal.SIGKILL) if s.group else s.p.terminate()); s.p.wait(20)
    def rows(s):
        d = sqlite3.connect(f"file:{s.db}?mode=ro", uri=True, timeout=20); o = {}
        for (t,) in d.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite%' AND name != 'audio_analysis'").fetchall():
            f = lambda v: json.dumps(json.loads(v), sort_keys=True) if isinstance(v, str) and v[:1] in "{[" else v
            o[t] = sorted((tuple(f(v) for v in row) for row in d.execute(f"SELECT * FROM {t}")), key=repr)
        d.close(); return o
T = {}; R, B = servers = Server("rust"), Server("blood")
for n in ("One", "Two", "Nest/Inner", "Nest"): (R.lib / n).mkdir(parents=True, exist_ok=True); (R.lib / n / "a.mp3").write_bytes(audio + n.encode())
(R.lib / "Solo.mp3").write_bytes(audio + b"solo"); shutil.copytree(R.lib, B.lib); R.start()
T["ann"] = R.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}, "")[1]["token"]
ids = {}
for n, more in (("bob", {"allowedBookIds": []}), ("cat", {"isAdmin": True})): ids[n] = R.ask("POST", "/api/users", {"username": n, "password": PW, **more})[1]["id"]; T[n] = R.ask("POST", "/api/auth/login", {"username": n, "password": PW}, "")[1]["token"]
books = {b["tracks"][0]["streamUrl"].split("/")[3]: b for b in R.ask("GET", "/api/books")[1]}; k = list(books)
def live(s, seed):
    q = random.Random(seed)
    for i in range(60):
        b = q.choice(k); t = books[b]["tracks"][0]["id"]; who = q.choice(["ann", "cat"])
        for m, p, body in [("PUT", f"/api/books/{b}/progress", {"trackId": t, "positionSeconds": q.randrange(99), "recording": {"id": f"{i:032x}", "sequence": 1}}), ("PUT", f"/api/books/{b}/rating", {"rating": q.choice(["loved", "fine", None])}), ("POST", f"/api/books/{b}/clips", {"id": f"{q.getrandbits(128):032x}", "startSeconds": 1, "endSeconds": 9, "note": "né\n\"q\""}), ("PUT", f"/api/books/{b}/volume", {"volumeGain": 1.5}), ("PUT", f"/api/books/{b}/auto-volume", {"enabled": q.random() < .5}), ("POST", "/api/me/listening-events", {"kind": "skipForward", "fromSeconds": 1, "toSeconds": 5.5, "source": "button", "bookId": b}), ("PUT", "/api/me/avatar", {"avatar": q.choice(["red-fox", None])})]:
            if q.random() < .4: s.ask(m, p, body, T[who])
live(R, 1); R.ask("PUT", f"/api/users/{ids['bob']}/book-access", {"allowedBookIds": k[:2]}); R.ask("PUT", "/api/me/progress-sharing", {"shareProgress": True, "announceFinishes": False}, T["cat"])
d = sqlite3.connect(R.db); d.execute("INSERT INTO documents VALUES ('agent-tokens', ?)", (json.dumps({"enabled": True, "tokens": []}),)) if not d.execute("SELECT 1 FROM documents WHERE name='agent-tokens'").fetchone() else None
R.stop(); d.execute("INSERT INTO listening_events VALUES (?,?,?,?,?,?,?)", (ids["bob"], "x", "fromTheFuture", None, 5, 0, '{"kind":"fromTheFuture"}')); d.execute("INSERT INTO documents VALUES ('someone-elses', '{\"big\":12345678901234567890,\"f\":1.50,\"n\":null}')"); d.commit(); d.execute("PRAGMA wal_checkpoint(TRUNCATE)"); d.close()
shutil.copytree(R.home / "data", B.home / "data"); R.start(); B.start(); check("both start the same", R.rows() == B.rows())
def norm(b): b = copy.deepcopy(b); b.pop("createdAt", None); b["libraryIdentities"].pop("fingerprintCache", None); return b
def export(s): st, b = s.ask("GET", "/api/admin/backup"); assert st == 200, (s.kind, st, b); return b
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for q in {**a, **b} for x in ([f"{at}.{q} only in {'rust' if q in a else 'blood'}"] if (q in a) != (q in b) else gap(a[q], b[q], f"{at}.{q}"))]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in gap(*y, f"{at}[{i}]")]
    return [] if a == b else [f"{at}: {str(a)[:120]} | {str(b)[:120]}"]
er, hr = export(R), R.head; eb, hb = export(B), B.head; g = gap(norm(er), norm(eb)); check(f"the same backup, {len(json.dumps(er)) // 1024} KB", not g, g[:6])
check("sent as a file", all(re.fullmatch(r'attachment; filename="operalibre-backup-\d+\.json"', h["content-disposition"]) and h["cache-control"] == "no-store" for h in (hr, hb)), hb)
for who in ("bob", "cat"): o = [(s.ask("GET", "/api/admin/backup", token=T[who]), s.ask("POST", "/api/admin/backup", er, T[who])) for s in servers]; check(f"not for {who}", o[0] == o[1] and o[0][0][0] == 403, o)

def restore(name, make_r, make_b, exact=True):
    o = [(lambda a: (a[0], re.sub(r"\d{4}-\d\d-\d\dT[\d:]+Z|\d{10}-[0-9a-f]{16}", "#", json.dumps(a[1], sort_keys=True)) if exact and a[0] != 422 else None))(s.ask("POST", "/api/admin/backup", f)) for s, f in ((R, make_r), (B, make_b))]
    check(f"{name} ({o[0][0]})", o[0] == o[1], o); a, b = R.rows(), B.rows(); w = [t for t in a if a[t] != b.get(t)]; check("  then the same rows", not w, [(t, [x for x in a[t] if x not in b[t]][:2], [x for x in b[t] if x not in a[t]][:2]) for t in w]); return o[1][0]
for s in servers: live(s, 9); s.ask("DELETE", f"/api/users/{ids['bob']}")
now = {s.kind: export(s) for s in servers}
restore("each restores the other's backup", eb, er)
safe = [json.loads(max((s.home / "data" / "restore-backups").iterdir(), key=os.path.getmtime).read_text()) for s in servers]
check("what was there before is kept safe", not gap(norm(safe[1]), norm(now["blood"])), gap(norm(safe[1]), norm(now["blood"]))[:5]); check("privately", os.environ.get("BLOOD_ON") == "windows" or oct((B.home / "data" / "restore-backups").stat().st_mode)[-3:] == "700")
o = [[s.ask("GET", "/api/auth/me", token=T[w])[0] for w in T] for s in servers]; check("only the one restoring stays signed in", o == [[200, 401, 401]] * 2, o)
o = [s.ask("GET", "/api/books")[1] for s in servers]; f = lambda l: [{q: v for q, v in b.items() if q not in ("audioAnalysis", "volumeGain", "volumeGainSource")} for b in l]; check("the library is as it was", not gap(f(o[0]), f(o[1])), gap(f(o[0]), f(o[1]))[:4])
live(B, 4); restore("undoing it with the safety copy", safe[0], safe[0])
def bent(f): b = copy.deepcopy(er); x = f(b); return b if x is None else x
def pop(o, q): o.pop(q)
for name, f in {"another kind": lambda b: b.update(kind="x"), "a newer format": lambda b: b.update(formatVersion=2), "an old format": lambda b: b.update(formatVersion=0), "a newer database": lambda b: b.update(databaseSchemaVersion=99), "newer identities": lambda b: b["libraryIdentities"].update(version=2), "no owner": lambda b: [u.update(isOwner=False) for u in b["data"]["users"]["users"]] and None, "an unknown field": lambda b: b["data"].update(extra=1), "a missing part": lambda b: pop(b["data"], "progress"), "a bad rating": lambda b: b["data"]["ratings"][0].update(rating="x"), "a bad event": lambda b: b["data"]["listeningEvents"][0].update(detail={"kind": "x"}), "ids that disagree": lambda b: b["data"]["progress"][0].update(bookId="other"), "a crafted account": lambda b: b["data"]["documents"].update({"libation-accounts": {"accounts": [{"id": "../../x", "label": "a", "accountId": "a", "locale": "us", "addedBy": "a", "addedAt": "1"}]}}), "no clips part": lambda b: pop(b["data"], "clips"), "an account twice": lambda b: b["data"]["users"]["users"].append(b["data"]["users"]["users"][1]), "not JSON": lambda b: b"{nope", "a list": lambda b: []}.items():
    restore(name, bent(f), bent(f), exact=name not in ("an account twice", "a crafted account", "not JSON"))
no = bent(lambda b: b["data"]["users"].update(users=[u for u in b["data"]["users"]["users"] if u["username"] != "cat"]))
# One book in two works. Only the second has another edition, and that one is finished.
def twice(b):
    d = b["data"]; works = d["documents"]["works"]["works"]; one, other = k[0], k[1]; u = next(u["id"] for u in d["users"]["users"] if u["username"] == "ann"); d["documents"]["reading-history"]["completions"] = []
    works[:] = [{**works[0], "id": n, "bookIds": ids} for n, ids in (("alone", [one]), ("both", [one, other]), ("rest", k[2:]))]
    d["progress"] = [{"userId": u, "bookId": other, "progress": {**d["progress"][0]["progress"], "bookId": other, "trackId": books[other]["tracks"][0]["id"], "finishedOverride": True}}]
restore("a book in two works", bent(twice), bent(twice)); o = [[next(b for b in s.ask("GET", "/api/books")[1] if b["id"] == k[0])["progress"], s.ask("GET", f"/api/books/{k[0]}")[1]["progress"]] for s in servers]
check("a finish in either of them counts, in the list and alone", o[0] == o[1] and o[1][0] == o[1][1] and o[1][0]["status"] == "finished", o); restore("and back", bent(lambda b: b), bent(lambda b: b))
check("nothing half received is left", not [*(B.home / "data").glob(".operalibre-upload-*")])

# Deleting. "Nest" holds another book's folder.
where = lambda s: {p.relative_to(s.lib).as_posix() for p in s.lib.rglob("*")}
name = {b: books[b]["title"] for b in k}; folder = {}
for b in k: folder[b] = next(p.relative_to(R.lib).as_posix() for p in R.lib.rglob("*.mp3") if R.ask("GET", f"/api/books/{b}/tracks/{books[b]['tracks'][0]['id']}/stream", h={"Range": "bytes=-5"}) and p.read_bytes()[-5:].decode("utf8", "replace") == R.ask("GET", f"/api/books/{b}/tracks/{books[b]['tracks'][0]['id']}/stream", h={"Range": "bytes=-5"})[1])
T["cat"] = R.ask("POST", "/api/auth/login", {"username": "cat", "password": PW}, "")[1]["token"]
def both(n, m, p, b=None):
    o = [(lambda a: (a[0], f(a[1]) if isinstance(a[1], list) else a[1]))(s.ask(m, p, b)) for s in servers]; g = gap(o[0][1], o[1][1]); check(f"{n} ({o[0][0]})", o[0][0] == o[1][0] and not g and where(R) == where(B), (o[0][0], o[1][0], g[:4], where(R) ^ where(B)))
at = {v: q for q, v in folder.items()}
both("delete a folder that holds another book", "DELETE", f"/api/books/{at['Nest/a.mp3']}/download"); both("delete a missing book", "DELETE", "/api/books/nope/download")
# A link that came in a book's place since the scan leads to another book. The Rust server deletes that one.
one, away, two = B.lib / "One", B.home / "One", B.lib / "Two"; one.rename(away); was = where(B)
if os.name == "nt": import _winapi; _winapi.CreateJunction(str(two), str(one))
else: one.symlink_to(two)
got = B.ask("DELETE", f"/api/books/{at['One/a.mp3']}/download"); (os.rmdir if os.name == "nt" else os.unlink)(one); check("a book whose folder became a link is not deleted, and neither is where it leads", got[0] == 409 and where(B) == was, (got, was ^ where(B))); away.rename(one)
keep = [s.ask("GET", f"/api/books/{at['One/a.mp3']}/progress")[1] for s in servers]
both("delete a folder", "DELETE", f"/api/books/{at['One/a.mp3']}/download"); both("delete a single file", "DELETE", f"/api/books/{at['Solo.mp3']}/download"); both("delete the inner book", "DELETE", f"/api/books/{at['Nest/Inner/a.mp3']}/download"); check("the files are gone", where(B) == {"Two", "Two/a.mp3", "Nest", "Nest/a.mp3"}, where(B))
for s in servers: (s.lib / "Back").mkdir(); (s.lib / "Back" / "a.mp3").write_bytes(audio + b"One")
both("it comes back", "POST", "/api/library/rescan"); check("with its place", [s.ask("GET", f"/api/books/{at['One/a.mp3']}/progress")[1] for s in servers] == keep and keep[1], keep)

# Killed while restoring: the old data or the new, never a mixture.
big = [copy.deepcopy(er) for _ in range(2)]
for n, b in enumerate(big): u = b["data"]["users"]["users"][0]["id"]; b["data"]["activity"][u] = {f"{y}-{m:02}-{q:02}": float(n + 1) for y in range(1950, 2020) for m in range(1, 13) for q in range(1, 28)}
def timed_restore(b):
    t0 = time.monotonic()
    assert B.ask("POST", "/api/admin/backup", b)[0] == 200
    return time.monotonic() - t0
first = timed_restore(big[1])
check("70 years of listening are restored in a few seconds", first < 4, first)
# The next restore must also take a safety copy of all 22,680 days. Time
# that work as well, since it is what each interrupted restore does below.
t0 = time.monotonic()
status, _ = B.ask("GET", "/api/admin/backup")
copied = time.monotonic() - t0
long = timed_restore(big[0])
print(f"     a restore of {len(json.dumps(big[0])) // 1024} KB takes {first:.2f} s, then {long:.2f} s")
check("copying a long history and restoring another stay fast", status == 200 and copied < .3 + long / 2 and long < 4, (status, copied, long))
status, saved = B.ask("GET", "/api/admin/backup")
check("a second restore retains every day", status == 200 and saved["data"]["activity"][u] == big[0]["data"]["activity"][u], status)
seen = set(); torn = []
for i in range(90):
    if i >= (30 if sys.platform == "linux" else 10) and len(seen) == 2: break  # Elsewhere a restore takes seconds.
    # Only one that answers can be hit during a restore, which takes less time than its start.
    B.ask("GET", "/api/auth/me"); want = big[(i + 1) % 2]; hand = next(x for x in iter(lambda: (kids(kids(B.p.pid)[0]) or [time.sleep(.005)])[0], 0) if x); w = threading.Thread(target=lambda: B.ask("POST", "/api/admin/backup", want)); w.start(); time.sleep(long * r.uniform(.3, 2.5) * (1 + i / 15))
    try: os.kill(hand, signal.SIGKILL)
    except ProcessLookupError: pass
    w.join(); d = sqlite3.connect(B.db, timeout=20); v = d.execute("SELECT seconds, count(*) FROM activity GROUP BY seconds HAVING count(*) > 5").fetchall(); seen.add(v[0][0] if v else None)
    if len(v) != 1 or v[0][1] != 22680 or d.execute("PRAGMA integrity_check").fetchone()[0] != "ok" or not d.execute("SELECT count(*) FROM users").fetchone()[0]: torn.append(v)
    d.close()
check(f"{i} kills during restores: whole old or whole new data every time", not torn and len(seen) == 2, (torn, seen)); check("and it still works", B.ask("GET", "/api/auth/me")[0] == 200)
if sys.platform == "linux" and shutil.which("strace"):  # Git for Windows brings one that does something else.
    B.stop(); B.start([shutil.which("strace"), "-f", "-qq", "-o", "/dev/null", "-P", str(B.home / "data" / "library-identities.json"), "-e", "trace=rename,renameat,renameat2", "-e", "inject=rename,renameat,renameat2:error=EIO"], ready=False); a = B.rows(); st, x = B.ask("POST", "/api/admin/backup", er); check("a failed library index puts the database back", st == 500 and B.rows() == a, (st, x))
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
