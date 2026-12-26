"""Every address the Rust server's source names, asked of both servers with every method by a stranger, a listener and the owner.
It finds what the port does not have at all, not what it does differently: only the status counts.
Usage: python3 verify_routes.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, collections, http.client, json, os, pathlib, re, socket, subprocess, sys, time, urllib.parse
rust, blood = map(os.path.abspath, sys.argv[1:3]); work = pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); source = pathlib.Path(__file__).resolve().parents[1] / "server/src"; PW = "correct horse battery"; good = bad = 0; T0 = time.time()
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:3000], flush=True)

ROUTE = re.compile(r'\.(?:route|nest|route_service)\(\s*"([^"]+)"'); ONLY_IN_TESTS = re.compile(r'#\[cfg\(test\)\]\s*let \w+ = Router::new\(\)[^;]*;')
routes = sorted({r for f in source.rglob("*.rs") if "test" not in f.name for r in ROUTE.findall(ONLY_IN_TESTS.sub("", f.read_text(encoding="utf8")))} - {"/oauth/token", "/api/v10/library", "/api/v10/audiobooks/9780000000001/packaged_m4b"})  # Libro.fm's, played by a test.
# As the owner these would ask GitHub or fetch from it.
OUTSIDE = re.compile(r"/api/(update|frontend-update|experimental-features/readalong-sync/install)(/|$)")
NOBODY = "00000000-0000-4000-8000-000000000000"


class Server:
    def __init__(s, name, exe):
        s.name = name; h = work / name; (h / "library/Ann/Book").mkdir(parents=True); (h / "library/Ann/Book/a.mp3").write_bytes(b"\xff\xfb\x90\x00" * 3000)
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        (h / "c").write_text(f"port = {s.port}\nlibrary_root = {h / 'library'}\ndata_dir = {h / 'data'}\n", encoding="utf8"); s.log = open(h / "log", "w")
        s.p = subprocess.Popen([exe], env={"PATH": "/none", "HOME": str(h), "OPERALIBRE_SERVER_CONFIG": str(h / "c")}, stdout=s.log, stderr=s.log); atexit.register(s.stop); end = time.time() + 60
        while True:
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: break
            except (OSError, http.client.HTTPException, KeyError, TypeError): pass
            if time.time() > end: sys.exit(f"{name} does not answer")
            time.sleep(.05)
        s.who = {"stranger": None, "owner": s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]}
        while not s.ask("GET", "/api/books", who="owner")[1]: time.sleep(.05)
        s.book = s.ask("GET", "/api/books", who="owner")[1][0]
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def ask(s, m, path, body=None, who="stranger"):
        k = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); tok = who != "stranger" and s.who[who]
        k.request(m, path, json.dumps(body) if body is not None else None, {**({"Content-Type": "application/json"} if body is not None else {}), **({"Authorization": f"Bearer {tok}"} if tok else {})}); r = k.getresponse(); d = r.read(); k.close()
        return r.status, json.loads(d) if d and "json" in (r.getheader("Content-Type") or "") else d
    def ready(s):
        """Both are signed in and the listener is there, whatever the last request did."""
        if s.who.get("listener") is None or s.ask("GET", "/api/auth/me", who="listener")[0] == 401:
            if s.ask("GET", "/api/auth/me", who="owner")[0] == 401: s.who["owner"] = s.ask("POST", "/api/auth/login", {"username": "ann", "password": PW})[1]["token"]
            s.ask("POST", "/api/users", {"username": "bob", "password": PW}, "owner"); s.bob = next(u["id"] for u in s.ask("GET", "/api/users", who="owner")[1] if u["username"] == "bob")
            s.who["listener"] = s.ask("POST", "/api/auth/login", {"username": "bob", "password": PW})[1]["token"]
        if s.ask("GET", "/api/auth/me", who="owner")[0] == 401: s.who["owner"] = s.ask("POST", "/api/auth/login", {"username": "ann", "password": PW})[1]["token"]
    def place(s, r):
        known = {"book_id": s.book["id"], "item_id": s.book["id"], "track_id": s.book["tracks"][0]["id"], "user_id": s.bob, "library_id": "operalibre"}
        return re.sub(r"\{(\*?)(\w+)\}", lambda m: "x/y" if m[1] else known.get(m[2], NOBODY), r)


a, b = Server("rust", rust), Server("blood", blood); seen, apart, missing, n = collections.Counter(), collections.defaultdict(list), [], 0
for r in routes:
    for m in ("GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"):
        for who in ("stranger", "listener", "owner"):
            if who == "owner" and OUTSIDE.match(r): continue
            x = []
            for s in (a, b): s.ready(); x.append(s.ask(m, s.place(r), {} if m in ("POST", "PUT", "PATCH") else None, who)[0])
            n += 1; seen[x[1]] += 1
            # A wrong method is 405 in Rust and, as TRADEOFFS.md says, 404 in Blood.
            if x[0] == x[1] or (x[0] == 405 and x[1] == 404): continue
            apart[r, *x].append(f"{m} by {who}")
            if x[0] != 405 and (x[1] == 404 or (x[0] < 400) != (x[1] < 400)): missing.append((m, r, who, *x))
print(f"     {n} requests to {len(routes)} addresses; Blood answered {dict(sorted(seen.items()))}")
for (r, x, y), v in apart.items(): print(f"     {r}: {x} in Rust, {y} in Blood: {', '.join(v)}")
check("the source names its addresses as this test reads them", len(routes) > 130, len(routes)); check("Blood has every address, with every method", not missing, missing); check("both are still running", a.p.poll() is None and b.p.poll() is None)
print(f"{good} ok, {bad} failed, {time.time() - T0:.0f} s"); sys.exit(bad > 0)
