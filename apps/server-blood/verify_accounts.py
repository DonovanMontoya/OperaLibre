"""Send the same account requests to the Rust and Blood servers and compare the answers. Then open
one server's database with the other, to show accounts and sessions carry over both ways.
Usage: python3 -I verify_accounts.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, json, os, pathlib, re, shutil, socket, sqlite3, subprocess, sys, time
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]

rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
if work.exists():
    sys.exit(f"{work} already exists; name a new directory")
work.mkdir(parents=True)
bad = good = 0
SECRET = re.compile(r"[A-Za-z0-9_-]{43}")


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Server:
    def __init__(self, kind, data, mode="local", extra=""):
        self.kind, self.data, self.port = kind, data, free_port()
        library = data.parent / "library"
        library.mkdir(exist_ok=True)
        env = {"PATH": MEDIA, "HOME": str(data.parent)}
        config = data.parent / "server.config"
        config.write_text(f"deployment_mode = {mode}\nport = {self.port}\nlibrary_root = {library}\ndata_dir = {data}\n{extra}")
        env["OPERALIBRE_SERVER_CONFIG"] = str(config)
        args = [rust if kind == "rust" else blood]
        self.log = open(data.parent / f"{kind}.log", "a")
        self.p = subprocess.Popen(args, env=env, cwd=data.parent, stdout=self.log, stderr=self.log)
        atexit.register(self.stop)
        for _ in range(200):
            try:
                self.ask("GET", "/api/health")
                return
            except OSError:
                if self.p.poll() is not None:
                    break
                time.sleep(0.05)
        self.log.flush()
        sys.exit(f"{kind} did not start: " + (data.parent / f"{kind}.log").read_text()[-800:])

    def ask(self, method, path, body=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=15)
        h = dict(headers or {})
        if body is not None:
            h.setdefault("Content-Type", "application/json")
        c.request(method, path, body if isinstance(body, (str, bytes, type(None))) else json.dumps(body), h)
        r = c.getresponse()
        data = r.read()
        c.close()
        try:
            data = json.loads(data)
        except ValueError:
            data = data.decode("utf-8", "replace")
        return r.status, {k.lower(): v for k, v in r.getheaders()}, data

    def stop(self):
        self.p.terminate()
        try:
            self.p.wait(10)
        except subprocess.TimeoutExpired:
            self.p.kill()
            self.p.wait()


def check(name, ok, note=""):
    global good, bad
    good += bool(ok)
    bad += not ok
    print("ok  " if ok else "FAIL", name, "" if ok else note)


def plain(value):
    """Random and time-derived values replaced, so two servers' answers can be equal."""
    if isinstance(value, dict):
        return {k: "<id>" if k == "id" else "<time>" if k == "createdAt" and v else plain(v) for k, v in value.items()}
    if isinstance(value, list):
        return [plain(v) for v in value]
    return SECRET.sub("<token>", value) if isinstance(value, str) else value


def same(name, method, path, body=None, headers=lambda s: {}, status_only=False):
    got = {}
    for s in servers:
        st, h, d = s.ask(method, path, body, headers(s))
        got[s.kind] = (st,) if status_only else (st, {k: plain(h.get(k)) for k in ("set-cookie", "cache-control", "pragma", "content-type", "content-range", "x-content-type-options", "x-frame-options", "referrer-policy", "permissions-policy", "content-security-policy", "strict-transport-security", "access-control-allow-origin", "access-control-allow-credentials", "access-control-expose-headers", "access-control-allow-methods", "access-control-allow-headers", "access-control-max-age")}, plain(d))
        s.last = (st, h, d)
    check(f"{name} ({servers[0].last[0]})", got["rust"] == got["blood"], f"\n     rust  {got['rust']}\n     blood {got['blood']}")


for k in ("rust", "blood"):
    (work / k).mkdir()
