"""Read-along matching, compared with the Rust server's own code over made-up books, narrators and aligners.
Usage: python3 verify_follow.py FOLLOWPROBE RUST_ALIGN_ORACLE SCRATCH_DIR [CASES]"""
import collections, json, pathlib, random, subprocess, sys, time
blood, rust, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 6000; r = random.Random(23)
FEW = "the a of and it was he she said to in".split(); MANY = [a + b for a in "bar cor den fal gim hos jun kel lom mir nor pas quo rin sol tam vek wis yor zen".split() for b in "ta ner lo mish dy ro pen sil gu".split()]
ODD = ["don’t", "Été", "naïve", "ΣΊΣΥΦΟΣ", "İstanbul", "Straße", "ǅ", "𝒜lpha", "😀", "—", "x²", "Ⅷ", "１２", "co-op", "O'Neil", "ﬁn", "日本語", "e\u0301", "\u00a0", "٣", "K"]
def word(rich): return r.choice(FEW) if r.random() < .3 else r.choice(ODD) if r.random() < rich else r.choice(MANY)
def sentence(rich):
    w = [word(rich) for _ in range(r.choice([1, 2, 3, 5, 8, 12, 20, 40]))]; w[0] = w[0].capitalize()
    if r.random() < .2: w[0] = r.choice("“‘\"(«「") + w[0]
    return r.choice([" ", "  ", " ", "\u2003"] if r.random() < .05 else [" "]).join(w) + r.choice([".", ".", ".", "!", "?", "…", "。", ",", ".”", "?’", "!)", "", ".\"", "!」"])
def section(rich, n): return "".join(sentence(rich) + r.choice([" ", " ", " ", "\n\n", "\n", "\r\n"]) for _ in range(n))
def bare(s): return "".join(c for c in s if c.isalnum()).lower()
def u16(s): return len(s.encode("utf-16-le")) // 2
def clock(t, d):
    k = r.random(); return (t, t + d) if k < .97 else (t, t) if k < .98 else (t, t + r.uniform(2, 9)) if k < .99 else (t - r.uniform(0, 3), t + d)
def narrate(text, wild):
    """What a recognizer would write down of this text."""
    out, t, w = [], r.uniform(0, 4), text.split(); i = 0
    if r.random() < .3: w = [r.choice(MANY) for _ in range(r.randrange(1, 40))] + w
    if r.random() < .3: w = w + [r.choice(MANY) for _ in range(r.randrange(1, 60))]
    while i < len(w):
        k = r.random()
        if k < wild: i += r.choice([1, 1, 3, 10, 40]); t += r.choice([0, 0, 1, 4, 9]); continue
        if k < 2 * wild:
            for _ in range(r.choice([1, 1, 7, 20])): d = r.uniform(.1, .5); out.append([r.choice(MANY), *clock(t, d)]); t += d
            continue
        if k < 2.2 * wild: i = max(0, i - r.randrange(12))
        d = r.uniform(.1, .5); b = bare(w[i])
        if b: out.append([b, *clock(round(t, 3), round(d, 3))])
        t += d + (r.uniform(.3, 1.2) if w[i][-1] in ".!?…" else r.choice([0, 0, .05])); i += 1
    return [[a, max(b, 0) if r.random() < .98 else b, c] for a, b, c in out]
