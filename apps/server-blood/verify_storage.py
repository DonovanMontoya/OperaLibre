"""What must not be lost: old files being brought in, places, sittings and accounts when a process dies, the disk fills up, another program
holds the database, or a backup is restored meanwhile. Found by a second reader on 2026-12-24; each check once failed.
Usage: python3 verify_storage.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [PART...]"""
import atexit, hashlib, http.client, json, os, pathlib, random, re, shutil, signal, socket, sqlite3, subprocess, sys, tempfile, threading, time
from processes import alive, kids
rust, blood, work = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True, exist_ok=True); good = bad = 0; PW = "correct horse battery"; only = sys.argv[4:]
LINUX, WINDOWS = sys.platform == "linux" and not os.environ.get("BLOOD_WITH"), os.environ.get("BLOOD_ON") == "windows"; R = random.Random(7)
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def part(name): return not only or name in only
def until(f, limit=20):
    end = time.time() + limit
    while time.time() < end:
        try:
            if v := f(): return v
        except Exception: pass
        time.sleep(.01)
if not (work / "bin").exists():
    (work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
    for i in range(4): p = work / "books" / f"B{i}" / "1.mp3"; p.parent.mkdir(parents=True); subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine={300 + i}:d=600", "-b:a", "16k", str(p)], check=True)


class Server:
    def __init__(s, kind, name, data=None, ready=30, seed=None):
        # Only a restart reuses a home. A process interrupted on Windows can
        # still have the previous trial's log open when the next trial starts.
        s.home = pathlib.Path(tempfile.mkdtemp(dir=work, prefix=f"{name}-{kind}-"))
        s.kind, s.tok = kind, None; s.lib = s.home / "library"; shutil.copytree(work / "books", s.lib); s.data = data or s.home / "data"
        if seed: shutil.copytree(seed, s.data)
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        s.conf = s.home / "server.config"; s.conf.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.data}\nlibation_auto_refresh_hours = 0\n"); atexit.register(s.stop); s.db = s.data / "operalibre.db"
        if ready: s.start(ready)
    def spawn(s, pre=(), *more):
        with (s.home / "log").open("a") as log:
            s.p = subprocess.Popen([*pre, rust if s.kind == "rust" else blood, *more], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(s.conf), "OPERALIBRE_TEST_FAULTS": "1"}, cwd=s.home, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        return s
    def ready(s, limit=30): return until(lambda: s.p.poll() is not None or s.ask("GET", "/api/health", timeout=3)[1]["ready"], limit) and s.p.poll() is None
    def start(s, limit=30, pre=()): s.spawn(pre); return s.ready(limit)
    def stop(s):
        if s.p.poll() is None:
            s.p.terminate()
            try: s.p.wait(30)
            except subprocess.TimeoutExpired: s.p.kill(); s.p.wait()
    def ask(s, m, p, b=None, timeout=60):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=timeout); b = json.dumps(b) if isinstance(b, (dict, list)) else b
        c.request(m, p, b, {**({"Content-Type": "application/json"} if b is not None else {}), **({"Authorization": f"Bearer {s.tok}"} if s.tok else {})}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d
    def setup(s): d = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]; s.tok, s.uid = d["token"], d["user"]["id"]; s.books = s.ask("GET", "/api/books")[1]; return s
    def login(s): st, d = s.ask("POST", "/api/auth/login", {"username": "ann", "password": PW}); s.tok = d["token"] if st == 200 else None; return st
    def place(s, b, at, **k): return s.ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][0]["id"], "positionSeconds": at, **k})
    def done(s, b, at): return s.ask("PUT", f"/api/books/{b['id']}/completion", {"finished": True, "trackId": b["tracks"][0]["id"], "positionSeconds": at})
    def at(s, b): d = s.ask("GET", f"/api/books/{b['id']}/progress")[1]; return d["positionSeconds"] if isinstance(d, dict) and "positionSeconds" in d else d
    def handler(s): return until(lambda: kids(kids(s.p.pid)[0])[0], 10)
    def said(s): return (s.home / "log").read_text(errors="replace")
    def sql(s, q, *a): d = sqlite3.connect(s.db, timeout=10); r = d.execute(q, a).fetchall(); d.commit(); d.close(); return r
    def finishes(s, b): return [c["bookId"] for c in s.ask("GET", "/api/profile/completions")[1]].count(b["id"])
def end(pid):
    try: os.kill(pid, signal.SIGKILL)
    except OSError: pass
    until(lambda: not alive(pid), 10)  # What is dying may still answer.
def in_small_disk(size, what):
    """Runs a part of this file with a disk of that size at `small`, which only it can see."""
    if not LINUX or not shutil.which("unshare"): print(f"     ({what}: needs a small disk, which only Linux gives without rights)"); return
    small = work / "small"; small.mkdir(exist_ok=True)
    r = subprocess.run(["unshare", "-Urnm", "sh", "-c", f'ip link set lo up; mount -t tmpfs -o size={size} none "$0" && exec "$@"', str(small), sys.executable, "-W", "ignore", __file__, rust, blood, str(work), what], capture_output=True, text=True)
    if "mount:" in r.stderr or "unshare:" in r.stderr: print(f"     ({what}: this system lets nobody make a small disk)"); return
    global good, bad; lines = [l for l in r.stdout.splitlines() if l[:4] in ("ok  ", "FAIL", "    ")]; print("\n".join(lines), flush=True); good += sum(l.startswith("ok") for l in lines); bad += sum(l.startswith("FAIL") for l in lines)
    if r.returncode not in (0, 1) or not lines: check(f"{what} ran", False, r.stderr[-700:])
