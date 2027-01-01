"""Damaged and hostile documents must never crash or stall a scan.
Usage: python3 verify_documents.py DOCPROBE SCRATCH_DIR"""
import io, pathlib, random, re, subprocess, sys, time, zipfile, zlib
exe, work = sys.argv[1], pathlib.Path(sys.argv[2]); work.mkdir(parents=True); r = random.Random(4)
src = pathlib.Path(__file__).with_name("verify_ebooks.py").read_text(); space = {"r": r, "io": io, "zipfile": zipfile, "zlib": zlib, "urllib": __import__("urllib.parse"), "Image": __import__("PIL.Image").Image}
exec(src[src.index("def pic("):src.index("lib = work")], space); epub, pdf, html, prose = (space[k] for k in ("epub", "pdf", "html", "prose"))
def objstm():
    """A PDF whose objects sit in a compressed stream, found through a compressed index."""
    o = [b"<</Type /Catalog /Pages 2 0 R>>", b"<</Type /Pages /Kids [3 0 R] /Count 1>>", b"<</Type /Page /Parent 2 0 R /Contents 5 0 R /Resources <<>>>>"]; h = b""; b = b""
    for i, x in enumerate(o): h += b"%d %d " % (i + 1, len(b)); b += x + b" "
    f = b"%PDF-1.5\n"; at = {}; z = zlib.compress(h + b)
    for n, d, x in ((4, z, b"/Type /ObjStm /N 3 /First %d /Filter /FlateDecode" % len(h)), (5, b"BT (hello there) Tj ET", b"")): at[n] = len(f); f += b"%d 0 obj\n<<%s /Length %d>>\nstream\n" % (n, x, len(d)) + d + b"\nendstream\nendobj\n"
    x = len(f); rows = b"\0\0\0\0" + b"".join(b"\2" + (4).to_bytes(2, "big") + bytes([i]) for i in range(3)) + b"".join(b"\1" + v.to_bytes(2, "big") + b"\0" for v in (at[4], at[5], x)); z = zlib.compress(rows)
    return f + b"6 0 obj\n<</Type /XRef /Size 7 /Root 1 0 R /W [1 2 1] /Filter /FlateDecode /Length %d>>\nstream\n" % len(z) + z + b"\nendstream\nendobj\nstartxref\n%d\n%%%%EOF" % x
good = [("epub", epub(r.randint(1, 4), 5)[0]) for _ in range(12)] + [("pdf", pdf(r.randint(1, 4), 60, r.randrange(3), wide=r.random() < .5)) for _ in range(12)] + [("pdf", objstm()) for _ in range(4)] + [("html", html(9).encode()) for _ in range(4)] + [("txt", prose(50).encode())]
loop = pdf(1, 8, 1).replace(b"/Kids [7 0 R]", b"/Kids [2 0 R]"); form = pdf(1, 8, 1).replace(b"/Subtype /Image ", b"/Subtype /Form  /Resources 7 0 R ")
def zipped(**f): o = io.BytesIO(); z = zipfile.ZipFile(o, "w", zipfile.ZIP_DEFLATED); [z.writestr(k.replace("__", "/"), v) for k, v in f.items()]; z.close(); return o.getvalue()
C = {"META-INF__container.xml": "<rootfile full-path='c.opf'>"}
hostile = [("pdf", loop), ("pdf", form), ("epub", zipped(**C, **{"c.opf": "<item id=a href=b" * 200000})), ("epub", zipped(**C, **{"c.opf": "<item id='a' href='p' media-type='html'><itemref idref='a'>" + "<itemref idref='a'>" * 3000, "p": "<body>" + "<" * 90000})), ("epub", zipped(**C, **{"c.opf": "<item id='a' href='p' media-type='html'><itemref idref='a'>", "p": "<body>" + "<script>" * 90000})), ("epub", zipped(**C, **{"c.opf": "&" * 4_000_000})), ("html", b"<body>" + b"<!--" * 400000), ("html", b"<style>" * 400000), ("html", b"&" * 3_000_000), ("html", b"\xf0" * 100001), ("pdf", b"%PDF-1.5\n" + b"[" * 300000), ("pdf", b"%PDF-1.5\n1 0 obj\n" + b"<<" * 300000 + b"\ntrailer <</Root 1 0 R>>\nstartxref\n9\n%%EOF")]
paths = []
for i, (k, d) in enumerate(good + hostile): p = work / f"{'g' if i < len(good) else 'h'}{i}.{k}"; p.write_bytes(d); paths.append(p)
for i in range(4000):
    k, d = r.choice(good); d = bytearray(d)
    for _ in range(r.choice([1, 1, 2, 6])):
        if not d: break
        at = r.randrange(len(d)); how = r.random()
        if how < .15: del d[at:]
        elif how < .3: del d[at:at + r.randrange(1, 30)]
        elif how < .45: d[at:at] = r.choice([b"\xff" * 8, b"9999999999", b"<<", b">>", b"(", b"0 R", b"\0" * 5, bytes(d[:r.randrange(1, 60)])])
        else: d[at] = r.choice([0, 255, 127, r.randrange(256), ord("9")])
    p = work / f"d{i}.{k}"; p.write_bytes(d); paths.append(p)
bad = 0; slow = []; lines = 0
for lot in [[p] for p in paths[len(good):len(good) + len(hostile)]] + [paths[:len(good)]] + [paths[i:i + 500] for i in range(len(good) + len(hostile), len(paths), 500)]:
    t = time.time()
    try: q = subprocess.run([exe], input="\n".join(map(str, lot)) + "\n", capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired: bad += 1; print("FAIL stalled on", lot[0].name); continue
    took = time.time() - t; lines += q.stdout.count("\n")
    if q.returncode: bad += 1; print("FAIL", q.stdout[-120:].replace("\n", " | "), q.stderr[:300])
    if len(lot) == 1 and took > 3: slow.append((lot[0].name, round(took, 1)))
    if lot[0].name.startswith("g") and (q.stdout.count("true") or re.search(r"\.\w+ 0 ", q.stdout)): bad += 1; print("FAIL good files", q.stdout[:900])
print(("FAIL slow " + str(slow) + "\n" if slow else "") + f"{lines} of {len(paths)} documents read, {len(hostile)} of them hostile; {bad} crashes or stalls"); sys.exit(bool(bad or slow))
