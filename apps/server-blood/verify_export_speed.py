"""How long one large book takes to export, how much memory and disk it takes, and how large it is.
Usage: python3 verify_export_speed.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [ROUNDS]     Give it the optimised Rust server."""
import atexit, hashlib, http.client, io, json, os, pathlib, random, re, shutil, socket, statistics, subprocess, sys, threading, time, zipfile
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); ROUNDS = int(sys.argv[4]) if len(sys.argv) > 4 else 5; r = random.Random(4); PW = "correct horse battery"
# Cut short by `timeout`, it still has to stop the servers it started.
import signal; signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]
d = work / "library" / "Long"; d.mkdir(parents=True); p = work / "t.mp3"
subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "anoisesrc=d=600:a=.1", "-ar", "22050", "-ac", "1", "-b:a", "64k", "-write_xing", "0", "-id3v2_version", "0", str(p)], check=True); ten = p.read_bytes()
for i in range(10):
    f = d / f"{i + 1:02}.mp3"; f.write_bytes(ten * 8); t = id3.ID3(); t.add(id3.TALB(encoding=3, text="Long")); t.add(id3.TIT2(encoding=3, text=f"Part {i + 1}")); t.save(f)
VOCAB = [("".join(r.choice("aeioubcdfghlmnprstvw") for _ in range(r.randint(1, 10)))) for _ in range(9000)]; WEIGHTS = [1 / (i + 5) for i in range(9000)]; pages, cues, t = [], [], 0.0; step = 47600 / 15000
for c in range(60):
    o = []
    for _ in range(250):
        w = r.choices(VOCAB, WEIGHTS, k=r.randint(5, 22)); x = " ".join(w).capitalize() + "."; at = 0; words = []
        for i, q in enumerate(w): words.append([round(t + step * i / len(w), 3), round(t + step * (i + 1) / len(w), 3), at, len(q)]); at += len(q) + 1
        cues.append({"startSeconds": round(t, 3), "endSeconds": round(t + step * .95, 3), "href": f"text/c{c}.xhtml", "text": x, "words": words}); t += step; o.append(x if r.random() < .9 else x.replace(" ", " <i>", 1) + "</i>")
    pages.append("<?xml version='1.0'?><!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN' 'x'><html xmlns='http://www.w3.org/1999/xhtml'><body>" + "".join("<p>" + " ".join(o[i:i + 4]) + "</p>\n" for i in range(0, 250, 4)) + "</body></html>")
