"""Uploads and downloads: the same to both servers, then what only streaming can get wrong.
Usage: python3 verify_files.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, hashlib, http.client, io, json, os, pathlib, random, re, signal, socket, subprocess, sys, threading, time, zipfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); from processes import kids, peak
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(5); good = bad = 0
ODD = "b é.mp3" if os.environ.get("BLOOD_ON") == "windows" else "b: é?.mp3"  # Windows has no names with : or ?.
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:600], flush=True)
def tone(sec, hz):
    p = work / f"t{hz}.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine={hz}:d={sec}", str(p)], check=True); return p.read_bytes()
A, C = tone(20, 300), tone(30, 440); big = A + r.randbytes(90_000_000)
class Server:
    def __init__(s, kind, **more):
        s.kind, s.home, s.more = kind, work / (kind + "".join(more)), more; s.lib = s.home / "library"; s.lib.mkdir(parents=True); (s.home / "tmp").mkdir(); (s.lib / "Old").mkdir(); (s.lib / "Old" / "a.mp3").write_bytes(A); (s.lib / "Old" / ODD).write_bytes(C)
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\ndownload_temp_dir = {s.home / 'tmp'}\n" + "".join(f"{k} = {v}\n" for k, v in more.items()))
        s.log = open(s.home / "log", "a"); s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c), "OPERALIBRE_TEST_FAULTS": "1"}, cwd=s.home, stdout=s.log, stderr=s.log); atexit.register(s.stop); s.token = None
        for _ in range(600):
            try:
                if s.ask("GET", "/api/health")[2]["ready"]: break
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        s.token = s.ask("POST", "/api/auth/setup", json.dumps({"username": "ann", "password": "correct horse battery"}), {"Content-Type": "application/json"})[2]["token"]; s.owner = s.token
        s.ask("POST", "/api/users", json.dumps({"username": "bob", "password": "correct horse battery"}), {"Content-Type": "application/json"}); s.reader = s.ask("POST", "/api/auth/login", json.dumps({"username": "bob", "password": "correct horse battery"}), {"Content-Type": "application/json", "X-Forwarded-For": "127.0.0.1"})[2]["token"]
    def ask(s, m, p, b=None, h={}, token=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); t = token or s.token
        try: c.request(m, p, b, {**({"Authorization": f"Bearer {t}"} if t else {}), **h})
        except (BrokenPipeError, ConnectionResetError): pass  # refused before it was all sent; the answer is still there
        x = c.getresponse(); d = x.read(); c.close()
        try: d = json.loads(d)
        except ValueError: pass
        return x.status, {k.lower(): v for k, v in x.getheaders()}, d
    def files(s): return {str(p.relative_to(s.lib)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(s.lib.rglob("*")) if p.is_file()}
    def stop(s): s.p.terminate(); s.p.wait(20)
def form(*parts, end=True, b="XBOUNDARYX"):
    o = b""
    for name, file, data in parts: o += f'--{b}\r\nContent-Disposition: form-data; name="{name}"'.encode() + (f'; filename="{file}"\r\nContent-Type: audio/mpeg'.encode() if file is not None else b"") + b"\r\n\r\n" + data + b"\r\n"
    return o + (f"--{b}--\r\n".encode() if end else b"")
H = {"Content-Type": "multipart/form-data; boundary=XBOUNDARYX"}
R, B = servers = Server("rust"), Server("blood")
def view(d):
    if isinstance(d, list): return sorted((b["title"], b["trackCount"], [t["fileName"] for t in b["tracks"]], sorted(set(b) - {"audioAnalysis"})) for b in d)  # Blood does not measure loudness yet
    return d
def same(name, body, h=H, who="owner", exact=True):
    o = []
    for s in servers: st, hd, d = s.ask("POST", "/api/library/upload", body, h, getattr(s, who)); o.append((st, view(d) if exact else None, s.files()))
    check(f"{name} ({o[0][0]})", o[0] == o[1], [x for x in zip(*o) if x[0] != x[1]]); return o[1][0]
N = ("bookName", None, "My Bóok".encode())
same("one file", form(N, ("files", "one.mp3", A))); same("the same name again", form(N, ("files", "one.mp3", A)))
same("many files, an unknown field and odd names", form(("note", None, b"x" * 300000), ("bookName", None, b" ../Odd: name?. "), ("files", "../../etc/x.mp3", A), ("files", "C:\\dir\\y.MP3", C), ("files", "..hid.mp3", C)))
same("files before the name", form(("files", "z.mp3", C), ("bookName", None, b"Late")))
tricky = A + b"\r\n--XBOUNDARY" + b"\r\n--" * 5 + b"\r" + r.randbytes(262144 - 30) + b"\r\n--XBOUNDAR"
for cut in (0, 1, 7, 13, 14, 15, 16): same(f"near-boundaries across a window edge, {cut}", form(("bookName", None, f"Tricky {cut}".encode()), ("files", "t.mp3", tricky + b"q" * cut), ("files", "u.mp3", C)))
for name, body in (("no name", form(("files", "a.mp3", A))), ("no files", form(("bookName", None, b"Empty"))), ("an empty file", form(("bookName", None, b"E2"), ("files", "a.mp3", b""))), ("not audio", form(("bookName", None, b"E3"), ("files", "a.exe", A))), ("two alike", form(("bookName", None, b"E4"), ("files", "a.mp3", A), ("files", "A.mp3", A))), ("blank name", form(("bookName", None, b"  "), ("files", "a.mp3", A))), ("long name", form(("bookName", None, b"n" * 201), ("files", "a.mp3", A))), ("huge name", form(("bookName", None, b"n" * 2000), ("files", "a.mp3", A))), ("name not UTF-8", form(("bookName", None, b"\xff\xfe"), ("files", "a.mp3", A))), ("file without a name", form(("bookName", None, b"E5"), ("files", None, A))), ("dots only", form(("bookName", None, b"..."), ("files", "a.mp3", A)))): same(name, body)
same("cut short", form(("bookName", None, b"Cut"), ("files", "a.mp3", A), end=False)[:-9], exact=False); same("not a form", b"hello", {"Content-Type": "text/plain"}, exact=False); same("as a reader", form(("bookName", None, b"No"), ("files", "a.mp3", A)), who="reader")
same("90 MB", form(("bookName", None, b"Big"), ("files", "big.mp3", big))); check("nothing half done is left", not list(B.lib.glob(".operalibre*")))

def books(s): return {b["title"]: b["id"] for b in s.ask("GET", "/api/books")[2]}
for s in servers: s.ids = books(s)
check("same books", list(R.ids) == list(B.ids), (R.ids, B.ids))
for t in R.ids:
    o = []
    for s in servers:
        st, h, d = s.ask("GET", f"/api/books/{s.ids[t]}/download")
        # On a busy computer Rust still counts a download that has just ended, and refuses the next. Here none may be refused.
        while st == 429 and s is R: time.sleep(.1); st, h, d = s.ask("GET", f"/api/books/{s.ids[t]}/download")
        if st != 200: sys.exit(f"{s.kind} refused the download of {t}: {st} {d}")
        z = zipfile.ZipFile(io.BytesIO(d)); o.append((st, {k: h.get(k) for k in ("content-type", "content-disposition", "cache-control")}, z.testzip(), [(i.filename, i.file_size, i.compress_type, hashlib.sha256(z.read(i)).hexdigest()) for i in z.infolist()])); s.zip = d
    check(f"download {t}", o[0] == o[1], [x for x in zip(*o) if x[0] != x[1]])
(work / "check.zip").write_bytes(B.zip); check("other tools accept the archive", (not _s.which("unzip") or subprocess.run(["unzip", "-tqq", str(work / "check.zip")], capture_output=True).returncode == 0) and subprocess.run([sys.executable, "-I", "-m", "zipfile", "-t", str(work / "check.zip")], capture_output=True).returncode == 0)
for s in servers: s.o = [s.ask("GET", "/api/books/nope/download")[::2], s.ask("HEAD", f"/api/books/{s.ids['Old']}/download")[0]]
check("no such book, and HEAD", R.o == B.o, (R.o, B.o)); check("archives are gone once sent", not list((B.home / "tmp").iterdir()), list((B.home / "tmp").iterdir()))

# Sent from the files themselves here, so it can go on where it stopped. Rust writes a copy first and always starts anew.
def get(u, h={}, m="GET"): c = http.client.HTTPConnection("127.0.0.1", B.port, timeout=120); c.request(m, u, None, {"Authorization": f"Bearer {B.token}", **h}); x = c.getresponse(); d = x.read(); c.close(); return x.status, {k.lower(): v for k, v in x.getheaders()}, d
for t in B.ids:
    u = f"/api/books/{B.ids[t]}/download"; st, h, whole = get(u); n = len(whole); cuts = sorted(c for c in ({0, 1, 29, 30, 60, n // 3, n // 2, n - 200, n - 23, n - 1} if n < 9_000_000 else {n // 2, n - 200}) if 0 <= c < n)
    # Each completed response must give the next connection its slot immediately.
    # Some ranges end in a file and others in an in-memory ZIP header or directory.
    torn = []
    for c in cuts:
        for a, z in ((c, n - 1), (c, min(c + 700, n - 1)), (c, c)):
            status, headers, data = get(u, {"Range": f"bytes={a}-{z}"})
            span = headers.get("content-range")
            if status != 206 or data != whole[a:z + 1] or span != f"bytes {a}-{z}/{n}":
                torn.append((a, z, status, len(data), span))
    check(f"any part of {t}", st == 200 and bool(h.get("etag")) and not torn, (st, torn))
    same_tag, other = (get(u, {"Range": "bytes=5-9", "If-Range": x}) for x in (h["etag"], '"x"')); check(f"only the same archive of {t} goes on", same_tag[0] == 206 and other[0] == 200 and other[2] == whole, (same_tag[0], other[0]))
    past = get(u, {"Range": f"bytes={n}-"})[0]
    check(f"past the end of {t}", past == 416, past)
    x = get(u, m="HEAD")
    check(f"length of {t} without the archive", x[0] == 200 and int(x[1]["content-length"]) == n, x[:2])
t = "Old"; u = f"/api/books/{B.ids[t]}/download"; f = sorted(p for p in (B.lib / "Old").rglob("*") if p.is_file() and p.suffix in (".mp3", ".m4b", ".m4a"))[0]; keep = f.read_bytes(); old = get(u)[1]["etag"]
f.write_bytes(keep[:-1] + bytes([keep[-1] ^ 1])); st, h, d = get(u); check("a changed file is read again", st == 200 and h["etag"] != old and zipfile.ZipFile(io.BytesIO(d)).testzip() is None, h); f.write_bytes(keep)

# Only streaming gets these wrong.
def raw(s, body_len, head="", token=None):
    k = socket.create_connection(("127.0.0.1", s.port), 30); k.sendall(f"POST /api/library/upload HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token or s.owner}\r\nContent-Type: {H['Content-Type']}\r\nContent-Length: {body_len}\r\n{head}\r\n".encode()); return k
def until(f, n=10):
    e = time.time() + n
    while time.time() < e:
        if f(): return True
        time.sleep(.02)
    return False
staged = lambda: list(B.lib.glob(".operalibre-upload-*"))
# The configured slot belongs to the connection even when the handler has finished building the ZIP.
slow = http.client.HTTPConnection("127.0.0.1", B.port, timeout=30)
slow.request("GET", f"/api/books/{B.ids['big']}/download", headers={"Authorization": f"Bearer {B.owner}"})
reply = slow.getresponse()
try:
    routes = [u, f"/api/books/{B.ids['Old']}/readalong.epub", f"/abs{u}", f"/abs/api/items/{B.ids['Old']}/download"]
    busy = [get(path, m="HEAD")[0] for path in routes]
    check("the archive limit covers the whole transfer including aliases", reply.status == 200 and busy == [429] * len(routes), (reply.status, busy))
    check("a busy archive slot does not bypass access checks", get(u, {"Authorization": "Bearer wrong"})[0] == 401)
finally:
    reply.close(); slow.close()
check("a disconnect releases the archive slot", until(lambda: get(u, m="HEAD")[0] == 200))
for path in routes[2:]:
    check(f"the player can download through {path}", get(path, m="HEAD")[0] == 200 and get(path)[0] == 200)

# Admission and publication are two separate requests to the handler.
temporary = B.ask("POST", "/api/auth/login", json.dumps({"username": "ann", "password": "correct horse battery"}), {"Content-Type": "application/json"})[2]["token"]
payload = form(("bookName", None, b"Refused"), ("files", "a.mp3", A))
k = raw(B, len(payload), "Expect: 100-continue\r\n", temporary)
try:
    admitted = k.recv(4096)
    B.ask("POST", "/api/auth/logout", token=temporary)
    k.sendall(payload); refused = k.recv(4096)
    check("a completed upload refused after sign-out leaves no body", admitted.startswith(b"HTTP/1.1 100") and refused.startswith(b"HTTP/1.1 401") and until(lambda: not staged()) and not (B.lib / "Refused").exists(), (refused[:100], staged()))
finally:
    k.close()
k = raw(B, 10**12, token="wrong"); a = k.recv(4096); check("a stranger is turned away before sending a byte", a.startswith(b"HTTP/1.1 401") and not staged(), a[:80]); k.close()
k = raw(B, 10**12); a = k.recv(4096); check("so is a terabyte", a.startswith(b"HTTP/1.1 413") and not staged(), a[:80]); k.close()
f = form(("bookName", None, b"Asked"), ("files", "a.mp3", A)); k = raw(B, len(f), "Expect: 100-continue\r\n"); a = k.recv(4096); check("the client is told to go on", a == b"HTTP/1.1 100 Continue\r\n\r\n", a); k.sendall(f + b"GET /api/health HTTP/1.1\r\nHost: a\r\n\r\n"); time.sleep(1); a = b""
while a.count(b"HTTP/1.1 200") < 2 and (x := k.recv(65536)): a += x
check("the upload and the request behind it are both answered", a.count(b"HTTP/1.1 200") == 2 and (B.lib / "Asked" / "a.mp3").read_bytes() == A, a[:300]); k.close()
k = raw(B, 50_000_000); k.sendall(b"x" * 3_000_000); check("a body goes to disk as it comes", until(staged)); k.close(); check("a client that leaves takes its upload with it", until(lambda: not staged()))
front = kids(B.p.pid)[0]; hand = kids(front)[0]; print(f"     peak memory after moving 90 MB in and out: connections {peak(front)} MB, requests {peak(hand)} MB"); check("large files are never held in memory", peak(front) < 120 and peak(hand) < 200)
f = form(("bookName", None, b"Slow"), ("files", "a.mp3", big)); k = raw(B, len(f)); k.sendall(f[:40_000_000]); lat = []
for _ in range(50): t = time.time(); B.ask("GET", "/api/health"); lat.append(time.time() - t)
check("others are served meanwhile", max(lat) < .5, max(lat)); os.kill(hand, signal.SIGKILL); time.sleep(.5); k.sendall(f[40_000_000:]); a = k.recv(4096); check("an upload lives through a crash", a[:12] == b"HTTP/1.1 200" and (B.lib / "Slow" / "a.mp3").read_bytes() == big, a[:200]); k.close(); check("and leaves nothing else", until(lambda: not staged()))
names = []
def up(i): names.append(B.ask("POST", "/api/library/upload", form(("bookName", None, f"P{i % 4}".encode()), ("files", "a.mp3", A)), H)[0])
ts = [threading.Thread(target=up, args=(i,)) for i in range(8)]; [t.start() for t in ts]; [t.join() for t in ts]; check("eight at once, two for each name", sorted(names) == [200] * 4 + [409] * 4 and not staged(), names)
for kind in ("rust", "blood"):
    s = Server(kind, min_download_free_gib=9_000_000); i = books(s)["Old"]; s.o = s.ask("GET", f"/api/books/{i}/download")[::2]; globals()["full" + kind] = s.o; s.stop()
check(f"a full disk stops Rust ({fullrust[0]}), but no download here", fullrust[0] == 507 and fullblood[0] == 200 and zipfile.ZipFile(io.BytesIO(fullblood[1])).testzip() is None, (fullrust, fullblood[0]))
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
