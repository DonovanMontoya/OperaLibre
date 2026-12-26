"""Books as EPUBs that read themselves aloud: the same random, odd, damaged and hostile books through both servers.
Usage: python3 verify_export.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [BOOKS] [SEED]
Every book is written over one of a few shelves, so neither server has to scan again. Differences are kept in SCRATCH_DIR/differs."""
import atexit, collections, http.client, io, json, os, pathlib, random, re, shutil, socket, struct, subprocess, sys, threading, time, urllib.parse, zipfile, zlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); from processes import peak
from xml.parsers import expat
rust, blood, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 1200; SEED = int(sys.argv[5]) if len(sys.argv) > 5 else 7; good = bad = 0; PW = "correct horse battery"
# Cut short by `timeout`, it still has to stop the servers it started.
import signal; signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:3000], flush=True)
# All a server under test may find on its path. With the rest there, one once ran the Libation installed on this machine.
(work / "bin").mkdir(); [(work / "bin" / q).symlink_to(shutil.which(q)) for q in ("ffmpeg", "ffprobe")]; (work / "none").mkdir()
def tone(sec, ext, *how):
    p = work / f"t{sec}.{ext}"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=300:d={sec}", "-ar", "16000", *how, str(p)], check=True); return p.read_bytes()
LOW = ("-b:a", "16k"); M20, M7, A15 = tone(20, "mp3", *LOW), tone(7, "mp3", *LOW), tone(15, "m4a", *LOW); F9, O11, W5 = tone(9, "flac"), tone(11, "ogg", "-c:a", "libopus", "-b:a", "16k", "-ar", "48000"), tone(5, "wav")
SHELVES = [[("01.mp3", M20)], [("01.mp3", M7), ("02.MP3", M20), ("03.mp3", M7)], [("01.m4b", A15)], [("01.m4a", A15), ("02.mp3", M20)], [("01.flac", F9), ("02.mp3", M20)], [("01.wav", W5), ("02.ogg", O11), ("03.m4a", A15)], [("01.mp3", M20), ("02.mp3", M20)], [("01.mp3", M20)]]
LENGTHS = {id(M20): 20, id(M7): 7, id(A15): 15, id(F9): 9, id(O11): 11, id(W5): 5}

