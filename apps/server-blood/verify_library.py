"""Scan the same library with the Rust and Blood servers and compare every book. Then rename, move,
re-tag and remove files, rescan, and check that ids survive on both sides alike.
Run verify_tags.py first: its files are the audio.
Usage: python3 verify_library.py RUST_SERVER BLOOD_SERVER TAG_FILES_DIR SCRATCH_DIR"""
import atexit, collections, hashlib, http.client, json, os, pathlib, random, re, shutil, socket, subprocess, sys, time
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]

import mutagen.mp4 as mp4

rust, blood, audio, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4])
if work.exists():
    sys.exit(f"{work} already exists; name a new directory")
good = bad = 0
PW = "correct horse battery"
# Not ported yet; compared once they are.
LATER = {"coverArtUrl", "coverArtContentType", "volumeGain", "volumeGainSource", "audioAnalysis"}


def check(name, ok, note=""):
    global good, bad
    good += bool(ok)
    bad += not ok
    print("ok  " if ok else "FAIL", name, "" if ok else note)


class Server:
    def __init__(self, kind):
        self.kind, home = kind, work / kind
        self.lib, self.data = home / "library", home / "data"
        shutil.copytree(work / "library", self.lib, symlinks=True)
        self.start()
        self.token = self.ask("POST", "/api/auth/setup", {"username": "a", "password": PW})["token"]
        atexit.register(self.stop)

    def start(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        home, env = self.data.parent, {"PATH": MEDIA, "HOME": str(self.data.parent)}
        (home / "server.config").write_text(f"deployment_mode = local\nport = {self.port}\nlibrary_root = {self.lib}\ndata_dir = {self.data}\n")
        env["OPERALIBRE_SERVER_CONFIG"] = str(home / "server.config")
        args = [rust if self.kind == "rust" else blood]
        log = open(home / "log", "a")
        self.p = subprocess.Popen(args, env=env, cwd=home, stdout=log, stderr=log)
        for _ in range(400):
            try:
                return self.ask("GET", "/api/health")
            except OSError:
                if self.p.poll() is not None: break
                time.sleep(0.05)
        sys.exit(f"{self.kind} did not start: " + (home / "log").read_text()[-800:])

    def ask(self, method, path, body=None, raw=False, headers={}):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        h = {"Content-Type": "application/json", **headers}
        if getattr(self, "token", None): h["Authorization"] = f"Bearer {self.token}"
        c.request(method, path, json.dumps(body) if body is not None else None, h)
        r = c.getresponse()
        d = r.read()
        c.close()
        if raw: return r.status, d
        if r.status != 200: raise OSError(f"{method} {path}: {r.status} {d[:200]}")
        return json.loads(d)

    def books(self, rescan=False):
        if rescan: self.ask("POST", "/api/library/rescan")
        for _ in range(600):
            try:
                found = self.ask("GET", "/api/books")
                break
            except OSError:
                time.sleep(0.05)
        self.raw = found
        return {b["tracks"][0]["fileName"] + "|" + str(b["trackCount"]): b for b in found}

    def stop(self):
        self.p.terminate()
        try: self.p.wait(10)
        except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()


CHAPTERS = collections.Counter()
def plain(b):
    """A book without ids, which are random, or dates, which are now."""
    # What a chapter is called follows from its track and its start, for both servers alike.
    for c in [c for t in b["tracks"] for c in t["chapters"]] + [c for c in b["chapters"] if c["source"] == "track-boundary"]:
        at = repr(float(c["startSeconds"])); at = at[:-2] if at.endswith(".0") else at
        CHAPTERS[hashlib.sha1(f"{c['trackId']}:{at}".encode()).hexdigest()[:16] == c["id"]] += 1
    ids = {b["id"]: "BOOK", **{t["id"]: f"TRACK{i}" for i, t in enumerate(b["tracks"])}}
    s = json.dumps({k: v for k, v in b.items() if k not in LATER | {"addedAt"}})
    for k, v in ids.items(): s = s.replace(k, v)
    d = json.loads(s)
    for c in d["chapters"] + [c for t in d["tracks"] for c in t["chapters"]]: c["id"] = "CHAPTER"
    return d


def compare(name, a, b, path=""):
    if isinstance(a, dict) and isinstance(b, dict):
        out = [f"{path}: keys {sorted(set(a) ^ set(b))}"] if set(a) != set(b) else []
        return out + [x for k in a if k in b for x in compare(name, a[k], b[k], f"{path}.{k}")]
    if isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b): return [f"{path}: {len(a)} against {len(b)} entries"]
        return [x for i in range(len(a)) for x in compare(name, a[i], b[i], f"{path}[{i}]")]
    if isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool): return [] if abs(a - b) < 1e-9 else [f"{path}: {a} against {b}"]
    return [] if a == b else [f"{path}: {str(a)[:160]!r} against {str(b)[:160]!r}"]


