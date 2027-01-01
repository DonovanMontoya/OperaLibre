"""The follow-along tools (`script/follow-along` and `follow`): the same library, plans, labels and stand-ins for the audio tools go
through both, and all they leave is compared by its meaning.
Usage: python3 verify_corpus.py FOLLOW RUST_TESTS SCRATCH_DIR ROUNDS [SEED]
RUST_TESTS is the test program `cargo test --no-run` built of `apps/server`; the originals ask for it through cargo."""
import collections, hashlib, json, math, os, pathlib, random, re, shutil, signal, subprocess, sys, time, zipfile
import mutagen.id3 as id3
follow, tests, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); N = int(sys.argv[4]) if len(sys.argv) > 4 else 6; SEED = int(sys.argv[5]) if len(sys.argv) > 5 else 1; here = pathlib.Path(__file__).resolve().parent; old = here.parent.parent / "script/follow-along"
good = bad = 0; seen = collections.Counter()
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1800], flush=True)
# The library of verify_make.py: books, their narration, and what is wrong with each.
src = (here / "verify_make.py").read_text(); keep, N = N, 10; exec(src[src.index('src = (here / "verify_follow.py")'):src.index('(work / "none").mkdir()')].replace('"tracks", [', '"chapters", [').replace('"plain", [', '"chapters", [').replace("<package><metadata>", "<package xmlns:dc='http://purl.org/dc/elements/1.1/'><metadata>")); N = keep; r = random.Random(SEED)
clock = lambda t, d: (t, t + d)  # And some that are read and timed as they should be, or a check could never pass.
for i in range(12): add(f"tidy {i}", "chapters", r.choice([[S, S, S], [M, M, M], [L, M, L], [L, L]]), wild=r.choice([0, 0, 0, .002]), tidy=True, lang="en")
def tool(name, text): p = work / "bin" / name; p.unlink(missing_ok=True); p.write_text(text); p.chmod(0o755)
tool("cargo", f'#!/bin/sh\nexec "{tests}" "$5" --ignored --nocapture\n')
for n in ("node", "git", "python3"): (work / "bin" / n).symlink_to(shutil.which(n))
env = {"PATH": f"{work / 'bin'}:/usr/bin:/bin", "HOME": str(work), "FAKE_ROOT": str(work), "FAKE_HOME": str(work), "PYTHONDONTWRITEBYTECODE": "1", "OPERALIBRE_SERVER_CONFIG": "/nowhere"}
OLD = {"inventory": ["corpus.py", "inventory"], "plan": ["corpus.py", "plan"], "run": ["corpus.py", "run"], "reference": ["audit.py", "reference"], "compare": ["audit.py", "compare"], "bundle": ["bundle.py", "export"], "relocate": ["bundle.py", "relocate"], "verify": ["verify.py"], "worker": ["worker.py"], "recognize": ["recognition_cache.py"], "audio-faults": ["audio_faults.py"]}
def both(home, command, *args, more={}):
    """Runs a command in the folder of each, and gives what each ended with."""
    out = []
    for side in ("old", "new"):
        d = home / side; d.mkdir(parents=True, exist_ok=True); a = [str(x).replace("HERE", str(d)) for x in args]; o = OLD[command]
        out.append(subprocess.run([*(["python3", str(old / o[0]), *o[1:]] if side == "old" else [follow, command]), *a], cwd=d, env={**env, **more}, capture_output=True, text=True, timeout=900))
    seen[command, out[0].returncode] += 1; return out
def plain(v, d, key=""):
    """What a file says, without what has to differ: the time, where it lies, and what it was made with."""
    if isinstance(v, list):
        rows = [plain(x, d, key) for x in v]
        # A library's books are listed as they get done.
        return sorted(rows, key=lambda b: b["id"]) if key == "books" and rows and ("generation" in rows[0] or "generationError" in rows[0]) else rows
    if key in ("startedAt", "completedAt", "auditSha256", "source") and key: return bool(v)
    # The words for what went wrong are each one's own.
    if key in ("error", "referenceError", "generationError", "auditError", "sourceError"): return True
    # The web app's rule for choosing a sentence is part of the new program, which has its own digest.
    if isinstance(v, dict): return {k: plain(x, d, k) for k, x in v.items() if k != "readerSourceSha256"}
    if isinstance(v, str): return SUMS.get(v, v).replace(str(d), "HERE")
    return float(v) if isinstance(v, int) and not isinstance(v, bool) else v
