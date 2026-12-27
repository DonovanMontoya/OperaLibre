"""Loudness, clip export and compact streams, compared with the Rust server. Needs ffmpeg.
Usage: python3 verify_audio.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, json, os, pathlib, random, re, shutil, signal, socket, sqlite3, struct, subprocess, sys, time
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(12); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def ff(*a): subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, a)], check=True)
lib = work / "library"; NOISE = "anoisesrc=d={}:c=pink:r=22050:a={}:seed=3"
def book(name, *tracks):
    d = lib / name; d.mkdir(parents=True)
    for i, (sec, amp, ext, extra) in enumerate(tracks): ff("-f", "lavfi", "-i", NOISE.format(sec, amp), *extra, "-metadata", f"album={name}", "-metadata", f"title=Part {i + 1}", "-metadata", "artist=Ann Lee", d / f"{name}.{i + 1}.{ext}")
M4 = ["-c:a", "aac", "-b:a", "48k", "-movflags", "+faststart"]; left = ["-af", "pan=stereo|c0=c0|c1=0.3*c0"]; only = ["-af", "pan=stereo|c0=0*c0|c1=c0"]; both = ["-ac", "2"]
book("Even", (90, .5, "mp3", [])); book("Quiet", (400, .02, "mp3", [])); book("Uneven", (70, .5, "mp3", []), (80, .05, "mp3", []), (20, .01, "mp3", [])); book("Leaning", (50, .3, "mp3", left)); book("One side", (50, .3, "flac", only)); book("Loud", (45, 1, "wav", ["-af", "volume=18dB,alimiter=limit=1"]))
book("Silent", (40, 0, "mp3", [])); book("Many", *[(8, r.uniform(.05, .6), "mp3", both) for _ in range(27)]); book("Index first", (200, .1, "m4b", M4)); book("Index last", (100, .4, "m4b", ["-c:a", "aac", "-b:a", "48k"])); book("Opus", (45, .2, "opus", ["-c:a", "libopus"]))
# Two MP3s in which a place far in cannot be found from a header: one has none, and one counts its frames but not its bytes, which sends ffmpeg's quick search past the end.
book("No header", (300, .2, "mp3", ["-q:a", "5", "-write_xing", "0"])); book("Half a header", (300, .3, "mp3", ["-b:a", "64k"])); p = lib / "Half a header" / "Half a header.1.mp3"; x = p.read_bytes(); i = x.index(b"Info"); p.write_bytes(x[:i + 4] + b"\0\0\0\1" + x[i + 8:])
(lib / "Broken").mkdir(); (lib / "Broken" / "Broken.mp3").write_bytes(r.randbytes(9000)); ff("-f", "lavfi", "-i", "color=red:s=300x300:d=1", "-frames:v", 1, work / "c.jpg")
d = lib / "Pictured"; d.mkdir(); ff("-i", lib / "Index first" / "Index first.1.m4b", "-i", work / "c.jpg", "-map", 0, "-map", 1, "-c", "copy", "-disposition:v", "attached_pic", "-movflags", "+faststart", "-metadata", "album=Pictured", d / "Pictured.m4a")
# Copies of that file with single boxes changed, so refusals are compared too.
src = (d / "Pictured.m4a").read_bytes(); odd = {}
def at(k): return src.index(k)
for k, cut in {"Box renamed uuid": lambda b: b.replace(b"dinf", b"uuid", 1), "Box renamed mvex": lambda b: b.replace(b"smhd", b"mvex", 1), "Offset outside": lambda b: b[:at(b"stco") + 12] + struct.pack(">I", 5) + b[at(b"stco") + 16:], "Size flags": lambda b: b[:at(b"stsz") + 5] + b"\1" + b[at(b"stsz") + 6:], "Big packet": lambda b: b[:at(b"stsz") + 16] + struct.pack(">I", 70000) + b[at(b"stsz") + 20:], "Extra bytes": lambda b: b + b"xyz", "Free at the end": lambda b: b + struct.pack(">I", 16) + b"free" + bytes(8), "Second mdat": lambda b: b + struct.pack(">I", 16) + b"mdat" + bytes(8), "Open mdat": lambda b: b[:b.rindex(b"mdat") - 4] + bytes(4) + b[b.rindex(b"mdat"):]}.items():
    p = lib / k; p.mkdir(); (p / f"{k}.m4b").write_bytes(cut(src))
class Server:
    def __init__(s, kind, path=MEDIA, tag=""): s.kind, s.home, s.path = kind, work / (kind + tag), path; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); atexit.register(s.stop); s.start(); d = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]; s.tok = d["token"]; s.load()
    def load(s): s.books = {b["tracks"][0]["fileName"].split(".")[0]: b for b in s.ask("GET", "/api/books")[1]}
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); s.log = open(s.home / "log", "a"); s.tok = getattr(s, "tok", None)
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": s.path, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.h = {k.lower(): v for k, v in x.getheaders()}
        return x.status, json.loads(d) if d and "json" in s.h.get("content-type", "") else d
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def rows(s): db = sqlite3.connect(next((s.home / "data").glob("*.db"))); o = {i: v for i, *v in db.execute("SELECT book_id, fingerprint, analyzer_version, sampled_seconds, integrated_lufs, true_peak_dbtp, track_spread_lu, channel_balance_db FROM audio_analysis")}; db.close(); return {t: o.get(b["id"]) for t, b in s.books.items()}
    def measured(s):
        for _ in range(1200):
            if all(s.rows().values()): return True
            time.sleep(.1)
R, B = servers = Server("rust"), Server("blood"); T = list(R.books); check("same library", sorted(T) == sorted(B.books) and len(T) > 18, (T, list(B.books)))
ok = [s.measured() for s in servers]; check("every book is measured", all(ok), [[t for t, v in s.rows().items() if not v] for s in servers])
near = lambda a, b: a == b or (isinstance(a, (int, float)) and isinstance(b, (int, float)) and abs(a - b) < 1e-6)
a, b = R.rows(), B.rows()
# Rust reads no length from a file with stray bytes at its end, so it samples only the start.
# What ffmpeg makes of the peak and balance of "Offset outside", which decodes to rubbish, changes from one run to the next.
sure = lambda t: 4 if t == "Offset outside" else None
for t in [t for t in T if t != "Extra bytes"]: check(f"{t}: the same measurements {[x if x is None else round(x, 1) for x in b[t][2:sure(t)]] if b[t] else None}", a[t] and b[t] and all(map(near, a[t][:sure(t)], b[t][:sure(t)])), (a[t], b[t]))
for s in servers: s.load()
view = lambda s, t, k=("volumeGain", "volumeGainSource", "autoVolume", "audioAnalysis"): {q: s.books[t].get(q) for q in k}
def same_view(x, y): g = lambda v: json.loads(json.dumps(v), parse_float=lambda n: round(float(n), 6)); return g(x) == g(y)
for t in [t for t in T if t != "Extra bytes" and not sure(t)]: check(f"{t}: shown the same {view(B, t)['volumeGainSource']}", same_view(view(R, t), view(B, t)), (view(R, t), view(B, t)))
flags = {f for t in T for f in (view(R, t)["audioAnalysis"] or {}).get("flags", [])}; check("every kind of flag is seen", flags == {"quiet", "inconsistent", "lopsided"}, flags)
for m, p, body in (("PUT", "auto-volume", {"enabled": False}), ("PUT", "volume", {"volumeGain": 2.5}), ("PUT", "auto-volume", {"enabled": True})):
    o = [s.ask(m, f"/api/books/{s.books['Quiet']['id']}/{p}", body) for s in servers]; k = ("volumeGain", "volumeGainSource", "autoVolume", "audioAnalysis"); check(f"{p} {body} ({o[0][0]})", o[0][0] == o[1][0] and same_view(*[{q: x[1].get(q) for q in k} for x in o]), [str({q: x[1].get(q) for q in k}) for x in o])
b4 = B.rows(); B.stop(); B.start(); time.sleep(1.5); B.load(); check("measurements last through a restart", B.rows() == b4 and view(B, "Leaning")["audioAnalysis"])
for s in servers: ff("-f", "lavfi", "-i", NOISE.format(60, .03), "-metadata", "album=Even", s.lib / "Even" / "Even.1.mp3"); shutil.rmtree(s.lib / "Loud"); s.ask("POST", "/api/library/rescan"); s.load()
for s in servers: s.old = (a if s is R else b)["Even"][0]
for _ in range(300):
    if all(s.rows()["Even"] and s.rows()["Even"][0] != s.old for s in servers): break
    time.sleep(.1)
o = [s.rows()["Even"] for s in servers]; check("changed audio is measured again", o[0][0] != R.old and all(map(near, *o)), o); time.sleep(.5)
o = [sqlite3.connect(next((s.home / "data").glob("*.db"))).execute("SELECT count(*) FROM audio_analysis").fetchone()[0] for s in servers]; check("a removed book's row goes", o[0] == o[1] == len(R.books), (o, len(R.books)))

# Clips.
def probe(d, s): p = work / f"{s.kind}.m4a"; p.write_bytes(d); j = json.loads(subprocess.run(["ffprobe", "-v", "error", "-of", "json", "-show_format", "-show_streams", "-show_chapters", str(p)], capture_output=True, check=True).stdout); return (j["format"]["duration"], j["format"].get("tags"), [(x["codec_name"], x["sample_rate"], x["channels"], x["nb_frames"]) for x in j["streams"]], len(j["chapters"]), subprocess.run(["ffmpeg", "-v", "error", "-i", str(p), "-f", "md5", "-"], capture_output=True).stdout)
for i, (t, x, y, title) in enumerate([("Uneven", 60, 85, None), ("Uneven", 10.5, 12, "Bést \"bit\""), ("Many", 5, 60.25, "x" * 190), ("Index last", 0, 100, None), ("One side", 30, 45, "a/b: c"), ("Opus", 1, 20, None), ("Quiet", 390, 400, ".."), ("Broken", 0, 5, None), ("Even", 59, 70, None)]):
    o = []
    for s in servers:
        bid = s.books[t]["id"]; st, c = s.ask("POST", f"/api/books/{bid}/clips", {"id": f"{i:032x}", "startSeconds": x, "endSeconds": y, **({"title": title} if title else {})})
        if st != 200: o.append((st, c)); continue
        st, d = s.ask("GET", f"/api/books/{bid}/clips/{c['id']}/audio"); o.append((st, probe(d, s) if st == 200 else d, *(s.h.get(q) for q in ("content-type", "content-disposition", "cache-control"))))
    check(f"clip of {t} {x}-{y} ({o[0][0]})", o[0] == o[1], o)
for n, p in (("no such clip", lambda s: f"/api/books/{s.books['Even']['id']}/clips/nope/audio"), ("another book's clip", lambda s: f"/api/books/{s.books['Even']['id']}/clips/{0:032x}/audio"), ("no such book", lambda s: f"/api/books/nope/clips/{0:032x}/audio"), ("the list says so", lambda s: f"/api/books/{s.books['Quiet']['id']}/clips")):
    o = [s.ask("GET", p(s)) for s in servers]; o = [(st, d if st != 200 else d["canExportAudio"]) for st, d in o]; check(f"{n} {o[0]}", o[0] == o[1], o)
check("no clip is left on disk", not list((B.home / "data").rglob("*.m4a")), list((B.home / "data").rglob("*.m4a")))

# Compact streams.
TAGLESS = lambda h: {k: h.get(k) for k in ("content-type", "content-length", "content-range", "accept-ranges", "cache-control")}
for t in [t for t in T if any(x["fileName"].endswith(("m4b", "m4a")) for x in R.books.get(t, {}).get("tracks", []))]:
    url = lambda s, q: f"/api/books/{s.books[t]['id']}/tracks/{s.books[t]['tracks'][0]['id']}/stream{q}"; o = [s.ask("GET", url(s, "?compact=1")) + (TAGLESS(s.h),) for s in servers]; full = B.ask("GET", url(B, ""))[1]; saved = len(full) - len(o[1][1])
    check(f"{t}: the same compact stream, {saved} bytes saved", o[0] == o[1], [(x[0], len(x[1]), x[2]) for x in o]); n = len(o[0][1]); fine = 0; tries = [(0, 0), (0, 99), (n - 5, n + 9), (n, n + 1)] + [(q := r.randrange(n), q + r.choice([0, 7, 5000, 90000])) for _ in range(40)]
    for x, y in tries: h = {"Range": f"bytes={x}-{y}"}; z = [s.ask("GET", url(s, "?compact=1"), h=h) + (TAGLESS(s.h),) for s in servers]; fine += z[0] == z[1] and (x >= n or z[1][1] == o[0][1][x:y + 1])
    B.ask("GET", url(B, "?compact=1"), h={"Range": "bytes=5-9"}); tag = B.h.get("etag"); z = B.ask("GET", url(B, "?compact=1"), h={"Range": "bytes=5-9", "If-Range": tag}); w = B.ask("GET", url(B, ""), h={"Range": "bytes=5-9", "If-Range": tag}); head = B.ask("HEAD", url(B, "?compact=1"))
    check(f"{t}: {len(tries)} ranges, resuming and HEAD", fine == len(tries) and z[0] == 206 and w[0] == (206 if not saved else 200) and head == (200, b"") and B.h["content-length"] == str(n), (fine, z[0], w[0], head))
    if saved and t != "Big packet": (work / "small.m4a").write_bytes(o[1][1]); s5 = [subprocess.run(["ffmpeg", "-v", "error", "-i", str(p), "-map", "0:a", "-f", "md5", "-"], capture_output=True).stdout for p in (work / "small.m4a", next((B.lib / t).iterdir()))]; check(f"{t}: decodes to the same sound", s5[0] == s5[1] and s5[0], s5)
o = [B.ask("GET", f"/api/books/{B.books['Quiet']['id']}/tracks/{B.books['Quiet']['tracks'][0]['id']}/stream{q}")[1] for q in ("", "?compact=1", "?x=compact=1")]; check("an MP3 is left alone", o[0] == o[1] == o[2])

# Without ffmpeg.
(work / "none").mkdir(); (work / "slow").mkdir(); L = [Server(k, str(work / "none"), "-bare") for k in ("rust", "blood")]; time.sleep(1.5); o = []
for s in L: bid = s.books["Even"]["id"]; s.ask("POST", f"/api/books/{bid}/clips", {"id": "a" * 32, "startSeconds": 1, "endSeconds": 5}); o.append((s.ask("GET", f"/api/books/{bid}/clips")[1]["canExportAudio"], s.ask("GET", f"/api/books/{bid}/clips/{'a' * 32}/audio"), any(s.rows().values()), view(s, "Quiet")))
check("without ffmpeg there is neither", o[0] == o[1] and o[1][0] is False, o); [s.stop() for s in L]
# A stuck ffmpeg holds up nothing else, and goes with the server's own limits.
(work / "slow" / "ffmpeg").write_text("#!/bin/sh\nexec sleep 7\n"); (work / "slow" / "ffmpeg").chmod(0o755); (work / "slow" / "sleep").symlink_to(shutil.which("sleep")); S = Server("blood", str(work / "slow"), "-slow"); t0 = time.time(); S.ask("GET", "/api/books"); check("a stuck ffmpeg does not slow requests", time.time() - t0 < 1)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
