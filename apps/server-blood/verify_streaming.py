"""The streaming benchmark (`script/performance/streaming` and `streaming`): both make the audio, serve it, take the same results,
sum them up and build the app with stand-ins for Xcode's programs. The packets and the smaller index are held against the Rust ones when rustc is there.
Usage: python3 verify_streaming.py STREAMING SCRATCH_DIR [SEED]"""
import base64, gzip, hashlib, http.client, json, os, pathlib, plistlib, random, re, shutil, signal, subprocess, sys, threading, time, urllib.parse
tool, work = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(); work.mkdir(parents=True); r = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1); here = pathlib.Path(__file__).resolve().parent; top = here.parent.parent; old = top / "script/performance/streaming"
# The original's compact transport has not compiled since the server's own errors and limits moved into `compact_audio.rs`, so it gets the last file that stood alone.
rust, last = shutil.which("rustc"), subprocess.run(["git", "show", "6d9bdefd:apps/server/src/compact_audio.rs"], cwd=top, capture_output=True)
alone = work / "original"; shutil.copytree(old, alone / "script/performance/streaming"); (alone / "apps/server/src").mkdir(parents=True); (alone / "apps/server/src/compact_audio.rs").write_bytes(last.stdout); shutil.copytree(top / "apps/server/crates/audio", alone / "apps/server/crates/audio")
good = bad = 0
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1800], flush=True)
def run(*a, **k): return subprocess.run([str(x) for x in a], capture_output=True, text=True, **k)
SIDES = {"old": lambda c, *a: (["python3", "-B", str((alone if c == "prepare" else old) / ("script/performance/streaming/" if c == "prepare" else "") / "fixture.py"), c] if c in ("prepare", "build") else ["node", str(old / {"serve": "server.mjs", "report": "report.mjs"}[c])]) + [str(x) for x in a], "new": lambda c, *a: [tool, c, *[str(x) for x in a]]}
DIFFERS = {"compactorSHA256", "baselineCompactorSHA256"}
def files(d): return {str(p.relative_to(d)): hashlib.sha256(p.read_bytes().replace(b".0,\n", b",\n") if p.suffix == ".m3u8" else p.read_bytes()).hexdigest() for p in d.rglob("*") if p.is_file() and not re.search(r"\.rs$|^(packet|compact|baseline)$|fixture\.json|server\.json|results\.json", str(p.relative_to(d)))}
def made(name, *a):
    d = work / name; d.mkdir(); out = [run(*SIDES[s]("prepare", d / s, *a), cwd=top) for s in SIDES]
    if out[0].returncode or out[1].returncode: check(f"{name}: both end alike", bool(out[0].returncode) == bool(out[1].returncode), out); return None
    a, b = files(d / "old"), files(d / "new"); check(f"{name}: the same files", a == b, {k: (a.get(k, "")[:9], b.get(k, "")[:9]) for k in set(a) | set(b) if a.get(k) != b.get(k)})
    a, b = (json.loads((d / s / "fixture.json").read_text()) for s in SIDES); check(f"{name}: the same settings", {k: v for k, v in a.items() if k not in DIFFERS} == {k: v for k, v in b.items() if k not in DIFFERS} and [bool(a[k]) for k in DIFFERS] == [bool(b[k]) for k in DIFFERS], (a, b)); return d
class Served:
    def __init__(s, side, d):
        s.log = open(d / f"{side}.log", "w"); s.d = d / side; (s.d / "results.json").unlink(missing_ok=True); (s.d / "server.json").unlink(missing_ok=True); s.p = subprocess.Popen(SIDES[side]("serve", s.d), stdout=s.log, stderr=s.log)
        for _ in range(200):
            if (s.d / "server.json").exists() and (s.d / "server.json").read_text().endswith("}" if side == "old" else "}\n"): break
            time.sleep(.05)
        u = urllib.parse.urlparse(json.loads((s.d / "server.json").read_text())["base"]); s.port, s.path = u.port, u.path + "/"; s.side = side
    def ask(s, path, method="GET", headers={}, body=None, whole=False):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); began = time.time(); c.request(method, path if whole else s.path + path, body, headers); x = c.getresponse(); d = x.read(); took = time.time() - began; c.close(); h = {k.lower(): v for k, v in x.getheaders()}
        if h.get("content-encoding") == "gzip": d = gzip.decompress(d); h.pop("content-length", None)
        return x.status, {k: h.get(k) for k in ("content-type", "content-range", "accept-ranges", "cache-control", "content-encoding", "content-length")}, d, took
    def stop(s): s.p.send_signal(signal.SIGINT); s.p.wait(10)
def same_lengths(a, b):
    """Another deflate packs a little differently: lengths within 3 % count as the same, and the sums with them."""
    far = []
    for x, y in zip(a, b):
        for p, q in zip((x["network"] or {}).get("requests", []), (y["network"] or {}).get("requests", [])):
            if p["length"] != q["length"] and re.match("bootstrap|.*packet-stream", p["relative"]):
                if abs(p["length"] - q["length"]) > .03 * p["length"] + 20: far.append((p, q))
                y["network"]["bytes"] += p["length"] - q["length"]; q["length"] = p["length"]
    return far
