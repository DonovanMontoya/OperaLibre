"""Compare Blood's tag reader with the `lofty` crate on generated audio, whole and damaged.
Needs ffmpeg and mutagen. Usage: python3 verify_tags.py BLOOD_TAGPROBE RUST_ORACLE SCRATCH_DIR, or with - for both programs to make the audio only."""
import collections, io, pathlib, random, re, subprocess, sys

import mutagen.flac, mutagen.id3 as id3, mutagen.mp4 as mp4, mutagen.oggopus, mutagen.oggvorbis

blood, rust, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
work.mkdir(parents=True, exist_ok=True)
r = random.Random(11)
WORDS = ["Dune", "雪国", "Résumé — part", "A; B, C", "x" * 300, " padded ", "<b>bold</b>", "Tom & Jerry's", "12", "👩‍🚀"]
word = lambda: r.choice(WORDS)
PNG = b"\x89PNG\r\n\x1a\n" + bytes(range(200))


def ff(out, *args, seconds=3.3):
    if not out.exists():
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=440:d={seconds}", *args, str(out)], check=True)
    return out.read_bytes()


chapters = work / "chapters.txt"
chapters.write_text(";FFMETADATA1\ntitle=Meta\n" + "".join(f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={i*1000}\nEND={i*1000+1000}\ntitle=Part {i} é\n" for i in range(3)))
base = {
    "m4b": ff(work / "base.m4b", "-c:a", "aac", "-f", "mp4"),
    "chap.m4b": ff(work / "base.chap.m4b", "-i", str(chapters), "-map_metadata", "1", "-c:a", "aac", "-f", "mp4"),
    "mp3": ff(work / "base.mp3", "-b:a", "64k"),
    "vbr.mp3": ff(work / "base.vbr.mp3", "-q:a", "5"),
    "plain.mp3": ff(work / "base.plain.mp3", "-b:a", "128k", "-write_xing", "0", "-id3v2_version", "0"),
    "mono.mp3": ff(work / "base.mono.mp3", "-ac", "1", "-ar", "22050", "-b:a", "32k", "-write_xing", "0"),
    "flac": ff(work / "base.flac"),
    "ogg": ff(work / "base.ogg", "-c:a", "libvorbis"),
    "opus": ff(work / "base.opus", "-c:a", "libopus"),
}
files = [work / f"base.{k}" for k in base]


def save(name, data):
    p = work / name
    p.write_bytes(data)
    files.append(p)
    return p


for i in range(60):
    p = save(f"tag{i}.m4b", base[r.choice(["m4b", "chap.m4b"])])
    f = mp4.MP4(p)
    if f.tags is None:
        f.add_tags()
    for k in r.sample(["©nam", "©ART", "aART", "©alb", "©wrt", "©gen", "©day", "©cmt", "desc", "ldes", "©lyr", "cprt", "©too", "©grp", "purl", "soal", "abcd"], r.randint(1, 9)):
        f.tags[k] = [word() for _ in range(r.choice([1, 1, 1, 2]))]
    if r.random() < .5: f.tags["trkn"] = [(r.randint(0, 300), r.randint(0, 300))]
    if r.random() < .3: f.tags["disk"] = [(1, 2)]
    if r.random() < .3: f.tags["cpil"] = r.random() < .5
    if r.random() < .3: f.tags["rtng"] = [r.choice([0, 1, 2, 4])]
    for k in r.sample(["SUBTITLE", "NARRATOR", "LANGUAGE", "ASIN", "CONDUCTOR", "Series"], r.randint(0, 4)):
        f.tags[f"----:com.apple.iTunes:{k}"] = [mp4.MP4FreeForm(word().encode())]
    if r.random() < .5: f.tags["covr"] = [mp4.MP4Cover(PNG, mp4.MP4Cover.FORMAT_PNG)] * r.randint(1, 2)
    f.save()

for i in range(90):
    p = save(f"tag{i}.mp3", base[r.choice(["mp3", "vbr.mp3", "plain.mp3", "mono.mp3"])])
    t = id3.ID3()
    enc = lambda: r.choice([1, 2, 3])
    for k in r.sample(["TIT2", "TIT3", "TPE1", "TPE2", "TPE3", "TALB", "TCOM", "TPUB", "TEXT", "TLAN", "TCOP", "TSSE", "TOPE", "TSOA", "TENC", "TBPM"], r.randint(1, 8)):
        t.add(getattr(id3, k)(encoding=enc(), text=[word() for _ in range(r.choice([1, 1, 2]))]))
    if r.random() < .5: t.add(id3.TRCK(encoding=0, text=r.choice(["3", "3/12", "x", " 4 / 9 ", "0"])))
    if r.random() < .3: t.add(id3.TPOS(encoding=0, text="1/2"))
    if r.random() < .6: t.add(id3.TDRC(encoding=0, text=r.choice(["2001", "2001-05-06", "2001-05-06T07:08:09", "1999-12"])))
    if r.random() < .5: t.add(id3.TCON(encoding=enc(), text=r.choice([["Fantasy"], ["17"], ["(17)"], ["(4)(17)"], ["(183)"], ["RX"], ["A", "B"]])))
    for d in r.sample(["", "Notes", "ünï"], r.randint(0, 2)): t.add(id3.COMM(encoding=enc(), lang="eng", desc=d, text=word()))
    if r.random() < .3: t.add(id3.USLT(encoding=enc(), lang="eng", desc=r.choice(["", "ly"]), text=word()))
    for d in r.sample(["narrator", "WORK", "ASIN", "BARCODE", "ARTISTS", "MusicBrainz Album Id"], r.randint(0, 3)): t.add(id3.TXXX(encoding=enc(), desc=d, text=word()))
    if r.random() < .3: t.add(id3.WOAR(url="https://example.com/a"))
    if r.random() < .5: t.add(id3.APIC(encoding=enc(), mime="image/png", type=r.choice([0, 3]), desc=r.choice(["", "çover"]), data=PNG))
    if r.random() < .3: t.add(id3.CHAP(element_id="ch0", start_time=0, end_time=1500, start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text="One")]))
    v = r.choice([3, 4, 4])
    if v == 3: t.update_to_v23()
    t.save(p, v2_version=v, v1=r.choice([0, 2]))

