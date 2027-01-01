"""Files, backups and requests made to break the server, found by a second reader on 2026-12-24. Each once wrote or read outside
the library, stopped the server, or kept it busy for minutes. Where the Rust server gives an answer, both have to give it.
Usage: python3 verify_hostile.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [PART...]"""
import atexit, gzip, hashlib, http.client, io, json, os, pathlib, re, shutil, socket, struct, subprocess, sys, threading, time, zipfile, zlib
from processes import clear
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); good = bad = 0; PW = "correct horse battery"; only = sys.argv[4:]
LINUX, WINDOWS = sys.platform == "linux" and not os.environ.get("BLOOD_WITH"), os.environ.get("BLOOD_ON") == "windows"; MOST = 2 ** 64 - 1
# How much longer things may take on a slow machine.
SLOW = float(os.environ.get("BLOOD_SLOW", "1" if LINUX else "4"))
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]


def tone(path, secs=3, *more):
    path.parent.mkdir(parents=True, exist_ok=True); subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=300:d={secs}", *more, "-b:a", "32k", str(path)], check=True)
tone(work / "plain.mp3"); G = (work / "plain.mp3").read_bytes()
subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=red:s=40x40", "-frames:v", "1", str(work / "c.png")], check=True)
subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=3", "-i", str(work / "c.png"), "-map", "0", "-map", "1", "-c:v", "copy", "-disposition:v", "attached_pic", "-b:a", "32k", str(work / "covered.mp3")], check=True)


class Server:
    def __init__(s, kind, name, files={}, ready=60, lib=None, called=None):
        """`files` are put into the library before the first start. `lib` is where that lies, and `called` what the settings call it."""
        s.kind, s.home, s.tok, s.exe = kind, work / f"{name}-{kind}", None, rust if kind == "rust" else blood; clear(s.home); s.home.mkdir(); s.lib = pathlib.Path(lib or s.home / "library"); s.lib.mkdir(exist_ok=True); s.data = s.home / "data"
        for at, d in files.items(): (s.lib / at).parent.mkdir(parents=True, exist_ok=True); (s.lib / at).write_bytes(d)
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        s.conf = s.home / "server.config"; s.conf.write_text(f"port = {s.port}\nlibrary_root = {called or s.lib}\ndata_dir = {s.data}\nlibation_auto_refresh_hours = 0\n"); atexit.register(s.stop)
        if s.start(ready): st, d, _ = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}); assert st == 200, d; s.tok = d["token"]; s.uid = d["user"]["id"]
    def start(s, wait=60):
        """Seconds until the library was there, or None."""
        t = time.time(); s.log = open(s.home / "log", "a"); s.p = subprocess.Popen([s.exe], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.conf), "OPERALIBRE_TEST_FAULTS": "1"}, cwd=s.home, stdout=s.log, stderr=s.log)
        while time.time() - t < wait:
            try:
                if s.ask("GET", "/api/health", timeout=3)[1]["ready"]: s.took = time.time() - t; return s.took
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.02)
        s.took = None
    def stop(s):
        if s.p.poll() is None:
            s.p.terminate()
            try: s.p.wait(20)
            except subprocess.TimeoutExpired: s.p.kill(); s.p.wait()
        s.log.close()  # Windows deletes nothing that is open.
    def said(s): return (s.home / "log").read_text(errors="replace")
    def crashes(s): return len(re.findall(r"request handler (?:stopped \(|ended)", s.said()))
    def memory(s):
        """Megabytes used by the server and its children."""
        n, todo = 0, [s.p.pid]
        while todo:
            q = todo.pop()
            try: n += int(re.search(r"VmRSS:\s+(\d+)", open(f"/proc/{q}/status").read()).group(1)); todo += [int(x) for t in os.listdir(f"/proc/{q}/task") for x in open(f"/proc/{q}/task/{t}/children").read().split()]
            except (OSError, AttributeError): pass
        return n // 1024
    def ask(s, m, p, b=None, tok=None, h={}, timeout=60):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=timeout); t = tok if tok is not None else s.tok; b = json.dumps(b) if isinstance(b, (dict, list)) else b
        c.request(m, p, b, {**({"Content-Type": "application/json"} if b is not None else {}), **({"Authorization": f"Bearer {t}"} if t else {}), **h}); x = c.getresponse(); d = x.read(); s.last = x; c.close()
        try: return x.status, json.loads(d), d
        except ValueError: return x.status, d.decode("utf8", "replace"), d
    def books(s): return s.ask("GET", "/api/books")[1]
    def reader(s): s.ask("POST", "/api/users", {"username": "bob", "password": "password number 0"}); return s.ask("POST", "/api/auth/login", {"username": "bob", "password": "password number 0"}, "")[1]["token"]
    def form(s, path, parts): d = form(parts); return s.ask("POST", path, d, None, {"Content-Type": "multipart/form-data; boundary=XbOu"})


