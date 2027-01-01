"""Send the same random saves from several imaginary devices to the Rust and Blood servers and
compare every answer. Run verify_tags.py first: its files are the audio.
Usage: python3 verify_progress.py RUST_SERVER BLOOD_SERVER TAG_FILES_DIR SCRATCH_DIR"""
import atexit, concurrent.futures, json, http.client, pathlib, random, shutil, socket, sqlite3, subprocess, sys, time
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]

rust, blood, audio, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4])
if work.exists(): sys.exit(f"{work} already exists; name a new directory")
good = bad = 0
PW = "correct horse battery"


def check(name, ok, note=""):
    global good, bad
    good += bool(ok); bad += not ok
    print("ok  " if ok else "FAIL", name, "" if ok else note)


def make_library(lib):
    """Long silent-ish books: positions matter here, so the files are minutes long, not seconds."""
    lib.mkdir(parents=True)
    for name, parts in (("Long", [2400, 1800, 900]), ("Short", [100])):
        (lib / name).mkdir()
        for i, s in enumerate(parts):
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", str(s), "-b:a", "8k", str(lib / name / f"{i}.mp3")], check=True)
    # A file no one can time, so the device's own book clock has to be believed after it.
    (lib / "Untimed").mkdir()
    (lib / "Untimed" / "0.mp3").write_bytes(b"\0" * 4000)
    shutil.copy2(lib / "Long" / "2.mp3", lib / "Untimed" / "1.mp3")