for i in range(60):
    kind = r.choice(["flac", "ogg", "opus"])
    p = save(f"tag{i}.{kind}", base[kind])
    f = {"flac": mutagen.flac.FLAC, "ogg": mutagen.oggvorbis.OggVorbis, "opus": mutagen.oggopus.OggOpus}[kind](p)
    for k in r.sample(["TITLE", "Artist", "ALBUM", "albumartist", "COMPOSER", "PERFORMER", "DATE", "YEAR", "GENRE", "DESCRIPTION", "COMMENT", "ENCODER", "PUBLISHER", "ORGANIZATION", "NARRATOR", "ASIN", "TRACKNUMBER"], r.randint(1, 9)):
        f[k] = [word() for _ in range(r.choice([1, 1, 3]))]
    if kind == "flac" and r.random() < .5:
        pic = mutagen.flac.Picture(); pic.type = r.choice([3, 4]); pic.mime = "image/png"; pic.desc = "ç"; pic.data = PNG; pic.width = pic.height = 1; pic.depth = 24
        f.add_picture(pic)
    f.save()

def frames(t, v):
    b = io.BytesIO(); t.save(b, v2_version=v, v1=0); return b.getvalue()


def some_id3():
    t = id3.ID3(); t.add(id3.TIT2(encoding=3, text=word())); t.add(id3.TPE1(encoding=1, text=word()))
    if r.random() < .5: t.add(id3.TALB(encoding=3, text=[word(), word()])); t.add(id3.TRCK(encoding=0, text="2/7"))
    if r.random() < .4: t.add(id3.APIC(encoding=0, mime="image/png", type=3, desc="", data=PNG))
    if r.random() < .3: t.add(id3.CHAP(element_id="c", start_time=0, end_time=9, start_offset=2**32 - 1, end_offset=2**32 - 1, sub_frames=[id3.TIT2(encoding=3, text="One")]))
    v = r.choice([3, 4]); 
    if v == 3: t.update_to_v23()
    return frames(t, v)