SUMS = {}
def tree(d, skip=()):
    """Every file below, by its meaning."""
    out = {}
    files = sorted(p for p in d.rglob("*") if p.is_file())
    # Plans and reports differ in what they were made with, so they are known by their names in what quotes their digests.
    for p in files:
        if p.suffix in (".json", ".epub"): SUMS[hashlib.sha256(p.read_bytes()).hexdigest()] = f"digest of {p.relative_to(d)}" if p.suffix == ".json" else "digest of an e-book"
    for p in files:
        n = str(p.relative_to(d))
        if p.suffix == ".log" or any(re.search(s, n) for s in skip): continue
        if p.suffix == ".json":
            try: out[n] = plain(json.loads(p.read_text()), d)
            except ValueError: out[n] = p.read_text()  # What a tool wrote badly is kept as it was.
        elif p.suffix == ".epub" and "library" in n:
            with zipfile.ZipFile(p) as z: out[n] = {i.filename: z.read(i) for i in z.infolist()}
        else: out[n] = p.read_text() if p.suffix in (".md", ".txt") else hashlib.sha256(p.read_bytes()).hexdigest()
    return out
def first_difference(a, b, at=""):
    if type(a) != type(b): return f"{at}: {str(a)[:300]} | {str(b)[:300]}"
    if isinstance(a, dict):
        for k in sorted(set(a) | set(b), key=str):
            if k not in a or k not in b: return f"{at}/{k}: only {'new' if k not in a else 'old'}: {str(a.get(k, b.get(k)))[:300]}"
            if x := first_difference(a[k], b[k], f"{at}/{k}"): return x
    elif isinstance(a, list):
        if len(a) != len(b): return f"{at}: {len(a)} and {len(b)}: {str(a)[:300]} | {str(b)[:300]}"
        for i, (x, y) in enumerate(zip(a, b)):
            if d := first_difference(x, y, f"{at}[{i}]"): return d
    elif a != b: return f"{at}: {str(a)[:300]!r} | {str(b)[:300]!r}"
def same(name, home, ran, skip=()):
    a, b = ran; d = first_difference(tree(home / "old", skip), tree(home / "new", skip)); codes = a.returncode, b.returncode
    check(f"{name}: ended with {codes[0]}", codes[0] == codes[1] and not d, f"codes {codes}\n  {d}\n  old said {a.stdout[-300:]} {a.stderr[-600:]}\n  new said {b.stdout[-300:]} {b.stderr[-600:]}"); return codes[0] == codes[1] and not d

# What a library may hold besides good books.
def shape(p, *parts):
    p.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(p, "w", zipfile.ZIP_DEFLATED) as z:
        for n, t in parts: z.writestr(n, t)