def form(parts): return b"".join(f'--XbOu\r\nContent-Disposition: form-data; name="{n}"'.encode() + (f'; filename="{f}"'.encode() if f else b"") + b"\r\n\r\n" + (d if isinstance(d, bytes) else d.encode()) + b"\r\n" for n, f, d in parts) + b"--XbOu--\r\n"
def both(name, files={}): return [Server(k, name, files) for k in ("rust", "blood")]
def done(*all): [s.stop() for s in all]; [shutil.rmtree(s.home, True) for s in all]
def part(name): return not only or name in only
def shape(b): return sorted((x["title"], x["author"], round(x["durationSeconds"] or 0, 1), len(x["chapters"]), len((x["metadata"] or {}).get("genres") or [])) for x in b)
def as_good(r, b): return len(r) == len(b) and all(x == y or not x for p, q in zip(shape(r), shape(b)) for x, y in zip(p, q))  # This server reads some damaged files that Rust gives up on.


# File makers.
def atom(k, b): return struct.pack(">I", 8 + len(b)) + k + b
def syn(n): return bytes([(n >> 21) & 127, (n >> 14) & 127, (n >> 7) & 127, n & 127])
def id3(frames, flags=0): return b"ID3\4\0" + bytes([flags]) + syn(len(frames)) + frames
def frame(k, b): return k + syn(len(b)) + b"\0\0" + b
def mp4(ilst):
    tk = atom(b"tkhd", bytes(12) + struct.pack(">I", 1) + bytes(68)); md = atom(b"mdhd", bytes(12) + struct.pack(">II", 1000, 5000) + bytes(4)); hd = atom(b"hdlr", bytes(8) + b"soun" + bytes(13))
    stsd = atom(b"stsd", bytes(4) + struct.pack(">I", 1) + atom(b"mp4a", bytes(6) + b"\0\1" + bytes(8) + b"\0\2\0\x10" + bytes(4) + struct.pack(">I", 44100 << 16) + atom(b"esds", bytes(4) + bytes.fromhex("0380808022000100048080801440150000000001f4000001f4000580808002121006808080010200"))))
    st = atom(b"stbl", stsd + atom(b"stts", bytes(8)) + atom(b"stsc", bytes(8)) + atom(b"stsz", bytes(12)) + atom(b"stco", bytes(8)))
    trak = atom(b"trak", tk + atom(b"mdia", md + hd + atom(b"minf", atom(b"smhd", bytes(8)) + atom(b"dinf", atom(b"dref", bytes(4) + struct.pack(">I", 1) + atom(b"url ", b"\0\0\0\1"))) + st)))
    meta = atom(b"udta", atom(b"meta", bytes(4) + atom(b"hdlr", bytes(8) + b"mdirappl" + bytes(9)) + atom(b"ilst", ilst)))
    return atom(b"ftyp", b"M4B \0\0\0\0M4B mp42isom") + atom(b"moov", atom(b"mvhd", bytes(100)) + trak + meta) + atom(b"mdat", bytes(64))
def ogg(pages): return b"".join(b"OggS\0" + bytes([0 if i else 2]) + bytes(12) + struct.pack("<I", i) + bytes(4) + bytes([1, len(p)]) + p for i, p in enumerate(pages))
def epub(pages, pack=zipfile.ZIP_DEFLATED):
    o = io.BytesIO()
    with zipfile.ZipFile(o, "w", pack, compresslevel=9) as z:
        z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile media-type='x' full-path='c.opf'/></rootfiles></container>")
        z.writestr("c.opf", "<package><metadata/><manifest><item id='a' href='t.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>")
        for n, b in pages.items(): z.writestr(n, b)
    return o.getvalue()