def fill(d):
    f = open(d / "filler", "ab", 0)
    for size in (1 << 20, 4096, 1):
        try:
            while True: f.write(b"x" * size)
        except OSError: pass
    f.close()
def old_files():
    """The files of an installation from before the database, with 4,002 places."""
    d = work / "old"
    if d.exists(): return d
    s = Server("rust", "older").setup(); s.place(s.books[0], 100); s.place(s.books[1], 200); s.stop(); s.spawn((), "--export-json").p.wait(60); [f.unlink() for f in s.data.glob("operalibre.db*")]
    p = s.data / "progress.json"; all = json.loads(p.read_text()); v = next(iter(all.values())); all.update({f"user:{s.uid}:book:x{i}": {**v, "bookId": f"x{i}"} for i in range(4000)}); p.write_text(json.dumps(all)); shutil.copytree(s.data, d); return d
def came_over(s): st = s.login(); s.last = st, st == 200 and s.sql("SELECT count(*) FROM progress")[0][0]; return s.last == (200, 4002)

if part("import"):
    old = old_files(); wrong = []
    for i, wait in enumerate((0, 0, 0, .02, .05, .1, .2, .3)):
        s = Server("blood", "import", ready=0, seed=old); s.spawn(); h = s.handler(); time.sleep(wait)
        end(h); s.ready(); first = came_over(s), s.last; s.stop(); s.start(); again = came_over(s); s.stop(); wrong += [] if first[0] and again else [(wait, first, again, s.said()[-600:])]
    check("an import that is cut short is made again", not wrong, wrong)
    in_small_disk("40m", "import-room")
if "import-room" in only:
    old, small = old_files(), work / "small"; seen = {}
    for room in range(500, 6001, 250):
        d = small / "data"; shutil.rmtree(d, True); shutil.copytree(old, d); (small / "fill").unlink(missing_ok=True); v = os.statvfs(small); (small / "fill").write_bytes(b"x" * max(v.f_bavail * v.f_frsize - room * 1024, 0))
        s = Server("blood", "room", data=d, ready=0); s.spawn(); up = s.ready(6); empty = up and s.ask("GET", "/api/auth/status", timeout=3)[1].get("setupRequired"); s.stop(); (small / "fill").unlink(); s.start(10); ok = came_over(s); s.stop(); seen[room] = (bool(up), empty, ok)
    check(f"with too little room it waits, and is whole once there is some ({sum(not x[0] for x in seen.values())} of {len(seen)} sizes were too little)", all(ok and not empty for _, empty, ok in seen.values()), seen); check("and some sizes were, some not", len({x[0] for x in seen.values()}) == 2, seen)

if part("full"): in_small_disk("24m", "full-disk")
if "full-disk" in only:
    small = work / "small"
    for killed in (False, True):
        shutil.rmtree(small / "data", True); s = Server("blood", "full", data=small / "data").setup(); b = s.books; s.place(b[0], 1); s.place(b[1], 1); fill(small); last, codes = 1, []
        for i in range(2, 60):
            st = s.place(b[0], i)[0]; codes.append(st); last = i if st == 200 else last
        reads = [s.ask("GET", p)[0] for p in ("/api/books", f"/api/books/{b[0]['id']}/progress", "/api/auth/me", "/api/profile/stats")]; check(f"a full disk refuses changes ({codes.count(200)} still fitted) and answers reads", set(codes) <= {200, 500} and 500 in codes and set(reads) == {200} and s.at(b[0]) == last, (set(codes), reads, s.at(b[0]), last))
        if killed: end(s.handler()); time.sleep(.3); r = [s.ask("GET", p)[0] for p in ("/api/auth/me", "/api/books")]; check("also after the handler ended", r[0] == 200 and r[1] in (200, 503) and s.at(b[0]) == last, r)
        (small / "filler").unlink(); r = [s.place(b[1], i)[0] for i in range(2, 8)]; check("with room again changes are stored at once", set(r) == {200} and s.at(b[1]) == 7 and s.ask("POST", "/api/library/rescan")[0] == 200 and len(s.ask("GET", "/api/books")[1]) == 4, r); s.stop(); check("and the database is sound", s.sql("PRAGMA integrity_check")[0][0] == "ok" and s.start() and s.at(b[1]) == 7); s.stop()

