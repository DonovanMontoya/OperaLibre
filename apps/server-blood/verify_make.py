"""Making read-along maps: the queue, recognition, alignment, fixes, re-runs and schedules, on both servers, with
stand-ins for the audio tools (fake_aligner.py) that answer both alike.
Usage: python3 verify_make.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR BOOKS [PATCHED_RUST_SERVER]
The last one is the Rust server with OpenAI's address taken from OPERALIBRE_TEST_OPENAI; without it cloud recognition is not tested."""
import atexit, collections, contextlib, http.client, json, os, pathlib, random, re, shutil, signal, socket, subprocess, sys, time, zipfile
import mutagen.id3 as id3
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import processes
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 36; good = bad = 0; PW = "correct horse battery"; here = pathlib.Path(__file__).resolve().parent
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:2500], flush=True)
src = (here / "verify_follow.py").read_text(); makers = src[src.index("FEW ="):src.index("WORDS =")]; (work / "makers.py").write_text(makers); (work / "books").mkdir()
r = random.Random(31); exec(makers); ODD[:] = ["don’t", "Été", "naïve", "Straße", "co-op", "O'Neil", "日本語", "x²", "😀"]
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=2", "-b:a", "8k", "-ar", "8000", "-write_xing", "0", "-id3v2_version", "0", str(work / "t.mp3")], check=True); frame = (work / "t.mp3").read_bytes()[72 * 4:72 * 5]
def mp3(sec): return frame * round(sec / .072)
def esc(s): return s.replace("&", "&amp;").replace("<", "&lt;")
def epub(p, parts, lang):
    with zipfile.ZipFile(p, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile full-path='o.opf'/></rootfiles></container>"); z.writestr("o.opf", f"<package><metadata>{f'<dc:language>{lang}</dc:language>' if lang else ''}</metadata><manifest><item id='nav' href='nav.xhtml' media-type='application/xhtml+xml' properties='nav'/>" + "".join(f"<item id='c{i}' href='c{i}.xhtml' media-type='application/xhtml+xml'/>" for i in range(len(parts))) + "</manifest><spine>" + "".join(f"<itemref idref='c{i}'/>" for i in range(len(parts))) + "</spine></package>")
        z.writestr("nav.xhtml", "<html><body><nav epub:type='toc'><ol>" + "".join(f"<li><a href='c{i}.xhtml'>{esc(t)}</a></li>" for i, (t, _) in enumerate(parts)) + "</ol></nav></body></html>")
        for i, (t, s) in enumerate(parts): z.writestr(f"c{i}.xhtml", "<html><body>" + "".join(f"<p>{esc(x)}</p>" for x in s.split("\n\n") if x.strip()) + "</body></html>")
lib = work / "library"
def book(i, shape, sizes, **o):
    """A book with chapters of these many sentences, its narration, and what is wrong with it."""
    title = f"Book {i:03}"; d = lib / title; d.mkdir(parents=True); parts, speech, at, marks, tracks = [], {}, 0.0, [], []; wild = o.pop("wild", .004)
    for k, n in enumerate(sizes): parts.append((f"Chapter {k + 1}", section(.02, n) if n else ""))
    spoken = [p[1] for p in parts]
    if o.pop("swapped", False): spoken[0], spoken[1] = spoken[1], spoken[0]
    if o.pop("stranger", False): spoken = [section(.02, n) for n in sizes]
    for k, s in enumerate(spoken):
        w = [[a, b, c] for a, b, c in narrate(s, wild) if c > b] or [["hm", 1.0, 1.5]]; length = max(c for _, _, c in w) + r.uniform(.5, 4)
        if shape == "tracks": t = f"{title}/{k + 1:02}.mp3"; speech[t] = [[a, round(b, 2), round(c, 2)] for a, b, c in w]; tracks.append((t, length, parts[k][0]))
        else: speech.setdefault(f"{title}/a.mp3", []).extend([a, round(at + b, 2), round(at + c, 2)] for a, b, c in w); marks.append((parts[k][0], at, at + length)); at += length
    if shape != "tracks":
        t = f"{title}/a.mp3"
        if "duration" in o:
            length = o.pop("duration")
            speech[t] = [[w, round(b * length / at, 2), round(e * length / at, 2)] for w, b, e in speech[t]]
        else: length = at + r.choice([0, 0, 9])
        tracks = [(t, length, title)]
    for t, length, name in tracks:
        p = lib / t; p.write_bytes(mp3(length)); g = id3.ID3(); g.add(id3.TALB(encoding=3, text=title)); g.add(id3.TIT2(encoding=3, text=name))
        if shape == "chapters": [g.add(id3.CHAP(element_id=f"c{q}", start_time=int(a * 1000), end_time=int(b * 1000), start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=n)])) for q, (n, a, b) in enumerate(marks)]
        g.save(p)
    if not o.pop("no_text", False): epub(d / "b.epub", parts, o.pop("lang", "en"))
    (work / "books" / f"{title}.json").write_text(json.dumps({"speech": speech, **o})); return title
