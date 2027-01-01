"""Odd ZIPs: what the Rust server opens must open here, with the same names, contents and words for what is wrong.
Usage: python3 verify_zips.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [DAMAGED] [SEED]"""
import atexit, http.client, json, os, pathlib, random, re, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.parse, zlib
import mutagen.id3 as id3
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 300; r = random.Random(int(sys.argv[5]) if len(sys.argv) > 5 else 5); good = bad = 0
MEDIA = tempfile.mkdtemp(prefix="opl-media."); atexit.register(shutil.rmtree, MEDIA, True); [os.symlink(shutil.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe")]
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1500], flush=True)
class F:
    """A file in an archive, with whatever is to be odd about it."""
    def __init__(f, name, data, how=8, **k): f.name = name if isinstance(name, bytes) else name.encode(); f.data = data if isinstance(data, bytes) else data.encode(); f.how = how; f.k = k
def pack(files, front=b"", note=b"", after=b"", wide=False, **k):
    o = bytearray(front); shift = len(front) if k.get("moved") else 0; dirs = []
    for f in files:
        z = zlib.compressobj(9, 8, -15); body = f.data if f.how == 0 else z.compress(f.data) + z.flush(); body += f.k.get("left", b""); crc = f.k.get("crc", zlib.crc32(f.data)); size = len(f.data) + f.k.get("size", 0); flags = f.k.get("flags", 0); how = f.k.get("method", f.how); at = len(o) - (0 if shift else len(front))
        o += struct.pack("<4s5HIIIHH", f.k.get("mark", b"PK\3\4"), 20, flags, how, 0, 33, crc, len(body), size, len(f.name), 0) + f.name + body
        big = f.k.get("big"); extra = f.k.get("extra", b"") + (struct.pack("<HHQQQ", 1, 24, size, len(body), at) if big else b""); most = 0xffffffff
        dirs.append(struct.pack("<4s6HIIIHHHHHII", b"PK\1\2", f.k.get("by", 0x31e), 20, flags, how, 0, 33, crc, most if big else len(body), most if big else size, len(f.name), len(extra), len(f.k.get("about", b"")), f.k.get("disk", 0), 0, f.k.get("mode", 0o100644 << 16), most if big else at) + f.name + extra + f.k.get("about", b""))
    d = b"".join(dirs); at = len(o) - (0 if shift else len(front)); o += k.get("gap", b""); o += d; n = len(files) + k.get("count", 0); end = len(o)
    if wide: o += struct.pack("<4sQHHIIQQQQ", b"PK\6\6", 44, 45, 45, 0, 0, n, n, len(d), at) + struct.pack("<4sIQI", b"PK\6\7", 0, end - (0 if shift else len(front)), 1)
    o += struct.pack("<4s4HIIH", b"PK\5\6", k.get("disk", 0), k.get("disk2", 0), 65535 if wide else n, 65535 if wide else n, 0xffffffff if wide else len(d), 0xffffffff if wide else at + k.get("off", 0), len(note) + k.get("longer", 0)) + note + after
    return bytes(o)
ROOT = "<container><rootfiles><rootfile media-type='x' full-path='c.opf'/></rootfiles></container>"
def book(names=("one.xhtml",), extra=(), first=None, **k):
    item = lambda i, n: f"<item id='c{i}' href='{urllib.parse.quote(n)}' media-type='application/xhtml+xml'/>"
    files = [F("META-INF/container.xml", ROOT), F("c.opf", f"<package><manifest>{''.join(item(i, n) for i, n in enumerate(names))}</manifest><spine>{''.join(f'<itemref idref=\"c{i}\"/>' for i in range(len(names)))}</spine></package>")]
    files += [F(n, f"<html><body><p>Page {i} by the quiet meadow.</p></body></html>") for i, n in enumerate(names)] if first is None else [first]
    return pack(files + list(extra), **k)
