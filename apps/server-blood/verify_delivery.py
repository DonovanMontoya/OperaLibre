"""How answers travel: gzip, listing pages, and IPv6 clients, compared with the Rust server.
Usage: python3 verify_delivery.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, gzip, http.client, json, os, pathlib, random, socket, subprocess, sys, time
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(3); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=4", "-b:a", "8k", "-ar", "8000", str(p)], check=True); tone = p.read_bytes(); lib = work / "library"; web = work / "web"; (web / "assets").mkdir(parents=True); (web / "index.html").write_text("<p>app</p>" * 400); (web / "assets" / "a.js").write_text("let a = 1;\n" * 900)
for i in range(37): d = lib / f"B{i:02}"; d.mkdir(parents=True); q = d / "a.mp3"; q.write_bytes(tone); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"Bóok {i:02}")); t.add(id3.COMM(encoding=3, lang="eng", desc="", text=" ".join(r.choices("sea night old house ran lamp".split(), k=60)))); t.save(q)
class Server:
    def __init__(s, kind, host="127.0.0.1", tag=""):
        s.kind, s.home, s.host = kind, work / (kind + tag), host; s.home.mkdir(); s.dial = {"::": "::1", "0.0.0.0": "127.0.0.1"}.get(host, host); s.tok = None; s.p = None; atexit.register(s.stop)
        with socket.socket(socket.AF_INET6 if ":" in host else socket.AF_INET) as k: k.bind((host, 0)); s.port = k.getsockname()[1]
        (s.home / "c").write_text(f"host = {host}\ndeployment_mode = {'local' if host in ('127.0.0.1', '::1') else 'lan'}\nport = {s.port}\nlibrary_root = {lib}\ndata_dir = {s.home / 'data'}\nweb_dist_dir = {web}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": "/none", "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.home / "c")}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: break
            except (OSError, KeyError, TypeError): pass
            time.sleep(.05)
    def ask(s, m, path, b=None, h={}, dial=None):
        c = http.client.HTTPConnection(dial or s.dial, s.port, timeout=30); c.request(m, path, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {}), **h}); x = c.getresponse(); s.raw = d = x.read(); c.close(); s.h = {k.lower(): x.headers.get_all(k) and ", ".join(x.headers.get_all(k)) for k in x.headers}
        if s.h.get("content-encoding") == "gzip": d = gzip.decompress(d)
        return x.status, json.loads(d) if d and "json" in s.h.get("content-type", "") else d
    def stop(s):
        if s.p and s.p.poll() is None: s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood")
for s in servers: s.tok = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]; s.names = {b["id"]: b["title"] for b in s.ask("GET", "/api/books")[1]}; s.ask("POST", "/api/users", {"username": "bob", "password": PW, "allowedBookIds": [i for i, t in s.names.items() if int(t[-2:]) % 3 == 0]})
GZ = {"Accept-Encoding": "gzip, deflate"}
for path in ("/api/books", "/api/opds/books", "/", "/assets/a.js", "/api/health", "/api/profile/stats", "/some/page"):
    o = []
    for s in servers: st, plain = s.ask("GET", path); n = len(s.raw); st2, d = s.ask("GET", path, h=GZ); o.append((st, st2, s.h.get("content-encoding"), len(s.raw) < n, len(s.raw) == int(s.h.get("content-length", len(s.raw)))))
    check(f"{path} packed: {o[1][2]}", d == plain and (o[0] == o[1] or (path in ("/", "/assets/a.js", "/some/page", "/api/profile/stats", "/api/health") and o[1][:2] == o[0][:2] and o[1][4])), o)
s = B; s.ask("GET", "/api/books", h=GZ); tag = s.h["etag"]; small = len(s.raw); s.ask("GET", "/api/books"); print(f"     the listing goes from {len(s.raw)} to {small} bytes"); check("one tag for both, and 304 either way", s.h["etag"] == tag and s.ask("GET", "/api/books", h={**GZ, "If-None-Match": tag})[0] == 304 and s.ask("GET", "/api/books", h={"If-None-Match": tag})[0] == 304)
for v, want in (("gzip;q=0", None), ("gzip;q=0.5", "gzip"), ("identity", None), ("br", None), ("GZIP", "gzip"), ("", None)): s.ask("GET", "/api/books", h={"Accept-Encoding": v}); check(f"accepting {v!r}", s.h.get("content-encoding") == want and "content-length" in s.h, s.h)
b = next(iter(B.ask("GET", "/api/books")[1])); B.ask("GET", f"/api/books/{b['id']}/tracks/{b['tracks'][0]['id']}/stream", h=GZ); B.ask("GET", "/api/books"); check("caches are told answers differ", "accept-encoding" in B.h.get("vary", "").lower(), B.h); B.ask("GET", f"/api/books/{b['id']}/tracks/{b['tracks'][0]['id']}/stream", h=GZ); check("audio is not packed", "content-encoding" not in B.h and B.raw == next(lib.glob(f"B{b['title'][-2:]}/a.mp3")).read_bytes()); B.ask("HEAD", "/api/books", h=GZ); check("HEAD has no body", B.raw == b"")

# Files of the web app and beside a book that have no packed copy.
LONG = "".join(f"line {i} of {r.randrange(10 ** 9)}\n" for i in range(9000)); (web / "assets").mkdir(exist_ok=True); (web / "assets/long.js").write_text(LONG); (web / "huge.txt").write_text(LONG * 30); (web / "assets/picture.png").write_bytes(r.randbytes(50_000))
for path, want in (("/assets/long.js", "gzip"), ("/assets/picture.png", None), ("/huge.txt", None)):
    for h in ({}, GZ): st, d = B.ask("GET", path, h=h); check(f"{path} {'packed' if h and want else 'as it is'}", st == 200 and (d if isinstance(d, bytes) else b"") == (web / path[1:]).read_bytes() and B.h.get("content-encoding") == (want if h else None) and len(B.raw) == int(B.h["content-length"]) and (not h or not want or (len(B.raw) < len(d) / 2 and "accept-ranges" not in B.h and "accept-encoding" in B.h["vary"].lower())), B.h)
R.ask("GET", "/assets/long.js", h=GZ); check("Rust packs it too", R.h.get("content-encoding") == "gzip", R.h); B.ask("HEAD", "/assets/long.js", h=GZ); check("HEAD of a text file has no body", B.raw == b"")

# Pages.
def walk(s, limit):
    out, cur, tags = [], None, []
    for _ in range(99):
        st, d = s.ask("GET", f"/api/books?limit={limit}" + (f"&cursor={cur}" if cur else "")); assert st == 200; out.append([b["title"] for b in d]); tags.append(s.h["etag"]); cur = s.h.get("x-next-cursor")
        if not cur: return out, len(set(tags)) == len(tags)
for who in ("ann", "bob"):
    for s in servers: s.tok = s.ask("POST", "/api/auth/login", {"username": who, "password": PW})[1]["token"]
    for limit in (1, 5, 13, 36, 37, 38, 9999, 0): o = [walk(s, limit) for s in servers]; check(f"{who} by {limit}: {len(o[1][0])} pages", o[0] == o[1] and o[1][1] and sum(o[1][0], []) == [b["title"] for b in B.ask("GET", "/api/books")[1]], o)
    hidden = [next(i for i, t in s.names.items() if t.endswith("01")) for s in servers]
    for n, q in (("a cursor that is gone", lambda s, h: "limit=3&cursor=nope"), ("another's cursor", lambda s, h: f"limit=3&cursor={h}"), ("a cursor alone", lambda s, h: f"cursor={h}"), ("no number", lambda s, h: "limit=x"), ("less than none", lambda s, h: "limit=-1"), ("an empty limit", lambda s, h: "limit=")):
        o = [(st, [b["title"] for b in d] if st == 200 else 0, bool(s.h.get("x-next-cursor"))) for s, h in zip(servers, hidden) for st, d in [s.ask("GET", "/api/books?" + q(s, h))]]; check(f"{who} {n} ({o[0][0]})", o[0] == o[1], o)

# Guessing passwords from many addresses, seen through a proxy on this machine.
def guess(s, ip, name): return s.ask("POST", "/api/auth/login", {"username": name, "password": "wrong wrong wrong"}, {"X-Forwarded-For": ip})[0]
for n, ips in (("one IPv6 network", [f"2001:db8:5:5::{i:x}" for i in range(1, 60)]), ("many networks", [f"2001:db8:6:{i:x}::1" for i in range(1, 60)]), ("devices on a home network", [f"fd7a:115c::{i:x}" for i in range(1, 60)]), ("one address spelled two ways", ["::ffff:203.0.113.9", "203.0.113.9"] * 30), ("one IPv6 address, spelled two ways", ["2001:db8:7::1", "2001:0db8:7:0:0:0:0:1"] * 30)):
    o = [[guess(s, ip, f"{n[:3]}{i}") for i, ip in enumerate(ips)] for s in servers]; check(f"guessing from {n}: refused after {o[1].index(429) if 429 in o[1] else 'never'}", o[0] == o[1], [(x.index(429) if 429 in x else None) for x in o])

# Listening on IPv6. The Rust server cannot: it stops with "invalid socket address syntax".
for host in ("::1", "::"):
    S = Server("blood", host, f"-{len(host)}"); far = {"X-Forwarded-For": "2001:db8::5"}; o = [S.ask("GET", "/api/health")[0], S.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}, far)[0], S.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[0]]
    check(f"listening on {host}: setup from {'here only' if host == '::1' else 'anywhere, as LAN mode allows'}", o == ([200, 403, 200] if host == "::1" else [200, 200, 400]), o)
    if host == "::" and os.environ.get("BLOOD_ON") != "windows": check("and on IPv4, where this machine is still this machine", S.ask("GET", "/api/health", dial="127.0.0.1")[0] == 200 and [guess(S, f"2001:db8:9:9::{i}", f"x{i}") for i in range(1, 40)].count(429) > 5)
    S.stop()
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
