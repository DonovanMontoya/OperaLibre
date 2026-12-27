"""What both servers remember about the pictures inside books from one start to the next, and what a change of servers keeps.
Usage: python3 verify_pictures.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, hashlib, http.client, json, os, pathlib, shutil, socket, subprocess, sys, time
import mutagen.id3 as id3
rust, blood, work = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), pathlib.Path(sys.argv[3]); work.mkdir(parents=True); good = bad = 0; PW = "correct horse battery"
def check(what, ok, note=""):
    global good, bad
    good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", what, "" if ok else str(note)[:700], flush=True)
def ff(*a): subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, a)], check=True)
ff("-f", "lavfi", "-i", "sine=300:d=6", "-b:a", "8k", "-ar", "8000", work / "t.mp3"); tone = (work / "t.mp3").read_bytes(); lib = work / "library"
def picture(n, size=700): p = work / f"{n}.jpg"; ff("-f", "lavfi", "-i", f"testsrc2=s={size}x{size}:d=1,hue=h={n * 25}", "-frames:v", 1, p); return p.read_bytes()
def book(root, name, art=None, copy=False):
    d = root / name; d.mkdir(parents=True, exist_ok=True); p = d / "1.mp3"; p.write_bytes(tone); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=name)); t.add(id3.TPE1(encoding=3, text="Ann Lee"))
    if art: t.add(id3.APIC(encoding=0, mime="image/jpeg", type=3, desc="", data=art))
    t.save(p)
    if copy: (d / "front.jpg").write_bytes(art)
art = [picture(n) for n in range(6)] + [picture(6, 1900)]
for i, a in enumerate(art): book(lib, f"Book {i}", a, i % 2 == 0)
book(lib, "Same as 0", art[0]); book(lib, "Unreadable", b"\xff\xd8\xff" + bytes(900)); book(lib, "Plain")
class Server:
    def __init__(s, kind): s.exe = {"rust": rust, "blood": blood}[kind]; s.kind, s.home, s.tok, s.p = kind, work / kind, None, None; s.home.mkdir(); s.lib = s.home / "library"; s.data = s.home / "data"; shutil.copytree(lib, s.lib); atexit.register(s.stop); s.start(); s.tok = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        (s.home / "c").write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.data}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([s.exe], env={"PATH": "/none", "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.home / "c")}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                h = s.ask("GET", "/api/health")[1]
                if h["ready"] and not h["scanning"]: return
            except (OSError, KeyError, TypeError, ValueError, http.client.HTTPException): pass
            time.sleep(.05)
        sys.exit(f"{s.kind} did not start: {(s.home / 'log').read_text()[-600:]}")
    def stop(s):
        if s.p and s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def again(s): s.stop(); s.start()
    def ask(s, m, path, b=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request(m, path, None if b is None else json.dumps(b), {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {})}); x = c.getresponse(); d = x.read(); c.close(); return x.status, json.loads(d) if "json" in (x.getheader("content-type") or "") else d
    def rescan(s): return s.ask("POST", "/api/library/rescan")[1]
    def books(s): return {b["title"]: b for b in s.ask("GET", "/api/books")[1]}
    def made(s): return s.data / "covers" / "normalized.json"
    def known(s):
        for _ in range(40):  # Rust writes it after the scan is over.
            try: return json.loads(s.made().read_text())
            except (OSError, ValueError): time.sleep(.05)
        return {"pictures": {}}
    def shown(s):
        """Each cover's address and the bytes behind it."""
        return {t: (b["coverArtUrl"].split("?")[1], hashlib.sha1(s.ask("GET", b["coverArtUrl"])[1]).hexdigest()) for t, b in s.books().items() if b["coverArtUrl"]}
    def files(s): return {t: (s.data / "covers" / f"{b['id']}.cover").stat().st_mtime_ns for t, b in s.books().items() if b["coverArtUrl"]}