# Making books.
WORDS = "the a of and was meadow quiet été naïve 雪国 bees drifted lantern “where” don’t 😀 harbour R&D <so> winter river stone\u00a0wall co-op ol-cue-1 &eacute; x\u2003y é ]]".split(" ")
NAMES = {"é": "eacute", "\u00a0": "nbsp", "“": "ldquo", "’": "rsquo", "ï": "iuml", "\u2003": "emsp"}
esc = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
attr = lambda s: esc(s).replace('"', "&quot;").replace("'", "&#39;")
quote = lambda s: urllib.parse.quote(s, safe="/~@!$&'()*,;=+")
class Make:
    def __init__(m, r): m.r = r
    def one(m, *a): return m.r.choice(a)
    def p(m, x): return m.r.random() < x
    def sentence(m): return " ".join(m.r.choice(WORDS) for _ in range(m.one(1, 3, 6, 10, 18))) + m.one(".", "!", "?", "…")
    def shown(m, s, doctype):
        """A sentence as it might stand in a page: in entities, pieces, comments and markup."""
        o = ""; opened = []
        for c in s:
            k = m.r.random()
            if c in NAMES and doctype and k < .5: o += f"&{NAMES[c]};"
            elif k < .01: o += f"&#{ord(c)};"
            elif k < .02: o += f"&#x{ord(c):{m.one('x', 'X')}};"
            elif k < .025 and c != "]": o += f"<![CDATA[{c}]]>"
            elif c == " " and k < .15: o += m.one("\n", "\r\n", "  ", "\t", " <!-- a -> b -->", " <?php x > 1?>", "<br/> ", " <img src='a.png' alt='&lt;x>'/>", "\r")
            elif c == ">": o += "&gt;"
            else: o += esc(c)
            if m.p(.012): t = m.one("i", "b", "em", "span", "a", "strong", "u", "sup"); opened.append(t); o += f"<{t}{m.one('', ' id=%si%d%s' % ((q := m.one(chr(34), chr(39))), m.r.randrange(10**6), q), ' class=\"x>y\"', ' xml:lang=\"en\"', chr(10) + 'title=\"a&amp;b\"  ')}>"
            elif opened and m.p(.05): o += f"</{opened.pop()}{m.one('', ' ')}>"
        m.open = opened; return o
    def chapter(m, sentences, doctype):
        o, tail = "", []
        for s in sentences:
            x = m.shown(s, doctype); keep = m.open
            if keep and m.p(.4): tail += keep; o += x + " "; continue
            x += "".join(f"</{t}>" for t in reversed(keep)); 
            if m.p(.06) and " " in s and "<" not in x and not tail: a, b = x.split(" ", 1) if " " in x else (x, ""); o += f"<p>{a}</p>\n<p>{b}</p>"; continue
            o += (x + m.one(" ", "", "\n")) if tail or m.p(.4) else m.one("<p>%s</p>", "<div><p>%s</p></div>", "<blockquote>%s</blockquote>\n", "<ul><li>%s</li></ul>", "<h1 class='t'>%s</h1>", "<section><!-- c -->%s<hr/></section>") % x
            if tail and m.p(.3): o += "".join(f"</{t}>" for t in reversed(tail)); tail = []
            if m.p(.05): o += m.one("<style>p{} the</style>", "<script>if (1) the</script>", "<p>unheard words</p>", "<svg:svg xmlns:svg='s'><svg:text>drawn</svg:text></svg:svg>", "<p xmlns:q='q' q:a='1' a='2'/>")
        o += "".join(f"</{t}>" for t in reversed(tail))
        head = m.one("", "<?xml version='1.0' encoding='utf-8'?>\n", '<?xml version="1.0" encoding="UTF-8" standalone="no"?>', "<!-- first -->", "\ufeff" if not doctype else "")
        ns = m.one(' xmlns="http://www.w3.org/1999/xhtml"', "", ' xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"')
        return f"{head}{doctype}<html{ns}><head><title>T&#38;</title></head>{m.one('', chr(10))}<body{m.one('', ' class=%sb%s' % (chr(39), chr(39)))}>{o}</body></html>{m.one('', chr(10), '<!-- last -->')}"
    def book(m, length):
        r = m.r; m.old = m.p(.5); old = m.old; base = m.one("", "OEBPS/", "a b/", "Ü/x/", "OPS/"); n = m.one(1, 1, 2, 3, 5); files, chapters, cues = {}, [], []
        dt = lambda: m.one("", "", "<!DOCTYPE html>", '<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd">\n') if not old or m.p(.4) else '<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN"\n  "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd">'
        for k in range(n):
            name = m.one(f"c{k}.xhtml", f"text/c{k}.xhtml", f"te xt/Part #{k} & é's.xhtml", f"50%{k}.html", f"t/雪{k}.xhtml", f"a+b={k};~.xhtml"); s = [m.sentence() for _ in range(m.one(1, 2, 6, 25))]
            href = m.one(quote(name), quote(name), "./" + quote(name), "x/../" + quote(name), quote(name).lower() if name.isascii() and "%" not in quote(name) else quote(name)); chapters.append((name, href, s)); files[base + name] = m.chapter(s, dt())
        t, heard = r.choice([0, 0, r.uniform(0, length / 3)]), []
        total = sum(len(s) for _, _, s in chapters); step = (length - t) / total
        for _, href, s in chapters:
            if m.p(.12) and n > 1: t += step * len(s); continue
            for x in s:
                d = step * m.one(1, 1, .5, r.random())
                if m.p(.93): cues.append({"href": href, "text": m.one(x, x, " ".join(x.split()), x if "&" in x else x.replace("é", "&eacute;").replace("“", "&ldquo;"), x.replace("\u00a0", " ")), "startSeconds": m.one(t, round(t, 3), round(t, 2)), "endSeconds": max(t + d, t + .01), **({"words": [[t, t + d, 0, 3]]} if m.p(.3) else {})})
                t += step
        gaps = [{"startSeconds": (a := r.uniform(0, length)), "endSeconds": a + m.one(0, .0004, .5, 3, 100)} for _ in range(m.one(0, 0, 1, 2, 6))]
        smap = {"version": m.one(1, 2), "fragments": cues, **m.one({}, {"precision": "sentence"}, {"precision": None}), **({"recoveryGaps": gaps} if gaps else {})}
        q = lambda s: m.one('"%s"', "'%s'") % attr(s)
        def item(i, href, kind, more=""):
            a = [f"id={q(i)}", f"href={q(href)}", f"media-type={q(kind)}"] + ([more] if more else []); r.shuffle(a); x = "<item " + m.one(" ", "\n  ").join(a); return x + m.one("/>", " />", "></item>", ">\n</item>")
        items = [item(f"c{k}", h, "application/xhtml+xml", m.one("", "", "properties='scripted'")) for k, (_, h, _) in enumerate(chapters)]
        if m.p(.5): items.append(item("nav", "nav.xhtml", "application/xhtml+xml", m.one("properties='nav'", 'properties="svg  nav"', "", "properties='navy'"))); files[base + "nav.xhtml"] = f"{dt() if old else ''}<html xmlns='http://www.w3.org/1999/xhtml'><body><nav>N{'&nbsp;&eacute;' if old and '<!DOCTYPE' in files.get(base + 'nav.xhtml', '') else ''}</nav></body></html>"
        if m.p(.5): items.append(item("after", "after%20word.xhtml", "application/xhtml+xml")); files[base + "after word.xhtml"] = f'<!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml"><body><p title="A&nbsp;B">A&nbsp;B&hellip;&lt;&AMP;&zwj;</p><!-- &nbsp; --><![CDATA[&nbsp;]]></body></html>'
        items.append(item("pic", "i.png", "image/png")); files[base + "i.png"] = r.randbytes(3000)
        if m.p(.3): files[base + "ol-readalong-1/x.txt"] = "taken"
        if m.p(.1): files[base + m.one("ol-readalong-2/", "ol-readalong-x/", "ol-readalong-12/")] = ""
        if m.p(.1): items.append(item(m.one("ol-readalong-1", "ol-readalong-2-z", "ol-readalong-13", "ol-readalong-0"), "z.css", "text/css"))
        r.shuffle(items)
        meta = ["<dc:title>T &amp; é</dc:title>", "<dc:identifier id='u'>x</dc:identifier>", "<dc:creator" + (m.one(' opf:role="aut" opf:file-as="B, &quot;A&quot; &amp;"', " opf:role='aut'", " id='me' opf:file-as='x' opf:other='y'", '\n opf:role = "ill"  id="w&amp;"') if old else "") + ">A B</dc:creator>", "<dc:date" + (" opf:event='x'" if old and m.p(.5) else "") + ">2001</dc:date>", m.one("", "<meta name='cover' content='pic'/>", "<!-- note -->", "text"), m.one("", "<meta property='dcterms:modified'>2001-01-01T00:00:00Z</meta>", '<meta property="dcterms:modified">2001-01-01T00:00:00Z</meta>\n')]
        r.shuffle(meta); spine = "".join(m.one(f"<itemref idref={q(f'c{k}')}/>", f"<itemref idref={q(f'c{k}')} linear='no'></itemref>") for k in range(n)) + (m.one("<itemref idref='after'/>", "") if any("after" in i for i in items) else "")
        opf = f"{m.one('', '<?xml version=%s1.0%s?>' % (chr(39), chr(39)))}<package xmlns=\"http://www.idpf.org/2007/opf\" version={m.one(chr(34), chr(39)) if False else ''}{q('2.0' if old else m.one('3.0', '3.1', '3.0'))} unique-identifier='u'>{m.one('', chr(10))}<metadata xmlns:dc='http://purl.org/dc/elements/1.1/' xmlns:opf='http://www.idpf.org/2007/opf'>{''.join(meta)}</metadata><manifest>{m.one('', '<!-- <item> -->')}{''.join(items)}</manifest><spine{m.one('', ' toc=%sncx%s' % (chr(39), chr(39)))}>{spine}</spine>{m.one('', '<guide/>')}</package>"
        files = {"mimetype": "application/epub+zip", "META-INF/container.xml": f"{m.one('', '<!DOCTYPE container>', '<?xml version=%s1.0%s?>' % (chr(34), chr(34)))}<container xmlns='urn:oasis:names:tc:opendocument:xmlns:container' version='1.0'><rootfiles><rootfile full-path={q(base + 'b.opf')} media-type='application/oebps-package+xml'{m.one('/>', '></rootfile>')}</rootfiles></container>", base + "b.opf": opf, **files}
        m.base, m.names = base, [base + c[0] for c in chapters]; return files, smap
    def pack(m, files):
        r = m.r; o = io.BytesIO(); z = zipfile.ZipFile(o, "w"); L = list(files.items())
        if m.p(.2): r.shuffle(L)
        for n, d in L:
            i = zipfile.ZipInfo(n, m.one((1980, 1, 1, 0, 0, 0), (2020, 5, 17, 13, 5, 8))); i.compress_type = m.one(zipfile.ZIP_DEFLATED, zipfile.ZIP_DEFLATED, zipfile.ZIP_STORED); i.external_attr = m.one(0, 0o100644 << 16, 0o600 << 16, 0o40755 << 16 | 16 if n.endswith("/") else 32); i.create_system = m.one(3, 3, 0); z.writestr(i, d)
        z.close(); return o.getvalue()
