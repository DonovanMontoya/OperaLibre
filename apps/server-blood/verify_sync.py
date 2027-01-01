"""Read-along maps: which one a book gets, sending it whole and by chapter, its grades, and recaps from it.
Usage: python3 verify_sync.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [BOOKS]"""
import atexit, collections, gzip, http.client, json, os, pathlib, random, re, shutil, socket, subprocess, sys, time, urllib.parse, zipfile
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 220; r = random.Random(29); good = bad = 0; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1300], flush=True)
def tone(sec): p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=300:d={sec}", "-b:a", "8k", "-ar", "8000", str(p)], check=True); return p.read_bytes()
TONES = {n: tone(n) for n in (40, 90, 150, 300, 600)}
VOCAB = "the a of and was meadow quiet été naïve 雪国 bees drifted lantern “where” don’t 😀 harbour R&D <so> winter river stone\u00a0wall co-op".split(" ")
def sentence(): return " ".join(r.choice(VOCAB) for _ in range(r.choice([1, 3, 6, 10, 18]))).capitalize() + r.choice([".", "!", "?", "…"])
def esc(s): return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
def epub(p, parts, base):
    with zipfile.ZipFile(p, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", f"<container xmlns='urn:oasis:names:tc:opendocument:xmlns:container'><rootfiles><rootfile full-path='{base}o.opf' media-type='application/oebps-package+xml'/></rootfiles></container>")
        z.writestr(f"{base}o.opf", "<package xmlns='http://www.idpf.org/2007/opf' version='3.0'><metadata/><manifest><item id='nav' href='nav.xhtml' media-type='application/xhtml+xml' properties='nav'/>" + "".join(f"<item id='c{i}' href='{h}' media-type='application/xhtml+xml'/>" for i, (h, t, s) in enumerate(parts)) + "</manifest><spine>" + "".join(f"<itemref idref='c{i}'/>" for i in range(len(parts))) + "</spine></package>")
        z.writestr(f"{base}nav.xhtml", "<html xmlns='http://www.w3.org/1999/xhtml' xmlns:epub='http://www.idpf.org/2007/ops'><body><nav epub:type='toc'><ol>" + "".join(f"<li><a href='{h}'>{esc(t)}</a></li>" for h, t, s in parts if t) + "</ol></nav></body></html>")
        for h, t, s in parts: z.writestr(base + h, f"<html xmlns='http://www.w3.org/1999/xhtml'><body>{f'<h1>{esc(t)}</h1>' if t and r.random() < .5 else ''}" + "".join(f"<p>{esc(x)}</p>" if r.random() < .5 else f"{esc(x)}\n " for x in s) + "</body></html>")
def seconds(x): return r.choice([round(x, 3), round(x, 1), x, float(int(x)), int(x)])
def sync_map(parts, length, base):
    """A map as the add-on, an older one or somebody's own script would leave it, of any quality."""
    f, t, keep, starts = [], r.uniform(0, 5), r.choice([1, 1, 1, 1, .99, .97, .9, .6, .1]), {}; total = sum(len(s) for _, _, s in parts) or 1
    for h, _, s in parts:
        for x in s:
            d = length / total * r.uniform(.6, 1.2)
            if r.random() < keep:
                w = x.split(); e = {"startSeconds": seconds(t), "endSeconds": seconds(t + d), "href": r.choice([base + h, h]) if r.random() < .02 else base + h, "text": x if r.random() < .97 else r.choice(["not in the book at all", "", "  ", x.upper()])}
                if r.random() < .8: at = 0; e["words"] = [[seconds(t + d * i / len(w)), seconds(t + d * (i + 1) / len(w)), i * 5, len(q)] for i, q in enumerate(w)]
                f.append(e)
            t += d
    if r.random() < .05: r.shuffle(f)
    m = {"version": r.choice([1, 2, 2]), "mappingRevision": 1, "generator": r.choice(["echogarden", "hand", "é\n\"x\""]), "generatedAt": str(r.randrange(10**9, 2 * 10**9)), "precision": "sentence", "fragments": f}
    for k in ("mappingRevision", "generator", "generatedAt", "precision"):
        if r.random() < .15: m.pop(k)
        elif r.random() < .05 and k != "mappingRevision": m[k] = None
    if r.random() < .6: m["recoveryGaps"] = [{"startSeconds": seconds(a := r.uniform(0, length)), "endSeconds": seconds(a + r.choice([1, 5, 40, 200, -3]))} for _ in range(r.choice([0, 0, 1, 2, 4]))]
    if r.random() < .1: m["precision"] = r.choice(["chapter", "word", ""])
    if r.random() < .1: m["extra"] = {"deep": [[[{"a": [1, -0.5e-3, True, None]}]]]}
    k = list(m); r.random() < .3 and r.shuffle(k); m = {q: m[q] for q in k}
    return json.dumps(m, ensure_ascii=r.random() < .3, indent=r.choice([None, None, 1]), separators=r.choice([None, (",", ":")]))
def spoiled(s):
    """Nearly JSON, or JSON with the wrong things in it."""
    a, b = s[:1], s[1:]
    return r.choice([s[:-1], s + " \n\t", s + "x", s + "{}", a + '"generator":"twice","generator":"x",' + b, a + '"n":01,' + b, a + '"n":1.,' + b, a + '"n":-,' + b, a + '"n":-0,' + b, a + '"n":1e+5,"o":2E-3,"p":0.10,' + b, a + '"n":1e,' + b, a + '"n":.5,' + b, a + '"n":+1,' + b, a + '"n":tru,' + b, a + '"n":nulll,' + b, a + '"n":[true,false,null],' + b, a + '"n":[1,],' + b, a + '"n":{"a":1,},' + b, a + '"n":[1 2],' + b, a + '"n":[}],' + b, a + "'n':1," + b, a + "n:1," + b, a + '"n":"a\tb",' + b, a + '"n":"\\x",' + b, a + '"n":"\\u12g4",' + b, a + '"n":"\\u00e9\\\\\\"\\/",' + b, a + ',"n":1,' + b, "\ufeff" + s, "", "  ", "null", "3", '"x"', "{}", "{ }", '{"fragments":[]}', '{"version":2,"fragments":[]}', '{"version":2,"fragments":{}}', '{"version":-1,"fragments":[]}',
        a + '"mappingRevision":"1",' + b.replace('"mappingRevision"', '"x"'), a + '"mappingRevision":1.0,' + b.replace('"mappingRevision"', '"x"'), a + '"mappingRevision":4294967296,' + b.replace('"mappingRevision"', '"x"'), a + '"mappingRevision":-1,' + b.replace('"mappingRevision"', '"x"'), a + '"mappingRevision":null,' + b.replace('"mappingRevision"', '"x"'), a + '"generatedAt":5,' + b.replace('"generatedAt"', '"x"'), a + '"generatedAt":[],' + b.replace('"generatedAt"', '"x"'), a + '"precis\\u0069on":"chapter",' + b.replace('"precision"', '"x"'), '{"version":2,"fragments":[{"startSeconds":1}]}', '{"version":2,"fragments":[],"n":' + "[" * 100 + "]" * 100 + "}"])
lib, kinds, made = work / "library", collections.Counter(), {}
def tag(p, title, chapters=()):
    t = id3.ID3(); t.add(id3.TALB(encoding=3, text=title)); t.add(id3.TIT2(encoding=3, text=chapters[0] if len(chapters) == 1 and isinstance(chapters[0], str) else title))
    if len(chapters) > 1: [t.add(id3.CHAP(element_id=f"c{i}", start_time=int(a * 1000), end_time=int(b * 1000), start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=n)])) for i, (n, a, b) in enumerate(chapters)]
    t.save(p)