odd = work / "odd"; box = ("META-INF/container.xml", "<container xmlns='urn:oasis:names:tc:opendocument:xmlns:container'><rootfiles><rootfile full-path='o.opf'/></rootfiles></container>"); some_audio = next(lib.rglob("*.mp3"))
def audio(p): p.parent.mkdir(parents=True, exist_ok=True); shutil.copyfile(some_audio, p)
shape(odd / "a/One, two.epub", box, ("o.opf", "<?xml version='1.0' encoding='utf-8'?><package xmlns:dc='x'><metadata><dc:title> Two  words\n</dc:title><dc:title>Second</dc:title><dc:creator>É &amp; Co</dc:creator><dc:creator/><dc:creator>B<i>x</i></dc:creator><dc:language>en</dc:language></metadata><manifest><item media-type='image/png'/><item media-type='text/css'/></manifest><spine><itemref/><itemref/></spine></package>"))
for n in ("ONE two.mp3", "other.M4B", "note.txt"): audio(odd / "a" / n)
shape(odd / "b/Straße.EPUB", box, ("o.opf", "<package/>")); audio(odd / "b/strasse.flac"); audio(odd / "b/x.wav")
shape(odd / "c/two.epub", box, ("o.opf", "<package/>")); audio(odd / "c/1.mp3"); audio(odd / "c/2.mp3"); shape(odd / "d/alone.epub", box, ("o.opf", "<package/>"))
shape(odd / "e/no root.epub", ("META-INF/container.xml", "<container/>")); shape(odd / "f/bad xml.epub", box, ("o.opf", "<package><a></package>")); (odd / "g").mkdir(); (odd / "g/none.epub").write_text("no book"); shape(odd / "h/é.epub", box, ("o.opf", "<package><title/><title>T</title></package>")); (odd / "folder.epub").mkdir(); (odd / ".hidden").mkdir(); shape(odd / ".hidden/x.epub", box, ("o.opf", "<package/>"))
h = work / "odd-list"; same("a library with odd books", h, both(h, "inventory", "--library", odd, "--output", "HERE/deep/er/catalog.json")); same("a list that is there already", h, both(h, "inventory", "--library", odd, "--output", "HERE/deep/er/catalog.json"))
h = work / "nothing"; same("a library without books", h, both(h, "inventory", "--library", work / "books", "--output", "HERE/catalog.json")); same("a plan of no books", h, both(h, "plan", "--catalog", "HERE/catalog.json", "--output", "HERE/plan"))

# Labels as somebody might set them by ear: most of them right, some of them wrong.
def labels(home):
    out = {}
    for m in sorted(home.glob("run/*/scope-*.json")):
        v = json.loads(m.read_text()); f = v["fragments"]; some = []
        for x in r.sample(f, min(len(f), r.randint(0, 30))):
            k = {"kind": "prose", "at": (x["startSeconds"] + x["endSeconds"]) / 2, "href": x["href"], "text": " ".join(x["text"].split()[1:4])}
            if r.random() < .4: k["startSeconds"] = x["startSeconds"] + r.choice([0, .1, -.4, .5]); k |= {"toleranceSeconds": .2} if r.random() < .2 else {}
            if r.random() < .01: k["href"] = "other.xhtml"
            if r.random() < .01: k["text"] = "never written"
            some.append(k)
        for g in v.get("recoveryGaps") or []: some.append({"kind": r.choice(["hold", "hold", "unmatched"]), "at": (g["startSeconds"] + g["endSeconds"]) / 2, "reason": r.choice(["heard", "heard", "heard", ""])})
        if r.random() < .1: some.append({"kind": r.choice(["unmatched", "picture"]), "at": 1e6, "reason": "after the end"})
        if r.random() < .8: out.setdefault(m.parent.name, {})[m.stem[6:]] = some
    return out
