"""Chapter notes: transcripts, notes from a language model, the schedule and the assistant's tools, on both servers.
The model is a stand-in on this machine and the audio tools are fake_aligner.py.
Usage: python3 verify_notes.py PATCHED_RUST_SERVER BLOOD_SERVER SCRATCH_DIR
The Rust server is a copy that takes Anthropic's address from OPERALIBRE_TEST_ANTHROPIC."""
import http.server, os, pathlib, sys, threading
assert b"OPERALIBRE_TEST_ANTHROPIC" in pathlib.Path(sys.argv[1]).read_bytes(), "the patched Rust server is not patched"
here = pathlib.Path(__file__).resolve().parent; whole = (here / "verify_make.py").read_text(); argv = sys.argv; sys.argv = [argv[0], argv[1], argv[2], argv[3], "6"]
__file__ = str(here / "verify_make.py"); exec(compile(whole[:whole.index("R, B = servers = Server(")], "verify_make.py", "exec"))
asked = {"rust": [], "blood": []}; mood = {"mode": "ok"}; seen = collections.Counter()
class Model(http.server.BaseHTTPRequestHandler):
    """Anthropic, or anything that speaks as OpenAI does."""
    def log_message(self, *a): pass
    def do_POST(self):
        who = self.path.split("/")[1]; q = json.loads(self.rfile.read(int(self.headers["content-length"]))); claude = "system" in q; text = q["messages"][-1]["content"]; again = "Return only one JSON object" in text
        head = {k: self.headers[k] for k in ("x-api-key", "authorization", "anthropic-version", "anthropic-beta", "content-type") if self.headers[k]}; asked[who].append(json.dumps([self.path.split("/", 2)[2], head, q], sort_keys=True)); m = mood["mode"]; name = text.split("\n")[1]; n = json.dumps({"synopsis": f" About {name} é ", "summary": f"All of {name}\nin two lines", "people": ["Ann: she", "  ", "Bob"], "terms": []})
        st, o, stop = 200, None, "end_turn" if claude else "stop"; odd = "2" in name.split(":")[0].split(" of ")[0]
        if m == "fenced": n = f"Here you are:\n```json\n{n}\n```"
        if m == "odd once" and odd and not again: n = "not JSON"
        if m == "odd" and odd: n = random.Random(name).choice(["{}", '{"synopsis":"x","summary":" "}', "[1]", "", json.dumps({"synopsis": "x", "summary": "y", "people": ["p"] * 61}), json.dumps({"synopsis": "x" * 17000, "summary": "y"}), '{"synopsis":5,"summary":"x"}'])
        if m == "refuses" and odd: stop = "refusal" if claude else "content_filter"
        if m == "cut" and odd: stop = "max_tokens" if claude else "length"
        if m.isdigit(): st = int(m); o = {"error": {"message": "Not today"}} if m != "503" else "busy"
        if m == "error in 200": o = {"error": {"message": "Hidden"}}
        if m == "no JSON": o = "<html>"
        if m == "empty": o = {}
        if m == "large": o = {"x": "y" * 2200000}
        if o is None: o = {"stop_reason": stop, "content": [{"type": "thinking", "text": "hm"}, {"type": "text", "text": n[:20]}, {"type": "text", "text": n[20:]}]} if claude else {"choices": [{"finish_reason": stop, "message": {"content": n}}]}
        o = o.encode() if isinstance(o, str) else json.dumps(o).encode(); self.send_response(st); self.send_header("content-length", str(len(o))); self.end_headers()
        try: self.wfile.write(o)
        except OSError: pass