if part("restore"):
    s = Server("blood", "restore").setup(); b = s.books; s.place(b[0], 5); raw = s.ask("GET", "/api/admin/backup")[1]; one = raw["data"]["progress"][0]; raw["data"]["progress"] += [{**one, "bookId": f"x{i}", "progress": {**one["progress"], "bookId": f"x{i}"}} for i in range(6000)]; body = json.dumps(raw); shelf = s.data / "restore-backups"; lost, kept, codes, moved = [], 0, {}, 0
    for turn in range(6):
        acks, stop, had = [], [], set(shelf.iterdir()) if shelf.exists() else set()
        def save(k):
            i = 0
            while not stop:
                i += 1; n = f"{turn:04x}{k:04x}{i:024x}"; st = s.ask("POST", f"/api/books/{b[k]['id']}/clips", {"id": n, "startSeconds": 1, "endSeconds": 9})[0]; codes[st] = codes.get(st, 0) + 1
                if st == 200: acks.append(n)
                time.sleep(.003)
        T = [threading.Thread(target=save, args=(k,)) for k in range(4)]; [t.start() for t in T]; time.sleep(.15); st = s.ask("POST", "/api/admin/backup", body)[0]; time.sleep(.05); stop.append(1); [t.join() for t in T]; assert st == 200, st
        new = [p for p in shelf.iterdir() if p not in had]; copy = {(c.get("clip") or c)["id"] for c in json.loads(new[0].read_text())["data"]["clips"]}; now = {x[0] for x in s.sql("SELECT id FROM clips")}; lost += [a for a in acks if a not in copy and a not in now]; kept += len(acks)
    check(f"what is saved during a restore is in the copy or in the data ({kept} clips, 6 restores)", not lost and set(codes) == {200} and kept > 50, (len(lost), codes)); check("the restored places are there", s.sql("SELECT count(*) FROM progress")[0][0] == 6001); s.stop()

if part("twice") and not WINDOWS:
    s = Server("blood", "twice").setup(); b = s.books; said = s.place(b[0], 0)[1]; at = wrong = 0; stop = time.time() + 12
    while time.time() < stop:
        at += 1; got = []; h = s.handler(); t = threading.Thread(target=lambda: got.append(s.place(b[0], at, baseUpdatedAt=said["updatedAt"], updatedAtMs=int(time.time() * 1000)))); t.start(); time.sleep(R.uniform(.0003, .0025)); end(h); t.join(); now = s.at(b[0]); wrong += got[0][0] != 200 or got[0][1].get("accepted") != (now == at); said = s.ask("GET", f"/api/books/{b[0]['id']}/progress")[1]
    seconds = s.sql("SELECT sum(seconds) FROM activity")[0][0]; check(f"a report that is asked again after a crash is answered as it was stored ({at} crashes)", not wrong and seconds <= at, (wrong, seconds, at)); s.stop()
    # A long history widens the moment between the two writes.
    log = {"sessions": [{"id": f"s{i}", "userId": "other", "bookId": f"b{i % 50}", "startedAtMs": 1700000000000 + i * 1000, "endedAtMs": 1700000100000 + i * 1000, "listenedSeconds": 50.0, "startPositionSeconds": 0.0, "endPositionSeconds": 50.0, "client": "web", "tzOffsetMinutes": 0, "startedOn": "2023-11-14"} for i in range(40000)], "completions": [], "finishSeen": {}}
    s.sql("INSERT INTO documents VALUES ('reading-history', ?) ON CONFLICT (name) DO UPDATE SET payload = excluded.payload", json.dumps(log)); s.start(); s.login()
    def during(call, q, *a):
        """Makes the call and ends the handler as soon as the database answers `q` otherwise than before."""
        c = sqlite3.connect(f"file:{s.db}?mode=ro", uri=True, isolation_level=None); was = c.execute(q, a).fetchone(); got = []; h = s.handler(); t = threading.Thread(target=lambda: got.append(call())); t.start(); stop = time.time() + 10
        while c.execute(q, a).fetchone() == was and time.time() < stop: pass
        end(h); t.join(); c.close(); s.ready(); return got[0][0]
    P, H = "SELECT updated_at FROM progress WHERE book_id = ?", "SELECT length(payload) FROM documents WHERE name = 'reading-history'"
    s.place(b[1], 598); n = [s.finishes(b[1])]; r = [during(lambda: s.place(b[2], 598), P, b[2]["id"]), during(lambda: s.done(b[3], 598), P, b[3]["id"])]; n += [s.finishes(b[2]), s.finishes(b[3])]; check("coming to the end counts once, also when it crashes between the place and the finish", r == [200, 200] and n == [1, 1, 1], (r, n))
    r = during(lambda: s.done(b[0], 300), H); check("a finish stored just before a crash counts once", r == 200 and s.finishes(b[0]) == 1, (r, s.finishes(b[0]))); s.stop()

if part("held"):
    s = Server("blood", "held").setup(); b = s.books; s.place(b[0], 1); o = sqlite3.connect(s.db, isolation_level=None) if not WINDOWS else None
    if o:
        o.execute("BEGIN IMMEDIATE"); r = []; w = []; last = time.time() + 7
        def write(i):
            while time.time() < last: t = time.time(); st = s.place(b[i], 5)[0]; w.append((time.time() - t, st))
        def read():
            while time.time() < last: t = time.time(); st = s.ask("GET", f"/api/books/{b[0]['id']}")[0]; r.append((time.time() - t, st)); time.sleep(.05)
        T = [threading.Thread(target=write, args=(i,)) for i in range(4)] + [threading.Thread(target=read)]; [t.start() for t in T]; time.sleep(3.5); o.execute("ROLLBACK"); time.sleep(.5); early = [x for x in w if x[1] == 200]; o.execute("BEGIN IMMEDIATE"); [t.join() for t in T]; o.execute("ROLLBACK"); o.close()
        check(f"while another program holds the database, a book opens in {max(r)[0]:.2f} s", max(r)[0] < 1 and {x[1] for x in r} == {200}, max(r)); check("four players waiting for it are stored when it lets go", len(early) >= 4, w[:6]); check(f"none waits longer than 5 s ({max(w)[0]:.1f})", max(w)[0] < 5.6, max(w)); check("and saving works after it", s.place(b[0], 9)[0] == 200)
    s.stop()