with zipfile.ZipFile(d / "Long.epub", "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("mimetype", "application/epub+zip", 0); z.writestr("META-INF/container.xml", "<container><rootfiles><rootfile full-path='O/b.opf'/></rootfiles></container>"); [z.writestr(f"O/text/c{i}.xhtml", x) for i, x in enumerate(pages)]; [z.writestr(f"O/i{i}.jpg", r.randbytes(400000), 0) for i in range(50)]
    z.writestr("O/b.opf", "<package xmlns='http://www.idpf.org/2007/opf' version='2.0'><metadata/><manifest>".replace("<metadata/>", "<metadata><x/></metadata>") + "".join(f"<item id='c{i}' href='text/c{i}.xhtml' media-type='application/xhtml+xml'/>" for i in range(60)) + "</manifest><spine>" + "".join(f"<itemref idref='c{i}'/>" for i in range(60)) + "</spine></package>")
(d / "Long.sync.json").write_text(json.dumps({"version": 2, "precision": "sentence", "fragments": cues})); (work / "small").mkdir()
shutil.copytree(d, work / "small" / "Long"); [f.unlink() for f in sorted((work / "small" / "Long").glob("*.mp3"))[1:]]; q = work / "small" / "Long"; f = q / "01.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "600", "-b:a", "8k", "-write_xing", "0", "-id3v2_version", "0", str(f)], check=True); f.write_bytes(f.read_bytes() * 80); t = id3.ID3(); t.add(id3.TALB(encoding=3, text="Long")); t.save(f)
def tree(pid):
    while True:
        try: return [pid] + [k for c in pathlib.Path(f"/proc/{pid}/task").glob("*/children") for x in c.read_text().split() for k in tree(int(x))]
        except FileNotFoundError: pass  # a thread ended meanwhile
def status(pid, k): return int(re.search(rf"{k}:\s+(\d+)", pathlib.Path(f"/proc/{pid}/status").read_text())[1]) / 1024
def comm(pid):
    try: return pathlib.Path(f"/proc/{pid}/comm").read_text().strip()
    except FileNotFoundError: return ""
def cpu(pids): return sum(sum(map(int, pathlib.Path(f"/proc/{p}/stat").read_text().rsplit(")", 1)[1].split()[11:13])) for p in pids) / os.sysconf("SC_CLK_TCK")
class Server:
    def __init__(s, kind, lib):
        s.kind, s.home, s.tok = kind, work / f"{kind}-{lib.name}", None; s.home.mkdir(); (s.home / "tmp").mkdir()
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {lib}\ndata_dir = {s.home / 'data'}\ndownload_temp_dir = {s.home / 'tmp'}\nmax_concurrent_book_downloads = 4\n"); log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": str(work / "bin"), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=log, stderr=log); atexit.register(lambda: s.p.poll() is None and (s.p.terminate(), s.p.wait(20)))
        for _ in range(1200):
            try:
                if json.loads(s.ask("GET", "/api/health")[1])["ready"]: break
            except (OSError, KeyError, ValueError, http.client.HTTPException): pass
            time.sleep(.05)
        s.tok = json.loads(s.ask("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[1])["token"]; s.id = json.loads(s.ask("GET", "/api/books")[1])[0]["id"]
        # The first look at a map and loudness are not what is measured.
        still = 0; last = None
        for _ in range(240):
            pids = tree(s.p.pid); names = [comm(p) for p in pids]
            now = None if "ffmpeg" in names or "" in names or "nice" in names else (pids, cpu(pids)); still = still + 1 if now and now == last else 0; last = now; time.sleep(.5)
            if still == 4: break
        # Blood gives memory back every 20 seconds; what the scan left would hide what an export takes.
        if lib.name == "library": time.sleep(21)
    def ask(s, m, p, b=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=300); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {})}); x = c.getresponse(); d = x.read(); c.close(); return x.status, d
    def export(s):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=300); t = time.time(); c.request("GET", f"/api/books/{s.id}/readalong.epub", None, {"Authorization": f"Bearer {s.tok}"}); x = c.getresponse(); first = time.time() - t; n, h, buf = 0, hashlib.sha256(), bytearray(1 << 20)
        assert x.status == 200, x.read()
        while k := x.readinto(buf): n += k
        c.close(); return first, time.time() - t, n
fail = 0
for name, lib in (("384 MB of audio in 10 tracks, 60 chapters, 15,000 sentences, a 9 MB map, 20 MB of pictures", work / "library"), ("the same book with 45 MB of audio", work / "small")):
    print(name); rows = {}
    for kind in ("rust", "blood"):
        s = Server(kind, lib); pids = tree(s.p.pid); before = {p: status(p, "VmRSS") for p in pids}; [pathlib.Path(f"/proc/{p}/clear_refs").write_text("5") for p in pids]; disk, on = [0], [True]
        def watch():
            while on[0]: disk[0] = max(disk[0], sum(f.stat().st_blocks * 512 for f in (s.home / "tmp").iterdir() if f.exists())); time.sleep(.01)
        def safe():
            while on[0]:
                try: watch()
                except OSError: pass
        w = threading.Thread(target=safe); w.start(); s.export(); peak = sum(status(p, "VmHWM") for p in pids); grew = sum(status(p, "VmHWM") - before[p] for p in pids); on[0] = False; w.join()
        c = cpu(pids); runs = [(time.sleep(.3), s.export())[1] for _ in range(ROUNDS)]; c = (cpu(pids) - c) / ROUNDS; assert all(comm(p) for p in pids) and "handler stopped" not in (s.home / "log").read_text(), "a server process ended"; rows[kind] = [statistics.median(x[0] for x in runs), statistics.median(x[1] for x in runs), c, peak, grew, runs[0][2] / 1e6, disk[0] / 1e6]; s.p.terminate(); s.p.wait(20)
    for i, k in enumerate(("until the first byte, s", "until the last byte, s", "processor time, s", "peak memory, MB", "of that for the export, MB", "size, MB", "disk used meanwhile, MB")): print(f"  {k:28} Rust {rows['rust'][i]:9.2f}   Blood {rows['blood'][i]:9.2f}")