for i in range(N):
    title = f"Bóok {i:03}"; loose = i % 9 == 8; d = lib if loose else lib / r.choice([f"Shelf {i:03}", f"Shelf {i:03}. v1.5"]); d.mkdir(parents=True, exist_ok=True)
    n = r.randint(1, 6); names = [r.choice([f"Chapter {k + 1}", f"{k + 1}. The {VOCAB[k + 5]}", f"Chapter {k + 1}: {VOCAB[k + 5]}"]) for k in range(n)]; base = r.choice(["", "OEBPS/", "a b/"])
    parts = [(f"t{k}.xhtml", names[k], [] if r.random() < .05 else [sentence() for _ in range(r.choice([2, 9, 40]))]) for k in range(n)]
    if r.random() < .3: parts.insert(0, ("front.xhtml", "", [sentence()]))
    shape = "chapters" if loose else r.choice(["chapters", "chapters", "tracks", "plain"]); stem = f"loose {i:03}" if loose else "a"
    if shape == "tracks":
        length = 0
        for k in range(n): q = r.choice([40, 150, 300]); length += q; (d / f"{k + 1:02}.mp3").write_bytes(TONES[q]); tag(d / f"{k + 1:02}.mp3", title, [names[k]])
        stem = "01"
    else:
        length = r.choice([90, 300, 600]); (d / f"{stem}.mp3").write_bytes(TONES[length]); c = sorted([0] + [r.uniform(1, length - 1) for _ in range(n - 1)]) + [length]
        tag(d / f"{stem}.mp3", title, [(names[k], c[k], c[k + 1]) for k in range(n)] if shape == "chapters" else ())
    if r.random() < .92: epub(d / f"{stem}.epub", parts, base)
    text = sync_map(parts, length, base); kind = r.choice(["good"] * 6 + ["bad", "none", "two", "made", "made"]); kinds[kind] += 1
    if kind == "bad": text = spoiled(text)
    name = r.choice([stem, stem.upper(), title, "somebody's"]) if not loose else r.choice([stem, stem, title, "stranger"])
    if kind in ("good", "bad", "two"): (d / (name + r.choice([".sync.json", ".sync.json", ".SYNC.json"]))).write_bytes(text.encode("utf-8", "surrogatepass"))
    if kind == "two": (d / f"0 other{i}.sync.json").write_text(sync_map(parts, length, base)); (d / ".sync.json").write_text("{}")
    made[title] = sync_map(parts, length, base) if r.random() < .8 else spoiled(text) if kind == "made" or r.random() < .3 else None
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
class Server:
    def __init__(s, kind): s.kind, s.home = kind, work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.tok, s.names = None, {}; atexit.register(s.stop); s.start()
    def start(s):
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if s.kind == "rust" else blood], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log)
        for _ in range(1200):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
    def raw(s, m, p, b=None, h={}, key=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {key or s.tok}"} if key or s.tok else {}), **h}); x = c.getresponse(); d = x.read(); c.close(); return x.status, {k.lower(): v for k, v in x.getheaders()}, d
    def ask(s, m, p, b=None, h={}, key=None):
        st, _, d = s.raw(m, p, b, h, key)
        try: return st, json.loads(d)
        except ValueError: return st, d.decode("utf-8", "replace")
    def shelf(s): v = {b["title"]: b for b in s.ask("GET", "/api/books")[1]}; s.ids = {t: b["id"] for t, b in v.items()}; s.names = {b["id"]: "#" + t for t, b in v.items()}; return v
    def plain(s, v): return re.sub("|".join(map(re.escape, s.names)) or "$^", lambda m: s.names[m[0]], v) if isinstance(v, str) else {k: s.plain(x) for k, x in v.items()} if isinstance(v, dict) else [s.plain(x) for x in v] if isinstance(v, list) else v
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood")
for s in servers: s.tok = s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1]["token"]; s.shelf()
check("the same books are listed", set(R.ids) == set(B.ids) and len(R.ids) > N * .9, (len(R.ids), len(B.ids)))
def near(a, b): return (type(a) in (int, float) and type(b) in (int, float) and abs(a - b) < 1e-6) or (type(a) == type(b) and (list(a) == list(b) and all(near(a[k], b[k]) for k in a) if isinstance(a, dict) else len(a) == len(b) and all(map(near, a, b)) if isinstance(a, list) else a == b))
def sort(v): return {k: sort(v[k]) for k in sorted(v)} if isinstance(v, dict) else [sort(x) for x in v] if isinstance(v, list) else v
def graded():
    """Waits until neither server finds anything new to say about any map."""
    last, still = None, 0
    for _ in range(400):
        now = [json.dumps([b["syncFile"] for b in s.ask("GET", "/api/books")[1]]) for s in servers]; still = still + 1 if now == last else 0; last = now
        if still > 12: return
        time.sleep(.25)