def endless(n):
    """A list of files whose last entry is wrong, with some 2,950 end records that all lead to it."""
    e = struct.pack("<IHHHHHHIIIHHHHHII", 0x02014b50, 20, 20, 0, 0, 0, 33, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0) + b"a"; return e * n + struct.pack("<IHHHHIIH", 0x06054b50, 0, 0, n + 1, n + 1, 47 * n, 0, 0) * (65000 // 22)
under = bytearray(id3(bytes(400)) + b"\xff\xf1\x50\x80\x01\x5f\xfc\0\0\0" * 2); under[-128:-125] = b"TAG"
CRASHING = {
    "a name with a 64-bit size": ("name.m4b", mp4(atom(b"\xa9nam", struct.pack(">I", 1) + b"data" + struct.pack(">Q", 17) + b"\0"))),
    "a rating with a 64-bit size": ("rating.m4b", mp4(atom(b"rtng", struct.pack(">I", 1) + b"data" + struct.pack(">Q", 24) + b"\0\0\0\x15\0\0\0\0"))),
    "a tag whose footer is past the end": ("footer.mp3", id3(frame(b"TIT2", b"\x03x" * 50), 16)),
    "a short Opus head": ("head.opus", ogg([b"OpusHead", b"OpusTags" + bytes(8)])),
    "a new tag over an old one": ("over.aac", bytes(under)),
}

if part("crashing"):
    S = R, B = both("crashing", {"Good/good.mp3": G, **{f"{n}/{f}": d for n, (f, d) in CRASHING.items()}})
    check("files that crashed the reader are read as Rust reads them", as_good(R.books(), B.books()) and len(B.books()) == 6, (shape(R.books()), shape(B.books())))
    for n, (f, d) in CRASHING.items():
        r = [s.form("/api/library/upload", [("bookName", None, f"up {n}"), ("files", f, d), ("files", "x.cue", f'FILE "{f}" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n')]) for s in S]; check(f"{n}, sent with a sheet", r[0][0] == r[1][0], [(x[0], str(x[1])[:200]) for x in r])
    check("and none of them ended the handler", B.crashes() == 0, B.said()[-900:]); done(*S)

if part("slow"):
    comments = b"".join(atom(b"\xa9cmt", atom(b"data", b"\0\0\0\1\0\0\0\0a")) for _ in range(80000))
    SLOW_FILES = {
        "a record with 40,000 names": {"x.metadata.json": ("{" + ",".join(f'"k{i}":0' for i in range(40000)) + ',"title":"From the record"}').encode(), "x.mp3": G},
        "a record nested in lists": {"x.metadata.json": ('{"title":"Deep","genres":[' + ",".join('{"name":"G%d"}' % (i % 20000) for i in range(60000)) + "]}").encode(), "x.mp3": G},
        "a sheet of 100,000 marks": {"x.cue": b"\xef\xbb\xbf" * 100000 + b"\n", "x.mp3": G},
        "a sheet of 20,000 tracks": {"x.cue": ('FILE "x.mp3" WAVE\n' + "".join(f"TRACK 1 AUDIO\nINDEX 01 {i // 60}:{i % 60}:0\n" for i in range(20000))).encode(), "x.mp3": G},
        "80,000 comments and numbers": {"x.m4b": mp4(comments + atom(b"trkn", atom(b"data", bytes(8) + b"\0\0\0\1\0\2\0\0") * 80000))},
        "9,900 notes in one tag": {"x.mp3": id3(b"".join(frame(b"TXXX", b"\x03" + str(i).encode() + b"\0v") for i in range(9900))) + G},
        "300 tracks with 100 kinds each": {f"{t:03}.mp3": id3(frame(b"TCON", b"\x03" + ";".join(f"K{t}-{i}" for i in range(100)).encode()) + b"".join(frame(b"TXXX", b"\x03n%d\0v%d" % (i, t)) for i in range(90))) + G[:6000] for t in range(300)},
    }
    for n, files in SLOW_FILES.items():
        S = R, B = both("slow", {f"Book/{f}": d for f, d in files.items()})
        check(f"{n}: a scan is quick", B.took and B.took < 4 * SLOW, (R.took, B.took)); check(f"{n}: and finds what Rust finds", as_good(R.books(), B.books()), (shape(R.books())[:3], shape(B.books())[:3])); print(f"    Rust {R.took:.1f} s, Blood {B.took or 0:.1f} s", flush=True); done(*S)

if part("restore"):
    def ident(b, k, v): b["libraryIdentities"]["books"][0][k] = v
    def session(b, s, tz): b["data"]["documents"]["reading-history"] = {"sessions": [{"id": "a", "userId": s.uid, "bookId": s.bid, "startedAtMs": 1796083200000, "endedAtMs": 1796083300000, "listenedSeconds": 100, "startPositionSeconds": 0, "endPositionSeconds": 100, "tzOffsetMinutes": tz, "startedOn": "2026-12-01"}], "completions": [], "finishSeen": {}}
    CASES = {
        "a book id that climbs": lambda b, s: ident(b, "bookId", "../../outside/PWN"), "a scan count at its end": lambda b, s: b["libraryIdentities"].__setitem__("scanCounter", MOST), "a last scan at its end": lambda b, s: ident(b, "lastSeenScan", MOST),
        "a book from the year 5138": lambda b, s: ident(b, "addedAt", 10 ** 11), "a book from the end of time": lambda b, s: ident(b, "addedAt", MOST), "a clock far off": lambda b, s: session(b, s, -2 ** 62), "a clock far off the other way": lambda b, s: session(b, s, 2 ** 62),
        **{f"{d} as {t}": lambda b, s, d=d, v=v: b["data"]["documents"].__setitem__(d, v) for d in ("libation-requests", "libation-refreshes", "users-permissions-version", "users-avatars") for t, v in (("a number", 5), ("a list", [1]), ("an object", {"x": 1}))},
    }
    def answer(s, p):
        try: return s.ask("GET", p)[0]
        except http.client.HTTPException: return 599  # No answer at all: a Rust build for tests stops at a number that runs over.
    seen = ("/api/auth/me", "/api/users", "/api/books", "/api/profile/stats", "/api/profile/sessions", "/api/profile/wrapped?year=2026", "/api/libation/requests")
    for n, spoil in CASES.items():
        S = both("restore", {"Good/good.mp3": (work / "covered.mp3").read_bytes()}); out = []
        for s in S:
            (s.home / "outside").mkdir(); s.bid = s.books()[0]["id"]; b = s.ask("GET", "/api/admin/backup")[1]; spoil(b, s); st = s.ask("POST", "/api/admin/backup", b)[0]; s.stop(); up = s.start(15) is not None
            s.tok = (s.ask("POST", "/api/auth/login", {"username": "ann", "password": PW}, "")[1] or {}).get("token") if up else None
            out.append((st, up, [answer(s, p) for p in seen] if up else None, sorted(os.listdir(s.home / "outside"))))
        # A clearer refusal than Rust's is fine; taking what Rust refuses, or answering less afterwards, is not.
        (rs, rup, rgot, _), (bs, bup, bgot, spilt) = out
        check(f"a backup with {n}", bup and not spilt and S[1].crashes() == 0 and (bs >= 400 or rs < 400) and all(x < 500 for x in bgot), out); done(*S)

if part("pages"):
    page = "<html><body>" + "".join(f"<p>{i} words</p>" for i in range(500000)) + "</body></html>"; noise = os.urandom(300000)
    S = R, B = both("pages", {"Endless/Endless.mp3": G, "Endless/x.epub": endless(5000), "Long/Long.mp3": G, "Long/x.epub": epub({"t.xhtml": "<html><body>words</body></html>", "big.xhtml": page, "small.css": "p{}" * 900, "noise.png": noise}), "Broken/Broken.mp3": G, "Broken/x.epub": epub({"t.xhtml": page}).replace(struct.pack("<I", zlib.crc32(page.encode())), b"\1\2\3\4")})
    check("a scan is not kept busy by an endless archive", B.took < 4 * SLOW, (R.took, B.took))
    for s in S: s.at = {b["title"]: f"/api/books/{b['id']}/companions/{b['companions'][0]['id']}/entries" for b in s.books() if b["companions"]}; s.bob = s.reader()
    if "Endless" in B.at:
        got = []; T = [threading.Thread(target=lambda: got.append(B.ask("GET", B.at["Endless"] + "/t.xhtml", None, B.bob)[0])) for _ in range(40)]; [t.start() for t in T]; time.sleep(.3); wait = []
        for p in ("/api/health", "/api/auth/me", "/api/books"): t = time.time(); st = B.ask("GET", p)[0]; wait.append((p, st, round(time.time() - t, 2)))
        check("40 requests for its pages do not hold up others", all(st == 200 and w < 1.5 * SLOW for _, st, w in wait), wait); [t.join() for t in T]; check("and are all answered as Rust answers one", set(got) == {R.ask("GET", R.at["Endless"] + "/t.xhtml", None, R.bob)[0]}, set(got))
    for n, plain in (("big.xhtml", page.encode()), ("small.css", b"p{}" * 900), ("noise.png", noise)):
        a = R.ask("GET", R.at["Long"] + "/" + n); ra = R.last; b = B.ask("GET", B.at["Long"] + "/" + n); rb = B.last; same = ("content-type", "cache-control", "content-security-policy", "x-content-type-options", "referrer-policy", "content-length")
        check(f"{n} comes whole", a[2] == b[2] == plain and [ra.getheader(h) for h in same] == [rb.getheader(h) for h in same], [(h, ra.getheader(h), rb.getheader(h)) for h in same])
        z = B.ask("GET", B.at["Long"] + "/" + n, None, None, {"Accept-Encoding": "gzip, deflate, br"}); r = B.last; packed = r.getheader("content-encoding") == "gzip"
        check(f"{n} packed too", (gzip.decompress(z[2]) if packed else z[2]) == plain and int(r.getheader("content-length")) == len(z[2]) and (n == "noise.png" or packed), (r.getheaders(), len(z[2])))
        check(f"{n} is not sent twice", B.ask("GET", B.at["Long"] + "/" + n, None, None, {"Accept-Encoding": "gzip", "If-None-Match": r.getheader("etag")})[0] == 304)
        h = [s.ask("HEAD", s.at["Long"] + "/" + n)[0] for s in S]; check(f"{n} asked for by HEAD", h == [200, 200] and R.last.getheader("content-length") == B.last.getheader("content-length"), h)
    c = http.client.HTTPConnection("127.0.0.1", B.port); all_right = []
    for _ in range(3): c.request("GET", B.at["Long"] + "/big.xhtml", None, {"Authorization": f"Bearer {B.tok}", "Accept-Encoding": "gzip"}); all_right.append(gzip.decompress(c.getresponse().read()) == page.encode())
    c.close(); check("three pages over one connection", all(all_right), all_right)
    check("a damaged page is not passed on as whole", B.ask("GET", B.at["Broken"] + "/t.xhtml", None, None, {"Accept-Encoding": "gzip"})[0] == 500)
    if LINUX:
        for how in ("", "Accept-Encoding: gzip\r\n"):
            socks = []; before = B.memory()
            for i in range(150):
                k = socket.socket(); k.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); k.connect(("127.0.0.1", B.port)); socks.append(k)
                k.sendall(f"GET {B.at['Long']}/big.xhtml HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {B.bob}\r\n{how}\r\n".encode())
            time.sleep(6); most = B.memory(); t = time.time(); st = B.ask("GET", "/api/books")[0]
            check(f"150 readers who never read {'packed ' if how else ''}pages of 8 MB cost little", st == 200 and time.time() - t < 2 * SLOW and most - before < (150 if how else 420), (before, most, st)); print(f"    {before} MB before, {most} MB with them", flush=True); [k.close() for k in socks]; time.sleep(1)
        check("and what they held is given back", B.ask("GET", B.at["Long"] + "/big.xhtml")[2] == page.encode())
    check("the handler never ended", B.crashes() == 0, B.said()[-600:]); done(*S)