cli = work / "bin/echogarden"
for k in range(N):
    h = work / f"round{k}"; ids = []
    same(f"{k} the library", h, both(h, "inventory", "--library", lib, "--output", "HERE/catalog.json"))
    all_books = json.loads((h / "old/catalog.json").read_text())["books"]; ready = [b for b in all_books if b["status"] == "ready"]; some = r.sample(ready if r.random() < .8 else all_books, r.randint(1, 7)); some += [b for b in r.sample(all_books[-12:], 2) if b not in some]; how = ["--seed", f"seed {r.random()}", "--scopes", r.choice([1, 2, 3, 5])] + (["--sample-seconds", r.choice([30, 45.5, 240, 1000])] if k % 3 else ["--max-seconds", r.choice([30, 200, 900, 1800])])
    if not same(f"{k} the plan", h, both(h, "plan", "--catalog", "HERE/catalog.json", "--output", "HERE/plan", "--books", *[b["id"] for b in some], *how)): continue
    good_ones = [b["id"] for b in json.loads((h / "old/plan/plan.json").read_text())["books"] if b["status"] == "planned"]
    chosen = r.sample(good_ones, r.randint(1, len(good_ones))) if good_ones and r.random() < .5 else []; which = ["--books", *chosen] if chosen else []
    same(f"{k} the run", h, both(h, "run", "--plan", "HERE/plan/plan.json", "--output", "HERE/run", "--cli", cli, *which))
    (h / "labels.json").write_text(json.dumps(labels(h / "old"), ensure_ascii=False)); same(f"{k} the run with labels", h, both(h, "run", "--plan", "HERE/plan/plan.json", "--output", "HERE/run2", "--cli", cli, "--labels", h / "labels.json"))
    for x in ("run", "run2"):
        for b in json.loads((h / "old" / x / "report.json").read_text())["books"] if (h / "old" / x / "report.json").exists() else []: seen["book", b["status"]] += 1; seen.update(("fault", re.sub(r"\d+", "N", e)) for c in b.get("scopes", []) for e in c["structuralErrors"]); seen.update(("labels", c["quality"]["status"]) for c in b.get("scopes", []))
    same(f"{k} the reference", h, both(h, "reference", "--plan", "HERE/plan/plan.json", "--output", "HERE/ref", "--cli", cli, *which)); same(f"{k} against the reference", h, both(h, "compare", "--plan", "HERE/plan/plan.json", "--reference", "HERE/ref", "--run", "HERE/run", "--output", "HERE/audit.json"))
    for x in ("old", "new"):
        if (h / x / "audit.json").exists(): seen.update(("result", b["status"]) for b in json.loads((h / x / "audit.json").read_text())["books"]); seen.update(("stretch", s["status"]) for b in json.loads((h / x / "audit.json").read_text())["books"] for s in b["scopes"])
    same(f"{k} the bundle", h, both(h, "bundle", "--plan", "HERE/plan/plan.json", "--output", "HERE/bundle"))
    if (h / "old/bundle/plan.json").exists() and (h / "new/bundle/plan.json").exists():
        for x in ("old", "new"): (h / x / "bundle").rename(h / x / "moved")
        if k % 5 == 4: [next((h / x / "moved").rglob("*.flac")).write_text("changed") for x in ("old", "new")]
        if same(f"{k} the moved bundle", h, both(h, "relocate", "--plan", "HERE/moved/plan.json", "--output", "HERE/moved/here.json")): same(f"{k} a run from the bundle", h, both(h, "run", "--plan", "HERE/moved/here.json", "--output", "HERE/run3", "--cli", cli)); same(f"{k} a reference from the bundle", h, both(h, "reference", "--plan", "HERE/moved/here.json", "--output", "HERE/ref3", "--cli", cli))
    again = ["--reference", "HERE/ref"] if r.random() < .4 else []; same(f"{k} the whole library", h, both(h, "verify", "--plan", "HERE/plan/plan.json", "--output", "HERE/all", "--cli", cli, "--workers", r.randint(1, 4), *again))
    for x in ("old", "new"): shutil.rmtree(h / x)