def listed(name):
    graded(); a, b = R.shelf(), B.shelf(); wrong = [(t, R.plain(a[t]["syncFile"]), B.plain(b[t]["syncFile"])) for t in a if not near(R.plain(a[t]["syncFile"]), B.plain(b[t]["syncFile"]))]
    said = collections.Counter((x["source"], x["outdated"], (x.get("quality") or {}).get("grade")) if (x := b[t]["syncFile"]) else None for t in b)
    check(f"{name}: every book has the same map, state and grade", not wrong, f"{len(wrong)} differ\n  " + "\n  ".join(map(str, wrong[:4]))); print("     ", dict(said)); return a, b
def compare(name, a):
    wrong, n, exact, sizes = [], 0, 0, 0
    for t in a:
        paths = ["", "/index", "/report", "?words=0", "?words=%20No"]
        if a[t]["syncFile"]:
            x = R.ask("GET", f"/api/books/{R.ids[t]}/sync/index")[1]; hs = [c["href"] for c in x["chapters"]] if isinstance(x, dict) and "chapters" in x else []
            paths += ["?href=" + urllib.parse.quote(r.choice(["", "./", "/", ".//"]) + h + r.choice(["", "#x"])) + r.choice(["", "&words=false", "&words=1"]) for h in hs[:3]] + ["?href=nowhere", "?href=", "?href=%23x"]
        for p in paths:
            u, v = (s.raw("GET", f"/api/books/{s.ids[t]}/sync{p}") for s in servers); n += 1; j = [None, None]
            for i, (s, z) in enumerate(((R, u), (B, v))):
                try: j[i] = s.plain(json.loads(z[2])) if p else s.plain(z[2].decode("utf-8", "replace"))
                except ValueError: j[i] = z[2]
            exact += u[2] == v[2]; sizes += len(v[2])
            if u[0] != v[0] or not near(*j) or u[1].get("content-type") != v[1].get("content-type") or u[1].get("cache-control") != v[1].get("cache-control") or ("etag" in u[1]) != ("etag" in v[1]): wrong.append((t, p, u[0], v[0], str(j[0])[:220], str(j[1])[:220], u[1].get("content-type"), v[1].get("content-type")))
            if v[0] == 200 and "etag" in v[1]:
                w = B.raw("GET", f"/api/books/{B.ids[t]}/sync{p}", h={"If-None-Match": v[1]["etag"]})
                if w[0] != 304 or w[2]: wrong.append((t, p, "no 304", w[0]))
    check(f"{name}: {n} answers about maps, {exact} the same to the byte, {sizes >> 20} MB", not wrong, f"{len(wrong)} differ\n  " + "\n  ".join(map(str, wrong[:6])))
