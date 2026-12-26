#!/usr/bin/env python3
"""verify_site.py TOOLS [CASES=300] [SEED=1]   compares `tools site` with the website's own scripts.

Needs Node, Python and ffmpeg. curl is a stand-in, so nothing is fetched."""
import hashlib, http.client, json, math, os, pathlib, random, re, shutil, signal, socket, subprocess, sys, tempfile, time

TOOLS = str(pathlib.Path(sys.argv[1]).resolve()); CASES = int(sys.argv[2]) if len(sys.argv) > 2 else 300; SEED = int(sys.argv[3]) if len(sys.argv) > 3 else 1
SITE = pathlib.Path(__file__).resolve().parents[1] / "com-operalibre-site"; work = pathlib.Path(tempfile.mkdtemp(prefix="opl-site-")); bad = 0; os.umask(0o022)


def note(name, good, more=""):
    global bad; bad += not good; print(f"{'ok  ' if good else 'FAIL'} {name}{': ' + str(more)[:1500] if more != '' else ''}", flush=True)


# What others may do with a file is up to the umask, and not to these tools.
def tree(folder): return {str(p.relative_to(folder)): (oct(p.stat().st_mode & 0o170700), hashlib.sha256(p.read_bytes()).hexdigest() if p.is_file() else "") for p in sorted(folder.rglob("*"))}
def run(*cmd, cwd, **env): return subprocess.run([str(c) for c in cmd], cwd=cwd, env={**os.environ, **env}, capture_output=True, text=True, timeout=300)


def build():
    # The website's own test, with a build script that asks Blood.
    own = work / "own"; shutil.copytree(SITE, own, ignore=shutil.ignore_patterns("node_modules", "dist"))
    (own / "scripts/build.mjs").write_text(f'import {{ execFileSync }} from "node:child_process"; execFileSync({json.dumps(TOOLS)}, ["site", "build"], {{ stdio: "inherit" }});\n')
    done = run("node", "--test", "tests/build.test.mjs", cwd=own); note("the website's own test of the build", done.returncode == 0 and "# pass 1" in done.stdout or "pass 1" in done.stdout and done.returncode == 0, "" if done.returncode == 0 else done.stdout[-1500:])
    for t in "ab": shutil.copytree(SITE, work / t, ignore=shutil.ignore_patterns("node_modules", "dist"))
    a, b = run("node", "scripts/build.mjs", cwd=work / "a"), run(TOOLS, "site", "build", cwd=work / "b")
    one, two = tree(work / "a/dist"), tree(work / "b/dist"); note("the website is built alike", (a.returncode, a.stdout) == (b.returncode, b.stdout) and one == two, f"{len(one)} files and folders" if one == two else [k for k in {*one, *two} if one.get(k) != two.get(k)])
    (work / "b/public/app.js").unlink(); gone = run(TOOLS, "site", "build", cwd=work / "b"); note("with a file missing the last build stays", gone.returncode == 1 and "app.js" in gone.stderr and tree(work / "b/dist") == two)


def free():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]