def chunk(name, data, big, pad=b"\0"): return name + len(data).to_bytes(4, "big" if big else "little") + data + (pad if len(data) % 2 else b"")


def text(): return (word().encode() + b"\0" * r.randrange(3)) if r.random() < .9 else r.choice([b"\xff\xfe bad", b"", b"\0\0"])


for k, args in {"wav": [], "f32.wav": ["-c:a", "pcm_f32le"], "mulaw.wav": ["-c:a", "pcm_mulaw"], "adpcm.wav": ["-c:a", "adpcm_ms"], "s24.wav": ["-c:a", "pcm_s24le", "-ac", "2"], "surround.wav": ["-ac", "6"], "aiff": [], "aifc.aiff": ["-c:a", "pcm_f32be", "-ar", "11025"], "alaw.aiff": ["-c:a", "pcm_alaw", "-f", "aiff"], "aac": ["-c:a", "aac"], "lo.aac": ["-c:a", "aac", "-b:a", "24k", "-ar", "16000", "-ac", "1"], "st.aac": ["-c:a", "aac", "-b:a", "160k", "-ac", "2"]}.items():
    base[k] = ff(work / f"base.{k}", *args, seconds=r.choice([2.2, 5.7])); files.append(work / f"base.{k}")
for i in range(130):
    big = r.random() < .5
    src = base[r.choice(["aiff", "aifc.aiff", "alaw.aiff"] if big else ["wav", "f32.wav", "mulaw.wav", "adpcm.wav", "s24.wav", "surround.wav"])]
    extra = []
    for _ in range(r.randint(1, 5)):
        kind = r.random()
        if kind < .3: extra.append(chunk(r.choice([b"ID3 ", b"id3 "]), some_id3(), big))
        elif kind < .35: extra.append(chunk(b"ID3 ", b"ID3", big))
        elif big: extra.append(r.choice([lambda: chunk(r.choice([b"NAME", b"AUTH", b"(c) ", b"ANNO", b"ANNO"]), text(), big), lambda: chunk(b"COMT", (2).to_bytes(2, "big") + b"".join(b"\0" * 6 + len(t).to_bytes(2, "big") + t for t in (b"first", "zwei é".encode())), big), lambda: chunk(b"odd ", b"xyz", big)])())
        else: extra.append(chunk(b"LIST", r.choice([b"INFO", b"INFO", b"INFO", b"adtl"]) + b"".join(chunk(r.choice([b"INAM", b"IART", b"IPRD", b"IGNR", b"ICMT", b"ITRK", b"ICRD", b"ILNG", b"IXYZ", b"inam", b"ISFT"]), text(), False, r.choice([b"\0", b"\0", b"\0", b""])) for _ in range(r.randint(1, 6))), big))
    r.shuffle(extra); cut = 12 if r.random() < .3 else len(src)
    body = src[12:cut] + b"".join(extra) + src[cut:] if cut == 12 else src[12:] + b"".join(extra)
    save(f"iff{i}.{'aiff' if big else 'wav'}", src[:4] + (len(body) + 4).to_bytes(4, "big" if big else "little") + src[8:12] + body)
def old(): 
    f = lambda s, n: s.encode("latin1", "replace")[:n].ljust(n, b"\0"); return b"TAG" + f(word(), 30) + f(word(), 30) + f(r.choice(["", "Al"]), 30) + f(r.choice(["1999", "", "19x9", "0000"]), 4) + r.choice([f("note", 28) + b"\0" + bytes([r.randrange(4)]), f("n" * 30, 30)]) + bytes([r.choice([0, 17, 191, 192, 255])])
for i in range(60):
    k = r.choice(["aac", "lo.aac", "st.aac", "plain.mp3", "mono.mp3"]); data = base[k]
    if data[:3] == b"ID3": data = data[10 + (data[6] << 21 | data[7] << 14 | data[8] << 7 | data[9]):]
    # Two tags before raw AAC are left out: the crate takes the second one's text for MPEG audio and gives up.
    front = r.choice([b"", b"", some_id3(), some_id3() + (b"" if "aac" in k else some_id3())])
    save(f"raw{i}.{k.split('.')[-1]}", front + data + (old() if r.random() < .5 else b""))

