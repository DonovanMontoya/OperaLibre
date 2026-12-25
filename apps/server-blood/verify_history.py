"""Clips, ratings, events, history, works and the finish feed: the same requests to both servers.
Usage: python3 verify_history.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, json, pathlib, random, re, socket, subprocess, sys, time
import mutagen.id3 as id3
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]

rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); lib = work / "library"; lib.mkdir(parents=True)
r = random.Random(47); good = bad = 0; PW = "correct horse battery"
def check(name, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", name, "" if ok else note)
# Two editions of one book, one of very different length, one untitled by its author, two others.
BOOKS = {"Hobbit CD": ("The Hobbit!", "J.R.R. Tolkien", "Rob", 400), "Hobbit Web": ("Hobbit", "J. R. R. Tolkien", "Andy", 420), "Hobbit Short": ("The Hobbit", "J.R.R. Tolkien", "Kid", 90), "Dune": ("Dune", "Frank Herbert", "Simon", 200), "Alone": ("Hobbit", None, None, 400), "Emma": ("Emma", "Jane Austen", "Juliet", 130)}
for i, (n, (title, author, narrator, seconds)) in enumerate(BOOKS.items()):
    d = lib / f"{n}.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine={300+i*50}:d={seconds}", "-b:a", "16k", str(d)], check=True)
    t = id3.ID3(); t.add(id3.TALB(encoding=3, text=title)); t.add(id3.TIT2(encoding=3, text=title)); t.add(id3.TCON(encoding=3, text="Fantasy" if "Hobbit" in title else "Fiction"))
    if author: t.add(id3.TPE1(encoding=3, text=author)); t.add(id3.TCOM(encoding=3, text=narrator))
    t.save(d)

class Server:
    def __init__(s, kind):
        s.kind, s.home, s.tokens, s.names = kind, work / kind, {}, {}; s.home.mkdir(); s.lib = s.home / "library"
        subprocess.run(["cp", "-r", str(lib), str(s.lib)], check=True); s.start(); atexit.register(s.stop)
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(600):
            try:
                if s.ask(None, "GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        sys.exit(f"{s.kind} did not start: " + (s.home / "log").read_text()[-600:])
    def ask(s, who, method, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); h = {"X-Forwarded-For": "127.0.0.1"}
        if who: h["Authorization"] = f"Bearer {s.tokens[who]}"
        if body is not None: body = json.dumps(body); h["Content-Type"] = "application/json"
        c.request(method, path, body, h); x = c.getresponse(); d = x.read(); c.close()
        try: d = json.loads(d)
        except ValueError: d = d.decode()
        return x.status, d
    def stop(s):
        s.p.terminate()
        try: s.p.wait(15)
        except subprocess.TimeoutExpired: s.p.kill(); s.p.wait()
servers = R, B = Server("rust"), Server("blood")

def gap(a, b, at=""):
    if type(a) is type(b) and isinstance(a, dict): return [x for k in {**a, **b} for x in ([f"{at}.{k}: {'missing in blood' if k not in b else 'only in blood'} ({str(a.get(k, b.get(k)))[:80]})"] if (k in a) != (k in b) else gap(a[k], b[k], f"{at}.{k}"))]
    if type(a) is type(b) and isinstance(a, (list, tuple)) and len(a) == len(b): return [x for i, (y, z) in enumerate(zip(a, b)) for x in gap(y, z, f"{at}[{i}]")]
    if isinstance(a, float) and isinstance(b, (int, float)) and abs(a - b) < 1e-6 * max(1, abs(a)): return []
    if isinstance(b, float) and isinstance(a, int) and a == b: return []
    return [] if a == b else [f"{at}: rust {str(a)[:200]!r} blood {str(b)[:200]!r}"]
CLOCK = {"createdAt", "updatedAt", "createdAtMs", "finishedAtMs", "finishedAt", "startedAtMs", "endedAtMs", "addedAt", "memberSince", "lastListenedAt"}
# Seconds listened depend on how long the requests took, so those are compared loosely.
TIMED = {"listenedSeconds", "totalHoursRead", "avgDailyMinutes", "startPositionSeconds", "minutes"}
def plain(s, v, key=""):
    if isinstance(v, dict):
        if v.get("volumeGainSource") in ("auto", "default"): v = {**v, "volumeGain": 1, "volumeGainSource": "unmeasured"}
        return {k: plain(s, x, k) for k, x in v.items() if k not in ("audioAnalysis", "canExportAudio", "token", "mediaToken")}
    if isinstance(v, list): return [plain(s, x, key) for x in v]
    if key in CLOCK: return bool(v)
    if key in TIMED: return "some" if v > 0 else v
    if key == "coverArtUrl": return bool(v)
    if isinstance(v, str):
        for k, n in s.names.items(): v = v.replace(k, n)
        if re.fullmatch(r"[\w-]{43}", v): return s.names.setdefault(v, f"id{sum(n.startswith('id') for n in s.names.values())}")
    return v
def in_step(out):
    """Books read within a second of each other can come in either order: each server counts in whole seconds, at its own moment."""
    lists = [(s.last or {}).get("recentBooks") if isinstance(s.last, dict) else None for s in servers]
    if not all(lists) or len(lists[0]) != len(lists[1]): return
    at = [{s.names.get(x["id"], x["id"]): float(x["updatedAt"]) for x in l} for s, l in zip(servers, lists)]; a, b = (o[1]["recentBooks"] for o in out); order = [x["id"] for x in a]
    if at[0].keys() == at[1].keys() and all(abs(t[x["id"]] - t[y["id"]]) <= 1 for i, y in enumerate(b) for x in b[:i] if order.index(x["id"]) > order.index(y["id"]) for t in at): b.sort(key=lambda x: order.index(x["id"]))
def on_the_line(out):
    """A day counts from 30 seconds of listening on. Each server adds those up by its own clock, so near that line one can be a moment ahead."""
    if not all(isinstance(s.last, dict) and "streakCalendar" in s.last for s in servers): return
    days = [[d["minutes"] * 60 for d in s.last["streakCalendar"]] for s in servers]
    if any((a > 30) != (b > 30) and abs(a - b) < 3 for a, b in zip(*days)): [o[1].pop(k, 0) for o in out for k in ("currentStreakDays", "longestStreakDays", "daysActive", "avgDailyMinutes")]
def same(name, who, method, path, body=None, quiet=False):
    out = []
    for s in servers:
        f = lambda x: x(s) if callable(x) else x
        st, d = s.ask(who, method, f(path), f(body)); s.last = d; out.append((st, plain(s, d) if st not in (422,) else None))
    if out[0][1] != out[1][1]: in_step(out); on_the_line(out)
    g = gap(*out)
    if not quiet or g: check(f"{name} ({out[0][0]})", not g, "\n  " + "\n  ".join(g[:5]))
    return not g

for s in servers: d = s.ask(None, "POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]; s.tokens["ann"] = d["token"]; s.names[d["user"]["id"]] = "@ann"
for n in ("bob", "cat"):
    for s in servers: s.names[s.ask("ann", "POST", "/api/users", {"username": n, "password": PW})[1]["id"]] = "@" + n; s.tokens[n] = s.ask(None, "POST", "/api/auth/login", {"username": n, "password": PW})[1]["token"]
for s in servers:
    s.books = {}
    for b in s.ask("ann", "GET", "/api/books")[1]: k = b["tracks"][0]["fileName"][:-4]; s.books[k] = b; s.names[b["id"]] = "#" + k; s.names[b["tracks"][0]["id"]] = f"#{k}/t"
people, titles = ["ann", "bob", "cat"], list(BOOKS)
book = lambda t, leaf="": lambda s: f"/api/books/{s.books[t]['id']}{leaf}"
bid = lambda s, t: s.books[t]["id"] if t in s.books else t

same("works after the first scan", "ann", "GET", "/api/works"); check("two editions share a work, the short one is only suggested", len(B.last["works"]) == 5 and len(B.last["suggestions"]) >= 1, str(B.last)[:600])
same("works as a reader", "bob", "GET", "/api/works")
fine = steps = 0
for n in range(700):
    who, t = r.choice(people), r.choice(titles); long = BOOKS[t][3]; steps += 1; time.sleep(.002)  # Two finishes in one millisecond may come in either order.
    k = r.choice(["play"] * 5 + ["finish", "clip", "clip", "editclip", "dropclip", "rate", "event", "seen", "sharing", "read", "mark"])
    q = lambda *a: same(f"step {n} {who} {k} {t}", who, *a, quiet=True)
    if k == "play":
        p = {"positionSeconds": r.choice([3, 8, 11, 40, long / 2, long - 31]), "intentionalSeek": r.random() < .2, "tzOffsetMinutes": r.choice([0, 330, -600, 9999]), "speed": r.choice([1, 1.5, 9, None]), "client": r.choice(["web", "ios", "bad name", None])}
        fine += q("PUT", book(t, "/progress"), lambda s: {**p, "trackId": s.books[t]["tracks"][0]["id"]})
    elif k == "finish": fine += q("PUT", book(t, "/progress"), lambda s: {"positionSeconds": long - 2, "trackId": s.books[t]["tracks"][0]["id"]})
    elif k == "mark": f, p = r.random() < .6, r.random() < .5; fine += q("PUT", book(t, "/completion"), lambda s: {"finished": f, **({"trackId": s.books[t]["tracks"][0]["id"], "positionSeconds": long} if p else {})})
    elif k in ("clip", "editclip", "dropclip"):
        i = f"{r.randrange(12):032x}"; a = r.choice([-3, 0, 5.5, 60, long - 5, 1e6]); b = {"startSeconds": a, "endSeconds": a + r.choice([.5, 1, 30, 299, 301, 1e7, -1]), "title": r.choice([None, " A bit ", "", "x" * 201, "é" * 200]), "note": r.choice([None, "n", "y" * 2001])}
        if k == "clip": fine += q("POST", book(t, "/clips"), {**b, "id": r.choice([i] * 9 + ["XYZ"])})
        elif k == "editclip": fine += q("PUT", book(t, f"/clips/{i}"), b)
        else: fine += q("DELETE", book(t, f"/clips/{i}"))
    elif k == "rate": v = r.choice(["loved", "liked", "fine", None, "bad"]); fine += q("PUT", book(t, "/rating"), {"rating": v})
    elif k == "event":
        e = r.choice([{"kind": "sleepTimerExtended", "minutes": r.choice([10, 0, 1441])}, {"kind": "skipForward", "fromSeconds": 5, "toSeconds": r.choice([50, 4, 1e5]), "source": r.choice(["button", "readAlong", "x"])}, {"kind": "sessionEnded", "reason": r.choice(["paused", "nap"])}, {"kind": "giftSent"}, {}])
        fine += q("POST", "/api/me/listening-events", lambda s: {**e, "bookId": bid(s, r.choice([t])), "tzOffsetMinutes": 60})
    elif k == "seen":
        for s in servers: s.feed = s.ask(who, "GET", "/api/activity/finishes")[1]["entries"]
        i = r.randrange(6); fine += q("POST", "/api/activity/finishes/seen", lambda s: {"eventId": s.feed[i]["id"] if i < len(s.feed) else "none"})
    elif k == "sharing": v = {"shareProgress": r.random() < .8, "announceFinishes": r.random() < .8, "notifyFinishes": r.random() < .8}; fine += q("PUT", "/api/me/progress-sharing", v)
    else: fine += q("GET", r.choice([book(t), book(t, "/clips"), book(t, "/rating"), "/api/books", "/api/activity/finishes", "/api/profile/completions", "/api/profile/stats?tzOffsetMinutes=120"]))
check(f"{steps} random steps by three listeners", fine == steps, f"{steps - fine} differ")
for s in servers:
    for n in people: s.ask(n, "PUT", "/api/me/progress-sharing", {"shareProgress": True, "announceFinishes": True, "notifyFinishes": True})

def everything(when):
    for n in people:
        for p in ("/api/books", "/api/profile/stats", "/api/profile/stats?tzOffsetMinutes=-700", "/api/profile/completions", "/api/profile/completions?limit=2", "/api/profile/completions?since=2999-01-01", "/api/activity/finishes"): same(f"{when}: {n} {p}", n, "GET", p)
        for t in titles:
            for leaf in ("", "/clips", "/rating"): same(f"{when}: {n} {t}{leaf}", n, "GET", book(t, leaf), quiet=True)
everything("after")
w = lambda t: lambda s: {"bookId": s.books[t]["id"], "workId": next(x["id"] for x in s.ask("ann", "GET", "/api/works")[1]["works"] if s.books["Hobbit CD"]["id"] in x["bookIds"])}
same("link the short edition", "ann", "POST", "/api/works/link", w("Hobbit Short")); same("a reader cannot", "bob", "POST", "/api/works/link", w("Dune"))
same("reject an edition", "ann", "POST", "/api/works/reject", w("Hobbit Web")); same("no such work", "ann", "POST", "/api/works/link", {"bookId": "x", "workId": "y"})
edit = {"title": "Renamed", "genres": ["Epic"], "author": "Someone", "narrator": "New", "description": "", "publishedDate": "", "publisher": "", "series": "", "seriesPosition": "", "asin": ""}
same("rename a book", "ann", "PUT", book("Dune", "/metadata"), edit); same("rescan", "ann", "POST", "/api/library/rescan"); same("works after it", "ann", "GET", "/api/works"); everything("relinked")
for s in servers: s.stop(); s.start()
for n in people: same(f"{n}'s sittings after a stop", n, "GET", "/api/profile/sessions"); check(f"{n} has some", len(B.last) > 0 or _o.environ.get("BLOOD_ON") == "windows")  # There a stop leaves no time to store any.
same("someone leaves", "ann", "DELETE", lambda s: "/api/users/" + next(i for i, x in s.names.items() if x == "@cat")); people.remove("cat"); everything("without them")
for s in servers: s.stop()
(R.home / "data").rename(work / "t"); (B.home / "data").rename(R.home / "data"); (work / "t").rename(B.home / "data")
for k in ("tokens", "names", "books"): a, b = getattr(R, k), getattr(B, k); setattr(R, k, b); setattr(B, k, a)
for s in servers: s.start()
everything("on each other's data"); same("works on each other's data", "ann", "GET", "/api/works"); same("sittings on each other's data", "bob", "GET", "/api/profile/sessions")
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
