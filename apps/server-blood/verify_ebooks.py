"""E-books and extras: which files belong to a book, what each one is, serving them and pairing them.
Usage: python3 verify_ebooks.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR"""
import atexit, http.client, io, json, os, pathlib, random, re, shutil, socket, subprocess, sys, time, urllib.parse, zipfile, zlib
from PIL import Image
import mutagen.id3 as id3
# All a server under test may find on its path. With the rest there, it once ran the Libation installed on this machine.
import atexit as _a, os as _o, shutil as _s, tempfile as _t
MEDIA = _t.mkdtemp(prefix="opl-media."); _a.register(_s.rmtree, MEDIA, True); [_o.symlink(_s.which(q), f"{MEDIA}/{q}") for q in ("ffmpeg", "ffprobe") if _s.which(q)]
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); r = random.Random(19); good = bad = 0
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1100], flush=True)
def tone(sec, hz): p = work / "t.mp3"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine={hz}:d={sec}", "-b:a", "16k", str(p)], check=True); return p.read_bytes()
SHORT, LONG = tone(20, 300), tone(900, 300)
def pic(fmt="JPEG", c=0): b = io.BytesIO(); Image.new("RGB", (60, 80), (c, 90, 200)).save(b, fmt); return b.getvalue()
def prose(n): return " ".join(r.choice(["the", "meadow", "était", "quiet", "雪国", "bees&amp;co", "drifted&nbsp;on", "&#8212;", "&bogus;", "a", "&#x41;", "R&D"]) for _ in range(n))
def html(n):
    b = "".join(r.choice([f"<p>{prose(9)}</p>", f"<h1 class='x'>{prose(3)}</h1>", f"<div><b>bo</b>ld {prose(4)}<br/></div>", "<!-- no > words -->", "<script>if (a<b) x()</script>", "<img src='a.png'/>", "<svg><title>t</title></svg>", f"\n  {prose(2)}\t"]) for _ in range(n)); return f"<html><head><title>Hid</title><style>p{{}}</style></head><BODY>{b}{'<img src=x>' * r.randrange(3)}</body></html>"