BITS = ["<", ">", "&", "&amp;", "&nbsp;", "&bogus;", "&#0;", "&#xD800;", "&#99999999999;", "&#x;", "&#;", "'", '"', "=", "/", "</p>", "<p>", "<i>", "</i>", "<!--", "-->", "--", "<![CDATA[", "]]>", "<?", "?>", "<?xml version='1.0'?>", "<!DOCTYPE html>", "<!DOCTYPE a [<!ENTITY b 'c'>]>", "<!ENTITY", "\0", "\x0b", "\ufffe", "\uffff", "\u0301", "\r", "\r\n", "\n", ":", "a:b", "xmlns:a='b'", " xmlns=''", " xmlns:xml='x'", " xmlns:x='http://www.w3.org/XML/1998/namespace'", "xmlns:xmlns='1'", " a='1' a='2'", " id='x'", "é", "😀", "·", "</body>", "<body>", "<item/>", "<item>", "</item>", "\u0085", ";", "<a:b/>", "<1/>", "<é/>", " x:y='1'", "<b", "[", "]", "%", "standalone"]
def spoil(m, files, smap):
    """Something wrong, somewhere. Answers the archive, the map's text and what was done."""
    r = m.r; k = m.one("xml", "xml", "xml", "xml", "cut", "opf", "opf", "map", "map", "json", "zip", "zip", "zip", "member", "member")
    text = lambda: json.dumps(smap, ensure_ascii=m.p(.5))
    if k in ("xml", "cut"):
        n = m.one("META-INF/container.xml", m.base + "b.opf", *m.names, *m.names); s = files[n]
        for _ in range(m.one(1, 1, 2, 4)):
            i = r.randrange(len(s) + 1); j = min(len(s), i + m.one(0, 0, 1, 2, 5, 30)); s = s[:i] + (r.choice(BITS) if m.p(.8) else "") + s[j:]
        if k == "cut": s = s[:r.randrange(len(s) + 1)]
        files[n] = s.encode("utf-8", "surrogatepass") if m.p(.97) else s.encode("utf-16"); return m.pack(files), text(), k
    if k == "opf":
        n = m.base + "b.opf"; a, b = m.one((" version=", " varsion="), ("<manifest>", "<manifest/><m>"), ("<spine", "<spin"), ("<metadata", "<meta"), ("idref=", "idrf="), ("href=", "hrf="), ("id=", "ident="), ("media-type=", "media-overlay='x' media-type="), ("<item ", "<item><item "), ("c0", "c1"), ("<manifest>", "<manifest><item id='c0' href='gone.xhtml' media-type='application/xhtml+xml'/>"), ("href=\"", "href=\"../"), ("href='", "href='/"), ("href='", "href='%ff"), ("href='", "href='%e2%82"), ("href='", "href='a:b"), ("href='", "href='%5c"), ("<package", "<opf:package xmlns:opf='o'"), ("full-path", "path"), ("<dc:title>", "<meta property='dcterms:modified' opf:a='1'>x</meta><dc:title>"), ("</metadata>", "</metadata><metadata/>"), ("<itemref", "<itemref idref='c0'/><itemref"), ("version=", "version = "))
        for f in ("META-INF/container.xml", n): files[f] = files[f].replace(a, b, m.one(1, 1, 99))
        return m.pack(files), text(), f"{a} to {b}"
    if k == "map":
        f = smap["fragments"]; e = r.choice(f) if f else {}; w = m.one("text", "order", "late", "back", "version", "precision", "empty", "gap", "href", "again", "nothing", "huge", "zero")
        if w == "text": e["text"] = m.one("not there", "", " ", "&", "&amp;", "&nbsp;", "the")
        if w == "order": r.shuffle(f)
        if w == "late": e["endSeconds"] = m.one(1e9, 1e300, 20.09, 20.2)
        if w == "back": e["startSeconds"] = m.one(-1, -0.0, 1e300, 19.9999, 1e-9)
        if w == "version": smap["version"] = m.one(0, 3, 4294967295)
        if w == "precision": smap["precision"] = m.one("chapter", "word", "")
        if w == "empty": smap["fragments"] = []
        if w == "gap": smap["recoveryGaps"] = [{"startSeconds": m.one(-1, 0, 5, 1e300), "endSeconds": m.one(-2, 0, 5, 1e300)} for _ in range(3)]
        if w == "href": e["href"] = m.one("", "gone.xhtml", "c0.xhtml#x", e.get("href", "") + " ")
        if w == "again" and f: f.append({**f[0], "startSeconds": f[-1]["startSeconds"], "endSeconds": f[-1]["endSeconds"]})
        if w == "nothing": del f[1:]; e.update(startSeconds=0, endSeconds=.0001)
        if w == "huge": e["text"] = "the " * 5000
        if w == "zero": e["endSeconds"] = e.get("startSeconds", 0)
        return m.pack(files), text(), "map " + w
    if k == "json":
        s = text(); a, b = m.one(('"text": "', '"text": 1, "x": "'), ('"startSeconds": ', '"startSeconds": null, "x": '), ('"href"', '"hraf"'), ('"version": ', '"version": -'), ('"version": ', '"version": 1.0, "x": '), ('"version": ', '"version": 1, "version": '), ('"fragments"', '"fragmants"'), ('{"href"', '{"words": [[1, 2, 3]], "href"'), ('{"href"', '{"words": [[1, 2, -3, 1]], "href"'), ('{"href"', '{"words": [[1, 2, 4294967296, 1]], "href"'), ('{"href"', '{"words": null, "href"'), ('{"href"', '{"words": [[1, 2.5, 3, 4]], "href"'), ('{"href"', '{"more": [{"a": [1e5, -0.1, true]}], "href"'), ("}", ""), ("{", "[", ), ("]", "],"), ('"text": "', '"text": "\\ud800'), ('"text": "', '"text": "\\x'), ('"text": "', '"text": "\t'), ('"startSeconds": ', '"startSeconds": 0'), ('"startSeconds": ', '"startSeconds": +'), ('"endSeconds": ', '"endSeconds": 1e999, "x": '))
        return m.pack(files), s.replace(a, b, 1), f"map {a} to {b}"
    if k == "zip":
        z = bytearray(m.pack(files)); w = m.one("flip", "flip", "cut", "front", "after", "middle", "count", "password", "method")
        if w == "flip":
            for _ in range(m.one(1, 3)): z[r.randrange(len(z))] ^= 1 << r.randrange(8)
        if w == "cut": z = z[:r.randrange(len(z))]
        if w == "front": z = bytearray(b"some bytes in front") + z
        if w == "after": z += b"bytes after"
        if w == "middle": i = z.rindex(b"PK\1\2"); z[i:i] = b"xx"
        if w == "count": i = z.rindex(b"PK\5\6"); z[i + m.one(8, 10, 12, 16)] ^= m.one(1, 2, 255)
        if w in ("password", "method"):
            at = [i.start() for i in re.finditer(b"PK\1\2", z)]; i = r.choice(at); z[i + (8 if w == "password" else 10)] ^= m.one(1, 9)
        return bytes(z), text(), "zip " + w
    # Odd members.
    w = m.one("link", "up", "drive", "ux", "time", "ntfs", "jar", "page 437", "twice", "path", "large", "empty name", "zero", "comment", "own"); z = m.pack(files); o = io.BytesIO(z); a = zipfile.ZipFile(o, "a"); i = zipfile.ZipInfo("odd.txt", (2021, 2, 3, 4, 5, 6)); i.external_attr = 0o100644 << 16
    if w == "link": i.external_attr = 0o120777 << 16; i.create_system = m.one(0, 3, 10)
    if w == "up": i.filename = m.one("../odd", "a/../../odd", "a/../odd", "a\\..\\..\\odd", "/odd", "//odd", "./odd", "a/./odd", "..")
    if w == "drive": i.filename = m.one("C:odd", "C:/../odd", "a/C:/odd", "\\\\?\\C:\\a/b", "\\\\server\\share\\..\\x", "1:odd", "C:\\odd", "\\\\?\\odd", "\\\\.\\odd\\..\\..\\a", "//server/share/../../a", "//server", "//server/../a", "\\\\?\\UNC\\a\\b\\..\\c", "\\\\?\\odd\\..\\a", "\\\\?\\C:\\a\\..", "x" * 30000)
    if w == "ux": i.extra = b"\x37\x13\2\0ab"
    if w == "time": i.extra = m.one(b"UT\5\0\1\0\0\0\0", b"UT\0\0", b"UT\1\0\0", b"UT\x09\0\3\0\0\0\0\0\0\0\0")
    if w == "ntfs": i.extra = m.one(b"\x0a\0\x20\0\0\0\0\0\1\0\x18\0" + bytes(24), b"\x0a\0\4\0\0\0\0\0")
    if w == "jar": i.extra = m.one(b"\x34\x12\3\0abc", b"\0\0", b"ux")
    if w == "path": i.extra = m.one(b"up", b"up") + struct.pack("<HBI", 5 + 5, 1, zlib.crc32(b"odd.txt") ^ m.one(0, 0, 1)) + m.one(b"\xc3\xa9.tx", b"\xff\xfftxt")
    if w == "zero": i.filename = "a_b.txt"
    if w == "comment": i.comment = b"note"
    if w == "own": i.filename = m.base + m.one("ol-readalong-1/0.smil", "ol-readalong-1/contents.xhtml", "MIMETYPE")
    if w == "twice":
        import warnings; warnings.simplefilter("ignore"); i.filename = m.one("mimetype", m.base + "i.png", m.names[0], m.base + "b.opf", "META-INF/container.xml")
        a.writestr(i, m.one(b"other", files[i.filename])); a.close(); return o.getvalue(), text(), "member twice"
    a.writestr(i, b"x" * (300000 if w == "large" else 40), m.one(0, 8)); a.close(); z = o.getvalue()
    if w == "zero": z = z.replace(b"a_b.txt", b"a\0b.txt")
    if w == "page 437": z = z.replace(b"odd.txt", m.one(b"\x82dd.txt", b"o\xffd.txt", b"\xc3\xa9d.txt"))
    return z, text(), "member " + w