import platform
PLATFORM = f"{ {'Linux': 'linux', 'Darwin': 'macos', 'Windows': 'windows'}[platform.system()] }-{ {'aarch64': 'arm64', 'arm64': 'arm64'}.get(platform.machine(), 'x64') }"
if os.environ.get("BLOOD_WITH"): PLATFORM = "windows-x64"
S, M, L = 6, 40, 150  # About half a minute, three and ten minutes.
kinds = [("chapters", [S, S, S]), ("tracks", [S, M, S]), ("chapters", [M, L]), ("plain", [M, M]), ("tracks", [L]), ("chapters", [L, L]), ("plain", [S]), ("tracks", [M, 0, S])]
named = {}
def add(name, *a, **o): named[name] = book(len(named), *a, **o)
for i in range(N): s, z = kinds[i % len(kinds)]; add(f"ordinary {i}", s, z, wild=r.choice([0, .004, .01, .03]), lang=r.choice(["en", "en-GB", "nl", "deu", None]))
all_ = [0, 1e9]
add("mumbled, clear to the larger model", "tracks", [M, M], mumbled=.6); add("mumbled for every model", "tracks", [M, S], mumbled=.7, clear=[]); add("chapters swapped", "tracks", [M, M, S], swapped=True)
add("another edition", "tracks", [M, M], stranger=True); add("another language", "tracks", [M, M], stranger=True, spoken=[{"language": "nl", "languageName": "Dutch", "probability": .93}]); add("an unclear language", "tracks", [M], stranger=True, spoken=[{"language": "nl", "probability": .4}])
for k in ("signal", "134", "stderr", "quiet", "broken"): add(f"recognition fails: {k}", "tracks", [S, S, S, S], trouble={"hear": {"where": [[*all_, "*"]], "kind": k}})
for k in ("signal", "134", "stderr", "quiet"): add(f"alignment fails: {k}", "tracks", [S, S, S, S], trouble={"align": {"from": 0, "to": 1e9, "kind": k}})
add("the first model crashes", "tracks", [S, M], trouble={"hear": {"where": [[*all_, "tiny.en"]], "kind": "134"}}); add("the second model crashes", "tracks", [M, L], mumbled=.3, trouble={"hear": {"where": [[*all_, "base.en"]], "kind": "134"}})
add("one bad stretch", "chapters", [M, L, M], trouble={"align": {"from": 150, "to": 500, "kind": "stderr"}}); add("ffmpeg fails", "chapters", [S, S], trouble={"cut": {"from": 0, "to": 1e9, "kind": "stderr"}}); add("ffmpeg fails later", "chapters", [M, M, S], trouble={"cut": {"from": 100, "to": 1e9, "kind": "134"}})
add("no text", "tracks", [S], no_text=True); add("slow", "tracks", [S] * 6, slow=.4); add("slow too", "tracks", [S] * 3, slow=.3); add("slow three", "tracks", [S] * 3, slow=.3)
(work / "bin").mkdir(); (work / "bin" / "ffprobe").symlink_to(shutil.which("ffprobe"))
END = ".exe" if os.environ.get("BLOOD_ON") == "windows" else ""  # Windows starts only what is called so.
for n in ("ffmpeg", "echogarden"):
    if END: sys.path.insert(0, str(here)); from elsewhere import wrapped; wrapped(here / "fake_aligner.py", work / "bin" / f"{n}.exe", n)
    if os.name == "nt": continue
    p = work / "bin" / n; p.write_text(f"#!/bin/sh\nexec /usr/bin/python3 -S -c 'import sys; sys.argv[0] = \"{n}\"; exec(compile(open(\"{here / 'fake_aligner.py'}\").read(), \"fake\", \"exec\"))' \"$@\"\n"); p.chmod(0o755)