if part("outside") and not WINDOWS:
    S = R, B = both("outside", {"Good/good.mp3": G, "Evil/Evil.mp3": G, "Synced/Synced.mp3": G, "Synced/s.epub": epub({"t.xhtml": "<p>words</p>"})})
    for s in S:
        s.ids = {b["title"]: b["id"] for b in s.books()}; o = s.home / "outside"; o.mkdir(); shutil.move(s.lib / "Evil", s.home / "parked"); (s.lib / "Evil").symlink_to(o)
        s.r = s.form(f"/api/books/{s.ids['Evil']}/ebook", [("file", "planted.epub", epub({"t.xhtml": "<p>words</p>"}))]); s.left = sorted(os.listdir(o)); (s.lib / "Evil").unlink(); shutil.move(s.home / "parked", s.lib / "Evil")
    check("an e-book for a book whose folder became a link stays out", [(s.r[0], s.left) for s in S] == [(403, [])] * 2 and R.r[1] == B.r[1], [(s.r[:2], s.left) for s in S])
    for s in S:
        v = s.home / "victim.db"; v.write_text("important"); to = s.home / "share"; to.mkdir(); (to / ".operalibre-move-test").symlink_to(v); s.r = [s.ask("POST", "/api/library/migration/validate", {"destination": str(d)})[0] for d in (to, to / "new")]; s.left = v.read_text(), sorted(os.listdir(to))
    check("checking a folder for a move leaves what is there alone", R.r == B.r and [s.left for s in S] == [("important", [".operalibre-move-test"])] * 2, [(s.r, s.left) for s in S]); done(*S)