# Asking both.
def config(home, port, lib, **more): return f"port = {port}\nlibrary_root = {lib}\ndata_dir = {home / 'data'}\ndownload_temp_dir = {home / 'tmp'}\nmax_concurrent_book_downloads = 16\n" + "".join(f"{k} = {v}\n" for k, v in more.items())
class Server:
    def __init__(s, kind, lib, tools=True, **more):
        s.kind, s.home, s.tok = kind, work / f"{kind}{len(list(work.iterdir()))}", None; s.home.mkdir(); (s.home / "tmp").mkdir()
        with socket.socket() as k: k.bind(("127.0.0.1", 0)); s.port = k.getsockname()[1]
        c = s.home / "server.config"; c.write_text(config(s.home, s.port, lib, **more)); s.log = open(s.home / "log", "a")
        s.p = subprocess.Popen([rust if kind == "rust" else blood], env={"PATH": str(work / ("bin" if tools else "none")), "HOME": str(s.home), "OPERALIBRE_SERVER_CONFIG": str(c)}, cwd=s.home, stdout=s.log, stderr=s.log); atexit.register(s.stop)
        for _ in range(1200):
            try:
                if json.loads(s.raw("GET", "/api/health")[2])["ready"]: break
            except (OSError, KeyError, TypeError, ValueError, http.client.HTTPException): pass
            time.sleep(.05)
        s.tok = json.loads(s.raw("POST", "/api/auth/setup", {"username": "Ann", "password": PW})[2])["token"]; s.ids = {b["title"]: b["id"] for b in json.loads(s.raw("GET", "/api/books")[2])}
    def raw(s, m, p, b=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=180); c.request(m, p, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {s.tok}"} if s.tok else {})}); x = c.getresponse(); d = x.read(); c.close(); return x.status, {k.lower(): v for k, v in x.getheaders()}, d
    def export(s, title, m="GET"): return s.raw(m, f"/api/books/{s.ids[title]}/readalong.epub")
    def stop(s):
        if s.p.poll() is None: s.p.terminate(); s.p.wait(20)
# A short text is taken for a leaflet rather than the book.
PLAIN = {"mimetype": "application/epub+zip", "META-INF/container.xml": "<container><rootfiles><rootfile full-path='b.opf'/></rootfiles></container>", "b.opf": "<package version='3.0'><metadata></metadata><manifest><item id='c' href='c.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='c'/></spine></package>", "c.xhtml": "<html><body><p>" + "Plenty to read here. " * 3000 + "</p></body></html>"}
def shelve(lib, title, tracks):
    d = lib / title; d.mkdir(parents=True); [(d / n).write_bytes(b) for n, b in tracks]; m = Make(random.Random(1)); f, s = PLAIN, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]}
    import mutagen
    for n, _ in tracks:
        t = mutagen.File(d / n, easy=True)
        if t.tags is None: t.add_tags()
        try: t["album"] = title; t["title"] = n
        except (KeyError, TypeError): import mutagen.id3 as i3; t.tags.add(i3.TALB(encoding=3, text=title)); t.tags.add(i3.TIT2(encoding=3, text=n))
        t.save()
    (d / f"{title}.epub").write_bytes(m.pack(f)); (d / f"{title}.sync.json").write_text(json.dumps(s))