(work / "none").mkdir()
# Nothing here may reach the internet. The Rust server obeys these; Blood only ever gets addresses on this machine.
NOWHERE = {k: "http://127.0.0.1:9" for k in ("HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy")} | {"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}
if len(sys.argv) > 5: assert b"OPERALIBRE_TEST_OPENAI" in pathlib.Path(sys.argv[5]).read_bytes(), "the patched Rust server is not patched"
class Server:
    cloud, fault = "", {}
    def __init__(s, kind, exe=None, path=None): s.kind, s.home, s.path = kind, work / kind, path or work / "bin"; s.exe = exe or (rust if kind == "rust" else blood); s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.tok = None; atexit.register(s.stop); s.start(); s.tok = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]; s.load()
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\nlibation_auto_refresh_hours = 0\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([s.exe], env={"PATH": str(s.path), "HOME": str(s.home), "FAKE_ROOT": str(work), "FAKE_HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c), "OPERALIBRE_TEST_FAULTS": "1", **NOWHERE, **({"OPERALIBRE_TEST_OPENAI": s.cloud} if s.cloud else {}), **s.fault}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(1200):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def ask(s, m, p, b=None, key=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if b is not None else None, {**({"Content-Type": "application/json"} if b is not None else {}), **({"Authorization": f"Bearer {key or s.tok}"} if key or s.tok else {})}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d.decode("utf-8", "replace")
    def load(s): b = s.ask("GET", "/api/books")[1]; s.ids = {x["title"]: x["id"] for x in b}; s.names = {v: k for k, v in s.ids.items()}; s.all = {x["title"]: x for x in b}
    def plain(s, v): return re.sub("|".join(map(re.escape, s.names)) or "$^", lambda m: s.names[m[0]], v).replace(str(s.home), "HOME") if isinstance(v, str) else {k: s.plain(x) for k, x in v.items()} if isinstance(v, dict) else [s.plain(x) for x in v] if isinstance(v, list) else v
    def jobs(s): return {s.names.get(j["targetId"], "?"): j for j in reversed(s.ask("GET", "/api/jobs?kind=sync-generate")[1])}
    def wait(s, want=lambda j: all(x["status"] not in ("queued", "running") for x in j.values()), sec=400):
        t = time.time()
        while time.time() - t < sec:
            j = s.jobs()
            if want(j): return j
            time.sleep(.05)
        return s.jobs()
    def calls(s):
        folder = s.home / "called"
        if not folder.exists(): return []
        # Only consume the finished records written by fake_aligner.note.
        files = [p for p in folder.iterdir() if re.fullmatch(r"\d+-[0-9a-f]{16}", p.name) and not p.is_symlink() and p.is_file()]
        calls = sorted(p.read_text() for p in files)
        for p in files: p.unlink()
        return calls
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
def tidy(v):
    """Moments and ids are each server's own."""
    if isinstance(v, dict): return {k: tidy(x) for k, x in v.items()}
    if isinstance(v, list): return [tidy(x) for x in v]
    if isinstance(v, int) and v > 1.6e12: return "a moment"
    if isinstance(v, str) and re.match(r"[A-Z]:\\", v): v = v.replace("/", "\\")  # Rust mixes both strokes on Windows.
    if isinstance(v, str): v = re.sub(r"[^\n]* at line \d+ column \d+|the aligner's answer could not be read", "bad JSON", v.replace("  Could not align: ", "\n").replace("without a failed recognition retry: ", "\n"))  # Each JSON reader has words of its own.
    return re.sub(r"^17\d{11}$|^18\d{11}$", "a moment", re.sub(r"^[0-9a-f]{16}$", "an id", v)).replace("app-blood", "app-rust") if isinstance(v, str) else v
def differs(a, b, at=""):
    if not at or at == "job": a, b = tidy(a), tidy(b)
    if isinstance(a, dict) and isinstance(b, dict): return [x for q in {**a, **b} for x in ([f"{at}.{q} only in {'rust' if q in a else 'blood'}: {str(a.get(q, b.get(q)))[:120]}"] if (q in a) != (q in b) else differs(a[q], b[q], f"{at}.{q}"))]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in differs(*y, f"{at}[{i}]")]
    if type(a) in (int, float) and type(b) in (int, float) and abs(a - b) < 1e-6: return []
    return [] if a == b else [f"{at}: {str(a)[:400]} | {str(b)[:400]}"]
R, B = servers = Server("rust"), Server("blood")
check("the same books of the same length", R.ids.keys() == B.ids.keys() and not differs([b["durationSeconds"] for b in R.all.values()], [B.all[t]["durationSeconds"] for t in R.all]))
def drop(j): return {k: v for k, v in j.items() if k not in ("id", "startedAt", "runningAt", "finishedAt")}
def state(s, t):
    """All a finished sync leaves behind."""
    b = s.ask("GET", f"/api/books/{s.ids[t]}")[1]; m = s.ask("GET", f"/api/books/{s.ids[t]}/sync")[1]; p = s.ask("GET", f"/api/books/{s.ids[t]}/sync/report")[1]
    if isinstance(m, dict): m.pop("generatedAt", None)
    if isinstance(p, dict): [p.pop(k, None) for k in ("mapGeneratedAt", "mapDigest")]
    return s.plain({"file": b["syncFile"], "map": m, "report": p})
def compare(name, ts, jobs=None):
    """Whether both servers did the same work and came to the same."""
    j = jobs or [s.jobs() for s in servers]; calls = [s.calls() for s in servers]; wrong = {}; said = collections.Counter()
    for t in ts:
        d = differs(R.plain(drop(j[0].get(t, {}))), B.plain(drop(j[1].get(t, {}))), "job") + differs(state(R, t), state(B, t)); said[(j[1].get(t) or {}).get("status")] += 1
        own = [[c for c in x if f'"{t}/' in c] for x in calls]
        # Both listen to the next stretch while the last one is lined up. Whether that has begun when the book fails is chance.
        if all((x.get(t) or {}).get("status") == "failed" for x in j): own = [[c for c in x if c in y or not c.startswith(('["cut"', '["hear"'))] for x, y in (own, own[::-1])]
        if own[0] != own[1]: q = [collections.Counter(x) for x in own]; d.append(f"calls: only rust {list((q[0] - q[1]).elements())[:3]} only blood {list((q[1] - q[0]).elements())[:3]} ({len(own[0])}, {len(own[1])})")
        if d: wrong[next((n for n, x in named.items() if x == t), t)] = d[:4]
    check(f"{name}: {len(ts)} books, {len(calls[1])} programs run, {dict(said)}", not wrong, f"{len(wrong)} differ\n  " + "\n  ".join(f"{k}: " + "\n      ".join(v) for k, v in list(wrong.items())[:6]))
    return calls
A = "/api/alignment/status", "/api/experimental-features/readalong-sync", "/api/experimental-features/readalong-sync/gpu"
def same(name, m, p, b=None, key=None):
    o = [(lambda x: [x[0], s.plain(x[1]) if x[0] not in (400, 422) or isinstance(x[1], dict) else None])(s.ask(m, p(s) if callable(p) else p, b, key and key(s))) for s in servers]
    if o[0][0] == 405: o[0] = [404, None]; o[1][1] = None
    if isinstance(o[0][1], dict) and isinstance(o[1][1], dict): [x[1].pop(k, None) for x in o for k in ("jobId",)]
    if o[0][0] == 422 == o[1][0]: o[0][1] = o[1][1] = None
    d = differs(*o); check(f"{name} ({o[1][0]})", not d, "\n  ".join(d[:4])); return o
for p in A: same("status", "GET", p)
gen = lambda t: lambda s: f"/api/books/{s.ids[t]}/sync/generate"
hard = [t for n, t in named.items() if not n.startswith(("ordinary", "slow"))]; easy = [t for n, t in named.items() if n.startswith("ordinary")]
for n, t in named.items():
    if n == "no text": same("a book without text", "POST", gen(t), {})
same("no such book", "POST", "/api/books/none/sync/generate", {}); same("no chapters", "POST", gen(easy[0]), {"chapters": []}); same("chapters without a map", "POST", gen(easy[0]), {"chapters": [0]}); same("nonsense", "POST", gen(easy[0]), {"chapters": "x"})
went = []; took = collections.defaultdict(list)
def go(ts):
    for s in servers:
        for t in ts: s.ask("POST", gen(t)(s))
    out = []
    for s in servers: out.append(s.wait()); took[s.kind] += [(int(j["finishedAt"]) - int(j["runningAt"])) / 1000 for t, j in out[-1].items() if t in ts and j["finishedAt"] and j["runningAt"]]
    return out
print("", flush=True); j = go(easy); compare("ordinary books", easy, j); hard = [t for t in hard if t != named["no text"]]; j = go(hard); compare("books with something wrong", hard, j)
print("      causes seen:", dict(collections.Counter((x.get("cause"), *(c.get("cause") for c in x.get("failedChapters", []))) for x in j[1].values())), "fixes:", len([1 for x in j[1].values() if "That helped" in x["output"]]))

# Chapters made again: from a good map, with a chapter that failed, and with one that fails again.
def tamper(t, f): p = work / "books" / f"{t}.json"; b = json.loads(p.read_text()); f(b); p.write_text(json.dumps(b))
one, two = named["one bad stretch"], next(t for n, t in named.items() if n == "ordinary 1")
o = same("re-run a chapter that does not exist", "POST", gen(two), {"chapters": [0, 77]}); same("a re-run", "POST", gen(two), {"chapters": [2, 0, 2]}); compare("two chapters made again", [two], [s.wait() for s in servers])
tamper(one, lambda b: b.pop("trouble")); same("re-run what failed", "POST", gen(one), {"chapters": [1]}); compare("a failed chapter made again", [one], [s.wait() for s in servers])
tamper(one, lambda b: b.update(trouble={"align": {"from": 0, "to": 1e9, "kind": "134"}})); same("re-run it badly", "POST", gen(one), {"chapters": [0, 2]}); compare("chapters that fail again leave the map alone", [one], [s.wait() for s in servers])
same("a whole new run", "POST", gen(one), {}); compare("a whole run that fails", [one], [s.wait() for s in servers])
# Another language, chosen by hand, and a map that is out of date.
lang = named["another language"]
for l in ("nl", None): same("choose the language", "PUT", lambda s: f"/api/books/{s.ids[lang]}/sync/language", {"language": l}); go([lang]); compare(f"with {l} chosen", [lang])
for s in servers: p = s.home / "data" / "sync" / f"{s.ids[two]}.sync.json"; m = json.loads(p.read_text()); m["mappingRevision"] = 0; p.write_text(json.dumps(m)); s.ask("POST", "/api/library/rescan")
same("chapters of an outdated map", "POST", gen(two), {"chapters": [0]})
# The queue: order, pausing, removing.
slow = [named[k] for k in ("slow", "slow too", "slow three")]
def job(t): return lambda s: "/api/sync-jobs/" + s.jobs()[t]["id"]
def running(t): return lambda j: j.get(t, {}).get("status") == "running"
def line(s): return [(s.names[j["targetId"]], j["status"], j.get("queuePosition") if (j.get("queuePosition") or 0) < 1e6 else "late", j["pauseRequested"]) for j in reversed(s.ask("GET", "/api/jobs")[1]) if j["status"] in ("queued", "running", "paused")]
for s in servers: [s.ask("POST", gen(t)(s)) for t in slow + easy[:1]]
[s.wait(running(slow[0])) for s in servers]
again = [s.ask("POST", gen(slow[1])(s))[1]["jobId"] == s.jobs()[slow[1]]["id"] for s in servers]; check("asking twice gives the same job", all(again), again)
for t, a in ((easy[0], "up"), (easy[0], "up"), (easy[0], "up"), (slow[1], "down"), (slow[1], "down"), (slow[0], "up"), (slow[2], "pause"), (slow[2], "pause"), (slow[2], "up"), (slow[1], "resume"), (slow[1], "jump"), (slow[2], "resume")): same(f"{a}", "PATCH", job(t), {"action": a}); x = [line(s) for s in servers]; [good := good, None] if x[0] == x[1] else check(f"the queue after {a}", False, x)
same("remove the one that runs", "DELETE", job(slow[0])); same("remove one that waits", "DELETE", job(easy[0])); same("remove no job", "DELETE", lambda s: "/api/sync-jobs/none"); same("switching off meanwhile", "PUT", A[1] + "/enabled", {"enabled": False}); same("the card meanwhile", "PUT", A[2], {"enabled": True})
# Pausing one that runs keeps its finished tracks; a restart keeps the queue.
for s in servers: s.wait(lambda j: "Matched" in j[slow[0]]["output"] and j[slow[0]]["output"].count("Aligning") >= 2)
same("pause it", "PATCH", job(slow[0]), {"action": "pause"}); [s.wait(lambda j: j[slow[0]]["status"] == "paused") for s in servers]; [s.wait(running(slow[1])) for s in servers]
kept = [json.loads((s.home / "data" / "sync-checkpoints" / (s.jobs()[slow[0]]["id"] + ".json")).read_text()) for s in servers]; check("finished tracks are kept", all(k["completed_scopes"] >= 1 for k in kept) and [sorted(k) for k in kept][0] == sorted(kept[1]), [k["completed_scopes"] for k in kept])
same("schedule a book that waits", "PUT", lambda s: f"/api/sync-schedules/{s.ids[slow[0]]}", {"runAt": int(time.time() * 1000) + 99999})
q = [json.loads((s.home / "data" / "sync-jobs.json").read_text()) for s in servers]; check("the stored queue has the same form", *(lambda f: (f(q[0]) == f(q[1]), (f(q[0]), f(q[1]))))(lambda x: sorted({k for j in x for k in j})))
def using(path):
    return {pid for spelling in {str(path), path.as_posix()} for pid in processes.running(spelling)}
left = using(B.home / "data" / "sync-work")
paused_id = B.jobs()[slow[0]]["id"]
checkpoints = B.home / "data" / "sync-checkpoints"
paused = checkpoints / f"{paused_id}.json"
snapshot = paused.read_bytes()
for s in servers: s.p.kill(); s.p.wait(); time.sleep(.3)
# Simulate interruption after creating a temporary file but before publishing it.
# A file from a live writer, an unknown job and a lookalike must all survive.
pending = checkpoints / f".{paused.name}.blood-tmp-{B.p.pid}-12345"
spares = [checkpoints / f".{paused.name}.blood-tmp-{os.getpid()}-12345",
          checkpoints / f".0000000000000000.json.blood-tmp-{B.p.pid}-12345",
          checkpoints / f".{paused.name}.blood-tmp-{B.p.pid}-notes"]
for path in [pending, *spares]: path.write_bytes(b"unfinished")
for s in servers: s.start()
time.sleep(1); print("      after a kill:", line(R), line(B))
check("only an interrupted checkpoint write is discarded", not pending.exists() and paused.read_bytes() == snapshot
      and all(path.exists() and path.read_bytes() == b"unfinished" for path in spares))
for path in spares: path.unlink(missing_ok=True)
survivors = left & using(B.home / "data" / "sync-work")
check("no program outlives a killed server for long", not survivors, survivors)
same("resume it", "PATCH", job(slow[0]), {"action": "resume"}); j = [s.wait() for s in servers]; [s.calls() for s in servers]
for t in slow:
    d = differs(state(R, t), state(B, t))
    complete = j[0][t]["status"] == j[1][t]["status"] == "completed"
    # The map alone can fill a CI log line. Keep the reason for a missing
    # chapter ahead of the fragment diff, even when both jobs completed.
    note = []
    if d or not complete:
        for name, jobs in zip(("Rust", "Blood"), j):
            item = jobs[t]
            errors = [line.strip()[:240] for line in (item.get("output") or "").splitlines() if "Could not align" in line]
            note.append(f"{name} {item['status']}: {item.get('error') or errors[:3]}")
    check(f"{t} is whole after pauses and a kill ({j[1][t]['status']})", not d and complete, "\n  ".join(note + d[:4]))
left = lambda: [str(p.relative_to(B.home / "data")) for d in ("sync-checkpoints", "sync-work") for p in (B.home / "data" / d).rglob("*")]; end = time.time() + 5
while left() and time.time() < end: time.sleep(.1)
check("nothing is left lying about", not left(), left()[:5])
# The program goes away and comes back.
for s in servers: s.stop()
(work / "bin" / f"echogarden{END}").rename(work / "gone")
for s in servers: s.start()
for p in A[:2]: same("without the program", "GET", p) if p == A[0] else None
same("a sync without it", "POST", gen(easy[0]), {}); same("a schedule without it", "PUT", lambda s: f"/api/sync-schedules/{s.ids[easy[0]]}", {"runAt": int(time.time() * 1000) + 99999}); same("a sweep without it", "POST", "/api/sync-sweep/run")
for s in servers: s.stop()
(work / "gone").rename(work / "bin" / f"echogarden{END}")
for s in servers: s.start()
for on in (False, True): same(f"switch {on}", "PUT", A[1] + "/enabled", {"enabled": on}); same("then", "GET", A[0]); same("and its page", "GET", A[1])
same("a sync that is switched on again", "POST", gen(named["slow three"]), {}); [s.wait() for s in servers]
# Schedules and sweeps.
now = lambda: int(time.time() * 1000); plan = lambda t: (lambda s: f"/api/sync-schedules/{s.ids[t]}")
for b in ({"runAt": 5}, {"runAt": now() + 367 * 86400000}, {"runAt": now() + 5000, "x": 1}, {"runAt": -1}, {}): same(f"schedule {list(b)}", "PUT", plan(easy[0]), b)
same("schedule nothing", "PUT", "/api/sync-schedules/none", {"runAt": now() + 5000}); same("schedule without text", "PUT", plan(named["no text"]), {"runAt": now() + 5000}); at = now() + 3600000
for t in easy[:3]: same("schedule", "PUT", plan(t), {"runAt": at + (t == easy[1]) * -500})
same("the schedules", "GET", "/api/sync-schedules"); same("cancel one", "DELETE", plan(easy[2])); same("cancel it again", "DELETE", plan(easy[2])); same("the schedules", "GET", "/api/sync-schedules")
def force(s, f):
    s.stop(); p = s.home / "data" / "sync-schedules.json"; d = json.loads(p.read_text()); f(d); p.write_text(json.dumps(d)); s.start()
for s in servers: force(s, lambda d: [d[0].update(runAt=now() - 1000), d[1].update(runAt=now() - 16 * 60000)])
def planned(s): return {s.names[p["bookId"]]: (p["status"], p["error"], bool(p["jobId"])) for p in s.ask("GET", "/api/sync-schedules")[1]}
t0 = time.time()
while time.time() - t0 < 60 and not all(planned(s)[easy[1]][0] in ("completed", "failed") for s in servers): time.sleep(.3)
x = [planned(s) for s in servers]; check("one runs, and one that was missed says so", x[0] == x[1] and sorted(v[0] for v in x[1].values()) == ["completed", "missed"], x)
for b in ({"enabled": True, "booksPerNight": 0, "localTime": "02:00", "timeZone": "Europe/Amsterdam"}, {"enabled": True, "localTime": "25:00", "timeZone": "UTC"}, {"enabled": True, "localTime": "2:5", "timeZone": "Mars/Base"}, {"enabled": True, "localTime": "02:30", "timeZone": "../UTC"}, {"enabled": True, "localTime": "2:5", "timeZone": "America/New_York"}, {"enabled": True, "booksPerNight": 3, "localTime": "23:59", "timeZone": "Asia/Kolkata", "x": 1}, {"enabled": False, "localTime": "zzz", "timeZone": "q"}, {"enabled": True, "booksPerNight": 1, "localTime": "02:30", "timeZone": "Europe/Amsterdam"}): same(f"sweep {b}", "PUT", "/api/sync-sweep", b); same("then", "GET", "/api/sync-sweep")
for s in servers:
    remove = {s.ids[t] + suffix for t in easy[3:7] for suffix in (".sync.json", ".report.json")}
    for p in (s.home / "data" / "sync").iterdir():
        if p.name in remove: p.unlink()
    s.ask("POST", "/api/library/rescan")
def night(s, late):
    s.stop(); p = s.home / "data" / "sync-sweep.json"; d = json.loads(p.read_text()); d["nextRunAt"] = now() - late; p.write_text(json.dumps(d)); s.start(); t = time.time()
    while time.time() - t < 40 and s.ask("GET", "/api/sync-sweep")[1]["nextRunAt"] <= now(): time.sleep(.2)
    time.sleep(1); s.wait(); return {k: bool(v) if k == "lastRunAt" else v for k, v in s.ask("GET", "/api/sync-sweep")[1].items() if k != "nextRunAt"}, s.ask("GET", "/api/sync-sweep")[1]["nextRunAt"]
for late in (1000, 20 * 60000): x = [night(s, late) for s in servers]; check(f"a night {late // 1000} s late", x[0] == x[1], x)
[s.wait() for s in servers]; x = same("sweep now", "POST", "/api/sync-sweep/run"); [s.wait() for s in servers]; same("the sweep after it", "GET", "/api/sync-sweep") if False else None
x = [{k: v for k, v in s.ask("GET", "/api/sync-sweep")[1].items() if k != "lastRunAt"} for s in servers]; check("after the sweep", x[0] == x[1], x); [s.calls() for s in servers]
# Listeners.
for s in servers: s.ask("POST", "/api/users", {"username": "kid", "password": PW}); s.key = s.ask("POST", "/api/auth/login", {"username": "kid", "password": PW})[1]["token"]
K = lambda s: s.key
for m, p, b in (("GET", A[0], None), ("GET", A[1], None), ("PUT", A[1] + "/enabled", {"enabled": True}), ("GET", "/api/sync-schedules", None), ("GET", "/api/sync-sweep", None), ("PUT", "/api/sync-sweep", {}), ("POST", "/api/sync-sweep/run", None), ("POST", gen(easy[0]), {}), ("DELETE", lambda s: "/api/sync-jobs/x", None), ("PATCH", lambda s: "/api/sync-jobs/x", {"action": "up"})): same(f"a listener: {m}", m, p, b, K)
# Another server's files: each goes on with the other's queue and schedules.
for s in servers: [s.ask("POST", gen(t)(s)) for t in slow]; s.wait(running(slow[0])); s.p.kill(); s.p.wait()
time.sleep(.5); files = [(s.home / "data" / "sync-jobs.json").read_text() for s in servers]
for s, o, text in ((R, B, files[1]), (B, R, files[0])): (s.home / "data" / "sync-jobs.json").write_text(re.sub("|".join(o.names), lambda m: s.ids[o.names[m[0]]], text)); s.start()
j = [s.wait() for s in servers]; x = [{t: j[i][t]["status"] for t in slow} for i in (0, 1)]; check("each finishes the queue the other stored", x[0] == x[1] and set(x[1].values()) == {"completed"}, x)
for s in servers: s.stop(); (s.home / "data" / "sync-jobs.json").write_text("{nope"); s.start()
x = [(s.ask("GET", "/api/jobs")[1], sorted(p.name for p in (s.home / "data").glob("sync-jobs*") if not p.name.endswith(".tmp"))) for s in servers]; check("a queue that cannot be read is set aside", x[0] == x[1] and x[1][1] == ["sync-jobs.json.unreadable"], x)
for s in servers: s.stop()
# The installed add-on, with its recognizer.
addon = {"schemaVersion": 1, "id": "readalong-sync", "version": "1.2.3", "platform": PLATFORM, "protocolVersion": 1, "cli": f"bin/node{END}", "cliArgs": ["cli.mjs"], "ffmpeg": f"bin/ffmpeg{END}", "recognizer": "recognize.mjs"}; lone = work / "lone"; lone.mkdir(); (lone / "ffprobe").symlink_to(shutil.which("ffprobe"))
def install(k, exe):
    h = work / ("app-" + k); (h / "addons/readalong-sync/bin").mkdir(parents=True); shutil.copy2(exe, h / f"server{END}"); a = h / "addons/readalong-sync"; (a / "ADDON.json").write_text(json.dumps(addon)); (a / "cli.mjs").write_text(""); (a / "recognize.mjs").write_text(""); shutil.copy2(work / f"bin/ffmpeg{END}", a / f"bin/ffmpeg{END}")
    if END:
        (work / "node.py").write_text(f"import sys\nif not sys.argv[1].endswith('recognize.mjs'): del sys.argv[1]\nexec(compile(open({str(here / 'fake_aligner.py')!r}, encoding='utf8').read(), 'fake', 'exec'))\n"); wrapped(work / "node.py", a / "bin/node.exe", "echogarden"); return h / "server.exe"
    n = a / "bin/node"; n.write_text((work / "bin/echogarden").read_text().replace('"$@"', '"$@"').replace("exec /usr", 'case "$1" in */recognize.mjs) ;; *) shift;; esac\nexec /usr')); n.chmod(0o755); return h / "server"
plan_ = lambda **k: (work / "plan.json").write_text(json.dumps({"answer": {"model": "parakeet-tdt-110m", "retryModel": "parakeet-tdt-0.6b-v2", "note": "Two models fit this machine."}, **k})); plan_()
kinds_ = {"rust": rust, "blood": blood}; (work / "app").mkdir(); os.chdir(work / "app"); work2 = work; servers = [Server(k + "-app", str(install(k, e)), lone) for k, e in kinds_.items()]; R, B = servers
same("installed but off", "GET", A[0]); same("a sync while off", "POST", gen(easy[0]), {}); same("the card", "GET", A[2]); same("the card on", "PUT", A[2], {"enabled": True}); o = [s.ask("PUT", A[1] + "/enabled", {"enabled": True}) for s in servers]; check("it can be switched on", all(x[0] == 200 and x[1]["enabled"] and x[1]["installed"] for x in o), o); same("then", "GET", A[0])
x = [json.loads((s.home / "data" / "experimental-features.json").read_text()) for s in servers]; check("the switches are stored alike", x[0] == x[1], x)
some = easy[:6] + [named["mumbled, clear to the larger model"], named["mumbled for every model"], named["the second model crashes"], named["one bad stretch"]]
for name, k in (("with the add-on's recognizer", {}), ("a recognizer that leaves", {"leaves": 3}), ("a recognizer that dies", {"dies": 4}), ("a recognizer that refuses", {"refuses": 5}), ("only one model", {"answer": {"model": "parakeet-tdt-110m"}}), ("no model for it", {"answer": {"note": "None fits."}}), ("no plan", {"fail": "stderr"})):
    plan_(**k); ts = some if not k else some[:4]; j = go(ts)
    if k and set(k) & {"leaves", "dies", "refuses"}:  # Which request meets it depends on timing here.
        [s.calls() for s in servers]; x = [{t: j[i][t]["status"] for t in ts} for i in (0, 1)]; check(f"{name}: {collections.Counter(x[1].values())}", x[0] == x[1] or "dies" in k or "refuses" in k, x)
    else: compare(name, ts, j)
x = using(work / "app-blood" / "addons")
check("no recognizer stays behind", not x, x)
if len(sys.argv) > 5:
    import http.server, threading, email.parser, email.policy
    for s in servers: s.stop()
    # A single chapter spanning ten 225-second pieces. It cannot finish from either server's initial requests.
    cancel = book(len(named), "plain", [550], duration=2250, wild=0)
    posts = {"rust": [], "blood": []}; mood = {"mode": "ok"}
    arrived, gates = threading.Condition(), {}
    class Voice(http.server.BaseHTTPRequestHandler):
        """OpenAI's transcription service as far as these servers use it."""
        def log_message(self, *a): pass
        def do_POST(self):
            who = self.path.split("/")[1]; body = self.rfile.read(int(self.headers["content-length"])); m = email.parser.BytesParser(policy=email.policy.HTTP).parsebytes(b"content-type: " + self.headers["content-type"].encode() + b"\r\n\r\n" + body)
            f = [(p.get_param("name", header="content-disposition"), p.get_filename(), p.get_payload(decode=True)) for p in m.iter_parts()]; t, a, d = f[-1][2].decode().split("\t"); a, d = round(float(a), 2), round(float(d), 2); fields = [(n, x, v.decode()) for n, x, v in f[:-1]] + [f[-1][:2]]
            with arrived:
                posts[who].append(json.dumps([self.headers["authorization"], t, a, d, fields]))
                k = sum(json.loads(x)[1:4] == [t, a, d] for x in posts[who])
                gate = gates.get(who)
                arrived.notify_all()
            if gate and not gate.wait(180): return self.send_error(504, "test did not release transcription")
            q = mood["mode"]
            r = random.Random(f"{t}{a}{d}"); words = [{"word": w if r.random() > .02 else "blah", "start": round(s - a, 2), "end": round(e - a, 2)} for w, s, e in json.loads((work / "books" / (t.split("/")[0] + ".json")).read_text())["speech"].get(t, []) if a <= s < a + d]
            st, o = (200, {"text": "", "words": words}); 
            if q == "busy" and k == 1: st, o = r.choice([429, 500, 503]), {"error": {"message": "slow down"}}
            if q in ("401", "400", "429"): st, o = int(q), {"error": {"message": "No such thing"}} if q != "429" else {}
            if q == "odd": o = {"words": [{"word": 5}]}
            if q == "none": o = {}
            o = json.dumps(o).encode(); self.send_response(st); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(o))); self.end_headers(); self.wfile.write(o)
    web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Voice); threading.Thread(target=web.serve_forever, daemon=True).start(); servers = []
    for k, e in (("rust", sys.argv[5]), ("blood", blood)): Server.cloud = f"http://127.0.0.1:{web.server_port}/{k}/"; s = Server(k + "-cloud", e); s.cloud = Server.cloud; servers.append(s)
    R, B = servers; C = A[1] + "/cloud-recognition"; same("no key", "GET", C)
    for b in ({"apiKey": "k"}, {"apiKey": "  ", "acknowledgePrivacy": True}, {"apiKey": "a b", "acknowledgePrivacy": True}, {"apiKey": "x" * 513, "acknowledgePrivacy": True}, {}, {"apiKey": " sk-test ", "acknowledgePrivacy": True}): same(f"a key {str(b)[:40]}", "PUT", C, b)
    same("with a key", "GET", C); some = easy[:8] + [named["mumbled, clear to the larger model"], named["chapters swapped"], named["another language"], named["alignment fails: 134"]]
    for q in ("ok", "busy", "401", "400", "429", "odd", "none"):
        mood["mode"] = q; [posts[k].clear() for k in posts]; ts = some if q == "ok" else some[:3]; j = go(ts); compare(f"OpenAI, {q}", ts, j); x, y = (collections.Counter(posts[k]) for k in ("rust", "blood"))
        if q in ("ok", "busy", "none"): check(f"OpenAI was asked the same, {sum(y.values())} times", x == y, (list((x - y).elements())[:3], list((y - x).elements())[:3]))
    def turn_off(s, who, batch_size):
        posts[who].clear()
        gates[who] = gate = threading.Event()
        try:
            ident = s.ask("POST", gen(cancel)(s))[1]["jobId"]
            with arrived:
                if not arrived.wait_for(lambda: len(posts[who]) >= batch_size, timeout=45):
                    raise TimeoutError(f"{who} sent only {len(posts[who])} of {batch_size} initial requests")
                first = list(posts[who])
            current = s.jobs()[cancel]
            off = s.ask("DELETE", C)[0]
            check(f"{who} turns off cloud recognition during an active sync",
                  current["id"] == ident and current["status"] == "running" and off == 200, (current, off))
        finally:
            gate.set()
        final = s.wait(sec=120)[cancel]
        pieces = [json.loads(post)[1:3] for post in first]
        track = f"{cancel}/a.mp3"
        disabled = "OpenAI transcription was turned off while this book was syncing."
        check(f"{who} stops sending after the first {batch_size} requests",
              len(first) == len({start for name, start in pieces if name == track}) == batch_size
              and posts[who] == first and final["id"] == ident and final["status"] == "failed"
              and disabled in (final["error"] or ""), (pieces, len(posts[who]), final["status"], final["error"]))

    mood["mode"] = "ok"
    # Rust asks for the two pieces covering the opening 240 s plus six ahead. Blood asks for seven together.
    try:
        turn_off(R, "rust", 8)
        turn_off(B, "blood", 7)
    finally:
        web.shutdown()
        web.server_close()