began = time.time(); a, b = listed("maps beside books"); compare("maps beside books", a)
for s in servers:
    (s.home / "data" / "sync").mkdir(exist_ok=True)
    for t, m in made.items():
        if m is not None and t in s.ids: (s.home / "data" / "sync" / f"{s.ids[t]}.sync.json").write_bytes(m.encode("utf-8", "surrogatepass"))
    s.ask("POST", "/api/library/rescan")
a, b = listed("with maps made here"); compare("with maps made here", a)
for s in servers: s.stop(); s.start()
listed("after a restart")
# A report belongs to one exact map; anything else about it that is odd makes it no report.
t1 = [t for t in a if a[t]["syncFile"] and a[t]["syncFile"].get("quality")][:12]; odd = [lambda x: x, lambda x: {**x, "mapSize": 1}, lambda x: {**x, "mapDigest": "0"}, lambda x: {**x, "graded": "guess"}, lambda x: {**x, "graded": "run"}, lambda x: {**x, "chapters": [{**c, "status": "odd"} for c in x["chapters"]]}, lambda x: {**x, "grade": "failed", "chapters": [{**c, "grade": "poor", "textCoverage": .85} for c in x["chapters"]]}, lambda x: {**x, "chapters": [{**c, "status": "kept-previous", "error": "no", "errorDetail": "no\nmore"} for c in x["chapters"]]}, lambda x: {**x, "graded": "run", "chapters": [{**c, "diagnosis": {"cause": "language-mismatch", "evidence": {"heardLanguage": "nl", "labelledLanguage": "en", "matchingChapter": {"index": 1, "label": "x"}, "recognizedWords": 5, "wordsInText": .25, "windows": 2}, "fix": {"kind": "suggested", "action": "resync-language", "attempted": False}}} for c in x["chapters"]]}, lambda x: {**x, "chapters": [{**c, "diagnosis": {"cause": "bad luck", "evidence": {}, "fix": {"kind": "none"}}} for c in x["chapters"]]}, lambda x: {**x, "chapters": []}, lambda x: {k: v for k, v in x.items() if k != "mapGeneratedAt"}]
for s in servers:
    for t, f in zip(t1, odd): p = s.home / "data" / "sync" / f"{s.ids[t]}.report.json"; p.write_text(json.dumps(f(json.loads(p.read_text()))))
    s.ask("POST", "/api/library/rescan")
