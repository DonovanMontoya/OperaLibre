"""How fast and how large both servers are, on the same library. Give an optimised Rust build.
Usage: python3 compare_speed.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [BOOKS]"""
import atexit, concurrent.futures, http.client, json, os, pathlib, random, shutil, socket, statistics, subprocess, sys, time
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); N = int(sys.argv[4]) if len(sys.argv) > 4 else 1500; work.mkdir(parents=True); r = random.Random(1); PW = "correct horse battery"
p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=6", "-b:a", "8k", "-ar", "8000", str(p)], check=True); tone = p.read_bytes(); lib = work / "library"
for i in range(N):
    d = lib / f"Author {i % 90}" / f"B{i:04}"; d.mkdir(parents=True)
    for k in range(r.choice([1, 1, 2, 6])): q = d / f"{k}.mp3"; q.write_bytes(tone); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"Book {i:04}")); t.add(id3.TPE1(encoding=3, text=f"Author {i % 90}")); t.add(id3.COMM(encoding=3, lang="eng", desc="", text=" ".join(r.choices("sea night old house ran lamp river stone".split(), k=120)))); t.save(q)
big = lib / "Big"; big.mkdir(); (big / "big.mp3").write_bytes(tone + os.urandom(1 << 20) * 400)
class Server:
    def __init__(s, kind, exe):
        s.kind, s.home, s.tok = kind, work / kind, None; s.home.mkdir(); atexit.register(s.stop); s.exe = shutil.copy(exe, s.home / "server"); s.took = s.start(); s.tok = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        (s.home / "c").write_text(f"port = {s.port}\nlibrary_root = {lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a"); t = time.perf_counter()
        s.p = subprocess.Popen([s.exe], env={"PATH": "/none", "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.home / "c")}, cwd=s.home, stdout=log, stderr=log); s.c = None
        while True:
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return time.perf_counter() - t
            except (OSError, KeyError, TypeError, http.client.HTTPException): s.c = None
            time.sleep(.005)
    def ask(s, m, path, b=None, h={}):
        s.c = s.c or http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); s.c.request(m, path, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {}), **h}); x = s.c.getresponse(); d = x.read(); s.h = {k.lower(): v for k, v in x.getheaders()}; s.n = len(d); return x.status, json.loads(d) if d and "json" in s.h.get("content-type", "") and "content-encoding" not in s.h else d
    def family(s):
        """What its processes use together. A page that several of them share, such as the program's, counts once ("Pss")."""
        rows = [tuple(map(int, x.split())) for x in subprocess.run(["ps", "-e", "-o", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines()]; mine = {s.p.pid}; [mine.add(a) for _ in range(4) for a, b in rows if b in mine]
        return sum(int(l.split()[1]) for a in mine for l in open(f"/proc/{a}/smaps_rollup") if l.startswith("Pss:")) / 1024
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
def ms(f, n=40): t = []; [(a := time.perf_counter(), f(), t.append((time.perf_counter() - a) * 1000)) for _ in range(n)]; return statistics.median(t)
rows = {}
def row(name, unit, f, best=min): rows[name] = o = [f(s) for s in S]; print(f"{name:42} rust {o[0]:9.2f}   blood {o[1]:9.2f} {unit}   {'blood' if best(o) == o[1] else 'rust'} ahead {max(o) / max(min(o), 1e-9):.1f}x", flush=True)
S = [Server("rust", rust), Server("blood", blood)]
for s in S: s.books = s.ask("GET", "/api/books")[1]; s.big = next(b for b in s.books if b["tracks"][0]["fileName"] == "big.mp3"); assert len(s.books) == N + 1
row("first start and scan", "s", lambda s: s.took); row("memory after it", "MB", lambda s: s.family())
[s.stop() for s in S]; row("start again, nothing changed", "s", lambda s: s.start())
row("health", "ms", lambda s: ms(lambda: s.ask("GET", "/api/health"), 400)); row("one book", "ms", lambda s: ms(lambda: s.ask("GET", f"/api/books/{s.books[5]['id']}"), 200)); row("whole listing", "ms", lambda s: ms(lambda: s.ask("GET", "/api/books"))); row("whole listing, packed", "ms", lambda s: ms(lambda: s.ask("GET", "/api/books", h={"Accept-Encoding": "gzip"})))
row("its packed size", "KB", lambda s: (s.ask("GET", "/api/books", h={"Accept-Encoding": "gzip"}), s.n / 1024)[1]); row("whole listing, unchanged (304)", "ms", lambda s: (s.ask("GET", "/api/books"), ms(lambda e=s.h["etag"]: s.ask("GET", "/api/books", h={"If-None-Match": e})))[1])
k = [0]
def step(s): k[0] += 1; s.ask("PUT", f"/api/books/{s.big['id']}/progress", {"trackId": s.big["tracks"][0]["id"], "positionSeconds": k[0] * .01})
row("save a place", "ms", lambda s: ms(lambda: step(s), 200)); row("rescan, nothing changed", "ms", lambda s: ms(lambda: s.ask("POST", "/api/library/rescan"), 3)); row("stats page", "ms", lambda s: ms(lambda: s.ask("GET", "/api/profile/stats"), 30))
url = lambda s: f"/api/books/{s.big['id']}/tracks/{s.big['tracks'][0]['id']}/stream"; curl = lambda s: ["curl", "-s", "-o", "/dev/null", "-H", f"Authorization: Bearer {s.tok}", f"http://127.0.0.1:{s.port}{url(s)}"]
row("stream 400 MB", "s", lambda s: ms(lambda: subprocess.run(curl(s), check=True), 5) / 1000)
def many(s, path, n=4000, w=32):
    def one(_): c = http.client.HTTPConnection("127.0.0.1", s.port); [(c.request("GET", path, None, {"Authorization": f"Bearer {s.tok}"}), c.getresponse().read()) for _ in range(n // w)]; c.close()
    t = time.perf_counter(); list(concurrent.futures.ThreadPoolExecutor(w).map(one, range(w))); return n / (time.perf_counter() - t)
row("requests a second, 32 at once", "/s", lambda s: many(s, "/api/profile/sessions"), max)
def busy(s): t = time.perf_counter(); list(concurrent.futures.ThreadPoolExecutor(8).map(lambda _: subprocess.run(["curl", "-s", "-o", "/dev/null", "-H", f"Authorization: Bearer {s.tok}", f"http://127.0.0.1:{s.port}/api/books"]), range(40))); return (time.perf_counter() - t) * 1000 / 40
row("listing, 8 at once", "ms each", busy); row("memory at the end", "MB", lambda s: s.family()); row("program size", "MB", lambda s: os.path.getsize(s.exe) / 1e6)