if part("swapped") and LINUX:
    B = Server("blood", "swapped"); o = B.home / "outside"; tone(o / "e.mp3", 3, "-metadata", "album=STOLEN"); (o / "note.txt").write_text("STOLEN " * 50); (B.home / "swap").symlink_to(o)
    tone(B.lib / "Good/good.mp3", 3, "-metadata", "album=good"); tone(B.lib / "Evil/e.mp3", 3, "-metadata", "album=evil"); (B.lib / "Evil/note.txt").write_text("mine"); B.ask("POST", "/api/library/rescan"); secret = (o / "e.mp3").read_bytes()
    b = next(x for x in B.books() if x["title"] == "evil"); i = b["id"]; t = B.ask("GET", f"/api/books/{i}")[1]["tracks"][0]["id"]; c = b["companions"][0]["id"]; end = time.time() + 10
    # Another program swaps the folder and the link: this one is too busy to be quick enough.
    flip = subprocess.Popen([sys.executable, "-c", "import ctypes, os, sys, time\nr = ctypes.CDLL(None).renameat2; a, b = (os.fsencode(x) for x in sys.argv[1:3]); n = 0; e = time.time() + 10\nwhile time.time() < e or n & 1: r(-100, a, -100, b, 2); n += 1; time.sleep(.0001)\nprint(n)", str(B.lib / "Evil"), str(B.home / "swap")], stdout=subprocess.PIPE); seen = {"scan": [0, 0], "stream": [0, 0], "document": [0, 0]}
    def go(what):
        while time.time() < end - .5:
            try:
                if what == "scan": B.ask("POST", "/api/library/rescan"); leak = any(x["title"] == "STOLEN" or any(y["textCharacters"] == 349 for y in x["companions"]) for x in B.books())
                elif what == "stream": leak = B.ask("GET", f"/api/books/{i}/tracks/{t}/stream")[2] == secret
                else: leak = b"STOLEN" in B.ask("GET", f"/api/books/{i}/companions/{c}")[2]
                seen[what][0] += 1; seen[what][1] += leak
            except (OSError, http.client.HTTPException): pass
    T = [threading.Thread(target=go, args=(w,)) for w in ("scan", "stream", "stream", "document")]; [x.start() for x in T]; [x.join() for x in T]; swaps = int(flip.communicate()[0])
    check("nothing from outside is read while a folder is swapped with a link", all(n > 20 and not leaks for n, leaks in seen.values()) and swaps > 1000, (seen, swaps)); print(f"    {seen}, {swaps} swaps", flush=True); done(B)
    # Names no text can hold, and folders too deep to follow.
    B = Server("blood", "odd", {"Good/good.mp3": G}); os.mkdir(os.fsencode(B.lib) + b"/caf\xe9"); open(os.fsencode(B.lib) + b"/caf\xe9/a.mp3", "wb").write(G); deep = B.lib.joinpath(*["d"] * 70); deep.mkdir(parents=True); (deep / "a.mp3").write_bytes(G); n = [B.ask("POST", "/api/library/rescan")[0] for _ in range(3)]; said = B.said()
    check("what a scan leaves out is said once", said.count("not UTF-8") == 1 and said.count("folders deep") == 1 and len(B.books()) == 1, (n, said[-600:])); done(B)