def ape(front=False):
    """An APE tag, of either version, now and then a wrong one."""
    K = ["Album", "ALBUM", "Title", "Artist", "Album Artist", "Track", "Disc", "Year", "Genre", "Comment", "language", "Unknown", "Composer", "Cover Art (Front)", "Subtitle", "Label"]; items = b""; n = r.randint(0, 6)
    for _ in range(n): k = r.choice(K); bin_ = "Cover" in k; v = r.choice([word(), "3/12", "7", "a\0b", "1999-02-03"]).encode() if not bin_ else b"a.jpg\0\xff\xd8"; items += len(v).to_bytes(4, "little") + (2 if bin_ else r.choice([0, 0, 1, 4])).to_bytes(4, "little") + k.encode() + b"\0" + v
    if r.random() < .06: items = items[:-2]
    v = r.choice([1000, 2000, 2000]) if not front else 2000; mark = lambda f: b"APETAGEX" + v.to_bytes(4, "little") + (len(items) + 32).to_bytes(4, "little") + n.to_bytes(4, "little") + f.to_bytes(4, "little") + bytes(8)
    return (mark(0xA0000000) if v == 2000 else b"") + items + mark(0x80000000)
for i in range(80):
    k = r.choice(["plain.mp3", "mono.mp3"]); data = base[k]
    if data[:3] == b"ID3": data = data[10 + (data[6] << 21 | data[7] << 14 | data[8] << 7 | data[9]):]
    if r.random() < .5: data = data[data.index(b"\xff", 500):] if b"\xff" in data[500:] else data  # Without the header that counts the frames.
    save(f"ape{i}.mp3", (some_id3() if r.random() < .25 else b"") + (ape(True) if r.random() < .15 else b"") + data + (ape() if r.random() < .85 else b"") + (old() if r.random() < .3 else b""))

whole = list(files)
damaged = []
for i, p in enumerate(whole * 8):
    data = bytearray(p.read_bytes())
    for _ in range(r.choice([1, 1, 3])):
        at = r.randrange(min(len(data), r.choice([64, 1024, len(data)])))
        if r.random() < .25: del data[at:]
        else: data[at] = r.choice([0, 255, 127, r.randrange(256)])
        if not data: break
    q = work / f"bad{i}{p.suffix}"
    q.write_bytes(data)
    damaged.append(q)
if blood == "-": sys.exit()


def run(exe, paths):
    p = subprocess.run([exe], input="\n".join(map(str, paths)) + "\n", capture_output=True, text=True, timeout=100)
    if p.returncode: sys.exit(f"{exe} exited {p.returncode}: {p.stderr[-600:]}")
    return p.stdout.splitlines()


got, want = run(blood, whole), run(rust, whole)
bad, kinds = 0, collections.Counter()
for p, g, w in zip(whole, got, want):
    fields = re.sub(r" chapter:.*", "", g)
    if fields != w:
        bad += 1
        kinds[p.suffix] += 1
        a, b = (re.findall(r'\S+?=".*?(?<!\\)"/".*?"|picture:\S+|^\S+', x.replace("x" * 300, "xx")) for x in (fields, w))
        if kinds[p.suffix] <= 8: print(f"DIFF {p.name}\n  only blood {[x for x in a if x not in b]}\n  only rust  {[x for x in b if x not in a]}" + ("\n  same fields, other order: " + str(a) + "\n  rust: " + str(b) if sorted(a) == sorted(b) else ""))
print(f"{len(whole) - bad} of {len(whole)} whole files match; {sum('chapter:' in g for g in got)} have chapters")
c = got[1]
if c.count("chapter:mp4-chapter") != 3: bad += 1; print("FAIL chapters", c[-300:])

# A damaged file must never crash the reader. Blood may refuse more than lofty; it may not invent.
got, want = run(blood, damaged), run(rust, damaged)
print(f"{len(damaged)} damaged files read without a crash: {sum(re.sub(r' chapter:.*', '', g) == w for g, w in zip(got, want))} agree, Blood refuses {sum(g == 'none' and w != 'none' for g, w in zip(got, want))} that lofty reads")
sys.exit(bad > 0)