class Server:
    def __init__(self, kind):
        self.kind, home = kind, work / kind
        home.mkdir()
        self.data, self.token = home / "data", None
        with socket.socket() as s: s.bind(("127.0.0.1", 0)); self.port = s.getsockname()[1]
        env, args = {"PATH": MEDIA, "HOME": str(home)}, [rust if kind == "rust" else blood]
        (home / "server.config").write_text(f"deployment_mode = local\nport = {self.port}\nlibrary_root = {work / 'library'}\ndata_dir = {self.data}\n")
        env["OPERALIBRE_SERVER_CONFIG"] = str(home / "server.config")
        log = open(home / "log", "w")
        self.p = subprocess.Popen(args, env=env, cwd=home, stdout=log, stderr=log)
        atexit.register(self.stop)
        for _ in range(400):
            try: self.ask("GET", "/api/health"); break
            except OSError: time.sleep(.05)
        self.token = self.ask("POST", "/api/auth/setup", {"username": "a", "password": PW})[1]["token"]
        self.owner = self.token
        for _ in range(400):
            st, d = self.ask("GET", "/api/books")
            if st == 200: break
            time.sleep(.05)
        self.books = {b["tracks"][0]["fileName"] + str(b["trackCount"]): b for b in d}
        self.stamps = {}

    def ask(self, method, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        h = {"Content-Type": "application/json"}
        if self.token: h["Authorization"] = f"Bearer {self.token}"
        c.request(method, path, body if isinstance(body, str) else json.dumps(body) if body is not None else None, h)
        r = c.getresponse(); d = r.read(); c.close()
        try: d = json.loads(d)
        except ValueError: d = d.decode()
        return r.status, d

    def stop(self):
        self.p.terminate()
        try: self.p.wait(10)
        except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()


make_library(work / "library")
servers = R, B = Server("rust"), Server("blood")
check("same books", list(R.books) == list(B.books), f"{list(R.books)} {list(B.books)}")
KEYS = list(R.books)
r = random.Random(23)
hexid = lambda: f"{r.getrandbits(128):032x}"


def plain(s, d):
    """Revisions are this server's clock, so name each by when it was first seen."""
    if isinstance(d, dict): return {k: plain(s, v) for k, v in d.items()}
    if isinstance(d, list): return [plain(s, v) for v in d]
    if isinstance(d, str) and d.isdigit() and len(d) >= 12: return f"<{s.stamps.setdefault(d, len(s.stamps))}>"
    if isinstance(d, str):
        for k, b in s.books.items():
            d = d.replace(b["id"], k)
            for i, t in enumerate(b["tracks"]): d = d.replace(t["id"], f"{k}/{i}")
    return d


class Device:
    def __init__(self): self.new()
    def new(self): self.rec, self.branch, self.seq, self.edit, self.prior = shared if r.random() < .7 else hexid(), hexid(), 0, None, {}


history, wrong, taken = [], [], [0, 0]


def send(what, key, make):
    out = []
    for s in servers:
        method, path, body = make(s)
        st, d = s.ask(method, path, body)
        out.append((st, plain(s, d) if st == 200 else None)); s.last = d
    history.append((what, key, make(servers[1])[2]))
    if out[0] != out[1] and len(wrong) < 6: wrong.append((len(history), what, history[-1][2], *out, [h[2] for h in history[-4:-1] if h[1] == key]))
    elif out[0] != out[1]: wrong.append(None)
    return out[1]


rounds = 0
start = time.time()
for story in range(60):
    key, shared = r.choice(KEYS), hexid()
    devices = [Device() for _ in range(3)]
    place = 0.0
    lengths = [t["durationSeconds"] for t in R.books[key]["tracks"]]
    seen = {id(d): None for d in devices}
    for step in range(r.randint(5, 30)):
        rounds += 1
        d = r.choice(devices)
        t = r.randrange(len(lengths))
        length = lengths[t] or 500
        jump = r.random()
        pos = place + r.choice([1, 5, 20]) if jump < .5 else place - r.choice([.5, 1.9, 2.1, 40, 400]) if jump < .7 else r.choice([0, 3, 59.9, 60, 61, 299, 301, length - 31, length - 29, length, length + 50, -5])
        body = {"positionSeconds": pos, "trackId": t}
        seek = r.random() < .2
        if seek: body["intentionalSeek"] = True
        if r.random() < .06: body["intentionalRegression"] = True
        if r.random() < .3: body["bookPositionSeconds"] = pos + r.choice([0, 500, 2400])
        if r.random() < .3: body["durationSeconds"] = length
        if r.random() < .3: body["tzOffsetMinutes"] = r.choice([-300, 0, 9999])
        age = r.choice([None, 0, 100_000, 290_000, 320_000, 4_000_000, -500_000])
        skew = r.choice([None, 0, 7_200_000, -7_200_000])
        base = r.choice(["none", "none", "latest", "latest", "seen", "empty"])
        if r.random() < .75:
            forget = r.random() < .1
            d.seq += r.choice([1, 1, 1, 2, 0])
            parent, d.edit = d.edit, hexid() if r.random() < .85 else d.edit
            rec = {"id": d.rec, "sequence": max(d.seq, 1)}
            if r.random() < .85: rec["editId"] = d.edit or hexid()
            if parent and r.random() < .8: rec["parentEditId"] = parent
            if r.random() < .85: rec["branchId"] = d.branch
            if r.random() < .4: rec["priorBranches"] = {o.branch: r.randint(0, max(rec["sequence"] - 1, 0)) for o in devices if o is not d and r.random() < .7}
            if r.random() < .05: rec["id"] = "bad"
            if r.random() < .1: rec["forkBase"] = {"revision": "1"}; rec["deliberate"] = True
            body["recording"] = rec
            if forget: d.new()

        def make(s):
            b = dict(body, trackId=s.books[key]["tracks"][t]["id"])
            now = int(time.time() * 1000)
            if age is not None: b["updatedAtMs"] = now - age - (skew or 0)
            if skew is not None: b["sentAtMs"] = now - skew
            at = {"latest": getattr(s, "latest", {}).get(key), "seen": s.__dict__.setdefault("known", {}).get((key, id(d))), "empty": ""}.get(base)
            if at is not None: b["baseUpdatedAt"] = at
            return "PUT", f"/api/books/{s.books[key]['id']}/progress", b

        kind = r.random()
        if kind < .86:
            st, got = send("save", key, make)
            if st == 200:
                taken[got["accepted"]] += 1
                place = got["positionSeconds"]
                for s in servers:
                    s.__dict__.setdefault("latest", {})[key] = s.last["updatedAt"]; s.__dict__.setdefault("known", {})[(key, id(d))] = s.last["updatedAt"]
        elif kind < .94:
            fin = {"finished": r.random() < .6}
            where = r.choice([None, None, "both", "half"])
            if where: fin["positionSeconds"] = pos
            send("finish", key, lambda s: ("PUT", f"/api/books/{s.books[key]['id']}/completion", dict(fin, **({"trackId": s.books[key]["tracks"][t]["id"]} if where == "both" else {}))))
            for s in servers: s.__dict__.setdefault("latest", {})[key] = s.ask("GET", f"/api/books/{s.books[key]['id']}/progress")[1]["updatedAt"]
        else: send("read", key, lambda s: ("GET", f"/api/books/{s.books[key]['id']}/progress", None))
        time.sleep(.003)
check(f"{rounds} changes from imaginary devices, {taken[1]} taken and {taken[0]} refused", not wrong, f"{len(wrong)} differ\n" + "\n".join(f"  #{n} {w} {json.dumps(b)}\n    rust  {x}\n    blood {y}\n    before {h}" for n, w, b, x, y, h in filter(None, wrong)))


def quiet(d):
    """A book without its random chapter ids or the moment it was added."""
    if isinstance(d, dict) and "chapters" in d:
        d = {k: v for k, v in d.items() if k not in ("addedAt", "audioAnalysis")}
        d["chapters"] = [{k: v for k, v in c.items() if k != "id"} for c in d["chapters"]]
    return d


def same(name, method, path, body=None):
    out = []
    for s in servers:
        st, d = s.ask(method, path(s) if callable(path) else path, body(s) if callable(body) else body)
        out.append((st, plain(s, quiet(d)) if st == 200 else st))
        s.last = d
    check(f"{name} ({out[0][0]})", out[0] == out[1], f"\n  rust  {str(out[0])[:700]}\n  blood {str(out[1])[:700]}")


DROP = ("addedAt", "audioAnalysis")
strip = lambda b: {k: v for k, v in b.items() if k not in DROP and not k.endswith("Id")}
def books(name):
    out = []
    for s in servers:
        d = s.ask("GET", "/api/books")[1]
        for b in d:
            for k in DROP: b.pop(k, None)
            for c in b["chapters"]: c.pop("id")
        out.append(plain(s, d))
    diff = [(k, x.get(k), y.get(k)) for x, y in zip(*out) for k in set(x) | set(y) if x.get(k) != y.get(k)]
    check(name, not diff, f"\n  {diff[:4]}")


books("the listing shows the same progress")
first = lambda s: s.books[KEYS[0]]["id"]
for v in (2.5, 0.1, 99, 1):
    same(f"volume {v}", "PUT", lambda s: f"/api/books/{first(s)}/volume", {"volumeGain": v})
    books("  and in the listing")
for s in servers: s.ask("PUT", f"/api/books/{first(s)}/auto-volume", {"enabled": False})
books("auto volume off keeps a chosen level")
for s in servers: s.ask("PUT", f"/api/books/{first(s)}/auto-volume", {"enabled": True})
books("auto volume on forgets it")
for name, m, p, b in (("unknown track", "PUT", "progress", {"trackId": "nope", "positionSeconds": 1}), ("no position", "PUT", "progress", {"trackId": "x"}), ("not JSON", "PUT", "progress", "{"), ("volume as text", "PUT", "volume", {"volumeGain": "x"})):
    same(name, m, lambda s: f"/api/books/{first(s)}/{p}", b)
same("progress of an unknown book", "GET", "/api/books/nope/progress")

# Many saves at once: none may be half applied or lose to an older one.
s = B
s.books[KEYS[0]]
long = next(k for k in KEYS if k.endswith("3"))
bid, tid = s.books[long]["id"], s.books[long]["tracks"][0]["id"]
for s in servers: s.ask("PUT", f"/api/books/{s.books[long]['id']}/progress", {"trackId": s.books[long]["tracks"][0]["id"], "positionSeconds": 0, "intentionalSeek": True, "intentionalRegression": True})
with concurrent.futures.ThreadPoolExecutor(16) as pool:
    got = list(pool.map(lambda i: s.ask("PUT", f"/api/books/{bid}/progress", {"trackId": tid, "positionSeconds": i}), range(1, 301)))
stamps = [d["updatedAt"] for st, d in got if st == 200 and d["accepted"]]
end = s.ask("GET", f"/api/books/{bid}/progress")[1]
check("300 saves at once: each revision is unique and the furthest wins", all(st == 200 for st, _ in got) and len(set(stamps)) == len(stamps) and end["positionSeconds"] == 300, f"{end} {len(stamps)} {len(set(stamps))}")

for s in servers: s.stop()
rows = []
for s in servers:
    c = sqlite3.connect(s.data / "operalibre.db")
    rows.append((c.execute("SELECT count(*) FROM progress_backups").fetchone()[0], c.execute("PRAGMA integrity_check").fetchone()[0], c.execute("SELECT count(*) FROM activity").fetchone()[0]))
    c.close()
check("same backups, listening days and sound databases", rows[0] == rows[1] and rows[1][1] == "ok", str(rows))
print(f"\n{good} ok, {bad} failed in {time.time() - start:.0f}s")
sys.exit(bad > 0)
