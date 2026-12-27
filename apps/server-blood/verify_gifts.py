"""Book gifts: the owner's switch and setup, what can be given, gifts a Rust server made that Blood takes over, cleaning
up at the broker, and Cloudflare, with stand-ins on this machine for the broker and for Cloudflare.
Usage: python3 verify_gifts.py PATCHED_RUST_SERVER BLOOD_SERVER GIFTPROBE SCRATCH_DIR
The Rust server is the one in rust-gifts, which accepts a broker at http://127.0.0.1 and OPERALIBRE_TEST_CLOUDFLARE. Everything
runs in a network of its own that holds only this machine, so nothing can reach the internet, not even by UDP."""
import os, sys
if os.environ.get("OPL_ALONE") != "1": os.environ["OPL_ALONE"] = "1"; os.execvp("unshare", ["unshare", "-rn", "sh", "-c", 'ip link set lo up && ip link add own0 type dummy && ip addr add 10.77.0.1/32 dev own0 && ip link set own0 up multicast on && ip route add 224.0.0.0/4 dev own0 && exec "$@"', "sh", sys.executable, *sys.argv])
import atexit, collections, contextlib, copy, hashlib, hmac, http.client, http.server, json, pathlib, random, re, shutil, socket, sqlite3, subprocess, threading, time, zipfile
import mutagen.id3 as id3
from processes import kids
rust, blood, probe = map(os.path.abspath, sys.argv[1:4]); work = pathlib.Path(sys.argv[4]).resolve(); work.mkdir(parents=True); r = random.Random(7); good = bad = 0; PW = "correct horse battery"
assert b"OPERALIBRE_TEST_CLOUDFLARE" in pathlib.Path(rust).read_bytes(), "the Rust server is not the patched one"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1500], flush=True)
SECRET, OTHER, TURN = "owner-supplied-test-secret-0123456789", "a-different-owner-secret-0123456789abc", "owner-turn-rest-secret-0123456789012345"
CF, ACCOUNT, RELAY = "cloudflare-test-token-0123456789abcdef", "0123456789abcdef0123456789abcdef", "private-relay-key-for-fixture"

class Quiet(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def reply(s, code, body=b"", **h):
        s.send_response(code); [s.send_header(k.replace("_", "-"), v) for k, v in h.items()]; code != 204 and s.send_header("content-length", str(len(body))); s.end_headers(); s.wfile.write(body)
    def do_POST(s): s.server.owner.answer(s, s.rfile.read(int(s.headers.get("content-length") or 0)))
    do_GET = do_PUT = do_POST
class Stand:
    def __init__(s): s.http = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Quiet); s.http.daemon_threads = True; s.http.handle_error = lambda *a: None; s.http.owner = s; s.port = s.http.server_port; threading.Thread(target=s.http.serve_forever, daemon=True).start()
class Broker(Stand):
    """The rules of share-broker/src: reservations, capabilities, rooms."""
    def __init__(s): s.rooms, s.seen, s.mood, s.lock = {}, [], "", threading.Lock(); super().__init__(); s.origin = f"http://127.0.0.1:{s.port}"
    def sign(s, claim): p = json.dumps(claim, separators=(",", ":")); return {"payload": p, "signature": hmac.new(b"s" * 32, p.encode(), hashlib.sha256).hexdigest()}
    def answer(s, h, raw):
        with s.lock:
            action, _, room = h.path[1:].partition("/"); owner = h.headers.get("authorization") == f"Bearer {SECRET}"
            try: body = json.loads(raw)
            except ValueError: body = None
            if action not in ("poll", "session"): s.seen.append((action, room, owner, body))
            if s.mood == "down": return h.reply(503)
            if s.mood == "redirect": return h.reply(302, location=f"{s.origin}/elsewhere")
            if s.mood == "cut": h.wfile.write(b"HTTP/1.1 204 No"); h.close_connection = True; return
            if s.mood == "rubbish": h.wfile.write(b"\xff\x00" * 3000); h.close_connection = True; return
            if s.mood == "no reserve" and action in ("reserve", "cleanup"): return h.reply(503)
            js = lambda v: h.reply(200, json.dumps(v).encode(), content_type="application/json")
            if action in ("issue", "reserve", "cleanup", "preview-put") and not owner: return h.reply(401)
            if action == "issue": return js(s.sign({k: body[k] for k in ("room", "role", "nonce", "expiresAt", "previousNonce") if k in body}))
            x = s.rooms.setdefault(room, {})
            if action in ("reserve", "cleanup"):
                if not isinstance(body, dict) or not re.fullmatch(r"[\w-]{43}", str(body.get("reservationId"))) or type(body.get("expiresAt")) is not int: return h.reply(400)
                mine = x.get("reservation") == body
                if action == "reserve":
                    if x.get("revoked") or (x.get("reservation") and not mine): return h.reply(409)
                    x["reservation"] = body; return h.reply(204)
                if not mine: return h.reply(403)
                x["revoked"] = True; return h.reply(204)
            if x.get("revoked"): return h.reply(403)
            if action == "preview-put": x["preview"] = body; return h.reply(204)
            if action == "claim": x["claim"] = body["payload"]; return h.reply(204)
            if action == "resume": x["claim"] = body["nextPayload"]; x["n"] = x.get("n", 0) + 1; return h.reply(204, x_signaling_generation=str(x["n"]))
            if x.get("claim") != body["payload"]: return h.reply(403)
            return js({"generation": x.get("n", 0)} if action == "session" else [])
    def told(s): t, s.seen = s.seen, []; return t
