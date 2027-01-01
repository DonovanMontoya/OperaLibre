"""AI assistant access: tokens, the protocol and every tool, asked the same way of both servers.
Usage: python3 verify_agents.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, concurrent.futures, http.client, json, pathlib, random, re, shutil, socket, sqlite3, subprocess, sys, time, zipfile
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(41); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def tone(sec): p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=300:d={sec}", "-b:a", "8k", "-ar", "8000", str(p)], check=True); return p.read_bytes()
A, C = tone(1500), tone(2600); lib = work / "library"; N = 26
PLACES = ["1", "2", "Book 2", "2.5", "4", "Vol. 3", "", "7.", ".5", "1.2.3", "x", "0", "1001", "12 of 20"]
for i in range(N):
    d = lib / f"Book {i:02}"; d.mkdir(parents=True); p = d / "a.mp3"; p.write_bytes(r.choice([A, C])); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"Bóok {i:02}")); t.add(id3.TPE1(encoding=3, text=r.choice(["Ann Lee", "ann lee ", "É. Zola", "Cy"])))
    t.add(id3.TPE3(encoding=3, text=r.choice(["Nia", "Tom"]))); t.add(id3.TCON(encoding=3, text=r.choice(["Epic", "R&B", "Epic; Zed", "Noir", "Verse"]))); t.add(id3.TDRC(encoding=3, text="1999"))
    [t.add(id3.CHAP(element_id=f"c{q}", start_time=q * 290000, end_time=q * 290000 + 290000, start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=f"Ch {q}")])) for q in range(5) if i % 3]
    t.save(p)
    if i % 5 == 0:
        with zipfile.ZipFile(d / "a.epub", "w") as z: z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="o.opf"/></rootfiles></container>'); z.writestr("o.opf", '<package xmlns="http://www.idpf.org/2007/opf"><metadata/><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>'); z.writestr("a.xhtml", "<html><body>" + "<p>It was a long night and nobody slept at all.</p>" * 900 + "</body></html>")
# Without Libation on the path, which only the Rust server could use so far.
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
class Server:
    def __init__(s, kind): s.kind, s.home = kind, work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.tok, s.names, s.keys = {}, {}, {}; atexit.register(s.stop); s.start()
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, key=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request(m, p, json.dumps(b) if b is not None and not isinstance(b, str) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {key}"} if key else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.h = {k.lower(): v for k, v in x.getheaders()}
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode()
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def db(s): return sqlite3.connect(next((s.home / "data").rglob("*.db"), None) or next((s.home / "data").rglob("*.sqlite*")))
R, B = servers = Server("rust"), Server("blood")
def plain(s, v, k=""):
    if isinstance(v, dict): return {q: plain(s, x, q) for q, x in v.items()}
    if isinstance(v, list): return [plain(s, x, k) for x in v]
    if k in ("createdAt", "lastUsedAt", "memberSince", "token"): return bool(v) and (len(v), bool(re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ|olagent_[\w-]{43}", v)))
    if k in ("userId", "workId"): return bool(v)
    if k == "favoriteGenre": return bool(v)  # Rust breaks ties at random; verify_history.py compares it without any.
    if k == "text" and isinstance(v, str) and v[:1] == "{": return plain(s, json.loads(v))
    if k == "id" and isinstance(v, str) and re.fullmatch(r"[\w-]{16}", v) and v not in s.names: return "<id>"
    return re.sub("|".join(map(re.escape, s.names)) or "$^", lambda m: s.names[m[0]], v) if isinstance(v, str) else v
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for q in {**a, **b} for x in ([f"{at}.{q} only in {'rust' if q in a else 'blood'}"] if (q in a) != (q in b) else gap(a[q], b[q], f"{at}.{q}"))]
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in gap(*y, f"{at}[{i}]")]
    if type(a) in (int, float) and type(b) in (int, float) and abs(a - b) < 1e-6: return []
    return [] if a == b and type(a) == type(b) else [f"{at}: {str(a)[:200]} | {str(b)[:200]}"]
def same(name, m, p, b=None, key=None, quiet=False, h={}, extra=()):
    o = []
    for s in servers:
        f = lambda x: x(s) if callable(x) else x; st, d = s.ask(m, f(p), f(b), f(key), h); s.last = d; loose = st in (400, 422) and not isinstance(R.last, dict); o.append([st, None if loose else plain(s, d), [s.h.get(q) for q in ("content-type", "www-authenticate", *(("allow",) if st == 405 else ()), *extra)] if not loose else 0])
    g = gap(*o)
    if g or not quiet: check(f"{name} ({o[0][0]})", not g, "\n  ".join(g[:5]))
    return not g
def user(n): return lambda s: s.tok[n]
def agent(n): return lambda s: s.keys[n]
for s in servers: d = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]; s.tok["ann"] = d["token"]; s.uid = {"ann": d["user"]["id"]}
for s in servers:
    s.books = {b["title"]: b for b in s.ask("GET", "/api/books", key=s.tok["ann"])[1]}
    for t, b in s.books.items(): s.names[b["id"]] = "#" + t
    for n in ("bob", "cat"): s.uid[n] = s.ask("POST", "/api/users", {"username": n, "password": PW, "isAdmin": n == "cat"}, s.tok["ann"])[1]["id"]; s.tok[n] = s.ask("POST", "/api/auth/login", {"username": n, "password": PW})[1]["token"]
T = list(R.books); check("same library", T == list(B.books) and len(T) == N, (len(T), len(B.books)))
edits = [(t, {"title": t if i % 4 else f"New {i} Ü", "genres": r.choice([["Epic", "New"], ["Zed", " epic "], []]), "author": r.choice(["Ann Lee", "Cy", ""]), "narrator": r.choice(["Nia", "Tom", ""]), "description": "About <b>it</b>.", "publishedDate": "2001", "publisher": "P", "series": r.choice(["The Saga", " the saga", "Ünder", "Solo", "Ünder"]), "seriesPosition": r.choice(PLACES), "asin": "", "tags": r.choice([[], [{"name": "Ünique", "position": "3"}, {"name": "b"}]])}) for i, t in enumerate(T[:20])]
for s in servers:
    for t, e in edits: assert 200 == s.ask("PUT", f"/api/books/{s.books[t]['id']}/metadata", e, s.tok["ann"])[0]
    s.ask("PUT", f"/api/users/{s.uid['bob']}/book-access", {"allowedBookIds": [s.books[t]["id"] for t in T[3:15]]}, s.tok["ann"])
# The same places and history on both, written while they are stopped.
now = int(time.time()); day = lambda k: time.strftime("%Y-%m-%d", time.gmtime(now - k * 86400)); seeds = []
for who in ("ann", "bob"):
    for t in T:
        if r.random() < .75: b = R.books[t]; L = b["durationSeconds"]; seeds.append((who, t, r.choice([0, 3, 289.9, 290, 700, L / 2, L - 31, L - 29, L, r.uniform(0, L)]), f"{now - r.randrange(9000000)}", r.choice([None, None, None, True, False])))
sits = [(who, r.choice(T), now * 1000 - r.randrange(8640000) * 1000, r.uniform(60, 5000), r.uniform(0, 1400), r.choice([None, 1.0, 1.75]), r.choice([None, "ios"])) for who in ("ann", "bob") for _ in range(130)]
ends = [(who, t, now * 1000 - r.randrange(8640000) * 1000, r.choice(["reached", "marked"])) for who in ("ann", "bob") for t in r.sample(T, 9)]; days = [(w, k, r.uniform(0, 40000)) for w in ("ann", "bob") for k in range(120) if r.random() < .9]
for s in servers:
    s.stop(); db = s.db(); bid = lambda t: s.books[t]["id"]
    db.executemany("INSERT INTO progress (user_id, book_id, track_id, position_seconds, book_position_seconds, duration_seconds, updated_at, finished_override) VALUES (?,?,?,?,?,?,?,?)", [(s.uid[w], bid(t), s.books[t]["tracks"][0]["id"], p, p, s.books[t]["durationSeconds"], at, f) for w, t, p, at, f in seeds])
    db.executemany("INSERT INTO activity (user_id, day, seconds) VALUES (?,?,?)", [(s.uid[w], day(k), v) for w, k, v in days])
    log = {"sessions": [{"id": f"s{i:03}", "userId": s.uid[w], "bookId": bid(t), "startedAtMs": at, "endedAtMs": at + int(n * 1000), "listenedSeconds": n, "startPositionSeconds": p, "endPositionSeconds": p + n, **({"speed": v} if v else {}), **({"client": c} if c else {}), "tzOffsetMinutes": 0, "startedOn": time.strftime("%Y-%m-%d", time.gmtime(at // 1000))} for i, (w, t, at, n, p, v, c) in enumerate(sits)],
           "completions": [{"id": f"f{i:03}", "userId": s.uid[w], "bookId": bid(t), "finishedAtMs": at, "source": k, "tzOffsetMinutes": 0, "finishedOn": time.strftime("%Y-%m-%d", time.gmtime(at // 1000)), "snapshot": {"title": f"Old {t}", "author": "Then", "durationSeconds": 4000.0, "genres": ["Epic"], "trackCount": 1}} for i, (w, t, at, k) in enumerate(ends)], "finishSeen": {}}
    db.execute("INSERT INTO documents (name, payload) VALUES ('reading-history', ?) ON CONFLICT (name) DO UPDATE SET payload = excluded.payload", (json.dumps(log),)); db.commit(); db.close(); s.start()

# Tokens.
MCP, MINE, FEATURE = "/api/agent/mcp", "/api/me/agent-tokens", "/api/experimental-features/agent-access"; ALL = ["library", "progress", "history", "text", "getBooks"]
say = lambda method, params=None, id=1: {"jsonrpc": "2.0", "id": id, "method": method, **({"params": params} if params is not None else {})}
for who in ("ann", "bob", "cat"): same(f"{who} sees the switch", "GET", FEATURE, key=user(who)); same(f"{who} lists while off", "GET", MINE, key=user(who))
same("connect while off", "POST", MINE, {"name": "x", "scopes": ["library"]}, user("ann")); same("ask while off", "POST", MCP, say("ping"), "olagent_x"); same("read while off", "GET", MCP)
for who in ("bob", "cat", "ann"): same(f"{who} turns it on", "PUT", FEATURE + "/enabled", {"enabled": True}, user(who))
for b in ({}, {"enabled": "x"}, "{", {"enabled": None}): same(f"switch {b}", "PUT", FEATURE + "/enabled", b, user("ann"))
for b in ({"name": "", "scopes": ["library"]}, {"name": "  \u3000", "scopes": ["library"]}, {"name": "é" * 64, "scopes": ["library"]}, {"name": "é" * 65, "scopes": ["library"]}, {"name": "a\nb", "scopes": ["library"]}, {"name": "a\u0085b", "scopes": ["library"]}, {"name": "x", "scopes": []}, {"name": "x", "scopes": ["admin"]}, {"name": "x", "scopes": ["library", "Unknown"]}, {"name": "x", "scopes": ["text", "library", "text"]}, {"name": "x"}, {"scopes": ["text"]}, {"name": "x", "scopes": "text"}, {"name": "x", "scopes": ["text"], "all": True}, "[]", "{", {"name": 5, "scopes": ["text"]}): same(f"connect {str(b)[:60]}", "POST", MINE, b, user("cat"), extra=("cache-control",))
KINDS = {"full": ("ann", ALL), "blind": ("ann", ["text", "library", "history", "getBooks"]), "bob": ("bob", ALL), "lib": ("bob", ["library"]), "none": ("ann", ["progress"])}
for n, (who, sc) in KINDS.items():
    same(f"connect {n}", "POST", MINE, {"name": n, "scopes": sc}, user(who), extra=("cache-control",)); [s.keys.__setitem__(n, s.last["token"]) for s in servers]; time.sleep(.01)
for who in ("ann", "bob"): same(f"{who}'s assistants", "GET", MINE, key=user(who))
same("counts", "GET", FEATURE, key=user("cat"))
for k in (None, "olagent_nope", user("ann"), "x"): same("a wrong key", "POST", MCP, say("ping"), k)
same("a key in the address", "POST", lambda s: MCP + "?token=" + s.keys["full"], say("ping")); same("a key as a cookie", "POST", MCP, say("ping"), h={"Cookie": "operalibre_session=olagent_x"})
same("the key opens nothing else", "GET", "/api/books", key=agent("full")); same("or here", "GET", MINE, key=agent("full"))
for m in ("GET", "PUT", "DELETE"): same(f"{m} is not offered", m, MCP, key=agent("full"))
same("with no key either", "GET", MCP)

# The protocol.
for b in ("", "{", "[]", "5", '"x"', "null", [say("ping")], {"jsonrpc": "2.0", "method": "notifications/initialized"}, {"id": 1}, {"id": None, "method": "ping"}, {"id": "a\"é", "method": "ping"}, {"id": 1.5e3, "method": "ping"}, {"id": {"a": [1]}, "method": "ping"}, {"id": 1, "method": 5}, say("nothing"), say("tools/call"), say("tools/call", {"name": "nope"}), say("tools/call", {"name": 5}), say("tools/call", []), say("tools/list", []), say("initialize"), *[say("initialize", {"protocolVersion": v}) for v in ("2025-06-18", "2024-11-05", "1999", 5)]): same(f"send {str(b)[:70]}", "POST", MCP, b, agent("full"))
for n in KINDS: same(f"{n} lists tools", "POST", MCP, say("tools/list"), agent(n))
same("a tool it may not use", "POST", MCP, say("tools/call", {"name": "get_book", "arguments": {}}), agent("none"))

# Every tool, with arguments of all kinds.
tools = [t["name"] for t in R.ask("POST", MCP, say("tools/list"), R.keys["full"])[1]["result"]["tools"]]; fine = n = failed = 0; seen = {}
words = ["Ünder", "saga", "NEW", "b", "Ann", "zola", "epic", " nia ", "", "zzz", 5, None]
def given():
    pick = {"bookId": lambda: r.choice(T + ["nope", "", 5]), "query": lambda: r.choice(words), "author": lambda: r.choice(words), "series": lambda: r.choice(words), "genre": lambda: r.choice(words), "status": lambda: r.choice(["notStarted", "inProgress", "finished", "finished", "done", ""]), "limit": lambda: r.choice([0, 1, 3, 100, 5000, -1, 2.5, "3", 2**70]), "offset": lambda: r.choice([0, 1, 7, 999, -1]),
            "since": lambda: r.choice([day(3), day(40), day(0), "2026-1-5", "2026-02-30", "2024-02-29", "x", "", 5, "2026-13-01", "+026-01-01", "2026-01-01T00", " 2026-01-01 "]), "tzOffsetMinutes": lambda: r.choice([0, 60, -300, 9999, 2**40, "x", 840, 841]), "chapter": lambda: 0, "maxCharacters": lambda: 5, "includeSpoilers": lambda: True, "store": lambda: r.choice(["audible", "libroFm", "x", 5]), "id": lambda: r.choice(["B01", " ", 5]), "includeOnServer": lambda: True}
    return pick
P = given(); USE = {"search_library": ["query", "author", "series", "genre", "status", "limit", "offset"], "get_series_progress": ["series", "limit"], "get_currently_listening": ["limit"], "get_listening_sessions": ["since", "limit"], "get_finished_books": ["since", "limit"], "get_listening_stats": ["tzOffsetMinutes"], "get_achievements": ["tzOffsetMinutes"], "find_store_books": ["query", "limit", "offset", "includeOnServer"], "get_book_onto_server": ["store", "id"]}
def run(name, args, key):
    global fine, n, failed; n += 1; mapped = lambda s: say("tools/call", {"name": name, "arguments": {**args, **({"bookId": s.books[args["bookId"]]["id"]} if args.get("bookId") in s.books else {})}}, n)
    ok = same(f"{key} {name} {args}", "POST", MCP, mapped, agent(key), True); fine += ok; out = R.last.get("result", {}); failed += out.get("isError") is True; seen[name] = seen.get(name, 0) + (out.get("isError") is False)
for key in ("full", "blind", "bob", "lib"):
    for t in T: run("get_book", {"bookId": t}, key); run("get_text_so_far", {"bookId": t}, key); run("get_chapter_notes", {"bookId": t}, key)
    for name in tools: run(name, {}, key)
for i in range(1500): name = r.choice(tools); run(name, {q: P[q]() for q in USE.get(name, ["bookId", "chapter", "maxCharacters", "includeSpoilers"]) if r.random() < .4}, r.choice(["full", "full", "blind", "bob"]))
check(f"{n} tool calls, {n - failed} with results", fine == n, n - fine); check("each tool answered, but for the two that need text", all(seen.get(t) for t in tools if t not in ("get_text_so_far", "get_chapter_notes", "get_book_onto_server")), seen)
same("arguments as a list", "POST", MCP, say("tools/call", {"name": "search_library", "arguments": []}), agent("full"))
for w in ("sessions", "completions", "stats"): same(f"the app's own {w}", "GET", f"/api/profile/{w}", key=user("ann"))

# Endings.
same("ann's assistants, now used", "GET", MINE, key=user("ann"))
own = lambda s, i: s.ask("GET", MINE, key=s.tok["ann"])[1][i]["id"]
same("bob cannot remove ann's", "DELETE", lambda s: f"{MINE}/{own(s, 0)}", key=user("bob")); same("no such assistant", "DELETE", MINE + "/nope", key=user("ann")); same("ann removes one", "DELETE", lambda s: f"{MINE}/{own(s, 0)}", key=user("ann")); same("it stops working", "POST", MCP, say("ping"), agent("none")); same("the others do not", "POST", MCP, say("ping"), agent("full"))
for i in range(9): same(f"connect another {i}", "POST", MINE, {"name": f"n{i}", "scopes": ["library"]}, user("ann"), quiet=i < 7)
for s in servers:
    for t in s.ask("GET", MINE, key=s.tok["ann"])[1][:6]: s.ask("DELETE", f"{MINE}/{t['id']}", key=s.tok["ann"])
    with concurrent.futures.ThreadPoolExecutor(16) as x: o = list(x.map(lambda i: s.ask("POST", MINE, {"name": f"m{i}", "scopes": ["library"]}, s.tok["ann"])[0], range(30)))
    left = len(s.ask("GET", MINE, key=s.tok["ann"])[1]); check(f"{s.kind}: 30 at once stop at ten", left == 10 and o.count(200) == 6 and o.count(409) == 24, (left, o))
same("bob changes the password", "POST", lambda s: f"/api/users/{s.uid['bob']}/password", {"currentPassword": PW, "newPassword": PW + "2"}, user("bob")); same("bob's still works", "POST", MCP, say("ping"), agent("bob"))
same("ann resets it", "POST", lambda s: f"/api/users/{s.uid['bob']}/password", {"newPassword": PW + "3"}, user("ann")); same("bob's stopped", "POST", MCP, say("ping"), agent("bob")); same("ann's did not", "POST", MCP, say("ping"), agent("full")); same("counts after it", "GET", FEATURE, key=user("ann"))
for s in servers: s.tok["bob"] = s.ask("POST", "/api/auth/login", {"username": "bob", "password": PW + "3"})[1]["token"]; s.keys["bob"] = s.ask("POST", MINE, {"name": "b", "scopes": ALL}, s.tok["bob"])[1]["token"]
for s in servers: s.stop(); s.start()
same("they last through a restart", "POST", MCP, say("tools/list"), agent("bob")); same("bob is removed", "DELETE", lambda s: f"/api/users/{s.uid['bob']}", key=user("ann")); same("and so is the assistant", "POST", MCP, say("ping"), agent("bob"))
same("turned off", "PUT", FEATURE + "/enabled", {"enabled": False}, user("ann")); same("asking then", "POST", MCP, say("ping"), agent("full")); same("on again", "PUT", FEATURE + "/enabled", {"enabled": True}, user("ann")); same("the old key works again", "POST", MCP, say("ping"), agent("full"))
raw = [s.db().execute("SELECT payload FROM documents WHERE name = 'agent-tokens'").fetchone()[0] for s in servers]; check("no secret is stored", all(s.keys["full"][8:] not in x for s, x in zip(servers, raw))); check("stored in the same shape", *(lambda o: (o[0] == o[1], o))([sorted(json.loads(x)["tokens"][0]) for x in raw]))
# Each reads what the other wrote: the same database under the other server.
R.stop(); B.stop(); docs = []
for s, o in ((R, B), (B, R)): db = o.db(); docs.append(db.execute("SELECT payload FROM documents WHERE name = 'agent-tokens'").fetchone()[0]); db.close()
for s, d in zip(servers, docs): other = B if s is R else R; d = d.replace(other.uid["ann"], s.uid["ann"]); db = s.db(); db.execute("UPDATE documents SET payload = ? WHERE name = 'agent-tokens'", (d,)); db.commit(); db.close(); s.start(); st = s.ask("POST", MCP, say("ping"), other.keys["full"]); check(f"{s.kind} accepts the other's token", st[0] == 200, st)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
