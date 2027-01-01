#!/usr/bin/env python3
"""verify_mac.py TRIAL: attacks the Mac app's page server and its updater from outside. Best run without a network."""
import base64, concurrent.futures, hashlib, http.server, io, json, os, pathlib, random, socket, ssl, subprocess, sys, tempfile, threading, time, urllib.request, zipfile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "shared/test")); import certs
trial, good, bad = os.path.abspath(sys.argv[1]), 0, 0
def check(what, ok, note=""):
    global good, bad
    good, bad = good + bool(ok), bad + (not ok)
    if not ok: print("FAIL", what, note)
tmp = pathlib.Path(tempfile.mkdtemp(prefix="opl-mac-"))

# The page server.
web = tmp / "pages"; (web / "assets").mkdir(parents=True); (web / "index.html").write_text("<p>home"); big = random.Random(1).randbytes(6_000_000); (web / "assets/a b.js").write_bytes(big); (web / "x.WASM").write_bytes(b"\0asm"); (web / "empty.css").write_bytes(b"")
(tmp / "secret").write_text("secret"); os.symlink(tmp / "secret", web / "link.html"); os.symlink(web / "index.html", web / "inside.html")
other = tmp / "other"; other.mkdir(); (other / "index.html").write_text("<p>other")
which = tmp / "which"; which.write_text(str(web))
def free():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]
port = free()
def begin(): p = subprocess.Popen([trial, "serve", str(which), str(port)], stdout=subprocess.PIPE, text=True); return p, p.stdout.readline().strip()
p, line = begin(); check("it starts", line == "ready", line)
def raw(text, wait=5, chunks=None):
    with socket.create_connection(("127.0.0.1", port), timeout=wait) as s:
        for c in chunks or [text]: s.sendall(c); chunks and time.sleep(0.03)
        out = b""
        try:
            while (b := s.recv(65536)): out += b
        except (TimeoutError, ConnectionResetError): pass
        return out
def get(path, method="GET"):
    out = raw(f"{method} {path} HTTP/1.1\r\nHost: x\r\n\r\n".encode()); head, _, body = out.partition(b"\r\n\r\n")
    lines = head.decode().split("\r\n"); return lines[0][9:], dict(l.lower().split(": ", 1) for l in lines[1:]), body
for path, status, kind, body in [("/", "200 OK", "text/html", b"<p>home"), ("/index.html?x=/../y", "200 OK", "text/html", b"<p>home"), ("/assets/a%20b.js", "200 OK", "text/javascript", big), ("/x.WASM", "200 OK", "application/wasm", b"\0asm"), ("/empty.css", "200 OK", "text/css", b""), ("/none", "404 Not Found", "text/plain", b"Not found"), ("/assets", "404 Not Found", "text/plain", b"Not found"), ("/../secret", "403 Forbidden", "text/plain", b"Forbidden"), ("/%2e%2e/secret", "403 Forbidden", "text/plain", b"Forbidden"), ("/assets/..%2f..%2fsecret", "403 Forbidden", "text/plain", b"Forbidden"), ("/link.html", "403 Forbidden", "text/plain", b"Forbidden"), ("/inside.html", "200 OK", "text/html", b"<p>home"), ("/%", "200 OK", "text/html", b"<p>home")]:
    s, h, b = get(path); check(f"{path} answers", (s, h.get("content-type"), b) == (status, kind, body), f"{s} {h} {len(b)}"); check(f"{path} tells its length", h.get("content-length") == str(len(body)) and h.get("cache-control") == "no-store")
s, h, b = get("/assets/a%20b.js", "HEAD"); check("HEAD has no body", b == b"" and h["content-length"] == str(len(big)))
check("a question in pieces", b"<p>home" in raw(b"", chunks=[b"GET / HT", b"TP/1.1\r\nHost", b": x\r\n", b"\r\n"]))
idle = [socket.create_connection(("127.0.0.1", port)) for _ in range(20)]
slow = socket.create_connection(("127.0.0.1", port)); slow.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); slow.sendall(b"GET /assets/a%20b.js HTTP/1.1\r\n\r\n"); time.sleep(0.2)
t = time.time(); check("idle and slow callers hold up nobody", get("/")[2] == b"<p>home" and time.time() - t < 1)
with concurrent.futures.ThreadPoolExecutor(12) as pool: check("many at once", all(x[2] == big for x in pool.map(lambda _: get("/assets/a%20b.js"), range(40))))
for s in idle + [slow]: s.close()
rnd = random.Random(7)
for _ in range(300): raw(rnd.randbytes(rnd.randint(1, 300)) + b"\r\n\r\n", wait=0.5)
check("300 pieces of nonsense later it still answers", get("/")[2] == b"<p>home" and p.poll() is None)
which.write_text(str(other)); check("another folder counts from the next question on", get("/")[2] == b"<p>other")
q = subprocess.run([trial, "serve", str(which), str(port)], capture_output=True, text=True, timeout=5); check("a second app is refused the address", q.returncode == 1 and "refused" in q.stdout, q.stdout)
p.kill(); p.wait(); p, line = begin(); check("it starts again at once after a kill", line == "ready", line); p.kill(); p.wait()