class Cloud(Stand):
    """Cloudflare's API, as far as an installation uses it."""
    def __init__(s): s.reset(); super().__init__()
    def reset(s, **k): s.seen, s.name, s.installed, s.accounts, s.special, s.reject = [], None, False, [{"id": ACCOUNT, "name": "Home"}], {}, False; [setattr(s, a, b) for a, b in k.items()]
    def answer(s, h, raw):
        path = h.path.removeprefix("/client/v4"); m = h.command; body = raw.decode("utf-8", "replace"); s.seen.append((m, path, h.headers.get("content-type", "").split(";")[0], body))
        ok = lambda v: h.reply(200, json.dumps({"success": True, "errors": [], "result": v}).encode()); no = lambda c, code, why: h.reply(c, json.dumps({"success": False, "errors": [{"code": code, "message": why}]}).encode())
        if path in s.special: code, text = s.special[path]; return h.reply(code, text)
        if "generate-ice-servers" in path:
            if s.reject: return h.reply(403)
            return h.reply(200, json.dumps({"iceServers": [{"urls": ["stun:stun.cloudflare.com:3478"]}, {"urls": ["turn:turn.cloudflare.com:3478?transport=udp", "turns:turn.cloudflare.com:443?transport=tcp"], "username": "temporary", "credential": "temporary-password"}]}).encode())
        if h.headers.get("authorization") != f"Bearer {CF}": return no(403, 10000, "Authentication error")
        a = f"/accounts/{ACCOUNT}/workers"
        if path.startswith("/accounts?"): return ok(s.accounts)
        if (m, path) == ("POST", f"/accounts/{ACCOUNT}/calls/turn_keys"): return ok({"uid": ACCOUNT, "secret": RELAY})
        if path == f"{a}/subdomain":
            if m == "PUT": s.name = json.loads(body)["subdomain"]; return ok({"subdomain": s.name})
            return ok({"subdomain": s.name}) if s.name else no(404, 10007, "There is no subdomain")
        if path == f"{a}/scripts": return ok([{"id": "operalibre-share-broker", "migration_tag": "v1"}] if s.installed else [{"id": "another"}])
        if path == f"{a}/scripts/operalibre-share-broker" and m == "PUT":
            if s.installed and "new_sqlite_classes" in body: return no(400, 10074, "Migration tag precondition failed")
            s.installed = True; return ok({"id": "x"})
        if path == f"{a}/scripts/operalibre-share-broker/subdomain": return ok({"enabled": True})
        return no(404, 7003, "No route for that URI")
broker, cloud = Broker(), Cloud()

# A small library. Both servers read the same one, so ids are the same.
lib = work / "library"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=6", "-b:a", "8k", "-ar", "8000", str(work / "t.mp3")], check=True); subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", str(work / "c.png")], check=True)
def track(p, album, title, chapters=(), cover=False, note=None, **o):
    p.parent.mkdir(parents=True, exist_ok=True); shutil.copy(work / "t.mp3", p); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=album)); t.add(id3.TIT2(encoding=3, text=title)); t.add(id3.TPE1(encoding=3, text=o.get("author", "Ann Author")))
    for k, v in {"TPUB": o.get("publisher"), "TLAN": o.get("lang"), "TCON": o.get("genre"), "TDRC": o.get("date")}.items():
        if v: t.add(getattr(id3, k)(encoding=3, text=v))
    if note: t.add(id3.COMM(encoding=3, lang="eng", desc="", text=note))
    if cover: t.add(id3.APIC(encoding=3, mime="image/png", type=3, desc="", data=(work / "c.png").read_bytes()))
    for i, (n, a, b) in enumerate(chapters): t.add(id3.CHAP(element_id=f"c{i}", start_time=a, end_time=b, start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=n)]))
    t.save(p)
WORDS = ["The river ran past the old stone wall.", "Nobody had seen the lantern since winter.", "She said nothing, and the meadow was quiet again.", "Bees drifted over the clover in the heat."]
def epub(p):
    with zipfile.ZipFile(p, "w") as z:
        z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile full-path='o.opf'/></rootfiles></container>"); z.writestr("o.opf", "<package><metadata/><manifest><item id='c' href='c.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='c'/></spine></package>"); z.writestr("c.xhtml", "<html><body>" + "".join(f"<p>{w}</p>" for w in WORDS * 40) + "</body></html>")
