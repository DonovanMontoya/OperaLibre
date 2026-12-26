"""Attacks that once worked on this server, found by a second reader on 2026-12-24, and what lies near them. Where the Rust
server refuses the same, both have to; where it does not, only this one is asked.
Usage: python3 verify_safety.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, contextlib, http.client, io, itertools, json, os, pathlib, re, select, shutil, socket, stat, subprocess, sys, threading, time, zipfile
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); good = bad = 0; PW = "correct horse battery"; WINDOWS = os.environ.get("BLOOD_ON") == "windows"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
def epub(words):
    o = io.BytesIO()
    with zipfile.ZipFile(o, "w") as z:
        z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile media-type='x' full-path='c.opf'/></rootfiles></container>")
        z.writestr("c.opf", "<package><metadata/><manifest><item id='c0' href='t.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='c0'/></spine></package>"); z.writestr("t.xhtml", f"<html><body><p>{words * 60}</p></body></html>")
    return o.getvalue()
class Server:
    def __init__(s, kind, name, more="", web=None, owner=True):
        s.kind, s.home, s.tok, s.media = kind, work / f"{name}-{kind}", None, None; s.home.mkdir(); s.lib = s.home / "library"; s.data = s.home / "data"
        for n in ("Open", "Closed"): (s.lib / n).mkdir(parents=True); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=9", "-b:a", "16k", "-metadata", f"album={n}", str(s.lib / n / f"{n}.mp3")], check=True); (s.lib / n / f"{n}.epub").write_bytes(epub(f"SECRET of {n}. ")); (s.lib / n / "extra.pdf").write_bytes(b"%PDF-1.4 SECRET of " + n.encode()); (s.lib / n / "page.html").write_text("<script src=x.js></script>")
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        s.conf = s.home / "server.config"; s.conf.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.data}\nlibation_auto_refresh_hours = 0\n{more}" + (f"web_dist_dir = {web}\n" if web else "")); atexit.register(s.stop); s.start()
        if owner: st, d, _ = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}); assert st == 200, d; s.tok, s.media = d["token"], d["mediaToken"]
    def start(s):
        wide = os.umask(0o002); s.log = open(s.home / "log", "a"); s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.conf), "OPERALIBRE_TEST_FAULTS": "1"}, cwd=s.home, stdout=s.log, stderr=s.log); os.umask(wide)
        for _ in range(1200):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        sys.exit(f"{s.kind} did not start: {(s.home / 'log').read_text()[-900:]}")
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def ask(s, *a, **k):
        # Rust may refuse by the head alone. Windows drops that answer now and then when the body still comes. Blood reads it first.
        for _ in range(4 if s.kind == "rust" else 0):
            try: return s.once(*a, **k)
            except ConnectionAbortedError: pass
        return s.once(*a, **k)
    def once(s, m, p, b=None, tok=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); t = tok if tok is not None else s.tok; b = json.dumps(b) if isinstance(b, (dict, list)) else b
        c.request(m, p, b, {k: v for k, v in {**({"Content-Type": "application/json"} if b is not None else {}), **({"Authorization": f"Bearer {t}"} if t else {}), **h}.items() if v is not None}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d), d
        except ValueError: return x.status, d.decode("utf8", "replace"), d
    def person(s, name, pw="password number 0", **more): s.ask("POST", "/api/users", {"username": name, "password": pw, **more}); d = s.ask("POST", "/api/auth/login", {"username": name, "password": pw}, "")[1]; return d["user"]["id"], d["token"], d["mediaToken"]
page = work / "web"; page.mkdir(); (page / "index.html").write_text("<title>app</title>"); (page / ".env").write_text("SECRET=1"); (page / ".well-known").mkdir(); (page / ".well-known" / "x.json").write_text('{"seen":1}'); (page / "sub").mkdir(); (page / "sub" / ".git").write_text("SECRET")
S = R, B = [Server(k, "main") for k in ("rust", "blood")]

# A listener who may open one book gets nothing at all of the other, by whatever door.
for s in S:
    s.ids = {b["title"]: b["id"] for b in s.ask("GET", "/api/books")[1]}; s.full = {t: s.ask("GET", f"/api/books/{i}")[1] for t, i in s.ids.items()}; s.reader = s.person("reader", allowedBookIds=[s.ids["Open"]])
def doors(s, title):
    b = s.full[title]; i = b["id"]; t = b["tracks"][0]["id"]; out = ["", "/cover", "/readalong", "/readalong.epub", "/download", "/clips", "/rating", "/progress", "/sync", "/sync/index", "/sync/report", "/chapter-notes", "/gift-inventory", f"/tracks/{t}/stream", f"/tracks/{t}/packet-stream"] + [x for c in b["companions"] for x in (f"/companions/{c['id']}", f"/companions/{c['id']}/entries/t.xhtml", f"/companions/{c['id']}/entries/META-INF/container.xml")]
    return [f"/api/books/{i}{x}" for x in out] + [f"/abs/api/books/{i}{x}" for x in out] + [f"/abs/api/items/{i}{x}" for x in ("", "/cover", "/download", "/play")] + [f"/media/{title}/{n}" for n in (f"{title}.mp3", f"{title}.epub", "page.html", "extra.pdf")]
for how in ("its session", "its media token", "its cookie"):
    leaks, unlike, open_ = [], [], 0
    for title in ("Closed", "Open"):
        for m in ("GET", "HEAD"):
            for p, q in zip(doors(R, title), doors(B, title)):
                o = []
                for s, u in ((R, p), (B, q)):
                    _, tok, media = s.reader; st, _, raw = s.ask(m, u + (f"?token={media}" if how == "its media token" else ""), None, tok if how == "its session" else "", {"Cookie": f"operalibre_session={tok}"} if how == "its cookie" else {}); o.append(st)
                    if title == "Closed" and (st < 400 or b"SECRET" in raw): leaks.append((s.kind, m, u.replace(s.ids[title], "ID"), st))
                open_ += title == "Open" and o[1] == 200
                # Under /abs/api/books/ Rust has only covers and tracks; here the rest is there as well.
                if o[0] != o[1] and not (o[0] == 405 and o[1] == 404) and not (o[0] == 404 and (q.startswith("/abs/api/books/") or o[1] == 401)): unlike.append((m, q.replace(B.ids[title], "ID"), o))
    check(f"nothing of a closed book with {how}", not leaks, leaks[:8]); check(f"both servers say the same there, and {open_} doors of the open one open", not unlike and (open_ > 10 or how != "its session"), unlike[:8])
for p in ("/media/Open/page.html", "/media/", "/media/../data/operalibre.db", "/media/Open/Open.mp3"): check(f"no file by its path, not even for the owner: {p}", B.ask("GET", p)[0] == 404, B.ask("GET", p)[:2])

# Pages of other sites. A browser sends these kinds without asking first.
C = {"username": "ann", "password": PW}
for kind in ("text/plain", "application/x-www-form-urlencoded", "multipart/form-data; boundary=x", "text/json", None, "", "application/jsonx"):
    fresh = [(s, s.ask("POST", p, json.dumps(C), "", {"Content-Type": kind, "Origin": "https://evil.example"})[0]) for p in ("/api/auth/login", "/abs/login", "/api/auth/setup") for s in S]; check(f"a body sent as {kind} signs nobody in", all(st == 415 for _, st in fresh), [(s.kind, st) for s, st in fresh])
    if kind: check(f"and changes nothing sent as {kind}", all(s.ask("PUT", "/api/me/avatar", '{"avatar":"red-fox"}', None, {"Content-Type": kind})[0] == 415 for s in S))
for kind in ("application/json", "Application/JSON; charset=utf-8", "application/vnd.x+json"): check(f"{kind} is taken", [s.ask("POST", "/api/auth/login", json.dumps(C), "", {"Content-Type": kind})[0] for s in S] == [200, 200])
new = [Server(k, "new", owner=False) for k in ("rust", "blood")]
check("a page cannot claim a new server", [s.ask("POST", "/api/auth/setup", json.dumps(C), "", {"Content-Type": "text/plain", "Origin": "https://evil.example"})[0] for s in new] == [415, 415])
N = new[1]
for host in ("evil.example", f"evil.example:{N.port}", "127.0.0.1.evil.example", "127.evil.0.1", "localhost.evil.example", "", "192.168.1.5"): check(f"nor by a name that points here: {host!r}", N.ask("POST", "/api/auth/setup", C, "", {"Host": host, "Origin": f"http://{host}"})[0] in (400, 403))
def late(head, more=b"x" * 3000):
    """The answer that a client gets which sends the rest of its request a moment after the head."""
    k = socket.create_connection(("127.0.0.1", N.port), 5); got = b""
    try:
        k.sendall(head); time.sleep(.03); k.sendall(more); time.sleep(.03); k.sendall(more)
        while part := k.recv(4096): got += part
    except OSError as e: return repr(e), got[:60]
    finally: k.close()
    return got.split(b" ", 2)[1].decode() if got.startswith(b"HTTP/1.1 ") else got[:60]
for name, want, head in (("no host", "400", b"POST /api/auth/login HTTP/1.1\r\nHost: \r\nContent-Length: 6000\r\n\r\n"), ("no length", "411", b"POST /api/auth/login HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n"), ("too long a head", "431", b"GET / HTTP/1.1\r\nHost: a\r\nX: " + b"a" * 40000), ("too long a body", "413", b"POST /api/auth/login HTTP/1.1\r\nHost: a\r\nContent-Length: 900000000\r\n\r\n")):
    got = [late(head) for _ in range(10)]; check(f"a refusal for {name} arrives while the client still sends", got == [want] * 10, got)
check("its owner can", N.ask("POST", "/api/auth/setup", C, "", {"Host": f"LocalHost:{N.port}"})[0] == 200); [s.stop() for s in new]

# Other users of the same computer.
if not WINDOWS:
    def seen(s): return {str(p.relative_to(s.data)): oct(p.stat().st_mode & 0o777) for p in s.data.rglob("*") if p.stat().st_mode & 0o077 and p.name.startswith("operalibre.db")}, oct(s.data.stat().st_mode & 0o777)
    check("the data folder is shut and the database too, whatever the umask", all(seen(s) == ({}, "0o700") for s in S), [seen(s) for s in S]); B.stop(); B.data.chmod(0o755); (B.data / "operalibre.db").chmod(0o644); B.start(); check("a folder left open is shut at the next start", seen(B) == ({}, "0o700"), seen(B))

# Someone with the old password, while it is being reset.
n = itertools.count(1)
def address(): i = next(n); return {"X-Forwarded-For": f"7.{i >> 16 & 255}.{i >> 8 & 255}.{i & 255}"}
for s in S:
    who = s.person("victim"); outlived = tries = 0
    for k in range(25):
        got = []
        def old(wait): time.sleep(wait); st, d, _ = s.ask("POST", "/api/auth/login", {"username": "victim", "password": f"password number {k}"}, "", address()); got.append((st, d["token"] if st == 200 else None))
        T = [threading.Thread(target=old, args=(w,)) for w in (0, .01, .02, .03)]; [t.start() for t in T]; time.sleep(.005); st = s.ask("POST", f"/api/users/{who[0]}/password", {"newPassword": f"password number {k + 1}"})[0]; assert st in (200, 204), st; [t.join() for t in T]
        tries += len(got); outlived += any(t and s.ask("GET", "/api/auth/me", None, t)[0] == 200 for _, t in got)
    check(f"{s.kind}: no session outlives a reset ({tries} sign-ins during 25 resets)", outlived == 0, outlived)
# Many guesses at once cost memory and time for everyone.
def guesses(port, count=60, timeout=30):
    deadline = time.monotonic() + timeout
    def remaining():
        left = deadline - time.monotonic()
        if left <= 0: raise TimeoutError("concurrent sign-ins did not finish")
        return left

    body = json.dumps({"username": "ann", "password": "wrong wrong wrong"}).encode()
    with contextlib.ExitStack() as stack:
        def connection():
            return stack.enter_context(contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=remaining())))
        # Leave each request one byte short so they can all start together without a thread barrier.
        clients = []
        for _ in range(count):
            c = connection()
            c.request("POST", "/api/auth/login", body[:-1], {"Content-Type": "application/json", "Content-Length": str(len(body)), **address()})
            clients.append(c)
        for c in clients:
            c.sock.settimeout(remaining())
            c.send(body[-1:])
        if not select.select([c.sock for c in clients], [], [], remaining())[0]:
            raise TimeoutError("no sign-in answered")
        start = time.monotonic()
        health = connection()
        health.request("GET", "/api/health")
        with health.getresponse() as response:
            status = response.status
            response.read()
        took = time.monotonic() - start
        out = []
        for c in clients:
            c.sock.settimeout(remaining())
            with c.getresponse() as response:
                out.append((response.status, json.loads(response.read()).get("message")))
    # A refusal must come from the password queue, not from hitting one address's throttle. With few processors the checks
    # keep the server's threads so busy that the next guesses are not even read, and then none has to be refused. The queue
    # is the same code everywhere, so it is enough that it fills up on Linux.
    codes = [code for code, _ in out]
    busy = all(message == "Password workers are busy. Try again shortly." for code, message in out if code == 429)
    check(f"{count} guesses at once: {codes.count(401)} checked, {codes.count(429)} refused, another request took {took * 1000:.0f} ms",
          401 in codes and set(codes) <= {401, 429} and busy and codes.count(429) >= (5 if sys.platform == "linux" else 0) and status == 200 and took < 1, (set(out), status, took))

guesses(B.port)
check("and the right password works after them", B.ask("POST", "/api/auth/login", C, "", address())[0] == 200)

# What is not part of the web app, and what a log must not hold.
W = Server("blood", "web", web=page)
for p in ("/.env", "/sub/.git", "/%2eenv", "/./.env"): check(f"{p} stays unseen", b"SECRET" not in W.ask("GET", p, None, "")[2])
check("but .well-known is meant to be seen", W.ask("GET", "/.well-known/x.json", None, "")[1] == {"seen": 1})
B.ask("GET", "/api/shares/GIFT-TOKEN-1234", None, None, {"x-test-fault": "trap"}); time.sleep(1); t = (B.home / "log").read_text(); check("a gift's token is not in the log after a crash", "/api/shares/" in t and "GIFT-TOKEN" not in t, t[-600:])
check("no password or session is in a log", not any(x in (s.home / "log").read_text() for s in S for x in (PW, s.tok, s.media, s.reader[1])))
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