def compare(name, d, pace=True):
    a, b = Served("old", d), Served("new", d); config = json.loads((d / "old/fixture.json").read_text()); kind = config["candidate"]; packets = "api/books/fixture/tracks/fixture/packet-stream"
    differ = []; slow = []; served = [0]
    def both(path, **k):
        x, y = a.ask(path, **k), b.ask(path, **k); plain = lambda v: (v[0], v[1] if v[0] in (200, 206) and not path.startswith("result") else None, v[2])
        if plain(x) != plain(y): differ.append((path, k, x[0], y[0], x[1], y[1], x[2][:80], y[2][:80]))
        served[0] += x[0] in (200, 206)
        if pace and abs(x[3] - y[3]) > .15 + .1 * x[3]: slow.append((path, round(x[3], 3), round(y[3], 3)))
        return x
    mid = config["positions"][1]; size = (d / "old/flat.m4a").stat().st_size
    for n in range(60):
        run_ = f"run/{r.choice([40, 40, 40, 4])}/{r.choice(['s0', 's2', 's4', 's6'])}/"; from_ = r.randrange(size); to = from_ + r.randrange(60000)
        what = r.choice(["flat.m4a"] * 4 + ["compact.m4a", "hls/init.mp4", "hls/book0.m4s", "hls/book3.m4s", "hls/book99999.m4s", "hls/book.m3u8", "fixture.json", "../fixture.json", "bootstrap-0.json", f"bootstrap-{mid}.json", "bootstrap-7.json", "bootstrap-x.json", "api/books/fixture/tracks/fixture/stream", "api/books/fixture/tracks/fixture/stream?compact=1", f"{packets}?op=bootstrap", f"{packets}?op=range&offset={from_}&count={r.randrange(1, 65537)}&revision=fixture-v1", f"{packets}?op=range&offset={from_}&count=65537&revision=fixture-v1", f"{packets}?op=range&offset=5&count=9&revision=old", f"{packets}?op=other", f"{packets}?op=range&offset=x&count=1&revision=fixture-v1"])
        rng = r.choice([f"bytes={from_}-{to}"] * 5 + [f"bytes={size - 9}-", "bytes=-5", "bytes=x", f"bytes={size}-", "bytes=5-2", "items=1-2"]) if "json" not in what and "packet" not in what else None
        if rng is None and what.startswith(("flat", "api/books/fixture/tracks/fixture/stream", "compact")): rng = f"bytes=0-{r.randrange(90000)}"
        both(run_ + what, headers={"Range": rng} if rng else {})
    both("run/41/s0/flat.m4a"); both("run/4/a%20b/flat.m4a"); both(f"run/4/{'x' * 81}/flat.m4a"); both("run/4/s0"); both("run/4/s0/flat.m4a", method="PUT"); both("/elsewhere", whole=True); both("nothing")
    # Results, from good to nonsense.
    rows = 0; total = config["pairs"] * 8
    for i in range(config["pairs"]):
        for mbps in config["speeds"]:
            for target in config["positions"]:
                for k in ("flat", kind):
                    seek = mid if target == 0 else mid / 2; start = r.uniform(50, 900); first = start + r.uniform(0, 99)
                    row = {"id": f"s{rows}", "mbps": mbps, "target": target, "index": i, "kind": k, "startMs": start, "firstAdvanceMs": first, "advanceMs": first + r.uniform(0, 99), "position": target + .3, "duration": r.choice([config["duration"], config["duration"] + .048]), "pausePassed": True, "seekPlaybackPassed": True, "seekPosition": seek + r.uniform(-.04, .04), "checkpointPosition": seek, "artworkPassed": True, "boostPassed": True, "note": "é \"x\""}
                    wanted = "hls/book0.m4s" if k == "bootstrap" else f"{packets}?op=range&offset=1&count=20&revision=fixture-v1" if k == "packet" else "flat.m4a"
                    if k == "packet" and config.get("packetFailure"): both(f"run/40/{row['id']}/api/books/fixture/tracks/fixture/stream", headers={"Range": "bytes=0-9"})
                    both(f"run/40/{row['id']}/{wanted}", headers={"Range": "bytes=0-99"} if "?" not in wanted else {})
                    if config.get("spoiled") and r.random() < .1: row |= r.choice([{"error": "timeout"}, {"startMs": 0}, {"kind": "x"}, {"index": 99}, {"mbps": 5}, {"position": 0}, {"seekPosition": -1}, {"id": "a b"}, {"advanceMs": 1}, {"pausePassed": False}, {"ratePassed": False}, {"firstAdvanceMs": None}, {"index": .5}])
                    both("result", method="POST", body=json.dumps(row)); rows += 1
    for q in ("new-one", "s1", "another_1"): both(f"run/40/{q}/flat.m4a", headers={"Range": "bytes=0-9"})
    both("result", method="POST", body="{"); both("result", method="POST", body="x" * 17000)
    a.stop(); b.stop(); check(f"{name}: {rows} results and the requests are answered alike", not differ and served[0] >= 10 + rows, (served, differ[:4])); check(f"{name}: at the same pace", len(slow) < 4, slow[:9])
    x, y = (json.loads((d / s / "results.json").read_text()) for s in SIDES); far = same_lengths(x["rows"], y["rows"]); check(f"{name}: what is sent packed is nearly as small", not far, far[:5]); [q.pop(k, None) for q in (x["config"], y["config"]) for k in DIFFERS]; check(f"{name}: the results are kept alike, {'complete' if x['complete'] else 'incomplete'}", x == y, [(i, p, q) for i, (p, q) in enumerate(zip(x["rows"], y["rows"])) if p != q][:1])
    p, q = (run(*SIDES[s]("report", d / s / "results.json"), cwd=top) for s in SIDES); check(f"{name}: the same report", (p.returncode != 0) == (q.returncode != 0) and p.stdout == q.stdout, (p, q)); return x["complete"]