def sync(p): p.write_text(json.dumps({"version": 2, "mappingRevision": 1, "precision": "sentence", "generator": "echogarden", "fragments": [{"startSeconds": i * 1.5, "endSeconds": i * 1.5 + 1.4, "href": "c.xhtml", "text": w} for i, w in enumerate(WORDS)]}))
track(lib / "Plain" / "a.mp3", "Plain", "Plain", [("One", 0, 2500), ("Two \"2\"", 2500, 6000)], True, publisher="Pub & Co", lang="eng", genre="Mystery;Été", date="2011-04-02", note="A note – with\ttab"); epub(lib / "Plain" / "plain.epub")
for i in range(3): track(lib / "Tracks" / f"{i + 1:02}.mp3", "Tracks", f"Part {i + 1}")
epub(lib / "Tracks" / "Tracks.epub"); sync(lib / "Tracks" / "Tracks.sync.json")
track(lib / "Audio 雪 only" / "x.mp3", "Audio 雪 only", "Audio 雪 only", author="作者"); track(lib / "Loose.mp3", "Loose", "Loose", cover=True)
track(lib / "Map alone" / "m.mp3", "Map alone", "Map alone"); sync(lib / "Map alone" / "m.sync.json")
track(lib / "Text" / "t.mp3", "Text", "Text"); (lib / "Text" / "Text.txt").write_text(" ".join(WORDS * 60))
track(lib / "Long words" / "l.mp3", "Long words", "Long words")
track(work / "elsewhere" / "far.mp3", "Far", "Far"); (lib / "Far").symlink_to(work / "elsewhere")
(work / "bin").mkdir(); [(work / "bin" / n).symlink_to(shutil.which(n)) for n in ("ffmpeg", "ffprobe")]
class Server:
    def __init__(s, kind, data=None, mode="proxy", name=None):
        s.kind, s.home, s.mode = kind, work / (name or kind), mode; s.home.mkdir(exist_ok=True); s.data = s.home / "data"; s.keys = {}; atexit.register(s.stop)
        if data: shutil.rmtree(s.data, ignore_errors=True); shutil.copytree(data, s.data, symlinks=True)
        s.start()
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nhost = {'0.0.0.0' if s.mode == 'lan' else '127.0.0.1'}\nlibrary_root = {lib}\ndata_dir = {s.data}\ndeployment_mode = {s.mode}\nlibation_auto_refresh_hours = 0\nmin_download_free_gib = 0\nmax_concurrent_book_downloads = 20\n"); s.log = s.home / "log"
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c), "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_CLOUDFLARE": f"127.0.0.1:{cloud.port}"}, cwd=s.home, stdout=open(s.log, "a"), stderr=subprocess.STDOUT)
        for _ in range(600):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        raise SystemExit(f"{s.kind} did not start: {s.log.read_text()[-800:]}")
    def ask(s, m, p, b=None, who="Ann", https=True, raw=None, own="127.0.0.1"):
        c = http.client.HTTPConnection(own, s.port, timeout=60, source_address=(own, 0)); d = raw if raw is not None else json.dumps(b) if b is not None else None
        c.request(m, p, d, {**({"Content-Type": "application/json"} if d is not None else {}), **({"Authorization": f"Bearer {s.keys[who]}"} if who in s.keys else {}), **({"X-Forwarded-Proto": "https"} if https else {})}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf-8", "replace")
    def people(s):
        s.keys["Ann"] = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]; s.ids = {}
        for n, k in (("Bo", {}), ("Cy", {"isOwner": True, "isAdmin": True}), ("Di", {})): s.ids[n] = s.ask("POST", "/api/users", {"username": n, "password": PW, **k})[1]["id"]; s.keys[n] = s.ask("POST", "/api/auth/login", {"username": n, "password": PW})[1]["token"]
    def doc(s, name):
        with contextlib.closing(sqlite3.connect(s.data / "operalibre.db", timeout=20, isolation_level=None)) as d: x = d.execute("SELECT payload FROM documents WHERE name = ?", (name,)).fetchone()
        return json.loads(x[0]) if x else None
    def put_doc(s, name, v):
        with contextlib.closing(sqlite3.connect(s.data / "operalibre.db", timeout=20, isolation_level=None)) as d: d.execute("INSERT INTO documents (name, payload) VALUES (?, ?) ON CONFLICT (name) DO UPDATE SET payload = excluded.payload", (name, v if isinstance(v, str) else json.dumps(v)))
    def processes(s):
        """The server's own processes. One that crashed and was started again has another number."""
        out = [s.p.pid]
        for p in out: out += kids(p)
        return sorted(out)
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
# Books and accounts get random ids, so both servers start from the same data. Behind a proxy the first account needs a printed token.
R = Server("rust", mode="local", name="first"); R.people(); long = next(b["id"] for b in R.ask("GET", "/api/books")[1] if b["title"] == "Long words"); R.stop(); R.put_doc("metadata-overrides", {long: {"genres": [f"g{i}" for i in range(65)]}}); first_data, keys, people = R.data, R.keys, R.ids
R, B = servers = Server("rust", first_data), Server("blood", first_data)
for s in servers: s.keys, s.ids = dict(keys), people
GIFTS, SETUP, SWITCH = "share-invitations", "share-owner-configuration-v1", "/api/experimental-features/book-gifts"; C = "/api/admin/shares/config"
def said(x, words=True):
    """An answer to compare: no wrong-method or bad-body wording, which each server words its own way."""
    c, b = x
    return (404 if c == 405 else c, None if c in (404, 405) and not words or c in (405, 422) or (c == 400 and (not isinstance(b, dict) or "does not fit this route" in str(b))) or not b else {k: v for k, v in b.items() if k != "checkedAt"} if isinstance(b, dict) else b)
def drawn(v):
    """Each server encodes a cover's PNG in its own way, so its size and tag differ. Ids of chapters that start on a whole second
    differ too ("0" and "0.0" are hashed); no gift holds them, so that is not tested here. How loud a book is gets measured beside all
    this, by one server sooner than by the other."""
    if isinstance(v, dict): return {k: "a chapter" if k == "id" and "trackIndex" in v else "a cover" if (k == "sizeBytes" and v.get("kind") == "cover" and x) or (k == "coverArtUrl" and x) else drawn(x) for k, x in v.items() if k not in ("volumeGain", "volumeGainSource", "audioAnalysis")}
    return type(v)(drawn(x) for x in v) if isinstance(v, (list, tuple)) else v
def apart(a, b, at="answer"):
    if isinstance(a, dict) and isinstance(b, dict): return [x for k in {**a, **b} for x in apart(a.get(k), b.get(k), f"{at}.{k}")]
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in apart(*y, f"{at}[{i}]")]
    return [] if a == b else [f"{at}: {str(a)[:200]} | {str(b)[:200]}"]
def same(name, m, p, b=None, quiet=False, **k):
    o = [drawn(said(s.ask(m, p(s) if callable(p) else p, b(s) if callable(b) else b, **k))) for s in servers]
    if o[0][0] == 404 == o[1][0] and "Unknown API route" in str(o[1][1]): o = [(404, None)] * 2
    if not quiet or o[0] != o[1]: check(f"{name} ({o[1][0]})", o[0] == o[1], f"\n  rust  {o[0]}\n  blood {o[1]}" if len(str(o)) < 1400 else apart(*o))
    return o

