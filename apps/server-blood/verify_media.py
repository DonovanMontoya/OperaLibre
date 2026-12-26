"""Drive a running Blood server over raw HTTP and check media responses against the file bytes.
Usage: python3 -I verify_media.py SERVER_BINARY SCRATCH_DIR"""
import http.client, json, os, re, select, shutil, pathlib, random, subprocess, sys, threading, time, hashlib, socket
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); from processes import busy, kids, opened
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
exe, work = sys.argv[1], pathlib.Path(sys.argv[2]); lib = work / "library"; lib.mkdir(parents=True, exist_ok=True)
r = random.Random(7); data = r.randbytes(5_000_001); (lib / "book.m4b").write_bytes(data); (lib / "empty.mp3").write_bytes(b"")
(lib / "Disc 1").mkdir(exist_ok=True); (work / "secret.txt").write_text("secret")
for n, t in (("link.m4b", lib / "book.m4b"), ("out.m4b", work / "secret.txt")):
    if not (lib / n).is_symlink(): (lib / n).symlink_to(t)
shutil.rmtree(work / "media-data", ignore_errors=True)
(work / "server.config").write_text(f"port = 0\nlibrary_root = {lib}\ndata_dir = {work / 'media-data'}\n")
def few_files(most):
    """256 open files is what a Mac starts a program with, which may ask for more."""
    if os.name == "nt": return {}
    import resource; return {"preexec_fn": lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (256, most or resource.getrlimit(resource.RLIMIT_NOFILE)[1]))}
def everyone(pid): return [pid] + [x for k in kids(pid) for x in everyone(k)]
def spent(): return sum(map(busy, everyone(p.pid)))
def small():
    """A socket for somebody who takes nothing. It holds little."""
    s = socket.socket()
    if sys.platform == "darwin": s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
    return s