def aligned(text, heard, wild):
    """What an aligner would answer: segments of sentences of words, with places in the text."""
    t, at, segs, sent, words = 0.0, 0, [], [], []; clocks = {}
    for h in heard: clocks.setdefault(h[0], []).append(h)
    i = 0
    def close():
        nonlocal words
        if not words: return
        a, b = words[0], words[-1]; s = {"type": "sentence", "text": text[a["_"][0]:b["_"][1]], "startTime": a["startTime"], "endTime": b["endTime"], "timeline": words}
        if r.random() < .5: s |= {"startOffsetUtf16": a.get("startOffsetUtf16"), "endOffsetUtf16": b.get("endOffsetUtf16")}
        if r.random() < .06: s["endTime"] = s["startTime"]
        if r.random() < .06: s["startTime"] += r.uniform(.2, 1.1)
        if r.random() < .1: s["text"] = "  " + s["text"].replace(" ", "\n", 1)
        if r.random() < .03: s["timeline"] = [{"type": "phrase", "text": "", "timeline": words}]
        if r.random() < .02: s.pop("timeline")
        sent.append(s); words = []
    while i < len(text):
        while i < len(text) and text[i].isspace(): i += 1
        j = i
        while j < len(text) and not text[j].isspace(): j += 1
        if i == j: break
        raw = text[i:j]; c = clocks.get(bare(raw), [])
        if c and r.random() < .9: h = c.pop(0) if r.random() < .8 else c[0]; s, e = h[1] + r.choice([0, 0, .1, .3, .6, -.4, 3]), h[2] + r.choice([0, 0, .1, .3, -.05])
        else: s, e = t, t + .3
        a, b = u16(text[:i]), u16(text[:j]); x = {"type": "word", "text": raw.strip(".,!?”“\"") if r.random() < .7 else raw, "startTime": round(s, 4), "endTime": round(e, 4), "_": (i, j)}
        if r.random() < .97: x |= {"startOffsetUtf16": a, "endOffsetUtf16": b}
        if r.random() < .1: x["timeline"] = [{"type": "token", "text": "q", "startTime": 1, "endTime": 2}]
        words.append(x); t = max(t, e); i = j
        if raw[-1] in ".!?…。" or r.random() < .02: close()
        if len(sent) > 6 and r.random() < .3: segs.append({"type": "segment", "text": "", "startTime": sent[0]["startTime"], "endTime": sent[-1]["endTime"], "timeline": sent}); sent = []
    close(); segs += sent if r.random() < .3 else [{"type": "segment", "startTime": 0, "endTime": t, "timeline": sent}]
    k = r.random()
    if k < .1: segs = [w for s in segs for x in s.get("timeline") or [] for w in (x.get("timeline") or [])]
    if k > .97: r.choice(segs or [{}]).update(r.choice([{"type": 5}, {"startTime": None}, {"startTime": "1"}, {"text": None}, {"timeline": None}, {"startOffsetUtf16": -1}, {"startOffsetUtf16": 1.5}, {"timeline": {}}, {"startOffsetUtf16": None}]))
    s = json.dumps({"timeline": segs} if r.random() < .3 else segs, ensure_ascii=r.random() < .5)
    return s if r.random() < .99 else r.choice(["", "[", "{}", "null", "3", s[:-1]])
WORDS = "one two three four five nine eleven twelve nineteen twenty thirty-one forty five ninety-nine I II III IV IX XIV XL CC CCI IIII VX Zero".split() + ["Twenty One", "Twenty-One", "sixty six", "1", "01", "007", "2", "3", "12", "4294967296", "99999999999999999999", "16th"]
NAMES = ["", "The Crossing", "A", "B", "C", "a", "Map of Roshar", "Folio: The Lizard", "Navani's Notebook", "Prologue", "Epilogue", "Dedication", "Cover", "Acknowledgments", "About the Author", "Copyright", "Contents", "End Credits", "Maps", "Title Page", "Seven Swans & Sons", "Été", "Interlude", "The Long Dark Night of Winter", "Winter", "the long night"]
def label():
    n = r.choice(WORDS) if r.random() < .5 else str(r.randrange(1, 9)); t = r.choice(NAMES); m = r.choice([":", ".", " -", " –", "—", ")", "", " ", ": ", ". ", ":  -"])
    return r.choice([f"Chapter {n}{m} {t}", f"{n}{m} {t}", f"CHAPTER {n}", f"Ch. {n}{m}{t}", f"ch {n}", t, t, f"Part {n}{m} {t}", f"Interlude {n}{m} {t}", f"I-{n}{m} {t}", f"{t} I-{n} {t}", f"Book {n}: Chapter {r.randrange(9)}: {t}", f"{t}: {n}. {t}", f"Dune: {t}", f"Interlude: {t}", f"Pre-interlude {n}", f"Chapter {n}{r.choice('abAB')}", f"  {n} ", f"abc-{n}x", f"{n}. Interlude: {t}", t.upper() + " ", "’" + t])
