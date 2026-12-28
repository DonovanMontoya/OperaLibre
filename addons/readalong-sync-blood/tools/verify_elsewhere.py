#!/usr/bin/env python3
"""verify_elsewhere.py RECOGNIZER SOUND_FOLDER MODELS_FOLDER ANSWERS.json [--write | --alike]
The program on any system beside what it answered on Linux x64. `make_audio.sh` makes SOUND_FOLDER; --write keeps this
program's answers in ANSWERS.json, and without it they are compared with those there. --alike is for the build without AVX2, which
rounds in its own way: a word here and there may differ. What MODELS_FOLDER lacks is fetched
first, from the real addresses: the small English model and Whisper `tiny`. BLOOD_WITH=wine runs a Windows program in Wine."""
import difflib, json, os, pathlib, re, shutil, subprocess, sys, tempfile, time
rec, sounds, models, answers = (pathlib.Path(p).resolve() for p in sys.argv[1:5]); WRITE, ALIKE = "--write" in sys.argv, "--alike" in sys.argv; WITH = os.environ.get("BLOOD_WITH", "").split()
T = pathlib.Path(tempfile.mkdtemp(prefix="opl-else-")); good = bad = 0; MARK = "@operalibre-recognizer "
env = {**{k: v for k, v in os.environ.items() if k.upper() in ("SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "TEMP", "TMP", "PATH", "PROCESSOR_IDENTIFIER", "WINEPREFIX", "WINEDEBUG", "TMPDIR")}, "HOME": str(T), "USERPROFILE": str(T), "LOCALAPPDATA": str(T), "OPERALIBRE_READALONG_MODELS": str(models)}
def check(what, ok, more=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", what, "" if ok else str(more)[:900], flush=True)
def run(*a, limit=600): return subprocess.run([*WITH, str(rec), *map(str, a)], env=env, capture_output=True, text=True, encoding="utf8", errors="replace", timeout=limit)
def leaves(t):
    for e in t if isinstance(t, list) else t["timeline"]:
        if e.get("type") == "word": yield [e["text"], e["startTime"], e["endTime"]]
        elif "timeline" in e: yield from leaves(e["timeline"])
def answer(*a):
    out = T / "o.json"; out.unlink(missing_ok=True); t = time.time(); p = run(*[out if x is None else x for x in a]); took = time.time() - t
    return (json.loads(out.read_text(encoding="utf8")) if p.returncode == 0 and out.exists() else {"failed": p.returncode, "said": p.stderr.strip().split("\n")[0][:200]}), took

# Models. Each program fetches its own with its own encryption, and the small one is unpacked by the system's `tar`.
for m, f in (("parakeet-tdt-110m", "encoder.int8.onnx"), ("whisper.cpp-tiny", "ggml-tiny.bin")):
    if not (models / m / f).exists() and not (models / f).exists():
        t = time.time(); p = run("fetch", m, models, limit=1800); check(f"{m} is fetched and is the pinned one ({time.time() - t:.0f} s)", p.returncode == 0, p.stderr[-600:])
p = run("verify", "parakeet-tdt-110m", models); check("the model is verified", p.returncode == 0, p.stderr); p = run("check"); check("the program hears silence", p.returncode == 0, p.stderr)

heard, spent, long = {}, 0, 0
wavs = sorted(p for p in sounds.glob("*.wav")); size = lambda p: max(0, p.stat().st_size - 44) / 32000
for p in wavs:
    heard[f"hear {p.name}"], took = answer("transcribe", p, None, "--model=parakeet-tdt-110m")
    if size(p) > 10: spent += took; long += size(p)
print(f"     {long / spent:.0f} times as fast as speech, starting anew for each recording", flush=True)
for w in ("one_slt", "two_rms", "three_kal", "long"):
    text = sounds / f"{w.split('_')[0]}.txt" if w != "long" else sounds / "two.txt"; heard[f"align {w}"], _ = answer("align", sounds / f"{w}.wav", text, None, "--language=en", "--overwrite")
# The quick way, of a WAV file and of a part of a book that ffmpeg opens. --no-fallback: its own times also where it would rather hear everything.
heard["sparse long"], _ = answer("sparse", sounds / "long.wav", sounds / "long.txt", None, "--no-fallback"); heard["sparse book.m4a"], _ = answer("sparse", sounds / "book.m4a", sounds / "one.txt", None, "--from=0", "--to=15", "--no-fallback")
r, _ = answer("sparse", sounds / "long.wav", sounds / "three.txt", None, "--or-say-why"); check("the quick way turns away another text", isinstance(r, dict) and r.get("refused") and r["timeline"] == [], r)
r, _ = answer("sparse", sounds / "silence.wav", sounds / "one.txt", None, "--or-say-why"); check("and silence", isinstance(r, dict) and r.get("refused") and r["timeline"] == [], r)
# Every other language is heard by Whisper and spelled from its letters, with numbers as they stand. No voice here speaks one, but the way is the same.
heard["align as German"], _ = answer("align", sounds / "three_rms.wav", sounds / "three.txt", None, "--language=de", "--overwrite")
heard["language"], _ = answer("detect-speech-language", sounds / "one_slt.wav", None, "--overwrite")
for w in ("one_slt", "three_rms"): heard[f"whisper {w}"], took = answer("transcribe", sounds / f"{w}.wav", None, "--engine=whisper", "--whisper.model=tiny", "--language=en", "--overwrite")
heard["nobody's file"], _ = answer("transcribe", sounds / "none.wav", None, "--model=parakeet-tdt-110m"); heard["no model"], _ = answer("transcribe", wavs[0], None, "--model=parakeet-9")
heard = json.loads(json.dumps(heard).replace(json.dumps(str(sounds))[1:-1], "SOUNDS").replace("SOUNDS\\\\", "SOUNDS/"))
# Failing alike everywhere is no success. Only these two are meant to be refused.
REFUSED = "nobody's file", "no model"
for k, v in heard.items():
    failed = isinstance(v, dict) and "failed" in v
    if failed != (k in REFUSED): check(f"{k}: {'refused' if k in REFUSED else 'an answer'}", False, v)
if WRITE and bad: print("no answers kept")
elif WRITE: answers.write_text(json.dumps(heard, ensure_ascii=False, indent=1), encoding="utf8"); print(f"{len(heard)} answers kept")
else:
    want = json.loads(answers.read_text(encoding="utf8")); worst = total = moved = right = every = 0
    for k in want:
        a, b = want[k], heard.get(k)
        if k == "language": check("the language is heard as likely", [x["language"] for x in a][:3] == [x["language"] for x in b][:3] and abs(a[0]["probability"] - b[0]["probability"]) < .01, (a[:2], b[:2])); continue
        if isinstance(a, dict) and "failed" in a: check(f"{k}: the same refusal", a == b, (a, b)); continue
        x, y = list(leaves(a)), list(leaves(b)) if not (isinstance(b, dict) and "failed" in b) else b; same = isinstance(y, list) and [w[0] for w in x] == [w[0] for w in y]; off = max((abs(p - q) for v, w in zip(x, y) for p, q in zip(v[1:], w[1:])), default=0) if same else 9
        if ALIKE or k == "hear stereo44.wav" and not same:
            # ffmpeg made 16 kHz of that one, and rounds in its own way on each processor.
            alike = difflib.SequenceMatcher(None, [w[0] for w in x], [w[0] for w in y] if isinstance(y, list) else []).ratio(); right += alike * len(x); every += len(x); check(f"{k}: {alike:.0%} the same words", alike > .9 or len(x) < 3, y); continue
        # A step of the recogniser is 0.08 s. The one ffmpeg made may be two off, for the same reason.
        near = .161 if k == "hear stereo44.wav" else .081
        total += len(x); moved += sum(v != w for v, w in zip(x, y)) if same else len(x); worst = max(worst, off); check(f"{k}: the same {len(x)} words at the same times", same and off <= near, (off, [(v, w) for v, w in zip(x, y) if v != w][:5]) if same else ([w[0] for w in x][:40], y if not isinstance(y, list) else [w[0] for w in y][:40]))
    if ALIKE: check(f"{right / every:.1%} of {every} words are the same", right / every > .97)
    else: print(f"     {moved} of {total} words differ at all, by {worst:.3f} s at most")

# Whoever sets a limit still gets the build that suits the processor: on x64 the other one rounds in its own way.
out = T / "few.json"; p = subprocess.run([*WITH, str(rec), "transcribe", str(sounds / "two_rms.wav"), str(out), "--model=parakeet-tdt-110m"], env={**env, "BLOOD_THREADS": "1"}, timeout=600); few = json.loads(out.read_text(encoding="utf8")) if p.returncode == 0 and out.exists() else []
check("a limit on threads changes nothing that is heard", list(leaves(few)) == list(leaves(heard["hear two_rms.wav"])), len(few))
if sys.platform == "linux" and not WITH:
    # A stand-in for the quick build says whether it was chosen, and with which limit. A processor that cannot run it keeps to the other one.
    has = set(pathlib.Path("/proc/cpuinfo").read_text().split()); able = {"avx2", "bmi1", "bmi2", "f16c", "fma", "movbe", "abm"} <= has or {"asimddp", "asimdrdm", "atomics", "crc32"} <= has
    two = T / "two"; two.mkdir(); shutil.copy(rec, two / "recognizer"); (two / "recognizer-quick").write_text('#!/bin/sh\necho "$BLOOD_THREADS $*"\n'); (two / "recognizer-quick").chmod(0o755)
    said = [subprocess.run([str(two / "recognizer"), "nonsense"], env={**env, **more}, capture_output=True, text=True, timeout=60).stdout.strip() for more in ({"BLOOD_THREADS": "3"}, {})]
    check(f"the quick build is {'chosen' if able else 'left alone'}, with a limit on threads and without", said[0] == "3 nonsense" and re.fullmatch(r"\d+ nonsense", said[1]) if able else said == ["", ""], said)

# As the servers use it: one program for many recordings, that leaves when it has nothing to do.
def serve(idle): return subprocess.Popen([*WITH, str(rec), "serve", "--model=parakeet-tdt-110m", f"--idle={idle}"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8")
def ask(p, line):
    p.stdin.write(line + "\n"); p.stdin.flush()
    for l in p.stdout:
        if l.startswith(MARK): return json.loads(l[len(MARK):])
    return {"gone": p.wait()}
p = serve(3); first = [ask(p, json.dumps({"audio": str(sounds / w), "output": str(T / f"s-{w}.json")})) for w in ("one_slt.wav", "three_slt.wav")]; wrong = ask(p, "{nonsense"), ask(p, json.dumps({"audio": str(sounds / "none.wav"), "output": str(T / "x.json")})); again = ask(p, json.dumps({"audio": str(sounds / "one_slt.wav"), "output": str(T / "again.json")}))
check("it serves one after the other", all(a.get("ok") for a in (*first, again)) and list(leaves(json.loads((T / "again.json").read_text(encoding="utf8")))) == list(leaves(heard["hear one_slt.wav"])), (first, again)); check("and goes on after a wrong request", [w.get("ok") for w in wrong] == [False, False], wrong)
t = time.time(); code = p.wait(30); check(f"and leaves when nobody asks ({time.time() - t:.1f} s)", code == 0 and 2 < time.time() - t < 8, (code, time.time() - t))
own = T / "own"; own.mkdir(); shutil.copy(sounds / "one_slt.wav", own); here = set(os.listdir())
p = serve(60); ask(p, json.dumps({"audio": str(own / "one_slt.wav"), "output": str(own / "o.json")})); check("it leaves the words it heard beside the sound, and nowhere else", len(list(own.iterdir())) == 3 and set(os.listdir()) == here, (os.listdir(own), set(os.listdir()) - here))
ask(p, json.dumps({"audio": str(sounds / "one_slt.wav"), "output": str(T / "last.json")})); p.stdin.close(); t = time.time(); code = p.wait(30); check("and at once when the server closes the line", code == 0 and time.time() - t < 3, (code, time.time() - t))
# Folders on people's computers have spaces and other letters in their names, and books are seldom WAV.
odd = T / "Zoë's books 本"; odd.mkdir(); shutil.copy(sounds / "book.m4a", odd / "Größe.m4a"); shutil.copy(sounds / "one.txt", odd / "tekst ł.txt"); p = run("align", odd / "Größe.m4a", odd / "tekst ł.txt", odd / "ut ø.json", "--language=en")
check("names with spaces and other letters", p.returncode == 0 and (odd / "ut ø.json").exists() and len(list(leaves(json.loads((odd / "ut ø.json").read_text(encoding="utf8"))))) == 60, p.stderr[-600:])
# A server that gives up ends the one process it started. On Windows that one has a second at work, which holds the same line open.
late = T / "late.json"; p = subprocess.Popen([*WITH, str(rec), str(rec), "align", str(sounds / "long.wav"), str(sounds / "two.txt"), str(late), "--language=en"], env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
time.sleep(.7); busy = p.poll() is None; p.kill(); t = time.time(); p.stdout.read(); p.wait(); took = time.time() - t; check("nothing goes on when the server ends it", busy and took < .5 and not late.exists(), (busy, took, late.exists()))
# The servers put the program's own path first, where today's add-on has its script.
r, _ = answer(rec, "plan", None, "--language=nl"); check("a plan for another language needs no model", r == {"model": None, "retryModel": None}, r)
p = run(); check("without a command it says how it is used", p.returncode == 1 and p.stderr.startswith("Usage: recognizer"), p.stderr[:200])
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