# The updater, against a release server of its own.
certs.ca("root"); certs.leaf("here", "root", "DNS:localhost")
key, stranger = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
def public(k): return base64.b64encode(k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)).decode()
def keyid(k): return hashlib.sha256(k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)).hexdigest()[:16]
def signed(kind, payload, *keys): text = json.dumps(payload); return {"payload": text, "signatures": [{"keyid": keyid(k), "sig": base64.b64encode(k.sign(f"operalibre-signed-v1\n{kind}\n{text}".encode())).decode()} for k in keys]}
served, seen = {}, []
class Shop(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        seen.append(self.path); r = served.get(self.path, (404, {}, b""))
        if callable(r): return r(self)
        self.send_response(r[0]); [self.send_header(*h) for h in r[1].items()]; "Content-Length" in r[1] or self.send_header("Content-Length", str(len(r[2]))); self.end_headers()
        try: self.wfile.write(r[2])
        except OSError: pass
    def log_message(self, *a): pass
shop = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Shop); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(certs.d + "/here.pem", certs.d + "/here.key"); shop.socket = c.wrap_socket(shop.socket, server_side=True); threading.Thread(target=shop.serve_forever, daemon=True).start()
base = f"https://localhost:{shop.server_port}"
def package(version="1.1.0", files=None, root="operalibre-frontend", pack=zipfile.ZIP_DEFLATED):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w", pack) as z:
        for n, d in (files or {f"{root}/web/index.html": f"<title>{version}", f"{root}/web/VERSION.txt": version + "\n", f"{root}/web/assets/": "", f"{root}/web/assets/a.js": "x" * 5000}).items(): z.writestr(n, d)
    return b.getvalue()
def offer(data, version="1.1.0", **more): return {"component": "frontend", "platform": "any", "version": version, "url": base + "/p.zip", "sha256": hashlib.sha256(data).hexdigest(), "size": len(data), "format": "zip", "root": "operalibre-frontend", **more}
def manifest(*packages, version="1.1.0", **more): return {"type": "manifest", "schema": 1, "version": version, "releaseUrl": base, "packages": list(packages), **more}
homes = 0
def run(home=None, **files):
    global homes
    if home is None:
        homes += 1; home = tmp / f"home{homes}"; (home / "Bundle/Web").mkdir(parents=True); (home / "Bundle/Web/index.html").write_text("old"); (home / "Bundle/Web/VERSION.txt").write_text("1.0.0"); (home / "root.pem").write_text(open(certs.d + "/root.pem").read())
    subprocess.run(["rm", "-rf", str(home / "work")]); r = subprocess.run([trial, "update", str(home), base + "/m.json", public(key)], capture_output=True, text=True, timeout=30, env={"HOME": str(home), "PATH": "/nowhere"})
    now = (home / "Support/Web/VERSION.txt").read_text().strip() if (home / "Support/Web/VERSION.txt").exists() else None
    return r.stdout.strip(), now, home
def case(what, m, zipped, want, version="1.0.0", keys=(key,), roots=None, home=None, extra=None):
    e = signed("manifest", m, *keys); roots and e.update(roots=roots)
    served.clear(); served["/m.json"] = (200, {}, json.dumps(e).encode()); served["/p.zip"] = (200, {}, zipped); served.update(extra or {})
    out, now, home = run(home); check(what, want in out and now == version, f"{out} | {now}"); check(what + ": nothing is left behind", not list((home / "Support").glob(".staging-*"))); return home
z = package()
h = case("a new release is installed", manifest(offer(z)), z, "installed 1.1.0", "1.1.0"); check("it is marked until it starts", (h / "Support/Web/.unconfirmed-frontend").read_text() == f"1.1.0 {hashlib.sha256(z).hexdigest()}"); check("the old pages are kept", (h / "Support/Web.previous/index.html").read_text() == "old" and (h / "Support/Web/assets/a.js").read_text() == "x" * 5000)
case("then there is nothing newer", manifest(offer(z)), z, "nothing newer", "1.1.0", home=h)
(h / "Support/.rejected-frontend-releases").write_text(f"1.2.0 {'ab' * 32}\n"); case("a rejected release is held back", manifest(offer(z, "1.2.0", sha256="AB" * 32)), z, "held back 1.2.0", "1.1.0", home=h)
stored = package(pack=zipfile.ZIP_STORED); case("a stored archive", manifest(offer(stored)), stored, "installed", "1.1.0")
case("an unsigned manifest", manifest(offer(z)), z, "not signed", keys=()); case("a stranger's manifest", manifest(offer(z)), z, "not signed", keys=(stranger,))
case("another file than announced", manifest(offer(z)), package("1.1.1"), "checksum"); case("a shorter file", manifest(offer(z)), z[:-1], "checksum"); case("a longer file", manifest(offer(z)), z + b"x", "checksum")
case("too large", manifest(offer(z, size=60_000_000)), z, "package size")
for what, files, want in [("no index.html", {"operalibre-frontend/web/VERSION.txt": "1.1.0"}, "missing index.html"), ("another version inside", {"operalibre-frontend/web/index.html": "x", "operalibre-frontend/web/VERSION.txt": "1.0.9"}, "version marker"), ("another folder", {"other/web/index.html": "x"}, "missing index.html"), ("a name that leads out", {"../../evil": "x"}, "could not extract"), ("a whole path", {"/tmp/opl-evil": "x"}, "could not extract"), ("a hidden way out", {"operalibre-frontend/web/../../../evil": "x"}, "could not extract"), ("a file twice over a folder", {"operalibre-frontend/web": "x", "operalibre-frontend/web/index.html": "x"}, "could not extract")]:
    y = package(files=files); case(what, manifest(offer(y)), y, want)
