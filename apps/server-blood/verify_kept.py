"""The statements kept for saving places, when another program gets in the way of them.
Usage: python3 verify_kept.py BLOOD_SERVER SCRATCH_DIR"""
import http.client, json, os, pathlib, random, socket, sqlite3, subprocess, sys, threading, time
exe, work = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]); work.mkdir(parents=True); lib = work / "library"; count = bad = 0
def ok(c, what, more=""):
    global count, bad
    count += 1; bad += not c; print("ok  " if c else "FAIL", what, more if not c else "", flush=True)
for b in range(4): (lib / f"B{b}").mkdir(parents=True); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=300", "-b:a", "8k", "-ar", "8000", str(lib / f"B{b}" / "1.mp3")], check=True)
with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
(work / "c").write_text(f"port = {port}\nlibrary_root = {lib}\ndata_dir = {work / 'data'}\n"); os.mkdir(work / "bin"); os.symlink(subprocess.run(["which", "ffprobe"], capture_output=True, text=True).stdout.strip(), work / "bin/ffprobe")
p = subprocess.Popen([exe], env={"PATH": str(work / "bin"), "HOME": str(work), "OPERALIBRE_SERVER_CONFIG": str(work / "c")}, cwd=work, stdout=open(work / "log", "w"), stderr=subprocess.STDOUT); tok = None
def ask(m, path, b=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60); c.request(m, path, None if b is None else json.dumps(b), {"Content-Type": "application/json", **({"Authorization": f"Bearer {tok}"} if tok else {})})
    x = c.getresponse(); t = x.read(); c.close()
    try: return x.status, json.loads(t)
    except ValueError: return x.status, t
try:
    for _ in range(100):
        try:
            if ask("GET", "/api/health")[1]["ready"]: break
        except (OSError, KeyError): pass
        time.sleep(.1)
    tok = ask("POST", "/api/auth/setup", {"username": "ann", "password": "correct horse battery"})[1]["token"]; books = ask("GET", "/api/books")[1]; ok(len(books) == 4, "four books")
    put = lambda b, s: ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][0]["id"], "positionSeconds": s}); at = lambda b: ask("GET", f"/api/books/{b['id']}/progress")[1]["positionSeconds"]
    a, b, c, d = books; ok(put(a, 10)[0] == 200 and at(a) == 10, "a first place"); db = str(work / "data/operalibre.db")
    # Somebody else writes for longer than the server waits.
    o = sqlite3.connect(db, isolation_level=None, timeout=10); o.execute("BEGIN IMMEDIATE"); t = time.time(); s, _ = put(a, 20); took = time.time() - t; ok(s >= 500 and 3 < took < 20, "a locked database is an error in the end", (s, took)); o.execute("ROLLBACK")
    ok(at(a) == 10, "and the place is as before", at(a)); ok(put(a, 30)[0] == 200 and at(a) == 30, "the next one is saved"); ok(put(b, 5)[0] == 200 and at(b) == 5, "another book too")
    # Released in time: it waits and goes through.
    o.execute("BEGIN IMMEDIATE"); threading.Timer(1.5, lambda: None).start(); r = []; w = threading.Thread(target=lambda: r.append(put(a, 40))); w.start(); time.sleep(1.5); o.execute("COMMIT"); w.join(); ok(r[0][0] == 200 and at(a) == 40, "a short wait goes through", r)
    # Another program that has the database nearly all the time: 0.4 s of writing on a slow disk, then 3 ms of nothing.
    going = [1]
    def hog():
        q = sqlite3.connect(db, isolation_level=None, timeout=10)
        while going: q.execute("BEGIN IMMEDIATE"); time.sleep(.4); q.execute("COMMIT"); time.sleep(.003)
        q.close()
    w = threading.Thread(target=hog); w.start(); took = []
    for x in range(1, 16): t = time.time(); s, _ = put(c, x); took.append(time.time() - t if s == 200 else 99); time.sleep(.05)
    going.clear(); w.join(); ok(max(took) < 1.5 and at(c) == 15, "a program that hardly ever lets go holds up no save for long", [round(t, 1) for t in took])
    # The tables change under the kept statements.
    o.execute("CREATE INDEX another ON progress (updated_at)"); ok(put(a, 50)[0] == 200 and at(a) == 50, "after a new index"); ok(o.execute("SELECT count(*) FROM progress INDEXED BY another WHERE updated_at > ''").fetchone()[0] == 3, "which the save kept up"); o.execute("DROP INDEX another"); ok(put(a, 60)[0] == 200 and at(a) == 60, "after it went")
    # A trigger that refuses: fails after the reading, in the middle of the transaction.
    o.execute("CREATE TRIGGER no BEFORE UPDATE ON progress WHEN new.position_seconds > 100 BEGIN SELECT raise(ABORT, 'no'); END"); s, _ = put(a, 200); ok(s >= 500 and at(a) == 60, "a refused row leaves the old place", (s, at(a))); ok(put(a, 70)[0] == 200 and at(a) == 70, "and the next is saved"); o.execute("DROP TRIGGER no")
    # Changed from outside: the kept reading sees it.
    o.execute("UPDATE progress SET finished_override = 1 WHERE book_id = ?", (a["id"],)); s, now = put(a, 80); ok(s == 200 and at(a) == 80, "after a change from outside")
    o.execute("PRAGMA wal_checkpoint(TRUNCATE)"); ok(put(a, 90)[0] == 200 and at(a) == 90, "after the log was emptied"); o.execute("VACUUM"); ok(put(a, 95)[0] == 200 and at(a) == 95, "after the file was packed")
    # Many at once, with another program writing beside them.
    stop = []; wrong = []
    def other():
        q = sqlite3.connect(db, isolation_level=None, timeout=10); q.execute("CREATE TABLE beside (n INTEGER)")
        while not stop: q.execute("INSERT INTO beside VALUES (1)"); time.sleep(.002)
        q.close()
    def many(book, seed):
        r = random.Random(seed); x = 100  # Forwards only: a report that falls back without a jump is not kept, here as in Rust.
        for _ in range(300):
            x = round(x + r.randrange(1, 60) / 100, 2); s, _ = put(book, x); y = at(book)
            if s != 200 or y != x: wrong.append((s, x, y))
    x = threading.Thread(target=other); x.start(); ts = [threading.Thread(target=many, args=(q, i)) for i, q in enumerate(books)]; [t.start() for t in ts]; [t.join() for t in ts]; stop.append(1); x.join(); ok(not wrong, "1,200 places beside another writer", wrong[:3])
    ok(o.execute("PRAGMA integrity_check").fetchone()[0] == "ok", "SQLite finds the file whole"); o.close()
finally: p.terminate(); p.wait(20)
ok(p.returncode in (0, -15), "it stops", p.returncode); print(f"{count - bad} of {count} checks pass"); sys.exit(bad > 0)