r = random.Random(5)
src = sorted(p for p in audio.iterdir() if re.match(r"(tag|base)", p.name) and p.suffix in (".m4b", ".mp3", ".flac", ".ogg", ".opus"))
lib = work / "library"
lib.mkdir(parents=True)
r.shuffle(src)
loose, rest = src[:60], src[60:]
for i, p in enumerate(loose): shutil.copy2(p, lib / f"{['Loose','élan','Zed'][i % 3]} {i}{' [B002V1OF70]' if i % 9 == 0 else ''}{p.suffix}")
n = 0
while rest:
    n += 1
    folder = lib / r.choice(["Author A", "author b", "Ünï"]) / f"Book {n} (B002V1OF7{n % 10})"
    folder.mkdir(parents=True)
    for k in range(r.randint(1, 6)):
        if rest: p = rest.pop(); shutil.copy2(p, folder / f"{r.choice(['Track','part'])} {k:02}{p.suffix}")
for d, f in ((".hidden", "x.mp3"), ("@eaDir", "x.mp3"), ("Author A", "._junk.mp3"), ("Author A", "notes.txt")):
    (lib / d).mkdir(exist_ok=True)
    shutil.copy2(loose[0], lib / d / f)
(lib / "broken.m4b").write_bytes(b"\0" * 5000)
(lib / "link.mp3").symlink_to(loose[0].resolve())
for k in ("rust", "blood"): (work / k).mkdir()
servers = [Server("rust"), Server("blood")]
R, B = servers


def both(name, rescan):
    a, b = R.books(rescan), B.books(rescan)
    check(f"{name}: same {len(a)} books", list(a) == list(b), f"only rust {sorted(set(a) - set(b))[:5]}, only blood {sorted(set(b) - set(a))[:5]}, order {[(x, y) for x, y in zip(a, b) if x != y][:3]}")
    wrong = [(k, d) for k in a if k in b and (d := compare(k, plain(a[k]), plain(b[k])))]
    check(f"{name}: every field of every book", not wrong, "".join(f"\n     {k}: {d[:4]}" for k, d in wrong[:8]) + f"\n     {len(wrong)} differ")
    whole = [(k, d) for k in a if k in b and (d := compare(k, plain(R.ask("GET", f"/api/books/{a[k]['id']}")), plain(B.ask("GET", f"/api/books/{b[k]['id']}"))))]
    check(f"{name}: every field of every book page", not whole, "".join(f"\n     {k}: {d[:4]}" for k, d in whole[:8]) + f"\n     {len(whole)} differ")
    return a, b


def ids(books): return {k: (v["id"], tuple(t["id"] for t in v["tracks"])) for k, v in books.items()}


a0, b0 = both("first scan", False)
some = list(b0.values())[5]
t = some["tracks"][0]
st, d = B.ask("GET", t["streamUrl"], raw=True, headers={"Range": "bytes=10-99"})
path = next(p for p in B.lib.rglob(t["fileName"]) if p.stat().st_size and p.read_bytes()[10:100] == d)
check("a track streams by its id", st == 206 and len(d) == 90 and path)
check("one book by id", B.ask("GET", f"/api/books/{some['id']}")["title"] == some["title"])
for p in ("/api/books/nope", f"/api/books/{some['id']}/tracks/nope/stream"):
    x, y = (s.ask("GET", p.replace(some["id"], list(q.values())[5]["id"]), raw=True) for s, q in ((R, a0), (B, b0)))
    check(f"missing: {p.split('/')[-1] if 'tracks' not in p else 'track'}", x == y, f"{x} {y}")

