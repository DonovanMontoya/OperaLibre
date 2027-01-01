"""Crash the Blood server on purpose and check that clients never notice more than they must.
Usage: python3 verify_crash.py BLOOD_SERVER TAGGED_FILES SCRATCH_DIR"""
import atexit, hashlib, http.client, json, os, pathlib, random, re, shutil, signal, socket, subprocess, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); from processes import alive, kids, opened
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
exe, tagged, work = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]); lib = work / "library"; lib.mkdir(parents=True)
r = random.Random(11); good = bad = 0
T0 = time.time()
def check(name, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", f"{time.time()-T0:5.1f}s", name, "" if ok else str(note)[:400], flush=True)
songs = sorted(p for p in tagged.rglob("*") if p.suffix in (".m4b", ".mp3", ".flac") and p.stat().st_size > 20000)[:6]
for i, s in enumerate(songs): (lib / f"Book {i}").mkdir(); shutil.copy(s, lib / f"Book {i}" / f"part{s.suffix}")
big = r.randbytes(60_000_000); (lib / "Big").mkdir(); (lib / "Big" / "big.mp3").write_bytes(big)
cfg = work / "server.config"; cfg.write_text(f"port = 0\nlibrary_root = {lib}\ndata_dir = {work / 'data'}\n")
def until(f, limit=20):
    end = time.time() + limit
    while time.time() < end:
        try:
            v = f()
            if v: return v
        except Exception: pass
        time.sleep(.02)
    return None
class Server:
    def __init__(s, **extra):
        s.log = open(work / f"log{time.time_ns()}", "w+"); s.p = subprocess.Popen([exe], env={"PATH": MEDIA, "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(cfg), "OPERALIBRE_TEST_FAULTS": "1", **extra}, stdin=subprocess.DEVNULL, stdout=s.log, stderr=s.log)
        atexit.register(s.p.kill); m = until(lambda: re.search(r"listening on .*:(\d+)", s.text())); assert m, s.text(); s.port = int(m[1]); s.token = ""
        s.front = kids(s.p.pid)[0]
    def text(s): return pathlib.Path(s.log.name).read_text()
    def handler(s): return until(lambda: kids(s.front))[0]
    def conn(s): return http.client.HTTPConnection("127.0.0.1", s.port, timeout=60)
    def ask(s, method, path, body=None, c=None, **h):
        k = c or s.conn(); k.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json", "Authorization": f"Bearer {s.token}", **{a.replace("_", "-"): b for a, b in h.items()}})
        x = k.getresponse(); b = x.read()
        if not c: k.close()
        return x.status, b
    def stop(s): s.p.terminate(); s.p.wait()
s = Server(); st, b = s.ask("POST", "/api/auth/setup", {"username": "owner", "password": "correct horse battery"}); s.token = json.loads(b)["token"]
books = until(lambda: json.loads(s.ask("GET", "/api/books")[1]) if s.ask("GET", "/api/books")[0] == 200 else None); check("library", len(books) == len(songs) + 1, books)
url = next(b for b in books if b["title"].lower().startswith("big"))["tracks"][0]["streamUrl"]; small = next(b for b in books if not b["title"].lower().startswith("big"))
quiet = [s.conn() for _ in range(20)]
for q in quiet: s.ask("GET", "/api/health", c=q)
before = opened(s.front)

for kind in ("trap", "stack"):
    c = s.conn(); c.request("GET", url, headers={"Authorization": f"Bearer {s.token}"}); x = c.getresponse(); got = hashlib.sha256(x.read(1_000_000)); k = s.conn(); old = s.handler(); t = time.time()
    st, b = s.ask("GET", "/api/books", c=k, x_test_fault=kind); took = time.time() - t
    check(f"{kind}: the request gets a proper 500", st == 500 and json.loads(b)["message"], (st, b)); print(f"     after {took*1000:.0f} ms, with its retries")
    check(f"{kind}: and soon, with no crash dump written first", took < 5, took)
    check(f"{kind}: a new handler took over", s.handler() != old and not alive(old))
    check(f"{kind}: the same connection still works", s.ask("GET", "/api/books", c=k)[0] == 200)
    while chunk := x.read(1_000_000): got.update(chunk); time.sleep(.01)
    check(f"{kind}: a stream that was playing finishes intact", got.digest() == hashlib.sha256(big).digest()); c.close(); k.close()
check("log names the cause and the request, without its query", "(a trap)" in s.text() and "during GET /api/books" in s.text() and ("(stack overflow)" if os.name == "nt" else "signal") in s.text(), [l for l in s.text().splitlines() if "operalibre" in l])
st, _ = s.ask("POST", "/api/auth/login", {}, x_test_fault="trap"); check("a write is not repeated", st == 500 and until(lambda: len(re.findall(r"the request handler stopped \(", s.text())) == 7, 3), s.text())

# Listeners in the middle of things while requests keep crashing the handler.
end = time.time() + 12; seen = {}; lock = threading.Lock(); wrong = []
def note(kind, st):
    with lock: seen.setdefault(kind, {}); seen[kind][st] = seen[kind].get(st, 0) + 1
def play(n):
    q = random.Random(n); c = s.conn()
    while time.time() < end:
        a = q.randrange(len(big) - 300000); st, b = s.ask("GET", url, c=c, Range=f"bytes={a}-{a+299999}"); note("range", st)
        if st != 206 or b != big[a:a+300000]: wrong.append(("range", st))
def browse(n):
    c = s.conn()
    while time.time() < end:
        st, b = s.ask("GET", "/api/books", c=c); note("books", st)
        if st != 200 or len(json.loads(b)) != len(books): wrong.append(("books", st))
def save(n):
    c = s.conn(); at = 0
    while time.time() < end:
        at += 1; st, b = s.ask("PUT", f"/api/books/{small['id']}/volume", {"volumeGain": 1 + (at % 10) / 10}, c=c); note("save", st)
        if st >= 500: wrong.append(("save", st))
def poison():
    while time.time() < end: note("poison", s.ask("GET", "/api/health", x_test_fault="trap")[0]); time.sleep(1.5)
ts = [threading.Thread(target=f, args=a) for f, a in [(play, (i,)) for i in range(8)] + [(browse, (i,)) for i in range(4)] + [(save, (i,)) for i in range(4)] + [(poison, ())]]
[t.start() for t in ts]; [t.join() for t in ts]
print("    ", seen); check("only the crashing requests fail while others keep going", not wrong and set(seen["poison"]) == {500}, wrong[:5])

# Killed at any moment, including inside a database transaction.
place = [None]; stop = threading.Event()
def writes():
    c = s.conn(); n = 0
    while not stop.is_set():
        n += 1; st, _ = s.ask("PUT", "/api/me/progress-sharing", {"shareProgress": bool(n % 2)}, c=c)
        if st == 200: place[0] = bool(n % 2)
        else: wrong.append(st)
wrong.clear(); t = threading.Thread(target=writes); t.start()
for _ in range(12): time.sleep(r.uniform(.05, .6)); os.kill(s.handler(), signal.SIGKILL)
time.sleep(1); stop.set(); t.join()
check("12 kills during steady writes: none lost", not wrong and json.loads(s.ask("GET", "/api/auth/me")[1])["shareProgress"] == place[0], wrong[:5])
import sqlite3
db = sqlite3.connect(f"file:{work/'data'/'operalibre.db'}?mode=ro", uri=True); check("the database is sound", db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"); db.close()
check("idle clients stayed connected", all(s.ask("GET", "/api/health", c=q)[0] == 200 for q in quiet))
if os.name == "nt":  # There each worker keeps a few of its own from the first time it needs them, so see whether it goes on.
    held = [opened(s.front)]
    while len(held) < 12 and (len(held) < 3 or held[-1] - held[-2] > 2):
        for _ in range(40): s.ask("GET", "/api/books", x_test_fault="trap")
        held.append(opened(s.front))
    before = max(held) if len(held) < 12 else 0; print("     open after every 40 crashes:", held)
time.sleep(1); check("no descriptors leaked", opened(s.front) - before <= (16 if os.name == "nt" else 4), (before, opened(s.front)))  # On Windows they go up and down by some thirty.
check("no zombies", all(alive(x) for x in kids(s.front) + kids(s.p.pid)) and len(kids(s.front)) == 1)

# Bytes no client would send.
heads = [b"GET /api/books HTTP/1.1\r\nHost: a\r\nRange: bytes=0-5\r\nContent-Length: 3\r\n\r\nabc", b"POST /api/books/x/cover HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n", b"PUT /api/me/avatar HTTP/1.1\r\nhost: b\r\nexpect: 100-continue\r\ncontent-length: 2\r\n\r\n{}"]; front = s.front; hands = s.handler(); n = 0; slow = []; end = time.time() + 10
# A Mac has 16,384 ports and keeps each for half a minute. Beyond that connections hang before the server hears of them.
while time.time() < end and not (sys.platform == "darwin" and n >= 6000):
    m = bytearray(r.choice(heads))
    for _ in range(r.randrange(1, 9)):
        i = r.randrange(len(m)); how = r.randrange(4)
        if how == 0: m[i] = r.randrange(256)
        elif how == 1: del m[i:i + r.randrange(1, 9)]
        elif how == 2: m[i:i] = r.choice([b"\r\n", b"\0", b":", b" ", b"\xff\xfe", b"99999999999999999999", b"%", b"\r\n\r\n", bytes(r.randrange(200))])
        else: m[i:i] = m[:r.randrange(len(m))]
        if not m: m = bytearray(b"\r\n")
    try:
        k = socket.create_connection(("127.0.0.1", s.port), 5); k.sendall(m); k.shutdown(socket.SHUT_WR); k.settimeout(5)
        size = 0
        while chunk := k.recv(65536):
            size += len(chunk)
            if size > 1_000_000: check("a damaged request gets a finite reply", False, bytes(m)); break
    except (ConnectionResetError, BrokenPipeError): pass
    except TimeoutError:
        # A machine may stand still for a while. What the server forgot is closed after 30 seconds, and never answered.
        t = time.time(); k.settimeout(20)
        try: late = k.recv(65536)
        except OSError: late = b""
        print(f"     no answer in 5 s, then {len(late)} bytes after {time.time() - t:.1f} more, to {bytes(m)[:300]}", flush=True)
        if not late: slow.append(bytes(m))
    k.close(); n += 1
check("and a hung-up client is let go", not slow, slow[:2])
check(f"{n} damaged requests stop neither process", kids(s.p.pid) == [front] and kids(s.front) == [hands], s.text()[-600:])

# The process above.
os.kill(s.front, signal.SIGKILL); new = until(lambda: [k for k in kids(s.p.pid) if k != front]); old = s.port
log = until(lambda: len(re.findall("listening on", s.text())) == 2); m = re.findall(r"listening on .*:(\d+)", s.text()); s.port = int(m[-1]); s.front = new[0]
check("the connection process comes back too", log and s.ask("GET", "/api/auth/me")[0] == 200 and until(lambda: not alive(hands)), s.text()[-500:])
for name, sig in (("stopped", signal.SIGTERM), ("killed", signal.SIGKILL)):
    family = [s.p.pid, s.front, s.handler()]; os.kill(s.p.pid, sig); s.p.wait(); check(f"when {name}, nothing is left running", until(lambda: not any(alive(x) for x in family), 5), [x for x in family if alive(x)])
    s = Server(); 
s.stop(); check("no socket folders are left", until(lambda: not [d for d in pathlib.Path("/tmp").glob(".operalibre-run*") if (d / "requests").exists() and d.stat().st_mtime > cfg.stat().st_mtime and not alive(int(d.name.split("-")[-2]))], 5))

# A file that kills the reader every time.
shutil.rmtree(work / "data"); t = time.time(); s = Server(OPERALIBRE_TEST_FAULT_FILE="Book 1/"); s.token = json.loads(until(lambda: (lambda a: a[1] if a[0] == 200 else None)(s.ask("POST", "/api/auth/setup", {"username": "owner", "password": "correct horse battery"}))))["token"]
got = until(lambda: (lambda a: json.loads(a[1]) if a[0] == 200 else None)(s.ask("GET", "/api/books")), 40); print(f"     ready after {time.time()-t:.1f} s")
check("a file that crashes the scanner is listed without details", got and len(got) == len(books) and s.text().count("(a trap)") == 2, (got and len(got), s.text()))
st, b = s.ask("POST", "/api/library/rescan"); check("and rescans work", st == 200 and len(json.loads(b)) == len(books) and s.text().count("(a trap)") == 2)
s.stop(); s = Server(OPERALIBRE_TEST_FAULT_FILE="Book 1/"); check("it is remembered over a restart", until(lambda: s.ask("GET", "/api/health")[1].count(b'"ready":true')) and "trap" not in s.text(), s.text()); s.stop()
# A file that was read many times and kills the reader of a new version. Unchanged files are read several at once and without a note, until that happens.
(work / "data" / "scan-trouble.json").unlink(); more = [lib / f"More {i}" for i in range(9)]; [shutil.copytree(lib / "Book 0", m) for m in more]; s = Server(); until(lambda: s.ask("GET", "/api/health")[1].count(b'"ready":true')); s.stop()
s = Server(OPERALIBRE_TEST_FAULT_FILE="Book 2/"); s.token = json.loads(until(lambda: (lambda a: a[1] if a[0] == 200 else None)(s.ask("POST", "/api/auth/login", {"username": "owner", "password": "correct horse battery"})), 40))["token"]; got = until(lambda: (lambda a: json.loads(a[1]) if a[0] == 200 else None)(s.ask("GET", "/api/books")), 40); bad_one = [b["title"] for b in got or [] if not b["durationSeconds"] and b["title"] != "big"]
check("a known file that begins to crash the scanner is found too", got and len(got) == len(books) + len(more) and len(bad_one) == 1 and s.text().count("(a trap)") == 3, (len(got or []), bad_one, s.text())); s.stop()
# Background work that crashes every time it starts.
(work / "drop").mkdir(); (work / "data" / "libro-import.config.json").write_text(json.dumps({"folder": str(work / "drop"), "imported": {}})); s = Server(OPERALIBRE_TEST_FAULT_WORK="libro-import", OPERALIBRE_TEST_LIBRO="http://127.0.0.1:9/")
until(lambda: s.text().count("(a trap)") == 3); at = time.time(); time.sleep(3); check("background work that crashes three times in a row is paused", s.text().count("(a trap)") == 3, s.text()[-600:]); mine = s.handler()
st, b = s.ask("POST", "/api/auth/login", {"username": "owner", "password": "correct horse battery"}); s.token = json.loads(b)["token"]; check("and says so", "paused" in (json.loads(s.ask("GET", "/api/libro")[1])["error"] or ""), s.ask("GET", "/api/libro"))
# On a slow machine its rest may be over by now, and it has crashed once more.
c = s.conn(); check("everything else works meanwhile", all(s.ask("GET", "/api/books", c=c)[0] == 200 for _ in range(50)) and (s.handler() == mine or s.text().count("(a trap)") > 3)); check("it is tried once more after its rest", until(lambda: s.text().count("(a trap)") == 4, 12) and (time.sleep(2), s.text().count("(a trap)") == 4)[1], s.text()[-600:]); s.stop()
s = Server(OPERALIBRE_TEST_LIBRO="http://127.0.0.1:9/"); s.ask("GET", "/api/health"); st, b = s.ask("POST", "/api/auth/login", {"username": "owner", "password": "correct horse battery"}); s.token = json.loads(b)["token"]; check("once repaired it carries on", until(lambda: (lambda d: d["lastChecked"] and not d["error"])(json.loads(s.ask("GET", "/api/libro")[1]))) and "trap" not in s.text(), s.text()); s.stop()
s = Server(OPERALIBRE_TEST_FAULT_WORK="grading"); until(lambda: s.text().count("(a trap)") == 3, 30); time.sleep(3); check("grading maps that crashes three times in a row is paused too, and books still open", s.text().count("(a trap)") == 3 and s.ask("GET", "/api/health")[0] == 200, s.text()[-600:]); s.stop()
cfg.write_text(cfg.read_text().replace(str(work / "data"), str(cfg / "nope"))); p = subprocess.run([exe], env={"PATH": MEDIA, "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(cfg)}, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=20); check("a server that cannot start says why and stops", p.returncode == 1 and p.stderr.count("\n") == 1, p)
print(f"crash checks: {good} ok, {bad} failed"); sys.exit(bad > 0)
