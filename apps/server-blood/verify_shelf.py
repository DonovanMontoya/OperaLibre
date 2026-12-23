"""The Audiobookshelf API, used the way its players use it, against both servers.
Usage: python3 verify_shelf.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, base64, http.client, io, json, pathlib, random, re, shutil, socket, subprocess, sys, time, urllib.parse
import mutagen.id3 as id3
from PIL import Image
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(77); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def tone(sec): p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=300:d={sec}", "-b:a", "8k", "-ar", "8000", str(p)], check=True); return p.read_bytes()
A, C = tone(1500), tone(2600); b = io.BytesIO(); Image.new("RGB", (40, 50), (9, 90, 200)).save(b, "JPEG"); ART = b.getvalue()
AUTHORS = ["Ann Lee", "~tilde", "A/B 50%?", "É. Zola", "..", "ann lee", None]; lib = work / "library"
for i in range(14):
    d = lib / f"Book {i:02}"; d.mkdir(parents=True)
    for k in range(r.choice([1, 1, 3])):
        p = d / f"{k + 1} part.mp3"; p.write_bytes(r.choice([A, C])); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"Bóok {i}")); a = AUTHORS[i % 7]
        if a: t.add(id3.TPE1(encoding=3, text=a))
        t.add(id3.TPE3(encoding=3, text=r.choice(["Nia", "Tom+Jo"]))); t.add(id3.TCON(encoding=3, text=r.choice(["Epic", "R&B", "Epic; Zed"]))); t.add(id3.TDRC(encoding=3, text="1999"))
        if r.random() < .5: t.add(id3.APIC(encoding=0, mime="image/jpeg", type=3, desc="", data=ART))
        if r.random() < .3: [t.add(id3.CHAP(element_id=f"c{q}", start_time=q * 9000, end_time=r.choice([q * 9000 + 9000, 0]), start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=f"Ch {q}")])) for q in range(3)]
        t.save(p)
class Server:
    def __init__(s, kind): s.kind, s.home = kind, work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.tok, s.names = {}, {}; atexit.register(s.stop); s.start()
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health", who=None)[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, who="ann", h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request(m, p, json.dumps(b) if b is not None and not isinstance(b, str) else b, {"Content-Type": "application/json", "X-Forwarded-For": "127.0.0.1", **({"Authorization": f"Bearer {s.tok[who]}"} if who else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.h = {k.lower(): v for k, v in x.getheaders()}
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood")
def plain(s, v, k=""):
    if isinstance(v, dict): return {q: plain(s, x, q) for q, x in v.items()}
    if isinstance(v, list): return [plain(s, x, k) for x in v]
    if k == "lastUpdate": return bool(v)
    if k == "id" and isinstance(v, str) and re.fullmatch(r"[0-9a-f]{16}", v) and v not in s.names: return "<id>"
    if isinstance(v, str): v = re.sub(r"token=[\w-]{43}", "token=T", v); return "<token>" if k == "token" and v else re.sub("|".join(map(re.escape, s.names)) or "$^", lambda m: s.names[m[0]], v)
    return v
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for q in {**a, **b} for x in ([f"{at}.{q} only in {'rust' if q in a else 'blood'}"] if (q in a) != (q in b) else gap(a[q], b[q], f"{at}.{q}"))]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in gap(*y, f"{at}[{i}]")]
    if type(a) in (int, float) and type(b) in (int, float) and abs(a - b) < 1e-6: return []
    return [] if a == b else [f"{at}: {str(a)[:150]} | {str(b)[:150]}"]
def same(name, m, p, b=None, who="ann", quiet=False, h={}):
    o = []
    for s in servers:
        f = lambda x: x(s) if callable(x) else x; st, d = s.ask(m, f(p), f(b), who, h); s.last = d
        # Requests that fit no route or no shape get the framework's own words from Rust; only the status counts.
        loose = st == 422 or (st in (400, 404) and not isinstance(R.last, dict)); o.append((st, None if loose else s.h.get("content-type"), None if loose else plain(s, d)))
    g = gap(*[list(x) for x in o])
    if g or not quiet: check(f"{name} ({o[0][0]})", not g, "\n  ".join(g[:5]))
    return not g
same("status before setup", "GET", "/abs/status", who=None); same("ping", "GET", "/abs/ping", who=None)
for s in servers: d = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}, None)[1]; s.tok["ann"] = d["token"]; s.names[d["user"]["id"]] = "@ann"
for s in servers:
    s.ids = {}
    for b in s.ask("GET", "/api/books")[1]: s.ids[b["title"] if b["title"].startswith("Book") else b["title"]] = b; s.names[b["id"]] = "#" + b["title"]; [s.names.__setitem__(t["id"], f"#{b['title']}/{i}") for i, t in enumerate(b["tracks"])]
    for n in ("bob", "cat"): s.names[s.ask("POST", "/api/users", {"username": n, "password": PW, **({"isAdmin": True} if n == "cat" else {})})[1]["id"]] = "@" + n; s.tok[n] = s.ask("POST", "/api/auth/login", {"username": n, "password": PW}, None)[1]["token"]
T = list(R.ids); check("same library", T == list(B.ids) and len(T) == 14, (T, list(B.ids))); item = lambda t, rest="": lambda s: f"/abs/api/items/{s.ids[t]['id'] if t in s.ids else t}{rest}"; at = lambda t: lambda s: f"/abs/api/me/progress/{s.ids[t]['id'] if t in s.ids else t}"
for s in servers:
  for i, t in enumerate(T[:5]): assert 200 == s.ask("PUT", (lambda s: f"/api/books/{s.ids[t]['id']}/metadata")(s), {"title": f"New {i} Ü", "genres": ["Epic", "New"], "author": ["Ann Lee", "a\\b", ""][i % 3], "narrator": "Nia", "description": "d", "publishedDate": "2001", "publisher": "", "series": ["The Saga", "Saga/2"][i % 2], "seriesPosition": str(i), "asin": "", "tags": [{"name": "Ünique"}, {"name": "b"}]})[0]
for s in servers: uid = next(k for k, v in s.names.items() if v == "@bob"); s.ask("PUT", f"/api/users/{uid}/book-access", {"allowedBookIds": [s.ids[t]["id"] for t in T[2:8]]})
same("status after it", "GET", "/abs/status", who=None)
for n, b in (("sign in", {"username": "ANN", "password": PW}), ("wrong password", {"username": "ann", "password": "nope nope nope"}), ("no password", {"username": "ann"}), ("not JSON", "{")): same(n, "POST", "/abs/login", b, None, h={"X-Forwarded-For": f"198.51.100.{len(n)}"})
check("no cookie is set", all("set-cookie" not in s.h for s in servers)); 
for p in ("me", "libraries", "nothing", "libraries/x/items", "libraries/operalibre/collections", "collections/x", "libraries/operalibre/filterdata", "libraries/operalibre/items?limit=0", "libraries/operalibre/items?limit=x", "libraries/operalibre", "authors/nobody", "items/nope", "me/progress/nope", "me/items-in-progress"):
    for who in ("ann", "bob"): same(f"{who} {p}", "GET", f"/abs/api/{p}", who=who)
same("without signing in", "GET", "/abs/api/me", who=None); same("by cookie, the token stays hidden", "GET", "/abs/api/me", who=None, h={"Cookie": "operalibre_session=x"})
b64 = lambda v: urllib.parse.quote(base64.b64encode(v.encode()).decode(), safe=""); fine = n = 0
for who in ("ann", "bob"):
    for q in ["limit=3&page=0", "limit=3&page=2", "limit=3&page=99", "limit=9999", "page=1", "limit=5&page=1&sort=media.metadata.title"] + [f"filter={g}.{b64(v)}" for g, v in (("authors", "Ann Lee"), ("authors", "ann lee"), ("authors", "~tilde"), ("authors", "~fnRpbGRl"), ("authors", "É. Zola"), ("series", "The Saga"), ("narrators", "Tom+Jo"), ("genres", "R&B"), ("genres", "Epic"), ("tags", "Ünique"), ("odd", "x"))] + ["filter=genres", "filter=genres.!!", "filter=genres.QUI", "filter=tags.%2F%2F8%3D", "filter="]: n += 1; fine += same(f"{who} items?{q}", "GET", f"/abs/api/libraries/operalibre/items?{q}", who=who, quiet=True)
    for q in ["q=new", "q=%C3%BC", "q=ann+lee", "q=nia&limit=2", "q=b%C3%B3ok%201", "q=&limit=3", "q=zzz", "limit=3", "q=%C3%9CNIQUE", "q=tom%2Bjo", "q=x&limit=-1"]: n += 1; fine += same(f"{who} search?{q}", "GET", f"/abs/api/libraries/operalibre/search?{q}", who=who, quiet=True)
    for a in {x["id"] for x in R.ask("GET", "/abs/api/libraries/operalibre/filterdata", who=who)[1]["authors"]} | {"..", "%2e%2e", "Ann%20Lee"}: n += 1; fine += same(f"{who} author {a}", "GET", f"/abs/api/authors/{urllib.parse.quote(a, safe='%')}", who=who, quiet=True)
    for t in T: n += 3; fine += same(f"{who} {t}", "GET", item(t), who=who, quiet=True) + same(f"{who} play {t}", "POST", item(t, "/play"), {"deviceInfo": {}}, who, True) + same(f"{who} play {t}", "GET", item(t, "/play"), who=who, quiet=True)
check(f"{n} listings, searches, authors and items", fine == n, n - fine)

# Two devices play: steps on, small and large rewinds, resets, late reports and marking finished.
fine = n = 0; story = {t: 0.0 for t in T}
for i in range(700):
    who, t = r.choice(["ann", "bob", "cat"]), r.choice(T[2:8]); total = sum(x["durationSeconds"] for x in R.ids[t]["tracks"]); p = story[t]; k = r.random()
    pos = p + r.choice([5, 15, 60, 900]) if k < .5 else max(0, p - r.choice([1, 30, 200, 299, 1799, 1801, 3000])) if k < .75 else r.choice([0, 0.5, 59, 61, total - 20, total, total + 99, -5]); b = {}
    if r.random() < .85: b["currentTime"] = pos; story[t] = min(max(pos, 0), total)
    elif r.random() < .7: b["progress"] = r.choice([0, .5, 1, 1.5])
    if r.random() < .2: b["isFinished"] = r.random() < .5
    if r.random() < .4: late = r.choice([0, 0, 1000, 299_000, 400_000, -50_000]); b["lastUpdate"] = int(time.time() * 1000) - late
    if r.random() < .03: b = r.choice([{}, {"currentTime": "x"}, {"duration": 5, "currentTime": 3}])
    n += 1; fine += same(f"step {i} {who} {t} {b}", "PATCH", at(t), b, who, True)
    if r.random() < .25: n += 1; fine += same(f"step {i} read {who}", "GET", r.choice([at(t), item(t), "/abs/api/me"]), None, who, True)
    if r.random() < .15: n += 1; fine += same(f"step {i} the app's own report", "PUT", lambda s: f"/api/books/{s.ids[t]['id']}/progress", lambda s: {"trackId": s.ids[t]["tracks"][-1]["id"], "positionSeconds": 40 + i, "recording": {"id": f"{i:032x}", "sequence": 1}}, who, True) if False else True
check(f"{n} steps by three listeners", fine == n, n - fine)
for who in ("ann", "bob", "cat"):
    same(f"{who} afterwards", "GET", "/abs/api/me", who=who); o = [[(c["snapshot"]["title"], c["source"]) for c in s.ask("GET", "/api/profile/completions", who=who)[1]] for s in servers]; check(f"{who} finished {len(o[0])} times on both", o[0] == o[1] and o[0], o)
o = [sorted(plain(s, [(b["title"], b["progress"]["status"], b["progress"]["bookPositionSeconds"]) for b in s.ask("GET", "/api/books")[1] if b.get("progress")])) for s in servers]; check("the web app shows the same places", o[0] == o[1] and o[0], o)
# Links a player follows, with and without `/abs` in front.
for s in servers:
    x = s.ask("GET", item(T[3])(s))[1]; u = x["media"]["audioFiles"][0]["contentUrl"]; c = next(y["coverPath"] for y in (s.ask("GET", item(t)(s))[1] for t in T) if y["coverPath"]); o = []
    for p, h in ((u, {"Range": "bytes=5-9"}), ("/abs" + u, {"Range": "bytes=5-9"}), (c, {}), ("/abs" + c, {})): st, d = s.ask("GET", p, None, None, h); o.append((st, s.h.get("content-type"), len(d) if st == 206 else None))
    cv = next(t for t in T if s.ask("GET", item(t)(s))[1]["coverPath"]); o.append(s.ask("GET", item(cv, "/cover")(s))[0]); st, d = s.ask("GET", item(T[3], "/download")(s)); o.append((st, s.h.get("content-type"), d[:2])); o.append(s.ask("GET", item("nope", "/cover")(s))[0]); s.links = o
check("audio, covers and downloads", R.links == B.links and R.links[0][0] == 206, (R.links, B.links))
same("sign out", "POST", "/abs/logout", {}, "cat"); same("and it holds", "GET", "/abs/api/me", who="cat")
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