def titled():
    toc = [label() for _ in range(r.randrange(0, 14))]
    if r.random() < .6: toc = [f"Chapter {i + 1}" + (f": {r.choice(NAMES)}" if r.random() < .5 else "") for i in range(r.randrange(1, 12))]
    titles = []
    for t in toc:
        k = r.random()
        if k < .1: continue
        if k < .2: titles += [t + c for c in "abc"[:r.randrange(1, 4)]]; continue
        titles.append(t if k < .7 else t.split(":")[0] if k < .8 else label())
        if r.random() < .15: titles.append(r.choice(NAMES + ["Folio: Map", "Sketchbook: Glyphs"]))
    if r.random() < .1: titles = [r.choice(NAMES) for _ in titles]
    at, places = 0, []
    for _ in toc: places.append(at); at += r.choice([0, 1, 1, 1, 1, 2, 3])
    sections = [(f"c{i // r.choice([1, 1, 2])}.xhtml", r.choice(["", " ", r.choice(NAMES) + "\n\n" + section(0, 1), "Dune\n\n" + r.choice(titles or ["x"]), r.choice(titles or ["x"]) + "\n\nWords.", section(0, 2)])) for i in range(at + 1 + r.randrange(3))]
    if r.random() < .1: r.shuffle(places)
    return {"titles": titles, "toc": list(zip(toc, places)), "sections": sections}
def spoken(big=0):
    rich = r.choice([0, 0, .1, .4]); wild = r.choice([0, .005, .02, .1]); sections = [(f"c{i}.xhtml", r.choice(["", " \n"]) if r.random() < .1 else section(rich, big or r.randrange(1, 14))) for i in range(r.randrange(1, 5))]
    if r.random() < .15 and len(sections) > 1: sections[-1] = ("again.xhtml", sections[0][1])
    text = "\n\n".join(t.strip() for _, t in sections if t.strip()); lines = text.split(". "); kept = ". ".join(x for x in lines if r.random() > r.choice([0, .05, .2]))
    heard = narrate(kept, wild); total = u16(text); end = heard[-1][2] if heard else 1; a = r.choice([0, 0, r.randrange(total + 3)])
    return {"sections": sections, "heard": heard, "clip": narrate(section(0, 1), 0), "a": a, "b": r.choice([total, r.randrange(total + 5), total * 2]), "x": round(r.uniform(0, end), 3), "y": round(r.uniform(end / 2, end + 5), 3), "heading": label(), "timeline": aligned(text, [list(h) for h in heard], wild)}
def ask(exe, cases, form):
    t = time.time(); p = subprocess.run([exe], input="".join(json.dumps(form(c), ensure_ascii=False) + "\n" for c in cases), capture_output=True, text=True, timeout=600)
    out = [json.loads(x) for x in p.stdout.splitlines()]; assert len(out) == len(cases), (exe, len(out), p.returncode, p.stderr[-1500:], json.dumps(form(cases[len(out)]), ensure_ascii=False)[:3000]); return out, time.time() - t
def named(c): return {**c, "sections": [{"href": h, "text": t} for h, t in c["sections"]], **{k: [{"text": a, "from": float(x), "to": float(y)} for a, x, y in c[k]] for k in ("heard", "clip") if k in c}, **({"toc": [{"title": a, "section": b} for a, b in c["toc"]]} if "toc" in c else {})}
def still(v):
    """Sentences that take no time, in an aligner's answer or in what the programs print."""
    if isinstance(v, dict): return still(v.get("timeline") or []) if v.get("type") != "sentence" else v.get("startTime", 0) == v.get("endTime", 0)
    if v and isinstance(v[0], str): return still(v[6]) if v[0] != "sentence" else v[2] == v[3]
    return sum(map(still, v))
