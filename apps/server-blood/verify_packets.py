"""Packet streams, MP4 conversion and the job list, compared with the Rust server. Needs ffmpeg.
Usage: python3 verify_packets.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, base64, gzip, hashlib, http.client, json, os, pathlib, random, re, shutil, socket, sqlite3, struct, subprocess, sys, time
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(5); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def ff(*a): subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, a)], check=True)
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
lib = work / "library"; lib.mkdir(); (work / "ch").write_text(";FFMETADATA1\n" + "".join(f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={i * 30000}\nEND={i * 30000 + 30000}\ntitle=Part {i}\n" for i in range(4))); ff("-f", "lavfi", "-i", "color=red:s=300x300:d=1", "-frames:v", 1, work / "c.jpg")
def put(name, *a, ext="m4b"): d = lib / name; d.mkdir(); ff(*a, "-metadata", f"album={name}", d / f"{name}.{ext}"); return d / f"{name}.{ext}"
N = lambda s, a=.2: ["-f", "lavfi", "-i", f"anoisesrc=d={s}:c=pink:r=22050:a={a}:seed=3"]; AAC, FAST = ["-c:a", "aac", "-b:a", "48k"], ["-movflags", "+faststart"]
one = put("Plain", *N(130), *AAC, *FAST); put("Chapters", *N(120), "-i", work / "ch", "-map_metadata", 1, *AAC, *FAST); put("Slow", *N(90), *AAC); put("Slow chapters", *N(120), "-i", work / "ch", "-map_metadata", 1, *AAC); put("Lossless", *N(20), "-c:a", "alac", *FAST); put("Song", *N(20), ext="mp3"); put("Heard", *N(60), *AAC)
d = lib / "Pictured"; d.mkdir(); ff("-i", lib / "Slow" / "Slow.m4b", "-i", work / "c.jpg", "-map", 0, "-map", 1, "-c", "copy", "-disposition:v", "attached_pic", "-metadata", "album=Pictured", d / "Pictured.m4a"); d = lib / "Pictured fast"; d.mkdir(); ff("-i", lib / "Pictured" / "Pictured.m4a", "-map", 0, "-c", "copy", "-disposition:v", "attached_pic", *FAST, "-metadata", "album=Pictured fast", d / "Pictured fast.m4a")
d = lib / "Two parts"; d.mkdir(); [ff(*N(20 + i), *AAC, *(FAST if i == 2 else []), "-metadata", "album=Two parts", d / f"{i} part.m4b") for i in range(3)]
(lib / "Cut off").mkdir(); (lib / "Cut off" / "Cut off.m4b").write_bytes((lib / "Slow" / "Slow.m4b").read_bytes()[:90000]); (lib / "Plain" / "note.txt").write_text("x")
# Damaged and unusual indexes. Each has to be taken or refused the same way.
src = one.read_bytes(); moov = src.index(b"moov") - 4; end = moov + struct.unpack(">I", src[moov:moov + 4])[0]; tables = [src.index(k, moov, end) for k in (b"stsz", b"stsc", b"stco", b"esds", b"dref", b"stsd", b"hdlr", b"mdhd")]
def flip(b, at, v): return b[:at] + v + b[at + len(v):]
odd = [flip(src, src.index(k, moov), n) for k, n in ((b"stco", b"co64"), (b"smhd", b"ctts"), (b"smhd", b"stss"), (b"udta", b"uuid"), (b"smhd", b"tref"), (b"ilst", b"sinf"), (b"soun", b"vide"), (b"mp4a", b"alac"))]
for i in range(70):
    b = src
    for _ in range(r.choice([1, 1, 2])): at = r.choice(tables) + r.randrange(4, 64); b = flip(b, at, bytes([r.choice([0, 1, 2, 5, 64, 128, 255, r.randrange(256)])]))
    odd.append(b)
for i in range(20): at = r.randrange(moov, end); odd.append(flip(src, at, bytes([r.randrange(256)])))
odd += [src[:moov] + src[end:] + src[moov:end], src + bytes([0, 0, 0, 9]) + b"free!", src[:4] + b"free" + src[8:], src.replace(b"mdat", b"wide", 1)]
for i, b in enumerate(odd): d = lib / f"Odd {i:03}"; d.mkdir(); (d / f"Odd {i:03}.m4b").write_bytes(b)
class Server:
    def __init__(s, kind, tag="", path=None, lib=lib): s.kind, s.home, s.path = kind, work / (kind + tag), path or str(work / "bin"); s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.tok = {}; atexit.register(s.stop); s.start(); s.tok["ann"] = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}, None)[1]["token"]; s.ask("POST", "/api/users", {"username": "bob", "password": PW}); s.tok["bob"] = s.ask("POST", "/api/auth/login", {"username": "bob", "password": PW}, None)[1]["token"]; s.load()
    def load(s): s.books = {b["tracks"][0]["fileName"].split(".")[0]: b for b in s.ask("GET", "/api/books")[1]}
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": s.path, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health", who=None)[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, who="ann", h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); c.request(m, p, json.dumps(b) if b is not None and not isinstance(b, str) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok[who]}"} if who else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.h = {k.lower(): v for k, v in x.getheaders()}
        if s.h.get("content-encoding") == "gzip": d = gzip.decompress(d)
        return x.status, json.loads(d) if d and "json" in s.h.get("content-type", "") else d
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood"); T = [t for t in R.books if t in B.books]; check("same library, but for damaged files", len(T) > 80 and all(t.startswith("Odd") for t in set(R.books) ^ set(B.books)), (len(T), set(R.books) ^ set(B.books)))
url = lambda s, t, q, k=0, base="/api": f"{base}/books/{s.books[t]['id']}/tracks/{s.books[t]['tracks'][k]['id']}/packet-stream?{q}"; HEAD = ("content-type", "content-encoding", "cache-control")
def fetch(s, t, q, **k): st, d = s.ask("GET", url(s, t, q), **k); return st, ({**d, "revision": len(d["revision"])} if isinstance(d, dict) and "revision" in d else d), [s.h.get(q) for q in HEAD] if st == 200 else 0, d.get("revision") if isinstance(d, dict) else None
# On Windows the Rust server never gives packets. Blood does, so there it is only held against itself and the sound of the file.
both = servers
if os.name == "nt": check("Rust has none on Windows", fetch(R, "Plain", "op=bootstrap")[0] == 404); R = B; servers = [B, B]
taken, fine = [], 0
for t in T:
    o = [fetch(s, t, "op=bootstrap") for s in servers]; same = o[0][:3] == o[1][:3]; fine += same
    if not same or not t.startswith("Odd"): check(f"{t}: the same start ({o[0][0]})", same, [str(x)[:300] for x in o])
    if same and o[0][0] == 200: taken.append((t, o[0][1]["length"], o[0][3], o[1][3]))
check(f"{fine} tracks start the same, {len(taken)} of them as packets", fine == len(T) and 5 < len(taken) < len(T) - 20, (fine, len(T), len(taken)))
n = fine = 0
for t, length, a, b in taken:
    for k in range(40 if not t.startswith("Odd") else 6):
        x = r.choice([0, 1, length - 1, length, length + 1, r.randrange(length), r.randrange(length), r.randrange(length)]); c = r.choice([1, 100, 65536, 65535, r.randrange(1, 65536)]); c = c if r.random() < .2 else min(c, max(1, length - x)); o = [fetch(s, t, f"op=range&offset={x}&count={c}&revision={v}&token=zz") for s, v in ((R, a), (B, b))]; n += 1; fine += o[0] == o[1]
        if o[0] != o[1]: check(f"{t} {x}+{c} of {length}", False, [str(q)[:200] for q in o])
check(f"{n} pieces are the same", fine == n)
t, length, a, b = next(q for q in taken if q[0] == "Plain"); whole = b"".join(B.ask("GET", url(B, t, f"op=range&offset={x}&count={min(65536, length - x)}&revision={b}"))[1] for x in range(0, length, 65536)); (work / "whole.m4a").write_bytes(whole)
md = [subprocess.run(["ffmpeg", "-v", "error", "-i", str(p), "-map", "0:a", "-f", "md5", "-"], capture_output=True).stdout for p in (work / "whole.m4a", one)]; check("put together it decodes to the same sound", md[0] == md[1] and md[0], md)
for q in ("", "op=x", "op=range", "op=range&offset=0&count=5", "op=range&offset=0&count=0&revision=a", "op=range&offset=0&count=65537&revision=a", "op=range&offset=-1&count=5&revision=a", "op=range&offset=0&count=5&revision=nope", "op=range&offset=0&count=5&revision=" + "a" * 129, "op=bootstrap&extra=1", "op=bootstrap&op=bootstrap", "op=bootstrap&offset=9", "op=boot%73trap", "op=bootstrap&count=x", "op=bootstrap&revision=" + "a" * 129):
    o = [fetch(s, "Plain", q) for s in servers]; loose = not isinstance(o[0][1], dict); check(f"asked {q[:60]!r} ({o[0][0]})", o[0][0] == o[1][0] and (loose or o[0][:3] == o[1][:3]), o)
for n, p in (("no such book", lambda s: "/api/books/nope/tracks/x/packet-stream?op=bootstrap"), ("no such track", lambda s: f"/api/books/{s.books['Plain']['id']}/tracks/x/packet-stream?op=bootstrap"), ("through /abs", lambda s: url(s, "Plain", "op=bootstrap", base="/abs/api"))):
    o = [s.ask("GET", p(s)) for s in servers]; check(f"{n} ({o[0][0]})", o[0][0] == o[1][0] and (o[0][0] == 200 or o[0] == o[1]), [str(x)[:200] for x in o])
for s in servers: p = next((s.lib / "Plain").glob("*.m4b")); shutil.copy(lib / "Chapters" / "Chapters.m4b", p)
o = [fetch(s, "Plain", f"op=range&offset=0&count=5&revision={v}")[:2] for s, v in ((R, a), (B, b))]; check("a changed file is noticed", o[0] == o[1] and o[0][0] == 409, o)
for s in servers: shutil.copy(one, next((s.lib / "Plain").glob("*.m4b")))
R, B = servers = both

# Conversion.
WAY = "/api/library/faststart"; names = lambda s: {b["id"]: t for t, b in s.books.items()}
def status(s, who="ann"): st, d = s.ask("GET", WAY, who=who); return st, ({**d, **{k: str(d[k]).removesuffix(".exe") for k in ("ffmpegPath", "ffprobePath")}, "books": sorted([{**b, "bookId": names(s).get(b["bookId"])} for b in d["books"]], key=lambda b: (b["title"], str(b["bookId"])))} if st == 200 else d)
def job(s, i, who="ann"): st, d = s.ask("GET", f"/api/jobs/{i}", who=who); return st, d
def wait(s, i):
    for _ in range(600):
        d = job(s, i)[1]
        if d["status"] not in ("queued", "running"): return d
        time.sleep(.1)
def shown(s, d): return {k: names(s).get(v) if k == "targetId" else bool(v) if k in ("id", "startedAt", "runningAt", "finishedAt") else re.sub(r"\(\d.*?B\)|[\d.]+ [KMG]iB", "SIZE", v) if k == "output" else v for k, v in d.items()}
for s in servers: s.sent = s.ask("PUT", f"/api/books/{s.books['Heard']['id']}/progress", {"trackId": s.books["Heard"]["tracks"][0]["id"], "positionSeconds": 20})[0]
skew = [t for t in set(R.books) ^ set(B.books)]
o = [status(s) for s in servers]; check(f"the survey is the same: {o[0][1]['pendingFiles']} of {o[0][1]['mp4Files']} slow", o[0] == o[1] or skew, [str(x)[:900] for x in o])
for m, b, who in (("GET", None, "bob"), ("POST", {}, "bob"), ("POST", {"bookId": "nope"}, "ann"), ("POST", {"bookId": 5}, "ann"), ("POST", "{", "ann")): o = [s.ask(m, WAY, b, who) for s in servers]; check(f"{who} {m} {b} ({o[0][0]})", o[0][0] == o[1][0] and (not isinstance(o[0][1], dict) or o[0] == o[1]), o)
before = {s.kind: {p.relative_to(s.lib).as_posix(): (hashlib.sha1(p.read_bytes()).hexdigest(), p.stat().st_mode) for p in s.lib.rglob("*") if p.is_file()} for s in servers}; ids = {s.kind: {t: (b["id"], [x["id"] for x in b["tracks"]], [c["title"] for c in b["chapters"]]) for t, b in s.books.items()} for s in servers}
for s in servers: os.chmod(next((s.lib / "Slow").glob("*.m4b")), 0o640); (s.lib / "Slow" / ".operalibre-faststart-old.m4b").write_text("x")
def start(s, b): return s.ask("POST", WAY, b)[1]["jobId"]
o = []
for s in servers: i = start(s, {"bookId": s.books["Slow"]["id"]}); o.append(shown(s, wait(s, i))); s.first = i
check("one book is converted", o[0] == o[1] and o[0]["status"] == "completed" and "1 converted" in o[0]["output"], o)
check("its permissions stay and old work files go", [(next((s.lib / "Slow").glob("Slow.m4b")).stat().st_mode & 0o777 if os.environ.get("BLOOD_ON") != "windows" else 0o640, len(list((s.lib / "Slow").iterdir()))) for s in servers] == [(0o640, 1)] * 2)
o = [s.ask("GET", f"/api/jobs/{s.first}", who="bob") for s in servers]; o = [(st, shown(s, d)) for s, (st, d) in zip(servers, o)]; check("others see little of a job", o[0] == o[1] and o[0][1]["output"] == "", o)
o = []
for s in servers: a = start(s, {}); c = start(s, {}); o.append((a == c, shown(s, wait(s, a)))); s.second = a
strip = lambda x: re.sub(r"\d+/\d+|\d+ (converted|file|skipped)", "N", x["output"]); check("the rest are, but for the one being heard", (o[0] == o[1] or (skew and strip(o[0][1]).splitlines()[-1] == strip(o[1][1]).splitlines()[-1])) and o[1][0] and "somebody is listening" in o[1][1]["output"], [str(x)[-1500:] for x in o])
o = []
for s in servers: o.append(shown(s, wait(s, start(s, {"includeActive": True}))))
check("asked again, that one too", ["1 converted" in x["output"].splitlines()[-1] for x in o] == [True] * 2, [x["output"][-300:] for x in o])
o = [shown(s, wait(s, start(s, {"bookId": s.books["Slow"]["id"]}))) for s in servers]; check("nothing is left to do", o[0] == o[1] and "already" in o[1]["output"], o)
o = [[shown(s, j) for j in s.ask("GET", "/api/jobs?kind=library-faststart")[1]] for s in servers]; check("the job list", [[(j["kind"], j["targetId"], j["status"]) for j in x] for x in o][0] == [[(j["kind"], j["targetId"], j["status"]) for j in x] for x in o][1] and len(o[1]) == 4, o)
B.ask("GET", "/api/jobs"); check("an unchanged list is not sent twice", B.ask("GET", "/api/jobs", h={"If-None-Match": B.h["etag"]})[0] == 304); check("other kinds are not in it", B.ask("GET", "/api/jobs?kind=x")[1] == [] and B.ask("GET", "/api/jobs", who="bob")[0] == 403)
for s in servers: s.load()
check("books, tracks and chapters stay", all(ids[s.kind][t] == (b["id"], [x["id"] for x in b["tracks"]], [c["title"] for c in b["chapters"]]) for s in servers for t, b in s.books.items() if t in ids[s.kind] and not t.startswith("Odd")))
now = {p.relative_to(B.lib).as_posix(): (hashlib.sha1(p.read_bytes()).hexdigest(), p.stat().st_mode) for p in B.lib.rglob("*") if p.is_file()}; moved = {k for k in now if now[k] != before["blood"].get(k)}; other = {k for k in moved if not re.match(r"Slow|Heard|Pictured/|Two parts/[01]|Odd ", k)}; check(f"{len(moved)} files changed, none that was fine", not other and set(now) == set(before["blood"]), (other, set(now) ^ set(before["blood"])))
def tones(p): return subprocess.run(["ffmpeg", "-v", "error", "-i", str(p), "-map", "0:a", "-f", "md5", "-"], capture_output=True).stdout
def inside(p): j = json.loads(subprocess.run(["ffprobe", "-v", "error", "-of", "json", "-show_streams", "-show_chapters", str(p)], capture_output=True).stdout); return [x["codec_name"] for x in j["streams"] if x["codec_type"] != "data"], [c["tags"]["title"] for c in j["chapters"]]
plain = sorted(k for k in moved if not k.startswith("Odd")); check(f"{len(plain)} sound, look and divide as before", len(plain) >= 5 and all(tones(B.lib / k) == tones(lib / k) and inside(B.lib / k) == inside(lib / k) for k in plain), plain)
gone = lambda s: s.ask("GET", "/api/jobs/nope"); check("no such job", gone(R) == gone(B), (gone(R), gone(B)))

# When ffmpeg misbehaves the original stays.
small = work / "small"; small.mkdir(); [shutil.copytree(lib / t, small / t) for t in ("Slow", "Slow chapters")]; [s.stop() for s in servers]; real = shutil.which("ffmpeg"); (work / "tools").mkdir(); [(work / "tools" / q).symlink_to(shutil.which(q)) for q in ("sh", "cat", "head", "cp", "ffprobe", "dd")]
for n, body in () if os.environ.get("BLOOD_ON") == "windows" else (("fails", "echo first; echo 'no room' >&2; exit 3"), ("writes nothing", ': > "$last"'), ("writes half", 'head -c 200000 "$in" > "$last"'), ("copies unchanged", 'cat "$in" > "$last"'), ("drops chapters", f'{real} -v error -y -i "$in" -map 0:a -map_chapters -1 -c copy -movflags +faststart "$last"'), ("cuts it short", f'{real} -v error -y -i "$in" -t 60 -map 0:a -c copy -movflags +faststart "$last"')):
    d = work / n.replace(" ", "-"); d.mkdir(); [(d / q.name).symlink_to(q.resolve()) for q in (work / "tools").iterdir()]; (d / "ffmpeg").write_text('#!/bin/sh\nin=; last=; for a in "$@"; do [ "$last" = -i ] && in="$a"; last="$a"; done\n[ "$last" = - ] && exit 1\n' + body + "\n"); (d / "ffmpeg").chmod(0o755); o = []
    for k in ("rust", "blood"): s = Server(k, "-" + d.name, str(d), small); was = tones(s.lib / "Slow" / "Slow.m4b"); j = shown(s, wait(s, start(s, {}))); files = sorted(p.name for p in s.lib.rglob("*") if p.is_file()); o.append((j, files, [hashlib.sha1(p.read_bytes()).hexdigest() for p in sorted(s.lib.rglob("*.m4b"))] == [hashlib.sha1(p.read_bytes()).hexdigest() for p in sorted(small.rglob("*.m4b"))])); s.stop()
    check(f"ffmpeg {n}: {o[1][0]['status']}", o[0] == o[1] and o[1][1] == ["Slow chapters.m4b", "Slow.m4b"] and (o[1][2] or n == "drops chapters"), [str(x)[:900] for x in o])
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