def remember_copy(server, path, name):
    info = path.stat()
    (server.data / "library-migration-part.json").write_text(json.dumps({"path": str(path.resolve()), "dev": info.st_dev, "inode": info.st_ino, "name": name}))

if part("sittings"):
    def sat(s): return [round(x["listenedSeconds"]) for x in s.ask("GET", "/api/profile/sessions")[1]]
    # Force the last history write to fail after the copy has been verified.
    # Retrying must still have the in-memory sitting and the original settings.
    s = Server("blood", "failed-history").setup()
    # Windows holds the database exclusively. Install the fault while stopped,
    # then clear it through the progress API by starting a second book.
    s.stop()
    s.sql("""CREATE TRIGGER stop_history BEFORE INSERT ON documents
             WHEN NEW.name = 'reading-history' AND (SELECT count(*) FROM progress) = 1
             BEGIN SELECT RAISE(ABORT, 'storage error'); END""")
    s.start(); s.login()
    b = s.books[0]
    for at in (0, 5, 10, 15): s.place(b, at)
    original = s.conf.read_bytes()
    target = s.home / "moved"
    def try_move():
        route = "/api/library/migration"
        st, _ = s.ask("POST", route, {"destination": str(target), "confirmed": True})
        if st != 202: return st
        return until(lambda: (v := s.ask("GET", route)[1]["state"]) in ("complete", "failed") and v, 60)
    failed = try_move()
    check("a failed history write leaves the old library active", failed == "failed" and s.conf.read_bytes() == original and s.at(b) == 15, failed)
    if failed == "failed":
        check("progress reopens after a failed move", s.place(s.books[1], 0)[0] == 200)
        again = try_move()
        check("retrying the move saves the sitting once", again == "complete" and sat(s) == [15], (again, sat(s)))
    s.stop()
    s = Server("blood", "sittings").setup(); b = s.books[0]; [s.place(b, x) for x in (0, 5, 10, 15)]; to = s.home / "moved"; s.ask("POST", "/api/library/migration", {"destination": str(to), "confirmed": True}); until(lambda: s.ask("GET", "/api/library/migration")[1]["state"] == "complete", 60); s.ready(); check("a sitting under way outlives a move of the library", sat(s) == [15], sat(s)); s.stop()
    s = Server("blood", "cut").setup(); to = s.home / "moved"; shutil.copytree(s.lib / "B0", to / "B0"); (to / "B0").chmod(0o700); (to / "B1").mkdir(mode=0o700); [(s.lib / x).chmod(0o755) for x in ("B0", "B1")]
    stranger = to / "B1/.operalibre-move-part"; stranger.write_bytes(b"a user's file")
    refused = s.ask("POST", "/api/library/migration", {"destination": str(to), "confirmed": True})
    check("a familiar filename does not authorize deletion", refused[0] == 400 and stranger.read_bytes() == b"a user's file", refused)
    stranger.unlink()
    if not WINDOWS:
        partial = to / "B1/.operalibre-move-part-cut"
        prefix = (s.lib / "B1/1.mp3").read_bytes()[:1024]
        partial.write_bytes(prefix)
        remember_copy(s, partial, "B1/1.mp3"); partial.rename(s.home / "original")
        partial.write_bytes(b"replacement")
        refused = s.ask("POST", "/api/library/migration/validate", {"destination": str(to)})
        check("a replacement for the unfinished copy is left alone", refused[0] == 400 and partial.read_bytes() == b"replacement", refused)
        partial.unlink(); (s.home / "original").rename(partial)
        # Changing bytes in place also models a replacement that reused the recorded file number.
        changed = prefix[:-1] + bytes([prefix[-1] ^ 1])
        partial.write_bytes(changed)
        before = s.conf.read_bytes()
        route = "/api/library/migration"
        result = s.ask("POST", route, {"destination": str(to), "confirmed": True})
        state = until(lambda: (v := s.ask("GET", route)[1]["state"]) in ("failed", "complete") and v, 60) if result[0] == 202 else None
        check("a changed partial with the recorded identity survives retry", state == "failed" and partial.is_file() and partial.read_bytes() == changed and s.conf.read_bytes() == before, (result, state))
        if state == "failed": partial.write_bytes(prefix)
    st = s.ask("POST", "/api/library/migration", {"destination": str(to), "confirmed": True}); until(lambda: s.ask("GET", "/api/library/migration")[1]["state"] in ("complete", "failed"), 60); s.ready(); modes = [oct((to / x).stat().st_mode & 0o777) for x in ("B0", "B1")]; check("a move that was cut short goes on", st[0] == 202 and sorted(p.name for p in to.rglob("*")) == sorted(p.name for p in s.lib.rglob("*")) and (WINDOWS or modes == ["0o755"] * 2), (st, modes, sorted(map(str, to.rglob("*"))))); s.stop()

    if not WINDOWS:
        s = Server("blood", "linked").setup(); to = s.home / "moved"
        shutil.copytree(s.lib, to)
        partial = to / "B0/.operalibre-move-part-linked"; os.link(to / "B0/1.mp3", partial)
        remember_copy(s, partial, "B0/1.mp3")
        st = s.ask("POST", "/api/library/migration", {"destination": str(to), "confirmed": True})
        complete = until(lambda: s.ask("GET", "/api/library/migration")[1]["state"] == "complete", 30)
        check("retry after linking retains the verified file", st[0] == 202 and complete and not partial.exists() and (to / "B0/1.mp3").read_bytes() == (s.lib / "B0/1.mp3").read_bytes() and not (s.data / "library-migration-part.json").exists(), st)
        s.stop()