lib = work / "library"; titles = [f"Shélf {i}" for i in range(len(SHELVES))]; [shelve(lib, t, s) for t, s in zip(titles, SHELVES)]
R, B = servers = Server("rust", lib), Server("blood", lib); check("both list the shelves", set(R.ids) == set(B.ids) == set(titles), (R.ids, B.ids))
MADE = re.compile(rb'<meta property="dcterms:modified">\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ</meta>'); tally, wrong, lock = collections.Counter(), [], threading.Lock()
def sick(z):
    try: return z.testzip()
    except Exception as e: return repr(e)
# The two servers unpack with different code. Where a packed file is damaged, one may notice before the checksum does.
DAMAGED = ("corrupt deflate stream", "Invalid checksum", "File is larger than its declared uncompressed size")
def packed(z, i): at = i.header_offset + 30 + sum(struct.unpack_from('<HH', z, i.header_offset + 26)); return z[at:at + i.compress_size]
def well_formed(d): p = expat.ParserCreate(namespace_separator=" "); p.Parse(d, True)
def difference(u, v, old, sound):
    """What differs between two answers, or nothing."""
    if u[0] != v[0]: return f"{u[0]} {u[2][:200]} against {v[0]} {v[2][:200]}"
    for h in ("content-type", "content-disposition", "cache-control", "retry-after"):
        if u[1].get(h) != v[1].get(h): return f"{h}: {u[1].get(h)} against {v[1].get(h)}"
    if u[0] != 200:
        a, b = (json.loads(x[2])["message"] for x in (u, v))
        # Nor does Rust read those pages in a fixed order, so which missing one it names is chance.
        if old and all("Missing EPUB member" in x for x in (a, b)): return ""
        if a != b and all(x.endswith(DAMAGED) for x in (a, b)): tally["damage named otherwise"] += 1; return ""
        return "" if a == b else f"{a} against {b}"
    try: zipfile.ZipFile(io.BytesIO(u[2]))
    except zipfile.BadZipFile: return "" if not sound and abs(len(u[2]) - len(v[2])) < 900 else "Python cannot open it"  # a bad member name, carried over
    a, b = (zipfile.ZipFile(io.BytesIO(x[2])) for x in (u, v)); x, y = a.infolist(), b.infolist()
    # Rust writes the pages of an EPUB 2 that nobody reads aloud in no fixed order.
    if old: x.sort(key=lambda i: i.orig_filename); y.sort(key=lambda i: i.orig_filename)
    if [i.orig_filename for i in x] != [i.orig_filename for i in y]: return f"members {[i.orig_filename for i in x]} against {[i.orig_filename for i in y]}"
    if sick(b) != sick(a) or sound and sick(b) or b.infolist() and min(b.infolist(), key=lambda i: i.header_offset).orig_filename != "mimetype": return "not a sound EPUB archive"
    for i, j in zip(x, y):
        # On Windows Rust writes that the archive was made on DOS. The permissions in it are the same.
        for f in ("compress_type", "date_time", "external_attr", *(["create_system"] if os.name != "nt" else [])):
            if getattr(i, f) != getattr(j, f): return f"{f} of {i.filename}: {getattr(i, f)} against {getattr(j, f)}; {a.read(i)[:90]} / {b.read(j)[:90]}"
        try: p, q = a.read(i), b.read(j)
        except (zipfile.BadZipFile, zlib.error):
            # Damaged, and carried over as it was.
            if packed(u[2], i) != packed(v[2], j): return f"{i.filename} was not carried over as it was"
            continue
        if MADE.sub(b"", p) != MADE.sub(b"", q): k = next((k for k, (g, h) in enumerate(zip(p, q)) if g != h), 0); return f"{i.filename} at {k}: {p[max(0, k - 80):k + 80]} against {q[max(0, k - 80):k + 80]}"
        if sound and (i.filename.endswith((".opf", ".smil", "container.xml", "contents.xhtml")) or re.search(rb"ol-cue-\d+-sentence-0", q)): well_formed(q)
    if len(v[2]) > len(u[2]) * 1.02 + 400: return f"{len(v[2])} bytes against {len(u[2])}"
    sizes[0] += len(u[2]); sizes[1] += len(v[2]); return ""
