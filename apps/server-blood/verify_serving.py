"""The shortcuts that make serving fast must never show: kept sign-ins, kept packed listings, direct streams to the handler.
Usage: python3 verify_serving.py BLOOD_SERVER SCRATCH_DIR"""
import atexit, collections, concurrent.futures as cf, ctypes, gzip, http.client, json, os, pathlib, socket, subprocess, sys, threading, time
exe, work = sys.argv[1], pathlib.Path(sys.argv[2]); lib = work / "library"; lib.mkdir(parents=True); good = bad = 0; PW = "correct horse battery"
def check(name, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", name, "" if ok else str(note)[:400], flush=True)
for i in range(400): d = lib / f"Author {i % 9}" / f"Book {i:03}"; d.mkdir(parents=True); (d / "a.mp3").write_bytes(b"\xff\xfb\x90\x00" + os.urandom(3000)); (d / "b.mp3").write_bytes(b"\xff\xfb\x90\x00" + os.urandom(3000))
(lib / "Big").mkdir(); (lib / "Big" / "big.mp3").write_bytes(os.urandom(5_000_000))
for n in ("web", "other"): (work / n).mkdir(); (work / n / "index.html").write_text(n * 20000)
(work / "c").write_text(f"port = 0\nlibrary_root = {lib}\ndata_dir = {work / 'data'}\nweb_dist_dir = {work / 'web'}\n"); log = open(work / "log", "w")
p = subprocess.Popen([exe], env={"PATH": "/none", "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(work / "c"), "OPERALIBRE_TEST_FAULTS": "1"}, stdout=log, stderr=log); atexit.register(lambda: p.poll() is None and (p.terminate(), p.wait(20)))
port = None
while not port: t = (work / "log").read_text(); port = int(t.split("listening on ")[1].split("\n")[0].rsplit(":", 1)[1]) if "listening on " in t and t.endswith("\n") else None; time.sleep(.02)
def ask(m, path, b=None, tok=None, c=None, **h):
    k = c or http.client.HTTPConnection("127.0.0.1", port, timeout=60); k.request(m, path, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {tok}"} if tok else {}), **{a.replace("_", "-"): v for a, v in h.items()}}); r = k.getresponse(); d = r.read(); hd = {a.lower(): v for a, v in r.getheaders()}
    if not c: k.close()
    if hd.get("content-encoding") == "gzip": d = gzip.decompress(d)
    return r.status, json.loads(d) if d and "json" in hd.get("content-type", "") else d, hd
while not ask("GET", "/api/health")[1]["ready"]: time.sleep(.05)
own = ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]; books = ask("GET", "/api/books", tok=own)[1]; ids = [b["id"] for b in books]; GZ = {"Accept_Encoding": "gzip"}; check("the library is there", len(books) == 401)
# Kept sign-ins.
st, u, _ = ask("POST", "/api/users", {"username": "bob", "password": PW}, own); uid = u.get("id") or u["user"]["id"]
login = lambda pw=PW: ask("POST", "/api/auth/login", {"username": "bob", "password": pw}); bob = login()[1]["token"]
check("a second account sees every book", len(ask("GET", "/api/books", tok=bob, **GZ)[1]) == 401 and len(ask("GET", "/api/books", tok=bob, **GZ)[1]) == 401)
st, d, _ = ask("PUT", f"/api/users/{uid}/book-access", {"allowedBookIds": ids[:3]}, own)
check("access was limited", st == 200, (st, d)); got = ask("GET", "/api/books", tok=bob, **GZ); check("and holds for the very next request, packed or not", len(got[1]) == 3 == len(ask("GET", "/api/books", tok=bob)[1]) and ask("GET", f"/api/books/{ids[9]}", tok=bob)[0] == 404, len(got[1]))
check("accounts do not share listings", len(ask("GET", "/api/books", tok=own, **GZ)[1]) == 401)
ask("GET", "/api/auth/me", tok=bob); st, _, _ = ask("POST", "/api/auth/logout", tok=bob); check("a signed-out token stops at once", st == 200 and ask("GET", "/api/auth/me", tok=bob)[0] == 401 and ask("GET", "/api/books", tok=bob)[0] == 401)
bob = login()[1]["token"]; ask("GET", "/api/auth/me", tok=bob); st, d, _ = ask("DELETE", f"/api/users/{uid}", tok=own); check("a deleted account's token stops at once", st in (200, 204) and ask("GET", "/api/auth/me", tok=bob)[0] == 401, (st, d))
# A new web app takes the place of the old one in one step, which may fall between choosing a file and opening it.
swap, seen, done = ctypes.CDLL(None).renameat2, collections.Counter(), threading.Event()
def reload():
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    while not done.is_set(): st, d, _ = ask("GET", "/", c=c); seen[st if len(d) > 9999 else f"{st}, not the page"] += 1
T = [threading.Thread(target=reload) for _ in range(4)]; [x.start() for x in T]; end = time.time() + 6
while time.time() < end: assert swap(-100, bytes(work / "web"), -100, bytes(work / "other"), 2) == 0; time.sleep(.005)
done.set(); [x.join() for x in T]; check("everyone gets the page while the web app is replaced again and again", set(seen) == {200}, dict(seen))
# Kept listings.
b = books[7]; t = b["tracks"][0]["id"]; stale = []
for i in range(1, 61):
    a = ask("GET", "/api/books", tok=own, **GZ); want = ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": t, "positionSeconds": i / 100}, own)[1]["updatedAt"]
    st, z, _ = ask("GET", "/api/books", tok=own, If_None_Match=a[2]["etag"], **GZ); pos = st == 200 and next(x for x in z if x["id"] == b["id"])["progress"]["updatedAt"]
    if pos != want: stale.append((i, st, pos))
check("60 saves: each shows in the next listing, never an old one", not stale, stale[:3])
g, n = ask("GET", "/api/books", tok=own, **GZ), ask("GET", "/api/books", tok=own); check("packed and plain say the same, under one tag", g[1] == n[1] and g[2]["etag"] == n[2]["etag"] and "accept-encoding" in n[2]["vary"].lower() + g[2]["vary"].lower(), (g[2], n[2]))
h = ask("HEAD", "/api/books", tok=own, **GZ); check("HEAD has no body and the plain length", h[0] == 200 and h[1] == b"" and h[2]["etag"] == g[2]["etag"], h[2])
pg = ask("GET", "/api/books?limit=5", tok=own, **GZ); again = ask("GET", "/api/books?limit=5", tok=own, **GZ); check("pages keep their cursor when served again", pg[2]["x-next-cursor"] == again[2]["x-next-cursor"] and pg[1] == again[1] and len(pg[1]) == 5)
# More clients than streams.
def loop(i, n=25): c = http.client.HTTPConnection("127.0.0.1", port, timeout=60); return [ask("GET", ("/api/books", "/api/auth/me", "/api/health", f"/api/books/{ids[i]}")[(i + k) % 4], tok=own, c=c)[0] for k in range(n)]
t0 = time.time(); c = collections.Counter(x for r in cf.ThreadPoolExecutor(120).map(loop, range(120)) for x in r); check(f"120 clients at once, 3000 mixed requests: all answered ({time.time()-t0:.1f} s)", c == {200: 3000}, c)
# Players and pages that stop reading, for longer than an idle connection may last.
big = books[[b["title"].lower() for b in books].index("big")]["tracks"][0]["streamUrl"]; slow = []; paused = time.time()
for i in range(12): k = socket.create_connection(("127.0.0.1", port)); k.settimeout(20); k.sendall(f"GET {big if i % 2 else '/api/books'} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {own}\r\n\r\n".encode()); slow.append(k)
time.sleep(.5); t0 = time.time(); r = [ask("GET", "/api/health")[0] for _ in range(100)]; check(f"12 stalled readers do not hold up others ({(time.time()-t0)*10:.1f} ms each)", set(r) == {200} and time.time() - t0 < 3 and ask("GET", "/api/books", tok=own)[0] == 200)
def drain(k):
    d = b""
    while b"\r\n\r\n" not in d: d += k.recv(65536)
    h, _, d = d.partition(b"\r\n\r\n"); L = int(next(x for x in h.lower().split(b"\r\n") if x.startswith(b"content-length")).split(b":")[1]); d = bytearray(d)
    while len(d) < L:
        x = k.recv(65536)
        if not x: return f"cut off at {len(d)} of {L}"
        d += x
    return bytes(d) == (lib / "Big" / "big.mp3").read_bytes() if L == 5_000_000 else len(json.loads(bytes(d))) == 401
# Two requests sent together, and a body that arrives in pieces.
k = socket.create_connection(("127.0.0.1", port)); k.settimeout(10); k.sendall(b"GET /api/health HTTP/1.1\r\nHost: a\r\n\r\n" * 5); d = b""
while d.count(b'"ok":true') < 5: d += k.recv(65536)
check("five requests in one packet get five answers", d.count(b"HTTP/1.1 200") == 5); body = json.dumps({"trackId": t, "positionSeconds": .9}).encode(); k.sendall(f"PUT /api/books/{b['id']}/progress HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {own}\r\nContent-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n".encode()); [(time.sleep(.05), k.sendall(body[i:i+9])) for i in range(0, len(body), 9)]; check("a body in pieces arrives whole", b"200 OK" in k.recv(65536))
# The handler dies under all of this.
end = time.time() + 8; wrong = collections.Counter(); seen = collections.Counter()
def go(i):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    while time.time() < end:
        r = ask("GET", ("/api/books", "/api/auth/me", f"/api/books/{ids[i]}", books[-1 - i % 3]["tracks"][0]["streamUrl"])[i % 4], tok=own, c=c, **(GZ if i % 2 else {})); seen[r[0]] += 1
        if r[0] != 200: wrong[(i % 4, r[0])] += 1
T = [threading.Thread(target=go, args=(i,)) for i in range(40)]; [x.start() for x in T]; n = 0
while time.time() < end - 1: n += ask("GET", "/api/health", x_test_fault="trap")[0] == 500; time.sleep(.7)
[x.join() for x in T]; check(f"{n} crashes among 40 busy clients: only the culprits fail ({sum(seen.values())} answers)", n > 2 and not wrong, wrong)
time.sleep(max(0, 80 - (time.time() - paused))); got = [drain(k) for k in slow]; check("the stalled readers get all of it, 80 seconds and several crashes later", got == [True] * 12, got)
check("the server still answers", ask("GET", "/api/health")[1]["ready"]); print(f"serving checks: {good} ok, {bad} failed"); sys.exit(bad > 0)
