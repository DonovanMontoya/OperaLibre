#!/usr/bin/env python3
"""A book synced by a real server with a real add-on: a sound file with three chapters, its EPUB, and the map that comes out.

    [LONG=1] [BOOK=FOLDER] [MAP=FILE] [CARD=FOLDER] verify_server.py SERVER ADDON_FOLDER [ECHOGARDEN_PACKAGES]

LONG=1 makes one chapter of eight minutes instead, which a server walks through in windows. BOOK takes a real book: a folder with
one sound file for each chapter, in order, and one EPUB. Nobody knows its times, so its map is kept in MAP for compare_maps.py.
CARD turns on recognition on the graphics card, and is a folder with the larger model (and what else the add-on would fetch for it).
The driver's library is found as usual, or through LD_LIBRARY_PATH.

ADDON_FOLDER is an installed add-on with its ADDON.json; it is only read. Every sentence is spoken alone (flite), so the moment
it begins is known. Nothing here reaches the internet if the caller sees to that.
"""
import http.client, json, os, pathlib, shutil, socket, subprocess, sys, tempfile, time, zipfile

server, addon = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
CHAPTERS = [
    ("The Harbour", "slt", ["The harbour was quiet when Eleanor came down the steps with a lantern in her hand.", "She had counted seventeen boats the evening before, and now there were only sixteen.", "Nobody else had noticed.", "Father, she said, one of them has gone.", "He did not look up from his newspaper.", "Boats go out, child.", "That is what they are for."]),
    ("The Storm", "rms", ["By the third day of the storm the road to the village had disappeared, and with it every hope of a doctor.", "The old man walked up and down the kitchen, stopping now and then to listen at the door.", "The clock struck four.", "Outside, something heavy fell against the wall of the barn, and the horses began to scream.", "He took his coat, his gloves, and the old brass key that had belonged to his grandmother, and went out into the snow without a word to anyone.", "He could no longer bear to sit and wait for the news to come to him.", "The wind took his hat before he had gone ten steps.", "He let it go."]),
    ("The Light", "awb", ["Beyond the gate there was a light, small and yellow and perfectly still, where no light had any business to be.", "Perhaps it was a traveller, he thought, or perhaps the reflection of his own lamp upon the ice.", "He called out twice, and twice the wind carried the sound away.", "Then the light moved, slowly, as if someone had lifted it from the ground, and it began to come towards him across the field."]),
]
if os.environ.get("LONG"):
    import re
    texts = [re.sub(r"\s+", " ", (pathlib.Path(__file__).parent / f"texts/{n}.txt").read_text()) for n in ("alice", "storm", "ledger")]
    CHAPTERS = [("All of It", "slt", [l for t in texts for l in re.split(r"(?<=[a-z][.!?]) (?=[A-Z])", t) if len(l) > 20] + [l for c in CHAPTERS for l in c[2] if not any(l in t for t in texts)])]  # Nothing twice: two places would both be right.
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-addon-")); good = bad = 0


def check(what, ok, note=""):
    global good, bad
    good, bad = good + bool(ok), bad + (not ok)
    print("ok  " if ok else "FAIL", what, "" if ok else str(note)[:1500], flush=True)


def run(*a): return subprocess.run([str(x) for x in a], check=True, capture_output=True, text=True).stdout
def length(f): return float(run("ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", f))


# The book: each sentence with half a second of quiet after it, a second and a half between chapters.
root = work / "opera"; book = root / "audiobooks" / "The Light"; book.mkdir(parents=True)
pieces, known, marks, at = [], [], [], 0.0; real = os.environ.get("BOOK") and pathlib.Path(os.environ["BOOK"]).resolve()
if real:
    CHAPTERS = []; text, = real.glob("*.epub")
    for n, sound in enumerate(sorted(x for x in real.iterdir() if x.suffix in (".mp3", ".m4a", ".wav", ".flac"))):
        f = work / f"{n}.flac"; run("ffmpeg", "-nostdin", "-v", "error", "-i", sound, "-ac", "1", "-ar", "24000", f)  # They need not be alike.
        begin, at = at, at + length(f); pieces.append(f); marks.append((sound.stem, begin, at))