# What was heard before, kept by its input.
h = work / "heard"; made = [work / "sound a.wav", work / "sound b.wav"]; [p.write_bytes(os.urandom(500)) for p in made]; (work / "runtime.json").write_text("one"); (work / "runtime2.json").write_text("two")
hears = work / "hears"; hears.write_text('#!/bin/sh\necho "heard $*"; echo "problem" >&2\n[ "$1" = fail ] && exit 9\ncase "$*" in *Failing*) exit 7 ;; *Broken*) echo "{" > "$3"; exit 0 ;; esac\necho x >> calls; printf \'{"é😀": %s, "to": "%s"}\' "$(wc -l < calls)" "${4##*/}" > "$3"\n'); hears.chmod(0o755)
for k in range(60):
    options = r.choice([[], ["--engine=whisper", "--whisper.model=small.en"], ["--engine=whisper", "--language=en", "--overwrite"], ["--whisper.model=é\"\\\n😀"], ["--device=cpu"], ["--whisper.model=Failing"], ["--whisper.model=Broken"]]); command = r.choice([["transcribe", r.choice(made), "HERE/out.json", *options]] * 8 + [["fail"], ["align", made[0], "HERE/x", "HERE/y.json"], ["transcribe", made[0]]])
    how = r.choice([["--mode", "replay"], ["--mode", "record"], []]); ran = both(h, "recognize", "--cli", hears, "--identity", r.choice([work / "runtime.json"] * 5 + [work / "runtime2.json"]), "--cache", "HERE/kept", *how, "--", *command)
    if k % 15 == 14:
        for x in ("old", "new"):
            for p in sorted((h / x / "kept").iterdir())[:2]: v = json.loads(p.read_text()); v["result"] += " "; p.write_text(json.dumps(v))
    if not same(f"kept answers {k}", h, ran) and ran[0].stdout.replace("/old/", "/new/") != ran[1].stdout: check(f"kept answers {k}: said alike", False, [x.stdout for x in ran])
check("a kept answer is nobody else's to read", all(p.stat().st_mode & 0o077 == 0 for p in (h / "new").rglob("kept*")))