# The switch.
ids = {b["title"]: b["id"] for b in R.ask("GET", "/api/books")[1]}; check("the same library", ids == {b["title"]: b["id"] for b in B.ask("GET", "/api/books")[1]}); some = ids["Plain"]
ROUTES = [("GET", f"/api/books/{some}/gift-inventory"), ("GET", C), ("PUT", C), ("DELETE", C), ("POST", f"{C}/check"), ("POST", f"{C}/cleanup"), ("POST", f"{C}/recover"), ("POST", f"{C}/abandon"), ("POST", f"{C}/cloudflare"), ("POST", "/api/shares/selected"), ("DELETE", "/api/shares/0123456789abcdef")]
same("the switch at first", "GET", SWITCH); [same(f"off: {m} {p.replace(some, 'ID')}", m, p, {}) for m, p in ROUTES]; [same(f"signed out: {m}", m, p, {}, who="") for m, p in ROUTES[:2]]
[same(f"switching with {b}", "PUT", f"{SWITCH}/enabled", b, who=w) for w, b in (("Bo", {"enabled": True}), ("Ann", {}), ("Ann", {"enabled": "yes"}), ("Ann", {"enabled": True}))]
[s.put_doc("book-gifts-experiment-v1", "{broken") for s in servers]; same("a damaged switch counts as off", "GET", SWITCH); same("and its routes stay shut", "GET", C); same("on again", "PUT", f"{SWITCH}/enabled", {"enabled": True})
[same(f"a listener: {m} {p.replace(some, 'ID')}", m, p, {}, who="Bo") for m, p in ROUTES[1:9]]

# What can be given.
same("tags and details", "PUT", f"/api/books/{some}/metadata", {"title": "Plain “tale”", "author": "A\\B", "tags": [{"name": "Saga", "position": "1.5"}, {"name": "Quiet"}], "genres": ["Mystery"], "description": "Line one\nLine two"})
for t, i in ids.items(): o = same(f"inventory of {t}", "GET", f"/api/books/{i}/gift-inventory")
[s.ask("PUT", f"/api/users/{s.ids['Bo']}/book-access", {"allowedBookIds": [some]}) for s in servers]; [same(f"a restricted listener asks for {t}", "GET", f"/api/books/{ids[t]}/gift-inventory", who="Bo") for t in ("Plain", "Tracks")]; same("no such book", "GET", "/api/books/none/gift-inventory")
stash = work / "stash"; (lib / "Tracks" / "02.mp3").rename(stash); same("a track gone since the scan", "GET", f"/api/books/{ids['Tracks']}/gift-inventory"); (lib / "Tracks" / "02.mp3").symlink_to(stash); same("a track that became a link", "GET", f"/api/books/{ids['Tracks']}/gift-inventory"); (lib / "Tracks" / "02.mp3").unlink(); stash.rename(lib / "Tracks" / "02.mp3")

# The setup.
base = {"brokerOrigin": "https://broker.example", "ownerSecret": SECRET, "ownerControlsBroker": True}; turn = {"relayAllowed": True, "iceServers": [{"urls": ["turn:relay.example:3478?transport=udp"], "turnRestSecret": TURN}]}
same("no setup yet", "GET", C); same("without HTTPS", "PUT", C, base, https=False); same("setup", "PUT", C, {**base, "connectivity": turn}); same("read back", "GET", C); same("the switch now", "GET", SWITCH, who="Di")
check("a broker's secrets are stored alike", R.doc(SETUP) == B.doc(SETUP) and SECRET in str(B.doc(SETUP)), (R.doc(SETUP), B.doc(SETUP)))
wrong = []; many = collections.Counter()
ORIGINS = ["https://broker.example", "https://broker.example/", "https://BROKER.example:443", "https://b.example:8443", "https://b.example:08443/", "https:b.example", "https:\\\\b.example", "https://b.example/path", "https://b.example?", "https://b.example#", "https://b.example/?q", "https://u:p@b.example", "https://u@b.example", "https://ab:x@ab", "https://ab:1@ab", "https://a.b:1@a.b", "https://ab@ab", "http://b.example", "ftp://b.example", "", "https://", "https://b example", "https://b.example\n", "https://1.2.3.4", "https://1.2.3.400", "https://b.example:99999", "https://b.example:", "https://b.example:x", "broker.example", "https://b.example/.", "httpsé://b.example", "https://a" + "b" * 600]
for o in ORIGINS: x = same(f"origin {o[:40]!r}", "PUT", C, {**base, "brokerOrigin": o}, quiet=True); many[x[1][0]] += 1; wrong += [o] if x[0] != x[1] else []
def odd(k): return r.choice({"ownerSecret": [SECRET, OTHER, None, "short", "bad\nsecret-owner-123456789012345678901234", "x" * 1024, "x" * 1025, 5], "allowReaders": [True, False, None, "x"], "retainSenderState": [True, False, None], "autoRecoverSenders": [True, False, None], "ownerControlsBroker": [True] * 5 + [False, None], "brokerOrigin": ["https://broker.example"] * 5 + ["https://b.example:8443"], "unknown": [1], "connectivity": [None, {}, turn, {**turn, "relayAllowed": False}, {**turn, "requireRelay": True}, {"iceServers": [{"urls": ["stun:s.example"]}]}, {"iceServers": [{"urls": ["stun:s.example", "turn:t.example"]}]}, {"iceServers": [{"urls": ["turn:t"], "username": "u", "credential": "p"}], "relayAllowed": True}, {"requireRelay": True}, {"x": 1}, SECRET, {"iceServers": [{"urls": ["stun:" + "h" * r.choice([1, 63, 64])]}]}, {"iceServers": [{"urls": [f"stun:[{r.choice(['::1', '1::', 'x', '1:2:3:4:5:6:7:8', '::1.2.3.4'])}]:{r.choice([1, 0, 65535, 65536])}"]}]}]}[k])
for i in range(400):
    b = {k: odd(k) for k in ("brokerOrigin", "ownerControlsBroker") if r.random() < .97} | {k: odd(k) for k in ("ownerSecret", "allowReaders", "retainSenderState", "autoRecoverSenders", "connectivity") if r.random() < .45} | ({"unknown": 1} if r.random() < .03 else {})
    x = same(f"setup {i}: {b}", "PUT", C, b, quiet=True); many[x[1][0]] += 1; wrong += [b] if x[0] != x[1] else []
    if SECRET in str(x[1]) or OTHER in str(x[1]) or TURN in str(x[1]): wrong.append(("a secret came back", b))