for n, (title, voice, lines) in enumerate(CHAPTERS):
    begin = at
    for k, line in enumerate(lines):
        (work / "t.txt").write_text(line); f = work / f"{n}-{k}.wav"
        run("ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", f"flite=textfile={work}/t.txt:voice={voice}", "-af", f"apad=pad_dur={1.5 if k == len(lines) - 1 else 0.5}", "-ac", "1", "-ar", "22050", f)
        known.append((line, at)); pieces.append(f); at += length(f)
    marks.append((title, begin, at))
(work / "list").write_text("".join(f"file '{f}'\n" for f in pieces))
(work / "meta").write_text(";FFMETADATA1\ntitle=The Light\n" + "".join(f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={int(a * 1000)}\nEND={int(b * 1000)}\ntitle={t}\n" for t, a, b in marks))
run("ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", work / "list", "-i", work / "meta", "-map_metadata", "1", "-c:a", "aac", "-b:a", "64k", book / "The Light.m4b")
if real: shutil.copy2(text, book / "The Light.epub")
else:
    with zipfile.ZipFile(book / "The Light.epub", "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile full-path='o.opf'/></rootfiles></container>")
        z.writestr("o.opf", "<package><metadata><dc:title>The Light</dc:title><dc:language>en</dc:language></metadata><manifest><item id='nav' href='nav.xhtml' media-type='application/xhtml+xml' properties='nav'/>" + "".join(f"<item id='c{i}' href='c{i}.xhtml' media-type='application/xhtml+xml'/>" for i in range(len(CHAPTERS))) + "</manifest><spine>" + "".join(f"<itemref idref='c{i}'/>" for i in range(len(CHAPTERS))) + "</spine></package>")
        z.writestr("nav.xhtml", "<html><body><nav epub:type='toc'><ol>" + "".join(f"<li><a href='c{i}.xhtml'>{c[0]}</a></li>" for i, c in enumerate(CHAPTERS)) + "</ol></nav></body></html>")
        for i, (t, _, lines) in enumerate(CHAPTERS): z.writestr(f"c{i}.xhtml", f"<html><head><title>{t}</title></head><body><h1>{t}</h1><p>{' '.join(lines[:3])}</p><p>{' '.join(lines[3:])}</p></body></html>")

# An installation as a release makes it, in a home of its own and without other programs on the PATH.
home, tools = work / "home", work / "bin"; home.mkdir(); tools.mkdir()
for n in ("ffmpeg", "ffprobe"): (tools / n).symlink_to(shutil.which(n))
if len(sys.argv) > 3: (home / ".local/share/echogarden").mkdir(parents=True); (home / ".local/share/echogarden/packages").symlink_to(pathlib.Path(sys.argv[3]).resolve())
exe = root / "operalibre-server"; shutil.copy2(server, exe); (root / "web").mkdir(); (root / "web/index.html").write_text("<html></html>"); (root / "VERSION.txt").write_text("1.0.0\n")
# Its files are copied and its folders are links: today's recognize.mjs does nothing at all when its own folder is a link, and the
# server then falls back to whisper, which is slower and less exact.
installed = root / "addons/readalong-sync"; installed.mkdir(parents=True)
for x in addon.iterdir(): (installed / x.name).symlink_to(x.resolve()) if x.is_dir() else shutil.copy2(x, installed / x.name)
card = os.environ.get("CARD")
if card:
    cache = home / ".local/share/operalibre/readalong-models"; cache.mkdir(parents=True)
    for x in pathlib.Path(card).resolve().iterdir(): (cache / x.name).symlink_to(x.resolve())
with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
(root / "server.config").write_text(f"port = {port}\nlibrary_root = {root / 'audiobooks'}\ndata_dir = {root / 'data'}\nweb_dist_dir = {root / 'web'}\nlibation_auto_refresh_hours = 0\n")
NOWHERE = {k: "http://127.0.0.1:9" for k in ("HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy")} | {"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}
log = open(work / "log", "w"); p = subprocess.Popen([exe], cwd=root, env={"PATH": str(tools), "HOME": str(home), "OPERALIBRE_SERVER_CONFIG": str(root / "server.config"), **NOWHERE, **({"LD_LIBRARY_PATH": os.environ.get("LD_LIBRARY_PATH", "")} if card else {})}, stdout=log, stderr=log); token = ""


def ask(method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    c.request(method, path, None if body is None else json.dumps(body), {"Content-Type": "application/json", **({"Authorization": f"Bearer {token}"} if token else {})})
    x = c.getresponse(); d = x.read(); c.close()
    try: return x.status, json.loads(d)
    except ValueError: return x.status, d.decode("utf-8", "replace")


try:
    for _ in range(600):
        try:
            if ask("GET", "/api/health")[1].get("ready"): break
        except (OSError, AttributeError, http.client.HTTPException): pass
        time.sleep(0.05)
    status, x = ask("POST", "/api/auth/setup", {"username": "ann", "password": "correct horse battery"}); token = (x or {}).get("token", "") if status < 300 else ""
    check("the owner is there", token, (status, x))
    status, facts = ask("GET", "/api/experimental-features/readalong-sync"); check("the server knows the add-on", facts.get("installed"), facts)
    status, x = ask("PUT", "/api/experimental-features/readalong-sync/enabled", {"enabled": True}); check("it can be switched on", status == 200, (status, x))
    if card: status, x = ask("PUT", "/api/experimental-features/readalong-sync/gpu", {"enabled": True}); check("the card can be switched on", status == 200, (status, x))
    b = ask("GET", "/api/books")[1][0]; check("the book has its text", b.get("readingFile"), b)
    began = time.time(); status, job = ask("POST", f"/api/books/{b['id']}/sync/generate", {}); check("the sync is taken", status < 300, (status, job))
    while time.time() - began < (7200 if real else 900):
        job = next((j for j in ask("GET", "/api/jobs")[1] if j["kind"] == "sync-generate"), {"status": "never begun"})
        if job["status"] not in ("queued", "running"): break
        time.sleep(0.2)
    took = time.time() - began; check("it ends well", job["status"] == "completed", job)
    if card: check("the card did the work", "cannot be used" not in json.dumps(job) and "cannot be used" not in (work / "log").read_text(), job)
    status, m = ask("GET", f"/api/books/{b['id']}/sync"); check("there is a map", status == 200 and m.get("fragments"), (status, m))
    plain = lambda s: "".join(c for c in s.lower() if c.isalnum() or c == " ").split()
    found, errors = {" ".join(plain(f.get("text", ""))): f for f in m.get("fragments", [])}, []
    for line, at in known:
        f = found.get(" ".join(plain(line)))
        # Long sentences with quotes in them are cut in more than one way. Their beginning is enough.
        if f is None and os.environ.get("LONG"): f = next((q for w, q in found.items() if w.startswith(" ".join(plain(line)[:5]))), None)
        if f is None: errors.append(None)
        else: errors.append(abs(float(f.get("startSeconds", f.get("start", -99))) - at))
    missing = [known[i][0] for i, e in enumerate(errors) if e is None]; e = sorted(x for x in errors if x is not None)
    if real: check(f"{len(m.get('fragments', []))} places in {len(marks)} chapters", len(m.get("fragments", [])) > 0); pathlib.Path(os.environ.get("MAP", "map.json")).write_text(json.dumps({"map": m, "chapters": marks, "took": took, "said": job.get("output")}))
    else: check(f"every sentence has its place ({len(known) - len(missing)} of {len(known)})", len(missing) <= (len(known) // 10 if os.environ.get("LONG") else 0), missing)
    if e: check(f"where it is spoken: middle error {e[len(e) // 2] * 1000:.0f} ms, worst {e[-1] * 1000:.0f} ms", e[-1] < 0.5, e)
    print(f"{marks[-1][2]:.0f} s of sound in {took:.1f} s")
finally:
    p.terminate(); p.wait(30)
    if bad: print((work / "log").read_text()[-3000:]); print("kept:", work)
    else: shutil.rmtree(work)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