a, b = listed("reports that were tampered with"); compare("reports that were tampered with", {t: a[t] for t in t1})
# The same stored report means the same to either server.
swapped = [t for t in t1 if (B.home / "data/sync" / f"{B.ids[t]}.report.json").exists()]
for t in swapped: x, y = (s.home / "data/sync" / f"{s.ids[t]}.report.json" for s in servers); p, q = x.read_text(), y.read_text(); x.write_text(q); y.write_text(p)
for s in servers: s.ask("POST", "/api/library/rescan")
listed("each server reading the other's reports")
# Languages.
t = t1[0]; wrong = []
for body in ({"language": "EN-gb"}, {"language": "nl", "expectedLanguage": "de"}, {"language": "nl", "expectedLanguage": "en_US"}, {"language": "x"}, {"language": "e1"}, {"language": "engl"}, {}, {"language": None}, {"language": " fr "}, {"language": "fr", "expectedLanguage": ""}, {"language": 5}, {"language": None, "expectedLanguage": "fr"}):
    x, y = (s.ask("PUT", f"/api/books/{s.ids[t]}/sync/language", body) for s in servers); u, v = (s.ask("GET", f"/api/books/{s.ids[t]}/sync/report")[1] for s in servers)
    if x[0] != y[0] or (x[0] != 422 and x[1] != y[1]) or u.get("languageOverride") != v.get("languageOverride"): wrong.append((body, x, y, u.get("languageOverride"), v.get("languageOverride")))
check("the language of a book's narration is set, checked and undone the same", not wrong, wrong[:4])
# Who may ask.
for s in servers: s.kid = s.ask("POST", "/api/users", {"username": "kid", "password": PW, "allowedBookIds": [s.ids[t1[1]]]})[0]; s.key = s.ask("POST", "/api/auth/login", {"username": "kid", "password": PW})[1]["token"]
got = [[s.ask(m, f"/api/books/{s.ids[q]}/sync{p}", {} if m == "PUT" else None, key=s.key)[0] for q in (t1[0], t1[1]) for m, p in (("GET", ""), ("GET", "/index"), ("GET", "/report"), ("PUT", "/language"), ("GET", "?words=0"), ("DELETE", ""), ("GET", "/more"))] + [s.ask("GET", "/api/books/none/sync")[0], s.raw("GET", f"/api/books/{s.ids[t1[0]]}/sync", key="nobody")[0]] for s in servers]
got[0] = [404 if x == 405 else x for x in got[0]]  # A known path with a wrong method; see TRADEOFFS.md.
check("only those who may see a book get its map, and only administrators its report", got[0] == got[1] and 200 in got[1] and 403 in got[1] and 404 in got[1], got)
# The whole file: packed when the client takes that, and in ranges.
big = max((t for t in a if a[t]["syncFile"]), key=lambda t: len(B.raw("GET", f"/api/books/{B.ids[t]}/sync")[2])); P = lambda s: f"/api/books/{s.ids[big]}/sync"; whole = B.raw("GET", P(B)); z = B.raw("GET", P(B), h={"Accept-Encoding": "gzip"})
check("a whole map is packed on the way", z[1].get("content-encoding") == "gzip" and gzip.decompress(z[2]) == whole[2] and len(z[2]) < len(whole[2]) / 2, (len(whole[2]), len(z[2]), z[1]))
got = [[(x := s.raw("GET", P(s), h=h))[0], x[2] if x[0] != 416 else "", x[1].get("content-range")] for s in servers for h in ({"Range": "bytes=5-20"}, {"Range": "bytes=-7"}, {"Range": "bytes=99999999-"}, {"Range": "bytes=0-"})]
check("a part of a map can be asked for", got[:4] == got[4:], got)
# A map that changes between scans is read again, and one that goes away or leads out of the library is not sent.
def put(s, q, text): p = next(x for x in [s.home / "data" / "sync" / f"{s.ids[q]}.sync.json"] if x.exists()); u = p.with_suffix(".new"); st = p.stat(); u.write_text(text); os.utime(u, ns=(st.st_atime_ns, st.st_mtime_ns)); u.replace(p); return p
own = next(q for q in a if a[q]["syncFile"] and a[q]["syncFile"]["source"] == "generated" and R.ask("GET", f"/api/books/{R.ids[q]}/sync?words=0")[0] == 200); out = []
for s in servers:
    q = f"/api/books/{s.ids[own]}/sync"; o = [s.ask("GET", q + "?words=0")[0]]; m = {"version": 2, "mappingRevision": 1, "precision": "sentence", "fragments": [{"startSeconds": 1, "endSeconds": 2, "href": "a", "text": "New."}]}; p = put(s, own, json.dumps(m)); o += [s.ask("GET", q + "?words=0")[1], s.ask("GET", q + "/index")[1], s.ask("GET", q)[1], s.ask("GET", q + "/report")[0]]
    p.rename(p.with_suffix(".gone")); o += [s.ask("GET", q)[0], s.ask("GET", q + "?words=0")[0], s.ask("GET", q + "/index")[0]]; p.symlink_to("/etc/hostname"); o += [s.ask("GET", q)[0], s.ask("GET", q + "?words=0")[0]]; p.unlink(); p.with_suffix(".gone").rename(p); o.append(s.ask("GET", q + "?words=0")[0]); out.append(o)