page = "<html><body><p>The quiet meadow, once more.</p></body></html>"; upath = lambda raw, new, crc=None: struct.pack("<HHBI", 0x7075, 5 + len(new), 1, zlib.crc32(raw) if crc is None else crc) + new
end = b"PK\5\6" + b"\0" * 18; o437 = "Curaçao ½ ñ.txt".encode("cp437")
odd = {
    "plain": book(), "stored": book(first=F("one.xhtml", page, 0)), "bytes in front": book(front=b"#!/bin/sh junk\n"), "bytes in front, counted": book(front=b"#!/bin/sh junk\n", moved=1), "a comment": book(note=b"hello"), "bytes after the end": book(after=b"\0" * 700), "many bytes after the end": book(after=b"\0" * 66000),
    "a comment with an end record in it": book(note=b"x" + end + b"y"), "a comment longer than the file": book(longer=9), "a wrong end record after the right one": book(after=end[:12] + b"\xff" * 10), "a gap before the list": book(gap=b"gap" * 9), "one file too few in the count": book(count=-1), "one too many": book(count=1), "many too many": book(count=5000), "no files": pack([]),
    "a list said to start later": book(off=60), "a list said to start earlier": book(off=-30), "large records": book(wide=True), "large records, bytes in front": book(wide=True, front=b"junk junk"), "large records, bytes in front, counted": book(wide=True, front=b"junk junk", moved=1), "large sizes": book(first=F("one.xhtml", page, big=1)), "on disk two": book(disk=2, disk2=2), "over two disks": book(disk=1, disk2=0),
    "a name in code page 437": book(extra=[F(o437, "x")]), "a page named in UTF-8, unmarked": book(("été 雪.xhtml",)), "marked as UTF-8": book(first=F("one.xhtml", page, flags=2048)), "marked as UTF-8, but is not": book(extra=[F(o437, "x", flags=2048)]), "a Unicode name beside the plain one": book(first=F("old.xhtml", page, extra=upath(b"old.xhtml", b"one.xhtml"))), "one for another name": book(first=F("one.xhtml", page, extra=upath(b"x", b"two.xhtml"))), "one that is not UTF-8": book(first=F("one.xhtml", page, extra=upath(b"one.xhtml", b"\xff\xfe"))), "one cut short": book(first=F("one.xhtml", page, extra=struct.pack("<HH", 0x7075, 3) + b"abc")),
    "a name twice": book(extra=[F("one.xhtml", page.replace("quiet", "second"))]), "a name three times": book(extra=[F("c.opf", "<package/>"), F("one.xhtml", page), F("one.xhtml", page.replace("quiet", "third"))]), "extra data cut short": book(first=F("one.xhtml", page, extra=struct.pack("<HH", 9, 99) + b"abc")), "three bytes of extra data": book(first=F("one.xhtml", page, extra=b"abc")), "odd extra data": book(first=F("one.xhtml", page, extra=struct.pack("<HH", 0x9999, 4) + b"abcd")), "an empty time stamp": book(first=F("one.xhtml", page, extra=struct.pack("<HH", 0x5455, 0))), "an odd NTFS time": book(first=F("one.xhtml", page, extra=struct.pack("<HH", 10, 8) + b"abcdefgh")),
    "a file under a password": book(extra=[F("x", "secret", flags=1)]), "a page under a password": book(first=F("one.xhtml", page, flags=1)), "an unknown packing": book(extra=[F("x", "y", method=9)]), "a page in an unknown packing": book(first=F("one.xhtml", page, method=12)), "a wrong checksum": book(first=F("one.xhtml", page, crc=1)), "a wrong checksum on another file": book(extra=[F("x", "y", crc=1)]), "smaller than it says": book(first=F("one.xhtml", page, size=10)), "larger than it says": book(first=F("one.xhtml", page, size=-10)), "larger than it says, stored": book(first=F("one.xhtml", page, 0, size=-10)), "smaller than it says, stored": book(first=F("one.xhtml", page, 0, size=10)),
    "bytes left over": book(first=F("one.xhtml", page, left=b"left over bytes")), "a few bytes left over": book(first=F("one.xhtml", page, left=b"xy")), "an empty packed file": book(extra=[F("x", b"")]), "no header where a page should be": book(first=F("one.xhtml", page, mark=b"PK\0\0")), "a comment on a file": book(first=F("one.xhtml", page, about="à".encode("latin1") * 9)), "a folder": book(extra=[F("pics/", b"", 0)]), "a link": book(extra=[F("ln", b"one.xhtml", 0, mode=0o120777 << 16)]), "a name with a zero in it": book(extra=[F(b"a\0b", "x")]), "an empty name": book(extra=[F(b"", "x")]), "upper case and slashes": book(extra=[F("PICS\\A.PNG", "x")])}
bases = [odd[k] for k in ("plain", "large records", "a name twice", "a name in code page 437", "a comment", "bytes in front, counted")]
for i in range(N):
    d = bytearray(r.choice(bases)); low = d.index(b"PK\1\2") if r.random() < .8 else 0
    for _ in range(r.choice([1, 1, 1, 2, 4])):
        at = r.randrange(low, len(d)); k = r.random()
        if k < .1: del d[at:at + r.randrange(1, 40)]
        elif k < .2: d[at:at] = bytes(d[:r.randrange(1, 50)])
        else: d[at] = r.choice([0, 1, 255, r.randrange(256)])
        if len(d) <= low + 9: break
    odd[f"damaged {i}"] = bytes(d)