def epub(n=4, size=6, break_=None):
    o = io.BytesIO(); d = r.choice(["OEBPS/", "", "a b/"]); q = urllib.parse.quote; z = zipfile.ZipFile(o, "w", r.choice([zipfile.ZIP_DEFLATED, zipfile.ZIP_STORED]))
    z.writestr("mimetype", "application/epub+zip"); z.writestr("META-INF/container.xml", f"<container><rootfiles><rootfile media-type='x' full-path='{d}c.opf'/></rootfiles></container>" if break_ != "root" else "<container/>")
    items = [f"<item id='c{i}' href='{q(f't {i}.xhtml')}' media-type='application/xhtml+xml'/>" for i in range(n)] + ["<item id='nav' href='nav.xhtml' media-type='application/xhtml+xml' properties='nav'/>", "<item id='p' href='i.png' media-type='image/png'/>", "<item id='s' href='s.css' media-type='text/css'/>"]
    z.writestr(d + "c.opf", f"<package><metadata><dc:language>EN</dc:language></metadata><manifest>{''.join(items)}</manifest><spine>{''.join(f'<itemref idref=\"c{i}\"' + (' linear=\"no\"' if i == 2 else '') + '/>' for i in range(n))}<itemref idref='gone'/></spine></package>")
    for i in range(n): z.writestr(f"{d}t {i}.xhtml", html(size) if break_ != "empty" else "<html><body><img src='a'/></body></html>")
    z.writestr(d + "nav.xhtml", "<nav epub:type='toc'><a href='t%200.xhtml#x'>One</a></nav>"); z.writestr(d + "i.png", pic("PNG")); z.writestr(d + "s.css", "p{}"); z.writestr(d + "font.ttf", b"\0\1"); z.writestr(d + "big.js", "var a;" * 40000)
    if break_ == "bin": z.writestr(d + "t 0.xhtml", b"<body>\xff\xfe</body>")
    z.close(); v = bytearray(o.getvalue())
    if break_ == "cut": v = v[:len(v) // 2]
    if break_ == "flip": i = v.index(b"<BODY>") if b"<BODY>" in v else len(v) // 3; v[i + 9] ^= 255
    if break_ == "front": v = bytearray(b"junk in front ") + v
    return bytes(v), d
def pdf(pages, words, images, wide=False, broken=False):
    objs = [b"<</Type /Catalog /Pages 2 0 R>>", b"", b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>" if not wide else b"<</Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /ToUnicode 5 0 R>>", b"<</Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 1>>\nstream\n\0\nendstream"]
    st = lambda d, x=b"": b"<<" + x + b" /Length %d>>\nstream\n" % len(d) + d + b"\nendstream"
    objs.append(st(b"begincodespacerange\n<0000> <FFFF>\nendcodespacerange\nbeginbfrange\n<0020> <007E> <0020>\nendbfrange")); kids = []
    for p in range(pages):
        lines = [" ".join(r.choice(["quiet", "meadow", "the", "bees"]) for _ in range(8)) for _ in range(max(words // 8, 0))]
        t = b"".join(b"0 -14 Td " + (b"<" + l.encode("utf-16-be").hex().encode() + b"> Tj " if wide else b"[(" + l[:9].encode() + b") -20 (" + l[9:].encode() + b")] TJ ") for l in lines); c = b"BT /F1 12 Tf " + t + b"ET " + b"/I0 Do " * images; z = zlib.compress(c)
        objs.append(st(z, b"/Filter /FlateDecode") if r.random() < .7 else st(c)); n = len(objs); objs.append(b"<</Type /Page /Parent 2 0 R /Contents %d 0 R /Resources <</Font <</F1 3 0 R>> /XObject <<" % n + b"".join(b"/I%d 4 0 R " % i for i in range(images)) + b">>>> /MediaBox [0 0 612 792]>>"); kids.append(b"%d 0 R" % (n + 1))
    objs[1] = b"<</Type /Pages /Kids [" + b" ".join(kids) + b"] /Count %d>>" % pages; o = b"%PDF-1.5\n"; at = []
    for i, b in enumerate(objs): at.append(len(o)); o += b"%d 0 obj\n" % (i + 1) + b + b"\nendobj\n"
    x = len(o); o += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1) + b"".join(b"%010d 00000 n \n" % a for a in at) + b"trailer\n<</Size %d /Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, x); return o[:200] if broken else o
lib = work / "library"; COVER = pic(c=33)
def audio(d, name, a, title, cover=False):
    d.mkdir(parents=True, exist_ok=True); (d / name).write_bytes(a); t = id3.ID3(); t.add(id3.TALB(encoding=3, text=title))
    if cover: t.add(id3.APIC(encoding=0, mime="image/jpeg", type=3, desc="", data=COVER))
    t.save(d / name)
makers = [lambda: ("book.epub", epub(r.randint(1, 6), r.choice([1, 6, 60]))[0]), lambda: ("Other.EPUB", epub(break_=r.choice(["root", "empty", "bin", "cut", "flip", "front"]))[0]), lambda: ("notes.txt", prose(r.choice([5, 60, 900])).encode()), lambda: ("odd.txt", b"\xff\xfe caf\xe9 " * 50), lambda: ("page.html", html(r.choice([2, 40])).encode()), lambda: ("old.HTM", ("no body here " + prose(50)).encode()), lambda: ("supplement.pdf", pdf(r.choice([1, 3, 40]), r.choice([0, 16, 160]), r.choice([0, 1, 3]))), lambda: ("wide.pdf", pdf(3, 160, 0, wide=True)), lambda: ("torn.pdf", pdf(2, 80, 0, broken=True)), lambda: ("map.jpg", pic(c=r.randrange(256))), lambda: ("cover.jpg", COVER), lambda: ("Folder.PNG", pic("PNG")), lambda: ("same as art.jpg", COVER), lambda: ("z.webp", pic("WEBP")), lambda: (".hidden.epub", epub()[0]), lambda: ("info.nfo", b"x"), lambda: ("empty.txt", b""), lambda: ("a.epub", b"")]
for i in range(60):
    d = lib / f"Book {i:02}"; audio(d, "one.mp3", r.choice([SHORT, LONG]), f"Title {i}", cover=r.random() < .5)
    if r.random() < .3: audio(d, "two.mp3", SHORT, f"Title {i}")
    for m in r.sample(makers, r.randint(0, 6)): n, b = m(); (d / r.choice([n, n, f"Book {i:02}{pathlib.Path(n).suffix}"])).write_bytes(b)
for n in ("Alpha", "Beta", "Gamma"): audio(lib, f"{n}.mp3", LONG, f"{n} Title")
for n, b in (("alpha.epub", epub(6, 60)[0]), ("Beta Title.pdf", pdf(4, 160, 0)), ("stranger.epub", epub()[0]), ("Alpha.jpg", pic()), ("Beta!.txt", prose(900).encode())): (lib / n).write_bytes(b)
class Server:
    def __init__(s, kind):
        s.kind, s.home = kind, work / kind; s.home.mkdir(); s.lib = s.home / "library"; shutil.copytree(lib, s.lib); s.token = None; s.names = {}
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(f"port = {s.port}\nlibrary_root = {s.lib}\ndata_dir = {s.home / 'data'}\n"); s.log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": MEDIA, "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log); atexit.register(s.stop)
        for _ in range(900):
            try:
                if s.ask("GET", "/api/health")[2]["ready"]: break
            except (OSError, KeyError, TypeError, http.client.HTTPException): pass
            time.sleep(.05)
        s.token = s.ask("POST", "/api/auth/setup", {"username": "a", "password": "correct horse battery"})[2]["token"]
    def ask(s, *a, **k):
        # Rust refuses some uploads before it has read them, and closes. Windows drops that answer now and then. Blood reads the rest.
        for _ in range(4 if s.kind == "rust" else 0):
            try: return s.once(*a, **k)
            except ConnectionAbortedError: pass
        return s.once(*a, **k)
    def once(s, m, p, b=None, h={}):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=90)
        try: c.request(m, p, json.dumps(b) if isinstance(b, dict) else b, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.token}"} if s.token else {}), **h})
        except (BrokenPipeError, ConnectionResetError): pass
        x = c.getresponse(); d = x.read(); c.close(); hd = {k.lower(): v for k, v in x.getheaders()}
        try: return x.status, hd, json.loads(d) if "json" in hd.get("content-type", "") else d
        except ValueError: return x.status, hd, d
    def books(s):
        o = {}
        for b in s.ask("GET", "/api/books")[2]: b = s.ask("GET", f"/api/books/{b['id']}")[2]; o[b["title"] + "/" + str(b["trackCount"])] = b; s.names[b["id"]] = "#" + b["title"]; [s.names.__setitem__(c["id"], f"{b['title']}:{c['fileName']}") for c in b["companions"]]
        return o
    def named(s, v): v = json.dumps(v); [v := v.replace(k, n) for k, n in s.names.items() if k in v]; return json.loads(v)
    def stop(s): s.p.terminate(); s.p.wait(20)
R, B = servers = Server("rust"), Server("blood")
def compare(name):
    a, b = R.books(), B.books(); wrong = []; near = kinds = 0; seen = {}
    for k in a:
        x, y = R.named([a[k]["readingFile"], a[k]["companions"]]), B.named([b[k]["readingFile"], b[k]["companions"]])
        for p, q in zip(x[1], y[1]):
            seen[p["kind"]] = seen.get(p["kind"], 0) + 1
            # PDF text is only sized up here, so its count may be a little off; what it is may not.
            if p["extension"] == "pdf" and p.get("textCharacters") != q.get("textCharacters"): near += 1; m, n = p.pop("textCharacters", 0) or 0, q.pop("textCharacters", 0) or 0; wrong += [(k, "pdf text", m, n)] if abs(m - n) > .05 * m + 5 else []
        if x != y: wrong.append((k, x, y))
    check(f"{name}: {len(a)} books, {seen}, {near} PDFs sized up differently", list(a) == list(b) and not wrong, "\n  ".join(str(w)[:900] for w in wrong[:3])); return a, b
a, b = compare("extras"); files = same = 0; diff = []; types = set()
def view(s, x, body=True): st, h, d = x; return st, {k: h.get(k) for k in ("content-type", "content-length", "cache-control", "etag", "accept-ranges", "content-range", "content-security-policy", "x-content-type-options", "referrer-policy")}, d if body else None
for k in a:
    for c, e in zip(a[k]["companions"], b[k]["companions"]):
        paths = [("", {}), ("", {"Range": "bytes=3-9"})]
        if c["extension"] == "epub":
            try: paths += [("/entries/" + urllib.parse.quote(n), {}) for n in zipfile.ZipFile(R.lib / next(p.relative_to(R.lib) for p in R.lib.rglob(c["fileName"]) if p.stat().st_size == c["sizeBytes"])).namelist()] 
            except zipfile.BadZipFile: pass
            paths += [("/entries/none.html", {}), ("/entries/../x", {}), ("/entries/a%5Cb", {})]
        for p, h in paths:
            x, y = R.ask("GET", c["url"] + p, None, h), B.ask("GET", e["url"] + p, None, h); files += 1; u, v = view(R, x), view(B, y); types.add(u[1]["content-type"])
            if "/entries/" in p and u[0] == 200 == v[0]:
                for q in (u, v): q[1]["etag"] = q[1]["etag"].split("-", 2)[2] if q[1]["etag"] else None  # the rest is each copy's own file time
            if u == v: same += 1
            else: diff.append((c["fileName"], p, u[0], v[0], {q: (u[1][q], v[1][q]) for q in u[1] if u[1][q] != v[1][q]}, u[2][:60] if u[2] != v[2] else ""))
            if x[1].get("etag") and y[1].get("etag"): t = [s.ask("GET", z["url"] + p, None, {"If-None-Match": w[1]["etag"]})[0] for s, z, w in ((R, c, x), (B, e, y))]; files += 1; same += t == [304, 304]
check(f"{files} files, pages and ranges served alike, {len(types)} types", same == files, "\n  ".join(str(d)[:420] for d in diff[:5]))
o = [[(lambda x: (x[0], x[1].get("content-type"), len(x[2])))(s.ask("GET", f"/api/books/{z[k]['id']}/readalong")) for k in z] for s, z in ((R, a), (B, b))]; check("the reading copy of every book", o[0] == o[1], [q for q in zip(*o) if q[0] != q[1]][:4])
B1 = {"Content-Type": "multipart/form-data; boundary=QQ"}
def form(*p): return b"".join(f'--QQ\r\nContent-Disposition: form-data; name="{n}"'.encode() + (f'; filename="{f}"'.encode() if f is not None else b"") + b"\r\n\r\n" + d + b"\r\n" for n, f, d in p) + b"--QQ--\r\n"
free = [k for k in a if not any(c["extension"] == "epub" for c in a[k]["companions"]) and k.startswith("Title")]; good_book = epub(3, 9)[0]
paired = next(k for k in a if a[k]["readingFile"] and a[k]["readingFile"]["extension"] == "epub")
dup = io.BytesIO(); z = zipfile.ZipFile(dup, "w"); [z.writestr("same", "x") for _ in range(2)]; z.close(); deep = io.BytesIO(); z = zipfile.ZipFile(deep, "w", zipfile.ZIP_DEFLATED); z.writestr("bomb", b"\0" * 9_000_000); z.close()
def up(name, book, body, h=B1, words=True):
    o = [];
    for s, t in ((R, a), (B, b)): st, hd, d = s.ask("POST", f"/api/books/{t[book]['id'] if book in t else book}/ebook", body, h); o.append((st, None if st == 200 or not words else d, sorted(p.relative_to(s.lib).as_posix() for p in s.lib.rglob("*.epub"))))
    check(f"pair: {name} ({o[0][0]})", o[0] == o[1], [q for q in zip(*o) if q[0] != q[1]])
up("a book that has one", paired, form(("file", "x.epub", good_book))); up("no such book", "nope", form(("file", "x.epub", good_book))); f = free[0]
for n, body in (("another field", form(("files", "x.epub", good_book))), ("two", form(("file", "x.epub", good_book), ("file", "y.epub", good_book))), ("no name", form(("file", None, good_book))), ("not an EPUB name", form(("file", "x.pdf", good_book))), ("empty", form(("file", "x.epub", b""))), ("none", form())): up(n, f, body)
for n, d in (("not a ZIP", b"hello" * 99), ("cut", good_book[:-300]), ("no text", epub(break_="empty")[0]), ("no root", epub(break_="root")[0]), ("a damaged page", epub(break_="flip")[0]), ("a page too large", deep.getvalue())): up(n, f, form(("file", "x.epub", d)), words=False)
up("one", f, form(("file", "The Book: é?.epub", good_book))); up("the same again", f, form(("file", "The Book: é?.epub", good_book)))
up("beside a short text", free[1], form(("file", "zz.epub", epub(1, 1)[0]))); up("at the root, for one of three", "Gamma Title/1", form(("file", "whatever.epub", good_book))); a, b = compare("after pairing")
for s, t in ((R, a), (B, b)): s.ask("PUT", f"/api/books/{t['Gamma Title/1']['id']}/metadata", {"title": "Beta", "genres": []})
check("nothing half done is left", not list(B.lib.glob(".operalibre*")))
for s in servers: (s.lib / "Book 01" / "late.epub").write_bytes(good_book); (s.lib / "Alpha.jpg").unlink(missing_ok=True); [p.unlink() for p in (s.lib / "Book 02").glob("*.txt")]; s.t = time.time(); s.ask("POST", "/api/library/rescan"); s.t = time.time() - s.t
compare(f"after changes and a rescan ({R.t:.1f} s, {B.t:.1f} s)"); print("    ", [l for l in (B.home / "log").read_text().splitlines() if "operalibre:" in l or "trap" in l][:6]); print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