web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model); threading.Thread(target=web.serve_forever, daemon=True).start(); root = f"http://127.0.0.1:{web.server_port}"; servers = []
for k in ("rust", "blood"): Server.fault = {"OPERALIBRE_TEST_ANTHROPIC": f"{root}/{k}/v1/messages"}; s = Server(k); s.fault = Server.fault; servers.append(s)
R, B = servers; exec(compile(whole[whole.index("def drop(j)"):whole.index("gen = lambda")], "verify_make.py", "exec")); E = "/api/experimental-features/chapter-notes"
def notes(s, t): x = s.ask("GET", f"/api/books/{s.ids[t]}/chapter-notes"); (x[1].pop("updatedAt", None) if isinstance(x[1], dict) else None); return x
def quiet(s, ts, sec=90):
    t0 = time.time()
    while time.time() - t0 < sec and any((notes(s, t)[1].get("generation") or {}).get("state") == "running" for t in ts): time.sleep(.05)
    return {t: s.plain(list(notes(s, t))) for t in ts}
def go(name, ts, mode="", m="ok"):
    mood["mode"] = m; [asked[k].clear() for k in asked]; [s.calls() for s in servers]; st = [[s.ask("POST", f"/api/books/{s.ids[t]}/chapter-notes{mode}")[0] for t in ts] for s in servers]; o = [quiet(s, ts) for s in servers]; d = differs(*o); x = [collections.Counter(re.sub(r'"[^"]*/chat', '"/chat', a) for a in asked[k]) for k in ("rust", "blood")]; c = [s.calls() for s in servers]
    if x[0] != x[1]: d.append(f"asked: only rust {str(list((x[0] - x[1]).elements())[:1])[:700]} only blood {str(list((x[1] - x[0]).elements())[:1])[:700]}")
    if c[0] != c[1]: d.append(f"programs: {list((collections.Counter(c[0]) - collections.Counter(c[1])).elements())[:2]} {list((collections.Counter(c[1]) - collections.Counter(c[0])).elements())[:2]}")
    g = [v[1].get("generation") for v in o[1].values()]; seen.update((x or {}).get("state", "done") for x in g); check(f"{name}: {sum(len(v[1]['chapters']) for v in o[1].values())} notes, {sum(x[1].values())} questions, {len(c[1])} programs, {[(y or {}).get('error') for y in g if y][:1]}", not d and st[0] == st[1], [st] + d[:5])
B_ = lambda t, x="": (lambda s: f"/api/books/{s.ids[t]}/chapter-notes{x}"); books = [t for n, t in named.items() if n.startswith("ordinary")]; T = books[:5]; bad_hear = named["recognition fails: stderr"]
same("while off", "GET", E); same("a book while off", "GET", B_(T[0])); same("a provider while off", "PUT", E + "/provider", {"kind": "anthropic", "apiKey": "k"}); same("a schedule while off", "GET", E + "/schedule")
for b in ({}, {"enabled": 1}, {"enabled": True}): same(f"switch {b}", "PUT", E + "/enabled", b)
same("on", "GET", E); same("no notes yet", "GET", B_(T[0])); same("no such book", "GET", "/api/books/none/chapter-notes"); same("an unknown way", "POST", B_(T[0], "/refresh")) if False else None
go("transcripts only", T); go("again, nothing to do", T); go("a chapter that cannot be heard", [bad_hear])
for b in ({"kind": "anthropic"}, {"kind": "x"}, {"kind": "anthropic", "apiKey": "k", "x": 1}, {"kind": "openAiCompatible"}, {"kind": "openAiCompatible", "model": "m"}, *[{"kind": "openAiCompatible", "model": "m", "baseUrl": u} for u in ("ftp://x/", "nope", "http://", "http://a b/", "http://x:99999/", " HTTP://LocalHost:80/v1/../v2/// ", "https://Example.com:443", "http://[::1]:8080/v1/", "http://user:pw@host/a?b=c")], {"kind": "openAiCompatible", "model": "m" * 201, "baseUrl": "http://x"}, {"kind": "openAiCompatible", "model": "m\u0001", "baseUrl": "http://x"}, {"kind": "openAiCompatible", "model": " m ", "baseUrl": "http://x/v1", "apiKey": " key "}, {"kind": "openAiCompatible", "model": "m2", "baseUrl": "http://x/v2"}, {"kind": "openAiCompatible", "model": "m2", "baseUrl": "http://y/v2"}, {"kind": "openAiCompatible", "model": "m2", "baseUrl": "https://x/v2"}, {"kind": "openAiCompatible", "model": "m2", "baseUrl": "http://y/v2", "apiKey": ""}, {"kind": "anthropic"}, {"kind": "anthropic", "apiKey": "a\nb"}, {"kind": "anthropic", "apiKey": "sk-1"}, {"kind": "anthropic", "model": "claude-x"}): same(f"provider {str(b)[:90]}", "PUT", E + "/provider", b); same("then", "GET", E)
same("remove it", "DELETE", E + "/provider"); same("then", "GET", E)
def provide(claude, model): return [s.ask("PUT", E + "/provider", {"kind": "anthropic", "apiKey": "sk-1", "model": model} if claude else {"kind": "openAiCompatible", "baseUrl": f"{root}/{s.kind}/v1", "model": model, "apiKey": "k"})[0] for s in servers]
for claude, model in ((True, "claude-opus-5-5"), (False, "small")):
    assert provide(claude, model) == [200, 200]; go(f"notes by {model}", T); go("nothing new", T); go("only missing ones", T, "/missing"); go("all again", T[:2], "/regenerate")
    for m in ("fenced", "odd once", "odd", "refuses", "cut", "401", "404", "429", "400", "503", "error in 200", "no JSON", "empty", "large"): go(f"{model}: {m}", T[1:3], "/regenerate", m)