check(f"{sum(many.values())} setups, good and bad: {dict(many)}", not wrong and R.doc(SETUP) == B.doc(SETUP), wrong[:3]); same("nonsense for a body", "PUT", C, raw="{\"ownerSecret\":\"" + SECRET); same("bytes that are no text", "PUT", C, raw=b"\xff\xfe{}")
same("setup removed", "DELETE", C); same("removed again", "DELETE", C); same("cleanup without one", "POST", f"{C}/cleanup", {}); same("check without one", "POST", f"{C}/check", {}); same("a gift without one", "POST", "/api/shares/selected", {"bookId": some, "selectedAssetIds": ["x"]})
[s.put_doc(SETUP, "corrupt private record") for s in servers]; same("a damaged setup", "GET", C); same("a damaged setup and the switch", "GET", SWITCH); same("is not written over", "PUT", C, base); [s.ask("DELETE", C) for s in servers]

# Gifts asked for. Both say alike what is wrong with a request. Rust makes the ones Blood takes over further down;
# `verify_sending.py` has Blood make and send them.
[s.put_doc(SETUP, {"version": 1, "brokerOrigin": broker.origin, "ownerSecret": SECRET, "allowReaders": False, "retainSenderState": False, "autoRecoverSenders": False, "connectivity": {}}) for s in servers]
inv = {t: R.ask("GET", f"/api/books/{i}/gift-inventory")[1] for t, i in ids.items() if t != "Long words"}; every = lambda t: [a["id"] for a in inv[t]["assets"] if a["available"]]; first = lambda t: inv[t]["defaultSelectedAssetIds"][1:]
def wish(t, a, **k): return {"bookId": ids[t], "selectedAssetIds": a, **k}
P, T = every("Plain"), every("Tracks"); meta = P[0]; body = lambda t: [a for a in every(t) if not a.startswith("metadata:")]
for n, w, who in [("nothing chosen", wish("Plain", []), "Ann"), ("chosen twice", wish("Plain", [P[1], P[1]]), "Ann"), ("something unknown", wish("Plain", ["x"]), "Ann"), ("only a cover", wish("Plain", [a for a in P if a.startswith("cover:")]), "Ann"), ("a map without its audio", wish("Tracks", [a for a in T if a.startswith("sync:")] + [T[1]]), "Ann"), ("a map without text", wish("Map alone", [a["id"] for a in inv["Map alone"]["assets"][1:]]), "Ann"),
    ("a long message", wish("Plain", P[1:], personalMessage="é" * 1001), "Ann"), ("too many", wish("Plain", [str(i) for i in range(257)]), "Ann"), ("no such book", {"bookId": "none", "selectedAssetIds": ["x"]}, "Ann"), ("a listener, not allowed", wish("Plain", P[1:]), "Di"), ("a book they may not see", wish("Tracks", T[1:]), "Bo"), ("an unknown field", wish("Plain", P[1:], path="/etc"), "Ann"), ("no body", {}, "Ann")]: same(f"a gift with {n}", "POST", "/api/shares/selected", w, who=who)
check("nothing was asked of the broker for any of those", not broker.told()); same("the switch now says one can send", "GET", SWITCH); same("but not a listener, yet", "GET", SWITCH, who="Di")
def allow(s, **k): d = s.doc(SETUP); d.update(k); s.put_doc(SETUP, d)
gifts = {}
def give(name, t, a, who="Ann", **k):
    x = R.ask("POST", "/api/shares/selected", wish(t, a, expiresInSeconds=86400, **k), who=who); gifts[name] = x[1].get("managementToken") if x[0] == 200 else check(f"Rust makes a gift: {name}", False, x)
R.ask("PUT", f"/api/users/{R.ids['Bo']}/book-access", {"allowedBookIds": None}); allow(R, allowReaders=True)
give("whole", "Plain", body("Plain"), personalMessage="Enjoy “this”"); give("with its map", "Tracks", body("Tracks")); give("text", "Plain", [P[1]]); give("audio", "Audio 雪 only", body("Audio 雪 only")); give("Bo's", "Plain", [P[1]], "Bo"); give("Bo's other", "Tracks", [T[2]], "Bo"); give("Di's", "Plain", [P[1]], "Di"); give("Cy's", "Plain", [P[1]], "Cy")
allow(R, retainSenderState=True); give("kept", "Plain", [P[1]]); give("kept too", "Tracks", [T[1]]); give("Bo's kept", "Tracks", [T[2]], "Bo"); allow(R, retainSenderState=False)
# The metadata of each, made again by Blood.
asks, want = [], []
for g in R.doc(GIFTS):
    m = next(a for a in g["manifest"]["assets"] if a["kind"] == "metadata"); e = next((a for a in g["manifest"]["assets"] if a["kind"] == "ebook"), None); mapped = any(a["kind"] == "alignment" for a in g["manifest"]["assets"])
    asks.append(json.dumps({"book": R.ask("GET", f"/api/books/{g['manifest']['bookId']}")[1], "chosen": g["selectedAssetIds"], "ebook": [e["id"], e["fileName"]] if mapped else None})); want.append(f"{m['sizeBytes']} {m['sha256']}")
got = subprocess.run([probe], input="\n".join(asks), text=True, capture_output=True).stdout.split("\n")[:-1]; check(f"the metadata of {len(want)} gifts, byte for byte", got == want and len(want) == 11 and any('"sync:' in a for a in asks), list(zip(got, want)))
check("metadata too large for a gift is refused", subprocess.run([probe], input=json.dumps({"book": R.ask("GET", f"/api/books/{ids['Long words']}")[1], "chosen": []}), text=True, capture_output=True).stdout == "unfit\n")

