"""Many listeners for a long time: nothing may be lost, nothing may leak. Blood only; Rust can be given to compare memory.
Usage: python3 verify_soak.py SERVER SCRATCH_DIR [MINUTES=20] [KILL_EVERY=120 seconds, 0 for never]"""
import atexit, collections, http.client, json, os, pathlib, random, re, signal, socket, sqlite3, subprocess, sys, threading, time, zipfile
exe, work, MIN, KILL = sys.argv[1], pathlib.Path(sys.argv[2]).resolve(), float((sys.argv + ["20"] * 3)[3]), int(sys.argv[4]) if len(sys.argv) > 4 else 120
lib = work / "library"; lib.mkdir(parents=True); (work / "bin").mkdir(); PW = "correct horse battery"; good = bad = 0; r = random.Random(2)
import shutil; [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
t = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=60", "-b:a", "32k", str(t)], check=True); tone = t.read_bytes()
def shelve(i):
    d = lib / f"Author {i % 40}" / f"Book {i:03}"; d.mkdir(parents=True, exist_ok=True)
    for k in range(1 + i % 3): (d / f"{k}.mp3").write_bytes(tone + os.urandom(500))
    if i % 5 == 0:
        with zipfile.ZipFile(d / "book.epub", "w") as z: z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile full-path='o.opf'/></rootfiles></container>"); z.writestr("o.opf", "<package><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>"); z.writestr("a.xhtml", "<html><body>" + "<p>words and more words</p>" * 400 + "</body></html>")
for i in range(300): shelve(i)
with socket.socket() as k: k.bind(("127.0.0.1", 0)); PORT = k.getsockname()[1]
(work / "c").write_text(f"port = {PORT}\nlibrary_root = {lib}\ndata_dir = {work / 'data'}\nlibation_auto_refresh_hours = 0\nmax_concurrent_book_downloads = 4\n"); log = open(work / "log", "w")
p = subprocess.Popen([exe], env={"PATH": str(work / "bin"), "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(work / "c"), "OPERALIBRE_TEST_FAULTS": "1"}, cwd=work, stdout=log, stderr=log); atexit.register(lambda: p.poll() is None and (p.terminate(), p.wait(30)))
def ask(m, path, b=None, tok=None, h={}, read=None, raw=None):
    c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
    try:
        c.request(m, path, raw if raw is not None else json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {tok}"} if tok else {}), **h}); x = c.getresponse()
        d = x.read() if read is None else x.read(read); return x.status, json.loads(d) if d and read is None and "json" in x.getheader("content-type", "") and not x.getheader("content-encoding") else d, {k.lower(): v for k, v in x.getheaders()}
    finally: c.close()
for _ in range(1200):
    try:
        if ask("GET", "/api/health")[1]["ready"]: break
    except OSError: pass
    time.sleep(.05)
owner = ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]; books = ask("GET", "/api/books", tok=owner)[1]
for i in range(6): ask("POST", "/api/users", {"username": f"u{i}", "password": PW}, owner)
def tree(pid):
    out = [pid]
    try: tasks = list(pathlib.Path(f"/proc/{pid}/task").iterdir())
    except OSError: return []
    for t in tasks:
        try: out += [q for x in (t / "children").read_text().split() for q in tree(int(x))]
        except OSError: pass
    return out
def is_own(q):
    try: return os.readlink(f"/proc/{q}/exe") == os.path.realpath(exe)
    except OSError: return False  # a program it ran has just ended
def own(): return [q for q in tree(p.pid) if is_own(q)]
def gauge():
    m = f = th = 0
    for q in own():
        try: s = pathlib.Path(f"/proc/{q}/status").read_text(); m += int(re.search(r"RssAnon:\s+(\d+)", s)[1]) / 1024; th += int(re.search(r"Threads:\s+(\d+)", s)[1]); f += len(os.listdir(f"/proc/{q}/fd"))
        except (OSError, TypeError): pass
    return m, f, th
done = collections.Counter(); wrong = []; slow = []; over = threading.Event(); places = {}
def listener(n):
    q = random.Random(n); name = f"u{n % 6}"; tok = ask("POST", "/api/auth/login", {"username": name, "password": PW})[1]["token"]; tag = None; mine = [b for i, b in enumerate(books) if i % 12 == n]
    while not over.is_set():
        b = q.choice(mine); k = q.random(); t = q.choice(b["tracks"])["id"]; began = time.time(); what = ""; fine = (200,)
        try:
            if k < .30:
                # Its own books only, so the last place it was told is the one that has to be there.
                what = "save"; at = round(q.uniform(0, 55), 2); s, d, _ = ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": t, "positionSeconds": at, "intentionalSeek": True}, tok)
                if s == 200 and d.get("accepted", True): places[name, b["id"]] = (d["trackId"], d["positionSeconds"])
            elif k < .40: what = "list"; s, d, h = ask("GET", "/api/books", tok=tok, h={"Accept-Encoding": "gzip", **({"If-None-Match": tag} if tag else {})}); tag = h.get("etag", tag); fine = (200, 304, 503)
            elif k < .55:
                what = "place"; s, d, _ = ask("GET", f"/api/books/{b['id']}/progress", tok=tok); want = places.get((name, b["id"]))
                if s == 200 and want and (d is None or (d["trackId"], d["positionSeconds"]) != want): wrong.append(("lost place", name, b["title"], want, d))
            elif k < .67: what = "stream"; a = q.randrange(100_000); s, d, _ = ask("GET", f"/api/books/{b['id']}/tracks/{t}/stream", tok=tok, h={"Range": f"bytes={a}-"}, read=q.choice([None, 1000, 60_000])); fine = (206,)
            elif k < .72: what = "book"; s, d, _ = ask("GET", f"/api/books/{b['id']}", tok=tok)
            elif k < .76: what = "stats"; s, d, _ = ask("GET", q.choice(["/api/profile/stats", "/api/profile/sessions", "/api/profile/completions", "/api/activity/finishes"]), tok=tok); fine = (200, 404)
            elif k < .79: what = "clip"; s, d, _ = ask("POST", f"/api/books/{b['id']}/clips", {"startSeconds": 1, "endSeconds": 9}, tok); fine = (200, 201, 400, 409, 422)
            elif k < .82: what = "download"; s, d, _ = ask("GET", f"/api/books/{b['id']}/download", tok=tok, read=q.choice([None, 5000])); fine = (200, 429)
            elif k < .85: what = "cover"; s, d, _ = ask("GET", f"/api/books/{b['id']}/cover", tok=tok); fine = (200, 404)
            elif k < .88: what = "sign in again"; ask("POST", "/api/auth/logout", tok=tok); s, d, _ = ask("POST", "/api/auth/login", {"username": name, "password": PW}); tok = d["token"]
            elif k < .91:
                what = "rude"; c = socket.create_connection(("127.0.0.1", PORT), 20); c.sendall(q.choice([b"GET /api/books HTTP/1.1\r\nHost: a\r\nAuth", os.urandom(400), b"POST /api/auth/login HTTP/1.1\r\nHost: a\r\nContent-Length: 900\r\n\r\n{", f"GET /api/books HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {tok}\r\n\r\n".encode() * 9])); q.random() < .5 and c.recv(200); c.close(); s = 200
            elif k < .93 and n == 0: what = "edit"; s, d, _ = ask("PUT", f"/api/books/{b['id']}/metadata", {"title": b["title"], "description": f"d{q.random()}", "genres": []}, owner)
            elif k < .935 and n == 0: what = "rescan"; shelve(300 + q.randrange(4)); s, d, _ = ask("POST", "/api/library/rescan", tok=owner); fine = (200, 409, 503)
            else: what = "health"; s, d, _ = ask("GET", "/api/health")
            if s not in fine: wrong.append((what, s, str(d)[:200], round(time.time() - T0)))
        except (OSError, http.client.HTTPException) as e:
            if what != "rude": wrong.append((what, repr(e)[:200], round(time.time() - T0)))
        done[what] += 1
        if what != "rude" and time.time() - began > 5: slow.append((what, round(time.time() - began, 1), round(time.time() - T0)))
        time.sleep(q.expovariate(20))
T0 = time.time(); ts = [threading.Thread(target=listener, args=(n,), daemon=True) for n in range(12)]; [x.start() for x in ts]; seen = []; kills = 0; last = time.time()
while time.time() - T0 < MIN * 60:
    time.sleep(5); seen.append(gauge())
    if len(seen) % 24 == 0: print(f"     {(time.time() - T0) / 60:4.1f} min: {sum(done.values())} requests, {seen[-1][0]:.0f} MB, {seen[-1][1]} files open, {seen[-1][2]} threads, {len(wrong)} wrong", flush=True)
    if KILL and time.time() - last > KILL:
        last = time.time(); q = own()
        if len(q) >= 3: os.kill(q[-1], signal.SIGKILL); kills += 1
over.set(); [x.join(90) for x in ts]; time.sleep(3)
print("     " + ", ".join(f"{k} {v}" for k, v in done.most_common())); print(f"     {kills} request handlers killed on purpose")
near = lambda w: KILL and w[0] != "lost place"  # a killed handler may cost what it was working on, never a place
check(f"every place told is there ({len(places)})", not [w for w in wrong if w[0] == "lost place"], [w for w in wrong if w[0] == "lost place"][:3])
costs = [w for w in wrong if w[0] != "lost place"]; check(f"requests go wrong only when a handler is killed ({len(costs)})", len(costs) <= kills * 12 if KILL else not costs, costs[:6])
check("no request took over five seconds", not slow, slow[:6])
final = {}; toks = {f"u{i}": ask("POST", "/api/auth/login", {"username": f"u{i}", "password": PW})[1]["token"] for i in range(6)}
lost = [(k, v, d) for k, v in places.items() if (d := ask("GET", f"/api/books/{k[1]}/progress", tok=toks[k[0]])[1]) is None or (d["trackId"], d["positionSeconds"]) != v]; check("and still at the end", not lost, lost[:3])
third = len(seen) // 3; early, late = ([sorted(x[i] for x in part)[len(part) // 2] for i in range(3)] for part in (seen[third:2 * third], seen[2 * third:]))
print(f"     middle third {early[0]:.0f} MB, {early[1]} files, {early[2]} threads; last third {late[0]:.0f} MB, {late[1]} files, {late[2]} threads"); check("memory does not grow", late[0] < early[0] * 1.15 + 10, (early, late)); check("nor open files", late[1] <= early[1] + 12, (early, late)); check("nor threads", late[2] <= early[2] + 6, (early, late))
p.terminate(); p.wait(30); time.sleep(1); d = sqlite3.connect(work / "data/operalibre.db"); check("the database is sound", d.execute("PRAGMA integrity_check").fetchone()[0] == "ok"); d.close()
left = [f.name for f in (work / "data").rglob("*") if "operalibre-" in f.name and f.suffix in (".zip", ".m4a")]; check("no half-made files are left", not left, left[:5])
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
