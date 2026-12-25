"""Stand-ins for ffmpeg, echogarden and the add-on's recognizer, for verify_make.py. What they answer depends only on
the book, the stretch of audio, the text and the model, so both servers get the same. Audio "cut" by this ffmpeg is a
line of text saying which stretch of which file it is."""
import hashlib, json, os, pathlib, random, sys, time
ROOT = pathlib.Path(os.environ["FAKE_ROOT"]); NAME = pathlib.Path(sys.argv[0]).name; A = sys.argv[1:]
def note(*x):
    # A file each: on Windows two programs that add to one file at once lose lines.
    d = pathlib.Path(os.environ["FAKE_HOME"]) / "called"; d.mkdir(exist_ok=True); n = f"{os.getpid()}-{os.urandom(8).hex()}"; (d / f"{n}.part").write_text(json.dumps(x, ensure_ascii=False)); (d / f"{n}.part").rename(d / n)
def where(p):
    p = pathlib.Path(p)
    if p.suffix == ".wav": t, a, d = p.read_text().split("\t"); return t, float(a), float(d)
    return "/".join(p.parts[-2:]), 0.0, 1e9
def seeded(*x): return random.Random(hashlib.sha1(repr(x).encode()).hexdigest())
def close(x): return round(x, 2)
def fail(kind):
    if kind == "signal": os.kill(os.getpid(), 9)
    if kind == "134": sys.exit(134)
    if kind == "stderr": print("\n".join(f"line {i} é" for i in range(20)), file=sys.stderr); sys.exit(3)
    if kind == "quiet": sys.exit(0)
def book_of(track): return json.loads((ROOT / "books" / (track.split("/")[0] + ".json")).read_text())
def heard(track, a, d, model, r):
    """What this model makes of a stretch: the small ones mishear more."""
    b = book_of(track); out = []; sloppy = {"tiny": .03, "tiny.en": .03, "parakeet-tdt-110m": .03, "base": .01, "base.en": .01, "parakeet-tdt-0.6b-v2": .01}.get(model, 0) + (b.get("mumbled", 0) if model not in b.get("clear", ["small", "small.en"]) else 0)
    for w, s, e in b["speech"].get(track, []):
        if not a <= s < a + d: continue
        k = r.random()
        if k < sloppy: w = r.choice(["blah", "uh", w[::-1]])
        elif k < sloppy * 1.4: continue
        out.append({"type": "word", "text": w, "startTime": close(s - a), "endTime": close(e - a)})
    return out
def write(p, text): t = pathlib.Path(str(p) + ".part"); t.write_text(text); t.replace(p)
def transcribe(audio, out, model):
    t, a, d = where(audio); note("hear", t, close(a), close(d), model); b = book_of(t); r = seeded(t, close(a), close(d), model); time.sleep(b.get("slow", 0)); trouble = b.get("trouble", {}).get("hear", {})
    if any(x <= a < y and (m == "*" or m == model) for x, y, m in trouble.get("where", [])): fail(trouble["kind"])
    if any(x <= a < y and (m == "*" or m == model) for x, y, m in trouble.get("where", [])) and trouble["kind"] == "broken": return write(out, "[{\"type\":")
    w = heard(t, a, d, model, r); write(out, json.dumps({"timeline": w} if r.random() < .3 else [{"type": "segment", "text": "", "startTime": 0, "endTime": d, "timeline": w}] if r.random() < .5 else w))
if NAME == "ffmpeg":
    if "pcm_s16le" not in A: sys.exit(1)  # Measuring loudness: this audio has none.
    g = lambda k: A[A.index(k) + 1]; t, a, _ = where(g("-i")); s, d = float(g("-ss")), float(g("-t")); note("cut", t, close(a + s), close(d), [x for i, x in enumerate(A) if x != A[-1] and A[i - 1] not in ("-i", "-ss", "-t")]); b = book_of(t); x = b.get("trouble", {}).get("cut")
    if x and x["from"] <= a + s < x["to"]: fail(x["kind"])
    write(A[-1], f"{t}\t{a + s}\t{d}")
elif A[0] == "transcribe":
    m = next(x for x in A if x.startswith("--whisper.model="))[16:]; note("args", *[x for x in A[3:]]); transcribe(A[1], A[2], m)
elif A[0] == "detect-speech-language":
    t, a, d = where(A[1]); note("language", t, close(a), close(d), *A[3:]); b = book_of(t); write(A[2], json.dumps(b.get("spoken", [{"language": "en", "languageName": "English", "probability": .9}, {"language": "nl", "languageName": "Dutch", "probability": .05}])))
elif A[0] == "align":
    t, a, d = where(A[1]); text = pathlib.Path(A[2]).read_text(); note("align", t, close(a), close(d), hashlib.sha1(text.encode()).hexdigest()[:12], len(text), *A[4:]); b = book_of(t); x = b.get("trouble", {}).get("align")
    if x and x["from"] <= a < x["to"]: fail(x["kind"])
    r = seeded(t, close(a), close(d), text); exec((ROOT / "makers.py").read_text()); time.sleep(b.get("slow", 0))
    words = [[bare(w), s - a, e - a] for w, s, e in b["speech"].get(t, []) if a <= s < a + d]; s = aligned(text, words, 0)
    write(A[3], s)
elif A[-1] == "--overwrite" and "plan" in A:  # recognizer plan OUT [--language=] [--gpu]
    note("plan", *A[3:]); p = json.loads((ROOT / "plan.json").read_text()); x = p.get("fail"); fail(x) if x else None; write(A[2], json.dumps(p["answer"]))
elif "serve" in A:  # recognizer serve --model=M [--idle=N]
    m = next(x for x in A if x.startswith("--model="))[8:]; note("serve", *A[1:]); n = 0; p = json.loads((ROOT / "plan.json").read_text())
    for line in sys.stdin:
        q = json.loads(line); n += 1; print("loading model...", flush=True)
        if p.get("leaves") and n > p["leaves"]: sys.exit(0)
        if p.get("dies") and n > p["dies"]: print("out of memory", file=sys.stderr); os.kill(os.getpid(), 6)
        if p.get("refuses") and n % p["refuses"] == 0: print("@operalibre-recognizer " + json.dumps({"ok": False, "error": "too quiet\nto hear"}), flush=True); continue
        transcribe(q["audio"], q["output"], m); print("@operalibre-recognizer " + json.dumps({"ok": True}), flush=True)
else: note("unknown", *A); sys.exit(2)