if part("move-room"): in_small_disk("110m", "move-reclaim")
if "move-reclaim" in only:
    # The server reserves 100 MiB. The completed library fits, but not alongside the interrupted copy.
    s = Server("blood", "move-room", ready=0)
    s.lib.rename(s.home / "unused"); s.lib.mkdir()
    book = s.lib / "book.bin"; chunk = b"b" * (4 << 20); book.write_bytes(chunk * 2)
    s.start(); s.setup()
    to = work / "small"; partial = to / ".operalibre-move-part-cut"
    route = "/api/library/migration"; body = {"destination": str(to), "confirmed": True}
    partial.write_bytes(chunk * 2); remember_copy(s, partial, book.name)
    os.link(partial, to / book.name)
    extra = s.lib / "extra.bin"; extra.write_bytes(chunk)
    linked = s.ask("POST", route + "/validate", body)
    check("a published hard link cannot count twice towards free space", linked[0] == 400 and partial.samefile(to / book.name), linked)
    (to / book.name).unlink(); extra.unlink()
    partial.write_bytes(b"x" * len(chunk))
    invalid = s.ask("POST", route + "/validate", body)
    check("a changed partial does not count towards free space", invalid[0] == 400 and partial.read_bytes() == b"x" * len(chunk), invalid)
    partial.write_bytes(chunk)
    st = s.ask("POST", route, body)
    finished = st[0] == 202 and until(lambda: s.ask("GET", route)[1]["state"] == "complete", 30)
    check("an interrupted copy can reclaim its space on retry", finished and not partial.exists()
          and (to / book.name).read_bytes() == book.read_bytes() and shutil.disk_usage(to).free >= 100 << 20, st)
    s.stop()

if part("move-upload") and LINUX:
    s = Server("blood", "move-upload").setup(); to = s.home / "moved"
    # An upload can outlive the handler that accepted it. Only the connection process owns its body.
    with socket.create_connection(("127.0.0.1", s.port), timeout=10) as upload:
        upload.sendall((f"POST /api/library/upload HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {s.tok}\r\n"
                        "Content-Type: multipart/form-data; boundary=test\r\nContent-Length: 15000\r\nExpect: 100-continue\r\n\r\n").encode())
        with upload.makefile("rb") as reply:
            invited = b"100 Continue" in reply.readline()
        upload.sendall(b"b" * 4000)
        held = until(lambda: next((p for p in s.lib.glob(".operalibre-upload-*/.body") if p.stat().st_size), None), 5)
        other = s.lib / "B0" / (".operalibre-upload-" + "A" * 43) / ".body"
        other.parent.mkdir(); other.write_bytes(b"book data")
        route = "/api/library/migration"
        foreign = s.home / "occupied" / other.parent.name / ".body"
        foreign.parent.mkdir(parents=True); foreign.write_bytes(b"keep")
        refused = s.ask("POST", route + "/validate", {"destination": str(foreign.parent.parent)})
        check("a destination upload folder is never ignored", refused[0] == 400 and foreign.read_bytes() == b"keep", refused)
        st = s.ask("POST", route, {"destination": str(to), "confirmed": True})
        finished = st[0] == 202 and until(lambda: s.ask("GET", route)[1]["state"] == "complete", 30)
        check("a move leaves the incoming upload with its connection", invited and held and held.exists() and finished
              and not (to / held.parent.name).exists() and (to / other.relative_to(s.lib)).read_bytes() == b"book data", st)
    check("disconnect clears the original upload", held and until(lambda: not held.parent.exists(), 5))
    s.stop()

if part("sessions"):
    # On Windows a live server can only be inspected via a read snapshot.
    s = Server("blood", "sessions").setup(); s.stop()
    db = sqlite3.connect(s.db)
    db.executemany("INSERT INTO sessions VALUES(?,?,?,?)", [(f"old{i}", s.uid if i < 19 else f"other{i}", int(time.time()) - 10, f"media{i}") for i in range(999)])
    db.commit(); db.close(); s.start()
    ready = threading.Barrier(4, timeout=20); replies = []
    def sign_in():
        ready.wait()
        replies.append(s.ask("POST", "/api/auth/login", {"username": "ann", "password": PW})[0])
    workers = [threading.Thread(target=sign_in) for _ in range(ready.parties)]
    for worker in workers: worker.start()
    for worker in workers: worker.join(60)
    counts = s.sql("SELECT count(*), sum(user_id = ?) FROM sessions", s.uid)
    check("simultaneous sign-ins respect both session limits", replies == [200] * ready.parties and counts == [(1000, 20)], (replies, counts))
    s.stop()