servers = [Server("rust", work / "rust" / "data"), Server("blood", work / "blood" / "data")]
PW = "correct horse battery"
try:
    same("status before setup", "GET", "/api/auth/status")
    same("no token", "GET", "/api/auth/me")
    same("unknown route", "GET", "/api/nope")
    same("setup with a short password", "POST", "/api/auth/setup", {"username": "Ada", "password": "short"})
    same("setup without a name", "POST", "/api/auth/setup", {"username": "  ", "password": PW})
    same("setup with a long name", "POST", "/api/auth/setup", {"username": "x" * 65, "password": PW})
    same("setup from a forwarded address", "POST", "/api/auth/setup", {"username": "Ada", "password": PW}, lambda s: {"X-Forwarded-For": "127.0.0.1, 203.0.113.9"})
    same("setup", "POST", "/api/auth/setup", {"username": " Adä ", "password": PW})
    for s in servers:
        s.token, s.media = s.last[2]["token"], s.last[2]["mediaToken"]
    same("setup again", "POST", "/api/auth/setup", {"username": "Eve", "password": PW})
    bearer = lambda s: {"Authorization": f"Bearer {s.token}"}
    cookie = lambda s: {"Cookie": f"a=b; operalibre_session={s.token}"}
    same("me by bearer", "GET", "/api/auth/me", None, bearer)
    for s in servers:
        s.tag = s.last[1].get("etag")
    same("me unchanged", "GET", "/api/auth/me", None, lambda s: {**bearer(s), "If-None-Match": f'"other", W/{s.tag}'})
    same("me changed", "GET", "/api/auth/me", None, lambda s: {**bearer(s), "If-None-Match": '"other"'})
    same("me by cookie", "GET", "/api/auth/me", None, cookie)
    same("status signed in", "GET", "/api/auth/status", None, bearer)
    same("me with a bad token", "GET", "/api/auth/me", None, lambda s: {"Authorization": "Bearer nope"})
    same("cookie from an app origin is ignored", "GET", "/api/auth/me", None, lambda s: {**cookie(s), "Origin": "capacitor://localhost"})
    same("a media token does not sign in", "GET", "/api/auth/me", None, lambda s: {"Authorization": f"Bearer {s.media}"})
    same("cookie change without an origin", "POST", "/api/auth/logout", None, cookie)
    same("cookie change from elsewhere", "POST", "/api/auth/logout", None, lambda s: {**cookie(s), "Origin": "https://evil.example"})
    same("cookie change with a null origin", "POST", "/api/auth/logout", None, lambda s: {**cookie(s), "Origin": "null"})
    same("sign in, other case", "POST", "/api/auth/login", {"username": "aDä", "password": PW})
    for s in servers:
        s.second = s.last[2]["token"]
    same("wrong password", "POST", "/api/auth/login", {"username": "Adä", "password": "wrong password!"})
    same("unknown name", "POST", "/api/auth/login", {"username": "nobody", "password": PW})
    same("oversized password", "POST", "/api/auth/login", {"username": "Adä", "password": "x" * 5000})
    same("malformed JSON", "POST", "/api/auth/login", "{", status_only=True)
    same("missing field", "POST", "/api/auth/login", {"username": "Adä"}, status_only=True)
    own = lambda s: {**cookie(s), "Origin": f"http://127.0.0.1:{s.port}"}
    same("cookie sign-out from this server", "POST", "/api/auth/logout", None, own)
    same("signed-out token", "GET", "/api/auth/me", None, bearer)
    same("the other session still works", "GET", "/api/auth/me", None, lambda s: {"Authorization": f"Bearer {s.second}"})
    far = lambda s: {"X-Forwarded-For": "198.51.100.7"}
    for i in range(7):
        same(f"guess {i + 1} from one address", "POST", "/api/auth/login", {"username": "Adä", "password": "guess guess guess"}, far)
    same("right password while locked", "POST", "/api/auth/login", {"username": "Adä", "password": PW}, far)
    same("another address is not locked", "POST", "/api/auth/login", {"username": "Adä", "password": PW}, lambda s: {"X-Forwarded-For": "198.51.100.8"})
    for _ in range(25):
        for s in servers:
            s.ask("POST", "/api/auth/login", {"username": "Adä", "password": PW}, {"X-Forwarded-For": "198.51.100.8"})
finally:
    for s in servers:
        s.stop()

for s in servers:
    c = sqlite3.connect(s.data / "operalibre.db")
    check(f"{s.kind}: 20 sessions at most", c.execute("SELECT count(*) FROM sessions").fetchone()[0] == 20, str(c.execute("SELECT count(*) FROM sessions").fetchone()))
    check(f"{s.kind}: database is sound", c.execute("PRAGMA integrity_check").fetchone()[0] == "ok")
    c.close()

# Each server opens the other's data directory.
for old, kind in ((servers[0], "blood"), (servers[1], "rust")):
    place = work / f"{old.kind}-to-{kind}"
    shutil.copytree(old.data, place / "data")
    s = Server(kind, place / "data")
    try:
        c = sqlite3.connect(place / "data" / "operalibre.db")
        st, _, d = s.ask("POST", "/api/auth/login", {"username": "Adä", "password": PW})
        check(f"an account made by {old.kind} signs in on {kind}", st == 200, f"{st} {d}")
        c.close()
        # The newest session the old server issued.
        st, _, d = s.ask("GET", "/api/auth/status", None, {"Authorization": f"Bearer {d['token']}"})
        check(f"and {kind} knows its session", d["user"] and d["user"]["username"] == "Adä")
    finally:
        s.stop()
# LAN mode, with a setup token and an extra trusted origin.
servers = []
for k in ("rust", "blood"):
    (work / f"lan-{k}").mkdir()
    servers.append(Server(k, work / f"lan-{k}" / "data", "lan", "host = 127.0.0.1\nrequire_setup_token = yes\nallowed_origins = https://Reader.Example/\n"))
for s in servers:
    s.log.flush()
    s.setup = re.search(r"(?:bootstrap_token=|setup token: )(\S{43})", re.sub(r"\x1b\[[0-9;]*m", "", (s.data.parent / f"{s.kind}.log").read_text()))[1]