# Blood takes over where that Rust server stopped, beside a Rust server that does the same.
R.stop(); B.stop(); kept = R.data; rooms = copy.deepcopy(broker.rooms); broker.told()
def pair(name, change=None, mode="proxy"):
    """Both servers on copies of that data. Each has the broker as it was left."""
    global servers; [s.stop() for s in servers]; servers = []
    for k in ("rust", "blood"):
        h = work / f"{name}-{k}"; h.mkdir(); shutil.copytree(kept, h / "data"); s = Server.__new__(Server); s.data = h / "data"
        if change: change(s)
        s = Server(k, None, mode, f"{name}-{k}"); s.keys, s.ids = keys, people; servers.append(s)
    return servers
def both(name, m, p, b=None, moods=(), **k):
    """One request to each, with what each asked of the broker."""
    out = []
    for s in servers:
        broker.rooms = s.__dict__.setdefault("rooms", copy.deepcopy(rooms)); broker.told(); broker.mood = moods[0] if moods else ""; a = said(s.ask(m, p, b, **k)); broker.mood = ""; out.append((a, broker.told(), s.doc(GIFTS)))
    check(f"{name} ({out[1][0][0]}, {len(out[1][1])} to the broker)", out[0] == out[1], "\n  " + "\n  ".join(f"{w}\n    rust  {str(a)[:420]}\n    blood {str(b)[:420]}" for w, a, b in zip(("answer", "broker", "stored"), *out) if a != b)); return out[1]
S = "/api/shares/"; pair("back")
both("someone else's gift", "DELETE", S + gifts["Di's"]); both("no such gift", "DELETE", S + "nonsense"); both("a token with odd characters", "DELETE", S + "%00%ff%2e"); both("taken back", "DELETE", S + gifts["text"]); both("taken back twice", "DELETE", S + gifts["text"]); both("setup held by waiting rooms", "PUT", C, base); both("and not removable", "DELETE", C)
both("cleanup while the broker is down", "POST", f"{C}/cleanup", {}, ["down"]); both("cleanup by a listener", "POST", f"{C}/cleanup", {}, who="Bo"); x = both("cleanup", "POST", f"{C}/cleanup", {}); check("gifts that could be resumed keep their rooms", sum(len(g["brokerRooms"]) for g in x[2]) == 3, x[2]); both("cleanup again", "POST", f"{C}/cleanup", {})
both("abandoning without saying so", "POST", f"{C}/abandon", {"confirmAbandon": False}); both("abandoning, badly asked", "POST", f"{C}/abandon", {"sure": True}); both("abandoning while the broker is down", "POST", f"{C}/abandon", {"confirmAbandon": True}, ["down"]); both("abandoning", "POST", f"{C}/abandon", {"confirmAbandon": True})
check("kept copies are gone from both", all(not list((s.data / "gift-sender-recovery").glob("*.zip")) and json.loads((s.data / "gift-sender-recovery" / "index.json").read_text())["records"] == [] for s in servers)); both("setup can change now", "PUT", C, base); f = servers[1].data / "gift-sender-recovery"; check("what is left is private", f.stat().st_mode & 63 == 0 and all(p.stat().st_mode & 63 == 0 for p in f.iterdir()), [(p.name, oct(p.stat().st_mode)) for p in f.iterdir()])

pair("people"); both("a listener's books change", "PUT", f"/api/users/{people['Bo']}/book-access", {"allowedBookIds": [some]}); both("a listener goes", "DELETE", f"/api/users/{people['Di']}"); both("an owner becomes a listener, who may send", "PUT", f"/api/users/{people['Cy']}/role", {"isAdmin": False, "isOwner": False}); [s.put_doc(SETUP, {**s.doc(SETUP), "allowReaders": False}) for s in servers]
both("an owner again", "PUT", f"/api/users/{people['Cy']}/role", {"isAdmin": True, "isOwner": True}); both("and a listener, who may not", "PUT", f"/api/users/{people['Cy']}/role", {"isAdmin": False, "isOwner": False}); both("rooms of all those cleaned", "POST", f"{C}/cleanup", {})
def legacy(s):
    g = s.doc(GIFTS); g[0]["brokerRooms"] = [{"origin": broker.origin, "room": f"unreserved_{i:06}", "expiresAt": 5} for i in range(16)] + g[0]["brokerRooms"] + [{"origin": "https://other.example", "room": "room____________", "expiresAt": 5, "reservationVersion": 1}, {"origin": broker.origin, "room": "../../../revoke/x", "expiresAt": 5, "reservationVersion": 0}]; s.put_doc(GIFTS, g)
pair("old", legacy); [both(f"rooms that never clean hold up no others, {i}", "POST", f"{C}/cleanup", {}) for i in range(3)]
def lost(s): g = s.doc(GIFTS); [x.update(room="never_reserved__" + x["room"][:9]) for x in g[2]["brokerRooms"]]; s.put_doc(GIFTS, g)
pair("lost", lost); both("a reservation whose answer was lost", "POST", f"{C}/cleanup", {})
def broken(s): f = s.data / "gift-sender-recovery" / "index.json"; f.write_text(f.read_text().replace('"version":1', '"version":2'))
pair("broken", broken); both("an index nobody can read stops cleanup", "POST", f"{C}/cleanup", {}); both("and abandoning", "POST", f"{C}/abandon", {"confirmAbandon": True})
def torn(s): s.put_doc(GIFTS, "{invalid")
pair("torn", torn); [both(f"damaged gifts: {m} {p}", m, p, {"confirmAbandon": True} if "abandon" in p else {}) for m, p in (("POST", f"{C}/cleanup"), ("DELETE", S + gifts["text"]))] if (servers[0].__dict__.update(doc=lambda n: None), servers[1].__dict__.update(doc=lambda n: None)) else None