assert provide(True, "claude-other") == [200, 200]; go("another model", T); go("another model, only missing", T, "/missing")
# With a map the book's own words are used; and what assistants are told.
for s in servers: [s.ask("POST", f"/api/books/{s.ids[t]}/sync/generate", {}) for t in T[:3]]; s.wait()
go("from the book's own text", T); [s.ask("PUT", "/api/experimental-features/agent-access/enabled", {"enabled": True}) for s in servers]
for s in servers: s.agent = s.ask("POST", "/api/me/agent-tokens", {"name": "x", "scopes": ["library", "text", "progress"]})[1]["token"]
def tool(s, name, a): x = s.ask("POST", "/api/agent/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": a}}, key=s.agent)[1]; r = x.get("result", x); return s.plain(r.get("structuredContent", r))
wrong, n = [], 0
for t in T + [bad_hear, books[5]]:
    for at in (0, .02, .3, .7, 1):
        for s in servers:
            b = s.ask("GET", f"/api/books/{s.ids[t]}")[1]; tot = 0
            for x in b["tracks"]:
                if tot + x["durationSeconds"] >= at * b["durationSeconds"] - .1: s.ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": x["id"], "positionSeconds": max(0, at * b["durationSeconds"] - tot), "durationSeconds": x["durationSeconds"]}); break
                tot += x["durationSeconds"]
        for name, a in (("get_chapter_notes", {}), ("get_chapter_notes", {"includeSpoilers": True}), ("get_chapter_notes", {"chapter": 1}), ("get_chapter_notes", {"chapter": 77}), ("get_text_so_far", {})):
            x = [tool(s, name, {"bookId": s.ids[t], **a}) for s in servers]; n += 1; d = differs(*x)
            if d: wrong.append((t, at, name, a, d[:2]))