def use(s):
    """What a library has to do wherever it lies: how both servers answer, and what is then on the disk."""
    sha = lambda a: (a[0], hashlib.sha256(a[2]).hexdigest()[:12]); now = lambda: {b["title"]: b for b in s.books()}; at = now(); url = lambda t: f"/api/books/{at[t]['id']}"; out = {"books": shape(at.values()), "beside": sorted((t, [c["fileName"] for c in b["companions"]]) for t, b in at.items())}
    gifts = s.ask("PUT", "/api/experimental-features/book-gifts/enabled", {"enabled": True})[:2]
    if os.name == "nt" or not WINDOWS: out["gifts"] = gifts  # Neither has them on Windows. In Wine the Rust server is Linux's.
    # Wine runs the Rust reference on Linux while Blood targets Windows.
    unavailable = os.name == "nt" or (WINDOWS and s.kind == "blood")
    status, setting = gifts
    if unavailable:
        check(f"{s.kind} reports gifts unavailable on Windows", status == 400 and setting.get("message") == "Book gifts are not available on Windows servers yet.", gifts)
    else:
        check(f"{s.kind} enables gifts", status == 200 and setting.get("enabled") is True, gifts)
    for t, b in sorted(at.items()):
        out[f"hear {t}"] = [sha(s.ask("GET", x["streamUrl"])) for x in s.ask("GET", url(t))[1]["tracks"]]; out[f"read {t}"] = [sha(s.ask("GET", f"{url(t)}/companions/{c['id']}")) for c in b["companions"]]
        g = s.ask("GET", f"{url(t)}/gift-inventory")
        if unavailable:
            check(f"{s.kind} keeps gifts off for {t}", g[0] == 404 and g[1].get("message") == "Book gifts are not turned on for this server.", g[:2])
            continue
        inventory = [(x["kind"], x["fileName"], x["available"]) for x in g[1].get("assets", [])]
        tracks = {"Deep": ["one.mp3", "two.mp3"], "in": ["in.mp3"], "loose": ["loose.mp3"]}
        expected = [("metadata", "metadata.json", True)] + [("audio", name, True) for name in tracks[t]]
        check(f"{s.kind} can give every track of {t}", g[0] == 200 and inventory == expected, (g[0], inventory))
        if not WINDOWS: out[f"give {t}"] = g[0], inventory
    png = (work / "c.png").read_bytes()
    for t in ("Deep", "loose"):
        out[f"cover {t}"] = s.form(f"{url(t)}/cover", [("file", "c.png", png)])[0], s.ask("GET", f"{url(t)}/cover")[0]; out[f"pair {t}"] = s.form(f"{url(t)}/ebook", [("file", "new.epub", epub({"t.xhtml": "<p>new</p>"}))])[0]
    out["send"] = s.form("/api/library/upload", [("bookName", None, "Sent"), ("files", "sent.mp3", G)])[0]; out["scan"] = s.ask("POST", "/api/library/rescan")[0]; at = now()
    out["after"] = shape(at.values()), sorted((t, [c["fileName"] for c in b["companions"]], b["coverArtUrl"] is not None) for t, b in at.items()); out["delete"] = [s.ask("DELETE", f"{url(t)}/download")[0] for t in ("Deep", "loose")]
    # Windows keeps folders of its own on a disk, and each server packs a cover in its own way.
    out["left"] = sorted(f"{f}/{n}".replace("\\", "/").removeprefix(str(s.lib).replace("\\", "/")).strip("/") for f, _, ns in os.walk(s.lib) for n in ns if "System Volume" not in f and "$" not in f and ".operalibre-cover" not in n); return out