if part("delete") and not WINDOWS:
    s = Server("blood", "delete").setup()
    s.ask("POST", "/api/users", {"username": "admin", "password": PW, "isAdmin": True})
    target = s.ask("POST", "/api/users", {"username": "reader", "password": PW})[1]["id"]
    s.tok = s.ask("POST", "/api/auth/login", {"username": "admin", "password": PW})[1]["token"]
    credentials = s.data / "libro-accounts" / (hashlib.sha256(target.encode()).hexdigest() + ".json")
    credentials.parent.mkdir(exist_ok=True); credentials.write_text('[{"token":"saved"}]')
    # Hold the write lock until the server is ready to commit its conditional deletion.
    db = sqlite3.connect(s.db); db.execute("BEGIN IMMEDIATE")
    replies = []
    request = threading.Thread(target=lambda: replies.append(s.ask("DELETE", f"/api/users/{target}")[0]))
    request.start()
    try:
        waiting = until(lambda: not credentials.exists(), 3)
        db.execute("UPDATE users SET is_admin=1 WHERE id=?", (target,)); db.commit()
    finally:
        db.close(); request.join(20)
    check("a promotion that prevents deletion keeps the Libro.fm sign-in", waiting and replies == [403] and credentials.exists() and credentials.read_text() == '[{"token":"saved"}]' and list(credentials.parent.iterdir()) == [credentials], (waiting, replies, list(credentials.parent.iterdir())))
    # Interrupt the handler after staging the credentials but before SQLite can commit.
    s.sql("UPDATE users SET is_admin=0 WHERE id=?", target)
    db = sqlite3.connect(s.db); db.execute("BEGIN IMMEDIATE")
    handler = s.handler()
    request = threading.Thread(target=lambda: replies.append(s.ask("DELETE", f"/api/users/{target}")[0]))
    request.start()
    try:
        staged = until(lambda: not credentials.exists(), 3)
        if staged: end(handler)
    finally:
        db.close(); request.join(20)
    recovered = until(lambda: credentials.is_file() and s.ask("GET", "/api/health")[1]["ready"], 8)
    check("interrupted account deletion restores the surviving listener's sign-in", staged and recovered and credentials.read_text() == '[{"token":"saved"}]' and list(credentials.parent.iterdir()) == [credentials] and s.sql("SELECT id FROM users WHERE id=?", target) == [(target,)], (staged, replies, list(credentials.parent.iterdir())))
    s.stop()

if part("libro-recovery"):
    s = Server("blood", "libro-recovery").setup(); s.stop()
    current = s.data / "libro-accounts" / (hashlib.sha256(s.uid.encode()).hexdigest() + ".json")
    current.parent.mkdir(exist_ok=True)
    staged = current.with_name(current.name + ".removing-0123456789abcdef")
    def connected(which):
        return json.dumps([{"email": f"{which}@example.test", "token": which, "books": []}])
    staged.write_text(connected("old"))
    current.write_text(connected("new"))
    s.start(); s.login()
    check("the newer Libro.fm connection wins recovery", current.read_text() == connected("new") and not staged.exists())
    disconnected = s.ask("DELETE", "/api/me/libro")
    s.stop(); s.start()
    check("disconnecting stays effective after restart", disconnected[0] == 204 and not current.exists() and not staged.exists(), disconnected[0])
    s.stop()

    # A directory that cannot be inspected is different from a missing one.
    if not WINDOWS and os.name == "posix" and os.geteuid() != 0:
        current.write_text(connected("new")); staged.write_text(connected("old"))
        current.parent.chmod(0o300)
        try:
            opened = s.start(10)
            s.stop()
        finally:
            current.parent.chmod(0o700)
        check("unreadable Libro.fm staging blocks startup without changing either file",
              not opened and "Libro.fm" in s.said() and current.read_text() == connected("new") and staged.read_text() == connected("old"))

if part("libro-cleanup") and not WINDOWS and os.name == "posix" and os.geteuid() != 0:
    s = Server("blood", "libro-cleanup").setup()
    target = s.ask("POST", "/api/users", {"username": "reader", "password": PW})[1]["id"]
    backup = s.ask("GET", "/api/admin/backup")[1]
    current = s.data / "libro-accounts" / (hashlib.sha256(target.encode()).hexdigest() + ".json")
    current.parent.mkdir(exist_ok=True); current.write_text('[{"token":"obsolete"}]')
    # Let the rename finish, then keep SQLite's commit but fail the final unlink.
    db = sqlite3.connect(s.db); db.execute("BEGIN IMMEDIATE")
    replies = []
    request = threading.Thread(target=lambda: replies.append(s.ask("DELETE", f"/api/users/{target}")[0]))
    request.start()
    try:
        held = until(lambda: next(current.parent.glob("*.removing-*"), None), 5)
        current.parent.chmod(0o500)
        db.commit(); request.join(15)
    finally:
        current.parent.chmod(0o700); db.close(); request.join(20)
    check("user deletion commits even when the staged file cannot be removed",
          replies == [200] and held and held.is_file() and not current.exists() and not s.sql("SELECT id FROM users WHERE id=?", target)
          and "Libro.fm cleanup will resume at startup" in s.said(), replies)
    after = s.ask("GET", "/api/admin/backup")[1]
    check("a pending cleanup stays local to this installation", held and
          s.sql("SELECT name FROM documents WHERE name LIKE 'libro-removal:%'") == [("libro-removal:" + held.name,)]
          and held.name not in json.dumps(after))
    restored = s.ask("POST", "/api/admin/backup", backup)[0]
    s.stop(); ready = s.start(); s.stop()
    check("restoring the user before cleanup never restores a deleted Libro.fm sign-in",
          restored == 200 and ready and s.sql("SELECT id FROM users WHERE id=?", target) == [(target,)]
          and not current.exists() and held and not held.exists(), restored)
    check("startup retires completed cleanup records", not s.sql("SELECT name FROM documents WHERE name LIKE 'libro-removal:%'"))