sizes = [0, 0]
def worker(w):
    title, d, length = titles[w], lib / titles[w], sum(LENGTHS[id(b)] for _, b in SHELVES[w])
    for n in range(w, N, len(titles)):
        m = Make(random.Random(SEED * 10**6 + n)); files, smap = m.book(length); what = "sound"
        if m.p(.62): z, t, what = spoil(m, files, smap)
        else: z, t = m.pack(files), json.dumps(smap)
        for f, x in ((f"{title}.epub", z), (f"{title}.sync.json", t.encode("utf-8", "surrogatepass"))): (d / "new").write_bytes(x); os.replace(d / "new", d / f)
        o = [None, None]
        def ask(i):
            try: o[i] = servers[i].export(title)
            except (OSError, http.client.HTTPException) as e: o[i] = (0, {}, repr(e).encode())
        ts = [threading.Thread(target=ask, args=(i,)) for i in (0, 1)]; [q.start() for q in ts]; [q.join() for q in ts]
        try: e = difference(*o, m.old, what == "sound")
        except Exception as x: e = f"{type(x).__name__}: {x}"
        with lock:
            said = "" if o[0][0] == 200 else re.sub(r"\d+|'[^']*'|`[^`]*`|\b\S+\.(xhtml|html|opf)\b", "#", json.loads(o[0][2]).get("message", ""))[:90] if o[0][0] else "no answer"; tally[(o[0][0], said)] += 1; tally["sound" if what == "sound" else "spoiled"] += 1
            if e:
                p = work / "differs" / str(n); p.mkdir(parents=True); (p / "book.epub").write_bytes(z); (p / "book.sync.json").write_text(t, errors="surrogatepass"); wrong.append((n, what, e)); [(p / k).write_bytes(x[2]) for k, x in zip(("rust", "blood"), o)]