# The weekly check, of the source it is given and of what was merged since.
home = work / "weekly"; repo = work / "repo"; repo.mkdir(); top = here.parent.parent
git = lambda *a: subprocess.run(["git", "-C", repo, "-c", "user.name=A", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false", *a], check=True, capture_output=True, text=True).stdout.strip()
for f in subprocess.run(["git", "-C", top, "ls-files", "script/follow-along", "apps/server/Cargo.*", "apps/server/crates", "apps/server/src/main.rs", "addons/readalong-sync/package*.json", "addons/readalong-sync/patch-runtime.mjs", "apps/web/src/*.ts"], capture_output=True, text=True, check=True).stdout.split(): (repo / f).parent.mkdir(parents=True, exist_ok=True); shutil.copyfile(top / f, repo / f)
git("init", "-q", "-b", "main"); git("add", "-A"); git("commit", "-qm", "one"); one = git("rev-parse", "HEAD"); (repo / "new").write_text("x"); git("add", "-A"); git("commit", "-qm", "two"); two = git("rev-parse", "HEAD"); git("checkout", "-qb", "other", one); (repo / "aside").write_text("x"); git("add", "-A"); git("commit", "-qm", "three"); three = git("rev-parse", "HEAD"); git("checkout", "-q", "main")
tool("npm", f'#!/bin/sh\necho "$@" >> "{work}/npm-asked"\n[ ! -e "{work}/npm-fails" ] || exit 4\n[ "$1" = ci ] || exit 0\nmkdir -p "$3/node_modules/.bin"; ln -sf "{cli}" "$3/node_modules/.bin/echogarden"\n')
list_file = work / "tidy.json"; both(home / "plan", "inventory", "--library", lib, "--output", "HERE/catalog.json"); tidy = [b["id"] for b in json.loads((home / "plan/old/catalog.json").read_text())["books"][-12:]]
both(home / "plan", "plan", "--catalog", "HERE/catalog.json", "--output", "HERE/plan", "--books", *tidy[:3], "--scopes", 1); both(home / "plan", "plan", "--catalog", "HERE/catalog.json", "--output", "HERE/plan2", "--books", *tidy[3:5], "--scopes", 2, "--sample-seconds", 60)
for x in ("old", "new"):
    for n in ("plan", "plan2"): SUMS.update({hashlib.sha256(p.read_bytes()).hexdigest(): f"digest of {p.relative_to(home / 'plan' / x)}" for p in (home / "plan" / x / n).rglob("*.json")})
def week(name, change=lambda c: None, before=lambda d: None, skip=()):
    d = home / name.replace(" ", "-")
    for x in ("old", "new"):
        c = {"source": str(top), "cli": str(cli), "plan": str(home / "plan" / x / "plan/plan.json"), "workers": 2, "ffmpeg": str(work / "bin/ffmpeg"), "node": str(work / "bin/node")}; change(c); (d / x).mkdir(parents=True); (d / x / "settings.json").write_text(json.dumps(c).replace("SIDE", x)); before(d / x)
    ran = both(d, "worker", "--config", "HERE/settings.json"); names = []
    for x in ("old", "new"):
        for p in (d / x).glob("scheduled/*"): names.append((x, p.name)); p.rename(p.parent / "DATE")
        for p in (d / x).rglob("*.json"): p.write_text(re.sub(r"\d{8}T\d{6}\.\d{6}Z", "DATE", p.read_text()).replace(f"{home}/plan/{x}/", "PLAN/"))
    same(f"weekly: {name}", d, ran, (r"^settings\.json$", r"^source-cache\.git", r"^sources/", *skip)); return d
follow_plan = lambda c: c.update(additionalSuites=[{"name": "stretches", "plan": str(home / "plan/SIDE/plan2/plan.json")}])
week("the source it is given"); week("two lists", follow_plan); week("a name twice", lambda c: c.update(additionalSuites=[{"name": "library", "plan": "x"}])); week("a name that leads elsewhere", lambda c: c.update(additionalSuites=[{"name": "../x", "plan": "x"}]))
track = lambda least, **o: lambda c: c.update(sourceTracking={"repository": str(repo), "minimumRevision": least, **o})
d = week("what was merged", track(one)); laid = [{str(p.relative_to(d / x / "sources" / two)): p.read_bytes() for p in (d / x / "sources" / two).rglob("*") if p.is_file() and "node_modules" not in str(p)} for x in ("old", "new")]; check("weekly: the merged source is laid out alike", laid[0] == laid[1] and "new" in laid[0], [len(l) for l in laid])
week("not merged yet", track(three)); week("a revision nobody knows", track("0" * 40)); week("another branch", track(three, ref="other")); week("a short revision", track(one[:12])); week("a branch that is an option", track(one, ref="--upload-pack=x")); week("a branch that is not there", track(one, ref="gone")); (work / "npm-fails").touch(); week("npm fails", track(one)); (work / "npm-fails").unlink()
import fcntl
held = []
def hold(x): f = open(x / "library-worker.lock", "a"); fcntl.flock(f, fcntl.LOCK_EX); held.append(f)
week("one that is still at work", before=hold); held.clear()
builds = work / "bin/blood"; builds.write_text(f'#!/bin/sh\n[ "$1 $2" = "build follow.main" ] || exit 5\ncp "{follow}" "$5"\n'); builds.chmod(0o755); (repo / "apps/server-blood").mkdir(parents=True); (repo / "apps/server-blood/x").write_text("x"); git("add", "-A"); git("commit", "-qm", "four")
d = home / "built"; (d / "new").mkdir(parents=True); (d / "new/settings.json").write_text(json.dumps({"source": str(top), "cli": str(cli), "plan": str(home / "plan/new/plan/plan.json"), "ffmpeg": str(work / "bin/ffmpeg"), "blood": str(builds), "sourceTracking": {"repository": str(repo), "minimumRevision": one}}))
ran = subprocess.run([follow, "worker", "--config", d / "new/settings.json"], env=env, capture_output=True, text=True); v = json.loads((d / "new/latest-scheduled.json").read_text()); check("weekly: the merged program is built and used", v["sourceSelection"].get("mode") == "tracked" and v["suites"][0]["exitCode"] == ran.returncode and list(d.glob("new/sources/*/follow")), (ran, v))

# Speech made here: the voice is a stand-in too, and what it "says" is known.
real = shutil.which("ffmpeg"); tool("voice", f"#!{sys.executable}\nimport array, math, sys, wave\nw = wave.open(sys.argv[6], 'wb'); w.setparams((1, 2, 8000, 0, 'NONE', '')); n = len(sys.argv[7]) * 480 + 7; w.writeframes(array.array('h', (int(9000 * math.sin(i * i / 9e5)) for i in range(n))).tobytes()); w.close()\n")
tool("ffmpeg2", f'#!/bin/sh\nfor a; do last=$a; done\ncase "$last" in *.m4b) exec {real} "$@" ;; esac\nexec "{work}/bin/ffmpeg" "$@"\n')
h = work / "speech"; ran = both(h, "audio-faults", "--output", "HERE/made", "--tts", work / "bin/voice", "--ffmpeg", work / "bin/ffmpeg2"); same("made speech", h, ran, (r"^made/library/.*/source\.wav$",)); same("made speech over an older one", h, both(h, "audio-faults", "--output", "HERE/made", "--tts", work / "bin/voice", "--ffmpeg", work / "bin/ffmpeg2"))
truth = json.loads((h / "old/made/labels.json").read_text()); texts = {}
for b in json.loads((h / "old/made/catalog.json").read_text())["books"]:
    kind = pathlib.Path(b["epub"]).parent.name; heard = []
    for k in truth[b["id"]]["0"] + truth[b["id"]]["1"]:
        if k["kind"] != "prose": continue
        w = k["text"].split(); each = 2 * (k["at"] - k["startSeconds"]) / len(w); heard += [[bare(x), k["startSeconds"] + i * each, k["startSeconds"] + (i + 1) * each - .01] for i, x in enumerate(w)]
    (work / "books" / f"{kind}.json").write_text(json.dumps({"speech": {f"{kind}/book.m4b": heard}, "tidy": True}))
h = work / "speech2"; ran = both(h, "audio-faults", "--output", "HERE/made", "--tts", work / "bin/voice", "--ffmpeg", work / "bin/ffmpeg2", "--cli", cli); same("made speech, timed", h, ran); print("     made speech:", ran[1].stdout.split("\n"))
# Ctrl-C ends what runs as well, and the book it was at stays in the report.
h = work / "stopped"; slow = work / "bin/slow"; slow.write_text(f'#!/bin/sh\ntouch "{h}/began"\nexec sleep 61.25\n'); slow.chmod(0o755); h.mkdir()
p = subprocess.Popen([follow, "run", "--plan", str(home / "plan/new/plan/plan.json"), "--output", str(h / "run"), "--cli", str(slow)], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True); began = time.time()
while not (h / "began").exists() and time.time() - began < 30: time.sleep(.02)
p.send_signal(signal.SIGINT); began = time.time(); p.wait(20); took = time.time() - began; time.sleep(.2); left = subprocess.run(["pgrep", "-f", "^sleep 61.25$"], capture_output=True, text=True).stdout.split()
check("Ctrl-C ends it and what it started", p.returncode == 130 and took < 3 and not left and json.loads((h / "run/report.json").read_text())["books"][0]["status"] == "running", (p.returncode, took, left))
# What nobody should ask for.
h = work / "wrong"; (h / "x").mkdir(parents=True); (h / "catalog.json").write_text('{"books": []}')
for a in (["plan", "--catalog", h / "catalog.json", "--output", "HERE/p", "--scopes", 0], ["plan", "--catalog", h / "catalog.json", "--output", "HERE/p", "--max-seconds", 29], ["plan", "--catalog", h / "catalog.json", "--output", "HERE/p", "--sample-seconds", "nan"], ["plan", "--catalog", h / "catalog.json"], ["plan", "--catalog", h / "catalog.json", "--output", "HERE/p", "--colour", "red"], ["verify", "--plan", "x", "--output", "HERE/v", "--cli", "x", "--workers", 5], ["run", "--plan", "HERE/none", "--output", "HERE/r", "--cli", "x"]):
    ran = both(h, *a); check(f"refused: {' '.join(map(str, a[:1] + a[-2:]))}", all(x.returncode for x in ran) and not first_difference(tree(h / "old"), tree(h / "new")), ran)
print(dict(seen)); print(f"{good} good, {bad} bad"); sys.exit(bad > 0)