a1, b1 = both("unchanged rescan", True)
check("ids stay on an unchanged rescan", ids(a1) == ids(a0) and ids(b1) == ids(b0))


def change(s):
    folders = sorted(p for p in s.lib.rglob("Book *") if p.is_dir())
    folders[0].rename(folders[0].with_name("Renamed"))
    (s.lib / "Moved").mkdir()
    folders[1].rename(s.lib / "Moved" / folders[1].name)
    first = sorted(s.lib.glob("Loose *.m4b"))[0]
    f = mp4.MP4(first)
    f.tags["\xa9alb"] = ["Retagged"]
    f.save()
    f = sorted(s.lib.glob("Zed *"))
    f[0].rename(s.lib / ("Aardvark" + f[0].suffix))
    f[1].unlink()
    shutil.copy2(f[2], s.lib / ("Copy of" + f[2].suffix))
    many = next(p for p in folders[2:] if len(list(p.iterdir())) > 2)
    t = sorted(many.iterdir())
    t[0].rename(t[0].with_name("00 intro" + t[0].suffix))
    return first.name


names = [change(s) for s in servers]
a2, b2 = both("after renames, moves, a re-tag, a copy and a removal", True)
old = lambda x: {v["id"] for v in x.values()}
check("the same number of books kept their id on both", len(old(a2) & old(a0)) == len(old(b2) & old(b0)) == len(a0) - 1, f"{len(old(a2) & old(a0))} {len(old(b2) & old(b0))} of {len(a0)}")
kept = lambda now, was: {k: now[k]["id"] in old(was) for k in now}
check("and they are the same books", kept(a2, a0) == kept(b2, b0))
tracks = lambda x: {t["id"] for v in x.values() for t in v["tracks"]}
check("track ids survive alike", len(tracks(a2) & tracks(a0)) == len(tracks(b2) & tracks(b0)), f"{len(tracks(a2) & tracks(a0))} {len(tracks(b2) & tracks(b0))}")
retagged = [next(v for v in x.values() if v["title"] == "Retagged")["id"] for x in (a2, b2)]
check("a re-tagged book keeps its id", retagged[0] in old(a0) and retagged[1] in old(b0))

# An unmounted disk must not cost anyone their library.
def moved(a, b):
    """Windows does not rename a folder while a server still reads in it."""
    for n in range(100):
        try: return a.rename(b)
        except PermissionError:
            if n == 99: raise
            time.sleep(.1)
for s in servers: moved(s.lib, s.lib.with_name("away")); s.lib.mkdir()
for n in range(2):
    sizes = [len(s.books(True)) for s in servers]
    check(f"empty scan {n + 1} is not believed", sizes == [len(a2), len(b2)], str(sizes))
for s in servers: s.lib.rmdir(); moved(s.lib.with_name("away"), s.lib)
a3, b3 = both("disk back", True)
check("every id is back", ids(a3) == ids(a2) and ids(b3) == ids(b2))

# Swap data directories: each server continues with the other's ids.
for s in servers: s.stop()
R.data.rename(work / "tmp"); B.data.rename(R.data); (work / "tmp").rename(B.data)
R.token, B.token = B.token, R.token
for s in servers: s.start()
a4, b4 = both("with each other's data", False)
check("Rust keeps the ids Blood made", ids(a4) == ids(b3))
check("Blood keeps the ids Rust made", ids(b4) == ids(a3))
h = [s.ask("GET", "/api/health") for s in servers]
check("health says the same", [sorted(x) for x in h][0] == sorted(h[1]) and all(x["ok"] and x["ready"] and not x["scanning"] for x in h), str(h))
check("each server took over the other's identity", h[0]["serverId"] != h[1]["serverId"] and all(len(x["serverId"]) >= 16 for x in h), str(h))
check("both servers name chapters alike", CHAPTERS[True] > 100 and not CHAPTERS[False], CHAPTERS)
print(f"\n{good} ok, {bad} failed")
sys.exit(bad > 0)