sha = lambda d: hashlib.sha256(d).hexdigest(); wanted = {**{sha(a): True for a in art}, sha(b"\xff\xd8\xff" + bytes(900)): False}; right = lambda shown: len(shown) == 8 and all(v == f"v={h}" for v, h in shown.values())
OWN = {"rust": 1, "blood": 1000001}
def whole(s): k = s.known(); return k.get("normalizer") == OWN[s.kind] and {p: m is not None for p, m in k["pictures"].items()} == wanted and all({"etag", "len"} <= set(m) and m["etag"][0] == m["etag"][-1] == '"' for m in k["pictures"].values() if m)
R, B = S = Server("rust"), Server("blood"); first = {}
for s in S: first[s] = (s.shown(), s.files()); check(f"{s.kind}: every cover is shown under its own tag, and every picture noted", right(first[s][0]) and whole(s), (first[s][0], s.known()))
extras = lambda s: {t: [c["fileName"] for c in b["companions"]] for t, b in s.books().items()}; check("a loose copy of the cover is no extra", extras(R) == extras(B) and not any(extras(B).values()), extras(B))
for s in S: s.again(); check(f"{s.kind}: a start makes none of them again", (s.shown(), s.files()) == first[s], (first[s], s.shown(), s.files()))
# Each goes on with what the other left. Their PNGs differ, and a loose copy is only known by the PNG made of it, so each makes its own covers again.
for s in S: s.stop()
R.data.rename(work / "tmp"); B.data.rename(R.data); (work / "tmp").rename(B.data); R.tok, B.tok = B.tok, R.tok
for s, o in ((R, B), (B, R)): s.start(); check(f"{s.kind}: after {o.kind} the covers are its own again, and copies are still no extras", s.shown() == first[s][0] and whole(s) and not any(extras(s).values()), (first[s][0], s.shown(), extras(s)))
# Whatever is wrong with the notes or the files, the covers are right.
text = B.made().read_text(); tags = lambda s: {t: v for t, (v, _) in s.shown().items()}
def other(**k): return json.dumps({**json.loads(text), **k})
for name, body in (("cut short", text[:len(text) // 2]), ("empty", ""), ("zeros", "\0" * 90), ("a list", "[]"), ("of another kind", other(normalizer=7)), ("without pictures", other(pictures={})), ("too long", " " * (17 << 20) + text), ("with other names", other(pictures={"x": None, "y": {"etag": "", "len": 0}}))):
    B.stop(); B.made().write_text(body); B.start(); check(f"notes {name}: covers and notes are right again", right(B.shown()) and whole(B), (B.shown(), B.known()))
B.stop(); B.made().unlink(); B.made().mkdir(); B.start(); check("a folder in place of the notes stops nothing", right(B.shown())); B.stop(); B.made().rmdir(); B.start()
B.stop(); wrong = json.loads(B.made().read_text() if B.made().exists() else text); wrong["pictures"] = {k: v and {"etag": '"' + "0" * 40 + '"', "len": 5} for k, v in wrong["pictures"].items()}; B.made().write_text(json.dumps(wrong)); B.start(); check("notes that are not true are put right", right(B.shown()) and whole(B) and not any(v and v["len"] == 5 for v in B.known()["pictures"].values()), B.known())
before = B.shown(); ids = {t: b["id"] for t, b in B.books().items()}; B.stop(); c = B.data / "covers"; (c / f"{ids['Book 1']}.cover").unlink(); q = c / f"{ids['Book 2']}.cover"; q.write_bytes(q.read_bytes()[:-9] + b"nonsense."); (c / f"{ids['Book 3']}.cover").write_bytes(b""); B.start(); check("missing, changed and empty cover files are made again", B.shown() == before, (before, B.shown()))
B.stop(); [os.utime(f, (1.7e9, 1.7e9)) for f in c.glob("*.cover")]; B.start(); moved = B.files(); check("covers copied with the data folder are looked at, not made again", B.shown() == before and set(moved.values()) == {1700000000 * 10**9}, moved)
notes = B.made().stat().st_mtime_ns; B.again(); check("and are known from then on", B.shown() == before and B.files() == moved and B.made().stat().st_mtime_ns == notes)
B.stop(); lying = json.loads(B.made().read_text()); lying["server"] = "0.0.1"; lying["pictures"][sha(art[4])] = None; B.made().write_text(json.dumps(lying)); B.start(); check("what another version could not read is tried again", B.shown() == before and whole(B), B.shown())
# Changes to the library.
for s in S: book(s.lib, "New one", picture(8)); s.rescan(); check(f"{s.kind}: a new book adds its picture and forgets none", len(s.known()["pictures"]) == len(wanted) + 1 and len(s.shown()) == 9, s.known())
for s in S:
    gone = s.books()["Book 5"]["id"]; old = s.shown()["Book 4"]; shutil.rmtree(s.lib / "Book 5"); time.sleep(1.1); book(s.lib, "Book 4", picture(9)); s.rescan(); now = s.shown(); check(f"{s.kind}: another picture in a file is another cover, and a removed book's cover goes", now["Book 4"] != old and "Book 5" not in now and not (s.data / "covers" / f"{gone}.cover").exists() and len(now) == 8, now)
    s.again(); k = s.known()["pictures"]; check(f"{s.kind}: after a start only pictures that are there are noted", sha(art[5]) not in k and sha(art[4]) not in k and len(k) == len(wanted), k)
[s.stop() for s in S]; print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