if part("top"):
    # At the top of a disk a folder ends in "/" itself, so nothing may put a second one after it or miss the only one.
    FILES = {"Deep/one.mp3": G, "Deep/two.mp3": G + b"two", "Deep/notes.txt": b"some words", "loose.mp3": G + b"loose", "loose.txt": b"more words", "loose.cue": b'FILE "loose.mp3" MP3\nTRACK 01 AUDIO\nTITLE "One"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE "Two"\nINDEX 01 00:01:00\n', "Shelf/Inner/in.mp3": G + b"in"}; places = {}
    mine = []
    if not WINDOWS: places["with a slash after its name"] = lambda k: (work / f"slash-{k}", f"{work}/slash-{k}/")
    elif os.name != "nt":
        def lent(k):
            f = work / f"lent-{k}"; f.mkdir()
            if k == "rust": return f, None
            at = pathlib.Path(os.environ.get("WINEPREFIX") or os.path.expanduser("~/.wine")) / "dosdevices/t:"; at.symlink_to(f); mine.append(["rm", str(at)]); return f, "T:\\"
        places["that is a drive in Wine"] = lent
    else:
        import ctypes; admin = ctypes.windll.shell32.IsUserAnAdmin()
        def letter(): n = ctypes.windll.kernel32.GetLogicalDrives(); return next(c for c in "TUVWXYZRSQPONM" if not n >> ord(c) - 65 & 1)
        def lent(k): f = work / f"lent-{k}"; f.mkdir(); c = letter(); subprocess.run(["subst", f"{c}:", str(f)], check=True); mine.append(["subst", f"{c}:", "/d"]); return f"{c}:\\", None
        def script(f, *lines): t = f.with_suffix(f".{len(mine)}.txt"); t.write_text("\n".join(lines) + "\n"); return ["diskpart", "/s", str(t)]
        def own(k):
            f = work / f"disk-{k}.vhd"; c = letter(); subprocess.run(script(f, f'create vdisk file="{f}" maximum=64', f'select vdisk file="{f}"', "attach vdisk", "create partition primary", "format fs=ntfs quick", f"assign letter={c}"), check=True, stdout=subprocess.DEVNULL)
            mine.append(script(f, f'select vdisk file="{f}"', "detach vdisk")); return f"{c}:\\", None
        places["that is a drive's letter for a folder"] = lent
        if admin: places["that is a whole disk"] = own
        else: print("    not tested: a whole disk, which only an administrator can make", flush=True)
    for what, place in places.items():
        S = []
        try:
            for k in ("rust", "blood"): S.append(Server(k, "top", FILES, 60, *place(k))); S[-1].r = use(S[-1])
            r, b = (s.r for s in S); check(f"a library {what} does all that any other does", r == b and b["delete"] == [200, 200] and b["hear loose"][0][0] == 200 and [x[3] for x in b["books"] if x[0] == "loose"] == [2] and (WINDOWS or b["give Deep"][0] == 200), {x: (r[x], b[x]) for x in r if r[x] != b[x]} or b)
        finally:
            [s.stop() for s in S]
            while mine: subprocess.run(mine.pop(), stdout=subprocess.DEVNULL)

if part("unborn") and os.name == "nt":
    # A server killed while it starts a program leaves that program at rest for ever. The next one ends it, and nobody else's.
    B = Server("blood", "unborn", {"Good/good.mp3": G}); usual = B.took; B.stop(); tool = work / "bin" / "ffmpeg.exe"; other = work / "elsewhere"; other.mkdir(); shutil.copy(tool, other); import psutil
    WAIT = ["-nostdin", "-v", "error", "-re", "-f", "lavfi", "-i", "sine=300:d=600", "-f", "null", "-"]
    def orphan(exe, flags, *args): return int(subprocess.run([sys.executable, "-c", "import subprocess, sys; print(subprocess.Popen(sys.argv[2:], creationflags=int(sys.argv[1]), stdin=-3, stdout=-3, stderr=-3).pid)", str(flags), str(exe), *args], capture_output=True, text=True, check=True).stdout)
    import ctypes; n = ctypes.windll.kernel32.GetLogicalDrives(); c = next(c for c in "TUVWXYZRSQPONM" if not n >> ord(c) - 65 & 1); subprocess.run(["subst", f"{c}:", os.path.dirname(os.path.abspath(blood))], check=True)
    try:
        for how, B.exe in (("", blood), (", also one started by a drive's letter for its folder", f"{c}:\\{os.path.basename(blood)}")):
            left = [orphan(blood, 4), orphan(tool, 4, *WAIT)]; held = subprocess.Popen([str(tool), *WAIT], creationflags=4); spared = {"at work": orphan(tool, 0, *WAIT), "at rest in another folder": orphan(other / "ffmpeg.exe", 4, *WAIT), "at rest with whoever made it": held.pid}
            before = [psutil.pid_exists(x) for x in (*left, *spared.values())]; time.sleep(1); B.start(); gone, stay = [not psutil.pid_exists(x) for x in left], {n: psutil.pid_exists(x) for n, x in spared.items()}
            for x in (*left, *spared.values()):
                try: psutil.Process(x).kill()
                except psutil.NoSuchProcess: pass
            check(f"programs that never began are ended by the next server{how}", all(before) and gone == [True, True], (before, gone, B.said()[-600:])); check("and other programs are not", all(stay.values()), stay); check("which takes no time", B.took and B.took < usual + 1.5 * SLOW, (usual, B.took));
            held.wait(); B.stop()
    finally: subprocess.run(["subst", f"{c}:", "/d"])
    done(B)