began = time.time(); ts = [threading.Thread(target=worker, args=(w,)) for w in range(len(titles))]; [t.start() for t in ts]; [t.join() for t in ts]
check(f"{N} books, {tally[(200, '')]} exported and {N - tally[(200, '')]} refused alike in {time.time() - began:.0f} s; {sizes[0] >> 10} KB from Rust, {sizes[1] >> 10} KB from Blood", not wrong, f"{len(wrong)} differ\n  " + "\n  ".join(f"{n} ({w}): {e[:420]}" for n, w, e in sorted(wrong)[:12]))
for k, v in sorted(((k, v) for k, v in tally.items() if isinstance(k, tuple)), key=lambda x: -x[1])[:60]: print(f"     {v:5} {k[0]} {k[1]}")
print(f"     {tally['sound']} of the books were sound; {tally['damage named otherwise']} times damage to packed data was named otherwise")
check("nothing is left in the download folders", not [*(B.home / "tmp").iterdir()], [*(B.home / "tmp").iterdir()])

# The answers around it.
def both(name, f): o = [f(s) for s in servers]; check(f"{name} ({o[0][0] if isinstance(o[0], tuple) else o[0]})", o[0] == o[1], o); return o[1]
def put(d, title, files, smap): (d / f"{title}.epub").write_bytes(Make(random.Random(3)).pack(files)); (d / f"{title}.sync.json").write_text(json.dumps(smap))
for t in titles: put(lib / t, t, PLAIN, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]})
brief = lambda x: (x[0], {k: v for k, v in x[1].items() if k in ("content-type", "content-disposition", "cache-control")}, json.loads(x[2]) if x[0] != 200 else "")
both("HEAD", lambda s: brief(s.export(titles[0], "HEAD"))); both("no such book", lambda s: brief(s.raw("GET", "/api/books/nope/readalong.epub")))
for s in servers: s.raw("POST", "/api/users", {"username": "bob", "password": PW}); s.bob = next(u for u in json.loads(s.raw("GET", "/api/users")[2]) if u["username"] == "bob")["id"]
def as_bob(s):
    own = s.tok; s.tok = None; tok = json.loads(s.raw("POST", "/api/auth/login", {"username": "bob", "password": PW})[2])["token"]; s.tok = tok; a = brief(s.export(titles[0])); s.tok = own; s.raw("PUT", f"/api/users/{s.bob}/book-access", {"allowedBookIds": []}); s.tok = tok; b = brief(s.export(titles[0])); s.tok = own; return a[0], b
both("a reader may, until the book is taken away", as_bob)
# What Rust gets wrong: 444 character names, a byte order mark before a document type, and what the zip program adds to each file.
page = "\ufeff<!DOCTYPE html><html xmlns='http://www.w3.org/1999/xhtml'><body><p>Plenty to read here.</p><p>&oelig;&Omega;&scaron;&alpha;&fjlig;</p></body></html>"; put(lib / titles[0], titles[0], {**PLAIN, "c.xhtml": page}, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]}); f = lib / titles[0] / f"{titles[0]}.epub"; k = f.read_bytes()
o = io.BytesIO()
with zipfile.ZipFile(io.BytesIO(k)) as a, zipfile.ZipFile(o, "w") as b:
    for i in a.infolist(): i.extra = b"ux\x0b\0\1\4\xe8\3\0\0\4\xe8\3\0\0"; b.writestr(i, a.read(i))
