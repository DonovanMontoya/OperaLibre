"""User management, covers and edited details: the same requests to the Rust and Blood servers.
Needs Pillow. Usage: python3 verify_admin.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, io, json, pathlib, random, re, socket, subprocess, sys, time
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]

import mutagen.flac, mutagen.id3 as id3, mutagen.mp4 as mp4
from PIL import Image, ImageChops, ImageStat

rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
if work.exists(): sys.exit(f"{work} already exists; name a new directory")
good = bad = 0
PW = "correct horse battery"
r = random.Random(31)


def check(name, ok, note=""):
    global good, bad
    good += bool(ok); bad += not ok
    print("ok  " if ok else "FAIL", name, "" if ok else note)


def picture(w, h, fmt="PNG", mode="RGB", turn=None):
    """A smooth, lopsided picture, so a wrong rotation or scale shows."""
    im = Image.new("RGB", (w, h))
    im.putdata([(255 * x // w, 255 * y // h, 90 if x * 3 < w and y * 3 < h else 200) for y in range(h) for x in range(w)])
    im = im.convert(mode)
    out, extra = io.BytesIO(), {}
    if turn: e = Image.Exif(); e[0x112] = turn; extra["exif"] = e
    if fmt == "JPEG": extra["quality"] = 92
    im.save(out, fmt, **extra)
    return out.getvalue()


lib = work / "library"
lib.mkdir(parents=True)
def tone(p, *a): subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=2", *a, str(p)], check=True)
for n in ("One.m4b", "Two.mp3", "Three.flac", "Plain.mp3", "Broken.mp3", "Turned.mp3"): tone(lib / n, *(["-f", "mp4", "-c:a", "aac"] if n.endswith("m4b") else []))
f = mp4.MP4(lib / "One.m4b"); f["covr"] = [mp4.MP4Cover(picture(300, 200), mp4.MP4Cover.FORMAT_PNG)]; f.save()
def tag(n, *pics):
    t = id3.ID3(); t.add(id3.TIT2(encoding=3, text=n)); t.add(id3.TPE1(encoding=3, text="Tagged Author"))
    for k, d in pics: t.add(id3.APIC(encoding=3, mime="image/jpeg", type=k, desc=str(k), data=d))
    t.save(lib / n)
tag("Two.mp3", (4, picture(50, 50)), (3, picture(2000, 1000, "JPEG")))
tag("Broken.mp3", (3, b"not a picture"))
tag("Turned.mp3", (3, picture(400, 300, "JPEG", turn=6)))
f = mutagen.flac.FLAC(lib / "Three.flac"); p = mutagen.flac.Picture(); p.type, p.mime, p.data = 3, "image/webp", picture(200, 260, "WEBP"); f.add_picture(p); f.save()


class Server:
    def __init__(self, kind):
        self.kind, self.home = kind, work / kind
        self.home.mkdir()
        self.lib = self.home / "library"
        subprocess.run(["cp", "-r", str(lib), str(self.lib)], check=True)
        self.tokens, self.names = {}, {}
        self.start()
        atexit.register(self.stop)

    def start(self):
        with socket.socket() as s: s.bind(("127.0.0.1", 0)); self.port = s.getsockname()[1]
        c = self.home / "server.config"
        c.write_text(f"port = {self.port}\nlibrary_root = {self.lib}\ndata_dir = {self.home / 'data'}\n")
        log = open(self.home / "log", "a")
        self.p = subprocess.Popen([rust if self.kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(self.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=self.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                if self.ask(None, "GET", "/api/health")[2]["ready"]: return
            except (OSError, KeyError): pass
            time.sleep(.05)
        sys.exit(f"{self.kind} did not start: " + (self.home / "log").read_text()[-600:])

    def ask(self, who, method, path, body=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        h = {"X-Forwarded-For": f"198.51.100.{r.randrange(1, 250)}" if path.endswith("login") else "127.0.0.1", **(headers or {})}
        if who: h["Authorization"] = f"Bearer {self.tokens[who]}"
        if body is not None and not isinstance(body, bytes): body = json.dumps(body); h.setdefault("Content-Type", "application/json")
        c.request(method, path, body, h)
        x = c.getresponse(); d = x.read(); c.close()
        try: d = json.loads(d)
        except ValueError: pass
        return x.status, {k.lower(): v for k, v in x.getheaders()}, d

    def stop(self):
        self.p.terminate()
        try: self.p.wait(10)
        except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()


servers = R, B = Server("rust"), Server("blood")


def plain(s, v, key=""):
    if isinstance(v, dict) and v.get("volumeGainSource") in ("auto", "default"): v = {**v, "volumeGain": 1, "volumeGainSource": "unmeasured"}  # Blood does not measure loudness yet
    if isinstance(v, dict): return {k: plain(s, x, k) for k, x in v.items() if k not in ("addedAt", "audioAnalysis")}
    if isinstance(v, list): return [plain(s, x, key) for x in v]
    if key in ("token", "mediaToken"): return "<token>"
    if key == "createdAt": return "<time>" if v else v
    if key == "id" and len(str(v)) == 16 and v not in s.names: return "<id>"
    if isinstance(v, str):
        for k, n in s.names.items(): v = v.replace(k, n)
        return re.sub(r"\?v=[0-9a-f]{40}", "?v=TAG", v)
    return v


def gap(a, b, at=""):
    """Where two answers differ, briefly."""
    if type(a) is type(b) and isinstance(a, dict): return [x for k in {**a, **b} for x in ([f"{at}.{k}: {'missing in blood' if k not in b else 'only in blood'} ({str(a.get(k, b.get(k)))[:60]})"] if (k in a) != (k in b) else gap(a[k], b[k], f"{at}.{k}"))]
    if type(a) is type(b) and isinstance(a, (list, tuple)) and len(a) == len(b): return [x for i, (y, z) in enumerate(zip(a, b)) for x in gap(y, z, f"{at}[{i}]")]
    return [] if a == b else [f"{at}: rust {str(a)[:160]!r} blood {str(b)[:160]!r}"]


def same(name, who, method, path, body=None, headers=None, quiet=False):
    out = []
    for s in servers:
        fill = lambda x: x(s) if callable(x) else x
        st, h, d = s.ask(who, method, fill(path), fill(body), headers)
        s.last = st, h, d
        out.append((st, plain(s, d) if st < 300 or st in (400, 401, 403, 404, 409) else None))
    ok = out[0] == out[1]
    if not quiet or not ok: check(f"{name} ({out[0][0]})", ok, "\n  " + "\n  ".join(gap(*out)[:4]))
    return ok


same("setup", None, "POST", "/api/auth/setup", {"username": "owner", "password": PW})
for s in servers: s.tokens["owner"] = s.last[2]["token"]; s.names[s.last[2]["user"]["id"]] = "@owner"
who = lambda n: lambda s: "/api/users/" + next((i for i, x in s.names.items() if x == "@" + n), n)
at = lambda n, leaf: lambda s: who(n)(s) + "/" + leaf


def add(by, name, **more):
    ok = same(f"{by} adds {name} {more or ''}", by, "POST", "/api/users", {"username": name, "password": PW, **more})
    if all(s.last[0] == 200 for s in servers):
        for s in servers: s.names[s.last[2]["id"]] = "@" + name
        for s in servers: s.tokens[name] = s.ask(None, "POST", "/api/auth/login", {"username": name, "password": PW})[2]["token"]
    return ok


add("owner", "admin", isAdmin=True)
add("owner", "admin2", isAdmin=True, canApproveLibationRequests=True, libationAccess="approval")
add("admin", "reader")
add("admin", "READER")
add("admin", "boss", isOwner=True)
add("admin", "sneak", libationAccess="direct")
add("admin", "odd", libationAccess="other")
add("admin", "typo", alowedBookIds=[])
add("reader", "friend")
same("a short password", "owner", "POST", "/api/users", {"username": "s", "password": "short"})
add("owner", "owner2", isOwner=True)
add("admin", "kept", allowedBookIds=[])
for n in ("owner", "admin", "reader"): same(f"list as {n}", n, "GET", "/api/users")

books = {s.kind: {b["title"]: b["id"] for b in s.ask("owner", "GET", "/api/books")[2]} for s in servers}
for s in servers:
    for t, i in books[s.kind].items(): s.names[i] = f"#{t}"
    for b in s.ask("owner", "GET", "/api/books")[2]:
        for t in b["tracks"]: s.names[t["id"]] = f"#{b['title']}/track"
check("same books", sorted(books["rust"]) == sorted(books["blood"]), str(books))
bid = lambda t: lambda s: books[s.kind][t]
T = sorted(books["rust"])

# Random management by everyone, on everyone.
people = ["owner", "owner2", "admin", "admin2", "reader", "kept"]
fine = steps = 0
for _ in range(160):
    by, on = r.choice(people), r.choice(people + ["nobody"])
    kind = r.choice(["role", "role", "book-access", "libation-access", "libation-approval", "sharing", "avatar", "password"])
    steps += 1
    if kind == "role": fine += same(f"{by} role {on}", by, "PUT", at(on, "role"), r.choice([{"isAdmin": True}, {"isAdmin": False}, {"isAdmin": False, "isOwner": True}, {"isAdmin": True, "isOwner": False}, {"isOwner": True}, {"isAdmin": True, "x": 1}]), quiet=True)
    elif kind == "book-access":
        some = r.choice([None, [], T[:2], T[:1] * 2, ["nope"]])
        fine += same(f"{by} access {on} {some}", by, "PUT", at(on, "book-access"), lambda s: {"allowedBookIds": some and [books[s.kind].get(t, t) for t in some]} if some != [] else {"allowedBookIds": []}, quiet=True)
    elif kind == "libation-access": fine += same(f"{by} libation {on}", by, "PUT", at(on, "libation-access"), {"libationAccess": r.choice(["direct", "approval", "x"])}, quiet=True)
    elif kind == "libation-approval": fine += same(f"{by} approval {on}", by, "PUT", at(on, "libation-approval"), {"canApproveLibationRequests": r.random() < .5}, quiet=True)
    elif kind == "sharing": fine += same(f"{by} sharing", by, "PUT", "/api/me/progress-sharing", r.choice([{"shareProgress": False}, {"shareProgress": True, "announceFinishes": False}, {"shareProgress": True, "notifyFinishes": False, "announceFinishes": True}, {}]), quiet=True)
    elif kind == "avatar": fine += same(f"{by} avatar", by, "PUT", "/api/me/avatar", r.choice([{"avatar": "red-fox"}, {"avatar": None}, {"avatar": "No Good"}, {"avatar": ""}, {}]), quiet=True)
    elif r.random() < .25: fine += same(f"{by} password {on}", by, "POST", at(on, "password"), r.choice([{"newPassword": PW}, {"currentPassword": PW, "newPassword": PW}, {"currentPassword": "wrong wrong wrong", "newPassword": PW}, {"newPassword": "x"}]), quiet=True)
    else: fine += same("list", "owner", "GET", "/api/users", quiet=True)
    # A reset signs people out; put them back so the story goes on.
    for n in people:
        for s in servers:
            if s.ask(n, "GET", "/api/auth/me")[0] == 401: s.tokens[n] = s.ask(None, "POST", "/api/auth/login", {"username": n, "password": PW})[2]["token"]
check(f"{steps} random changes by six people", fine == steps, f"{steps - fine} differ")
same("the list afterwards", "owner", "GET", "/api/users")
for n in people: same(f"books {n} sees", n, "GET", "/api/books")

# Whoever is an owner now hands the roles back.
for s in servers:
    chief = next(n for n in people if s.ask(n, "GET", "/api/auth/me")[2]["isOwner"])
    s.ask(chief, "PUT", who("owner")(s) + "/role", {"isAdmin": True, "isOwner": True})
for s in servers: s.ask("owner", "PUT", who("owner2")(s) + "/role", {"isAdmin": False, "isOwner": False}); s.ask("owner", "PUT", who("reader")(s) + "/role", {"isAdmin": False}); s.ask("owner", "PUT", who("admin")(s) + "/role", {"isAdmin": False, "isOwner": True}); s.ask("owner", "PUT", who("admin")(s) + "/role", {"isAdmin": True})
owners = [[u["username"] for u in s.ask("owner", "GET", "/api/users")[2] if u["isOwner"]] for s in servers]
same("the last owner cannot step down", "owner", "PUT", at("owner", "role"), {"isAdmin": True}) if owners[0] == ["owner"] else check("owners", owners[0] == owners[1], str(owners))
same("nor delete themselves", "owner", "DELETE", who("owner"))
same("a reader cannot delete", "reader", "DELETE", who("kept"))
same("someone is deleted", "owner", "DELETE", who("kept"))
same("their session is gone", "kept", "GET", "/api/auth/me")
same("deleting them again", "owner", "DELETE", who("kept"))

# Covers. The two encoders differ, so pictures are compared by eye: size and colour.
def image(s, path, h=None):
    st, hd, d = s.ask("owner", "GET", path, None, h)
    return st, hd, d


def alike(name, path, far=3.0):
    got = [image(s, path(s)) for s in servers]
    if got[0][0] != 200 or got[1][0] != 200: return check(name, got[0][0] == got[1][0] and got[0][2] == got[1][2], f"{got[0][0]} {got[1][0]} {str(got[1][2])[:200]}")
    a, b = (Image.open(io.BytesIO(g[2])).convert("RGB") for g in got)
    heads = [{k: g[1].get(k) for k in ("content-type", "cache-control")} for g in got]
    off = max(ImageStat.Stat(ImageChops.difference(a, b)).mean) if a.size == b.size else 999
    check(f"{name}: {a.size[0]}x{a.size[1]} {heads[0]['content-type']}, colours within {off:.1f}", off < far and heads[0] == heads[1] and all(g[1]["etag"] for g in got), f"{a.size} {b.size} {heads}")


cover = lambda t, q="": lambda s: f"/api/books/{bid(t)(s)}/cover{q}"
for t in T:
    alike(f"cover of {t}", cover(t))
    for q in ("?size=thumb", "?size=display", "?width=400", "?width=401"): alike(f"  {t} {q}", cover(t, q), 6.0)
links = [[b["coverArtUrl"] for b in s.ask("owner", "GET", "/api/books")[2]] for s in servers]
for s, l in zip(servers, links):
    u = next(x for x in l if x)
    st, h, d = image(s, u)
    check(f"{s.kind}: the listed link is kept for good and answers 304", "immutable" in h["cache-control"] and image(s, u, {"If-None-Match": h["etag"]})[0] == 304)


def form(data, name="file", file="x.png", extra=b""):
    head = f'--B0\r\nContent-Disposition: form-data; name="{name}"' + (f'; filename="{file}"' if file else "") + "\r\nContent-Type: image/png\r\n\r\n"
    return extra + head.encode() + data + b"\r\n--B0--\r\n"


H = {"Content-Type": "multipart/form-data; boundary=B0"}
second = b'--B0\r\nContent-Disposition: form-data; name="file"; filename="y"\r\n\r\nzz\r\n'
P = next(t for t in T if t.startswith("Plain"))
for name, by, body in (("as a reader", "reader", form(picture(9, 9))), ("not a picture", "owner", form(b"hello")), ("a GIF", "owner", form(picture(9, 9, "GIF"))), ("empty", "owner", form(b"")), ("two files", "owner", form(picture(9, 9), extra=second)), ("wrong field", "owner", form(picture(9, 9), name="other")), ("no file name", "owner", form(picture(9, 9), file=None))):
    same(f"upload {name}", by, "POST", cover(P), body, H)
P = next(t for t in T if t.startswith("Plain"))
for name, data in (("PNG", picture(500, 700)), ("large JPEG", picture(3000, 1500, "JPEG")), ("WebP", picture(320, 200, "WEBP")), ("grey PNG", picture(100, 160, mode="L")), ("see-through PNG", picture(100, 160, mode="RGBA"))) + tuple((f"JPEG turned {k}", picture(400, 240, "JPEG", turn=k)) for k in range(1, 9)):
    same(f"upload {name}", "owner", "POST", cover(P), form(data), H)
    alike(f"  {name}", cover(P)); alike(f"  {name} thumb", cover(P, "?size=thumb"), 6.0)
check("only the latest chosen cover is on disk", [len(list(s.lib.glob(".operalibre-cover-*"))) for s in servers] == [1, 1])
same("rescan keeps a chosen cover", "owner", "POST", "/api/library/rescan"); alike("  and shows it", cover(P))
same("remove it", "owner", "DELETE", cover(P)); alike("  gone", cover(P))
check("and its file", [len(list(s.lib.glob(".operalibre-cover-*"))) for s in servers] == [0, 0])
O = next(t for t in T if t.startswith("One"))
same("replace an embedded cover", "owner", "POST", cover(O), form(picture(80, 80)));
same("replace an embedded cover, typed", "owner", "POST", cover(O), form(picture(80, 80)), H); same("back to the embedded one", "owner", "DELETE", cover(O)); alike("  shown", cover(O))

E = lambda **k: {"title": "New", "genres": [], "author": "", "narrator": "", "description": "", "publishedDate": "", "publisher": "", "series": "", "seriesPosition": "", "asin": "", **k}
edit = lambda t: lambda s: f"/api/books/{bid(t)(s)}/metadata"
for name, by, body in (("as a reader", "reader", E()), ("without a title", "owner", E(title=" <b></b> ")), ("bad ASIN", "owner", E(asin="nope")), ("no genres field", "owner", {"title": "x"}), ("everything", "owner", E(title=" <i>Two</i>  Towers ", author="J. R. R.", narrator="Rob", description="a<br>b", genres=["Fantasy; Epic", "fantasy", ""], publishedDate="1954", publisher="A&U", series="LotR", seriesPosition="2", asin="b002v1of70", tags=[{"name": " Loved "}, {"name": "loved"}, {"name": "Shelf", "position": " 3 "}]))):
    same(f"edit {name}", by, "PUT", edit(T[-1]), body)
same("edit again, tags left alone", "owner", "PUT", edit(T[-1]), E(title="Third", author="X"))
same("clear the tags", "owner", "PUT", edit(T[-1]), E(title="Third", author="X", tags=[]))
same("rescan keeps edits", "owner", "POST", "/api/library/rescan")

# The same catalogue for third-party readers, now that titles, tags and covers have been edited.
def feed(name, who, path, h=None):
    out = []
    for s in servers:
        st, hd, d = s.ask(who, "GET", path, None, h); t = d.decode() if isinstance(d, bytes) else str(d)
        for k, n in s.names.items(): t = t.replace(k, n)
        out.append((st, hd.get("content-type"), hd.get("cache-control"), re.sub(r"token=[\w-]+", "token=T", re.sub(r"\d{4}-\d\d-\d\dT[\d:]+Z", "NOW", t)).split("\n"))); s.feed = d
    check(f"{name} ({out[0][0]}, {len(out[0][3])} lines)", out[0] == out[1], "\n  " + "\n  ".join(gap(*out)[:4]))
same("edit with awkward text", "owner", "PUT", edit(T[0]), E(title="A & B \"q\" 'x' <", author="<&>", description="line\nnext & more", genres=["R&B"], tags=[{"name": "x\"y"}]))
for n in ("owner", "reader"): feed(f"OPDS root for {n}", n, "/api/opds"); feed(f"OPDS books for {n}", n, "/api/opds/books")
for s in servers: u = re.search(rb'href="(/api/opds/books[^"]+)"', s.ask("owner", "GET", "/api/opds")[2])[1].decode(); check(f"{s.kind}: a reader app follows the link without a header", s.ask(None, "GET", u)[0] == 200)
for p in ("/api/alignment/status", "/api/experimental-features/book-gifts", "/api/experimental-features/chapter-notes", "/api/jobs?kind=upload", "/api/jobs/none"):  # Rust also lists its own Libation sync, which Blood lacks
    same(f"{p} as owner", "owner", "GET", p); same(f"{p} as a reader", "reader", "GET", p)

# Each server continues from the other's data.
for s in servers: s.stop()
(R.home / "data").rename(work / "tmp"); (B.home / "data").rename(R.home / "data"); (work / "tmp").rename(B.home / "data")
R.tokens, B.tokens = B.tokens, R.tokens; R.names, B.names = B.names, R.names; books["rust"], books["blood"] = books["blood"], books["rust"]
for s in servers: s.start()
same("people, with each other's data", "owner", "GET", "/api/users")
same("books, with each other's data", "owner", "GET", "/api/books")
print(f"\n{good} ok, {bad} failed")
sys.exit(bad > 0)