check(f"{n} answers to assistants", not wrong, wrong[:4])
# Stored notes and transcripts of either server serve the other.
import sqlite3
def shape(s): d = sqlite3.connect(s.home / "data" / "operalibre.db"); v = {k: json.loads(p) for k, p in d.execute("SELECT name, payload FROM documents WHERE name LIKE 'chapter-notes%'")}; d.close(); return {s.plain(k): (sorted(x), [sorted(c) for c in x.get("chapters", [])]) for k, x in v.items()}
x = [shape(s) for s in servers]; check("stored in the same form", not differs(*x), differs(*x)[:4])
# Taking notes away, also in the middle.
same("delete", "DELETE", B_(T[0])); same("gone", "GET", B_(T[0])); check("their transcripts too", len(list((B.home / "data/chapter-transcripts").iterdir())) == len(list((R.home / "data/chapter-transcripts").iterdir())))
for s in servers: s.ask("POST", f"/api/books/{s.ids[T[0]]}/chapter-notes"); st = s.ask("POST", f"/api/books/{s.ids[T[0]]}/chapter-notes")[0]; s.twice = st; time.sleep(.2); s.gone = s.ask("DELETE", f"/api/books/{s.ids[T[0]]}/chapter-notes")[0]; time.sleep(1); s.after = notes(s, T[0])[1]["chapters"]
check("deleting in the middle leaves nothing", (R.gone, R.after) == (B.gone, B.after) == (204, []) and R.twice in (200, 409) and B.twice == 409, [(s.twice, s.gone, len(s.after)) for s in servers])
# The schedule.
S_ = E + "/schedule"; same("the schedule", "GET", S_)
for b in ({"enabled": True, "localTime": "02:00", "timeZone": "Europe/Amsterdam", "booksPerRun": 0}, {"enabled": True, "localTime": "x", "timeZone": "UTC", "booksPerRun": 2}, {"enabled": False, "localTime": "02:00", "timeZone": "", "booksPerRun": 2}, {"enabled": True}, {"enabled": True, "localTime": "02:00", "timeZone": "Europe/Amsterdam", "booksPerRun": 2}, {"enabled": True, "localTime": "02:00", "timeZone": "Europe/Amsterdam", "booksPerRun": 3}, {"enabled": False, "localTime": "03:00", "timeZone": "UTC", "booksPerRun": 1}, {"enabled": True, "localTime": "03:00", "timeZone": "UTC", "booksPerRun": 2}): same(f"schedule {b}", "PUT", S_, b)
now = lambda: int(time.time() * 1000)
def night(s, late, off=False):
    if off: s.ask("DELETE", E + "/provider")
    s.stop(); p = s.home / "data/chapter-notes-schedule.json"; d = json.loads(p.read_text()); d["nextRunAt"] = now() - late; p.write_text(json.dumps(d)); s.start(); t0 = time.time()
    while time.time() - t0 < 40 and s.ask("GET", S_)[1]["nextRunAt"] <= now(): time.sleep(.2)
    time.sleep(1.5); quiet(s, list(s.ids)); x = s.ask("GET", S_)[1]; c = x.pop("cursor"); return x, bool(c)  # Which books are chosen follows from their ids, which are random.
mood["mode"] = "ok"
for a in ((1000,), (1200000,), (1000, True)): x = [night(s, *a) for s in servers]; check(f"a night {a}", not differs(*x), x)
for s in servers: s.ask("PUT", E + "/enabled", {"enabled": False}); s.ask("POST", "/api/users", {"username": "kid", "password": PW}); s.key = s.ask("POST", "/api/auth/login", {"username": "kid", "password": PW})[1]["token"]
K = lambda s: s.key; same("off again", "GET", B_(T[1])); [s.ask("PUT", E + "/enabled", {"enabled": True}) for s in servers]
for m, p, b in (("GET", E, None), ("PUT", E + "/enabled", {"enabled": True}), ("PUT", E + "/provider", {"kind": "anthropic"}), ("GET", S_, None), ("POST", B_(T[1]), None), ("DELETE", B_(T[1]), None), ("POST", B_(T[1], "/missing"), None)): same(f"a listener: {m}", m, p, b, K)
print("      how runs ended:", dict(seen), "blood log:", (B.home / "log").read_text()[-900:] if "trap" in (B.home / "log").read_text() else "no traps"); print(f"{good} ok, {bad} failed"); sys.exit(bool(bad))