def change(d, **o): [(d / s / "fixture.json").write_text(json.dumps(json.loads((d / s / "fixture.json").read_text()) | o)) for s in SIDES]
some = made("bootstrap", "--duration", 120, "--pairs", 2); check("bootstrap: a sound run is complete", compare("bootstrap", some)); change(some, spoiled=True); compare("bootstrap, spoiled", some, False); compare("bootstrap, spoiled again", some, False)
for name, a in (("continuous", ["--duration", 150, "--continuous", "--pairs", 1]), ("covered", ["--duration", 120, "--embedded-cover", "--pairs", 1])): d = made(name, *a); compare(name, d)
if rust and not last.returncode:
    for kind in ("compact", "packet"):
        d = made(kind, "--duration", 240, "--transport", kind, "--pairs", 1, "--rate", 1.5, "--gain", 2); compare(kind, d)
        for f in (("unsupported", "revision") if kind == "packet" else ()): change(d, packetFailure=f); compare(f"packet, {f}", d, False)
    d = made("real", "--source", work / "bootstrap/old/flat.m4a", "--transport", "compact"); d = work / "older"; one = run(tool, "prepare", d, "--duration", 120, "--transport", "compact", "--baseline", tool); c = json.loads((d / "fixture.json").read_text()); check("an older build is what the new one is held against", one.returncode == 0 and c["baseline"] == "previous compact index" and c["baselineCompactorSHA256"] and (d / "flat.m4a").read_bytes() == (d / "compact.m4a").read_bytes() and (d / "source.m4a").exists(), one)
else: print("without rustc and the repository's history the compact index and the packets are not compared")
# The app, with stand-ins for Xcode.
b = work / "bin"; b.mkdir()
for n in ("xcrun", "codesign", "xcodebuild"): (b / n).write_text(f'#!/bin/sh\necho "{n} $*" >> "$ASKED"\ncase "$*" in *--show-sdk-path*) echo /sdk/of/it ;; -version) printf "Xcode 1\\nBuild 2\\n" ;; swiftc*) for a; do last=$a; done; echo app > "$last" ;; esac\n'); (b / n).chmod(0o755)
d = work / "covered"; out = []
for s in SIDES: (d / s / "server.json").write_text('{"base": "http://127.0.0.1:1/x?a&b<c"}'); out.append(run(*SIDES[s]("build", d / s), cwd=top, env={**os.environ, "PATH": f"{b}:{os.environ['PATH']}", "ASKED": str(d / f"{s}.asked")}))
check("the app is built with the same orders", [x.returncode for x in out] == [0, 0] and (d / "old.asked").read_text().replace("/old/", "/new/") == (d / "new.asked").read_text(), out + [(d / f"{s}.asked").read_text() if (d / f"{s}.asked").exists() else "" for s in SIDES])
p, q = (plistlib.loads((d / s / "StreamingBench.app/Info.plist").read_bytes()) for s in SIDES); check("the app is told the same", p == q and {k: type(v) for k, v in p.items()} == {k: type(v) for k, v in q.items()}, {k: (p.get(k), q.get(k)) for k in set(p) | set(q) if p.get(k) != q.get(k)})
p, q = (json.loads((d / s / "build.json").read_text()) for s in SIDES); check("what it was built from is written down", {k: p[k] for k in ("playerSHA256", "packetClientSHA256", "commit", "xcode")} == {k: q[k] for k in ("playerSHA256", "packetClientSHA256", "commit", "xcode")} and p["harnessSHA256"]["main.swift"] == q["harnessSHA256"]["main.swift"], (p, q)); check("the cover goes with it", (d / "new/StreamingBench.app/cover.jpg").read_bytes() == (d / "old/StreamingBench.app/cover.jpg").read_bytes())
for a in (["--duration", 100], ["--duration", 130], ["--pairs", 0], ["--pairs", 21], ["--rate", 3], ["--gain", .5], ["--transport", "x"], ["--baseline", "x"], ["--colour", 1]):
    x = [run(*SIDES[s]("prepare", work / "no" / s, *[("--baseline-compactor" if s == "old" and v == "--baseline" else v) for v in a]), cwd=top).returncode for s in SIDES]; check(f"refused: {a}", x == [2, 2] and not (work / "no").exists(), x)
print(f"{good} good, {bad} bad"); sys.exit(bad > 0)