def serve(rng):
    folder = work / "served"; (folder / "deep/er").mkdir(parents=True); (folder / "empty").mkdir(); (work / "served-next").mkdir(); (work / "served-next/secret.txt").write_text("not yours")
    names = ["index.html", "deep/index.html", "deep/er/a b.txt", "é.md", "none", "x.css", "x.js", "x.json", "x.mp3", "x.epub", "x.jpg", "x.png", "x.webp", "x.svg", "x.ttf", "x.webmanifest", "x.JS", ".hidden", "a.b.html", "big.bin", "zero.txt", "50%.txt"]
    for n in names: (folder / n).write_bytes(rng.randbytes({"big.bin": 3_000_000, "zero.txt": 0}.get(n, rng.randrange(1, 300))))
    ports = free(), free(); both = [subprocess.Popen(c, cwd=work, env={**os.environ, "PORT": str(p)}, stdout=subprocess.PIPE, text=True) for c, p in ((["node", str(SITE / "scripts/serve.mjs"), "served"], ports[0]), ([TOOLS, "site", "serve", "served"], ports[1]))]
    try:
        said = [p.stdout.readline() for p in both]; note("both say where they are", [re.sub(r"\d+", "#", s) for s in said] == ["OperaLibre website: http://localhost:# (PID #)\n"] * 2 and all(str(p.pid) in s for p, s in zip(both, said)), said)
        def ask(port, method, target, head):
            c = http.client.HTTPConnection("127.0.0.1", port, timeout=20); c.putrequest(method, target, skip_host=True, skip_accept_encoding=True); c.putheader("Host", "localhost")
            for k, v in head.items(): c.putheader(k, v)
            c.endheaders(); r = c.getresponse(); d = r.read(); c.close()
            return r.status, {k.lower(): v for k, v in r.getheaders() if k.lower() in ("content-type", "content-range", "accept-ranges", "cache-control", "x-content-type-options") + (("content-length",) if r.status < 300 else ()) and (r.status, k.lower()) != (403, "content-type")}, d
        quoted = lambda n: "".join(c if c.isascii() and (c.isalnum() or c in "/.-_~") else "".join(f"%{b:02x}" for b in c.encode()) for c in n)
        same, seen, wrong = 0, set(), []
        for i in range(CASES * 4):
            name = quoted(rng.choice(names + ["", "deep", "deep/", "deep/er", "empty", "nothing", "deep/nothing.txt"])); r = rng.random()
            if r < .25: name = rng.choice(["../", "%2e%2e/", "..%2f", "%2E./", "./", "deep/../", "deep/..%2f..%2f", "%2e/", "..\\", "..%5c", "deep/er/../../", "..%2fserved/", "..%2fserved-next/secret.txt?", "..%2fserved-next%2f"]) + name
            elif r < .35: name += rng.choice(["?a=b", "#x", "?x=/../..", "/", "%00", "%", "%zz", "%ff", "%c3", "/.", "/..", "//", "?%zz"])
            name = name.lstrip("/")   # Node takes what follows two slashes for the name of a computer.
            size = rng.choice([0, 1, 5, 100, 299, 300, 2_999_999, 3_000_000, 9007199254740993, 10**25]); other = rng.choice([0, 1, 50, 299, 5_000_000, 10**25])
            head = {"Range": rng.choice([f"bytes={size}-{other}", f"bytes={size}-", f"bytes=-{size}", "bytes=-", "bytes=0-0", "bytes=0-1,3-4", "bytes=a-b", "items=0-1", "bytes= 0-1", "bytes=1-0", "", "bytes=+1-2"])} if rng.random() < .5 else {}
            q = rng.choice(["GET"] * 5 + ["HEAD", "HEAD", "DELETE"]), "/" + name, head
            x, y = ask(ports[0], *q), ask(ports[1], *q); seen.add((x[0], x[1].get("content-type"), q[0])); same += x == y
            if x != y: wrong.append((q, (x[0], x[1], x[2][:60]), (y[0], y[1], y[2][:60])))
        note("answers", same == CASES * 4, f"{same} of {CASES * 4} the same, {len(seen)} kinds" if not wrong else wrong[:3])
        # What a player does: many small parts, several at once.
        t = time.time(); [ask(ports[0], "GET", "/big.bin", {"Range": f"bytes={k * 1000}-{k * 1000 + 999}"}) for k in range(400)]; u = time.time(); [ask(ports[1], "GET", "/big.bin", {"Range": f"bytes={k * 1000}-{k * 1000 + 999}"}) for k in range(400)]; v = time.time()
        rss = [int(re.search(r"VmHWM:\s+(\d+)", pathlib.Path(f"/proc/{p.pid}/status").read_text())[1]) / 1024 for p in both]; print(f"     a small part of 3 MB: Node {(u - t) * 2.5:.2f} ms, Blood {(v - u) * 2.5:.2f} ms; at most {rss[0]:.0f} MB and {rss[1]:.0f} MB of memory")
    finally: [p.terminate() for p in both]; [p.wait() for p in both]
    taken = socket.socket(); taken.bind(("127.0.0.1", 0)); taken.listen(); r = run(TOOLS, "site", "serve", "served", cwd=work, PORT=str(taken.getsockname()[1])); note("a port that is taken", r.returncode == 1 and "cannot be used" in r.stderr, r.stderr.strip()); taken.close()