check("a map replaced, removed or turned into a link between scans", out[0] == out[1] and out[1][5:10] == [404] * 5, out)
# Recaps.
for s in servers: s.ask("PUT", "/api/experimental-features/agent-access/enabled", {"enabled": True}); s.agents = {}
def token(s, scopes): st, d = s.ask("POST", "/api/me/agent-tokens", {"name": "x", "scopes": scopes}); assert st in (200, 201), d; return d["token"]
for s in servers: s.agents = [token(s, ["library", "text", "progress"]), token(s, ["library", "text"])]
def tool(s, k, name, args): st, d = s.ask("POST", "/api/agent/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}, key=s.agents[k]); return s.plain(d.get("result", d) if isinstance(d, dict) else d)
wrong, n, told, longest = [], 0, 0, 0
for q in sorted(a):
    b0 = R.ask("GET", f"/api/books/{R.ids[q]}")[1]; b1 = B.ask("GET", f"/api/books/{B.ids[q]}")[1]
    at = r.choice([0, .01, .3, .6, .999]); k = r.randrange(len(b0["tracks"])); sec = (b0["tracks"][k]["durationSeconds"] or 0) * at; skip = r.random() < .05; done = r.random() < .15
    for s, b in ((R, b0), (B, b1)):
        if not skip: s.ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][k]["id"], "positionSeconds": sec, "bookPositionSeconds": sum(x["durationSeconds"] or 0 for x in b["tracks"][:k]) + sec, "durationSeconds": b["tracks"][k]["durationSeconds"]})
        if done: s.ask("PUT", f"/api/books/{b['id']}/completion", {"finished": True})
    for args in ({}, {"chapter": 0}, {"chapter": 2, "maxCharacters": 1000}, {"maxCharacters": 1000}):
        k2 = r.randrange(2); x, y = (tool(s, k2, "get_text_so_far", {"bookId": s.ids[q], **args}) for s in servers); n += 1; u, v = (z.get("structuredContent", z) for z in (x, y)); told += "chapter" in v; longest = max(longest, len((v.get("chapter") or {}).get("text", "")))
        if not near(sort(u), sort(v)): wrong.append((q, args, str(sort(u))[:500], str(sort(v))[:500]))
    x, y = (tool(s, 0, "get_book", {"bookId": s.ids[q]}).get("structuredContent", {}).get("recapAvailable") for s in servers)
    if x != y: wrong.append((q, "recapAvailable", x, y))
check(f"{n} recaps stop at the same word ({told} with text, the longest {longest} characters)", not wrong and told > n / 4, f"{len(wrong)} differ\n  " + "\n  ".join(map(str, wrong[:5])))
print("kinds of book:", dict(kinds)); print("blood said:", (B.home / "log").read_text()[-600:] if bad else "nothing odd" if "panic" not in (B.home / "log").read_text() and "trap" not in (B.home / "log").read_text() else "TRAPPED"); print(f"{good} ok, {bad} failed"); sys.exit(bool(bad))