if part("newer-schema"):
    s = Server("blood", "newer-schema").setup(); s.stop()
    s.sql("UPDATE schema_version SET version = 6")
    download = s.home / "downloads"; download.mkdir()
    with s.conf.open("a") as cfg: cfg.write(f"download_temp_dir = {download}\n")
    gone = subprocess.Popen([sys.executable, "-c", ""]); gone.wait()
    markers = [s.lib / (".operalibre-upload-" + "a" * 43) / ".body", download / "operalibre-temp.zip",
               s.data / f".server-id.blood-tmp-{gone.pid}-7"]
    for p in markers:
        p.parent.mkdir(exist_ok=True); p.write_bytes(b"keep")
    started = s.start(10); s.stop()
    check("a newer database prevents startup cleanup", not started and "newer OperaLibre" in s.said()
          and all(p.exists() and p.read_bytes() == b"keep" for p in markers), [p.name for p in markers if not p.exists()])

if part("accounts") and not WINDOWS:
    s = Server("blood", "accounts").setup(); I = [x["id"] for x in s.books[:2]]; half = []; made = 0
    for i in range(40):
        got = []; h = s.handler(); t = threading.Thread(target=lambda: got.append(s.ask("POST", "/api/users", {"username": f"u{i}", "password": PW, "allowedBookIds": I})[0])); t.start(); time.sleep(R.uniform(0, .06)); end(h); t.join(); n = s.sql("SELECT u.restricted, count(a.book_id) FROM users u LEFT JOIN book_access a ON a.user_id = u.id WHERE u.username = ? GROUP BY u.id", f"u{i}"); made += bool(n); half += [] if n in ([], [(1, 2)]) else [(i, n)]
    check(f"an account comes with its books or not at all (40 crashes, {made} made)", not half and made, (half, made)); s.stop()

if part("identities"):
    s = Server("blood", "identities").setup(); s.stop()
    index = s.data / "library-identities.json"; backup = index.with_suffix(".json.pre-v1")
    now = json.loads(index.read_text())
    def legacy_entry(item):
        return {**item, "paths": [p["relativePath"] for p in item.get("paths", [])]}
    raw = json.dumps({"books": [{**legacy_entry(b), "tracks": list(map(legacy_entry, b["tracks"]))} for b in now["books"]], "fingerprintCache": now["fingerprintCache"]["default"]})
    def same_ids(books):
        return sorted((b["bookId"], sorted(t["trackId"] for t in b["tracks"])) for b in books)
    for previous in (None, "truncated", raw + "\n"):
        index.write_text(raw)
        if previous is not None: backup.write_text(previous)
        ready = s.start(); s.stop()
        converted = json.loads(index.read_text())
        check("legacy ids migrate and a valid original backup survives", ready and converted.get("version") == 1 and same_ids(converted["books"]) == same_ids(now["books"]) and backup.read_text() == (raw + "\n" if previous == raw + "\n" else raw), s.said()[-400:])

    s.start()
    snapshot = s.ask("GET", "/api/admin/backup")[1]
    snapshot["libraryIdentities"]["version"] = 0
    status, result = s.ask("POST", "/api/admin/backup", snapshot)
    s.stop()
    restored = json.loads(index.read_text())
    check("a version-zero backup is normalized without changing book and track ids", status == 200 and restored["version"] == 1 and same_ids(restored["books"]) == same_ids(now["books"]), result)

if part("queue"):
    s = Server("blood", "queue").setup(); s.stop()
    queue = s.data / "sync-jobs.json"
    queue.unlink(missing_ok=True); queue.mkdir()
    sentinel = queue / "untouched"; sentinel.write_text("work")
    ready = s.start(5); s.stop()
    check("an I/O error stops startup without treating the queue as empty", not ready and sentinel.is_file() and sentinel.read_text() == "work" and "Could not read the sync queue" in s.said(), s.said()[-600:])
    sentinel.unlink(); queue.rmdir()
    old = s.data / "sync-jobs.json.unreadable"; old.write_text("first")
    queue.write_text("{broken")
    ready = s.start(); s.stop()
    saved = s.data / "sync-jobs.json.unreadable.1"
    check("malformed queues are preserved even if an older copy exists", ready and old.read_text() == "first" and saved.is_file() and saved.read_text() == "{broken", s.said()[-600:])