def held(): return sum(map(opened, everyone(p.pid)))
def start(most=0):
    p = subprocess.Popen([exe], env={"PATH": MEDIA, "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(work / "server.config")}, stderr=subprocess.PIPE, text=True, **few_files(most))
    return p, int(p.stderr.readline().rsplit(":", 1)[1])
p, port = start(); good = bad = 0
def check(name, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok
    if not ok: print("FAIL", name, note)
TOKEN = ""
def get(path, headers={}, method="GET", c=None):
    headers = {"Authorization": f"Bearer {TOKEN}", **headers}
    k = c or http.client.HTTPConnection("127.0.0.1", port, timeout=20); k.request(method, path, headers=headers)
    x = k.getresponse(); b = x.read()
    if not c: k.close()
    return x, b
def resumed(sock, expected, timeout=20):
    """The first paused client asked for Connection: close. Read to EOF, including any extra bytes."""
    deadline = time.monotonic() + timeout
    response = bytearray()
    while len(response) <= len(expected) + 65536:
        remaining = deadline - time.monotonic()
        if remaining <= 0: return False, "response timed out"
        try:
            sock.settimeout(remaining)
            part = sock.recv(1 << 20)
        except OSError as e: return False, repr(e)
        if not part:
            head, separator, body = response.partition(b"\r\n\r\n")
            ok = bool(separator) and head.startswith(b"HTTP/1.1 200 ") and body == expected
            return ok, f"{head[:40]!r}, {len(body)} of {len(expected)} body bytes"
        response.extend(part)
    return False, "oversized response"
try:
    k = http.client.HTTPConnection("127.0.0.1", port, timeout=20); k.request("POST", "/api/auth/setup", json.dumps({"username": "a", "password": "correct horse battery"}), {"Content-Type": "application/json"}); TOKEN = json.loads(k.getresponse().read())["token"]; k.close()
    k = http.client.HTTPConnection("127.0.0.1", port, timeout=20); k.request("GET", "/api/books/x/tracks/y/stream"); check("media needs a session", k.getresponse().status == 401); k.close()
    for _ in range(200):
        if json.loads(get("/api/health")[1])["ready"]: break
        time.sleep(.05)
    TRACK = {t["fileName"]: t["streamUrl"] for b in json.loads(get("/api/books")[1]) for t in json.loads(get(f"/api/books/{b['id']}")[1])["tracks"]}; BOOK, EMPTY = TRACK["book.m4b"], TRACK.get("empty.mp3")
    n = len(data); st = os.stat(lib / "book.m4b"); tag = f'"{n:x}-{st.st_mtime_ns:x}-0"'
    x, b = get(BOOK)
    check("whole file", x.status == 200 and b == data and x.getheader("content-type") == "audio/mp4" and x.getheader("accept-ranges") == "bytes" and x.getheader("etag") == tag, str(x.getheaders()))
    x, b = get(BOOK, method="HEAD"); check("HEAD", x.status == 200 and x.getheader("content-length") == str(n) and b == b"")
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    for i in range(400):
        a = r.randrange(n); z = min(n - 1, a + r.choice([0, 1, 100, 65535, 300000])); kind = i % 3
        h = [f"bytes={a}-{z}", f"bytes={a}-", f"bytes=-{n-a}"][kind]; e = z if kind == 0 else n - 1
        if kind and n - a > 400000: continue
        x, b = get(BOOK, {"Range": h}, c=c)
        check(h, x.status == 206 and b == data[a:e+1] and x.getheader("content-range") == f"bytes {a}-{e}/{n}", f"{x.status} {x.getheaders()}")
    for h, want in ((f"bytes={n}-", 416), ("bytes=-0", 416), ("bytes=5-2", 200), ("bytes=0-1,4-5", 200), ("items=0-1", 200)):
        x, b = get(BOOK, {"Range": h}, c=c); check(h, x.status == want and (b == data if want == 200 else x.getheader("content-range") == f"bytes */{n}"), str(x.status))
    for v, want in ((tag, 206), ('"other"', 200), ("W/" + tag, 200)):
        x, b = get(BOOK, {"Range": "bytes=0-9", "If-Range": v}, c=c); check(f"If-Range {v}", x.status == want, str(x.status))
    c.close()
    if EMPTY: x, b = get(EMPTY); check("empty file", x.status == 200 and b == b"" and x.getheader("content-length") == "0")
    if EMPTY: x, b = get(EMPTY, {"Range": "bytes=0-"}); check("range of empty file", x.status == 416)
    check("links are no tracks", not {"link.m4b", "out.m4b"} & set(TRACK), TRACK)
    # Files are only given out as tracks of a book that the listener may open, never by their path.
    for bad_path in ("/media/book.m4b", "/media/link.m4b", "/media/out.m4b", "/media/../secret.txt", "/media/", "/media/Disc%201", "/media/none.mp3", "/nope"):
        x, b = get(bad_path); check(bad_path, x.status == 404 and b"secret" not in b, str(x.status))
    x, b = get(BOOK, method="POST"); check("POST", x.status == 404)
    s = socket.create_connection(("127.0.0.1", port)); s.sendall(b"GET /api/health HTTP/1.1\r\nHost: a\r\n\r\n" * 3); time.sleep(.3)
    check("pipelined requests", s.recv(65536).count(b"HTTP/1.1 200") == 3); s.close()
    s = socket.create_connection(("127.0.0.1", port)); s.sendall(b"GET / HTTP/1.1\r\nX: " + b"a" * 40000); s.settimeout(5)
    try: got = s.recv(100)
    except ConnectionResetError: got = b"431 reset"
    check("oversized head", b"431" in got, repr(got)); s.close()
    for _ in range(30): s = socket.create_connection(("127.0.0.1", port)); s.sendall(f"GET {BOOK} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {TOKEN}\r\n\r\n".encode()); s.recv(10); s.close()
    ok = []; t0 = time.time()
    def stream():
        for _ in range(5): ok.append(get(BOOK)[1] == data)
    ts = [threading.Thread(target=stream) for _ in range(40)]; [t.start() for t in ts]; [t.join() for t in ts]; dt = time.time() - t0
    check("40 parallel streams", len(ok) == 200 and all(ok)); print(f"200 full downloads over 40 clients: {200*n/dt/1e6:.0f} MB/s")
    idle = [socket.create_connection(("127.0.0.1", port)) for _ in range(40)]; time.sleep(.3)
    try: x, b = get("/api/health"); check("40 idle clients do not block others", x.status == 200)
    except Exception as e: check("40 idle clients do not block others", False, repr(e))
    extra = [socket.create_connection(("127.0.0.1", port)) for _ in range(60)]; time.sleep(.3)
    try:
        k = http.client.HTTPConnection("127.0.0.1", port, timeout=5); k.request("GET", "/api/health"); check("100 idle clients do not block others", k.getresponse().status == 200)
    except Exception as e: check("100 idle clients do not block others", False, repr(e))
    [s.close() for s in idle + extra]; time.sleep(.5); usual = held()
    # Both ends are here, and what players have not taken yet fills the memory a Mac has for all its connections, 113 MB on a small
    # one, of which 67 are gone by now. Then nobody gets an answer. More than 115 was too many for the server itself once.
    paused, players = [], 60 if sys.platform == "darwin" else 400
    def network(): return sum(int(x) for x in re.findall(r"(\d+) KB allocated to network", subprocess.run(["netstat", "-m"], capture_output=True, text=True).stdout)) / 1024
    for i in range(players):
        if sys.platform == "darwin" and i in (0, 1, 5, 20, 40): time.sleep(.5); print(f"     {i} paused players: {network():.0f} MB of network memory", flush=True)
        close = "Connection: close\r\n" if i == 0 else ""
        s = small()
        s.settimeout(20)
        s.connect(("127.0.0.1", port))
        s.sendall(f"GET {BOOK} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {TOKEN}\r\n{close}\r\n".encode())
        paused.append(s)
    time.sleep(1); c0 = spent(); t0 = time.time()
    try: x, b = get(BOOK)
    except TimeoutError: print(subprocess.run(["netstat", "-m"], capture_output=True, text=True).stdout[:1500]); raise
    took = time.time() - t0; time.sleep(2); used = spent() - c0
    check(f"{players} paused players do not block others", b == data and took < 1, f"{took:.2f}s"); check("paused players cost no CPU", used < 0.3, f"{used:.2f}s in 2s")
    check("a paused player resumes intact", *resumed(paused[0], data))
    [s.close() for s in paused]; time.sleep(.5)
    time.sleep(.5); fds = held(); check("no leaked descriptors", fds < usual + (60 if os.name == "nt" else 10), (fds, usual))  # Each worker on Windows keeps a few of its own.
    check("still running", p.poll() is None)
finally: p.kill(); p.wait()
if os.name != "nt":
    # The same where it cannot have more files.
    while True:
        try: socket.create_connection(("127.0.0.1", port), 1).close(); time.sleep(.05)
        except OSError: break
    p, port = start(256)
    try:
        def timely(path):
            k = http.client.HTTPConnection("127.0.0.1", port, timeout=10); t0 = time.time()
            try: k.request("GET", path, headers={"Authorization": f"Bearer {TOKEN}"}); return k.getresponse().read(), time.time() - t0
            except OSError as e: return repr(e), time.time() - t0
            finally: k.close()
        for _ in range(100):
            if b'"ready":true' in timely("/api/health")[0]: break
            time.sleep(.05)
        idle = [socket.create_connection(("127.0.0.1", port), 10) for _ in range(100)]; time.sleep(1.2); idle += [socket.create_connection(("127.0.0.1", port), 10) for _ in range(250)]
        b, took = timely("/api/health"); check("with more idle clients than files, another is served", b'"ok"' in b if isinstance(b, bytes) else False, (b, took)); time.sleep(1.2)
        b, took = timely(BOOK); check("and gets a book", b == data and took < 3, (b[:80], took)); [s.close() for s in idle]; time.sleep(.5); paused = []
        for _ in range(300):
            s = small(); s.setblocking(False); s.connect_ex(("127.0.0.1", port)); paused.append(s)
        for s in paused:
            try: select.select([], [s], [], 1); s.send(f"GET {BOOK} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {TOKEN}\r\n\r\n".encode())
            except OSError: pass
        time.sleep(1); c0 = spent(); time.sleep(2); used = spent() - c0
        check("more players than files cost no CPU while they wait", used < .5, f"{used:.2f}s in 2s"); [s.close() for s in paused]; time.sleep(.5)
        b, took = timely(BOOK); check("once they are gone it serves again", b == data and took < 3, (b[:80], took, sys.platform == "darwin" and subprocess.run(["netstat", "-m"], capture_output=True, text=True).stdout[-600:])); check("still running with few files", p.poll() is None)
    finally: p.kill(); p.wait()
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
