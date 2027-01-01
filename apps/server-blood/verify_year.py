"""The year in review: identical made-up histories in both servers, every listener, every year.
Usage: python3 verify_year.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, datetime, http.client, json, pathlib, random, re, shutil, socket, sqlite3, subprocess, sys, time
import mutagen.flac
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); lib = work / "library"; lib.mkdir(parents=True); r = random.Random(97)
GENRES = ["Science Fiction & Fantasy", "Space Opera", "Gothic", "Epic", "Mystery, Thriller & Suspense", "Comedy & Humor", "Sci-Fi", "Love Stories", "Épic Fantasy", "Spy", "Spy Stories", "Military Science Fiction", "Biographies & Memoirs", "Unknown Thing", "War", "Politics & Social Sciences", "Action & Adventure", "Legal", "Classics", "  Horror  "]
AUTHORS = ["Ann Lee", "Bo Ek", " Ann Lee ", "Çelik", None]
def about(i): return {"title": f"Book {i % 13}", "author": r.choice(AUTHORS), "narrator": r.choice(["Nia", "Nia", "Tom", None]), "genres": r.sample(GENRES, r.randrange(4)), "series": r.choice([None, "The  Saga", "the saga", "THE SAGA"]), "seriesPosition": r.choice([None, "1", "2", "Book 3", "2.5", "x", "4.", "1.5"])}
for i in range(9):
    p, a = lib / f"b{i}.flac", about(i); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", str(r.choice([1500, 9000, 14400, 20000, 30000])), str(p)], check=True)
    f = mutagen.flac.FLAC(p); f["ALBUM"] = f["TITLE"] = a["title"]; f["GENRE"] = a["genres"]
    for k, v in (("ARTIST", a["author"]), ("COMPOSER", a["narrator"]), ("SERIES", a["series"]), ("SERIES-PART", a["seriesPosition"]), ("ASIN", f"B00000000{i}")):
        if v: f[k] = v
    f.save()

class Server:
    def __init__(s, exe, home): s.exe, s.home = exe, home; atexit.register(s.stop); s.p = None
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([s.exe], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                if s.ask(None, "GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        sys.exit("did not start: " + (s.home / "log").read_text()[-600:])
    def ask(s, token, method, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json", "X-Forwarded-For": "127.0.0.1", **({"Authorization": f"Bearer {token}"} if token else {})})
        x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode()
    def stop(s):
        if s.p and s.p.poll() is None: s.p.terminate(); s.p.wait(20)
(work / "rust").mkdir(); (work / "blood").mkdir(); R, B = Server(rust, work / "rust"), Server(blood, work / "blood"); R.start()
d = R.ask(None, "POST", "/api/auth/setup", {"username": "u0", "password": "correct horse battery"})[1]; people = {d["user"]["id"]: d["token"]}
for i in range(1, 8): uid = R.ask(d["token"], "POST", "/api/users", {"username": f"u{i}", "password": "correct horse battery"})[1]["id"]; people[uid] = R.ask(None, "POST", "/api/auth/login", {"username": f"u{i}", "password": "correct horse battery"})[1]["token"]
shelf = R.ask(d["token"], "GET", "/api/books")[1]; assert len(shelf) == 9, shelf
for i, b in enumerate(shelf):
    st, x = R.ask(d["token"], "PUT", f"/api/books/{b['id']}/metadata", {"title": b["title"], "genres": b["genres"], "author": b["author"] or "", "narrator": b["narrator"] or "", "description": "", "publishedDate": "", "publisher": "", "asin": f"B00000000{i}", "series": r.choice(["The  Saga", "the saga", "THE SAGA", "Other"]), "seriesPosition": r.choice(["1", "2", "Book 3", "2.5", "1.5", "4."])}); assert st == 200, x
shelf = R.ask(d["token"], "GET", "/api/books")[1]
R.ask(d["token"], "PUT", f"/api/users/{list(people)[3]}/book-access", {"allowedBookIds": [b["id"] for b in shelf[:3]]}); R.stop()
gone = {f"{i:032x}": {**about(i), "durationSeconds": r.choice([None, 8000, 20000, 40000]), "trackCount": 1} for i in range(100, 108)}
known = {b["id"]: {"title": b["title"], "author": b["author"], "genres": b["genres"], "durationSeconds": b["durationSeconds"], "trackCount": 1, "series": b["metadata"].get("series"), "seriesPosition": b["metadata"].get("seriesPosition")} for b in shelf}
every = {**known, **gone}; ids = list(every); day = 86400_000
def life(user):
    """Several reads, some side by side, some binged, some dropped, some finished twice."""
    ses, fin = [], []; hx = lambda: f"{r.getrandbits(160):040x}"
    span = r.choice([60, 300, 1135]); after = None
    for _ in range(r.randrange(0, 30)):
        b = r.choice(ids); at = 1704067200000 + r.randrange(span) * day + r.randrange(day); pos = 0
        if after and r.random() < .5: b, at = r.choice([k for k in known] if r.random() < .7 else ids), after + r.randrange(9 * day)
        length = every[b]["durationSeconds"] or 9000; tz = r.choice([0, 330, -480, 840]); pace = r.choice([600, 3000, 9000]); gap = r.choice([.3, 1, 1, 3]); stop = r.choice([.2, .6, 1, 1, 1])
        while pos < length * stop and len(ses) < 900:
            n = min(pace * r.uniform(.3, 1.5), length - pos) + r.choice([0, 0, 1]); took = r.choice([n, n / 1.5, 0, 90000]) if r.random() < .3 else n; local = datetime.datetime.fromtimestamp(at / 1000 + tz * 60, datetime.timezone.utc)
            s = {"id": hx(), "userId": user, "bookId": b, "startedAtMs": at, "endedAtMs": int(at + took * 1000), "listenedSeconds": r.choice([n, n, n, 0.0]), "startPositionSeconds": pos, "endPositionSeconds": pos + n, "tzOffsetMinutes": tz, "startedOn": local.strftime("%Y-%m-%d"), **r.choice([{}, {"speed": 1.5}, {"speed": 9.0}, {"speed": .8, "client": "web"}])}
            ses.append(s); pos += n; at += int(gap * day * r.uniform(.6, 1.4)) if r.random() < .8 else 3600_000
            if r.random() < .05: ses.append({**s, "endedAtMs": s["endedAtMs"] + 5000, "listenedSeconds": s["listenedSeconds"] + 5})
        if stop == 1 or r.random() < .2:
            for extra in range(r.choice([1, 1, 1, 2])):
                after = at; t = at + extra * r.choice([1000, 40 * day]); fin.append({"id": hx(), "userId": user, "bookId": b, "finishedAtMs": t, "source": r.choice(["reached", "reached", "marked"]), "tzOffsetMinutes": tz, "finishedOn": datetime.datetime.fromtimestamp(t / 1000 + tz * 60, datetime.timezone.utc).strftime("%Y-%m-%d"), "snapshot": {k: v for k, v in every[b].items() if v is not None}})
    return ses, fin
def fill():
    db = sqlite3.connect(R.home / "data" / "operalibre.db"); ses, fin = [], []
    for t in ("activity", "book_ratings", "clips", "listening_events"): db.execute(f"DELETE FROM {t}")
    for u in people:
        a, b = life(u); ses += a; fin += b; days = {}
        for s in a: days[s["startedOn"]] = days.get(s["startedOn"], 0) + s["listenedSeconds"]
        for _ in range(r.randrange(5)): days[f"{r.randrange(2023, 2027)}-{r.randrange(1, 13):02}-{r.randrange(1, 29):02}"] = r.choice([0, 12.5, 30, 31, 7200])
        db.executemany("INSERT INTO activity VALUES (?,?,?)", [(u, k, v) for k, v in days.items()])
        for b in r.sample(ids, r.randrange(8)): db.execute("INSERT INTO book_ratings VALUES (?,?,?,?,?)", (u, b, None, r.choice(["loved", "liked", "fine", "odd"]), r.randrange(10**12)))
        for i in range(r.randrange(12)): db.execute("INSERT INTO clips VALUES (?,?,?,0,5,NULL,NULL,'x','x')", (u, f"{i:032x}", r.choice(ids)))
        for i in range(r.randrange(4)): f = r.choice(fin) if fin else None; db.execute("INSERT INTO listening_events VALUES (?,?,'bookRequested',NULL,?,0,?)", (u, f"e{i}", (f["finishedAtMs"] if f else 0) + r.randrange(day), json.dumps({"kind": "bookRequested", "asin": f"b00000000{r.randrange(9)}", "title": "t"})))
    r.shuffle(fin); w = json.loads(db.execute("SELECT payload FROM documents WHERE name='works'").fetchone()[0])
    for k in w["works"]: k["bookIds"] = [b for b in k["bookIds"] if b in known]
    for g in gone:
        if r.random() < .5: r.choice(w["works"])["bookIds"].append(g)
    for n, v in (("works", w), ("reading-history", {"sessions": ses, "completions": fin, "finishSeen": {}})): db.execute("INSERT INTO documents VALUES (?,?) ON CONFLICT (name) DO UPDATE SET payload = excluded.payload", (n, json.dumps(v)))
    db.commit(); db.execute("PRAGMA wal_checkpoint(TRUNCATE)"); db.close(); return len(ses), len(fin)
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for k in {**a, **b} for x in ([f"{at}.{k}: {'missing in blood' if k not in b else 'only in blood'} ({str(a.get(k, b.get(k)))[:80]})"] if (k in a) != (k in b) else gap(a[k], b[k], f"{at}.{k}"))]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b): return [x for i, (y, z) in enumerate(zip(a, b)) for x in gap(y, z, f"{at}[{i}]")]
    if type(a) in (int, float) and type(b) in (int, float) and abs(a - b) <= 1e-9 * max(1, abs(a)): return []
    return [] if a == b else [f"{at}: rust {str(a)[:160]!r} blood {str(b)[:160]!r}"]
total = differ = 0; seen = {k: 0 for k in ("pullBooks", "fastestFinish", "rereads", "speed", "genreThemes", "finished", "sequel", "rated")}
for lot in range(5):
    counts = fill(); shutil.rmtree(B.home / "data", ignore_errors=True); shutil.copytree(R.home / "data", B.home / "data"); R.start(); B.start()
    for u, token in people.items():
        for q in ("", "?year=2023", "?year=2024", "?year=2025", "?year=2026&tzOffsetMinutes=600", "?year=2027", "?year=1800", "?year=x"):
            a, b = (s.ask(token, "GET", "/api/profile/wrapped" + q) for s in (R, B)); total += 1
            g = gap(a[1], b[1]) if a[0] == b[0] == 200 else [] if a[0] == b[0] else [f"status {a[0]} {b[0]} {str(b[1])[:200]}"]
            if g:
                differ += 1
                if differ <= 6: print("FAIL", lot, q, "\n  " + "\n  ".join(g[:5]))
            if a[0] == 200:
                for k in seen: seen[k] += bool(a[1].get(k)) if k not in ("sequel", "rated") else any(p.get("sequel" if k == "sequel" else "rating") for p in a[1]["pullBooks"])
    R.stop(); B.stop()
print("answers with each part:", seen); bad = differ + sum(v < 10 for v in seen.values())
print(f"{total} years in review compared, {differ} differ"); sys.exit(bad > 0)
