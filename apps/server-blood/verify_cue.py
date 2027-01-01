"""CUE sheets and long recordings: random sheets in a library and in uploads, on both servers.
Usage: python3 verify_cue.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, json, pathlib, random, re, shutil, socket, subprocess, sys, time
import mutagen.id3 as id3
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(8); good = bad = 0
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def tone(name, sec, *a): p = work / name; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine=300:d={sec}", *a, str(p)], check=True); return p
plain = tone("a.mp3", 200, "-b:a", "16k"); wav = tone("a.wav", 90, "-ar", "8000"); marked = tone("m.mp3", 100, "-b:a", "16k"); t = id3.ID3()
for i in range(2): t.add(id3.CHAP(element_id=f"c{i}", start_time=i * 9000, end_time=i * 9000 + 9000, start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text=f"Own {i}")]))
t.save(marked)
stamp = lambda s: f"{s // 60:02}:{s % 60:02}:{r.randrange(75):02}"
def sheet(names, wild=.25):
    """A sheet for these files, sometimes broken in one of the ways real ones are."""
    nl = r.choice(["\n", "\n", "\r\n"]); out = [r.choice(["REM GENRE Fantasy", "\tPERFORMER \"X\"", "", 'TITLE "Album"'])]; n = r.choice([1, 1, 0 if r.random() < .1 else 1])
    for f in names:
        q = r.choice(['"', '"', '']); out.append(r.choice(["FILE", "file", "  FILE"]) + f" {q}{f}{q} " + r.choice(["WAVE", "MP3"])); at = r.choice([0, 0, 3])
        for _ in range(r.randint(1, 6)):
            out.append(f"  TRACK {n:02} " + r.choice(["AUDIO"] * 6 + ["audio", "MODE1/2352"]))
            body = [f"    TITLE {r.choice(['\"Part É %d\"' % n, 'Bare %d' % n, '\"\"', '\"<i>It</i> &amp; so\"'])}", "    PERFORMER \"Y\"", f"    INDEX 00 {stamp(max(at - 1, 0))}", f"    INDEX 01 {stamp(at)}"]
            r.shuffle(body); out += body; at += r.randint(1, 40); n += 1
    text = nl.join(out) + r.choice(["", nl])
    if r.random() < .2: text = "\ufeff" + text
    data = text.encode()
    if r.random() < wild:
        data = r.choice([lambda: data.replace(b"INDEX 01", b"INDEX 02", 1), lambda: data.replace(b"INDEX 01 0", b"INDEX 01 9"), lambda: data.replace(b":", b"-", 2), lambda: data + b"\xff\xfe", lambda: b"", lambda: data.replace(b'"', b"", 1), lambda: data.replace(b"FILE", b"FLIE", 1), lambda: data.replace(b"TRACK 01", b"TRACK x1"), lambda: data.replace(b"TRACK 01", b"TRACK 0"), lambda: data.replace(b" AUDIO", b"", 1), lambda: data + b"\n INDEX 01 00:00:00\n", lambda: data.replace(b".mp3", b".MP3"), lambda: b"x" * 1_100_000, lambda: data.replace(b"MP3", b"").replace(b"WAVE", b"")])()
    return data
lib = work / "library"
for i in range(70):
    d = lib / f"Book {i:02}"; d.mkdir(parents=True); names = []
    for k in range(r.choice([1, 1, 2, 3])):
        src = r.choice([plain, plain, wav, marked]); names.append(r.choice([f"{i} {k} part one{src.suffix}", f"é{i} {k}{src.suffix}"])); shutil.copy(src, d / names[-1])
    for j in range(r.choice([1, 1, 1, 2])): (d / r.choice([f"s{j}.cue", f"S{j}.CUE", f"{j} x.Cue"])).write_bytes(sheet(r.sample(names, r.randint(1, len(names))) + (["missing.mp3"] if r.random() < .1 else [])))
for j, n in enumerate(("Root A.mp3", "Root B.mp3")): shutil.copy(plain, lib / n)
(lib / "both.cue").write_bytes(sheet(["Root A.mp3", "Root B.mp3"], 0)); (lib / "Long").mkdir(); tone("long.aac", 2400, "-c:a", "aac", "-b:a", "48k").rename(lib / "Long" / "long.aac"); (lib / "Longer").mkdir(); tone("l.wav", 4000, "-ar", "8000").rename(lib / "Longer" / "l.wav")
class Server:
    def __init__(s, kind):
        s.home = work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.token = None
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log); atexit.register(s.stop)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: break
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        s.token = s.ask("POST", "/api/auth/setup", {"username": "a", "password": "correct horse battery"})[1]["token"]
    def ask(s, m, p, b=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if isinstance(b, dict) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.token}"} if s.token else {}), **h}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, json.loads(d)
        except ValueError: return x.status, d
    def stop(s): s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood")
def books(s):
    out = {}
    for b in s.ask("GET", "/api/books")[1]:
        full = s.ask("GET", f"/api/books/{b['id']}")[1]; show = lambda l: [(c["title"], round(c["startSeconds"], 6), c["endSeconds"] and round(c["endSeconds"], 6), c["source"]) for c in l]
        out[b["title"] + "|" + b["tracks"][0]["fileName"] + "|" + str(b["trackCount"])] = (full["durationSeconds"], show(full["chapters"]), [show(t["chapters"]) for t in full["tracks"]])
    return out
a, b = books(R), books(B); d = [k for k in a if a[k] != b.get(k)]; n = [sum(c[3] == s for v in a.values() for c in v[1]) for s in ("cue-sheet", "id3-chap", "track-boundary")]
check(f"{len(a)} of {len(R.ask('GET', '/api/books')[1])} books, chapters by source {n}", list(a) == list(b) and not d and all(n), "".join(f"\n  {k}\n    rust  {str(a[k])[:380]}\n    blood {str(b.get(k))[:380]}" for k in d[:4]))
print("     long recordings:", {k: v[0] for k, v in b.items() if k.startswith(("long", "l|"))})
def form(*p): return b"".join(f'--XB\r\nContent-Disposition: form-data; name="{n}"'.encode() + (f'; filename="{f}"'.encode() if f else b"") + b"\r\n\r\n" + d + b"\r\n" for n, f, d in p) + b"--XB--\r\n"
same = 0; kinds = {}  # With two wrong names in a sheet, the Rust server reports either one.
for i in range(60):
    names = r.sample(["one.mp3", "a:b?.mp3", "two  sp.mp3", "é.mp3"], r.randint(1, 2)); s = sheet(names + (["gone.mp3"] if r.random() < .1 else []), .4)
    body = form(("bookName", None, f"Up {i}".encode()), *[("files", f, plain.read_bytes()) for f in names], ("files", r.choice(["x.cue", "x:y.CUE"]), s)); o = []
    for v in servers: st, x = v.ask("POST", "/api/library/upload", body, {"Content-Type": "multipart/form-data; boundary=XB"}); f = v.lib / f"Up {i}"; x = {"message": re.sub(r"names '(.+)'\. Choose", lambda m: "names one of its files. Choose" if m[1].encode() in s else m[0], x["message"])} if st == 400 else x; f = v.lib / f"Up {i}"; o.append((st, x if st != 200 else None, {p.name: p.read_bytes() for p in f.iterdir() if p.suffix.lower() == ".cue"} if f.exists() else None))
    k = o[0][0] if o[0][0] == 200 else str(o[0][1])[:70]; kinds[k] = kinds.get(k, 0) + 1
    if o[0] == o[1]: same += 1
    elif i - same < 4: print("FAIL", i, names, [str(q)[:300] for q in o])
print("    ", kinds); check(f"60 uploads with sheets", same == 60, f"{60 - same} differ"); a, b = books(R), books(B); d = [k for k in a if a[k] != b.get(k)]; check("and their chapters", list(a) == list(b) and not d, [(k, a[k], b.get(k)) for k in d[:2]])
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
