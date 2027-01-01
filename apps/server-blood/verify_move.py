"""Moving the library to another folder, live and from the command line, and the owner's numbers, on both servers.
Usage: python3 verify_move.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, hashlib, http.client, json, os, pathlib, random, shutil, socket, subprocess, sys, threading, time
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); r = random.Random(3); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1500], flush=True)
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=6", "-b:a", "8k", "-ar", "8000", str(work / "t.mp3")], check=True); tone = (work / "t.mp3").read_bytes(); lib = work / "library"
for i in range(30):
    d = lib / f"Áuthor {i % 7}" / f"Book {i:02}"; d.mkdir(parents=True); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"Book {i:02}")); (d / "a.mp3").write_bytes(tone + os.urandom(r.choice([0, 5000, 3000000]))); t.save(d / "a.mp3"); (d / "notes.txt").write_text("x" * i); os.utime(d / "a.mp3", (10**9 + i, 10**9 + i)); (d / "a.mp3").chmod(r.choice([0o644, 0o600, 0o664]))
(lib / "empty" / "deep").mkdir(parents=True); (lib / "empty").chmod(0o750); (lib / "zero.bin").write_bytes(b""); big = lib / "Book 00 big"; big.mkdir(); f = open(big / "big.mp3", "wb"); f.write(tone); one = os.urandom(1 << 20); [f.write(one) for _ in range(500)]; f.close(); (work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
class Server:
    def __init__(s, kind): s.kind, s.home, s.exe = kind, work / kind, rust if kind == "rust" else blood; s.home.mkdir(); s.lib = s.home / "library"; subprocess.run(["cp", "-a", str(lib), str(s.lib)], check=True); s.tok = None; s.c = s.home / "conf" / "server.config"; s.c.parent.mkdir(); s.extra = "# mine\r\nmax-upload-gib = 3\r\n"; atexit.register(s.stop); s.start(True); s.tok = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]
    def env(s): return {"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.c)}
    def start(s, new=False):
        if new:
            with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
            s.c.write_bytes(f"{s.extra}port = {s.port}\r\nAudiobook-Library = {s.lib}\r\ndata_dir = {s.home / 'data'}\r\nlibation_auto_refresh_hours = 0".encode()); s.c.chmod(0o640)
        log = open(s.home / "log", "a"); s.p = subprocess.Popen([s.exe], env=s.env(), cwd=s.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, key=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {key or s.tok}"} if key or s.tok else {})}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf-8", "replace")
    def plain(s, v): return json.loads(own_form(json.dumps(v)).replace(json.dumps(str(s.home))[1:-1], "HOME").replace(s.kind, "KIND"))
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
# On Windows Rust shows a folder in the long form, \\?\D:\Books, which nobody types; Blood the way people write it.
WINDOWS = os.environ.get("BLOOD_ON") == "windows"
def own_form(text): return text.replace("\\\\\\\\?\\\\", "") if WINDOWS else text
servers = R, B = Server("rust"), Server("blood"); M = "/api/library/migration"
def same(name, m, p, b=None, key=None, cut=False):
    o = [s.plain(s.ask(m, p, b(s) if callable(b) else b, key(s) if key else None)) for s in servers]
    if o[0][0] == 422: o = [[x[0]] for x in o]
    if WINDOWS and name in ("around the settings", "no parent", "a link in it", "a line break"): o = [[x[0]] for x in o]  # Refused in other words.
    if cut: o = [json.loads(json.dumps(x).split(" at path")[0].split('"}')[0] + '"}]') for x in o]
    check(f"{name} ({o[1][0]})", o[0] == o[1], o); return o
def digest(f):
    with open(f, "rb") as x: return hashlib.file_digest(x, "sha1").hexdigest()
def tree(p): return {str(f.relative_to(p)): (f.stat().st_mode & 0o777, None if f.is_dir() else (f.stat().st_mtime_ns, digest(f))) for f in sorted(p.rglob("*"))}
def numbers(s): x = s.ask("GET", "/api/metrics"); d = dict(x[1]); return x[0], sorted(d), {k: v for k, v in d.items() if k not in ("databaseBytes", "coversBytes", "libraryRoot")}, d["databaseBytes"] > 10000, d["libraryRoot"] == str(s.lib)
x = [numbers(s) for s in servers]; check("the owner's numbers", x[0] == x[1], x)
for s in servers: s.ask("POST", "/api/users", {"username": "kid", "password": PW}); s.key = s.ask("POST", "/api/auth/login", {"username": "kid", "password": PW})[1]["token"]; b = next(b for b in s.ask("GET", "/api/books")[1] if b["trackCount"]); s.ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][0]["id"], "positionSeconds": 1})
x = [numbers(s) for s in servers]; check("and with someone listening", x[0] == x[1] and x[1][2]["listeningNow"] == 1 and x[1][2]["users"] == 2, x)
for m, p in (("GET", "/api/metrics"), ("GET", M), ("POST", M), ("POST", M + "/validate")): same(f"a listener: {m} {p}", m, p, {"destination": "/x"} if m == "POST" else None, lambda s: s.key)
same("nothing moving", "GET", M)
for s in servers:
    (s.home / "file").write_text(""); (s.home / "link").symlink_to(s.home); (s.home / "full").mkdir(); (s.home / "full" / "stranger.txt").write_text("x"); (s.home / "links").mkdir(); (s.home / "links" / "l").symlink_to("/etc/passwd"); (s.home / "shut").mkdir(); (s.home / "shut").chmod(0o555)
for n, d in (("relative", "x/y"), ("empty", ""), ("inside itself", "library/sub"), ("itself", "library"), ("around it", "."), ("in the data folder", "data/x"), ("the data folder", "data"), ("around the settings", "conf"), ("a file", "file"), ("a link", "link"), ("no parent", "a/b/c"), ("not empty", "full"), ("a link in it", "links"), ("up", "full/.."), ("shut", "shut/x"), ("a line break", "new\nline"), ("spaces at the end", "new "), ("fine", "new"), ("fine, with a slash", "new/")): same(f"{n}", "POST", M + "/validate", lambda s: {"destination": d if n in ("relative", "empty") else str(s.home) + ("/" + d if d != "." else "")}, cut=n == "shut")
# Where letters of any case are the same, so are these folders. Moving the library onto itself would end in deleting it.
if (B.home / "LIBRARY").exists():
    for d in ("LIBRARY", "LIBRARY/sub", "DATA", "DATA/x"): got = [s.ask("POST", M + "/validate", {"destination": str(s.home / d)})[0] for s in servers]; check(f"{d} is seen for what it is", got == [400, 400], got)
same("no destination", "POST", M + "/validate", {}); same("not confirmed", "POST", M, lambda s: {"destination": str(s.home / "new")}); same("a bad place", "POST", M, lambda s: {"destination": str(s.home / "full"), "confirmed": True})
# A move, with the server in use.
before = {s.kind: tree(s.lib) for s in servers}; odd = {}
def use(s, out, stop):
    """Keeps asking and streaming; notes what goes wrong."""
    ids, n = s.known, 0
    while not stop.is_set():
        b, t = r.choice(ids); q = r.choice(["/api/books", f"/api/books/{b}", f"/api/books/{b}/tracks/{t}/stream", "/api/health"])
        try: st = s.ask("GET", q)[0]; n += 1; (out.append((q, st)) if st not in (200, 429) else None)
        except Exception as e: out.append((q, repr(e)))
    out.append(n)
def slow(s, out):
    """One long download that is under way the whole time."""
    b = s.big; c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request("GET", f"/api/books/{b['id']}/tracks/{b['tracks'][0]['id']}/stream", headers={"Authorization": f"Bearer {s.tok}"}); x = c.getresponse(); n = 0
    try:
        while d := x.read(1 << 20): n += len(d); time.sleep(.01)
    except Exception as e: out.append(repr(e))
    out.append(n)
for s in servers:
    s.known = [(b["id"], b["tracks"][0]["id"]) for b in s.ask("GET", "/api/books")[1] if b["tracks"][0]["fileName"] != "big.mp3"]; s.big = next(b for b in s.ask("GET", "/api/books")[1] if b["tracks"][0]["fileName"] == "big.mp3"); s.odd, s.slow, stop = [], [], threading.Event(); T = [threading.Thread(target=use, args=(s, s.odd, stop)) for _ in range(4)] + [threading.Thread(target=slow, args=(s, s.slow))]; [t.start() for t in T]; time.sleep(.5); t0 = time.time(); st, d = s.ask("POST", M, {"destination": str(s.home / "new"), "confirmed": True}); s.first = st, s.plain(d); s.again = s.ask("POST", M, {"destination": str(s.home / "other"), "confirmed": True})[0]; s.up = s.ask("POST", "/api/admin/backup", {})[0] if s is R else s.ask("POST", "/api/admin/backup", {})[0]; seen = []
    while time.time() - t0 < 90:
        q = s.ask("GET", M)[1]; seen.append(q)
        if q["state"] in ("complete", "failed"): break
        time.sleep(.02)
    s.took = time.time() - t0; s.last = s.plain(q); s.steps = [q.get("completedBytes", 0) for q in seen if q["state"] == "moving"]; s.total = max([q.get("totalBytes", 0) for q in seen] or [0]); time.sleep(1.5); stop.set(); [t.join() for t in T]
check("a move starts and says so", R.first == B.first and R.first[0] == 202 and R.again == B.again == 409, (R.first, B.first, R.again, B.again)); check("it ends well", R.last == B.last and B.last["state"] == "complete", (R.last, B.last)); print(f"      seconds: rust {R.took:.2f}, blood {B.took:.2f}; requests meanwhile {R.odd[-1:]}, {B.odd[-1:]}")
check("progress only grows, to all of it", B.steps == sorted(B.steps) and B.total == R.total > 0, (B.steps[-3:], B.total, R.total)); check("nobody noticed", len(B.odd) == 4 and all(isinstance(x, int) for x in B.odd), B.odd[:6]); check("a long download went on", B.slow == R.slow and B.slow[0] > 500 << 20, (R.slow, B.slow))
for s in servers: s.now = tree(s.home / "new"); s.text = s.c.read_bytes().decode().replace("\\\\?\\", "").replace(str(s.home), "HOME").replace(str(s.port), "PORT"); s.mode = s.c.stat().st_mode & 0o777
check("the copy is the same in everything", B.now == before["blood"] and R.now == before["rust"], [k for k in B.now if B.now[k] != before["blood"].get(k)][:5]); check("the old folder is untouched", tree(B.lib) == before["blood"]); check("the settings point there and are otherwise as they were", R.text == B.text and R.mode == B.mode == (0o666 if os.name == "nt" else 0o640) and f"library_root = HOME{os.sep}new" in B.text, (R.text, B.text, B.mode))
for s in servers: s.lib.rename(s.home / "old")
for s in servers: s.paths = [(b["title"], s.ask("GET", f"/api/books/{b['id']}/tracks/{b['tracks'][0]['id']}/stream")[0]) for b in s.ask("GET", "/api/books")[1]]; s.kept = s.ask("GET", M)[1]
check("books play from the new place", sorted(R.paths) == sorted(B.paths) and all(x[1] == 200 for x in B.paths), B.paths[:3]); check("and it says where that is", R.plain(R.kept) == B.plain(B.kept), (R.kept, B.kept)); x = [s.ask("POST", "/api/library/rescan")[0] for s in servers]; check("a scan there works", x == [200, 200], x)
ids = {b["id"] for b in B.ask("GET", "/api/books")[1]}
for s in servers: s.stop(); s.start()
check("the books are the same after a restart", {b["id"] for b in B.ask("GET", "/api/books")[1]} == ids and B.ask("GET", M)[1]["libraryRoot"] == str(B.home / "new"))
# A copy that was cut short goes on; one that differs is refused.
for s in servers:
    p = s.home / "partly"; subprocess.run(["cp", "-a", str(s.home / "new"), str(p)], check=True); (p / "Book 00 big" / "big.mp3").unlink(); shutil.rmtree(p / "Áuthor 3"); (p / "Áuthor 2" / "Book 02" / "notes.txt").write_text("yx"); s.wrong = s.ask("POST", M, {"destination": str(p), "confirmed": True})[0]; t0 = time.time()
    while time.time() - t0 < 60 and s.ask("GET", M)[1]["state"] == "moving": time.sleep(.05)
    s.end = s.plain(s.ask("GET", M)[1]); (p / "Áuthor 2" / "Book 02" / "notes.txt").write_text("xx"); s.more = s.ask("POST", M, {"destination": str(p), "confirmed": True})[0]; t0 = time.time()
    while time.time() - t0 < 60 and s.ask("GET", M)[1]["state"] == "moving": time.sleep(.05)
    s.end2 = s.plain(s.ask("GET", M)[1])
check("a copy with something else in it is refused", R.end == B.end and B.end["state"] == "failed", (R.end, B.end)); check("a copy cut short goes on", R.end2 == B.end2 and B.end2["state"] == "complete", (R.end2, B.end2)); check("and what was wrong before is not kept as an error", B.ask("GET", "/api/books")[0] == 200)
# From the command line, with the server stopped and not.
def cli(s, *a): p = subprocess.run([s.exe, "--migrate-library", *a], env=s.env(), cwd=s.home, capture_output=True, text=True, timeout=120); return p.returncode, p.stderr
x = [cli(s, str(s.home / "third")) for s in servers]; check("not while the server runs", all(c == 1 and "Stop OperaLibre" in e for c, e in x), x)
for s in servers: s.stop()
stranger = B.home / "unrelated" / ".operalibre-move-part"
stranger.parent.mkdir(); stranger.write_bytes(b"keep this file")
code, words = cli(B, str(stranger.parent))
check("a pre-existing temporary name does not belong to the offline mover", code == 1 and "Unexpected entry" in words and stranger.read_bytes() == b"keep this file", (code, words))
x = [cli(s) for s in servers]; check("it needs a folder", all(c == 1 and "Usage" in e for c, e in x), x); x = [cli(s, "third") for s in servers]; check("then it moves", all(c == 0 for c, e in x), x); check("all of it", tree(B.home / "third") == tree(B.home / "partly"))
for s in servers: s.start()
check("and the server starts there", B.ask("GET", M)[1]["libraryRoot"] == str(B.home / "third") and len(B.ask("GET", "/api/books")[1]) == len(R.ask("GET", "/api/books")[1]))
check("no traps", "trap" not in (B.home / "log").read_text(), (B.home / "log").read_text()[-900:]); print(f"{good} ok, {bad} failed"); sys.exit(bool(bad))
