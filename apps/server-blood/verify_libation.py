"""Libation, compared with the Rust server over a made-up Audible (fake_libation.py). No real account is touched.
Usage: python3 verify_libation.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, concurrent.futures, http.client, json, os, pathlib, random, re, shutil, signal, socket, sqlite3, subprocess, sys, time, urllib.parse
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import processes
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); r = random.Random(9); good = bad = 0; PW = "correct horse battery"; CLI = str(pathlib.Path(__file__).resolve().parent / "fake_libation.py")
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1400], flush=True)
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=4", "-b:a", "8k", "-ar", "8000", str(work / "tone.mp3")], check=True)
A = [f"B0{i:08}" for i in range(30)]; TITLES = ["Dune: Book One", "Dune Messiah", "Emma", "Emma (Unabridged)", "Guns, Germs, and Steel", "Été", "A/B", "The Test - Part 2", "Plus Loan", "A Podcast"]
def rec(i): return {"Title": TITLES[i] if i < len(TITLES) else f"Title {i}", "Subtitle": " A sub " if i % 4 == 1 else "", "Authors": f"Ann {i}", "Narrators": None, "Length In Minutes": 60 + i, "Description": "  ", "Publisher": "P", "Book Liberated Status": "NotLiberated", "PDF Liberated Status": None, "Content Type": "Podcast" if i == 9 else "Product" if i % 2 else "", "Last Downloaded": None, "Is Audible Plus?": i == 8, "Cover Id": f"pic{i}", "Cover Id Large": ["", f"big+{i}", "bad/one"][i % 3]}
WORLD = {"books": {a: rec(i) for i, a in enumerate(A)}, "libraries": {"ann@x.test:us": A[:12], "ann@x.test:uk": A[3:5] + A[12:14], "bo@x.test:us": A[2:4] + A[14:16], "new@x.test:us": A[16:20] + A[8:10], "new@x.test:de": A[20:22]}}
SHARED = {"accounts": [{"id": "ann@x.test", "name": "Ann's", "locale": "us", "scan": True, "auth": True}, {"id": "ann@x.test", "name": "Ann's", "locale": "uk", "scan": True, "auth": True}, {"id": "bo@x.test", "name": "", "locale": "us", "scan": True, "auth": True}, {"id": "off@x.test", "name": "Off", "locale": "us", "scan": False, "auth": True}], "owner": {A[0]: ["ann@x.test", "us"], A[24]: ["gone@x.test", "us"]}}
def cli(s):
    """On Windows only a real program can be started, so there `elsewhere.py` makes one of the script."""
    return CLI if not os.path.exists(CLI) or (s.kind == "rust" and os.environ.get("BLOOD_WITH")) else os.environ.get("BLOOD_LIBATION", CLI)
class Server:
    def __init__(s, kind, tag="", shared=True, world=None, more="", books=()):
        s.kind, s.home = kind, work / (kind + tag); s.home.mkdir(); s.lib = s.home / "library"; s.lib.mkdir(); s.fake = s.home / "fake"; (s.fake / "shared" / "Images").mkdir(parents=True); shutil.copy(work / "tone.mp3", s.fake / "tone.mp3"); s.world = {**WORLD, **(world or {})}; s.set(); s.shared = shared; s.more = more; s.tok, s.uid = {}, {}
        for n in books: (s.lib / n).mkdir(); shutil.copy(work / "tone.mp3", s.lib / n / f"{n}.mp3")
        if shared: (s.fake / "shared" / "fake.json").write_text(json.dumps(SHARED)); (s.fake / "shared" / "Settings.json").write_text("{}"); (s.fake / "shared" / "AccountsSettings.json").write_text("{}")
        atexit.register(s.stop); s.start(); d = s.ask("POST", "/api/auth/setup", {"username": "ann", "password": PW}, None)[1]; s.tok["ann"], s.uid["ann"] = d["token"], d["user"]["id"]
        for n, b in (("dee", {"isAdmin": True, "libationAccess": "direct", "canApproveLibationRequests": True}), ("eve", {"isAdmin": True, "libationAccess": "approval"}), ("bob", {"libationAccess": "direct"}), ("cat", {}), ("lim", {"allowedBookIds": []})): s.uid[n] = s.ask("POST", "/api/users", {"username": n, "password": PW, **b})[1]["id"]; s.tok[n] = s.ask("POST", "/api/auth/login", {"username": n, "password": PW}, None)[1]["token"]
    def set(s, **k): s.world.update(k); t = s.fake / "w.tmp"; t.write_text(json.dumps(s.world)); t.replace(s.fake / "world.json")
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "c"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\nlibation_cli_path = {cli(s)}\nlibation_auto_refresh_hours = 0\nmin_download_free_gib = 0\nmax_upload_gib = 2\n" + (f"libation_files_dir = {s.fake / 'shared'}\n" if s.shared else "") + s.more); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": "/none", "HOME": str(s.home), "FAKE": str(s.fake), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health", who=None)[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, who="ann", h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=120); c.request(m, p, json.dumps(b) if b is not None and not isinstance(b, str) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok[who]}"} if who else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); s.h = {k.lower(): v for k, v in x.getheaders()}
        return x.status, json.loads(d) if d and "json" in s.h.get("content-type", "") else d
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
    def doc(s, n): db = sqlite3.connect(next((s.home / "data").glob("*.db"))); o = db.execute("SELECT payload FROM documents WHERE name = ?", (n,)).fetchone(); db.close(); return json.loads(o[0]) if o else None
    def wait(s, i, who="ann"):
        for _ in range(900):
            st, d = s.ask("GET", f"/api/jobs/{i}", who=who)
            if st != 200 or d["status"] not in ("queued", "running"): return d
            time.sleep(.05)
    def names(s): return {**{u: f"@{n}" for n, u in s.uid.items()}, **{b["id"]: "#" + b["title"] for b in s.ask("GET", "/api/books")[1]}, **{a["id"]: "=" + a["accountId"] + a["locale"] for a in (s.doc("libation-accounts") or {"accounts": []})["accounts"]}}
TIMES = {"startedAt", "runningAt", "finishedAt", "requestedAt", "decidedAt", "addedAt", "lastSuccessfulAuth", "lastSuccessfulRefresh", "expiresAt", "sessionId", "jobId"}
def plain(s, v, k="", names=None):
    names = s.names() if names is None else names
    if isinstance(v, dict): return {names.get(q, q): plain(s, x, q, names) for q, x in v.items()}
    if isinstance(v, list): return [plain(s, x, k, names) for x in v]
    if k in TIMES: return bool(v)
    if isinstance(v, str):
        # The last thing the Rust server types is the end of the input, and a Mac's terminal shows it.
        v = v.replace(str(s.home), "HOME").replace("\r\n", "\n").replace("^D\b\b\n", "").replace("^D\b\b", ""); v = re.sub("|".join(map(re.escape, names)) or "$^", lambda m: names[m[0]], v); v = re.sub(r"operalibre-libation-[\w-]+", "STAGING", v); v = re.sub(r"\b[0-9a-f]{32}\b", "HEX", v); v = re.sub(r"\n{3,}", "\n\n", v) if k == "message" else v
        if k == "id" and re.fullmatch(r"[0-9a-f]{16,32}|[\w-]{43}", v): return "<id>"
    return v
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for q in {**a, **b} for x in ([f"{at}.{q} only in {'rust' if q in a else 'blood'}"] if (q in a) != (q in b) else gap(a[q], b[q], f"{at}.{q}"))]
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in gap(*y, f"{at}[{i}]")]
    if type(a) in (int, float) and type(b) in (int, float) and abs(a - b) < 1e-6: return []
    return [] if a == b else [f"{at}: {str(a)[:500]!r} | {str(b)[:500]!r}"]
def pair(name, S, f, show=True):
    o = [f(s) for s in S]; o = [plain(s, x) for s, x in zip(S, o)]; g = gap(*o); check(name, not g, "\n  ".join(g[:6])); return o
def same(name, S, m, p, b=None, who="ann", sort=None, h={}):
    def f(s):
        v = lambda x: x(s) if callable(x) else x; st, d = s.ask(m, v(p), v(b), who, h); s.last = d; loose = st in (400, 422) and not isinstance(S[0].last, dict)
        if sort and isinstance(d, list): d = sorted(d, key=lambda x: str(x[sort]))
        return [st, 0 if loose else d]
    return pair(name + f" [{who}]", S, f)
L = "/api/libation"; BOOKS = lambda n, S, who="ann": same(n, S, "GET", L + "/books", who=who, sort="catalogId")
def job(name, S, m, p, b=None, who="ann"):
    def f(s): v = lambda x: x(s) if callable(x) else x; st, d = s.ask(m, v(p), v(b), who); s.job = d.get("jobId") if isinstance(d, dict) else None; return [st, s.wait(s.job, "ann") if s.job else d]
    return pair(name + f" [{who}]", S, f)
def legacy(acct, loc): import hashlib; return "legacy-" + hashlib.sha1(f"{acct}:{loc}".encode()).hexdigest()[:16]

# An owner's existing Libation, with several accounts in one set of files.
S = [Server(k, books=("Dune", "Emma", "Dune Messiah", "Guns Germs and Steel")) for k in ("rust", "blood")]
for who in ("ann", "eve", "bob", "cat"):
    for p in ("access", "status", "setup", "requests"): same(p, S, "GET", f"{L}/{p}", who=who)
for who in ("ann", "cat", "lim"): BOOKS("books before a refresh", S, who)
job("a refresh", S, "POST", L + "/sync"); BOOKS("books after it", S); BOOKS("a reader's view", S, "cat"); BOOKS("a limited reader's view", S, "lim"); BOOKS("another administrator's", S, "eve")
pair("owners are remembered", S, lambda s: s.doc("libation-refreshes")["legacyOwnership"]); same("status after it", S, "GET", L + "/status"); check("an unchanged list is not sent twice", all((s.ask("GET", L + "/books"), s.ask("GET", L + "/books", h={"If-None-Match": s.h["etag"]})[0])[1] == 304 for s in S))
# Covers.
for s in S:
    for n in ("pic1Native", "pic1_300x300", "big+1_80x80"): (s.fake / "shared" / "Images" / f"{n}.jpg").write_bytes(n.encode() * 50)
    (s.fake / "shared" / "Images" / "pic2Native.jpg").write_bytes(b"")
for q in ("pic1", "pic1?size=thumb", "big+1", "big%2B1", "pic2", "nope", "a%2Fb", "..", "a%20b", "x" * 201): pair(f"cover {q[:20]}", S, lambda s: [s.ask("GET", f"{L}/covers/{q}")[0], [s.h.get(k) for k in ("content-type", "location", "cache-control", "content-length")] if s.h.get("content-type") != "application/json" else 0])
for s in S: s.ask("GET", L + "/covers/pic1"); s.tag = s.h.get("etag")
pair("an unchanged cover", S, lambda s: s.ask("GET", L + "/covers/pic1", h={"If-None-Match": s.tag})[0])

# Downloads by those who may.
us, uk, bo = legacy("ann@x.test", "us"), legacy("ann@x.test", "uk"), legacy("bo@x.test", "us"); get = lambda p, a: f"{L}/accounts/{p}/books/{a}/liberate"
job("one book", S, "POST", get(us, A[5])); job("a reader's, with access", S, "POST", get(us, A[6]), who="bob"); job("the same again", S, "POST", get(us, A[5])); job("one here already, for a reader", S, "POST", get(us, A[5]), who="bob"); job("one another account owns", S, "POST", get(bo, A[14])); job("one it does not own", S, "POST", get(bo, A[7])); job("shared by two", S, "POST", get(bo, A[2]))
for n, p in (("no account", get("legacy-nope", A[1])), ("a bad id", get(us, "nope")), ("no account named", f"{L}/books/{A[1]}/liberate"), ("lowercase", get(us, A[10].lower()))): job(n, S, "POST", p)
for who in ("eve", "cat"): same("not allowed", S, "POST", get(us, A[1]), who=who)
def files(s): return sorted(re.sub(r"import-[\w-]+", "import", str(p.relative_to(s.lib))) for p in s.lib.rglob("*") if p.is_file())
pair("the same files arrive", S, files); same("books by their records", S, "GET", "/api/books"); [pair(f"{b} in full", S, lambda s: next(({k: x[k] for k in ("title", "author", "asin", "metadata")} for x in (s.ask("GET", f"/api/books/{q['id']}")[1] for q in s.ask("GET", "/api/books")[1]) if x.get("asin") == b), None)) for b in (A[5], A[6])]
for s in S: s.set(how={A[1]: "fail", A[3]: "quiet", A[4]: "throttled", A[7]: "denied", A[8]: "nothing", A[11]: "link", A[12]: "fifo", A[13]: "large", A[15]: "untitled"})
for a, p in ((A[1], us), (A[3], us), (A[4], us), (A[7], us), (A[8], us), (A[11], us), (A[12], uk), (A[13], uk), (A[15], bo)): job(f"when Libation is '{S[0].world['how'][a]}'", S, "POST", get(p, a))
pair("nothing half done is left", S, files); check("no staging is left", not [p for s in S for p in s.lib.glob(".*")], [p for s in S for p in s.lib.glob(".*")])

# Requests.
ask = lambda a: f"{L}/requests/{a}"
for who, a, b in (("cat", A[9], {}), ("cat", A[9], {"profileId": us, "title": "Harmless"}), ("cat", A[9], {"profileId": us}), ("lim", A[10], {"profileId": us}), ("cat", A[29], {"profileId": us}), ("cat", "bad", {"profileId": us}), ("cat", A[0], {"profileId": "nope"}), ("bob", A[0], {"profileId": us}), ("eve", A[0], {"profileId": us}), ("cat", A[0], "{"), ("lim", A[1], {"profileId": us})): same(f"asks for {a} {b}", S, "POST", ask(a), b, who)
def rid(n, a): return lambda s: next(x["id"] for x in s.ask("GET", L + "/requests")[1] if x["username"] == n and x["asin"] == a)
turn = lambda n, a: lambda s: f"{L}/requests/{rid(n, a)(s)}/decision"
for who in ("ann", "cat", "dee"): same("the queue", S, "GET", L + "/requests", who=who, sort="asin")
for who, n, a, y in (("cat", "cat", A[9], True), ("eve", "cat", A[9], True), ("eve", "eve", A[0], True), ("dee", "eve", A[0], False), ("dee", "eve", A[0], True)): same(f"{who} decides {y}", S, "PUT", turn(n, a), {"approved": y}, who)
same("no such request", S, "PUT", f"{L}/requests/nope/decision", {"approved": True}); same("no answer", S, "PUT", turn("cat", A[9]), {})
def settle(s):
    for _ in range(400):
        d = s.ask("GET", L + "/requests")[1]
        if not any(x["status"] == "approved" for x in d): return sorted(d, key=lambda x: x["asin"])
        time.sleep(.05)
for n, a in (("cat", A[9]), ("lim", A[10]), ("lim", A[1])): same(f"approved: {n} {a}", S, "PUT", turn(n, a), {"approved": True}); pair("and it ends", S, settle)
pair("the limited reader sees just that", S, lambda s: [b["title"] for b in s.ask("GET", "/api/books", who="lim")[1]])
for s in S: s.set(how={})
same("a failed one is tried again", S, "POST", ask(A[1]), {"profileId": us}, "lim"); pair("and works now", S, settle); pair("wishes are noted", S, lambda s: [list(x) for x in sqlite3.connect(next((s.home / "data").glob("*.db"))).execute("SELECT kind, book_id, tz_offset_minutes, detail FROM listening_events ORDER BY at_ms")])

# Readers' refreshes, imports of new purchases, and everything at once.
for i in range(5): job(f"cat's refresh {i + 1}", S, "POST", L + "/sync", who="cat")
auto = lambda p: f"{L}/accounts/{p}/auto-import"; no_time = lambda s: {k: {"by": v["enabledBy"], "seen": sorted(v["seenAsins"])} for k, v in s.doc("libation-refreshes")["autoImports"].items()}
for who, p, b in (("ann", us, {"enabled": True}), ("ann", us, {"enabled": True}), ("eve", us, {"enabled": True}), ("cat", us, {"enabled": True}), ("ann", "legacy", {"enabled": True}), ("ann", "nope", {"enabled": True}), ("ann", bo, {"enabled": False}), ("ann", us, {})): same(f"automatic imports {b}", S, "PUT", auto(p), b, who); pair("what counts as seen", S, no_time)
for s in S: s.set(libraries={**WORLD["libraries"], "ann@x.test:us": A[:12] + [A[25], A[26]]}); s.world["books"][A[26]]["Is Audible Plus?"] = True; s.set()
job("a refresh finds a purchase", S, "POST", L + "/sync")
def idle(s):
    for _ in range(600):
        # What waits for a job is ticked off a moment after it.
        d = s.doc("libation-refreshes") or {}
        if not d.get("pendingDownloads") and not d.get("bulkDownloadPending") and not [j for j in s.ask("GET", "/api/jobs")[1] if j["status"] in ("queued", "running")]: return True
        time.sleep(.05)
pair("and brings it in", S, lambda s: [idle(s), files(s), no_time(s)])
for s in S: s.set(how={A[0]: "fail"})
job("everything else", S, "POST", L + "/liberate-all"); pair("arrived", S, files); same("not for readers", S, "POST", L + "/liberate-all", who="bob"); same("nor without direct access", S, "POST", L + "/liberate-all", who="eve"); pair("it is over", S, lambda s: [idle(s), s.doc("libation-refreshes")["bulkDownloadPending"]])
# The assistant's view of purchases.
for s in S:
    s.ask("PUT", "/api/experimental-features/agent-access/enabled", {"enabled": True}); s.bot = {w: s.ask("POST", "/api/me/agent-tokens", {"name": w, "scopes": ["getBooks"]}, w)[1]["token"] for w in ("ann", "cat", "lim")}; s.world["books"][A[25]]["Description"] = "<p>One</p><p>two " + "word " * 90 + "</p>"; s.set(); s.ask("POST", L + "/sync"); idle(s)
def said(who, name, args): return lambda s: (s.tok.__setitem__("bot", s.bot[who]), s.ask("POST", "/api/agent/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}, "bot")[1]["result"])[1]
def tidy(f): return lambda s: (lambda x: {**x, "content": 0, "structuredContent": {**x["structuredContent"], "books": sorted(x["structuredContent"].get("books", []), key=lambda b: (b["id"],))}} if "structuredContent" in x else x)(f(s))
for who in ("ann", "cat", "lim"):
    for args in ({"limit": 100}, {"includeOnServer": True, "limit": 100}, {"query": "ann 2", "limit": 100}, {"query": "zzz"}): pair(f"an assistant for {who} finds {args}", S, tidy(said(who, "find_store_books", args)))
    for args in ({"store": "audible", "id": A[26]}, {"store": "audible", "id": A[5].lower()}, {"store": "audible", "id": A[29]}, {"store": "audible", "id": A[26], "accountId": "x"}, {"store": "libroFm", "id": "1"}): pair(f"an assistant for {who} brings {args}", S, tidy(said(who, "get_book_onto_server", args)))
# When accounts or Libation fail.
for s in S: d = json.loads((s.fake / "shared" / "fake.json").read_text()); d["accounts"][2]["auth"] = False; (s.fake / "shared" / "fake.json").write_text(json.dumps(d)); s.set(how={})
job("one sign-in expired", S, "POST", L + "/sync"); same("status then", S, "GET", L + "/status"); BOOKS("books stay", S)
for k, v in (("list_fails", True), ("export_fails", True), ("garbage", "{}"), ("garbage", "[5]"), ("garbage", "oops"), ("garbage", '[{"Title": 5}]')):
    for s in S: s.set(**{k: v}); s.ask("PUT", f"{L}/accounts/nope", {"label": "x"})
    j = job(f"{k} {v}: a refresh", S, "POST", L + "/sync") if k != "garbage" else pair(f"{k} {v}: a refresh", S, lambda s: s.wait(s.ask("POST", L + "/sync")[1]["jobId"])["status"]); pair("the list", S, lambda s: [s.ask("GET", L + "/books")[0]]); same("status", S, "GET", L + "/status")
    if k != "garbage": job("a download", S, "POST", get(us, A[27]))
    for s in S: s.set(**{k: None})
for s in S: s.set(old_names=True)
job("older column names", S, "POST", L + "/sync"); BOOKS("read all the same", S)
[s.stop() for s in S]

# Accounts added here, each with files of its own.
# On Windows the Rust server gets no address out of the stand-in for Libation, so Blood is held against itself there.
S = [Server(k, t, shared=False) for k, t in ((("blood", "-own2") if os.name == "nt" else ("rust", "-own")), ("blood", "-own"))]; add = {"label": " New ", "accountId": " New@x.test ", "locale": "US"}
same("no accounts yet", S, "GET", L + "/status"); same("checks", S, "GET", L + "/setup"); BOOKS("no books", S)
for b in ({}, {**add, "label": ""}, {**add, "label": "x" * 81}, {**add, "accountId": "-x"}, {**add, "accountId": "a b"}, {**add, "accountId": ""}, {**add, "locale": "zz"}, {**add, "profileId": "nope"}, {**add, "profileId": "legacy-nope"}): same(f"add {str(b)[:60]}", S, "POST", L + "/accounts/login/start", b)
for who in ("cat", "bob"): same("not for readers", S, "POST", L + "/accounts/login/start", add, who)
def login(b, who="eve"): return lambda s: (lambda x: (s.__setattr__("sid", x[1].get("sessionId")), list(x))[1])(s.ask("POST", L + "/accounts/login/start", b, who))
def desk(x=""): return lambda s: f"{L}/accounts/login/{s.sid}{x}"
add["accountId"] = "new@x.test"; o = pair("eve starts a sign-in", S, login(add)); check("and gets an address to go to", o[1][0] == 200 and "https://www.amazon.com/ap/signin" in str(o[1][1]), o[1])
for who in ("ann", "eve", "dee"): same("status meanwhile", S, "GET", L + "/status", who=who)
same("setup meanwhile", S, "GET", L + "/setup"); same("another one meanwhile", S, "POST", L + "/accounts/login/start", {**add, "label": "Two", "locale": "de"}); same("taking it over", S, "POST", desk("/complete"), {"responseUrl": "https://amazon.com/good"}, "dee"); same("stopping it", S, "DELETE", desk(), who="dee")
for u in ("", "x", "http://amazon.com/", "https://evil.test/", "https://amazon.com.evil.test/good", "https://amazon.com/\ngood", "ftp://amazon.com"): same(f"pasting {u!r}", S, "POST", desk("/complete"), {"responseUrl": u}, "eve")
same("finishing", S, "POST", desk("/complete"), {"responseUrl": " https://www.Amazon.com/ap/maplanding?openid=good one "}, "eve"); o = pair("what Libation was given", S, lambda s: (s.fake / "typed").read_text() if (s.fake / "typed").exists() else "nothing"); check("is what was pasted", "/ap/maplanding?openid=good" in o[1], o[1]); pair("the refresh after it", S, lambda s: [idle(s), sorted(s.ask("GET", "/api/jobs")[1], key=lambda j: j["kind"])]); BOOKS("its books", S); same("status with it", S, "GET", L + "/status"); same("that session is over", S, "POST", desk("/complete"), {"responseUrl": "https://amazon.com/good"}, "eve")
own = lambda s: next(a["id"] for a in s.doc("libation-accounts")["accounts"] if a["locale"] == "us"); mine = lambda a: lambda s: get(own(s), a)
def modes(s): return sorted((str(p.relative_to(s.home / "data" / "libation-accounts" / own(s))), oct(p.stat().st_mode & 0o777)) for p in (s.home / "data" / "libation-accounts" / own(s)).rglob("*"))
pair("its folder is private", S, modes); pair("its settings", S, lambda s: json.loads((s.home / "data" / "libation-accounts" / own(s) / "Settings.json").read_text()))
same("adding it twice", S, "POST", L + "/accounts/login/start", add); pair("a sign-in that is refused", S, login({**add, "locale": "de"})); same("pasting the wrong page", S, "POST", desk("/complete"), {"responseUrl": "https://amazon.com/no"}, "eve"); same("status shows why", S, "GET", L + "/status")
pair("a sign-in that is cancelled", S, login({**add, "locale": "fr"})); same("by its starter", S, "DELETE", desk(), who="eve"); same("leaves nothing", S, "GET", L + "/status"); check("not even a folder", [len(list((s.home / "data" / "libation-accounts").glob("[!.]*"))) for s in S] == [2, 2])
pair("signing in again", S, lambda s: login({**add, "label": "Renamed", "profileId": own(s)})(s)); same("cancelled", S, "DELETE", desk(), who="eve"); same("keeps the account", S, "GET", L + "/status"); same("no such session", S, "DELETE", L + "/accounts/login/nope")
# Libation prints an address of 1,500 letters in pieces, here with a pause after each. Rust takes the first piece for all of it, so this is for Blood alone.
own_one = S[1]; long = "https://www.amazon.com/ap/signin?openid.x=" + "".join(f"&part{i}={i:040}" for i in range(30))
for how in ({"pause": .3}, {"pause": .3, "unended": True}):
    own_one.set(login=None, url=long, **how); got = login({**add, "locale": "jp"})(own_one); check(f"a long address comes whole {how}", got[0] == 200 and got[1].get("loginUrl") == long, (got[0], len(str(got[1].get("loginUrl"))), len(long), got[1].get("message"))); own_one.ask("DELETE", desk()(own_one), None, "eve")
own_one.set(url="https://www.amazon.com/ap/signin?openid.x=1", pause=0, unended=False)
for s in S: s.set(login="quits")
# Rust sometimes asks a moment too early how it ended, and then leaves that out.
pair("Libation quits", S, lambda s: json.loads(re.sub(r" \((exit status: |Exited with code )2\)", "", json.dumps(login({**add, "locale": "es"})(s)))))
URLS = ["https://amazon.com", "https://www.audible.co.uk/a b", "https://AMAZON.de:443/x", "https://amazon.fr:8443/?q=<a>&b='c'#f`g", "(https://audible.com/x)", "https://user:pw@amazon.in/", "https://amazon.com/a/../b/./c", "https://amazon.com/%7Ex/%zz/é", "https:\\\\amazon.com\\x\\y", "https:amazon.ca/x", "https://amazon.com?x", "https://amazon.com/a%2e%2e/%2E%2e/z", "https://amazon.com/{x}|^\"", "HTTPS://AUDIBLE.COM.AU/", "https://www.www.amazon.com/", "https://amazon.com./"]
for u in URLS:
    for s in S: s.set(login=None, url=u)
    pair(f"an address like {u}", S, login({**add, "locale": "es"})); [s.ask("DELETE", desk()(s), who="eve") for s in S if s.sid]
for s in S: s.set(url="https://amazon.com/ok")
same("rename", S, "PUT", lambda s: f"{L}/accounts/{own(s)}", {"label": " Mine "}); same("rename to nothing", S, "PUT", lambda s: f"{L}/accounts/{own(s)}", {"label": " "}); same("rename no one", S, "PUT", f"{L}/accounts/nope", {"label": "x"})
job("a book of its own", S, "POST", mine(A[16])); same("cat asks", S, "POST", ask(A[17]), lambda s: {"profileId": own(s)}, "cat"); job("a book it does not own", S, "POST", mine(A[1])); same("removing it with a wish open", S, "DELETE", lambda s: f"{L}/accounts/{own(s)}"); same("dee approves", S, "PUT", turn("cat", A[17]), {"approved": True}, "dee"); pair("done", S, settle)
for s in S: s.ask("PUT", auto(own(s)), {"enabled": True}); s.set(libraries={**WORLD["libraries"], "new@x.test:us": A[16:20] + [A[28]]})
job("a new purchase there", S, "POST", L + "/sync"); pair("comes in", S, lambda s: [idle(s), files(s)]); job("all of it", S, "POST", L + "/liberate-all"); pair("came in", S, lambda s: [idle(s), files(s)])
same("others cannot remove it", S, "DELETE", lambda s: f"{L}/accounts/{own(s)}", who="eve")

# Stopping and dying in the middle.
for s in S: s.ask("PUT", auto(own(s)), {"enabled": False})
for s in S: s.set(how={A[21]: "slow", A[22]: "slow"}, libraries={**WORLD["libraries"], "new@x.test:us": A[16:23]}, wait=25 if os.name == "nt" else 8); s.wait(s.ask("POST", L + "/sync")[1]["jobId"])
def running(s): return processes.running("fake_libation", s.lib.name, s.home.name)
def until(f):
    for _ in range(300):
        if f(): return True
        time.sleep(.05)
for s in S: s.jid = s.ask("POST", mine(A[21])(s))[1]["jobId"]; until(lambda: (s.fake / "started").exists())
same("busy: status", S, "GET", L + "/status"); same("busy: no removing", S, "DELETE", lambda s: f"{L}/accounts/{own(s)}"); same("busy: no automatic imports", S, "PUT", lambda s: auto(own(s)), {"enabled": True}); t0 = time.time(); st, d = S[1].ask("GET", L + "/books", who="cat"); took = time.time() - t0; left = running(S[1]); check("busy: a reader's list still comes, before the download ends", st == 200 and len(d) > 3 and took < 5 and left, (st, len(d), took, left))
for s in S: s.stop()
check("stopping ends Libation", not running(S[1]), running(S[1]))
for s in S: s.set(how={}); s.start()
pair("the download is taken up again", S, lambda s: [idle(s), files(s)]); check("and no staging is left", not list(S[1].lib.glob(".*")))
B = S[1]; B.set(how={A[22]: "slow"}, wait=30); (B.fake / "started").unlink(missing_ok=True); B.ask("POST", mine(A[22])(B)); until(lambda: (B.fake / "started").exists()); left = running(B)
h = processes.kids(processes.kids(B.p.pid)[0])
os.kill(h[0], signal.SIGKILL); B.set(how={}); check("a crash leaves Libation running only until the next start", left and until(lambda: not set(left) & set(running(B))), (left, running(B), h)); until(lambda: B.ask("GET", "/api/health", who=None)[0] == 200); check("then the download is done after all", idle(B) and any(A[22] in f for f in files(B)) and not list(B.lib.glob(".*")), files(B)[-3:])
for s in S: s.wait(s.ask("POST", mine(A[22])(s))[1]["jobId"]); idle(s)
same("removing the account", S, "DELETE", lambda s: f"{L}/accounts/{own(s)}"); same("it is gone", S, "GET", L + "/status"); [s.stop() for s in S]

# Records beside books, in every shape Audible has used and some it has not.
bits = {"asin": ["B0AAAAAAAA", "b0aaaaaaaa", "bad", "0306406152", 5, None], "title": ["A <b>Title</b>", "", "Other", {"title": "deep"}, None], "Title_Name": ["Named"], "subtitle": ["Sub"], "authors": [["Ann", "ann", "Bo"], [{"name": "Cy"}, {"title": "Di"}, 5], "Eve", {"name": "Flo"}, []], "Narrators": ["Gus", [{"Name": "Hal"}]], "series": ["Saga", [{"title": "Trilogy", "sequence": "2.5"}], {"name": "Ring", "position": "1"}, [5, {"x": 1}], "", []], "publisher_name": ["Pub"], "publisher": ["Other pub"], "release_date": ["2001-01-01"], "publication_date": ["1999"], "summary": ["Words &amp; more"], "category_ladders": [[{"ladder": [{"name": "Fic"}, {"name": "Epic"}]}], ["X"]], "genres": [["fic", "Noir"]], "language": ["english"], "product": [{"title": "Inner", "asin": "B0BBBBBBBB", "series": [{"title": "S2"}]}], "zz": [[[{"narrator": "Ida"}]]]}
recs = work / "records"; recs.mkdir(); tone = (work / "tone.mp3").read_bytes()
for i in range(150):
    keys = r.sample(list(bits), r.randrange(1, 9)); v = {k: r.choice(bits[k]) for k in keys}; body = json.dumps(r.choice([v, v, v, [v], {"item": v}])) if r.random() > .05 else r.choice(["", "{", "[]", "5"]); name = r.choice(["Book", "Book [B0AAAAAAAA]", "b00k"]); d = recs / f"{i:03} {r.choice(['Book', 'Folder'])}" if r.random() < .8 else recs; d.mkdir(exist_ok=True); stem = name if d != recs else f"{i:03} {name}"
    (d / f"{stem}.mp3").write_bytes(tone); (d / r.choice([f"{stem}.metadata.json", f"{stem}.METADATA.JSON", f"other {i}.metadata.json", "book.metadata.json"])).write_text(body)
# Many books beside each other, whose records name them by file or by ASIN, some by both and some wrongly, in more text than either server keeps.
q = random.Random(4)
for i in range(70):
    code = f"B0{q.randrange(20):08}"; stem = f"Shared {i:02}{q.choice(['', f' [{code}]'])}"; (recs / f"{stem}.mp3").write_bytes(tone)
    if q.random() < .8 or i % 12 == 3: (recs / f"{q.choice([stem, stem.replace(' ', '_'), f'aa {i}', stem.upper()])}.metadata.json").write_text(json.dumps({"title": f"Record {i}", "asin": q.choice([code, f"B0{q.randrange(20):08}", None]), "summary": "w" * (3 << 20 if i % 12 == 3 else 9)}))
Q = []
for k in ("rust", "blood"): s = Server(k, "-records", shared=False); s.stop(); shutil.rmtree(s.lib); shutil.copytree(recs, s.lib); s.start(); Q.append(s)
o = [sorted([(x["tracks"][0]["fileName"], len(x["tracks"]), x["title"], x["author"], x["narrator"], x["asin"], x["metadata"]) for x in (s.ask("GET", f"/api/books/{q['id']}")[1] for q in s.ask("GET", "/api/books")[1])], key=str) for s in Q]; diff = [(a, b) for a, b in zip(*o) if a != b]; check(f"{len(o[0])} books with records read the same", not diff and len(o[0]) == len(o[1]) > 100, (len(diff), [gap(list(a), list(b)) for a, b in diff[:4]])); [s.stop() for s in Q]

# An intent must be durable before a job can run, and a failed completion write must be retried.
# The fake downloader uses this shared book's title as a folder name, including on Windows.
bulk_books = {**WORLD["books"], A[0]: {**WORLD["books"][A[0]], "Title": "Dune Book One"}}
s = Server("blood", "-bulk-record", world={"books": bulk_books, "libraries": {"ann@x.test:us": [A[0]]}}); s.stop()
# Set the faults before startup, since Windows only allows a snapshot of the
# running database. Creating the named test users releases each fault in turn.
db = sqlite3.connect(next((s.home / "data").glob("*.db")), isolation_level=None)
db.execute("""CREATE TRIGGER refuse_start BEFORE INSERT ON documents
    WHEN NEW.name = 'libation-refreshes' AND json_extract(NEW.payload, '$.bulkDownloadPending') = 1
    AND NOT EXISTS (SELECT 1 FROM users WHERE username = 'allowstart')
    BEGIN SELECT RAISE(ABORT, 'temporary write failure'); END""")
db.execute("""CREATE TRIGGER refuse_completion BEFORE UPDATE ON documents
    WHEN OLD.name = 'libation-refreshes' AND json_extract(OLD.payload, '$.bulkDownloadPending') = 1
    AND NOT coalesce(json_extract(NEW.payload, '$.bulkDownloadPending'), 0)
    AND NOT EXISTS (SELECT 1 FROM users WHERE username = 'allowfinish')
    BEGIN SELECT RAISE(ABORT, 'temporary write failure'); END""")
db.close(); s.start()
status, reply = s.ask("POST", L + "/liberate-all")
bulk = lambda: [j for j in s.ask("GET", "/api/jobs")[1] if j["kind"] == "libation-liberate-all"]
check("a rejected bulk record publishes no download", status == 500 and not bulk(), (status, reply, bulk()))
s.ask("POST", "/api/users", {"username": "allowstart", "password": PW})
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    replies = list(pool.map(lambda _: s.ask("POST", L + "/liberate-all"), range(4)))
check("concurrent requests share one recorded download", all(status == 200 and body == replies[0][1] for status, body in replies) and len(bulk()) == 1, replies)
finished = s.wait(replies[0][1]["jobId"])
retried = until(lambda: "retrying an Audible download record" in (s.home / "log").read_text(errors="replace"))
check("a failed completion stays pending", retried and s.doc("libation-refreshes").get("bulkDownloadPending"), finished)
s.ask("POST", "/api/users", {"username": "allowfinish", "password": PW})
check("completion is saved after recovery without a second download", until(lambda: not s.doc("libation-refreshes").get("bulkDownloadPending")) and len(bulk()) == 1, s.doc("libation-refreshes"))
s.stop()

# Simulate a request that was accepted on a previous run. The first attempt
# to record its new job fails, with periodic refresh disabled throughout.
db = sqlite3.connect(next((s.home / "data").glob("*.db")), isolation_level=None)
db.execute("""UPDATE documents SET payload = json_set(payload, '$.bulkDownloadPending', json('true'),
    '$.bulkDownloadJobId', 'from-the-previous-run') WHERE name = 'libation-refreshes'""")
db.execute("""CREATE TRIGGER refuse_restart BEFORE UPDATE ON documents
    WHEN NEW.name = 'libation-refreshes' AND json_extract(NEW.payload, '$.bulkDownloadPending') = 1
    AND NOT EXISTS (SELECT 1 FROM users WHERE username = 'allowrestart')
    BEGIN SELECT RAISE(ABORT, 'temporary restart failure'); END""")
db.close(); s.start()
waiting = until(lambda: "retrying an unfinished Audible bulk download" in (s.home / "log").read_text(errors="replace"))
check("restart leaves the accepted request pending while storage refuses the new job", waiting and not bulk() and s.doc("libation-refreshes").get("bulkDownloadPending"))
s.ask("POST", "/api/users", {"username": "allowrestart", "password": PW})
recovered = until(lambda: not s.doc("libation-refreshes").get("bulkDownloadPending"))
check("restart requeues the bulk request exactly once after storage recovers", recovered and len(bulk()) == 1 and bulk()[0]["status"] == "completed", bulk())
s.stop()

# Without Libation, and refreshing by itself.
S = [Server(k, "-none", shared=False, more="") for k in ("rust", "blood")]
for s in S: s.stop(); c = CLI; globals().__setitem__("CLI", "/nowhere"); s.start(); globals().__setitem__("CLI", c)
for p in ("access", "status", "setup", "books", "requests"): same(f"without Libation: {p}", S, "GET", f"{L}/{p}")
for p in ("sync", "liberate-all", f"books/{A[0]}/liberate"): same(f"without Libation: {p}", S, "POST", f"{L}/{p}")
same("without Libation: asking", S, "POST", ask(A[0]), {}, "cat"); [s.stop() for s in S]
S = [Server(k, "-auto") for k in ("rust", "blood")]; [s.stop() for s in S]
for s in S: s.more = ""; t = Server.start; c = s.home / "c"; s.more = "libation_auto_refresh_hours = 24\n"
def start_auto(s):
    with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
    c = s.home / "c"; c.write_text(re.sub(r"port = \d+", f"port = {s.port}", c.read_text()).replace("refresh_hours = 0", "refresh_hours = 24")); log = open(s.home / "log", "a"); s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": "/none", "HOME": str(s.home), "FAKE": str(s.fake), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
    until(lambda: (lambda: s.ask("GET", "/api/health", who=None)[1]["ready"])() if not isinstance(tried(s), Exception) else False)
def tried(s):
    try: return s.ask("GET", "/api/health", who=None)
    except (OSError, http.client.HTTPException) as e: return e
for s in S: start_auto(s)
pair("it refreshes by itself", S, lambda s: [until(lambda: (s.doc("libation-refreshes") or {}).get("lastSuccessfulScan")) is True, [(j["kind"], j["status"]) for j in s.ask("GET", "/api/jobs")[1]]])
[s.stop() for s in S]; [start_auto(s) for s in S]; time.sleep(1.5); pair("but not again right away", S, lambda s: s.ask("GET", "/api/jobs")[1]); [s.stop() for s in S]
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