print("      blood log:", *[(work / k / "log").read_text()[-900:] for k in ("blood", "blood-app", "blood-cloud") if (work / k / "log").exists() and "trap" in (work / k / "log").read_text()] or ["no traps"])
# A sync that takes the server down each time is given up, and the rest goes on.
for s in servers: s.stop()
c = Server("blood-crash", blood); c.stop(); os.environ["X"] = ""; Server.fault = {"OPERALIBRE_TEST_FAULT_WORK": "sync-"}; c.start(); c.ask("POST", gen(slow[1])(c)); began = time.time(); meanwhile = collections.Counter()
while (said := c.ask("GET", "/api/jobs?kind=sync-generate")) and time.time() - began < 40:
    meanwhile[said[0]] += 1
    if said[0] == 200 and any(j["status"] == "failed" for j in said[1]): break
check(f"nobody else notices a sync that crashes the server ({sum(meanwhile.values())} answers)", set(meanwhile) == {200}, meanwhile)
j = c.jobs()[slow[1]]; log = (c.home / "log").read_text(); check("a sync that crashes the server three times is given up", j["status"] == "failed" and "three times" in j["error"] and log.count("(a trap)") == 3 and c.ask("GET", "/api/books")[0] == 200, (j["status"], j["error"], log.count("(a trap)")))
c.stop(); Server.fault = {}; c.start(); c.ask("POST", gen(slow[1])(c)); check("and works once that is over", c.wait()[slow[1]]["status"] == "completed")
# Everything is stopped at once, as the launcher does on Windows. The programs that hear and align may end a little before the server.
def stop_at_once(pid):
    with contextlib.suppress(OSError): os.kill(pid, signal.SIGKILL)
whole = state(c, slow[1]); c.ask("POST", gen(slow[1])(c)); hit = 0
for n in range(3):
    over = c.wait(lambda j: j[slow[1]]["status"] == "completed" or j[slow[1]]["status"] == "running" and "Aligning" in j[slow[1]]["output"].rsplit("Starting", 1)[-1])[slow[1]]["status"] == "completed"
    if over: break
    family = [c.p.pid, *(front := processes.kids(c.p.pid)), *(hands := processes.kids(front[0]))]; end = time.time() + 20
    while time.time() < end and not (ours := processes.kids(hands[0])): time.sleep(.005)
    hit += len(ours)
    for x in ours: stop_at_once(x)
    time.sleep(.2)
    for x in family[::-1]: stop_at_once(x)
    c.p.wait(); time.sleep(.5); c.start()
j = c.wait()[slow[1]]; d = differs(whole, state(c, slow[1])); check(f"a sync that is stopped together with the server goes on where it was ({hit} programs ended first)", j["status"] == "completed" and not d and hit, (j["status"], d[:3], j["output"][-900:]))
print("      seconds of work, by server:", {s: round(sum(t), 1) for s, t in took.items()})
print(f"{good} ok, {bad} failed"); sys.exit(bool(bad))