broken = bytearray(z); broken[60] ^= 255; broken = bytes(broken); case("a damaged archive with the right sum", manifest(offer(broken)), broken, "could not extract")
for n in range(40):
    y = bytearray(z); [y.__setitem__(rnd.randrange(len(y)), rnd.randrange(256)) for _ in range(rnd.randint(1, 4))]; y = bytes(y); served.clear(); served["/m.json"] = (200, {}, json.dumps(signed("manifest", manifest(offer(y)), key)).encode()); served["/p.zip"] = (200, {}, y); out, now, _ = run()
    check(f"damage {n} is refused or harmless", ("refused" in out and now == "1.0.0") or ("installed" in out and now == "1.1.0"), f"{out} {now}")
rotate = lambda *by: signed("root", {"type": "root", "version": 2, "threshold": 1, "keys": [{"keyid": keyid(stranger), "publicKey": public(stranger)}]}, *by)
h = case("a key change is followed", manifest(offer(z)), z, "installed", "1.1.0", keys=(stranger,), roots=[rotate(key, stranger)]); check("and kept", json.loads((h / "Support/update-roots.json").read_text())["rotations"][0]["signatures"])
y = package("1.2.0"); case("the old key does not count any more", manifest(offer(y, "1.2.0"), version="1.2.0"), y, "not signed", "1.1.0", home=h); case("the new one does, without the change in the file", manifest(offer(y, "1.2.0"), version="1.2.0"), y, "installed 1.2.0", "1.2.0", keys=(stranger,), home=h)
case("a key change only the new key signed", manifest(offer(z)), z, "not signed", keys=(stranger,), roots=[rotate(stranger)])
body = json.dumps(signed("manifest", manifest(offer(z)), key)).encode()
case("a bridge leads on", manifest(version="9.0.0", bridges=[{"below": "1.1.0", "manifest": base + "/b.json"}]), z, "installed", "1.1.0", extra={"/b.json": (200, {}, body)})
case("a redirect in the manifest leads on", manifest(version="9.0.0", redirect=base + "/b.json"), z, "installed", "1.1.0", extra={"/b.json": (200, {}, body)})
case("a circle ends", manifest(version="9.0.0", redirect=base + "/m.json"), z, "too many times"); case("no way out of HTTPS", manifest(version="9.0.0", redirect="http://localhost/m.json"), z, "not HTTPS")
case("the server's own redirects are followed", manifest(offer(z, url=base + "/r")), z, "installed", "1.1.0", extra={"/r": (302, {"Location": "/s/../p.zip"}, b""), "/s/../p.zip": (200, {}, z)}); case("but not out of HTTPS", manifest(offer(z, url=base + "/r")), z, "not HTTPS", extra={"/r": (302, {"Location": base.replace("https", "http") + "/p.zip"}, b"")})
for status, want in [(403, "rate limiting"), (404, "HTTP 404"), (500, "HTTP 500")]: case(f"status {status}", manifest(), z, want, extra={"/m.json": (status, {}, b"")})
case("a manifest without end", manifest(), z, "too large", extra={"/m.json": (200, {}, b" " * 1_200_000)}); case("a manifest that says it is too large", manifest(), z, "too large", extra={"/m.json": (200, {"Content-Length": "9999999"}, b" ")})
def cut(h): h.send_response(200); h.send_header("Content-Length", str(len(z))); h.end_headers(); h.wfile.write(z[:100]); h.connection.close()
case("a download cut short", manifest(offer(z)), z, "cut off", extra={"/p.zip": cut})
certs.ca("wrong"); (h / "root.pem").write_text(open(certs.d + "/wrong.pem").read()); check("a server nobody vouches for", "could not be reached" in run(h)[0])
subprocess.run(["rm", "-rf", str(tmp), certs.d]); print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
