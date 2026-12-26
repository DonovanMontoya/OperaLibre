"""Updates, compared with the Rust server over a made-up release server on 127.0.0.1 and keys made here. Nothing real is reached.
The Rust server and launcher must be the copies patched for tests (rust-updates/README.md in the trial folder).
Usage: python3 verify_updates.py PATCHED_RUST_SERVER BLOOD_SERVER SCRATCH_DIR RUST_LAUNCHER [PART...]
Parts: manifests archives web addon trial handoff. Without any, all of them. Each can run beside the others in its own scratch folder.
OTHER_DISK=FOLDER keeps every server's data there, so that files move between two file systems.
The part `speed` runs only when named: SPEED_MB=200 sets the size of its package."""
import atexit, base64, gzip, hashlib, http.client, http.server, io, json, os, pathlib, random, re, shutil, signal, socket, sqlite3, stat, struct, subprocess, sys, tarfile, threading, time, zipfile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
rust, blood, launcher = (os.path.abspath(sys.argv[i]) for i in (1, 2, 4)); work = pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); PARTS = sys.argv[5:] or ["manifests", "archives", "web", "addon", "trial", "handoff"]; good = bad = 0; PW = "correct horse battery"; T0 = time.time()
HERE = "linux-arm64" if os.uname().machine in ("aarch64", "arm64") else "linux-x64"  # What the releases call this machine.
assert b"OPERALIBRE_TEST_UPDATE_KEYS" in pathlib.Path(rust).read_bytes(), "the patched Rust server is not patched"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", f"{time.time() - T0:5.1f}s", n, "" if ok else str(note)[:1500], flush=True)
# All a server may find on its path; the launcher needs `kill`.
BIN = work / "bin"; BIN.mkdir(); [(BIN / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe", "kill")]
NOWHERE = {k: "http://127.0.0.1:9" for k in ("HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy")} | {"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}

class Key:
    def __init__(s, n): s.k = Ed25519PrivateKey.from_private_bytes(bytes([n]) * 32); s.raw = s.k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw); s.pub = base64.b64encode(s.raw).decode(); s.id = keyid(s.raw)
def keyid(raw): return hashlib.sha256(raw).hexdigest()[:16]
def signed(payload, *keys, kind="manifest", roots=()):
    m = f"operalibre-signed-v1\n{kind}\n".encode() + payload.encode("utf-8", "surrogatepass"); return {"payload": payload, "signatures": [{"keyid": k.id, "sig": base64.b64encode(k.k.sign(m)).decode()} for k in keys], **({"roots": list(roots)} if roots else {})}
A, B2, C3, STRANGER = Key(11), Key(12), Key(13), Key(99)
def rotation(version, by, keys, threshold=1, extra=()): return signed(json.dumps({"type": "root", "version": version, "threshold": threshold, "keys": [{"keyid": k.id, "publicKey": k.pub} for k in keys] + list(extra)}), *by, kind="root")

class Release(http.server.ThreadingHTTPServer):
    """Answers each server with what `put` stored; a function gets the address that server knows."""
    daemon_threads = True
    def __init__(s): super().__init__(("127.0.0.1", 0), Page); s.at = f"http://127.0.0.1:{s.server_address[1]}/"; s.files, s.seen = {}, []; threading.Thread(target=s.serve_forever, daemon=True).start()
    def handle_error(s, *a): pass
    def put(s, path, what, status=200, **how): s.files[path] = (what, status, how)
class Page(http.server.BaseHTTPRequestHandler):
    protocol_version, disable_nagle_algorithm = "HTTP/1.1", True
    def log_message(s, *a): pass
    def do_GET(s):
        who, path = s.path[1:].split("/", 1); s.server.seen.append((who, path, dict(s.headers))); what, status, how = s.server.files.get(path, (b"", 404, {}))
        if how.get("wait"): how["wait"].wait(60)
        if isinstance(what, pathlib.Path): size, body = what.stat().st_size, None
        else: body = what(f"{s.server.at}{who}/") if callable(what) else what; size = len(body)
        s.send_response(status)
        if "to" in how: s.send_header("Location", how["to"](f"{s.server.at}{who}/") if callable(how["to"]) else how["to"])
        if how.get("chunked"): s.send_header("Transfer-Encoding", "chunked")
        else: s.send_header("Content-Length", str(how.get("length", size)))
        s.end_headers()
        if body is None:
            with open(what, "rb") as f: shutil.copyfileobj(f, s.wfile, 1 << 20)
        elif how.get("chunked"): [s.wfile.write(b"%x\r\n%s\r\n" % (len(p), p)) for p in (body[i:i + 5000] for i in range(0, len(body), 5000))]; s.wfile.write(b"0\r\n\r\n")
        else: s.wfile.write(body)
        s.wfile.flush()
        if how.get("length", size) > size: s.close_connection = True; s.connection.shutdown(socket.SHUT_RDWR)
web = Release(); FEED, NIGHTLY = "latest/download/operalibre-manifest-v1.json", "download/nightly/operalibre-manifest-v1.json"
def package(component, name, data, version="2.0.0", **k):
    sha, size = (k.pop("sha"), k.pop("size")) if "sha" in k else (hashlib.sha256(data).hexdigest(), len(data)); return lambda at: {"component": component, "platform": "any" if component == "frontend" else HERE, "version": version, "url": f"{at}{name}", "sha256": sha, "size": size, "format": "zip" if name.endswith(".zip") else "tar.gz", "root": "pkg", **k}
def manifest(version="2.0.0", packages=(), **k): return lambda at: {"type": "manifest", "schema": 1, "version": version, "published": "2026-12-01T00:00:00.000Z", "releaseUrl": "https://example.com/r", "notes": " Some notes\n", "packages": [p(at) for p in packages], **k}
def offer(m, feed=FEED, keys=(A,), roots=(), **how): web.put(feed, lambda at: json.dumps(signed(json.dumps(m(at)), *keys, roots=roots)).encode(), **how)

def children(pid): return [int(x) for t in pathlib.Path(f"/proc/{pid}/task").iterdir() for x in (t / "children").read_text().split()]
def alive(pid):
    try: return pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] not in "ZX"
    except (FileNotFoundError, ProcessLookupError): return False
def until(f, limit=30):
    end = time.time() + limit
    while time.time() < end:
        try:
            v = f()
            if v: return v
        except (OSError, ValueError, KeyError, TypeError, IndexError, http.client.HTTPException): pass
        time.sleep(.03)
# Rust lets the group write new files when the umask does; Blood never does.
def tree(d): return {str(p.relative_to(d)): (oct(p.lstat().st_mode & 0o7755), None if p.is_dir() else os.readlink(p) if p.is_symlink() else hashlib.sha256(p.read_bytes()).hexdigest()[:12]) for p in sorted(pathlib.Path(d).rglob("*"))} if pathlib.Path(d).exists() else None
class Server:
    """An installation of its own: `whole` serves the web app beside the program, `apart` one elsewhere, `loose` has no VERSION.txt."""
    def __init__(s, kind, name, layout="whole", version="1.0.0", keys=(A,), env={}, start=True):
        s.kind, s.home, s.keys, s.extra, s.version = kind, work / f"{name}-{kind}", keys, dict(env), version; s.root = s.home / "app"; s.root.mkdir(parents=True); s.data = pathlib.Path(os.environ["OTHER_DISK"]) / f"{name}-{kind}" if "OTHER_DISK" in os.environ else s.root / "data"; assert "OTHER_DISK" not in os.environ or s.data.parent.stat().st_dev != s.home.stat().st_dev; s.lib = s.home / "library"; s.lib.mkdir(); s.exe = s.root / "operalibre-server"; shutil.copy2(rust if kind == "rust" else blood, s.exe)
        s.web = s.home / "served" if layout == "apart" else s.root / "web"; s.fill_web(version)
        if layout != "loose": (s.root / "VERSION.txt").write_text(version + "\n")
        while True:  # Below the numbers the system hands out by itself, or another program could have it at a restart.
            s.port = random.SystemRandom().randrange(12000, 30000)
            with socket.socket() as k:
                if k.connect_ex(("127.0.0.1", s.port)): break
        (s.root / "server.config").write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.data}\nweb_dist_dir = {s.web}\nlibation_auto_refresh_hours = 0\nmin_download_free_gib = 0\n"); s.tok = None; s.p = None; atexit.register(s.stop)
        if start: s.start(); s.setup()
    def fill_web(s, version): shutil.rmtree(s.web, True); (s.web / "assets").mkdir(parents=True); (s.web / "index.html").write_text(f"<title>web {version}</title>"); (s.web / "assets/a.js").write_text("1"); (s.web / "VERSION.txt").write_text(version + "\n")
    def env(s): return {"PATH": str(BIN), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.root / "server.config"), "OPERALIBRE_NO_BROWSER": "1", "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_UPDATES": f"{web.at}{s.kind}/", "OPERALIBRE_TEST_UPDATE_KEYS": ",".join(k.pub for k in s.keys), "OPERALIBRE_TEST_VERSION": s.version, **NOWHERE, **s.extra}
    def start(s, wait=True):
        s.log = open(s.home / "log", "a"); s.p = subprocess.Popen([str(s.exe)], env=s.env(), cwd=s.root, stdin=subprocess.DEVNULL, stdout=s.log, stderr=s.log, start_new_session=True); s.pid = s.p.pid
        if wait: assert until(lambda: s.ask("GET", "/api/health")[1]["ready"], 60), (s.home / "log").read_text()[-900:]
    def setup(s): s.tok = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]
    def ask(s, m, p, b=None, h={}, tok=True):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if b is not None else None, {**({"Content-Type": "application/json"} if b is not None else {}), **({"Authorization": f"Bearer {s.tok}"} if s.tok and tok else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.heads = x.headers
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf-8", "replace")
    def handler(s): return children(children(s.pid)[0])[0] if s.kind == "blood" else s.pid
    def stop(s):
        """Everything started here, also by an updater, which leaves its number in the pid file."""
        pids = {s.p.pid} if s.p else set(); f = s.data / "operalibre-server.pid"
        try: n = int(f.read_text()); pids |= {n} if os.readlink(f"/proc/{n}/exe").startswith(str(s.home)) else set()
        except (OSError, ValueError): pass
        for n in pids:
            if alive(n): os.kill(n, signal.SIGTERM); until(lambda: not alive(n), 15) or os.kill(n, signal.SIGKILL)
        if s.p: s.p.wait()
def pair(*a, **k): return [Server("rust", *a, **k), Server("blood", *a, **k)]
OTHER = {"rust": "blood", "blood": "rust"}
def plain(s, v): return json.loads(json.dumps(v).replace(f'"engine": "{s.kind}"', '"engine": "its own"').replace(f'"engine": "{OTHER[s.kind]}"', '"engine": "the other"').replace(f"{web.at}{s.kind}/", "RELEASES/").replace(str(s.home), "HOME").replace(f"operalibre-update-probe-{s.pid}", "probe"))
def ask2(ss, m, p, b=None, tok=True): return [(lambda r: (r[0], plain(s, r[1])))(s.ask(m, p, b, tok=tok)) for s in ss]
def same(ss, name, m, p, b=None, words=True, quiet=False):
    """The same answer from both. Without `words` only the number has to match: each has its own words for what a network or an archive did."""
    r = ask2(ss, m, p, b)
    if r[0][0] == 405: r[0] = (404, None); r[1] = (r[1][0], None)
    ok = r[0] == r[1] if words and r[0][0] < 420 or words and r[0][0] == 502 else r[0][0] == r[1][0]
    if not quiet or not ok: check(f"{name} ({r[1][0]})", ok, f"\n  rust  {r[0]}\n  blood {r[1]}")
    return r
def steady(ss, pids, name): check(f"{name}: nothing crashed", [s.handler() for s in ss] == pids, (ss[-1].home / "log").read_text()[-900:])
W, S, D = "/api/frontend-update", "/api/update", "/api/experimental-features/readalong-sync"
def zipped(files, how=zipfile.ZIP_DEFLATED):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w", how) as z:
        for n, d in files: i = zipfile.ZipInfo(n if isinstance(n, str) else n[0]); i.compress_type = how; i.external_attr = (0o100644 if isinstance(n, str) else n[1]) << 16; z.writestr(i, d)
    return b.getvalue()
def webfiles(v): return [("pkg/VERSION.txt", v + "\n"), ("pkg/web/index.html", f"<title>web {v}</title>"), ("pkg/web/assets/b.js", "2" * 5000)]
both = lambda p, **k: [package("server", "none.tar.gz", b"x", **k), package("server-blood", "none.tar.gz", b"x", **k), *p]

def manifests():
    offer(manifest()); ss = pair("manifests", "apart"); pids = [s.handler() for s in ss]; front = package("frontend", "w.zip", b"x"); addon = package("readalong-sync", "a.zip", b"x", "1.4.0", protocol=1)
    def verdicts(name, quiet=True):
        for p in (W, D): same(ss, name, "GET", f"{p}?refresh=true", quiet=quiet)
    full = lambda at: {**manifest(packages=[front, addon])(at), "notice": {"message": "Hello", "url": "https://n"}, "redirect": None, "bridges": [{"component": "server", "below": "0.5.0", "manifest": f"{at}no"}], "dataCompatibility": {"databaseSchema": 5, "storageVersion": 1}, "stableVersion": "1.9.0"}
    offer(full); verdicts("an ordinary manifest", False)
    # Every value in it once missing and once each of these.
    odd = ["null", '""', "0", "1", "-1", "-0", "1.0", "1e3", "1.5", "true", "[]", "{}", '"x"', "18446744073709551615", "18446744073709551616", "4294967296", "9223372036854775808", '"1.0.0"', '["a"]', '"\\ud800"', '"\\u0000"']; places = [(k,) for k in full("")] + [("notice", k) for k in ("message", "url")] + [("bridges", 0, k) for k in ("component", "below", "manifest")] + [("dataCompatibility", k) for k in ("databaseSchema", "storageVersion")] + [("packages", i, k) for i in (0, 1) for k in addon("")] + [("packages", 0), ("bridges", 0)]
    n = 0
    for where in places:
        for o in ["missing", *odd]:
            if where == ("notice",) and o == '["a"]': continue  # Rust reads a list as the fields in order. Nobody writes that.
            def body(at):
                m = json.loads(json.dumps(full(at))); x = m
                for q in where[:-1]: x = x[q]
                if o == "missing": x.pop(where[-1], None) if isinstance(x, dict) else x.pop(where[-1])
                else: x[where[-1]] = "@@"
                return json.dumps(signed(json.dumps(m).replace('"@@"', o), A)).encode()
            web.put(FEED, body); verdicts(f"{'.'.join(map(str, where))} = {o}"); n += 1
    check(f"{n} manifests with one value changed are taken or refused alike", True)
    # The text of a signed payload, and of the file around it.
    good_ = lambda at: json.dumps(full(at)); texts = {"twice the same key": lambda t: t.replace('"schema": 1', '"schema": 1, "schema": 1'), "an unknown key twice": lambda t: t.replace('"schema": 1', '"schema": 1, "z": 1, "z": 2'), "a comma too many": lambda t: t[:-1] + ",}", "text after the end": lambda t: t + " x", "spaces after the end": lambda t: t + " \n\t", "a comment": lambda t: "/**/" + t, "nothing": lambda t: "", "null": lambda t: "null", "a list": lambda t: "[]", "a byte order mark": lambda t: "\ufeff" + t, "not a number": lambda t: t.replace('"schema": 1', '"schema": NaN'), "a leading zero": lambda t: t.replace('"schema": 1', '"schema": 01'), "deep": lambda t: t[:-1] + ', "z": ' + "[" * 100 + "]" * 100 + "}", "half a pair in an unknown field": lambda t: t[:-1] + ', "z": "\\ud800"}', "a control character": lambda t: t.replace("Some notes", "Some\x01notes"), "a root": lambda t: t.replace('"manifest"', '"root"', 1), "schema 2": lambda t: t.replace('"schema": 1', '"schema": 2')}
    for name, f in texts.items(): web.put(FEED, lambda at: json.dumps(signed(f(good_(at)), A)).encode()); verdicts(name)
    whole = lambda f: lambda at: f(signed(good_(at), A)); d = lambda e: json.dumps(e).encode(); sig = lambda e, **k: {**e, "signatures": [{**e["signatures"][0], **k}]}
    outer = {"no signature": lambda e: d({**e, "signatures": []}), "no list of signatures": lambda e: d({"payload": e["payload"]}), "signatures null": lambda e: d({**e, "signatures": None}), "roots null": lambda e: d({**e, "roots": None}), "a stranger's key": lambda e: d(signed(e["payload"], STRANGER)), "a stranger with a known name": lambda e: d(sig(signed(e["payload"], STRANGER), keyid=A.id)), "a stranger first": lambda e: d(signed(e["payload"], STRANGER, A)), "signed as a root": lambda e: d(signed(e["payload"], A, kind="root")), "a changed letter": lambda e: d({**e, "payload": e["payload"].replace("2.0.0", "3.0.0", 1)}), "a space in the payload": lambda e: d({**e, "payload": e["payload"] + " "}), "spaces round the signature": lambda e: d(sig(e, sig=f" {e['signatures'][0]['sig']}\n")), "a short signature": lambda e: d(sig(e, sig=e["signatures"][0]["sig"][:-8])), "no padding": lambda e: d(sig(e, sig=e["signatures"][0]["sig"].rstrip("="))), "the web alphabet": lambda e: (lambda q: d(sig(q, sig=q["signatures"][0]["sig"].replace("+", "-").replace("/", "_"))))(next(q for k in range(99) if set("+/") & set((q := signed(e["payload"] + " " * k, A))["signatures"][0]["sig"]))), "an empty signature": lambda e: d(sig(e, sig="")), "a bad one, then a good one": lambda e: d({**e, "signatures": [{**e["signatures"][0], "sig": "AAAA"}, e["signatures"][0]]}), "capital key name": lambda e: d(sig(e, keyid=A.id.upper())), "cut short": lambda e: d(e)[:-20], "not JSON": lambda e: b"\x00\xff\xfe", "empty": lambda e: b"", "a web page": lambda e: b"<html>", "broken letters": lambda e: d(e).replace(b"Some notes", b"Some \xff\xfe"), "too large": lambda e: d({**e, "z": "x" * 1100000}), "nearly too large": lambda e: d({**e, "z": "x" * 1000000})}
    l = 2**252 + 27742317777372353535851937790883648493
    def bent(e): raw = base64.b64decode(e["signatures"][0]["sig"]); return d(sig(e, sig=base64.b64encode(raw[:32] + (int.from_bytes(raw[32:], "little") + l).to_bytes(32, "little")).decode()))
    outer["a signature with a second spelling"] = bent
    for name, f in outer.items(): web.put(FEED, whole(f)); verdicts(name)
    check(f"{len(texts) + len(outer)} damaged or badly signed files are taken or refused alike", True)
    # Versions, notes and links.
    for v in ["2.0.0-rc.1", "2.0.0+b1", "1.0.0", "1.0.0+x", "0.9.9", "2.0", "v2.0.0", "2.0.0-01", "2.0.0-nightly.3", "10.0.0", "2.0.0 "]:
        offer(manifest(v, [package("frontend", "w.zip", b"x", v)])); verdicts(f"version {v}")
    for w in ["2.0.0/../x", "1.5.0"]: offer(manifest(packages=[package("frontend", "w.zip", b"x", w)])); verdicts(f"a package's version {w}")
    for q in ("1.0.0", "v1.0.0", "1.5.0", "2.0.0", "3.0.0", "nonsense", "", "%20V1.0.0%20"): offer(full); same(ss, f"a browser with {q!r}", "GET", f"{W}?refresh=true&currentVersion={q}", quiet=True)
    for notes in ["é" * 4000, "é" * 4001, "📚" * 4001, " " * 5000, "a" * 9000]: offer(manifest(packages=[front], notes=notes)); verdicts("long notes")
    for root in ["", ".", "..", "a/b", "a\\b", "C:x", ".x", "x y"]: offer(manifest(packages=[package("frontend", "w.zip", b"x", root=root), package("frontend", "w.zip", b"x", "1.7.0")])); verdicts(f"a package in {root!r}")
    offer(manifest(packages=[package("frontend", "w.zip", b"x", format="tar.zst"), package("frontend", "w.zip", b"x", "1.8.0")])); verdicts("a format of the future comes first", False)
    offer(manifest(packages=[package("readalong-sync", "a.zip", b"x", "3.0.0", protocol=2), package("readalong-sync", "a.zip", b"x", "1.2.0")])); verdicts("an add-on of the future comes first", False)
    offer(manifest(notice={"message": "Do it by hand.", "url": "https://n"})); verdicts("nothing that fits, with a notice", False); steady(ss, pids, "manifests")

    # Where a manifest leads.
    here = manifest(packages=[front, addon]); leads = {"a redirect": lambda: offer(lambda at: {**manifest("9.0.0")(at), "redirect": f"{at}other"}), "a bridge": lambda: offer(lambda at: {**manifest("9.0.0", [front])(at), "bridges": [{"below": "1.5.0", "manifest": f"{at}other"}]}), "a bridge for newer ones": lambda: offer(lambda at: {**manifest("9.0.0", [package("frontend", "w.zip", b"x", "9.0.0")])(at), "bridges": [{"below": "1.0.0", "manifest": f"{at}other"}]}), "a bridge for another part": lambda: offer(lambda at: {**manifest("9.0.0", [package("frontend", "w.zip", b"x", "9.0.0")])(at), "bridges": [{"component": "server-blood" if at.endswith("/blood/") else "server", "below": "9.0.0", "manifest": f"{at}other"}]}), "a circle": lambda: offer(lambda at: {**manifest("9.0.0")(at), "redirect": f"{at}{FEED}"}), "plain HTTP": lambda: offer(lambda at: {**manifest("9.0.0")(at), "redirect": "http://example.com/x"}), "a file": lambda: offer(lambda at: {**manifest("9.0.0")(at), "redirect": "file:///etc/passwd"})}
    offer(here, "other")
    for name, f in leads.items(): f(); verdicts(f"{name} in the manifest", False)
    for code in (301, 302, 303, 307, 308): web.put(FEED, b"", code, to=lambda at: f"{at}other"); verdicts(f"the address moved ({code})")
    web.put(FEED, b"", 302, to="../../other"); verdicts("moved to a relative address"); web.put(FEED, b"", 302, to=lambda at: f"{at}{FEED}")
    [same(ss, "an address that moves in a circle", "GET", f"{W}?refresh=true", words=False)]; steady(ss, pids, "redirects")
    for code in (404, 500, 403, 204, 304): web.put(FEED, b"", code); same(ss, f"the release server says {code}", "GET", f"{W}?refresh=true", words=False)
    offer(here); web.put(FEED, web.files[FEED][0], length=99999); same(ss, "a manifest cut off", "GET", f"{W}?refresh=true", words=False)

    # Channels. Both kinds of server package are listed, so that each server finds its own.
    ss2 = pair("channels", "whole"); fit = {"dataCompatibility": {"databaseSchema": 5, "storageVersion": 1}}
    def server(name, quiet=True): return same(ss2, name, "GET", f"{S}?refresh=true", quiet=quiet)
    # The installed engine selects bridges for the whole bundle, even when the
    # manifest lists a different engine as a possible switch.
    offer(manifest(packages=both([front, addon])), "step")
    for component in ("server", "server-blood", None):
        def bridged(at):
            bridge = {"below": "1.5.0", "manifest": f"{at}step"}
            if component: bridge["component"] = component
            return manifest(packages=both([front, addon]), bridges=[bridge])(at)
        offer(bridged)
        for endpoint in (S, W, D):
            seen = len(web.seen)
            status, reply = ss2[1].ask("GET", f"{endpoint}?refresh=true")
            paths = [p for engine, p, _ in web.seen[seen:] if engine == "blood"]
            check(f"{endpoint} follows only Blood and unscoped bridges ({component})", status == 200 and FEED in paths and ("step" in paths) == (component != "server"), (paths, reply))
    offer(manifest(packages=both([front]))); server("an update for the server", False); same(ss2, "the bundled web app", "GET", f"{W}?refresh=true"); same(ss2, "the channel", "GET", f"{S}/channel")
    for v, k in [("2.0.0-rc.1", {}), ("0.9.0", {}), ("0.9.0", fit), ("1.0.0", {}), ("1.0.0+b", {}), ("2.0.0-nightly.1", fit)]: offer(manifest(v, both([], version=v), **k)); server(f"stable offers {v} {bool(k)}")
    offer(manifest(packages=both([], version="1.9.0"))); server("a package older than its release")
    same(ss2, "no such channel", "PUT", f"{S}/channel", {"channel": "weekly"}); same(ss2, "nightly", "PUT", f"{S}/channel", {"channel": "nightly"}); offer(manifest(packages=both([front])))
    same(ss2, "no nightly yet", "GET", S); same(ss2, "and none for the web app", "GET", W)
    V = "2.1.0-nightly.20261220.4"
    for name, v, k in [("a nightly", V, {**fit, "stableVersion": "2.0.0"}), ("without a way back", V, fit), ("whose way back is newer", V, {**fit, "stableVersion": "3.0.0"}), ("whose way back is a nightly", V, {**fit, "stableVersion": "2.0.0-nightly.1"}), ("with other data", V, {"dataCompatibility": {"databaseSchema": 6, "storageVersion": 1}, "stableVersion": "2.0.0"}), ("with other files", V, {"dataCompatibility": {"databaseSchema": 5, "storageVersion": 2}, "stableVersion": "2.0.0"}), ("that says nothing of data", V, {"stableVersion": "2.0.0"}), ("that is stable", "2.1.0", {**fit, "stableVersion": "2.0.0"}), ("that is older", "0.1.0-nightly.1", {**fit, "stableVersion": "0.0.9"})]: offer(manifest(v, both([front], version=v), **k), NIGHTLY); server(f"nightly {name}"); same(ss2, f"the web app, nightly {name}", "GET", f"{W}?refresh=true", quiet=True)
    offer(manifest(V, both([addon], version=V), **fit, stableVersion="2.0.0"), NIGHTLY); same(ss2, "the add-on from a nightly", "GET", f"{D}?refresh=true"); offer(manifest(V, both([], version=V), **fit, stableVersion="2.0.0"), NIGHTLY); offer(manifest(packages=both([package("readalong-sync", "a.zip", b"x", "1.3.0")]))); same(ss2, "the add-on from stable when the nightly has none", "GET", f"{D}?refresh=true")
    for s in ss2: (s.data / "update-channel.json").write_text("{nope")
    same(ss2, "a damaged choice", "GET", f"{S}/channel"); same(ss2, "a damaged choice stops the check", "GET", S); same(ss2, "choosing again", "PUT", f"{S}/channel", {"channel": "stable"}); r = [json.loads((s.data / "update-channel.json").read_text()) for s in ss2]; check("the choice is stored alike", r[0] == r[1], r)
    for text in ("Succeeded: 2.0.0\n", "x" * 65537): [(s.data / "update-result.txt").write_text(text) for s in ss2]; same(ss2, "how the last update went", "GET", S, quiet=True)
    n = len(web.seen); [same(ss2, "again", "GET", p, quiet=True) for p in (S, W, D) for _ in range(3)]; check("answers are used again for a while", len(web.seen) - n <= 6, web.seen[n:])
    same(ss2, "refresh=maybe", "GET", f"{S}?refresh=maybe", words=False); 
    for s in ss2: s.bob = s.ask("POST", "/api/users", {"username": "bob", "password": PW}); s.own, s.tok = s.tok, s.ask("POST", "/api/auth/login", {"username": "bob", "password": PW})[1]["token"]
    for m, p, b in [("GET", S, None), ("GET", W, None), ("GET", D, None), ("GET", f"{S}/channel", None), ("PUT", f"{S}/channel", {"channel": "stable"}), ("POST", f"{S}/install", {}), ("POST", f"{W}/install", None), ("POST", f"{D}/install", None), ("DELETE", D, None)]: same(ss2, f"a listener: {m} {p}", m, p, b, quiet=True)
    for s in ss2: s.tok = None
    same(ss2, "a stranger", "POST", f"{S}/install", {}); [setattr(s, "tok", s.own) for s in ss2]

    # New keys.
    ss3 = pair("keys", "apart"); r2 = rotation(2, (A, B2), (B2,)); r3 = rotation(3, (B2, C3), (C3,)); look = lambda name: same(ss3, name, "GET", f"{W}?refresh=true"); m = manifest(packages=[front])
    small, off = bytes([1] + [0] * 31), bytes([2] + [0] * 31); key = lambda raw, **k: {"keyid": keyid(raw), "publicKey": base64.b64encode(raw).decode(), **k}
    for name, r in {"signed by the new key only": rotation(2, (B2,), (B2,)), "signed by the old key only": rotation(2, (A,), (B2,)), "that skips a version": rotation(3, (A, B2), (B2,)), "that goes nowhere": rotation(1, (A, B2), (B2,)), "with a key off the curve": rotation(2, (A, B2), (B2,), extra=[key(off)]), "with a weak key": rotation(2, (A, B2), (B2,), extra=[key(small)]), "with a key under another name": rotation(2, (A, B2), (B2,), extra=[key(C3.raw, keyid=A.id)]), "asking for more keys than there are": rotation(2, (A, B2), (B2,), 2), "asking for none": rotation(2, (A, B2), (B2,), 0), "signed as a manifest": signed(r2["payload"], A, B2)}.items():
        offer(m, keys=(B2,), roots=[r]); look(f"a key change {name}"); offer(m, roots=[r]); look("and the old key still counts")
    check("no refused change is stored", not any((s.data / "update-roots.json").exists() for s in ss3))
    offer(m, keys=(B2,), roots=[r2]); look("new keys"); offer(m); look("the old key does not count any more"); offer(m, keys=(B2,)); look("the change is remembered"); offer(m, keys=(C3,), roots=[r2, r3]); look("a second change"); offer(m, keys=(B2,), roots=[r2]); look("the key in between does not count any more")
    kept = [json.loads((s.data / "update-roots.json").read_text()) for s in ss3]; check("both store the same key changes", kept[0] == kept[1] and len(kept[0]["rotations"]) == 2, kept); offer(m, keys=(C3,))
    a, b = [(s.data / "update-roots.json").read_text() for s in ss3]; (ss3[0].data / "update-roots.json").write_text(b); (ss3[1].data / "update-roots.json").write_text(a); look("each reads what the other stored")
    kept[0]["rotations"][0]["signatures"].pop(0); [(s.data / "update-roots.json").write_text(json.dumps(kept[0])) for s in ss3]; look("a stored change that was tampered with moves nothing"); offer(m); look("so the first key counts"); [(s.data / "update-roots.json").write_text("not json") for s in ss3]; look("a damaged file moves nothing")
    two = pair("two", "apart", keys=(A, B2, C3)); r = rotation(2, (A, B2, C3), (B2, C3), 2)
    for name, by in (("one of two", (B2,)), ("two of two", (B2, C3)), ("the same twice", (B2, B2))): offer(m, keys=by, roots=[r]); same(two, f"a root that wants two keys, signed by {name}", "GET", f"{W}?refresh=true")
    steady(ss, pids, "all of it"); [s.stop() for s in ss + ss2 + ss3 + two]
    # Without a stand-in Blood asks nobody while faults are on. A normal start would go to the real releases, which is why that is a unit test.
    s = Server("blood", "nobody", "apart", env={"OPERALIBRE_TEST_UPDATES": ""}); n = len(web.seen); r = s.ask("GET", f"{W}?refresh=true"); check("a test without a stand-in asks nobody", r[0] == 502 and "could not be reached" in r[1]["message"] and len(web.seen) == n, r); s.stop()

def header(name, size=0, kind=b"0", mode=0o644, link=b"", magic=b"ustar  \0", prefix=b"", raw_size=None):
    h = bytearray(512); h[0:len(name)] = name; h[100:108] = b"%07o\0" % mode; h[108:124] = b"0000000\0" * 2; h[124:136] = raw_size or b"%011o\0" % size; h[136:148] = b"0" * 11 + b"\0"; h[156:157] = kind; h[157:157 + len(link)] = link; h[257:265] = magic; h[345:345 + len(prefix)] = prefix; h[148:156] = b" " * 8; h[148:156] = b"%06o\0 " % sum(h); return bytes(h)
pad = lambda d: d + b"\0" * (-len(d) % 512); entry = lambda n, d=b"", **k: header(n, len(d), **k) + pad(d); END = b"\0" * 1024
def archives():
    ss = pair("archives", "apart"); pids = [s.handler() for s in ss]; v = "2.0.0"; base = webfiles(v); tar0 = b"".join(entry(n.encode(), d.encode()) for n, d in base); more = lambda *e: zipped(base + list(e)); n = 0
    stricter = 0
    def attempt(name, data, fmt, any_=False, **how):
        """With `any_` Blood may refuse what Rust takes: its reader looks at more of a ZIP. Never the other way round."""
        nonlocal n, stricter; n += 1; web.put("w.pkg", data, **how); offer(manifest(packages=[package("frontend", "w.pkg", data, format=fmt, **how.get("lie", {}))]))
        for s in ss: s.fill_web("1.0.0"); shutil.rmtree(s.data / "update-backups", True)
        r = ask2(ss, "POST", f"{W}/install") if any_ else same(ss, f"{fmt}: {name}", "POST", f"{W}/install", words=False, quiet=True); t = [tree(s.web) for s in ss]
        if any_ and r[0][0] != r[1][0]:
            if r[1][0] == 200: check(f"{fmt}: {name}: taken only here", False, r)
            else: stricter += 1; t[0] = t[1] = start
        # A name that is not marked as UTF-8 is read as the old DOS letters there, and as UTF-8 here.
        if t[0] != t[1] and not (any_ and any(not x.isascii() for x in t[0])): check(f"{fmt}: {name}: the same files", False, [x for x in {**t[0], **t[1]} if t[0].get(x) != t[1].get(x)])
        kept = [tree(s.data / "update-backups") for s in ss]
        if r[1][0] != 200 and (t[1] != start or list((ss[1].data / "updates").glob("*")) or kept[1]): check(f"{fmt}: {name}: nothing is left of a failure", False, (list((ss[1].data / "updates").glob("*")), kept[1]))
        return r[1][0]
    ss[1].fill_web("1.0.0"); start = tree(ss[1].web)
    # The last DEFLATE block can deliver every byte and the right CRC without ending the stream.
    unfinished = bytearray(more(("pkg/web/x", "x" * 100)))
    with zipfile.ZipFile(io.BytesIO(unfinished)) as archive:
        member = archive.getinfo("pkg/web/x")
    body = member.header_offset + 30 + len(member.filename) + len(member.extra)
    assert unfinished[body] & 1  # This small entry fits in a single, final block.
    unfinished[body] &= 0xfe
    check("zip: an unfinished deflate stream is refused", attempt("unfinished deflate stream", bytes(unfinished), "zip") == 400)
    link = lambda t: (("pkg/web/l", 0o120777), t); lies = bytearray(more(("pkg/web/x", "x" * 100))); at = lies.rindex(b"PK\1\2"); lies[at + 24:at + 28] = struct.pack("<I", 800 << 20); wrong = bytearray(more(("pkg/web/x", "x" * 100))); at = wrong.rindex(b"PK\1\2"); wrong[at + 16] ^= 1; locked = bytearray(more(("pkg/web/x", "x"))); at = locked.rindex(b"PK\1\2"); locked[at + 8] |= 1; at = locked.rindex(b"PK\3\4"); locked[at + 6] |= 1
    import warnings; warnings.simplefilter("ignore"); ok = {}
    for name, data in {"plain": zipped(base), "stored": zipped(base, zipfile.ZIP_STORED), "bzip2": zipped(base, zipfile.ZIP_BZIP2), "../": more(("../escape", "x")), "../../": more(("pkg/../../escape", "x")), "a leading slash": more(("/pkg/web/abs", "x")), "a drive": more(("C:\\pkg\\web\\d", "x")), "backslashes": more(("pkg\\web\\b\\c", "x")), "../ with backslashes": more(("pkg\\..\\..\\escape", "x")), "up and down again": more(("pkg/web/q/../r", "x")), "folders": more(("pkg/web/e/", ""), ("pkg/web/e/f", "x")), "a link": more(link("/etc/passwd")), "the same name twice": more(("pkg/web/index.html", "other")), "a file in a file": more(("pkg/web/index.html/x", "x")), "a zero byte": more(("pkg/web/a\0b", "x")), "an empty name": more(("", "x")), "too large by its own word": bytes(lies), "a wrong checksum": bytes(wrong), "locked": bytes(locked), "cut short": zipped(base)[:-30], "bytes in front": b"hello" + zipped(base), "a comment": (lambda b: b[:-2] + b"\3\0abc")(zipped(base)), "nothing": b"PK\5\6" + b"\0" * 18, "not a zip": b"x" * 500, "another version": zipped(webfiles("2.0.1")), "no page": zipped(base[:1]), "no version": zipped(base[1:]), "another root": zipped([(a.replace("pkg", "gkp"), b) for a, b in base]), "names that are not ASCII": more(("pkg/web/é日.txt", "x"))}.items(): ok[name] = attempt(name, data, "zip")
    check("zip: what may not be installed is not", all(ok[k] == 400 for k in ("../", "../../", "../ with backslashes", "too large by its own word", "a wrong checksum", "locked", "cut short", "another version", "no page")) and ok["plain"] == ok["stored"] == ok["folders"] == 200, ok); z = ok; ok = {}
    pax = lambda **k: entry(b"x", b"".join((lambda l: b"%d %s" % (l, r))(next(l for l in range(len(r), 999) if len(str(l)) + 1 + len(r) == l)) for r in (f"{a}={b}\n".encode() for a, b in k.items())), kind=b"x", magic=b"ustar\x0000"); long = b"pkg/web/" + b"d" * 90 + b"/" + b"f" * 80; f = entry(b"pkg/web/z", b"zz"); g = lambda b: gzip.compress(b, 1); py = io.BytesIO()
    with tarfile.open(fileobj=py, mode="w:gz") as t:
        for a, b in base: i = tarfile.TarInfo(a); i.size = len(b); t.addfile(i, io.BytesIO(b.encode()))
    broken = bytearray(g(tar0 + entry(b"pkg/web/r", random.Random(1).randbytes(60000)) + END)); broken[len(broken) // 2] ^= 255; badsum = bytearray(f); badsum[0] ^= 1
    cases = {"plain": tar0 + END, "folders": entry(b"pkg/", kind=b"5") + entry(b"./pkg/./web//", kind=b"5") + tar0 + END, "no end": tar0, "one empty block": tar0 + b"\0" * 512, "half a header": tar0 + b"x" * 100, "text after the end": tar0 + END + b"junk" * 200, "../": tar0 + entry(b"../escape", b"x") + END, "inner ..": tar0 + entry(b"pkg/web/../../../escape", b"x") + END, "..in a name": tar0 + entry(b"pkg/web/..x", b"x") + END, "absolute": tar0 + entry(b"/tmp/escape-opl", b"x") + END, "a symbolic link": tar0 + entry(b"pkg/web/l", kind=b"2", link=b"/etc/passwd") + END, "a hard link": tar0 + entry(b"pkg/web/l", kind=b"1", link=b"pkg/web/index.html") + END, "a pipe": tar0 + entry(b"pkg/web/l", kind=b"6") + END, "a device": tar0 + entry(b"pkg/web/l", kind=b"3") + END, "a holed file": tar0 + entry(b"pkg/web/l", kind=b"S") + END, "notes for all": entry(b"g", b"10 a=bcde\n", kind=b"g", magic=b"ustar\x0000") + tar0 + END, "a contiguous file": tar0 + entry(b"pkg/web/l", b"x", kind=b"7") + END, "an old header": tar0 + entry(b"pkg/web/o", b"old", magic=b"\0" * 8, kind=b"\0") + END, "a long name": tar0 + entry(b"././@LongLink", long + b"\0", kind=b"L") + entry(b"cut", b"long") + END, "two long names": tar0 + entry(b"x", b"a\0", kind=b"L") * 2 + f + END, "a long name for nothing": tar0 + entry(b"x", b"a\0", kind=b"L") + END, "a long name that climbs": tar0 + entry(b"x", b"../escape\0", kind=b"L") + f + END, "a long link name": tar0 + entry(b"x", b"zz\0", kind=b"K") + f + END, "a prefix": tar0 + entry(b"file", b"p", magic=b"ustar\x0000", prefix=b"pkg/web/pre") + END, "a prefix that climbs": tar0 + entry(b"escape", b"p", magic=b"ustar\x0000", prefix=b"pkg/../..") + END, "pax name": tar0 + pax(path="pkg/web/päx") + entry(b"no", b"pax") + END, "pax name that climbs": tar0 + pax(path="../escape") + entry(b"no", b"pax") + END, "pax size": tar0 + pax(size="3") + header(b"pkg/web/s", 0, magic=b"ustar\x0000") + pad(b"abc") + END, "pax rubbish": tar0 + entry(b"x", b"rubbish\n", kind=b"x", magic=b"ustar\x0000") + f + END, "two pax notes": tar0 + pax(path="pkg/web/q") * 2 + f + END, "binary size": tar0 + header(b"pkg/web/s", raw_size=b"\x80" + b"\0" * 10 + b"\3") + pad(b"abc") + END, "a huge size": tar0 + header(b"pkg/web/s", raw_size=b"\x80\0\0\0" + b"\xff" * 8) + END, "too large by its own word": tar0 + header(b"pkg/web/s", 800 << 20) + END, "more than there is": tar0 + header(b"pkg/web/s", 5000) + b"x" * 100, "a size that is no number": tar0 + header(b"pkg/web/s", raw_size=b"zzzzzzzzzzz\0") + END, "an empty size": tar0 + header(b"pkg/web/s", raw_size=b"\0" * 12) + END, "a wrong checksum": tar0 + bytes(badsum) + END, "a file twice": tar0 + entry(b"pkg/web/index.html", b"later") + END, "a file in a file": tar0 + entry(b"pkg/web/index.html/x", b"x") + END, "a file where a folder is": tar0 + entry(b"pkg/web", b"x") + END, "a program": tar0 + entry(b"pkg/web/run", b"#!", mode=0o711) + entry(b"pkg/web/set", b"#!", mode=0o4644) + END, "no name": tar0 + entry(b"", b"x") + END, "a dot": tar0 + entry(b"./", kind=b"5") + END, "nothing": END, "empty": b"", "another version": b"".join(entry(a.encode(), b.encode()) for a, b in webfiles("2.0.1")) + END}
    for name, raw in cases.items(): ok[name] = attempt(name, g(raw), "tar.gz")
    for name, data in {"made by Python": py.getvalue(), "not packed": tar0 + END, "damaged": bytes(broken), "cut short": g(tar0 + entry(b"pkg/web/r", random.Random(1).randbytes(60000)) + END)[:-20000], "a zip": zipped(base), "nothing at all": b"\x1f\x8b"}.items(): ok[name] = attempt(name, data, "tar.gz")
    check("tar.gz: what may not be installed is not", all(ok[k] == 400 for k in cases if any(w in k for w in ("../", "inner", "absolute", "link", "pipe", "device", "climbs", "huge", "too large", "more than", "wrong checksum")) and k not in ("a long link name",)) and ok["plain"] == ok["a long name"] == ok["pax name"] == ok["a program"] == ok["made by Python"] == 200, ok)
    r = random.Random(5); started = time.time(); seen = {}
    while time.time() - started < 12:  # Damage anywhere at all, signed as if it were right.
        fmt = r.choice(["zip", "tar.gz"]); raw = bytearray(tar0 + f + END if fmt == "tar.gz" else zipped(base + [("pkg/web/x", "x" * 100)]))
        for _ in range(r.randrange(1, 4)): i = r.randrange(len(raw) if fmt == "zip" else len(tar0)); raw[i] = r.choice([0, 255, 47, 46, r.randrange(256)])
        st = attempt("damage at random", g(bytes(raw)) if fmt == "tar.gz" else bytes(raw), fmt, fmt == "zip"); seen[st] = seen.get(st, 0) + 1
    print("     damaged at random:", seen, "refused only here:", stricter); check(f"{n} archives are unpacked or refused alike", set(seen) <= {200, 400}, seen); check("nothing got out of the staging folder", not [p for p in work.rglob("escape*")] and not pathlib.Path("/tmp/escape-opl").exists()); steady(ss, pids, "archives"); [s.stop() for s in ss]

def frontend():
    ss = pair("web", "apart"); pids = [s.handler() for s in ss]; z = zipped(webfiles("2.0.0")); p = package("frontend", "w.zip", z); web.put("w.zip", z); offer(manifest(packages=[p])); before = tree(ss[1].web)
    same(ss, "there is an update", "GET", W); same(ss, "an old tab asks", "GET", f"{W}?currentVersion=0.9.0")
    for name, q, how in [("a wrong SHA-256", {"sha": "0" * 64, "size": len(z)}, {}), ("a smaller size", {"sha": hashlib.sha256(z).hexdigest(), "size": len(z) - 1}, {}), ("a larger size", {"sha": hashlib.sha256(z).hexdigest(), "size": len(z) + 1}, {}), ("more than it says, without a length", {"sha": hashlib.sha256(z).hexdigest(), "size": len(z) - 1}, {"chunked": True}), ("less than it says, without a length", {"sha": hashlib.sha256(z).hexdigest(), "size": len(z) + 1}, {"chunked": True}), ("larger than allowed", {"sha": "0" * 64, "size": 50 * 1024 * 1024 + 1}, {})]: web.put("w.zip", z, **how); offer(manifest(packages=[package("frontend", "w.zip", z, **q)])); same(ss, name, "POST", f"{W}/install")
    for name, how in [("cut off", {"length": len(z) + 100}), ("not there", {"status": 404}), ("moved to plain HTTP elsewhere", {"status": 302, "to": "http://localhost:9/x"})]: web.put("w.zip", z, **how); offer(manifest(packages=[p])); same(ss, f"a package {name}", "POST", f"{W}/install", words=False)
    check("no failure touched the web app", all(tree(s.web) == before for s in ss) and not [x for s in ss for x in (s.data / "update-backups").glob("*")]); check("Blood leaves nothing of a failed download", not list((ss[1].data / "updates").glob("*")), list((ss[1].data / "updates").glob("*")))
    # A large file being played goes on while the files under it are replaced.
    (ss[1].web / "big.bin").write_bytes(os.urandom(1 << 20) * 30); big = hashlib.sha256((ss[1].web / "big.bin").read_bytes()).hexdigest(); (ss[1].web / "big.bin").chmod(0o644); c = http.client.HTTPConnection("127.0.0.1", ss[1].port, timeout=60); c.request("GET", "/big.bin"); x = c.getresponse(); got = hashlib.sha256(x.read(1000)); (ss[0].web / "big.bin").write_bytes((ss[1].web / "big.bin").read_bytes())
    stop = threading.Event(); missed = []
    def reload():
        while not stop.is_set(): (lambda r: missed.append(r) if r[0] != 200 or "<title>web" not in r[1] else None)(ss[1].ask("GET", "/", tok=False))
    t = threading.Thread(target=reload); t.start(); web.put("w.zip", z, 302, to=lambda at: f"{at}real.zip"); web.put("real.zip", z); old = tree(ss[1].web); same(ss, "the update, from another address", "POST", f"{W}/install"); stop.set(); t.join(); got.update(x.read()); check("someone loading the page meanwhile always got one", not missed, missed[:2]); check("a file on its way arrives whole", got.hexdigest() == big)
    a, b = [tree(s.web) for s in ss]; check("the same new files", a == b and "assets/b.js" in b and "assets/a.js" not in b, (a, b)); check("the page is the new one", all("web 2.0.0" in s.ask("GET", "/", tok=False)[1] for s in ss)); same(ss, "now up to date", "GET", W); same(ss, "nothing to install", "POST", f"{W}/install")
    kept = [sorted(tree(s.data / "update-backups").items()) for s in ss]; name = lambda k: [(re.sub(r"^\d{13}", "WHEN", n), v) for n, v in k]; check("the old files are kept alike", name(kept[0]) == name(kept[1]) and any(n.endswith("-frontend/.completed") for n, _ in kept[1]), (name(kept[0])[:6], name(kept[1])[:6])); n = next((ss[1].data / "update-backups").glob("*-frontend")); check("and are what they were", tree(n / "web") == old)
    for s in ss: d = s.data / "update-backups"; [(d / x).mkdir() for x in ("5-frontend", "6-frontend", "7-readalong-sync", "8", "note", "9-frontend")]; [(d / x / ".completed").write_text("") for x in ("5-frontend", "6-frontend", "7-readalong-sync", "8")]; (d / "6-frontend/restore-required").write_text(""); (d / "99999999999999999999999-frontend").mkdir(); (d / "4-frontend").symlink_to(d / "8")
    z3 = zipped(webfiles("3.0.0")); web.put("w3.zip", z3); offer(manifest("3.0.0", [package("frontend", "w3.zip", z3, "3.0.0")])); same(ss, "the next one", "POST", f"{W}/install"); k = [sorted(re.sub(r"^\d{13}", "WHEN", p.name) for p in (s.data / "update-backups").iterdir()) for s in ss]; check("the same old copies are tidied, and none a rollback may need", k[0] == k[1] and k[1].count("WHEN-frontend") == 1 and "6-frontend" in k[1] and "9-frontend" in k[1] and "5-frontend" not in k[1], k)
    # A folder that cannot be written.
    if os.getuid():
        z4 = zipped(webfiles("4.0.0")); web.put("w4.zip", z4); offer(manifest("4.0.0", [package("frontend", "w4.zip", z4, "4.0.0")])); was = tree(ss[1].web)
        for s in ss: s.home.chmod(0o555)
        r = ask2(ss, "POST", f"{W}/install"); [s.home.chmod(0o755) for s in ss]; check("a folder that cannot be written: refused and unharmed", r[0][0] == r[1][0] == 400 and tree(ss[1].web) == was and not [p for p in ss[1].home.iterdir() if p.name.startswith(".operalibre")], r); print("    ", r[1][1]["message"])
        for s in ss: (s.data / "updates").chmod(0o555) if (s.data / "updates").exists() else None
        r = ask2(ss, "POST", f"{W}/install"); [(s.data / "updates").chmod(0o755) for s in ss]; check("a staging folder that cannot be written", r[0][0] == r[1][0] == 400 and tree(ss[1].web) == was, r)
    # Two at once, and what may not happen meanwhile.
    seen = len(web.seen)
    gate = threading.Event(); web.put("w4.zip", z4, wait=gate); out = [[], []]; ts = [threading.Thread(target=lambda i=i, s=s: out[i].append(s.ask("POST", f"{W}/install"))) for i, s in enumerate(ss)]; [t.start() for t in ts]; until(lambda: len([1 for w, p, _ in web.seen[seen:] if p == "w4.zip"]) >= 2)
    destination = ss[1].home / "moved"
    attempt = ss[1].ask("POST", "/api/library/migration", {"destination": str(destination), "confirmed": True})
    check("a move cannot interrupt an installer waiting for its package", attempt[0] == 409 and not destination.exists(), attempt)
    same(ss, "a second install meanwhile", "POST", f"{W}/install"); same(ss, "another channel meanwhile", "PUT", f"{S}/channel", {"channel": "nightly"}); r = ss[1].ask("GET", "/api/admin/backup"); check("a backup need not wait for it", r[0] == 200, r); check("listening goes on", ss[1].ask("GET", "/api/books")[0] == 200); gate.set(); [t.join() for t in ts]; check("the first one finishes", out[0][0][0] == out[1][0][0] == 200, out)
    # A crash in the middle of one leaves the old files and does not block the next.
    gate = threading.Event(); z5 = zipped(webfiles("5.0.0")); web.put("w5.zip", z5, wait=gate); offer(manifest("5.0.0", [package("frontend", "w5.zip", z5, "5.0.0")])); s = ss[1]; was = tree(s.web); out = []; t = threading.Thread(target=lambda: out.append(s.ask("POST", f"{W}/install"))); t.start(); until(lambda: [1 for w, p, _ in web.seen if p == "w5.zip"]); os.kill(s.handler(), signal.SIGKILL); t.join(); gate.set(); web.put("w5.zip", z5)
    check("a crash meanwhile: an error, and the old files stay", out[0][0] == 500 and tree(s.web) == was, out); r = until(lambda: (lambda r: r if r[0] != 503 else None)(s.ask("POST", f"{W}/install"))); check("and it can be installed after that", r and r[0] == 200 and "5.0.0" in (s.web / "VERSION.txt").read_text(), r); [s.stop() for s in ss]
    for layout in ("whole", "loose"): ss = pair(f"web-{layout}", layout); offer(manifest(packages=both([p]))); same(ss, f"{layout}: status", "GET", W); same(ss, f"{layout}: install", "POST", f"{W}/install"); same(ss, f"{layout}: the server", "GET", S); same(ss, f"{layout}: the add-on", "GET", D); [s.stop() for s in ss]
    ss = pair("web-other", "apart"); [(s.root / "VERSION.txt").write_text("1.0.1\n") for s in ss]; offer(manifest(packages=both([p]))); same(ss, "a program of another version than its folder", "GET", S); [(s.web / "VERSION.txt").unlink() for s in ss]; same(ss, "a web app without a version", "GET", f"{W}?refresh=true"); [(s.web / "index.html").unlink() for s in ss]; same(ss, "a web app without a page", "GET", f"{W}?refresh=true"); [s.stop() for s in ss]

def addon_files(v="1.0.0", platform=HERE, **k): return [("pkg/ADDON.json", json.dumps({"schemaVersion": 1, "id": "readalong-sync", "version": v, "platform": platform, "protocolVersion": 1, "cli": "bin/node", "cliArgs": ["cli.mjs"], "ffmpeg": "bin/ffmpeg", "recognizer": "recognize.mjs", **k})), ("pkg/bin/node", f"#!/bin/sh\n# {v}\n"), ("pkg/bin/ffmpeg", "#!/bin/sh\n"), ("pkg/cli.mjs", ""), ("pkg/recognize.mjs", "")]
def give(v="1.0.0", files=None, version=None, **k): z = zipped(files or addon_files(v, **k)); web.put("a.zip", z); offer(manifest(packages=[package("readalong-sync", "a.zip", z, version or v, protocol=1)]))
def addon():
    ss = pair("addon", "apart"); pids = [s.handler() for s in ss]; at = lambda s: s.root / "addons/readalong-sync"; kept = lambda s: sorted(re.sub(r"^\d{13}", "WHEN", str(p.relative_to(s.data / "update-backups"))) for p in (s.data / "update-backups").rglob("*"))
    offer(manifest()); same(ss, "no add-on for this", "GET", D); same(ss, "removing what is not there", "DELETE", D); same(ss, "nothing to install", "POST", f"{D}/install"); give(); same(ss, "there is one", "GET", f"{D}?refresh=true")
    for name, k in [("another version inside", {"version": "1.0.1"}), ("another platform", {"platform": "macos-x64"}), ("another protocol", {"protocolVersion": 2}), ("another name", {"id": "x"}), ("a path that climbs", {"cli": "../../bin/sh"}), ("an absolute path", {"cli": "/bin/sh"}), ("a part that climbs", {"cliArgs": ["../x"]}), ("a recognizer that climbs", {"recognizer": "../x"}), ("no program", {"cli": "bin/none"}), ("a missing part", {"cliArgs": ["none.mjs"]}), ("no ffmpeg", {"ffmpeg": "none"})]: give(**k); same(ss, f"an add-on with {name}", "POST", f"{D}/install", words=False)
    give(files=addon_files()[1:]); same(ss, "an add-on without its description", "POST", f"{D}/install", words=False); check("none of these was installed", not any(at(s).exists() for s in ss) and not any(list((s.data / "update-backups").glob("*")) for s in ss) and not list((ss[1].data / "updates").glob("*")))
    give(recognizer="none.mjs"); same(ss, "installed, without a recognizer", "POST", f"{D}/install"); a, b = [tree(at(s)) for s in ss]; check("the same files, ready to run", a == b and b["bin/node"][0] == "0o755", (a, b)); check("a first install keeps no empty copy", kept(ss[0]) == kept(ss[1]) == [], [kept(s) for s in ss])
    same(ss, "switched on", "PUT", f"{D}/enabled", {"enabled": True}); same(ss, "in use", "GET", "/api/alignment/status"); give("1.1.0"); same(ss, "a newer one", "GET", f"{D}?refresh=true"); old = tree(at(ss[1])); (at(ss[0]) / "extra").write_text("e"); (at(ss[1]) / "extra").write_text("e"); same(ss, "updated, still on", "POST", f"{D}/install"); a, b = [tree(at(s)) for s in ss]; check("the same new files, nothing old among them", a == b and "extra" not in b); check("the old one is kept alike", kept(ss[0]) == kept(ss[1]) and "WHEN-readalong-sync/readalong-sync/extra" in kept(ss[1]), [kept(s) for s in ss])
    give("1.0.5"); same(ss, "an older one is no update", "GET", f"{D}?refresh=true"); (ss[1].data / "x.sync.json").write_text("map")
    # A link in it stops Rust from making its copy. Moving the folder needs no copy.
    "OTHER_DISK" in os.environ or (at(ss[1]) / "l").symlink_to("cli.mjs"); r = ss[1].ask("DELETE", D); (at(ss[1]) / "l").unlink(missing_ok=True); r0 = ss[0].ask("DELETE", D); check("removed, and off", r[0] == r0[0] == 200 and plain(ss[0], r0[1]) == plain(ss[1], r[1]), (r0, r)); check("it is gone, its copy is kept, maps stay", not at(ss[1]).exists() and (ss[1].data / "x.sync.json").exists() and "WHEN-readalong-sync/readalong-sync/cli.mjs" in kept(ss[1])); same(ss, "off again", "GET", "/api/alignment/status"); r = [json.loads((s.data / "experimental-features.json").read_text()) for s in ss]; check("the switches are stored alike", r[0] == r[1], r)
    # Nothing is changed under a book that is being made.
    give(); same(ss, "back again", "POST", f"{D}/install")
    steady(ss, pids, "add-on"); s = ss[1]; s.stop(); (s.data / "sync-jobs.json").write_text(json.dumps([{"queuePosition": 1, "pauseRequested": False, "id": "aaaaaaaaaaaaaaaa", "kind": "sync-generate", "targetId": "b", "status": "queued", "startedAt": "1", "runningAt": None, "finishedAt": None, "exitCode": None, "output": "", "error": None, "progress": None}])); s.start(); r = s.ask("DELETE", D); check("a queued book keeps the add-on in place", r[0] == 409 and at(s).exists(), r); [s.stop() for s in ss]

def trial():
    T = {"X-OperaLibre-Update-Trial": "tok-1"}; P = "/api/update-trial/commit"; ss = pair("trial", "whole"); own = [s.tok for s in ss]; r = ask2(ss, "POST", P); check("without a trial there is nothing to commit", r[0] == r[1] and r[1][0] == 404, r); check("Blood says which process it is", (ss[1].data / "operalibre-server.pid").read_text() == str(ss[1].pid) and (ss[1].data / "operalibre-server.pid").stat().st_mode & 0o777 == 0o600)
    for s in ss: s.stop(); (s.data / "sync-jobs.json").write_text("{nope"); s.extra["OPERALIBRE_UPDATE_TRIAL"] = "tok-1"; s.start()
    def both_(name, m, p, b=None, h={}, words=True):
        r = [(lambda x: (x[0], x[1] if words else None, s.heads.get("retry-after")))(s.ask(m, p, b, h)) for s in ss]; check(f"{name} ({r[1][0]})", r[0] == r[1], r); return r
    for m, p, b in [("GET", "/api/books", None), ("GET", "/api/auth/me", None), ("GET", "/abs/api/libraries", None), ("GET", "/api/opds", None), ("POST", "/api/auth/login", {"username": "Ann", "password": PW}), ("POST", "/abs/login", {"username": "Ann", "password": PW}), ("GET", "/api/update", None), ("HEAD", "/api/health", None), ("POST", "/api/library/upload", {"x": 1})]: r = both_(f"in a trial: {m} {p}", m, p, b); assert r[1][0] == 503
    both_("the health check answers", "GET", "/api/health", words=False); both_("the web app loads", "GET", "/"); both_("its files too", "GET", "/assets/a.js")
    both_("a commit without the token", "POST", P); both_("with another", "POST", P, h={"X-OperaLibre-Update-Trial": "tok-2"}); both_("still closed", "GET", "/api/books"); check("the queue was not touched", all((s.data / "sync-jobs.json").read_text() == "{nope" for s in ss))
    ip = next((a for a in subprocess.run(["hostname", "-I"], capture_output=True, text=True).stdout.split() if ":" not in a), None); s = ss[1]
    s.stop(); c = (s.root / "server.config").read_text(); (s.root / "server.config").write_text(c + "host = 0.0.0.0\n"); s.start(); k = http.client.HTTPConnection(ip, s.port, timeout=9); k.request("POST", P, headers={**T, "X-Forwarded-For": "127.0.0.1"}); r = k.getresponse(); check("not from another address, whatever a header says", r.status == 403, r.status); k.close(); s.stop(); (s.root / "server.config").write_text(c); s.start()
    s = ss[1]; queue = s.data / "sync-jobs.json"; queue.unlink(); queue.mkdir()
    status, body = s.ask("POST", P, h=T)
    check("an unreadable sync queue keeps the trial closed and can be repaired", status == 500 and queue.is_dir() and not (s.data / "update-trial-committed").exists() and s.ask("GET", "/api/books")[0] == 503, (status, body))
    queue.rmdir(); queue.write_text("{nope")
    for s in ss: (s.data / "update-trial-committed").mkdir()
    both_("a commit that cannot be recorded", "POST", P, h=T, words=False); both_("leaves it closed", "GET", "/api/books"); [(s.data / "update-trial-committed").rmdir() for s in ss]
    both_("the commit", "POST", P, h=T); check("is recorded alike", all((s.data / "update-trial-committed").read_text() == "tok-1" and (s.data / "update-trial-committed").stat().st_mode & 0o777 == 0o600 for s in ss)); both_("again", "POST", P, h=T); both_("open", "GET", "/api/books"); q = [sorted(p.name for p in s.data.glob("sync-jobs*")) for s in ss]; check("the queue was taken up at the commit", q[0] == q[1] == ["sync-jobs.json.unreadable"], q)
    s = ss[1]; (s.data / "update-trial-committed").unlink(); h = s.handler(); os.kill(h, signal.SIGKILL); check("a new request handler stays open, though the updater has removed the record", until(lambda: s.handler() != h) and until(lambda: s.ask("GET", "/api/books")[0] == 200)); f = children(s.pid)[0]; os.kill(f, signal.SIGKILL); check("and so does a new connection process", until(lambda: children(s.pid) and children(s.pid)[0] != f) and until(lambda: s.ask("GET", "/api/books")[0] == 200))
    s.stop(); s.extra["OPERALIBRE_UPDATE_TRIAL"] = "tok-3"; s.start(); check("the next update's trial is closed again", s.ask("GET", "/api/books")[0] == 503); h = s.handler(); os.kill(h, signal.SIGKILL); check("a crash in a trial does not open it", until(lambda: s.handler() != h) and until(lambda: s.ask("GET", "/api/health")[1]["ready"]) and s.ask("GET", "/api/books")[0] == 503); (s.data / "update-trial-committed").write_text("tok-3"); os.kill(s.handler(), signal.SIGKILL); time.sleep(.3); check("a crash right after the record does", until(lambda: s.ask("GET", "/api/books")[0] == 200)); [s.stop() for s in ss]

LAYOUT = os.environ.get("LAYOUT", "whole")  # `apart`: an update leaves the web app alone.
def handoff():
    """The whole way with the real updater, which is the Rust launcher's program: a Blood server replaced by another."""
    def program(v, exe=blood, engine="blood", updater=launcher, **k):
        d = work / "made" / v; shutil.rmtree(d, True); p = d / "pkg"; (p / "web").mkdir(parents=True); (p / "web/index.html").write_text(f"<title>web {v}</title>"); (p / "VERSION.txt").write_text(v + "\n"); (p / "UPDATE.json").write_text(json.dumps({"schemaVersion": 1, "version": v, "platform": HERE, **({"engine": engine} if engine else {})}))
        for n, x in (("operalibre-server", exe), ("operalibre-updater", updater)): (p / n).write_text(x) if x.startswith("#!") else shutil.copy2(x, p / n); (p / n).chmod(0o755)
        f = d / "p.tar.gz"
        with tarfile.open(f, "w:gz", compresslevel=1) as t: t.add(p, "pkg")
        web.put(f"{v}.tar.gz", f); return package("server-blood", f"{v}.tar.gz", None, v, sha=hashlib.sha256(f.read_bytes()).hexdigest(), size=f.stat().st_size, **k)
    s = Server("blood", "hand", LAYOUT, start=False); page = "web 2.0.0" if LAYOUT == "whole" else "web 1.0.0"; s.version = str(s.root / "VERSION.txt"); (s.lib / "Book").mkdir(); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=3", "-b:a", "8k", str(s.lib / "Book/a.mp3")], check=True); s.start(); s.setup(); first = s.pid; hand = s.handler(); install = lambda b=None: s.ask("POST", f"{S}/install", b); log = lambda: (s.data / "update.log").read_text()[-900:] if (s.data / "update.log").exists() else ""
    def up(): s.pid = int((s.data / "operalibre-server.pid").read_text()); return s.ask("GET", "/api/health")[1]["ready"] and s.ask("GET", "/api/books")[0] == 200
    # A release with only the Rust server.
    offer(manifest(packages=[package("server", "rust.tar.gz", b"x")])); r = s.ask("GET", f"{S}?refresh=true"); check("a Rust package is never offered for this server", r[0] == 200 and not r[1]["canAutoUpdate"] and "Blood build" in r[1]["message"] and r[1]["updateAvailable"], r); print("    ", r[1]["message"]); r = install(); check("nor installed", r[0] == 400 and not [1 for _, p, _ in web.seen if p == "rust.tar.gz"], r)
    for name, k, say in [("a package without the mark", {"engine": None}, "another kind of server"), ("a package marked as another", {"engine": "rust"}, "another kind of server"), ("an updater that gives up at once", {"updater": "#!/bin/sh\necho no; exit 3\n"}, "stopped at once"), ("an updater that is no program", {"updater": "#!/none\n"}, "")]: offer(manifest(packages=[program("2.0.0", **k)])); r = install(); check(f"{name}: refused, and the server stays up", r[0] == 400 and say in r[1]["message"] and s.ask("GET", "/api/books")[0] == 200 and s.handler() == hand and not list((s.data / "updates").glob("*")), r)
    p2 = program("2.0.0"); offer(manifest(packages=[p2])); check("a stale wish is refused", install({"version": "1.9.0"})[0] == 400 and install({"channel": "nightly"})[0] == 400); c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); b4 = s.ask("GET", "/api/books")[1]
    family = [first, *children(first), hand]; t = time.time(); r = install({"channel": "stable", "version": "2.0.0"}); check("the update starts", r == (200, {"version": "2.0.0", "restarting": True}), (r, log())); ok = until(lambda: not alive(first), 45); gone = time.time() - t; check(f"all three processes are gone ({gone:.1f} s)", ok and not any(map(alive, family)), [x for x in family if alive(x)])
    ok = until(lambda: (s.data / "update-result.txt").exists() and up(), 60); check(f"the new server is up and open ({time.time() - t:.1f} s)", ok, (log(), (s.home / "log").read_text()[-900:])); r = s.ask("GET", S); check("it tells how it went", r[1]["lastUpdateResult"] == "Succeeded: 2.0.0" and r[1]["currentVersion"] == "2.0.0" and not r[1]["updateAvailable"], r)
    check("it is another process, the right page, and the same account and books", s.pid != first and page in s.ask("GET", "/", tok=False)[1] and s.ask("GET", "/api/books")[1] == b4); check("the record is gone, and the old version is kept", not (s.data / "update-trial-committed").exists() and [p for p in (s.data / "update-backups").glob("*/operalibre-server")] and not list((s.data / "update-backups").glob("*/data")))
    h = s.handler(); os.kill(h, signal.SIGKILL); check("a crash after the update does not close it", until(lambda: s.handler() != h and s.ask("GET", "/api/books")[0] == 200))
    # New versions that do not work. Data is put back as well when the new one changed it.
    n = 3
    for name, exe in [("one that does not start", "#!/bin/sh\nexit 1\n"), ("one that starts and dies", "#!/bin/sh\necho broken >> \"$HOME/tried\"; sleep 1; exit 2\n")]:
        v = f"{n}.0.0"; n += 1; offer(manifest(v, [program(v, exe)])); (s.data / "update-result.txt").unlink(); was = s.pid; r = install(); assert r[0] == 200, (r, log()); ok = until(lambda: (s.data / "update-result.txt").exists() and up(), 60); r = s.ask("GET", S); check(f"{name}: the old one is back", ok and r[1]["lastUpdateResult"].startswith("Failed: The update failed and OperaLibre restored") and r[1]["currentVersion"] == "2.0.0" and s.pid != was and page in s.ask("GET", "/", tok=False)[1] and s.ask("GET", "/api/books")[1] == b4, (r, log()))
    s.stop(); check("stopping it leaves nothing", until(lambda: not [p for p in pathlib.Path("/proc").iterdir() if p.name.isdigit() and str(s.home) in (lambda q: os.readlink(q) if os.access(q, os.R_OK) else "")(p / "exe")], 10))

def peak(pids): return sum(int(re.search(r"VmHWM:\s+(\d+)", pathlib.Path(f"/proc/{p}/status").read_text())[1]) for p in pids) / 1024
def speed():
    mb = int(os.environ.get("SPEED_MB", "200")); r = random.Random(3); part = work / "part"; part.write_bytes(b"".join(r.randbytes(700) + b"a" * 1348 for _ in range(1024))); ss = pair("speed", "apart"); f = work / "a.tar.gz"
    with tarfile.open(f, "w:gz", compresslevel=1) as t:
        for n, d in addon_files(): i = tarfile.TarInfo(n); i.size = len(d); t.addfile(i, io.BytesIO(d.encode()))
        for i in range(mb // 2): t.add(part, f"pkg/model/{i}")
    h = hashlib.sha256()
    with open(f, "rb") as x: [h.update(b) for b in iter(lambda: x.read(1 << 20), b"")]
    web.put("a.tar.gz", f); offer(manifest(packages=[package("readalong-sync", "a.tar.gz", None, "1.0.0", sha=h.hexdigest(), size=f.stat().st_size)])); print(f"     {f.stat().st_size >> 20} MB packed, {mb} MB unpacked, in {mb // 2} files")
    for s in ss:
        family = [s.pid] if s.kind == "rust" else [s.pid, *children(s.pid), s.handler()]; before = peak(family)
        for what, m, p in (("install", "POST", f"{D}/install"), ("replace", "POST", f"{D}/install"), ("remove", "DELETE", D)): t = time.time(); q = s.ask(m, p); took = time.time() - t; assert q[0] == 200, q; print(f"     {s.kind:5} {what:7} {took:6.2f} s   most memory {peak(family):4.0f} MB (before {before:.0f})", flush=True)
        s.stop()
for p in PARTS: print(f"== {p}", flush=True); {"manifests": manifests, "archives": archives, "web": frontend, "addon": addon, "trial": trial, "handoff": handoff, "speed": speed}[p]()
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