if part("twin") and WINDOWS:
    # Made by another system. Windows opens "Twin" when asked for "Twin.".
    B = Server("blood", "twin", {"Good/good.mp3": G, "Twin/a.mp3": G + b"twin"}); at = ("\\\\?\\" if os.name == "nt" else "") + str(B.lib / "Twin."); os.mkdir(at); pathlib.Path(os.path.join(at, "b.mp3")).write_bytes(G + b"dot")
    # Wine shows a link of its host as a file, as some network folders of Windows may.
    if os.name != "nt": (B.lib / "Far.mp3").symlink_to(work / "covered.mp3")
    r = [B.ask("POST", "/api/library/rescan")[0] for _ in range(2)]
    check("a folder that Windows cannot open does not stop the scan", r == [200, 200] and len(B.books()) == 2, (r, B.books())); check("and that is said once", B.said().count("ends in a dot or a space") == 1, B.said()[-600:]); shutil.rmtree(at)
    if os.name != "nt": check("neither does a file that lies elsewhere", B.said().count("lies in another place") == 1, B.said()[-600:])
    done(B)

if part("uploads"):
    S = R, B = both("uploads", {"Good/good.mp3": G}); long = G + bytes(3 << 20); name, evil = CRASHING["a short Opus head"]; hidden = lambda s: [p.name for p in s.lib.iterdir() if p.name.startswith(".")]
    def send(s, parts, secs, cut=None, during=None):
        """Optionally pause after the first chunk or cut the connection short."""
        d = form(parts); k = socket.create_connection(("127.0.0.1", s.port)); k.sendall(f"POST /api/library/upload HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {s.tok}\r\nContent-Type: multipart/form-data; boundary=XbOu\r\nContent-Length: {len(d)}\r\n\r\n".encode()); step = len(d) // 20 + 1
        try:
            for i in range(0, len(d), step):
                if cut and i > cut: return "cut"
                k.sendall(d[i:i + step])
                if not i and during: during()
                if secs: time.sleep(secs / 20)
            k.settimeout(60); return int(k.recv(300).split()[1])
        except (OSError, IndexError) as e: return type(e).__name__
        finally: k.close()
    # Keep the body incomplete until the supervisor has admitted the upload
    # and another request has stopped the handler, even on a busy runner.
    def stop_handler():
        deadline = time.monotonic() + 30
        while not any(p.is_file() for p in B.lib.glob(".operalibre-upload-*/.body")):
            if time.monotonic() >= deadline: raise AssertionError("The upload spool never opened")
            time.sleep(.02)
        st = B.ask("GET", "/api/health", None, None, {"X-Test-Fault": "trap"})[0]
        check("the handler stopped during the upload", st == 500 and B.crashes() > 0, (st, B.said()[-400:]))
    out = send(B, [("bookName", None, "A long one"), ("files", "long.mp3", long)], 0, during=stop_handler)
    check("a book on its way survives a crash of the handler", out == 200 and any(b["title"] == "long" for b in B.books()), (out, B.said()[-400:]))
    for s in S: s.r = send(s, [("bookName", None, "cut"), ("files", "a.mp3", long)], 1, 2 << 20)
    time.sleep(2); check("an upload cut off leaves nothing", [hidden(s) for s in S] == [[], []], [hidden(s) for s in S])
    if LINUX:
        big = G + os.urandom(120 << 20); most = 0; busy = True
        def watch():
            global most
            while busy:
                n = 0
                for at, _, fs in os.walk(B.lib):
                    for f in fs:
                        try: n += os.lstat(os.path.join(at, f)).st_blocks * 512
                        except OSError: pass
                most = max(most, n); time.sleep(.002)
        t = threading.Thread(target=watch); t.start(); r = B.form("/api/library/upload", [("bookName", None, "Big"), ("files", "a.mp3", big)])[0]; busy = False; t.join(); check("a book needs its own size on the disk while it arrives, not twice that", r == 200 and most < len(big) * 1.35 and (B.lib / "Big/a.mp3").read_bytes() == big, (r, most / len(big)))
        print(f"    {most / len(big):.2f} times its size", flush=True)
    done(*S)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