if part("starts"):
    s = Server("blood", "starts").setup(); s.stop(); ids = s.data / "library-identities.json"; whole = ids.read_text(); j = json.loads(whole); [x.update(addedAt=99999999999) for x in j["books"]]; ids.write_text(json.dumps(j)); check("a book from the year 5138 does not keep the server from starting", s.start(10) and len(s.ask("GET", "/api/books")[1]) == 4 and "stopped" not in s.said(), s.said()[-300:]); s.stop(); ids.write_text(whole)
    was = s.sql("SELECT payload FROM documents WHERE name = 'reading-history'"); s.sql("INSERT INTO documents VALUES ('reading-history', '{\"sess') ON CONFLICT (name) DO UPDATE SET payload = excluded.payload"); s.spawn()
    try: code = s.p.wait(15)
    except subprocess.TimeoutExpired: code = "still trying"
    check("one that cannot start says so and gives up", code == 1 and "reading-history cannot be read" in s.said(), (code, s.said()[-300:])); s.stop()
    for k in ("rust", "blood"):
        s = Server(k, "nowhere", ready=0); s.lib.rename(s.home / "away"); s.spawn(); told = lambda: [s.ask("GET", "/api/health", timeout=3)[1].get(x) for x in ("ready", "catalogueError")]
        first = until(lambda: told()[1], 15) and told(); (s.home / "away").rename(s.lib); check(f"{k} says that it cannot find the library, and finds it later", first == [False, True] and s.ready(60) and told() == [True, False], (first, told())); s.stop()
    # An update of a service starts the new server where /tmp is gone already. The socket then lies in the data folder, if its path is short enough.
    if LINUX and shutil.which("unshare"):
        b = pathlib.Path(tempfile.mkdtemp(prefix="o", dir="/var/tmp")); atexit.register(shutil.rmtree, b, True); shutil.copy2(blood, b / "server"); shutil.copytree(work / "books", b / "books"); wrong = []
        for n in (30, 39, 40, 45, 48, 60):
            d = b / ("d" * (n - len(str(b)) - 1)); (b / "gone").mkdir()
            with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
            (b / "server.config").write_text(f"port = {port}\nlibrary_root = {b / 'books'}\ndata_dir = {d}\nlibation_auto_refresh_hours = 0\n"); log = open(b / "log", "a")
            p = subprocess.Popen(["unshare", "-rm", "sh", "-c", 'mount --bind "$0/gone" /tmp && rmdir "$0/gone" && exec "$0/server"', str(b)], env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "HOME": str(b), "OPERALIBRE_SERVER_CONFIG": str(b / "server.config")}, cwd=b, stdout=log, stderr=log)
            def up(): c = http.client.HTTPConnection("127.0.0.1", port, timeout=3); c.request("GET", "/api/health"); return json.loads(c.getresponse().read())["ready"]
            if not until(up, 10): wrong.append((n, (b / "log").read_text()[-200:]))
            p.terminate(); p.wait(20); shutil.rmtree(b / "gone", True)
        if "unshare:" in (b / "log").read_text(): print("     (without /tmp: this system lets nobody take it away)")
        else: check("without /tmp it starts, however long the way to its data", not wrong, wrong)
    # What is left when a first start is ended at once: a journal, and nothing or an empty file beside it.
    for k in ("rust", "blood"):
        for db in (None, b""):
            s = Server(k, "cut", ready=0); s.data.mkdir(exist_ok=True); (s.data / "operalibre.db-journal").write_bytes(bytes.fromhex("d9d505f920a163d7") + b"\0" * 1016); db is not None and (s.data / "operalibre.db").write_bytes(db)
            check(f"{k} starts over after a first start that was cut short, with {'an empty' if db is not None else 'no'} database", s.start(20) and s.ask("GET", "/api/auth/status")[1].get("setupRequired") is True, s.said()[-300:]); s.stop()
    bad_starts = []
    for i in range(24):
        s = Server("blood", "cut", ready=0); s.spawn(); time.sleep(i * .004); s.p.kill(); s.p.wait(); time.sleep(.3)
        if not (s.start(20) and s.ask("GET", "/api/auth/status")[1].get("setupRequired")): bad_starts.append((i, s.said()[-200:]))
        s.stop()
    check("a first start may be ended at any moment", not bad_starts, bad_starts[:3])
    if LINUX and shutil.which("strace"):
        s = Server("blood", "synced", ready=0); t = s.home / "trace"; s.spawn((shutil.which("strace"), "-f", "-y", "-o", str(t), "-e", "trace=fsync,fdatasync,rename,renameat,renameat2")); s.ready(); s.setup(); lines = t.read_text().splitlines(); loose = []
        for name in ("library-identities.json", "server-id"):
            put = [i for i, l in enumerate(lines) if "rename" in l and f"/{name}\"" in l]; loose += [name] if not put or not any("sync(" in l and f"/.{name}." in l for l in lines[max(put[0] - 40, 0):put[0]]) or not any("fsync(" in l and l.split("<")[1].split(">")[0] == str(s.data) for l in lines[put[0]:put[0] + 40]) else []
        check("what a power cut must not empty is on the disk before it takes its place", not loose, (loose, [l[:200] for l in lines if "server-id" in l or "identities" in l][:8])); [os.kill(k, signal.SIGTERM) for k in kids(s.p.pid)]; s.p.wait(30)  # Stopped, strace would leave the server running.
if part("halves"):
    # Killed while it wrote a file. Another program's half is left alone.
    s = Server("blood", "halves").setup(); s.stop(); gone = subprocess.Popen([sys.executable, "-c", ""]); gone.wait(); names = [s.data / f".library-identities.json.blood-tmp-{gone.pid}-12", s.data / "sync-checkpoints" / f".a.b.json.blood-tmp-{gone.pid}-3"]; mine = s.data / f".x.json.blood-tmp-{os.getpid()}-9"
    for p in (*names, mine): p.parent.mkdir(exist_ok=True); p.write_text("{")
    s.start(); check("halves of files are swept at the next start", not any(p.exists() for p in names) and mine.exists(), [p.name for p in (*names, mine) if p.exists()]); s.stop()

print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