def maps(rng):
    here = work / "map"; here.mkdir(); same, wrong, kinds = 0, [], {}
    words = ["Alice", "rabbit", "“Oh", "dear!”", "naïve", "🎧", "a", "so—", 'she"', "\\", "tea\u00a0time", "e\u0301", "\u2028", "\x7f", "\t"]
    for i in range(CASES):
        text, sentences, at, clock = rng.choice(["", " ", "🎧 \n"]), [], 0, rng.choice([0, 0.0, .5])
        for _ in range(rng.randrange(1, 7)):
            many = [rng.choice(words) for _ in range(rng.randrange(1, 6))]; line = " ".join(many); start = len(text.encode("utf-16-le")) // 2; inner = []; place = start; began = clock
            for w in many:
                n = len(w.encode("utf-16-le")) // 2; clock += rng.choice([rng.random(), rng.randrange(1, 40) / 16, rng.randrange(1, 9), .0005, rng.randrange(16000) / 16000, 1e-5]); end = clock
                inner.append({"type": rng.choice(["word"] * 9 + ["phone"]), "text": w, "startTime": began if w is many[0] else round(clock - rng.random() / 9, rng.choice([2, 4, 9])), "endTime": end, "startOffsetUtf16": place + (off := rng.choice([0] * 20 + [-min(place, 3), 40, -min(place, 200)])), "endOffsetUtf16": place + n + off}); place += n + 1
            sentences.append({"type": "sentence", "text": rng.choice(["", " ", "\n", "\u00a0"]) + line + rng.choice(["", " ", "\u3000"]), "startTime": began, "endTime": clock if rng.random() < .98 else began, "timeline": inner})
            text += line + rng.choice([" ", "\n\n", " Something else. "])
        if rng.random() < .1: del rng.choice(sentences)[rng.choice(["text", "startTime", "endTime", "timeline"])]
        if rng.random() < .1: text = text[:rng.randrange(len(text) + 1)]
        timeline = rng.choice([sentences, [{"type": "paragraph", "timeline": sentences}], [{"type": "segment", "timeline": [{"type": "x", "timeline": sentences[:1]}, {"type": "none"}]}, *sentences[1:]]])
        (here / "t.json").write_text(json.dumps(timeline, ensure_ascii=rng.random() < .5)); (here / "t.txt").write_bytes(text.encode()); until = rng.choice([[], [], ["--until", rng.choice(["3", "10.5", "0", "1e2"])]])
        got = []
        for name, cmd in (("a", ["python3", SITE / "demo-source/create-map.py"]), ("b", [TOOLS, "site", "map"])):
            out = here / name; out.unlink(missing_ok=True); r = run(*cmd, "--timeline", "t.json", "--text", "t.txt", "--output", name, *until, cwd=here); made = out.read_text() if out.exists() else ""
            got.append((r.returncode != 0, r.stdout, re.sub(r'"generatedAt":"[^"]+"', '"generatedAt":""', made)))
        a, b = got; same += a == b; kinds[a[0]] = kinds.get(a[0], 0) + 1
        if a != b: k = next((n for n in range(min(len(a[2]), len(b[2]))) if a[2][n] != b[2][n]), 0); wrong.append((a[:2], b[:2], r.stderr[-200:], a[2][max(0, k - 60):k + 60], b[2][max(0, k - 60):k + 60]))
    note("sentence maps", same == CASES, f"{same} of {CASES} the same, {kinds.get(True, 0)} of them refused" if not wrong else (len(wrong), wrong[:3]))
    alice = json.loads((SITE / "public/product-demo/demo/alice/alice.sync.json").read_text()); (here / "t.txt").write_text(" ".join(f["text"] for f in alice["fragments"]))


def library():
    fakes = work / "fakes"; fakes.mkdir(); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=2", "-metadata", "title=old", "-b:a", "64k", str(work / "some.mp3")], check=True)
    (fakes / "curl").write_text(f'#!/bin/sh\necho "$@" >> "$ASKED"\nwhile [ "$1" != -o ]; do shift; done\n[ -z "$CUT" ] || {{ echo half > "$2"; exit 18; }}\ncp {work / "some.mp3"} "$2"\n'); (fakes / "curl").chmod(0o755); path = f"{fakes}:{os.environ['PATH']}"
    a = run("sh", SITE / "demo-source/screenshot-library.sh", work / "one", cwd=work, PATH=path, ASKED=str(work / "asked1"), CUT=""); cut = run(TOOLS, "site", "library", work / "two", cwd=SITE, PATH=path, ASKED=str(work / "asked0"), CUT="1"); half = list((work / "two/.downloads").glob("*.mp3")); b = run(TOOLS, "site", "library", work / "two", cwd=SITE, PATH=path, ASKED=str(work / "asked2"), CUT="")
    note("a download that was cut off is no download", cut.returncode == 1 and "18" not in cut.stdout and half == [], cut.stderr.strip()[-60:])
    one, two = tree(work / "one"), tree(work / "two"); note("the library for the screenshots", a.returncode == b.returncode == 0 and one == two and a.stdout.replace("one", "two") == b.stdout, f"{len(one)} files and folders" if one == two else (a.stderr, b.stderr, [k for k in {*one, *two} if one.get(k) != two.get(k)][:9]))
    urls = [re.findall(r"https://\S+", (work / f"asked{n}").read_text()) for n in (1, 2)]; note("the same addresses", urls[0] == urls[1] and len(urls[0]) == 12, len(urls[0]))
    again = run(TOOLS, "site", "library", work / "two", cwd=SITE, PATH=path, ASKED=str(work / "asked3"), CUT=""); note("nothing is fetched twice", again.returncode == 0 and not (work / "asked3").exists())


build(); serve(random.Random(f"{SEED} serve")); maps(random.Random(f"{SEED} maps")); library()
if not bad: shutil.rmtree(work)
print(f"{bad} failed, files in {work}" if bad else "all the same"); sys.exit(bool(bad))