far = {"X-Forwarded-For": "203.0.113.9"}
same("lan: status asks for a token", "GET", "/api/auth/status", None, lambda s: far)
same("lan: setup without the token", "POST", "/api/auth/setup", {"username": "Ada", "password": PW}, lambda s: far)
same("lan: setup with a wrong token", "POST", "/api/auth/setup", {"username": "Ada", "password": PW, "setupToken": "x" * 43}, lambda s: far)
got = [s.ask("POST", "/api/auth/setup", {"username": "Ada", "password": PW, "setupToken": s.setup}, far) for s in servers]
check("lan: setup from another machine with the token", [g[0] for g in got] == [200, 200] and plain(got[0][2]) == plain(got[1][2]), str(got))
check("lan: cookies work over plain HTTP", all("Secure" not in g[1]["set-cookie"] for g in got))
for s, g in zip(servers, got): s.token = g[2]["token"]
same("lan: status afterwards", "GET", "/api/auth/status", None, lambda s: far)
same("lan: change from the trusted origin", "POST", "/api/auth/logout", None, lambda s: {**cookie(s), "Origin": "https://reader.example"})
for o in ("capacitor://localhost", "https://reader.example", "https://evil.example"):
    same(f"lan: read from {o}", "GET", "/api/auth/status", None, lambda s: {"Origin": o})
    same(f"lan: preflight from {o}", "OPTIONS", "/api/books", None, lambda s: {"Origin": o, "Access-Control-Request-Method": "PUT", "Access-Control-Request-Headers": "authorization,content-type"})
for s in servers: s.stop()

# The web app: a small stand-in for a build, with compressed copies of one file.
site = work / "site"
(site / "assets").mkdir(parents=True); (site / "fonts").mkdir()
for n, t in (("index.html", "<title>app</title>"), ("assets/a-1.js", "let a = 1"), ("assets/a-1.js.gz", "GZ"), ("assets/a-1.js.br", "BR"), ("fonts/f.woff2", "font"), ("fonts.css", "a{}"), ("icon é.svg", "<svg/>"), ("manifest.webmanifest", "{}")): (site / n).write_text(t)
(work / "outside.txt").write_text("secret"); (site / "link.txt").symlink_to(work / "outside.txt")
servers = []
for k in ("rust", "blood"):
    (work / f"web-{k}").mkdir()
    servers.append(Server(k, work / f"web-{k}" / "data", "proxy", f"web_dist_dir = {site}\n"))
KEEP = ("content-type", "cache-control", "last-modified", "content-encoding", "strict-transport-security", "content-length")
for path in ("/", "/index.html", "/library/some/page", "/assets/a-1.js", "/assets/gone.js", "/assets/a-1.js.gz", "/fonts/f.woff2", "/fonts.css", "/icon%20%C3%A9.svg", "/manifest.webmanifest", "/..%2foutside.txt", "/%2e%2e/outside.txt"):
    for enc in ("", "gzip", "br, gzip", "br;q=0, gzip"):
        got = [s.ask("GET", path, None, {"Accept-Encoding": enc} if enc else {}) for s in servers]
        a, b = ((g[0], {k: g[1].get(k) for k in KEEP}, g[2]) for g in got)
        # The Rust server may compress small files on the fly, which changes nothing a client sees.
        check(f"web {path} [{enc}] ({a[0]})", a == b and "secret" not in str(b), f"\n     rust  {a}\n     blood {b}")
stamp = servers[1].ask("GET", "/fonts.css")[1]["last-modified"]
check("web: unchanged file is a 304", [s.ask("GET", "/fonts.css", None, {"If-Modified-Since": stamp})[0] for s in servers] == [304, 304])
check("web: a link out of the folder stays shut on Blood", "secret" not in str(servers[1].ask("GET", "/link.txt")))
# Switch engines without a restart. Only the app shell, including SPA fallbacks,
# gets WebAssembly compilation. The script itself never needs inline evaluation.
policy = "content-security-policy"
usual = [s.ask("GET", "/")[1][policy] for s in servers]
check("web: ordinary shells only allow same-origin scripts", all("script-src 'self';" in p for p in usual))
(site / "blood-entry.js").write_text("export {}")
(site / "other.html").write_text("<title>separate page</title>")
(site / "assets/app.wasm").write_bytes(b"\0asm\1\0\0\0")
for s, default in zip(servers, usual):
    for path in ("/", "/index.html", "/library/some/page", "/other.html", "/api/health", "/assets/app.wasm", "/blood-entry.js"):
        shell = path in ("/", "/index.html", "/library/some/page")
        expected = default.replace("script-src 'self';", "script-src 'self' 'wasm-unsafe-eval';") if shell else default
        status, headers, body = s.ask("GET", path, None, {"If-Modified-Since": "Sun, 06 Nov 2050 08:49:37 GMT"} if shell or path == "/blood-entry.js" else {})
        mime_ok = not path.endswith(".wasm") or headers.get("content-type") == "application/wasm"
        check(f"web: {s.kind} serves {path} under its own policy", status == 200 and headers.get(policy) == expected and mime_ok, (status, headers))
(site / "blood-entry.js").unlink()
check("web: rollback restores the regular policy", [s.ask("GET", "/")[1][policy] for s in servers] == usual)
for s in servers: s.stop()
print(f"\n{good} ok, {bad} failed")
sys.exit(bad > 0)