# Only Blood from here: resuming, cleaning up by itself, and a broker that misbehaves.
[s.stop() for s in servers]; servers = []; broker.rooms = copy.deepcopy(rooms); broker.told(); b = Server("blood", kept, name="alone"); b.keys, b.ids = keys, people
b.put_doc(SETUP, {**b.doc(SETUP), "retainSenderState": True}); index = lambda: json.loads((b.data / "gift-sender-recovery" / "index.json").read_text())["records"]; was = index(); x = [b.ask("POST", f"{C}/recover", {}) for _ in range(2)]; now = index()
check("what is kept is sent on, once", x == [(200, {"recovered": 3, "alreadyActive": 0, "pending": 0}), (200, {"recovered": 0, "alreadyActive": 3, "pending": 0})], x); check("in the place of the server before", all(json.loads(n["producer"]["payload"])["previousNonce"] == json.loads(w["producer"]["payload"])["nonce"] and n["pendingProducer"] is None for w, n in zip(was, now)), now)
b.ask("DELETE", S + gifts["kept"]); b.ask("PUT", f"/api/users/{people['Bo']}/book-access", {"allowedBookIds": [some]}); x = b.ask("POST", f"{C}/recover", {}); i = index(); check("those no longer allowed are marked for cleanup", x == (200, {"recovered": 0, "alreadyActive": 1, "pending": 2}) and sorted(q["cleanupOnly"] for q in i) == [False, True, True], (x, [q["cleanupOnly"] for q in i]))
b.put_doc(SETUP, {**b.doc(SETUP), "autoRecoverSenders": True}); b.stop(); broker.told(); b.start(); t = time.time()
while time.time() - t < 10 and sum(len(g["brokerRooms"]) for g in b.doc(GIFTS)) > 1: time.sleep(.1)
left = [g for g in b.doc(GIFTS) if g["brokerRooms"]]; check("after a start it cleans up by itself, but for the one it sends on", len(left) == 1 and not left[0]["revoked"] and {a for a, *_ in broker.told()} <= {"cleanup", "reserve", "issue", "resume"}, left)
b.ask("PUT", f"{SWITCH}/enabled", {"enabled": False}); time.sleep(1.5); broker.told(); time.sleep(1.5); check("turned off, it asks nothing more", not broker.told()); b.ask("PUT", f"{SWITCH}/enabled", {"enabled": True}); b.stop()
R2 = Server("rust", b.data, name="again"); R2.keys = keys; x = [R2.ask("GET", C), R2.ask("POST", f"{C}/abandon", {"confirmAbandon": True})]; check("Rust takes what Blood left", x[0][0] == 200 and x[1] == (200, {"abandoned": 1, "completed": 1, "pending": 0}), x); R2.stop()
b = Server("blood", kept, name="moods"); b.keys = keys; pid = b.processes()
for m in ("redirect", "cut", "rubbish", "down"): broker.mood = m; x = b.ask("POST", f"{C}/cleanup", {}); seen = broker.told(); check(f"a broker that answers with: {m}", x[0] == 200 and x[1]["completed"] == 0 and not any("elsewhere" in str(q) for q in seen), x)
broker.mood = ""; same_ = lambda q: {k: v for k, v in b.ask("POST", f"{C}/check", {})[1].items() if k != "checkedAt"}; b.put_doc(SETUP, {**b.doc(SETUP), "connectivity": {}})
def states(**k): b.put_doc(SETUP, {**b.doc(SETUP), **k}); x = b.ask("POST", f"{C}/check", {}); return x[1].get("broker"), x[1].get("relay"), x[1].get("publicAddress")
key = {"relayAllowed": True, "cloudflareTurn": {"id": ACCOUNT, "token": RELAY}}; broker.told(); cloud.reset()
x = [states(), states(ownerSecret=OTHER), states(ownerSecret=SECRET, connectivity=turn), states(connectivity={"iceServers": [{"urls": ["stun:127.0.0.1:9"]}]}), states(connectivity=key)]; cloud.reject = True; x.append(states()); cloud.reject = False; cloud.special[f"/{ACCOUNT}/credentials/generate-ice-servers"] = (200, b'{"iceServers":[{"urls":7},3]}'); x.append(states()); broker.mood = "down"; x.append(states(connectivity={})); broker.mood = ""; x.append(states(brokerOrigin="http://127.0.0.1:9"))
n = "notConfigured"; k = "notChecked"; a = "noAnswer"; check("the owner's check says what it found and what it did not try", x == [("ready", n, n), ("secretRejected", n, n), ("ready", a, n), ("ready", n, a), ("ready", a, n), ("ready", "refused", k), ("ready", "noAnswer", k), ("unexpected", n, n), ("unreachable", n, n)], x)
check("none of that restarted the server", pid == b.processes() and len(pid) > 1); b.stop()

# Cloudflare.
pair("cloud", lambda s: (s.put_doc(GIFTS, []), s.put_doc(SETUP, {**s.doc(SETUP), "allowReaders": True})))
def plain(v): return re.sub(r"operalibre-[0-9a-f]{64}", "operalibre-MARK", re.sub(r'("text": ?")[0-9a-f]{64}', r"\1HEX", re.sub(r"operalibre-[0-9a-f]{10}(?![0-9a-f])", "operalibre-NAME", v)))
def seen_cloud():
    out = []
    for m, p, k, body in cloud.seen:
        if k == "multipart/form-data": parts = plain(body).split("--operalibre-MARK"); q = [x.partition("\r\n\r\n") for x in parts[1:-1]]; body = [(h, json.loads(t) if "json" in h else t) for h, _, t in q] + [parts[-1]]
        elif body: body = json.loads(plain(body))
        out.append((m, p, k, body))
    return out