def same(a, b):
    if isinstance(a, bool) or isinstance(b, bool) or a is None or b is None or isinstance(a, str) or isinstance(b, str): return a == b and type(a) == type(b)
    if isinstance(a, list): return isinstance(b, list) and len(a) == len(b) and all(map(same, a, b))
    if isinstance(a, dict): return isinstance(b, dict) and a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    return a == b
cases = [titled() if r.random() < .4 else spoken() for _ in range(N)]; (R, _), (B, _) = ask(rust, cases, lambda c: c), ask(blood, cases, named); bad = collections.Counter(); seen = collections.Counter(); first = {}
for i, (c, a, b) in enumerate(zip(cases, R, B)):
    for k in {**a, **b}:
        seen[k] += 1
        if not same(a.get(k), b.get(k)):
            bad[k] += 1; size = len(json.dumps(c))
            if k not in first or size < first[k][0]: first[k] = (size, i)
for k, (_, i) in first.items(): print(f"FAIL {k}: {bad[k]} of {seen[k]} differ; smallest is case {i}\n  rust  {str(R[i].get(k))[:900]}\n  blood {str(B[i].get(k))[:900]}"); (work / f"{k}.json").write_text(json.dumps(cases[i], ensure_ascii=False, indent=1))
# How often each rule had something to do: a comparison of nothing proves nothing.
did = {"heading before the text": sum(o["leading"][0] for o in R if "leading" in o), "asides kept": sum(o["extra"][0] for o in R if "extra" in o), "endings kept": sum(o["extra"][1] for o in R if "extra" in o), "sentences blanked": sum(o["masked"][0] for o in R if "masked" in o), "skipped passages": sum(len(o["gaps"]) for o in R if "gaps" in o), "unclear openings": sum(len(o["unheard"]) for o in R if "unheard" in o), "places found again": sum(bool(o.get("recover")) for o in R), "windows with an end": sum(bool(o["anchor"][1]) for o in R if "anchor" in o), "windows with a lead-in": sum(o["anchor"][0] > 0 for o in R if "anchor" in o), "short sentences timed": sum(still(json.loads(c["timeline"])) > still(o["zero"]) for c, o in zip(cases, R) if "zero" in o), "starts moved": sum(o["starts"] != o["zero"] for o in R if "zero" in o), "clocks moved": sum(o["clocks"] != o["starts"] for o in R if "zero" in o), "bad timelines": sum(o.get("timeline") == "bad" for o in R), "retries": sum(o["retry"][0] for o in R if "retry" in o), "tracks matched": sum(isinstance(o.get("tracks"), list) for o in R), "chapters matched": sum(isinstance(o.get("chapters"), list) for o in R), "chapters joined": sum(any(p[1] > p[0] + 1 for p in o["chapters"]) for o in R if isinstance(o.get("chapters"), list))}
print("     how often each rule acted:", did); idle = [k for k, n in did.items() if n < 5]
if idle: print("FAIL rules that hardly acted:", idle)
r.seed(5); books = [spoken(900) for _ in range(4)]; (R, tr), (B, tb) = ask(rust, books, lambda c: c), ask(blood, books, named); slow = [k for a, b in zip(R, B) for k in a if not same(a[k], b.get(k))]
print(f"     {sum(len(c['heard']) for c in books):,} heard words in 4 long books: Rust {tr:.2f} s, Blood {tb:.2f} s")
if slow: print("FAIL long books differ in", sorted(set(slow)))
print(f"{sum(seen.values())} answers compared over {N} cases, {sum(bad.values())} differ"); sys.exit(bool(bad or idle or slow))