f.write_bytes(o.getvalue()); x = B.export(titles[0]); pages = [q.read(n).decode() for q in [zipfile.ZipFile(io.BytesIO(x[2]))] for n in q.namelist() if n.endswith("c.xhtml")] if x[0] == 200 else [str(x[2][:200])]; check("what Rust gets wrong is right here", x[0] == 200 and "œΩšαfj" in pages[0], pages)
put(lib / titles[0], titles[0], PLAIN, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]})
for n in ("epub", "sync.json"):
    f = lib / titles[0] / f"{titles[0]}.{n}"; k = f.read_bytes(); f.unlink(); both(f"the {n} is gone", lambda s: brief(s.export(titles[0]))); f.symlink_to("/etc/hostname"); both(f"the {n} is a link", lambda s: brief(s.export(titles[0]))); f.unlink(); f.write_bytes(k)
f = lib / titles[1] / "02.MP3"; k = f.read_bytes(); f.write_bytes(k[:5000]); both("a track shrank since the scan", lambda s: brief(s.export(titles[1]))); f.unlink(); both("a track is gone", lambda s: brief(s.export(titles[1]))); f.write_bytes(k)
f = lib / titles[4] / "01.flac"; k = f.read_bytes(); f.write_bytes(b"not sound at all" * 99); both("a track ffmpeg cannot read", lambda s: brief(s.export(titles[4]))); f.write_bytes(tone(60, "flac")); both("a track longer than it was", lambda s: brief(s.export(titles[4]))); f.write_bytes(k)
f = lib / titles[0] / f"{titles[0]}.sync.json"; k = f.read_bytes(); f.write_bytes(k + b" " * (64 << 20)); both("a map over 64 MiB", lambda s: brief(s.export(titles[0]))); f.write_bytes(k)
[s.stop() for s in servers]
servers = [Server(k, lib, tools=False) for k in ("rust", "blood")]; both("without ffmpeg", lambda s: [brief(s.export(t)) for t in titles]); [s.stop() for s in servers]
servers = [Server(k, lib, min_download_free_gib=9_000_000) for k in ("rust", "blood")]; both("a full disk", lambda s: brief(s.export(titles[0]))); [s.stop() for s in servers]

# Books that end the Rust server: each gets one of its own. Blood has to answer and go on.
def deep(n, t="b"): return f"<html><body>{f'<{t}>' * n}Plenty to read here.{f'</{t}>' * n}</body></html>"
many = "".join(f" xmlns:n{i}='{i}'" for i in range(60000)); HOSTILE = {"100,000 elements inside one another": deep(100000), "4,000 inside one another": deep(4000), "60,000 namespaces, bound again 60,000 times": f"<html{many}><body><p>Plenty to read here.</p>{'<a xmlns:z=%s%s/>' % (chr(39) * 2, '') * 60000}</body></html>", "400,000 attributes": f"<html><body><p{''.join(f' a{i}=%s%s' % (chr(39), chr(39)) for i in range(400000))}>Plenty to read here.</p></body></html>", "600,000 pieces of one text": f"<html><body><p>{'<![CDATA[]]>' * 600000}Plenty to read here.</p></body></html>"}
B = Server("blood", lib); 
for n, page in HOSTILE.items():
    put(lib / titles[0], titles[0], {**PLAIN, "c.xhtml": page}, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]}); PAD = "<p>" + "Plenty to read here. " * 3000 + "</p></body>"; f = lib / titles[0] / f"{titles[0]}.epub"; put(lib / titles[0], titles[0], {**PLAIN, "c.xhtml": page.replace("</body>", PAD)}, {"version": 1, "fragments": [{"href": "c.xhtml", "text": "Plenty to read here.", "startSeconds": 0, "endSeconds": 1}]}); s = Server("rust", lib); o = [None]
    def ask():
        try: o[0] = s.export(titles[0])
        except (OSError, http.client.HTTPException) as e: o[0] = (0, {}, repr(e).encode())
    q = threading.Thread(target=ask, daemon=True); q.start(); q.join(12); most = peak(s.p.pid) if s.p.poll() is None else 0; dead = s.p.poll()
    said = f"Rust: {'ended with signal ' + str(-dead) if dead is not None else 'still busy after 12 s' if o[0] is None else str(o[0][0]) + ' ' + str(o[0][2][:80] if o[0][0] != 200 else '')}{f', {most} MB' if most else ''}"; s.p.kill(); s.p.wait(); q.join(5)
    t = time.time(); x = B.export(titles[0]); t = time.time() - t; check(f"{n}: Blood {x[0]} {x[2][:110] if x[0] != 200 else ''} in {t:.2f} s. {said}", x[0] in (200, 400) and t < 5 and B.raw("GET", "/api/health")[0] == 200)
check("no request ended Blood's handler", "handler stopped" not in (B.home / "log").read_text(), (B.home / "log").read_text()[-600:]); B.stop()
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