def install(name, b, special=None, **k):
    out = []
    for s in servers:
        state = s.__dict__.setdefault("cf", {}); cloud.reset(**{**state, **k}, special=special or {}); a = s.ask("POST", f"{C}/cloudflare", b); state.update(name=cloud.name, installed=cloud.installed); d = s.doc(SETUP); text = json.dumps([a, d]); leak = CF in text or (d and d["ownerSecret"] in json.dumps(a)) or RELAY in json.dumps(a)
        digest = next((x["text"] for _, _, k_, t in cloud.seen if k_ == "multipart/form-data" for x in json.loads(t.split("\r\n\r\n")[1].split("\r\n--")[0])["bindings"] if x["name"] == "OWNER_SECRET_DIGEST_HEX"), None)
        out.append((json.loads(plain(json.dumps(said(a)))), seen_cloud(), {**d, "ownerSecret": len(d["ownerSecret"]), "brokerOrigin": plain(d["brokerOrigin"])}, leak, digest is None or a[0] != 200 or digest == hashlib.sha256(d["ownerSecret"].encode()).hexdigest()))
    check(f"Cloudflare: {name} ({out[1][0][0]}, {len(out[1][1])} requests)", out[0] == out[1] and not out[1][3] and out[1][4], "\n  " + "\n  ".join(f"{w}: rust {str(a)[:300]}\n    blood {str(b)[:300]}" for w, a, b in zip(("answer", "requests", "stored", "leak", "digest"), *out) if a != b or w == "leak")); return out[1]
same("a token without HTTPS", "POST", f"{C}/cloudflare", {"apiToken": CF}, https=False); [same(f"a token like {b}", "POST", f"{C}/cloudflare", b) for b in ({"apiToken": "short"}, {"apiToken": CF + "\u00e9"}, {"apiToken": CF, "accountId": "x"}, {}, {"apiToken": CF, "x": 1})]
install("the wrong token", {"apiToken": "cloudflare-wrong-token-0123456789"}); install("a new account", {"apiToken": f"  {CF}\n"}); x = install("again, in place", {"apiToken": CF, "accountId": ACCOUNT.upper()}); check("the whole broker was sent", [h for h in x[1] if h[0] == "PUT"] and "export class SecureRoom" in str(x[1])); install("no account", {"apiToken": CF}, accounts=[]); install("two accounts", {"apiToken": CF}, accounts=[{"id": ACCOUNT}, {"id": "f" * 32}, {"id": "no"}, 7]); install("another account", {"apiToken": CF, "accountId": "f" * 32})
W = f"/accounts/{ACCOUNT}/workers"
for n, sp in [("an answer that is no JSON", {f"{W}/scripts": (200, b"<html>")}), ("a very long answer", {f"{W}/scripts": (200, b" " * 2097153)}), ("a very deep answer", {f"{W}/scripts": (200, b"[" * 5000)}), ("a refusal in many words", {f"{W}/scripts": (400, json.dumps({"errors": [{"code": 5, "message": "No\n\u0085 é" * 99}]}).encode())}), ("a refusal without words", {f"{W}/scripts": (500, b'{"success":false,"errors":7}')}), ("success that is not", {f"{W}/scripts": (200, b'{"success":"true"}')}), ("a refusal with a code", {f"{W}/scripts": (400, b'{"errors":[{"code":6003}]}')}), ("an odd name", {f"{W}/subdomain": (200, b'{"success":true,"result":{"subdomain":"a.evil.example/"}}')}), ("a redirect", {f"{W}/scripts": (302, b"{}")}), ("a script list that is none", {f"{W}/scripts": (200, b'{"success":true,"result":null}')})]: install(n, {"apiToken": CF}, sp)
K = f"/accounts/{ACCOUNT}/calls/turn_keys"
for n, sp in [("a relay refused", {K: (403, b"{}")}), ("a relay without an id", {K: (200, b'{"success":true,"result":{"secret":"' + RELAY.encode() + b'"}}')}), ("a relay without a secret", {K: (200, b'{"success":true,"result":{"uid":"' + ACCOUNT.encode() + b'"}}')}), ("a relay that hands the token back", {K: (200, json.dumps({"success": True, "result": {"uid": ACCOUNT, "secret": CF}}).encode())}), ("a relay", None), ("a relay twice", None)]: install(n, {"apiToken": CF, "relayOnly": True}, sp)
for s in servers: s.put_doc(SETUP, {**s.doc(SETUP), "connectivity": turn})
install("a relay beside one's own", {"apiToken": CF, "relayOnly": True}); [s.ask("DELETE", C) for s in servers]; same("a relay before a broker", "POST", f"{C}/cloudflare", {"apiToken": CF, "relayOnly": True}); [s.stop() for s in servers]
far = {"own": "10.77.0.1"}
for mode in ("local", "lan"):  # Behind a proxy a server only listens on this machine, so a request from elsewhere needs the last of these.
    servers = [Server(k, first_data, mode, f"{mode}-{k}") for k in ("rust", "blood")]
    for s in servers: s.keys = dict(keys); s.ask("PUT", f"{SWITCH}/enabled", {"enabled": True})
    for w in ({}, far) if mode == "lan" else ({},):
        cloud.reset(); n = f"in {mode} mode{', from another address' if w else ''}"; same(f"no secrets taken {n}", "PUT", C, base, **w); same(f"nor a token {n}", "POST", f"{C}/cloudflare", {"apiToken": CF}, **w); check(f"and nothing was done {n}", not cloud.seen and not any(s.doc(SETUP) for s in servers)); same(f"the rest works {n}", "GET", C, **w)
    [s.stop() for s in servers]
logs = "".join(p.read_text(errors="replace") for p in work.glob("*/log") if "blood" in p.parent.name or p.parent.name in ("alone", "moods")); check("no secret in any of Blood's logs", not any(x in logs for x in (SECRET, OTHER, TURN, CF, RELAY, *[g for g in gifts.values() if g])) and "corrupt private" not in logs, logs[-600:])
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