lib = work / "library"; subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=1", "-b:a", "16k", str(work / "t.mp3")], check=True); names = list(odd)
for i, n in enumerate(names):
    for kind in "SU": (lib / f"{kind} {i:03}").mkdir(parents=True); p = lib / f"{kind} {i:03}" / "a.mp3"; shutil.copy(work / "t.mp3", p); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=f"{kind} {i:03}")); t.save(p)
    (lib / f"S {i:03}" / "b.epub").write_bytes(odd[n])
class Server:
    def __init__(s, exe, kind):
        s.home = work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.token = None
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); s.log = open(s.home / "log", "a")
        s.p = subprocess.Popen([exe], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log); atexit.register(s.stop)
        for _ in range(4000):
            try:
                if s.ask("GET", "/api/health")[2]["ready"]: break
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        s.token = s.ask("POST", "/api/auth/setup", {"username": "a", "password": "correct horse battery"})[2]["token"]
        s.books = {}
        for b in s.ask("GET", "/api/books")[2]: b = s.ask("GET", f"/api/books/{b['id']}")[2]; s.books[b["title"]] = b
    def ask(s, m, p, b=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90); c.request(m, p, json.dumps(b) if isinstance(b, dict) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.token}"} if s.token else {}), **h}); x = c.getresponse(); d = x.read(); c.close()
        try: return x.status, x.getheader("content-type"), json.loads(d) if "json" in (x.getheader("content-type") or "") else d
        except ValueError: return x.status, x.getheader("content-type"), d
    def stop(s): s.p.terminate(); s.p.wait(20)
    def seen(s, i, n):
        """What a scan makes of the archive, every file in it as served, and what pairing it says."""
        c = next(c for c in s.books[f"S {i:03}"]["companions"] if c["extension"] == "epub"); look = {k: v for k, v in c.items() if k not in ("id", "url", "modifiedAt")}; got = {}
        for f in ("META-INF/container.xml", "c.opf", "one.xhtml", "two.xhtml", "old.xhtml", "été 雪.xhtml", "Curaçao ½ ñ.txt", "x", "ln", "pics/", "PICS\\A.PNG", "Page.xhtml"):
            try: got[f] = s.ask("GET", c["url"] + "/entries/" + urllib.parse.quote(f))
            except (http.client.HTTPException, OSError): got[f] = "broken off"
        body = b'--QQ\r\nContent-Disposition: form-data; name="file"; filename="x.epub"\r\n\r\n' + odd[n] + b"\r\n--QQ--\r\n"; u = s.ask("POST", f"/api/books/{s.books[f'U {i:03}']['id']}/ebook", body, {"Content-Type": "multipart/form-data; boundary=QQ"})
        return {"scan": look, "files": got, "pairing": (u[0], None if u[0] == 200 else u[2])}
R, B = Server(rust, "rust"), Server(blood, "blood"); check(f"{len(names)} archives on both shelves", len(R.books) == len(B.books) == 2 * len(names), (len(R.books), len(B.books)))
kinds = {}; more = []; less = []; words = []
for i, n in enumerate(names):
    x, y = R.seen(i, n), B.seen(i, n)
    # The Rust server finds damage while it sends and breaks off. Here it is found before.
    for f, v in x["files"].items():
        if v == "broken off" and y["files"][f][0] in (200, 500) or v[::2] == (200, b"") and y["files"][f][0] == 500: y["files"][f] = v
    # Of several things wrong with damaged contents, each names the one it comes upon first.
    if n.startswith("damaged"):
        for z in (x, y): z["pairing"] = (z["pairing"][0], json.loads(re.sub("(corrupt|incomplete) deflate stream|File is larger than its declared uncompressed size|Invalid checksum", "damaged contents", json.dumps(z["pairing"][1]))))
    kinds[x["pairing"][0]] = kinds.get(x["pairing"][0], 0) + 1; gap = [k for k in x if x[k] != y[k]]
    if gap:
        what = [(k, x[k], y[k]) if k != "files" else (k, [(f, x[k][f], y[k][f]) for f in x[k] if x[k][f] != y[k][f]]) for k in gap]
        if x["pairing"][0] == 200 != y["pairing"][0]: less.append((n, what))
        elif x["pairing"][0] == y["pairing"][0] != 200 and gap == ["pairing"]: words.append((n, what))
        else: more.append((n, what))
    if not n.startswith("damaged"): check(f"{n} ({x['pairing'][0]})", not gap, what if gap else "")
check(f"nothing the Rust server takes is refused ({kinds})", not less, less[:4]); check("the same is seen in every archive", not more, more[:4]); check("and the same is said", not words, (len(words), words[:4]))
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
