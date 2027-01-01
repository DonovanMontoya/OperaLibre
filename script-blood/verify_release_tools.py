#!/usr/bin/env python3
"""verify_release_tools.py TOOLS PROBE [CASES=150] [SEED=1] [ONLY,...]   compares `tools` with the release scripts in script/.

First the originals' own tests ask the Blood version, through the stand-ins in standin/. Then both do the same work with made-up
releases, histories, keys, packages and versions, a good part of them wrong, and what they write, say and ask is held side by
side. `gh`, `git`, `npm`, `cargo` and `rustup` are stand-ins that take down how they were called. Every key is made up here, and
nothing reaches GitHub or an API."""
import base64, collections, datetime, hashlib, http.server, json, os, pathlib, random, re, shutil, signal, stat, subprocess, sys, tarfile, tempfile, threading, time, zipfile

HERE = pathlib.Path(__file__).resolve().parent; ROOT = HERE.parent
TOOLS, PROBE = (str(pathlib.Path(p).resolve()) for p in sys.argv[1:3])
CASES, SEED = (int(sys.argv[i]) if len(sys.argv) > i else d for i, d in ((3, 150), (4, 1)))
ONLY = sys.argv[5].split(",") if len(sys.argv) > 5 else []
INSTALLED = os.environ.get("INSTALLED")   # The server's own `probe`, which knows what an installation takes.
NODE = shutil.which("node")
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-release-")); failed = 0; words = {}
clean = {k: v for k, v in os.environ.items() if not re.match(r"ANTHROPIC_|GITHUB_|RELEASE_|STABLE_TAG|SOURCE_|REQUESTED_|OPERALIBRE_|PERF_|npm_", k)}


def note(name, good, more=""):
    global failed
    failed += not good
    print(f"{'ok  ' if good else 'FAIL'} {name}{': ' + str(more) if more else ''}", flush=True)


def put(path, data="", mode=0o644):
    path = pathlib.Path(path); path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data if isinstance(data, bytes) else data.encode("utf-8", "surrogatepass")); path.chmod(mode)
    return path


def tree(folder, skip=()):
    """Every file below, with what may be done with it and what is in it."""
    out = {}
    for p in sorted(pathlib.Path(folder).rglob("*")):
        name = str(p.relative_to(folder)); s = p.lstat()
        if any(name == k or name.startswith(k + "/") for k in skip): continue
        out[name] = (oct(stat.S_IMODE(s.st_mode)), "folder" if p.is_dir() else f"to {os.readlink(p)}" if p.is_symlink() else hashlib.sha256(p.read_bytes()).hexdigest())
    return out


# A checkout with the originals, for both of them.
def checkout(name, *more, trust=None):
    root = work / name
    for part in ("release", "script", "LICENSE.md", *more):
        (shutil.copytree if (ROOT / part).is_dir() else shutil.copyfile)(ROOT / part, (root / part).parent.mkdir(parents=True, exist_ok=True) or root / part)
    put(root / "apps/server/Cargo.toml", (ROOT / "apps/server/Cargo.toml").read_text())
    for p in [root, *root.rglob("*")]:
        if p.is_dir(): p.chmod(0o755)   # As a checkout has them that only its owner may write to.
    if trust is not None: put(root / "release/update-trust.json", json.dumps(trust))
    return root


# Stand-ins that take down what they are asked. WORLD holds the answers: `gh api` by its path, `git` by its first words.
SHELL = r"""#!/bin/sh
me=${0##*/}; { printf '%s\037' "$me" "$@"; printf '\036'; } >> "$WORLD/asked"
n=$(cat "$WORLD/n" 2>/dev/null || echo 0); n=$((n + 1)); echo $n > "$WORLD/n"
[ "$n" = "$FAIL_AT" ] && { echo "gh: Service Unavailable (HTTP 503)" >&2; exit 1; }
answer() { if [ -f "$WORLD/$1" ]; then cat "$WORLD/$1"; else echo "$2" >&2; exit 1; fi; }
name() { printf %s "$1" | tr -c 'a-zA-Z0-9.' '_'; }
case "$me $1 $2" in
  "gh api "*) if [ "$2" = --paginate ]; then answer "api/$(name "$3")" "gh: Not Found (HTTP 404)"; else answer "api/$(name "$2")" "gh: Not Found (HTTP 404)"; fi;;
  "gh release download") while [ "$1" != --dir ]; do shift; done; cp "$WORLD/manifest" "$2/operalibre-manifest-v1.json";;
  "gh release upload") for a; do case "$a" in *operalibre-manifest-v1.json) cat "$a" >> "$WORLD/uploaded";; esac; done;;
  "gh release "*) ;;
  "git tag --list") answer taglist;; "git tag ") answer tags;; "git tag "*) ;;
  "git -C "*) case "$3" in tag) answer tags;; *) answer "rev/$(name "$4")" "fatal: no $4";; esac;;
  "git rev-parse "*) answer "rev/$(name "$2")" "fatal: no $2";;
  "git log --format=%H %T") answer history;;
  "git log "*) case "$*" in *--no-merges*) answer changes "fatal: bad revision";; *) answer merges "fatal: bad revision";; esac;;
  "git -c "*) ;;
  *) echo "nobody expected $me $*" >&2; exit 99;;
esac
"""
fakes = work / "fakes"; os.umask(0o022)
for tool in ("gh", "git"): put(fakes / tool, SHELL, 0o755)
fixed = lambda t: re.sub(r"/tmp/operalibre-[\w-]+", "/tmp/FEED", t)


def world(files):
    w = pathlib.Path(tempfile.mkdtemp(dir=work, prefix="w-"))
    for name, text in files.items(): put(w / name, text)
    return w


key_of = lambda route: "api/" + re.sub(r"[^a-zA-Z0-9.]", "_", route)


def both(original, blood, env, cwds, files=None, fail_at="", stdin=None):
    """Runs the original and the Blood version, each with a world of its own. Gives back how each ended."""
    out = []
    for command, cwd in zip((original, blood), cwds if isinstance(cwds, tuple) else (cwds, cwds)):
        w = world(files or {}); (w / "output").touch()
        full = {**clean, "PATH": f"{fakes}:{clean['PATH']}", "WORLD": str(w), "FAIL_AT": str(fail_at), "GITHUB_OUTPUT": str(w / "output"), **{k: v for k, v in env.items() if v is not None}}
        done = subprocess.run(command, cwd=cwd, env=full, capture_output=True, input=stdin, timeout=120)
        read = lambda n: (w / n).read_bytes().decode("utf-8", "surrogateescape") if (w / n).exists() else ""
        out.append({"ended": done.returncode != 0, "said": done.stdout.decode("utf-8", "surrogateescape"), "why": done.stderr.decode("utf-8", "replace"), "code": done.returncode,
                    "output": read("output"), "asked": [fixed(c).split("\037")[:-1] for c in read("asked").split("\036")[:-1]], "uploaded": read("uploaded")})
        shutil.rmtree(w)
    return out


def reason(text):
    found = re.search(r"^(?:\w*Error(?: \[\w+\])?): (.*)$", text, re.M)
    return re.sub(r"\d+|/\S+", "#", (found[1] if found else text.strip().split("\n")[0]))[:150]


class Family:
    """Counts the cases of one kind that came out the same, and shows the first ones that did not."""
    def __init__(self, name): self.name, self.n, self.bad, self.seen, self.ours = name, 0, 0, set(), {}
    def case(self, a, b, what=("ended", "said", "output", "asked"), about="", known=None):
        self.n += 1; x, y = ({k: r[k] for k in what} for r in (a, b))
        if a["ended"] and b["ended"]:
            words.setdefault((self.name, reason(a["why"])), set()).add(reason(b["why"]))
            if "said" in x: x.pop("said"), y.pop("said")
        self.seen.add(hashlib.sha256(repr((x, reason(a["why"]))).encode()).hexdigest())
        if x == y and not (b["ended"] and b["code"] != 1): return True
        for label, fits in (known or {}).items():
            if fits(a, b): self.ours[label] = self.ours.get(label, 0) + 1; return False
        self.bad += 1
        if self.bad <= 3:
            for k in what:
                if isinstance(a[k], dict) and isinstance(b[k], dict): a[k], b[k] = ({n: v for n, v in x[k].items() if y[k].get(n) != v} for x, y in ((a, b), (b, a)))
                if a[k] != b[k]:
                    s, t = str(a[k]), str(b[k]); i = max(0, len(os.path.commonprefix([s, t])) - 60)   # From just before they part.
                    print(f"     {self.name} {about}\n       {k}: original {s[i:i + 400]!r}\n       {' ' * len(k)}  Blood    {t[i:i + 400]!r}")
            print(f"       original: {reason(a['why'])!r}, Blood: {b['why'].strip()[:200]!r}")
        return False
    def end(self): note(self.name, not self.bad, f"{self.n - self.bad - sum(self.ours.values())} of {self.n} the same, {len(self.seen)} different answers" + "".join(f", {n} {k}" for k, n in self.ours.items()))


families = []
def family(f): families.append(f); return f


# The originals' own tests.

def own_tests():
    home = checkout("own", "apps/server/src/update_manifest.rs", "apps/macos/Sources/OperaLibre/ReleaseSignature.swift", ".github/workflows/build-release.yml", "apps/server-blood/server/schema.blood")
    put(home / "package.json", '{"type":"module"}')
    for tool in ("gh", "git"): shutil.copy(HERE / "standin/fake.mjs", (home / "bin").mkdir(exist_ok=True) or home / "bin" / tool); (home / "bin" / tool).chmod(0o755)
    shutil.copytree(ROOT / "script", home / "script/original", ignore=shutil.ignore_patterns("*.test.mjs", "ci", "follow-along", "testenv"))
    for f in (HERE / "standin").glob("*.mjs"):
        if f.name != "fake.mjs": shutil.copyfile(f, home / {"patch.mjs": "script/file-picker/patch.mjs", "run.mjs": "script/performance/run.mjs"}.get(f.name, f"script/{f.name}"))
    env = {**clean, "BLOOD_TOOLS": TOOLS, "BLOOD_PROBE": PROBE, "BLOOD_ROOT": str(home), "BLOOD_WORK": str((home / "work").mkdir() or home / "work")}
    # These start a script in a folder of their own, without what stands in for it. All are done below: `version` compares whole
    # runs, also in a folder that takes nothing, where the last file cannot be put in place, and `package` some with other numbers.
    skip = {"version": ["--test-skip-pattern", "failed iOS replacement", "--test-skip-pattern", "a server bump writes both"], "package_release": ["--test-skip-pattern", "is behind with the data format"]}
    for name in ("resolve_release", "publish_release", "version", "stage_android_release", "release_signing", "package_release", "generate_release_notes", "file-picker/patch", "performance/run"):
        if ONLY and name not in ONLY and "own" not in ONLY: continue
        done = subprocess.run([NODE, "--test", "--test-reporter=tap", *skip.get(name, []), f"script/{name}.test.mjs"], cwd=home, env=env, capture_output=True, text=True)
        count = lambda what: int((re.search(rf"^# {what} (\d+)", done.stdout, re.M) or [0, 0])[1])
        note(f"{name}.test.mjs against Blood", done.returncode == 0 and count("pass") > 0, f"{count('pass')} tests" + (f", {count('skipped')} skipped" if count("skipped") else ""))
        if done.returncode: print("\n".join(l for l in (done.stdout + done.stderr).split("\n") if re.search(r"^\s*not ok|error:|expected:|actual:|rror", l))[:4000])


# Which release: resolve_release.mjs and previous_release.mjs.

NIGHTLY_FEED = "operalibre-manifest-v1.json"
BIG = ["1", "0", "9", "10", "19", "007", "2147483648", "9007199254740991"]


def a_version(rng): return ".".join(rng.choice(BIG if rng.random() < .1 else ["0", "1", "4", "5", "9", "10"]) for _ in range(3))
def a_tag(rng, day=None):
    v = rng.choice(["", "", "v"]) + a_version(rng)
    kind = rng.random()
    if kind < .5: return v
    if kind < .85: return f"{v}-nightly.{rng.choice(['20260926', '20260927', day or '20250101'])}.{rng.choice(['1', '2', '9', '11', '12', '99', '012'])}"
    return rng.choice(["nightly", "readalong-sync-v1.0.1", "", "v", "1.2", "1.2.3.4", "0.5.0-beta.1", "V1.2.3", "0.5.0 ", "0.4.10-nightly.2026.1", "latest", "é1.2.3"])


@family
def plan(rng):
    f, root = Family("resolve_release.mjs"), work / "original"
    for _ in range(CASES * 2):
        day = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%d"); some = lambda *of: rng.choice(of)
        stable = f"0.{some(4, 5)}.{rng.randrange(12)}"
        nightly = f"{stable}-nightly.{some('20260926', '20260927', day)}.{rng.randrange(1, 14)}"
        assets = lambda: [{"name": some(NIGHTLY_FEED, NIGHTLY_FEED, NIGHTLY_FEED, "other"), "digest": some("sha256:a", "sha256:a", "sha256:b", None, ""), "state": some("uploaded", "uploaded", "uploaded", "starter")} for _ in range(some(1, 1, 1, 0, 2))]
        release = lambda tag, pre=None: {"tag_name": tag, "draft": rng.random() < .1, "prerelease": ("-nightly" in tag or tag == "nightly") if pre is None else pre,
                                         "published_at": some("2026-09-26T06:00:00Z", "2026-09-27T06:00:00Z", "2026-09-27T06:00:00.5+02:00", None) if rng.random() < .3 else f"2026-09-{rng.randrange(10, 30)}T06:00:00Z", "assets": assets()}
        releases = [release(t) for t in [stable] * (rng.random() < .85) + [nightly] * (rng.random() < .7) + ["nightly"] * (rng.random() < .7) + [a_tag(rng, day) for _ in range(rng.randrange(4))]]
        if rng.random() < .1 and releases: rng.choice(releases)["prerelease"] ^= True
        # What the schedule does: the feed names the newest nightly, and the files that changed since decide.
        scheduled = rng.random() < .3
        if scheduled: releases = [release(stable, False)] + [{**release(t, True), "draft": False, "published_at": "2026-10-01T06:00:00Z", "assets": [{"name": NIGHTLY_FEED, "digest": "sha256:a", "state": "uploaded"}]} for t in (nightly, "nightly")]
        rng.shuffle(releases)
        wanted = some(None, None, None, "", stable, "v" + stable, f" {stable} ", "0.5.0", a_tag(rng, day))
        source, sha = some(None, None, None, None, "", nightly, a_tag(rng, day)), some("f" * 40, "e" * 40, "main-sha")
        pinned = some(*[None] * 6, "", "a" * 40, "a" * 40 + "\n", "A" * 40, "main")
        number = some(*"12 13 1".split() * 4, "0", "", "01", "x", None)
        tags = [{"name": t} for t in [a_tag(rng, day) for _ in range(rng.randrange(6))] + [f"{stable[:4]}{int(stable[4:]) + 1}-nightly.{day}.{number}"] * (rng.random() < .3) + [r["tag_name"] for r in releases if rng.random() < .8]]
        lines = lambda of: "".join(json.dumps(x, ensure_ascii=False, separators=(",", ":")) + "\n" for x in of)
        files = {key_of("repos/o/r/releases?per_page=100"): lines(releases), key_of("repos/o/r/tags?per_page=100"): lines(tags),
                 key_of("repos/o/r/releases/latest"): json.dumps(release(some(stable, stable, stable, a_tag(rng, day)), False))}
        for t in {t["name"] for t in tags} | {source or "x"}:
            if rng.random() < .95: files[key_of(f"repos/o/r/commits/{t}")] = json.dumps({"sha": some(sha, sha, sha, pinned or "c", "b" * 40)})
            files[key_of(f"repos/o/r/releases/tags/{t}")] = json.dumps(release(t))
        changed = [some("docs/api.md", "apps/web/ios/App.swift", "CHANGELOG.md", ".github/workflows/ci.yml", "apps/macos/x", "Package.swift", "share-broker/a.ts", "share-broker-blood/a", "script-blood/b", "apps/web-blood/c", "apps/x-blood/d", "apps/-blood/e", "apps/web2-blood/f", "apps/web-blood", "com-operalibre-site/b", "verification/c", "README.md", "script/ci/a.py",
                        *(["apps/server/src/main.rs", ".github/workflows/release.yml", "docsy/x", "apps/web/iosx/a", "Package.swift.bak", "x/README.md", "script/ci/a.mjs", "script/ci/b/a.py", "script/ci/.py", "script/a.py", ".github/workflows/build-release.yml.old", ""] if rng.random() < .3 else [])) for _ in range(some(0, 1, 2, 5, 299, 300))]
        comparison = {"status": some("ahead", "ahead", "ahead", "identical", "diverged"), "files": [{"filename": c, **({"previous_filename": some("docs/x", "apps/server/x")} if rng.random() < .02 else {})} for c in changed]}
        if rng.random() < .05: comparison.pop("files")
        for r in releases:
            for to in {sha, pinned or sha}: files[key_of(f"repos/o/r/compare/{r['tag_name']}...{to}")] = json.dumps(comparison)
        env = {"GITHUB_REPOSITORY": "o/r", "RELEASE_EVENT": some("repository_dispatch", "repository_dispatch", "workflow_dispatch", "", None), "GITHUB_EVENT_NAME": some("workflow_dispatch", "repository_dispatch"),
               "RELEASE_CHANNEL": some("stable", "stable", "nightly", "nightly", "", None, "weekly"), "GITHUB_REF": some(*["refs/heads/main"] * 12, "refs/heads/x", None), "GITHUB_SHA": sha,
               "REQUESTED_TAG": wanted, "GITHUB_RUN_NUMBER": number, "SOURCE_NIGHTLY": source, "SOURCE_SHA": pinned, **({"RELEASE_EVENT": "repository_dispatch", "GITHUB_REF": "refs/heads/main", "REQUESTED_TAG": "", "SOURCE_SHA": None} if scheduled else {})}
        a, b = both([NODE, root / "script/resolve_release.mjs"], [TOOLS, "resolve-release"], env, root, files, rng.randrange(1, 6) if rng.random() < .1 else "")
        f.case(a, b, about=json.dumps({**env, "latest": json.loads(files[key_of("repos/o/r/releases/latest")]), "releases": releases, "tags": tags})[:1500])
    f.end()


@family
def previous(rng):
    f, root = Family("previous_release.mjs"), work / "original"
    for _ in range(CASES * 2):
        channel, tag = rng.choice(["stable", "nightly", "nightly", "stable", "", None]), a_tag(rng)
        if channel in ("stable", "nightly") and rng.random() < .8: tag = f"0.5.1-nightly.20260927.{rng.randrange(1, 14)}" if channel == "nightly" else f"{rng.choice(['', 'v'])}0.5.{rng.randrange(12)}"
        near = lambda: rng.choice([f"{rng.choice(['', 'v'])}0.5.{rng.randrange(12)}", f"{rng.choice(['', 'v'])}0.5.1-nightly.{rng.choice(['20260926', '20260927'])}.{rng.randrange(1, 14)}"])
        tags = [a_tag(rng) if rng.random() < .3 else near() for _ in range(rng.randrange(12))]
        before = rng.choice(["0.5.0", "", None])
        history = [(f"{i:040x}", f"{rng.randrange(20):040x}") for i in range(rng.randrange(1, 30))]
        files = {"tags": "".join(t + "\n" for t in tags), "history": "".join(f"{c} {t}\n" for c, t in history)}
        for t in {*tags, before or "", tag}:
            c = rng.choice(history) if rng.random() < .6 else ("d" * 40, rng.choice([rng.choice(history)[1], "e" * 40]))
            files["rev/" + re.sub(r"[^a-zA-Z0-9.]", "_", t + "^{commit}")] = c[0]; files["rev/" + re.sub(r"[^a-zA-Z0-9.]", "_", t + "^{tree}")] = c[1]
        a, b = both([NODE, root / "script/previous_release.mjs"], [TOOLS, "previous-release"], {"RELEASE_CHANNEL": channel, "RELEASE_TAG": tag, "STABLE_TAG": before}, root, files, rng.randrange(1, 5) if rng.random() < .1 else "")
        f.case(a, b, about=f"{channel} {tag!r} {tags}")
    f.end()


# Keys, signatures and the manifest: release_signing.mjs and release_manifest.mjs.

SEEDS = [base64.b64encode(bytes(range(i, i + 32))).decode() for i in (0, 32, 64)]
def signer(seed, *args, root=None, env=None): return subprocess.run([NODE, (root or work / "original") / "script/release_signing.mjs", *map(str, args)], env={**clean, "OPERALIBRE_RELEASE_SIGNING_KEY": seed, **(env or {})}, capture_output=True, text=True)
KEYS = []


def the_keys():
    """The test keys as the original knows them: the public part and its name."""
    if not KEYS:
        js = "import * as s from %r; for (const x of %s) { const p = s.publicKeyBase64(s.privateKeyFromSeed(x)); console.log(p, s.keyId(p)); }" % (str(work / "original/script/release_signing.mjs"), json.dumps(SEEDS))
        KEYS.extend(l.split() for l in subprocess.run([NODE, "--input-type=module", "-e", js], capture_output=True, text=True, check=True).stdout.splitlines())
    return KEYS


def original_signs(seed, kind, payload): return Helper.one().ask({"sign": [seed, kind, payload]})


class Helper:
    """The original's functions, in one process that stays."""
    def __init__(self):
        js = """import { createInterface } from "node:readline"; import * as s from %r;
        for await (const line of createInterface({ input: process.stdin })) { const { sign: [seed, kind, payload] } = JSON.parse(line); console.log(JSON.stringify(s.signEnvelope(s.privateKeyFromSeed(seed), kind, payload))); }""" % str(work / "original/script/release_signing.mjs")
        self.p = subprocess.Popen([NODE, "--input-type=module", "-e", js], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    @classmethod
    def one(cls):
        if not hasattr(cls, "it"): cls.it = cls()
        return cls.it
    def ask(self, what): self.p.stdin.write(json.dumps(what) + "\n"); self.p.stdin.flush(); return json.loads(self.p.stdout.readline())


def some_text(rng, most=40):
    return "".join(rng.choice(["a", "B", " ", "\n", "\t", "é", "—", "🎧", "\"", "\\", "/", "</script>", "\u2028", "\x01", "\x7f", "0", "$", "`", "#", "\r\n", "x" * 9]) for _ in range(rng.randrange(most)))


def a_root(rng, version, threshold=1, keys=(0,)): return {"type": "root", "version": version, "threshold": threshold, "keys": [{"keyid": KEYS[k][1], "publicKey": KEYS[k][0]} for k in keys]}
def an_envelope(payload, kind, seeds): return {"payload": payload, "signatures": [original_signs(SEEDS[k], kind, payload) for k in seeds]}


def a_manifest(rng, version="1.2.3", files=()):
    packages = [{"component": "server", "platform": "linux-x64", "version": version, "url": f"https://github.com/o/r/releases/download/{version}/{re.sub('[^a-zA-Z0-9.-]', lambda m: ''.join(f'%{b:02X}' for b in m[0].encode()), n)}",
                 "sha256": hashlib.sha256(d).hexdigest(), "size": len(d), "format": "zip", "root": n} for n, d in files]
    return json.dumps({"type": "manifest", "schema": 1, "version": version, "published": "2026-01-01T00:00:00.000Z", "releaseUrl": "https://github.com/o/r/releases/tag/1.2.3", "notes": some_text(rng), "bridges": [], "packages": packages}, indent=rng.choice([None, 2]), ensure_ascii=rng.random() < .3) + "\n"


def spoiled(rng, v):
    """The same value with one thing in it changed, taken out or put in."""
    if isinstance(v, dict) and v and rng.random() < .9:
        k = rng.choice(list(v)); out = dict(v)
        if rng.random() < .15: del out[k]
        else: out[k] = spoiled(rng, v[k])
        return out
    if isinstance(v, list) and v and rng.random() < .9:
        i = rng.randrange(len(v)); r = rng.random()
        return v[:i] + v[i + 1:] if r < .15 else v + [v[i]] if r < .3 else v[:i] + [spoiled(rng, v[i])] + v[i + 1:]
    if isinstance(v, str) and v and rng.random() < .7:
        i = rng.randrange(len(v)); return v[:i] + rng.choice(["", "A", "=", "0", " ", "é"]) + v[i + 1:]
    if isinstance(v, int) and rng.random() < .7: return v + rng.choice([-1, 1, 1.5, .0])
    return rng.choice([None, True, 0, 1, 1.5, -1, "", "x", [], {}, [None], {"a": 1}])


@family
def verify(rng):
    the_keys(); f = Family("release_signing.mjs verify-manifest"); asked, refused, strict = 0, [], []
    for i in range(CASES * 4):
        names = [(f"operalibre-1.2.3-{rng.choice(['frontend', 'a b', 'ü', '50%', 'combined-linux-x64'])}-{k}.zip", os.urandom(rng.randrange(40))) for k in range(rng.randrange(3))]
        payload = a_manifest(rng, files=names)
        shape = rng.random(); trusted = {"rootKeys": [KEYS[0][0]], "rotations": []}
        if shape < .4: envelope = an_envelope(payload, "manifest", rng.choice([[0], [0], [1], [1, 0], [], [0, 0]]))
        else:   # Keys that were changed, once or twice, some of them wrongly.
            first = a_root(rng, rng.choice([2, 2, 2, 3, 1]), rng.choice([1, 1, 2, 0]), rng.choice([(1,), (1,), (1, 2), (0, 1), ()]))
            again = a_root(rng, 3, 1, (2,))
            roots = [an_envelope(json.dumps(first), "root", rng.choice([[0, 1], [0, 1], [0, 1, 2], [1], [0]]))] + ([an_envelope(json.dumps(again), "root", rng.choice([[1, 2], [2], [0, 2]]))] if rng.random() < .5 else [])
            envelope = {**an_envelope(payload, "manifest", rng.choice([[1], [2], [1, 2], [0], []])), "roots": roots}
        if rng.random() < .35: envelope = spoiled(rng, envelope)
        if rng.random() < .1: trusted = rng.choice([{"rootKeys": [], "rotations": []}, {"rootKeys": [KEYS[1][0], KEYS[0][0]], "rotations": []}, {"rootKeys": [KEYS[0][0][:-4]], "rotations": []}])
        put(work / "original/release/update-trust.json", json.dumps(trusted))
        here = work / "v"; shutil.rmtree(here, ignore_errors=True)
        text = json.dumps(envelope, ensure_ascii=rng.random() < .5, indent=rng.choice([None, 2]))
        put(here / "m.json", text if rng.random() < .97 else rng.choice(["", "{", text[:-3], "[]", "null", "\ufeff" + text]))
        for n, d in names:
            if rng.random() < .8: put(here / "assets" / n, d if rng.random() < .9 else d + b"!")
        (here / "assets").mkdir(exist_ok=True)
        more = rng.choice([[], [here / "assets"], [here / "assets"], [here / "none"]])
        a, b = both([NODE, work / "original/script/release_signing.mjs", "verify-manifest", here / "m.json", *more], [TOOLS, "signing", "verify-manifest", here / "m.json", *more], {}, work / "original")
        f.case(a, b, about=f"{json.dumps(trusted)} {text[:1200]}", known={
            "with something among the signatures that is none, refused": lambda a, b: b["ended"] and "not a signed file" in b["why"],
            "with a change of keys that is no JSON, passed over as an installation does": lambda a, b: a["ended"] and re.search("JSON at position|is not valid JSON|end of JSON input", a["why"]) and not b["ended"]})
        if INSTALLED and trusted["rootKeys"]:
            # Whatever is let through here has to be taken by an installation too.
            says = subprocess.run([INSTALLED], input=f"manifest\t{' '.join(trusted['rootKeys'])}\t{here / 'm.json'}\n", capture_output=True, text=True).stdout.strip(); asked += 1
            if not b["ended"] and not says.startswith("takes"): refused.append((says, trusted, text))
            if b["ended"] and says.startswith("takes") and not more: strict.append((b["why"], trusted, text))
    if INSTALLED: note(f"what is let through is taken by an installation, {asked} asked", not refused, [(w, json.dumps(t), x[:1500]) for w, t, x in refused[:2]] if refused else ""); print(f"     refused here and taken there: {len(strict)}", *{w.strip()[:150] for w, _, _ in strict}, sep="\n       ")
    f.end()


@family
def sign(rng):
    the_keys(); f, root = Family("release_signing.mjs sign-envelope and sign"), work / "original"
    for _ in range(CASES * 2):
        rotations = [an_envelope(json.dumps(a_root(rng, 2, 1, rng.choice([(1,), (0, 1)]))), "root", [0, 1])] if rng.random() < .3 else []
        put(root / "release/update-trust.json", json.dumps({"rootKeys": [KEYS[0][0]], "rotations": rotations}))
        seed = rng.choice([SEEDS[0], SEEDS[0], SEEDS[1], f" {SEEDS[0]}\n", "", None, "x", SEEDS[0][:-4], "  "])
        two = [work / "s/a", work / "s/b"]; shutil.rmtree(work / "s", ignore_errors=True)
        if rng.random() < .65:
            kind = rng.choice(["manifest", "manifest", "root", "root", "other"])
            payload = a_manifest(rng) if kind != "root" else json.dumps(a_root(rng, rng.choice([1, 2, 5]), rng.choice([1, 1, 2, 0]), rng.choice([(0,), (0, 1), (1, 2), ()])), indent=rng.choice([None, 2])) + "\n"
            if rng.random() < .15: payload = json.dumps(spoiled(rng, json.loads(payload)))
            if rng.random() < .04: payload = rng.choice(["", "{", "null", "[]"])
            old = rng.choice([None, None, None, an_envelope(payload, kind if kind != "other" else "root", rng.choice([[0], [1], [2, 0], [0, 1, 2], []])), {"payload": payload + " ", "signatures": []}, {"payload": payload, "signatures": [], "extra": {"a": [1, 2.50]}}])
            for t in two:
                put(t / "payload.json", payload)
                if old: put(t / "envelope.json", json.dumps(old))
            args = ["sign-envelope", kind, "payload.json", "envelope.json"]
        else:
            tag = rng.choice(["v1.2.3", "1.2.3", "é", "a b"])
            for n in rng.sample(["operalibre-1.2.3-frontend.zip", "operalibre-1.2.3-update-linux-x64.zip", "operalibre--frontend.zip", "operalibre-ü-frontend.zip", "operalibre-1-update-linux.zip", "operalibre-1-update-Linux-x64.zip",
                                 "operalibre-1.2.3-combined-linux-x64.tar.gz", "operalibre-a-update-b-update-c-d.zip", "xoperalibre-1-frontend.zip", "operalibre-1-frontend.zip.sig", "operalibre-1-frontend.zipx"], rng.randrange(7)):
                data = os.urandom(rng.choice([0, 10, 70000]))
                for t in two: put(t / "assets" / n, data)
            for t in two: (t / "assets").mkdir(parents=True, exist_ok=True)
            if rng.random() < .2: [(t / "assets/operalibre-folder-frontend.zip").mkdir() for t in two]
            args = ["sign", rng.choice(["assets"] * 8 + ["none"]), tag]
        if rng.random() < .05: args = args[:-1]
        # Both find their trust in a checkout: the original in the one it lies in, the program in the one it is run in.
        for t in two: shutil.copytree(root / "release", t / "release"); put(t / "apps/server/Cargo.toml")
        a, b = both([NODE, root / "script/release_signing.mjs", *args], [TOOLS, "signing", *args], {"OPERALIBRE_RELEASE_SIGNING_KEY": seed}, tuple(two))
        a["files"], b["files"] = tree(two[0]), tree(two[1])
        f.case(a, b, ("ended", "said", "files"), about=f"{args} seed {seed!r} {payload[:900] if args[0] == 'sign-envelope' else ''}",
               known={"with a version like 5.0 or -1, which no installation takes, refused": lambda a, b: args[:2] == ["sign-envelope", "root"] and b["ended"] and "A root needs" in b["why"] and any(isinstance(n, float) or n < 0 for n in [json.loads(payload)["version"]])})
    f.end()


@family
def generate(rng):
    f, root = Family("release_signing.mjs generate"), work / "original"
    for _ in range(12):
        here = work / "g"; shutil.rmtree(here, ignore_errors=True); here.mkdir()
        done = subprocess.run([TOOLS, "signing", "generate", "key"], cwd=here, env=clean, capture_output=True, text=True); f.n += 1
        seed = (here / "key").read_text(); mode = stat.S_IMODE((here / "key").stat().st_mode)
        js = f"import * as s from {str(root / 'script/release_signing.mjs')!r}; console.log(s.publicKeyBase64(s.privateKeyFromSeed({seed!r})))"
        told = subprocess.run([NODE, "--input-type=module", "-e", js], capture_output=True, text=True).stdout
        again = subprocess.run([TOOLS, "signing", "generate", "key"], cwd=here, env=clean, capture_output=True, text=True)
        good = done.returncode == 0 and done.stdout == told and len(base64.b64decode(seed)) == 32 and seed.endswith("=\n") and mode == 0o600 and again.returncode == 1 and (here / "key").read_text() == seed and seed.strip() not in again.stderr + done.stderr
        f.seen.add(seed); f.bad += not good
    f.end()


PLATFORMS = ["linux-x64", "linux-arm64", "macos-x64", "macos-arm64", "windows-x64"]


def an_archive(path, root, update):
    """A package with only what the manifest looks at: the UPDATE.json in it."""
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path, "w") as z:
            z.writestr(f"{root}/x", "x")
            if update is not None: z.writestr(f"{root}/UPDATE.json", update)
    else:
        put(work / "t" / root / "x", "x")
        if update is not None: put(work / "t" / root / "UPDATE.json", update)
        with tarfile.open(path, "w:gz") as t: t.add(work / "t" / root, root)
        shutil.rmtree(work / "t")


@family
def manifest(rng):
    f, root = Family("release_manifest.mjs"), work / "original"
    longest = "x" * 19_999
    for _ in range(CASES * 2):
        here = work / "m"; shutil.rmtree(here, ignore_errors=True); (here / "assets").mkdir(parents=True)
        version = rng.choice(["1.2.3", "1.2.3", "1.2.4-nightly.20260927.12", "1.2.3+a", "v1", "1.2.3$&"])
        for _ in range(rng.randrange(1, 7)):
            platform, end, sort = rng.choice(PLATFORMS + ["linux-x86"]), rng.choice(["tar.gz", "zip"]), rng.choice(["combined", "combined", "blood"])
            name = f"operalibre-{version}-{sort}-{platform}"
            right = {"schemaVersion": 1, "version": version, "platform": platform, **({"engine": "blood"} if sort == "blood" else rng.choice([{}, {}, {"engine": "rust"}]))}; other = json.dumps(right)
            if rng.random() < .1:
                wrong = [{**right, k: v} for k, v in [("schemaVersion", 2), ("schemaVersion", "1"), ("version", "9.9.9"), ("version", None), ("platform", "linux-riscv"), ("engine", None), ("engine", "blood"), ("engine", "rust"), ("engine", 1)]]
                other = rng.choice([None, "", "{", "null", "[]", "1", "{}", "\ufeff" + other, other.encode()[:-1] + b',"x":"\xff"}', other.replace(": 1,", ": 1.0,"), *map(json.dumps, wrong)])
            an_archive(here / "assets" / f"{name}.{end}", name, other)
        for n in rng.sample([f"operalibre-{version}-frontend.zip", "SHA256SUMS.txt", "operalibre-9.9.9-frontend.zip", f"operalibre-{version}-update-linux-x64.zip", "ü.zip", f"operalibre-{version}-combined-linux-x64.zip.sig"], rng.randrange(4)): put(here / "assets" / n, os.urandom(9))
        put(here / "notes.md", rng.choice([some_text(rng), some_text(rng, 400), longest + "ab", longest + "a", longest + "🎧", longest + "a🎧", longest[:-1] + "🎧é", "\ufeffBOM"]))
        policy = {"legacyAssets": True, "bridges": rng.choice([[], [{"component": "server", "below": "1.0.0", "manifest": "https://example.com/b.json"}], None])}
        for k in ("notice", "redirect"):
            if rng.random() < .3: policy[k] = rng.choice([None, "", {"text": "é", "n": 1.50}, "https://example.com"])
        if rng.random() < .1: del policy["bridges"]
        put(root / "release/update-policy.json", json.dumps(policy, ensure_ascii=False))
        options = {"assets": "assets", "version": version, "tag": rng.choice([version, "v" + version, "a/b c", "é", "1.2.3+a'()*!~"]), "repository": "o/r", "notes": "notes.md", "output": "out.json"}
        if rng.random() < .7 or "nightly" in version:
            facts = rng.choice([{"databaseSchema": 3, "storageVersion": 1}] * 6 + [{"databaseSchema": 0, "storageVersion": 1}, {"databaseSchema": 1.5, "storageVersion": 1}, {"databaseSchema": 1}, {}, {"storageVersion": 2, "databaseSchema": 7, "more": [1]}, {"databaseSchema": 2 ** 53, "storageVersion": 1}])
            put(here / "facts.json", json.dumps(facts)); options["compatibility"] = "facts.json"
        if rng.random() < .7: options["stable-version"] = rng.choice(["1.2.3", "1.2.3", "v1.2.3", "1.2", ""])
        if rng.random() < .5:
            sync = [{"name": rng.choice([f"operalibre-readalong-sync-{rng.choice(['1.0.0', '2.0.0-beta.1', ''])}-{rng.choice(PLATFORMS)}.zip", "other.zip", "operalibre-readalong-sync-1-linux-x64.zip.sig"]), "browser_download_url": "https://example.com/é", "size": rng.randrange(9 ** 9),
                     "digest": rng.choice(["sha256:" + "a1" * 32] * 7 + ["SHA256:" + "A1" * 32, "sha256:" + "AB" * 32, None, "md5:1"])} for _ in range(rng.randrange(4))]
            put(here / "sync.json", json.dumps({"assets": sync})); options["sync-release"] = "sync.json"
        args = [x for k, v in rng.sample(sorted(options.items()), len(options)) for x in (f"--{k}", v)]
        if rng.random() < .08: args = rng.choice([args[:-1], args[2:], ["assets"] + args, args + ["--other", "x"], args + ["--version", ""], args + ["--tag", "last"]])
        results = []
        for command in ([NODE, root / "script/release_manifest.mjs", *args], [TOOLS, "manifest", *args]):
            (here / "out.json").unlink(missing_ok=True)
            put(here / "apps/server/Cargo.toml"); shutil.rmtree(here / "release", ignore_errors=True); shutil.copytree(root / "release", here / "release")
            done = subprocess.run(command, cwd=here, env=clean, capture_output=True, timeout=60)
            text = (here / "out.json").read_bytes() if (here / "out.json").exists() else b""
            when = re.search(rb'"published": "([^"]+)"', text)
            fresh = when is None or abs((datetime.datetime.now(datetime.timezone.utc) - datetime.datetime.strptime(when[1].decode(), "%Y-%m-%dT%H:%M:%S.%fZ").replace(tzinfo=datetime.timezone.utc)).total_seconds()) < 60
            results.append({"ended": done.returncode != 0, "code": done.returncode, "said": done.stdout.decode(), "why": done.stderr.decode(), "file": re.sub(rb'"published": "[^"]{24}"', b"", text), "fresh": fresh})
        split = lambda a, b: b"\xef\xbf\xbd\xe2\x80\xa6" in a["file"] and a["file"].replace(b"\xef\xbf\xbd\xe2\x80\xa6", b"\xe2\x80\xa6") == b["file"] or b"\\ud83c\xe2\x80\xa6" in a["file"] and a["file"].replace(b"\\ud83c\xe2\x80\xa6", b"\xe2\x80\xa6") == b["file"]
        f.case(*results, ("ended", "said", "file", "fresh"), about=f"{args} {policy}", known={"without half a sign at the cut": split})
    f.end()


# Packages: package_release.mjs, publish_release.mjs, stage_android_release.mjs.

@family
def package(rng):
    f, root = Family("package_release.mjs"), work / "original"
    for _ in range(CASES):
        here = work / "p"; shutil.rmtree(here, ignore_errors=True)
        for t in ("a", "b"):
            shutil.copytree(root / "release", here / t / "release"); shutil.copyfile(ROOT / "LICENSE.md", here / t / "LICENSE.md"); put(here / t / "apps/server/Cargo.toml")
        # What the Blood server says of its data, which is right most of the time.
        said = "".join(rng.choice([f"pub const {n}: i64 = {v}\n"] * 12 + [f"const {n}: u32 = {v + 1}\n", f"const {n}: = {v}\n", f"const {n}: i64 = \nconst {n}: i64 = {v}9", ""]) for n, v in (("SCHEMA_VERSION", 5), ("STORAGE_VERSION", 1)))
        for t in ("a", "b"): put(here / t / "apps/server-blood/server/schema.blood", said)
        mark = rng.choice([b"", b"", b"operalibre-blood-server/1.2.3;", b"operalibre-blood-server/1.2.2;", b"operalibre-blood-server/", b"operalibre-blood-server/;operalibre-blood-server/1.2.3;", b"operalibre-blood-server/1.2\0.3;", b"operalibre-blood-server/" + b"9" * 80 + b";",
                           b"operalibre-blood-server/" + b"9" * 81 + b";", b"operalibre-blood-server/\xe9;", b"operalibre-blood-server/1.2.3"])
        binary = put(here / "in/server", os.urandom(rng.choice([0, 100, 70000])) + mark + os.urandom(rng.choice([0, 100])), rng.choice([0o755, 0o644, 0o600, 0o555])); launcher = put(here / "in/launcher", "launcher", 0o700)
        for n in rng.sample(["index.html", "assets/a.js", "assets/deep/b.css", "ü/é.txt", ".hidden", "empty"], rng.randrange(1, 7)): put(here / "in/web" / n, some_text(rng), rng.choice([0o644, 0o600, 0o755]))
        if rng.random() < .3: (here / "in/web/nothing").mkdir(mode=rng.choice([0o755, 0o700]))
        kind = rng.choice(["frontend", "combined", "combined", "update", "blood", "other"])
        if rng.random() < .5: kind = "blood" if mark == b"operalibre-blood-server/1.2.3;" else kind
        options = {"kind": kind, "platform": rng.choice(PLATFORMS + ["linux-riscv", "freebsd"]), "binary": binary, "launcher": launcher, "web": here / "in/web", "version": rng.choice(["1.2.3", "1.2.3", "1.2.3-nightly.20260927.1", 'a"b'])}
        out = rng.choice(["out", "deep/er/out", "out/"])
        args = [str(x) for k, v in rng.sample(sorted(options.items(), key=str), len(options)) for x in (f"--{k}", v)] + ["--output", out]
        if rng.random() < .12: args = rng.choice([args[:-1], args[2:], args + ["--binary", str(here / "none")], args + ["--web", str(here / "none")], args + ["--launcher", ""], args + ["--web", str(binary)]])
        if rng.random() < .3: [put(here / t / out / "left over", "x") for t in ("a", "b")]
        a, b = both([NODE, root / "script/package_release.mjs", *args], [TOOLS, "package", *args], {}, (here / "a", here / "b"))
        a["files"], b["files"] = tree(here / "a"), tree(here / "b")
        # How far it came before it stopped is not compared. What was there before stays in more cases than it did.
        if a["ended"] and b["ended"]: a["files"], b["files"] = ({k: v for k, v in r["files"].items() if k == "out/left over"} for r in (a, b)); a["files"] = a["files"] or b["files"]
        f.case(a, b, ("ended", "files"), about=f"{args} {mark!r}", known={"with a file where the web app's folder belongs, refused": lambda a, b: args[-2:] == ["--web", str(binary)] and b["ended"] and "is not a folder" in b["why"]})
    f.end()


@family
def publish(rng):
    the_keys(); f, root = Family("publish_release.mjs"), work / "original"
    put(root / "release/update-trust.json", json.dumps({"rootKeys": [KEYS[0][0]], "rotations": []})); put(root / "release/RELEASE_BODY.md", "notes")
    for _ in range(CASES * 2):
        channel = rng.choice(["nightly", "nightly", "nightly", "stable", "", None]); tag = "0.5.1-nightly.20260927.12" if channel == "nightly" else rng.choice(["0.5.0", "v0.5.0"])
        shutil.rmtree(root / "release-assets", ignore_errors=True)
        for n in rng.sample(["b.zip", "a.tar.gz", "Z.sig", NIGHTLY_FEED, "ü", "a b"], rng.randrange(7)): put(root / "release-assets" / n, "x")
        (root / "release-assets").mkdir(exist_ok=True)
        if rng.random() < .03: shutil.rmtree(root / "release-assets")
        envelope = an_envelope(a_manifest(rng, rng.choice([tag, tag, tag, tag, "0.5.0"])), "manifest", rng.choice([[0], [0], [0], [0], [0], [1]]))
        release = lambda: json.dumps({"draft": rng.random() < .35, "prerelease": rng.random() < .8})
        files = {"rev/HEAD": "a" * 40, "taglist": tag if rng.random() < .5 else "", "rev/" + re.sub(r"[^a-zA-Z0-9.]", "_", tag + "^{commit}"): rng.choice(["a" * 40] * 5 + ["b" * 40]), "manifest": json.dumps(envelope)}
        for n in (tag, "nightly"):
            if rng.random() < .6: files[key_of(f"repos/o/r/releases/tags/{n}")] = release()
        a, b = both([NODE, root / "script/publish_release.mjs"], [TOOLS, "publish"], {"GITHUB_REPOSITORY": "o/r", "RELEASE_TAG": tag, "RELEASE_CHANNEL": channel}, root, files, rng.randrange(1, 14) if rng.random() < .5 else "")
        f.case(a, b, ("ended", "said", "asked", "uploaded"), about=f"{channel} {tag} {[k for k in files]}",
               known={"without packages, stopped before the tag instead of after it": lambda a, b: a["ended"] and "release-assets" in b["why"] and not b["asked"]})
    f.end(); left = [p for p in pathlib.Path(tempfile.gettempdir()).glob("operalibre-nightly-feed*")]
    note("publish leaves nothing behind", not left, left or "")


@family
def apk(rng):
    f, root = Family("stage_android_release.mjs"), work / "original"
    for _ in range(CASES * 2):
        v, n = rng.choice(["1.3.2", "1.3.2", "10.0.1", "1.100.0", "01.3.2", "2100.0.0", "../../bad"]), rng.choice([1, 6, 99, 0])
        code = (lambda p: int(p[0]) * 1000000 + int(p[1]) * 10000 + int(p[2]) * 100 + n)(v.split(".")) if v[0] != "." else 7
        code = rng.choice([code] * 8 + [code + 1, f"0{code}", ""]); other = lambda x: rng.choice([x] * 12 + ["1.3.1", "7", ""])
        badging = rng.choice(["", "x\n", "sdkVersion:'24'\n"]) + rng.choice(["package: "] * 12 + ["package:"]) + f"name='{rng.choice(['com.operalibre.mobile'] * 12 + ['another.app'])}' versionCode='{other(code)}' versionName='{other(v)}' platformBuildVersionName='16'" + rng.choice(["\n", "\r\n", ""])
        if rng.random() < .1: badging = badging.replace("name=", "xname=", 1)
        gradle = f"minSdk 24\n        versionCode {other(code)}\n        versionName \"{other(v)}\"\n"
        if rng.random() < .1: gradle = rng.choice([gradle.replace("versionCode ", "myversionCode 1\nversionCode "), gradle.replace("versionCode ", "x.versionCode "), gradle.replace("versionName", "versionNames"), ""])
        here = work / "k"; shutil.rmtree(here, ignore_errors=True)
        for t in ("a", "b"): put(here / t / "app.apk", "the app", rng.choice([0o644]) ); put(here / t / "aapt", '#!/bin/sh\n[ "$1 $2 $3" = "dump badging app.apk" ] || exit 9\ncat badging\n', 0o755); put(here / t / "badging", badging); put(here / t / "apps/web/android/app/build.gradle", gradle); put(here / t / "apps/server/Cargo.toml"); put(here / t / "own.gradle", gradle)
        args = rng.choice([["app.apk", "./aapt", "out", "own.gradle"]] * 9 + [["app.apk", "./aapt", "out/deep", "own.gradle"], ["app.apk"], ["app.apk", "./none", "out", "own.gradle"], ["app.apk", "./aapt", "out", "none"], ["none.apk", "./aapt", "out", "own.gradle"]])
        a, b = both([NODE, root / "script/stage_android_release.mjs", *args], [TOOLS, "stage-apk", *args], {}, (here / "a", here / "b"))
        a["files"], b["files"] = tree(here / "a"), tree(here / "b")
        f.case(a, b, ("ended", "said", "files"), about=f"{args} {badging!r} {gradle!r}")
    f.end()


# The versions in the source: version.mjs.

VERSIONED = {"server": "apps/server/Cargo.toml", "serverLock": "apps/server/Cargo.lock", "blood": "apps/server-blood/server/version.blood", "launcher": "apps/launcher/Cargo.toml", "launcherLock": "apps/launcher/Cargo.lock", "android": "apps/web/android/app/build.gradle", "ios": "apps/web/ios/App/App.xcodeproj/project.pbxproj"}


@family
def version(rng):
    f = Family("version.mjs"); here = work / "n"
    real = {k: (ROOT / p).read_text() for k, p in VERSIONED.items()}
    for turn in range(CASES * 4):
        if turn % 40 == 0:
            shutil.rmtree(here, ignore_errors=True)
            for t in ("a", "b"): (here / t / "script").mkdir(parents=True); [shutil.copyfile(ROOT / "script" / n, here / t / "script" / n) for n in ("version.mjs", "resolve_release.mjs")]
        s, app = rng.choice(["0.5.0", "1.2.3", "10.20.30", "0.5.0-dev", "0.5"]) if rng.random() < .4 else "0.5.0", rng.choice(["1.3.2", "1.3.2", "1.3.2", "2.0.99", "1.99.99", "garbage", "1.03.2", "2099.99.99"]); n = rng.choice([1, 1, 6, 98, 99, 100, 0, "x", "1.0"])
        if rng.random() < .3:
            texts = dict(real)   # The files as they are, with other numbers in them.
            for k, old in (("ios", r"(MARKETING_VERSION = )[^;]+"), ("android", r'(versionName ")[^"]+')): texts[k] = re.sub(old, lambda m: m[1] + app, texts[k])
        else:
            p = app.split("."); code = int(p[0]) * 1000000 + int(p[1]) * 10000 + int(p[2]) * 100 + (n if isinstance(n, int) else 0) if re.fullmatch(r"\d+\.\d+\.\d+", app) else 7
            other = lambda x: x if rng.random() < .96 else rng.choice(["0.4.17", "9.9.9", "3", 5])
            texts = {"server": f'[package]\nname = "operalibre-server"\nversion = "{other(s)}"\n\n[dependencies.foo]\nversion = "9.9.9"\n', "serverLock": f'[[package]]\nname = "a"\nversion = "1.0.0"\n\n[[package]]\nname = "operalibre-server"\nversion = "{other(s)}"\n',
                     "blood": f'namespace operalibre\n/// What it is.\npub const VERSION: str = "{other(s)}"\npub const MARK: str = "operalibre-blood-server/{other(s)}{rng.choice([";"] * 30 + ["", ";;", " ;"])}"\n',
                     "launcher": f'[package]\nname = "operalibre-launcher"\nversion = "{other(s)}"\n', "launcherLock": f'[[package]]\nname = "operalibre-launcher"\nversion = "{other(s)}"\n',
                     "android": f'        versionCode {other(code)}\n        versionName "{other(app)}"\n', "ios": "".join(f"CURRENT_PROJECT_VERSION = {other(n)};\nMARKETING_VERSION = {other(app)};\n" for _ in "ab")}
            if rng.random() < .15: k = rng.choice(list(texts)); texts[k] = rng.choice([texts[k].replace("\n", "\r\n"), texts[k].replace(" = ", "=").replace("versionC", "versionX"), texts[k] * 2, "", texts[k] + "é\n"])
        args = rng.choice([["check"], ["check"], ["set", "server", rng.choice(["0.5.1", "v0.5.1", "0.4.0", "1.2", "0.6.0-nightly.1", "vv1.2.3", "00.5.1", "", "0.5.0"])], ["set", "app", rng.choice(["1.4.0", "1.3.2", "1.3.3", "1.3.1", "1.100.0", "2100.0.0", "01.4.0", "v1.4.0", "1.4", "2.1.0", "1.10.0"])],
                           ["build"], ["build"], ["build", rng.choice(["2", "7", "99", "100", "1", "0", "abc", "2.5", "", " 8 ", "+9", "-1", "1e1", "0x10", "9007199254740993"])], ["build", "2", "3"], [], ["set"], ["set", "server"], ["other"], ["set", "other", "1.2.3"]])
        for t in ("a", "b"):
            for k, path in VERSIONED.items(): put(here / t / path, texts[k])
        half = rng.random() < .1   # The project's folder takes nothing, so what was put in place before it has to be taken back.
        if half: [(here / t / VERSIONED["ios"]).parent.chmod(0o555) for t in ("a", "b")]
        tags = "".join(t + "\n" for t in rng.sample(["0.5.1", "v0.5.1", "0.4.0", "v1.4.0", "nightly", "0.5.0"], rng.randrange(5)))
        a, b = both([NODE, "script/version.mjs", *args], [TOOLS, "version", *args], {}, (here / "a", here / "b"), {"tags": tags} if rng.random() < .9 else {})
        if half: [(here / t / VERSIONED["ios"]).parent.chmod(0o755) for t in ("a", "b")]
        a["files"], b["files"] = tree(here / "a"), tree(here / "b")
        for r in (a, b): r["notes"] = "" if r["ended"] else "\n".join(l for l in r["why"].split("\n") if l.startswith("Note:"))   # Before them may be what git said when it failed.
        f.case(a, b, ("ended", "said", "files", "notes"), about=f"{args} {'(folder takes nothing) ' if half else ''}{texts if len(str(texts)) < 2000 else [s, app, n]}",
               known={"numbers written as +9, 1e1 or 0x10, refused": lambda a, b: args[:1] == ["build"] and args[1:] in (["+9"], ["1e1"], ["0x10"]) and b["ended"],
                      "a build in the project that is no whole number, refused": lambda a, b: b["ended"] and "is not a whole number; fix the iOS project first" in b["why"],
                      "set server from a version that is none, which stopped the original": lambda a, b: args[:2] == ["set", "server"] and a["ended"] and "null" in a["why"] and not b["ended"] and not b["files"] == a["files"]})
    f.end()


# What is new: generate_release_notes.mjs. An API of our own answers both, by which one asked.

class Api(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"])); self.server.asked.append((self.path, {k: self.headers[k] for k in ("content-type", "x-api-key", "anthropic-version")}, body.decode("utf-8", "replace")))
        status, text = self.server.reply
        if status == 0: self.connection.close(); return
        self.send_response(status); self.send_header("content-length", str(len(text))); self.end_headers(); self.wfile.write(text)
    def log_message(self, *_): pass


@family
def notes(rng):
    f, root = Family("generate_release_notes.mjs"), work / "original"
    api = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Api); threading.Thread(target=api.serve_forever, daemon=True).start(); url = f"http://127.0.0.1:{api.server_port}"
    # The original knows only the real address.
    hook = put(work / "hook.mjs", f"const real = globalThis.fetch; globalThis.fetch = (url, init) => real(url.replace('https://api.anthropic.com', '{url}'), init);\n")
    subject = lambda: rng.choice(["Add Kobo export (#592)", "Fix (#12) and (#7)", "Plain", "Ünï 🎧 (#5)", "", " (#x)", "a" * 80, "(#007)", some_text(rng, 8).replace("\n", " ")])
    long = lambda n: rng.choice([some_text(rng), "p" * (n - 1) + "🎧x", "p" * n + "q", "\n\n a\n\n\nb \n" + some_text(rng), "(#99)", ""])
    for _ in range(CASES * 2):
        channel = rng.choice(["nightly", "stable", "stable", "", None, "weekly"] if rng.random() < .2 else ["nightly", "stable"]); tag = "0.5.1-nightly.20260927.12" if channel == "nightly" else "0.5.1"
        commits = [(f"{rng.randrange(16 ** 7):07x}", subject(), long(500)) for _ in range(rng.choice([0, 1, 2, 5, 50]))]
        merges = [rng.choice([f"Merge pull request #{rng.randrange(700)} from x/y", "Merge branch 'main'", "Merge (#8)"]) for _ in range(rng.choice([0, 1, 3]))]
        files = {"tags": rng.choice(["0.5.0\n", "0.5.0\n0.5.1-nightly.20260926.1\n", "", "v0.5.0\n"]), "history": "c t\n", "changes": "".join(f"{h}\x1f{s}\x1f{b}\n\x1e\n" for h, s, b in commits), "merges": "".join(m + "\n" for m in merges)}
        for t in ("0.5.0", "v0.5.0", "0.5.1-nightly.20260926.1"):
            for k, v in (("^{commit}", "c"), ("^{tree}", "t")): files["rev/" + re.sub(r"[^a-zA-Z0-9.]", "_", t + k)] = v
        for n in {int(n) for n in re.findall(r"#(\d+)", files["changes"] + files["merges"])}:
            if rng.random() < .8: files[key_of(f"repos/o/r/pulls/{n}")] = rng.choice([json.dumps({"title": rng.choice([f" Title {n} ", None, "é"]), "body": rng.choice([long(1200), None]), "labels": rng.choice([[], [{"name": "bug"}, {"name": " a b "}], [{"name": ""}, {}, None], None, "x"])}, ensure_ascii=rng.random() < .5)] * 9 + ["{"])
        text = lambda: rng.choice(["- One. (#1)", some_text(rng), "  \n"]); good = {"content": [{"type": "text", "text": text()} for _ in range(rng.randrange(3))] + rng.choice([[], [{"type": "tool_use", "text": "no"}, None, {"type": "text"}, {"type": "text", "text": 5}]])}
        api.reply = rng.choice([(200, json.dumps(good).encode())] * 6 + [(529, b"overloaded"), (500, ("é" * 400).encode()), (400, b""), (200, b"{}"), (200, b"nothing"), (0, b"")]); api.asked = []
        footer = rng.choice([None, "## Downloads\n\nHere.\n\n", " \n", "x"]); (root / "release/RELEASE_NOTES.md").unlink(missing_ok=True)
        if footer is not None: put(root / "release/RELEASE_NOTES.md", footer)
        env = {"RELEASE_CHANNEL": channel, "RELEASE_TAG": tag, "STABLE_TAG": rng.choice(["0.5.0", None]), "GITHUB_REPOSITORY": rng.choice(["o/r"] * 9 + [""]), "RELEASE_DESCRIPTION": rng.choice(["", "", "", None, "  By hand. \n"]), "ANTHROPIC_API_KEY": rng.choice(["key", "key", " key ", "", None])}
        for k in ("ANTHROPIC_MODEL", "ANTHROPIC_STABLE_MODEL", "ANTHROPIC_NIGHTLY_MODEL"): env[k] = rng.choice([None, None, "", f" {k[10:].lower()} "])
        a, b = both([NODE, "--import", hook, root / "script/generate_release_notes.mjs"], [TOOLS, "release-notes"], {**env, "ANTHROPIC_BASE_URL": url}, root, files, rng.randrange(1, 12) if rng.random() < .1 else "")
        half = len(api.asked) // 2; same = lambda x: [(p, h, json.loads(t)) for p, h, t in x]
        a["request"], b["request"] = (same(api.asked[:half]), same(api.asked[half:])) if len(api.asked) % 2 == 0 else (api.asked, "another number of requests")
        warned = lambda r: re.sub(r"generation failed \(.*\); falling", "generation failed (...); falling", r["why"], flags=re.S) if not r["ended"] and "HTTP" not in r["why"] else r["why"] if not r["ended"] else ""
        a["warned"], b["warned"] = warned(a), warned(b)
        whole = lambda x: json.loads(re.sub(r"\\ud83c(?!\\udfa7)", "", json.dumps(x)))
        f.case(a, b, ("ended", "said", "asked", "request", "warned"), about=f"{env} {files}"[:1500], known={"without half a sign where a text was cut": lambda a, b: a["said"] == b["said"] and a["warned"] == b["warned"] and whole(a["request"]) == json.loads(json.dumps(b["request"]))})
    api.shutdown(); f.end()
    ours = [p for p in (ROOT / "release").glob("RELEASE_NOTES.md")]
    shutil.copyfile(ours[0], root / "release/RELEASE_NOTES.md") if ours else None


@family
def https(rng):
    """The one request that goes out, as it does there: the real address, its name in a certificate, and roots of our own. In a network of its own, where
    that name has a public address, since the program talks to no private one there."""
    if not shutil.which("openssl") or subprocess.run(["unshare", "-rmn", "true"], capture_output=True).returncode: print("     https: left out, it needs openssl and unshare"); return
    here = work / "https"; here.mkdir(); ssl = lambda *a: subprocess.run(["openssl", *a], cwd=here, check=True, capture_output=True)
    ssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", "ca.key", "-out", "ca.crt", "-days", "2", "-subj", "/CN=made up", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign")
    for name, host in (("right", "api.anthropic.com"), ("wrong", "example.com")):
        ssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", f"{name}.key", "-out", f"{name}.csr", "-subj", f"/CN={host}"); put(here / f"{name}.ext", f"subjectAltName=DNS:{host}\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n")
        ssl("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.crt", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-out", f"{name}.crt", "-extfile", f"{name}.ext")
    put(here / "hosts", "127.0.0.1 localhost\n203.1.113.7 api.anthropic.com\n"); put(here / "world/tags", "0.5.0\n"); put(here / "world/changes", "abc\x1fOne\x1f\x1e\n"); put(here / "world/merges"); put(here / "world/history", "c t\n")
    for k, v in (("_commit_", "c"), ("_tree_", "t")): put(here / f"world/rev/0.5.0_{k}", v)
    put(here / "api.py", """import http.server, ssl, sys
class A(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"])); good = self.path == "/v1/messages" and self.headers["x-api-key"] == "key" and self.headers["host"] == "api.anthropic.com"
        text = b'{"content":[{"type":"text","text":"Written over HTTPS."}]}' if good else b"{}"; self.send_response(200); self.send_header("content-length", str(len(text))); self.end_headers(); self.wfile.write(text)
    def log_message(self, *_): pass
s = http.server.HTTPServer(("203.1.113.7", 443), A); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(sys.argv[1] + ".crt", sys.argv[1] + ".key"); s.socket = c.wrap_socket(s.socket, server_side=True); print("up", flush=True); s.serve_forever()""")
    inside = 'ip link set lo up && ip addr add 203.1.113.7/32 dev lo && mount --bind hosts /etc/hosts && { [ "$2" = no ] || mount --bind ca.crt "$(readlink -f /etc/ssl/certs/ca-certificates.crt)"; } && { %s -I api.py "$1" > up & p=$!; until [ -s up ]; do sleep .05; done; "$3" release-notes; kill $p; }' % sys.executable
    for certificate, known, good in (("right", "yes", True), ("wrong", "yes", False), ("right", "no", False)):
        (here / "up").unlink(missing_ok=True)
        done = subprocess.run(["unshare", "-rmn", "sh", "-c", inside, "sh", certificate, known, TOOLS], cwd=here, capture_output=True, text=True, timeout=120,
                              env={**clean, "PATH": f"{fakes}:{clean['PATH']}", "WORLD": str(here / "world"), "RELEASE_CHANNEL": "stable", "RELEASE_TAG": "0.5.1", "GITHUB_REPOSITORY": "o/r", "ANTHROPIC_API_KEY": "key"})
        right = done.returncode == 0 and "- One (`abc`)" in done.stdout and ("Written over HTTPS." in done.stdout and not done.stderr if good else "Written" not in done.stdout and "Tls" in done.stderr and "key" not in done.stderr.split("Tls")[0])
        note(f"release notes over HTTPS, {certificate} certificate, {'known' if known == 'yes' else 'unknown'} root", right, "" if right else done.stdout + done.stderr)


# Parts of the apps. `cargo`, `rustup` and `npm` take down what they are asked, and with which settings.

BUILD = r"""#!/bin/sh
me=${0##*/}; { printf '%s\037' "$me" "$PWD" "$@"; env | grep -E '^(RUSTC|CARGO_TARGET_|OPERALIBRE_|PERF_)' | sort | tr '\n' '\037'; printf '\036'; } >> "$WORLD/asked"
n=$(cat "$WORLD/n" 2>/dev/null || echo 0); n=$((n + 1)); echo $n > "$WORLD/n"; [ "$n" = "$FAIL_AT" ] && exit 3
case "$me $1" in
  "rustup which") echo "$FAKES/$2";; "rustc --print") echo "$TARGET_LIB";; "rustup target") ;; "npm run") ;; "npm test") ;; "python3 "*) ;; "cargo test") ;;
  "cargo rustc") while [ "$1" != --target ]; do shift; done; mkdir -p "target/$2/release"; echo "made for $2" > "target/$2/release/liboperalibre_gift_archive.so";;
  "cargo build") mkdir -p target/wasm32-unknown-unknown/release; cp "$WORLD/wasm" target/wasm32-unknown-unknown/release/m4b_chapters.wasm;;
  "rustc --version") echo "rustc 1.99.0 (made up)";; *) echo "nobody expected $me $*" >&2; exit 99;;
esac
"""


@family
def builds(rng):
    f = Family("build_*.mjs, gift_broker_modules.mjs and file-picker/patch.mjs")
    for tool in ("cargo", "rustup", "rustc", "npm"): put(fakes / tool, BUILD, 0o755)
    base = work / "base"
    if not base.exists():
        for part in ("script", "share-broker", "crates/m4b-chapters", "apps/server/src/share_broker_worker.json"):
            (base / part).parent.mkdir(parents=True, exist_ok=True); (shutil.copytree if (ROOT / part).is_dir() else shutil.copyfile)(ROOT / part, base / part, **({"ignore": shutil.ignore_patterns("node_modules", "target")} if (ROOT / part).is_dir() else {}))
        put(base / "apps/server/Cargo.toml"); (base / "crates/gift-archive").mkdir(parents=True); (base / "apps/web").mkdir(parents=True, exist_ok=True)
        # The compiler of the real checkout is slow; what matters is what is made of its output.
        put(base / "node_modules/typescript/bin/tsc", """const fs = require("fs"), at = process.argv.indexOf("--outDir"), out = process.argv[at + 1];
if (process.argv[2] !== "-p" || !process.argv[3].endsWith("share-broker/tsconfig.test.json")) process.exit(9);
for (const [name, text] of Object.entries(JSON.parse(fs.readFileSync(process.env.WORLD + "/modules", "utf8")))) fs.writeFileSync(out + "/" + name, text);
fs.appendFileSync(process.env.WORLD + "/asked", "tsc\\x1f\\x1e"); if (process.env.FAIL_AT) process.exit(2);""")
    for turn in range(CASES):
        here = work / "u"; shutil.rmtree(here, ignore_errors=True)
        for t in ("a", "b"): shutil.copytree(base, here / t, symlinks=True)
        env = {"FAKES": str(fakes), "TARGET_LIB": str(here / rng.choice(["a", "none"]))}; files = {"wasm": "wasm " + some_text(rng), "modules": json.dumps({n: some_text(rng) for n in rng.sample(["index.js", "index.js.map", "a.js", "Z.js", "ü.js", "b.mjs"], rng.randrange(7))})}
        fail = rng.randrange(1, 9) if rng.random() < .2 else ""; job = rng.choice(["packaged-web", "chapter-reader", "chapter-reader", "gift-broker", "gift-broker", "gift-android", "file-picker", "file-picker"]); args = []
        script = {"packaged-web": "build_packaged_web.mjs", "chapter-reader": "build_chapter_reader.mjs", "gift-broker": "gift_broker_modules.mjs", "gift-android": "build_gift_android.mjs", "file-picker": "file-picker/patch.mjs"}[job]
        if job == "packaged-web": env["OPERALIBRE_PACKAGED_BUILD"] = rng.choice([None, "0"])
        if job == "gift-android":
            kit = rng.choice(["linux-x86_64"] * 9 + ["darwin-x86_64"]); [(here / t / "ndk/toolchains/llvm/prebuilt" / kit).mkdir(parents=True) for t in ("a", "b")]
            args = [str(here / "a/ndk"), "made"]
        if job == "gift-broker":
            if rng.random() < .3: args = ["--check"]
            if rng.random() < .2: text = rng.choice(['name="x"\ncompatibility_date\t= "2026-01-01" # y\n', "name = ''\n", 'xname = "a"\nname = "b"\n', 'name = "a"\ncompatibility_date = "1"\nname = "c"\n', 'name = "a\r\ncompatibility_date = "1"\r\n']); [put(here / t / "share-broker/wrangler.toml", text) for t in ("a", "b")]
        if job == "chapter-reader" and rng.random() < .5:
            text = some_text(rng); [put(here / t / "crates/m4b-chapters/src" / n, text) for t in ("a", "b") for n in ("z.rs", "deep/é.rs", "Z.rs", "deep.rs")]
        if job == "file-picker":
            picker = "node_modules/@capawesome/capacitor-file-picker"; text = {"package.json": json.dumps({"name": "@capawesome/capacitor-file-picker", "version": rng.choice(["8.1.1"] * 9 + ["8.2.0"])}), "Package.swift": rng.choice(['a path: "ios/Plugin") b'] * 6 + ['path: "ios/Plugin") path: "ios/Plugin")', "", 'path: "ios/Plugin",\n            resources: [.process("PrivacyInfo.xcprivacy")])']),
                    "CapawesomeCapacitorFilePicker.podspec": rng.choice(["  s.ios.deployment_target = '15.0'\n"] * 9 + ["changed"]), "ios/Plugin/a.swift": "x"}
            if rng.random() < .3: text["ios/Plugin/PrivacyInfo.xcprivacy"] = rng.choice([(ROOT / "script/file-picker/PrivacyInfo.xcprivacy").read_text(), "another"])
            if rng.random() < .1: text.pop(rng.choice(list(text)))
            [put(here / t / picker / n, x) for t in ("a", "b") for n, x in text.items()]
        twice = []
        for go in range(2 if rng.random() < .4 else 1):   # The second time there is less to do.
            a, b = both([NODE, f"script/{script}", *args], [TOOLS, job, *args], env, (here / "a", here / "b"), files, fail)
            for r, t in ((a, "a"), (b, "b")): r["asked"] = [[w.replace(str(here / t), "ROOT") for w in c] for c in r["asked"]]; r["files"] = tree(here / t)
            if job == "gift-android": [c.__setitem__(slice(None), [w.replace("ROOT/ndk", str(here / "a/ndk")) for w in c]) for r in (a, b) for c in r["asked"]]
            f.case(a, b, ("ended", "asked", "files"), about=f"{job} {args} {files} fails at {fail}",
                   known={"a broker's name that goes on in the next line, refused": lambda a, b: job == "gift-broker" and b["ended"] and "has no name" in b["why"] and 'name = "a\r\n' in (here / "b/share-broker/wrangler.toml").read_bytes().decode()})
    f.end(); left = [p for p in pathlib.Path(tempfile.gettempdir()).glob("operalibre-broker*")]
    note("they leave nothing behind", not left, left or "")


# What a Mac has, for the scripts that build the apps and run their tests. The simulator is called UDID-1, and whoever holds the app's port is a `sleep`.
MAC = r"""#!/bin/sh
me=${0##*/}; [ "$me" = python3 ] && { shift; exec "$PYTHON" "$(pwd -P)/script/performance/ios.py" "$@"; }
{ printf '%s\037' "$me" "$(pwd -P)" "$@"; env | grep -E '^(OPERALIBRE_|IOS_|PATH=.*/bin:.*cargo)' | sort | tr '\n' '\037'; printf '\036'; } >> "$WORLD/asked"
n=$(cat "$WORLD/n" 2>/dev/null || echo 0); n=$((n + 1)); echo $n > "$WORLD/n"; [ "$n" = "$FAIL_AT" ] && exit 3
last() { for a; do x=$a; done; printf %s "$x"; }
case "$me $1 $2" in
  "xcrun --sdk "*) cat "$WORLD/kit";; "xcrun simctl list") cat "$WORLD/runtimes";; "xcrun simctl create") echo UDID-1;; "xcrun xcresulttool get") echo "{\"$4\": [1, \"é\"]}";;
  "xcodebuild -version "*) echo "Xcode 99";;
  "xcodebuild -project "*) [ -z "$SLOW" ] || { touch "$WORLD/building"; exec sleep 30; };;
  "swift build --show-bin-path") echo "$WORLD/bin";;
  "swiftc "*) printf '#!/bin/sh\nprintf "tests\\037\\036" >> "$WORLD/asked"; exit "$(cat "$WORLD/tests")"\n' > "$(last "$@")"; chmod +x "$(last "$@")";;
  "lsof "*) [ -s "$WORLD/pid" ] || exit 1; cat "$WORLD/pid";;
  "ps "*) cat "$WORLD/comm";;
  "open "*) cp "$WORLD/opened" "$WORLD/pid"; mv "$WORLD/own" "$WORLD/comm";;
  "curl "*) [ -s "$WORLD/pid" ] || exit 7;;
  "plutil "*) exec "$PYTHON" -c 'import plistlib, sys; v = plistlib.load(open(sys.argv[2], "rb"))[sys.argv[1]]; assert v is True or v is False; print(str(v).lower())' "$2" "$(last "$@")" 2>/dev/null;;
esac
"""
MACS = ("npm", "npx", "xcodebuild", "xcrun", "codesign", "swift", "swiftc", "lsof", "ps", "open", "log", "lldb", "curl", "plutil", "rustup", "cargo")
HEX = re.compile(r"(?<=-)([0-9a-f]{32}|[0-9a-f]{8})\b")


def a_mac_checkout(at):
    """What the scripts read of a checkout, with the paths of a Mac's own programs taken out, so that the stand-ins are found."""
    shutil.copytree(ROOT / "script", at / "script", ignore=shutil.ignore_patterns("follow-along", "testenv", "__pycache__")); put(at / "apps/server/Cargo.toml", '[package]\nname = "x"\nversion = "1.2.3-dev"\n')
    for name in ("build_and_run.sh", "check_ios_export_compliance.sh"): put(at / "script" / name, re.sub(r"/usr/s?bin/(lsof|open|log|curl|plutil)", r"\1", (at / "script" / name).read_text()), 0o755)
    put(at / "apps/web/ios/App/CapApp-SPM/Package.swift", (ROOT / "apps/web/ios/App/CapApp-SPM/Package.swift").read_text()); put(at / "apps/web/android/gradlew", MAC, 0o755)
    put(at / "apps/web/dist/index.html", "<p>"); put(at / "apps/web/dist/assets/é.js", "1"); put(at / "apps/web/ios/App/App/Assets.xcassets/AppIcon.appiconset/AppIcon-512@2x.png", "icon"); return at


def some_systems(rng):
    versions = [rng.choice(["18.5", "18.5", "18.5.1", "18.10", "18.4", "26.2", "26.2.1", "27.0"]) for _ in range(rng.randrange(6))]
    phones = [{"name": n, "identifier": "com.apple." + n.replace(" ", "-")} for n in rng.sample(["iPad Air", "iPhone 17", "iPhone 16e", "Apple TV"], 4)]
    return json.dumps({"runtimes": [{"identifier": f"com.apple.CoreSimulator.SimRuntime.{rng.choice(['iOS'] * 5 + ['tvOS'])}-{v.replace('.', '-')}-{i}", "version": v, "supportedDeviceTypes": phones, **rng.choice([{"isAvailable": True}] * 6 + [{"isAvailable": False}, {}])} for i, v in enumerate(versions)]})


def both_macs(rng, old, new, env, at, files, fail, home):
    """`both` for two checkouts, with everything told apart by nothing but where it is."""
    results = []
    for who, command in (("a", old), ("b", new)):
        here = at / who; w = world({**files, "own": f"{here / 'dist/OperaLibre.app/Contents/MacOS/OperaLibre'}\n", "bin/OperaLibre": "program"}); (w / "bin/OperaLibre").chmod(0o755); held = None
        if home:
            held = int(subprocess.run(["sh", "-c", "sleep 30 >/dev/null 2>&1 & echo $!"], capture_output=True, text=True).stdout); put(w / "pid", f"{held}\n"); own = home == "own"; put(w / "comm", (w / "own").read_text() if own else "/Applications/OperaLibre.app/Contents/MacOS/OperaLibre\n")
            if own: (here / "dist/OperaLibre.app/Contents/MacOS").mkdir(parents=True, exist_ok=True)
        full = {**clean, "PATH": f"{fakes}:{clean['PATH']}", "WORLD": str(w), "FAIL_AT": str(fail), "PYTHON": sys.executable, "PYTHONDONTWRITEBYTECODE": "1", **{k: v.replace("HERE", str(here)) for k, v in env.items() if v is not None}}
        done = subprocess.run([c.replace("HERE", str(here)) for c in command], cwd=here, env=full, capture_output=True, timeout=60)
        flat = lambda t: HEX.sub("DRAWN", re.sub(r"/tmp/(ol-manager-|operalibre-downloads-)\w+", "/tmp/OWN", t.replace(str(here), "ROOT").replace(str(w), "WORLD").replace(str(held), "HELD") if held else t.replace(str(here), "ROOT").replace(str(w), "WORLD")))
        left = {str(p.relative_to(here)): (oct(p.stat().st_mode & 0o777), None if p.is_dir() else flat(p.read_text())) for p in here.rglob("*") if p.relative_to(here).parts[0] in ("output", "dist")}
        alive = held and os.path.exists(f"/proc/{held}"); results.append({"ended": done.returncode != 0, "code": done.returncode, "said": flat(done.stdout.decode()), "why": done.stderr.decode(), "asked": [flat(c).split("\037")[:-1] for c in (w / "asked").read_text().split("\036")[:-1]] if (w / "asked").exists() else [], "files": left, "alive": bool(alive)})
        if alive: os.kill(held, 9)
        shutil.rmtree(w)
    return results


@family
def apple(rng):
    f = Family("the apps' builds and their tests on a Mac")
    for tool in MACS: put(fakes / tool, MAC, 0o755)
    base = a_mac_checkout(work / "mac")
    KEY_ = "ITSAppUsesNonExemptEncryption"
    for _ in range(CASES):
        at = work / "m"; shutil.rmtree(at, ignore_errors=True); [shutil.copytree(base, at / t) for t in ("a", "b")]; env, files, held = {}, {"kit": rng.choice(["18.5", "18.5", "26.2", "27.0", "18.5.1"]) + "\n", "runtimes": some_systems(rng), "tests": rng.choice("0001"), "opened": "77\n"}, ""
        fail = rng.randrange(1, 9) if rng.random() < .25 else ""; job = rng.choice(["android", "ios", "mac", "mac", "gift", "compliance", "native", "tabs", "artwork", "downloads", "performance"]); mode = rng.choice([[], ["debug"], ["--debug"], ["release"], ["--release"], ["other"]])
        if rng.random() < .3: env["IOS_SIMULATOR_SPM_CACHE"] = "/somewhere/spm"
        given = rng.choice([[], [], [], ["UDID-9"], ["a", "b"]])
        if job in ("android", "ios"): old, new = ["bash", f"script/build_{job}.sh", *mode], ["app", job, *mode]
        elif job == "mac":
            mode = rng.choice([[], ["run"], ["--debug"], ["debug"], ["--logs"], ["logs"], ["--telemetry"], ["telemetry"], ["--verify"], ["verify"], ["verify"], ["other"]]); old, new = ["bash", "script/build_and_run.sh", *mode], ["app", "mac", *mode]; held = rng.choice(["", "", "own", "other"])
            text = rng.choice(['version = "1.2.3"\n', 'version = "0.5.1-nightly.4"\nversion = "9.9.9"\n', 'a = 1\nversion = "1.2"\n', ""] + ['version = "10.0.1"\n'] * 6); [put(at / t / "apps/server/Cargo.toml", text) for t in ("a", "b")]
            if rng.random() < .5: [put(at / t / "apps/macos/Resources/OperaLibre.icns", "icns") for t in ("a", "b")]
            if rng.random() < .3: [put(at / t / "dist/OperaLibre.app/Contents/old", "x") for t in ("a", "b")]
            if fail: fail = rng.choice([fail, ""])
        elif job == "gift":
            env |= {"SRCROOT": "HERE/apps/web/ios/App", "ARCHS": rng.choice(["arm64", "arm64 x86_64", "x86_64", "i386"]), "PLATFORM_NAME": rng.choice(["iphonesimulator", "iphonesimulator", "iphoneos"]), "TARGET_TEMP_DIR": "HERE/temp dir", "BUILT_PRODUCTS_DIR": "HERE/built", "HOME": "HERE", "CARGO_HOME": rng.choice([None, "HERE/rust", ""])}; old, new = ["bash", "script/build_gift_ios.sh"], ["gift-ios"]
        elif job == "compliance":
            import plistlib
            about = rng.choice([{KEY_: False}, {KEY_: False}, {KEY_: True}, {KEY_: "false"}, {}]); kind = rng.choice([plistlib.FMT_XML, plistlib.FMT_BINARY]); [put(at / t / "a b.plist", plistlib.dumps(about, fmt=kind)) for t in ("a", "b")]
            name = rng.choice([["a b.plist"]] * 9 + [["none"], []]); old, new = ["sh", "script/check_ios_export_compliance.sh", *name], ["export-compliance", *name]
        elif job == "performance":
            fail = rng.randrange(1, 2 if given else 5) if fail else ""   # The last steps are in another order: the results are read when the simulator is gone.
            env |= {"PERF_OUTPUT_DIR": rng.choice([None, "HERE/output/elsewhere"]), "PERF_IOS_DEVICE_TYPE": rng.choice([None, None, "com.apple.this"])}; old, new = [sys.executable, "script/performance/ios.py", *given], ["performance", "ios", *given]
        else:
            if job == "downloads": given = []
            script = {"native": "test_ios_native", "tabs": "test_native_tabs", "artwork": "test_car_artwork", "downloads": "test_background_download_manager"}[job]; old, new = [sys.executable, f"script/{script}.py", *given], ["ios-tests", job, *given]
        a, b = both_macs(rng, old, [TOOLS, *new], env, at, files, fail, held)
        if job == "performance" and not a["ended"]: a["asked"].sort(); b["asked"].sort()
        a["asked"] = [c for c in a["asked"] if c[:1] != ["ps"] or c[5] != ""]   # It also asks for the name of nobody.
        f.case(a, b, ("ended", "said", "asked", "files", "alive"), about=f"{new} fails at {fail}, port {held or 'free'}")
    f.end()
    # Ctrl-C and an end by the system take the simulator away as well.
    good = []
    for sign, group in ((signal.SIGINT, True), (signal.SIGTERM, False), (signal.SIGTERM, True)):
        at = work / "m"; shutil.rmtree(at, ignore_errors=True); shutil.copytree(base, at / "b"); w = world({"kit": "18.5\n", "runtimes": json.dumps({"runtimes": [{"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-18-5", "version": "18.5", "isAvailable": True, "supportedDeviceTypes": [{"name": "iPhone 17", "identifier": "x"}]}]})})
        p = subprocess.Popen([TOOLS, "ios-tests", "native"], cwd=at / "b", env={**clean, "PATH": f"{fakes}:{clean['PATH']}", "WORLD": str(w), "FAIL_AT": "", "SLOW": "1"}, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, start_new_session=True); began = time.time()
        while not (w / "building").exists() and time.time() < began + 10: time.sleep(.02)
        began = time.time(); (os.killpg if group else os.kill)(p.pid, sign); why = p.communicate(timeout=60)[1].decode(); asked = [c.split("\037") for c in (w / "asked").read_text().split("\036")[:-1]]; good.append((time.time() - began < 3, p.returncode, asked[-2][2:5], asked[-1][2:5], why))
    note("a simulator that was made is taken away when the tests are stopped", all(g[0] and g[1] == 1 and g[2] == ["simctl", "shutdown", "UDID-1"] and g[3] == ["simctl", "delete", "UDID-1"] for g in good), good)


@family
def performance(rng):
    f, root = Family("performance/run.mjs and compare.mjs"), work / "original"
    for tool in ("cargo", "rustup", "rustc", "npm"): put(fakes / tool, BUILD, 0o755)
    for tool in ("python3", "xcrun", "xcodebuild"): put(fakes / tool, MAC, 0o755)
    here, mac = work / "f", a_mac_checkout(work / "mac-too")
    for _ in range(CASES // 2):
        shutil.rmtree(here, ignore_errors=True)
        for t in ("a", "b"): put(here / t / "apps/server/Cargo.toml"); put(here / t / "node_modules/@playwright/test/package.json", '{"version":"1.64.1"}'); [shutil.copytree(mac / p, here / t / p) for p in ("script", "apps/web")]
        args = rng.choice([[], ["portable"], ["web"], ["server"], ["ios"], ["all"], ["other"]]) + ["--label", rng.choice(["x", "a.b-C_9", "a"] * 3 + [".x", "a b", "", "é", "../x"])]
        if rng.random() < .1: args = rng.choice([args[:-1], args + ["y"], ["--label", "x"], ["web", "-l", "x"]])
        if rng.random() < .1: [(here / t / "output/performance/runs/x").mkdir(parents=True) for t in ("a", "b")]
        fail = rng.randrange(1, 7) if rng.random() < .3 else ""; revision = rng.choice(["a" * 40] * 8 + ["b" * 64, "A" * 40, "a" * 39, "a" * 65])
        env = {"PERF_BOOKS": rng.choice([None, "web=1,server=2"]), "PYTHON": sys.executable, "PYTHONDONTWRITEBYTECODE": "1"}; systems = some_systems(rng)
        a, b = both([NODE, "script/performance/run.mjs", *args], [TOOLS, "performance", "run", *args], env, (here / "a", here / "b"), {"rev/HEAD": revision, "rev/rev_parse": revision, "kit": "26.2\n", "runtimes": systems}, "")
        for r, t in ((a, "a"), (b, "b")):
            r["asked"] = [[w.replace(str(here / t), "ROOT") for w in c if not c[:2] == ["git", "-C"] or w not in ("-C", str(here / t))] for c in r["asked"]]
            reports = list((here / t).glob("output/performance/runs/*/run.json")); r["report"] = json.loads(reports[0].read_text()) if reports else None; r["names"] = sorted(str(p.relative_to(here / t)) for p in (here / t / "output").rglob("*")) if (here / t / "output").exists() else []
            for k in ("startedAt", "completedAt"):
                if r["report"] and k in r["report"]: r["report"][k] = bool(re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z", r["report"][k]))
            flat = lambda x: HEX.sub("DRAWN", x.replace(str(here / t), "ROOT")); r["asked"] = sorted([flat(w) for w in c] for c in r["asked"]); r["names"] = [flat(x) for x in r["names"]]
            r["said"] = flat(r["said"]).replace("python3 script/performance/ios.py", "tools performance ios"); r["order"] = list(r["report"] or [])
        if a["ended"] and b["ended"]: a["asked"] = b["asked"] = []
        f.case(a, b, ("ended", "said", "asked", "report", "order", "names"), about=f"{args} {revision[:3]}{len(revision)}",
               known={"without the empty folder a refused run left": lambda a, b: a["ended"] and b["ended"] and "Cannot record source revision" in a["why"] and len(b["names"]) < len(a["names"])})
    number = lambda: rng.choice([rng.random() * 1000, rng.randrange(100), 0, 0.0005, 1.0005, 2.5, 1e-7, 12345.6785, -3.25])
    for _ in range(CASES * 2):
        shutil.rmtree(here, ignore_errors=True); base = {k: k for k in ("platform", "arch", "os", "cpu", "node", "rust", "books", "playwright", "xcode")}
        if rng.random() < .5: base["xcode"] = None
        for t in ("a", "b"):
            run = {**base, "completedAt": "2026-01-01", "checks": {"web": "passed", "server": "passed"}}
            if rng.random() < .05: run[rng.choice(list(base))] = rng.choice(["other", None, 5])
            if rng.random() < .05: run.update(rng.choice([{"completedAt": ""}, {"checks": {}}, {"checks": {"web": "failed"}}]))
            if rng.random() < .03: run.pop(rng.choice(list(run)))
            put(here / t / "run.json", json.dumps(run))
            if rng.random() < .8: put(here / t / "server.json", json.dumps({"books": rng.choice([200, 200, "200", 10]), "measurements": [{"scenario": s, "medianMs": number(), "p95Ms": number()} for s in rng.sample(["library", "séarch", "a b", "library2"], rng.randrange(5))]}))
            if rng.random() < .7:
                data = lambda i: {"books": 1000, "project": rng.choice(["chromium", "webkit"]), "firstRowsMs": number(), **({"playToClockMs": number()} if rng.random() < .5 else {}), "searchTimesMs": [number() for _ in range(rng.choice([6, 6, 5, 4]))], "playbackFramesMs": [number() for _ in range(rng.choice([0, 1, 19, 20, 21, 100]))]}
                attached = lambda i: put(here / t / f"m{i}.json", json.dumps(data(i))) and {"name": "measurements", "path": str(here / t / f"m{i}.json")} if rng.random() < .3 else {"name": rng.choice(["measurements"] * 5 + ["trace"]), "body": base64.b64encode(json.dumps(data(i)).encode()).decode()}
                suite = lambda deep: {"specs": [{"tests": [{"results": [{"attachments": [attached(i) for i in range(rng.randrange(3))]}, {}]}]} for _ in range(rng.randrange(3))], **({"suites": [suite(deep - 1)]} if deep else {})}
                put(here / t / "browser-results.json", json.dumps(suite(2)))
            if rng.random() < .5:
                put(here / t / "ios/summary.json", json.dumps({"devicesAndConfigurations": [{"device": {"modelName": rng.choice(["iPhone"] * 9 + ["iPad"]), "osVersion": "26.2", "architecture": "arm64"}}]}))
                put(here / t / "ios/metrics.json", json.dumps([{"testIdentifier": f"T/{i}", "testRuns": [{"metrics": [{"displayName": n, "unitOfMeasurement": "s", "measurements": [number() for _ in range(rng.randrange(1, 6))]} for n in ("Clock", "Memory")]}]} for i in range(rng.randrange(3))]))
        args = rng.choice([[here / "a", here / "b"]] * 20 + [[here / "a"], [here / "a", here / "none"]])
        a, b = both([NODE, root / "script/performance/compare.mjs", *args], [TOOLS, "performance", "compare", *args], {}, root)
        f.case(a, b, ("ended", "said"), about="comparing")
    f.end()


@family
def addon(rng):
    """package_addon.py: a stand-in for the recogniser that is a small script, and the same archive but for how hard it was pressed."""
    f = Family("package_addon.py"); here = work / "z"; root = work / "addon"
    for part in ("ADDON.json", "notices", "tools/package_addon.py"): (root / "addons/readalong-sync-blood" / part).parent.mkdir(parents=True, exist_ok=True); (shutil.copytree if (ROOT / "addons/readalong-sync-blood" / part).is_dir() else shutil.copyfile)(ROOT / "addons/readalong-sync-blood" / part, root / "addons/readalong-sync-blood" / part, **({"dirs_exist_ok": True} if "." not in part else {}))
    put(root / "apps/server/Cargo.toml")
    for _ in range(CASES // 2):
        shutil.rmtree(here, ignore_errors=True)
        bad = rng.choice([""] * 6 + ["verify", "check", "fetch"])
        program = put(here / "in/program", f'#!/bin/sh\n[ "$HOME" != "{os.environ.get("HOME")}" ] || exit 8\n[ "$1" = "{bad}" ] && {{ echo "no $1" >&2; exit 1; }}\n[ "$1" = fetch ] && for n in encoder.int8.onnx decoder.int8.onnx joiner.int8.onnx tokens.txt; do echo "$n" > "$3/$2/$n"; done\nexit 0\n', 0o700)
        quick = put(here / "in/quick", os.urandom(3000), 0o600)
        for n, d in (("ffmpeg", "#!/bin/sh\nexit 0\n"), ("ffmpeg.LICENSE", "l" * 5000), ("ffmpeg.README", "")): put(here / "in/ffmpeg" / n, d, rng.choice([0o755, 0o600]))
        for n in ("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"): put(here / "in/models/parakeet-tdt-110m" / n, os.urandom(2000) * 5)
        options = {"program": program, "ffmpeg": here / "in/ffmpeg", "license": ROOT / "LICENSE.md", "version": rng.choice(["2.0.0", "2.0.0", "2.0.0-beta.1", "10.0.1", "2.0", "02.0.0", "2.0.0-", "2.0.0-a_b"]), "platform": rng.choice(["linux-x64"] * 9 + ["linux-arm64", "windows-x64"]), "output": "out/operalibre-readalong-sync"}
        if rng.random() < .9: options["quick"] = quick
        if rng.random() < .6: options["models"] = here / "in/models"
        if rng.random() < .8: options["archive"] = "made/addon.zip"
        if rng.random() < .1: options[rng.choice(["program", "ffmpeg", "license", "models"])] = here / "none"
        if rng.random() < .05: options.pop(rng.choice(["program", "version"]))
        both_there = rng.choice([None] * 12 + ["out/operalibre-readalong-sync", "made/addon.zip"]); [put(here / t / both_there, "x") for t in ("a", "b") if both_there]
        args = [str(x) for k, v in options.items() for x in (f"--{k}", v)]; ends = []
        for t, command in (("a", [sys.executable, root / "addons/readalong-sync-blood/tools/package_addon.py", *args]), ("b", [TOOLS, "package-addon", *args])):
            (here / t).mkdir(exist_ok=True); put(here / t / "apps/server/Cargo.toml"); shutil.copytree(root / "addons", here / t / "addons")
            done = subprocess.run(command, cwd=here / t, env=clean, capture_output=True, text=True); archive = here / t / "made/addon.zip"; packed = None
            if archive.exists() and both_there is None:
                with zipfile.ZipFile(archive) as z: packed = [(i.filename, i.date_time, i.external_attr, i.create_system, i.compress_type, i.CRC, i.file_size, z.testzip()) for i in z.infolist()]
                if subprocess.run(["unzip", "-tq", archive], capture_output=True).returncode: packed = "unzip refuses it"
                archive.unlink()
            ends.append({"ended": done.returncode != 0, "code": 1 if done.returncode else 0, "said": re.sub(r"\d+ MB, ", "", done.stdout), "why": done.stderr, "files": tree(here / t, ("addons",)), "packed": packed})
        f.case(*ends, ("ended", "said", "files", "packed"), about=f"{args} {bad}")
    f.end()


@family
def installer(rng):
    """The start of the installer: made-up computers, downloads and installers. It has no original; `script/install.sh` does all of it itself."""
    here = work / "i"; root = here / "root"; put(root / "apps/server/Cargo.toml"); put(root / ".git/x"); start = root / "apps/server-blood/installer/install.sh"; put(start, (ROOT / "apps/server-blood/installer/install.sh").read_text())
    machines = {("Linux", "x86_64"): "linux-x64", ("Linux", "aarch64"): "linux-arm64", ("Darwin", "arm64"): "macos-arm64", ("Darwin", "x86_64"): "macos-x64", ("Linux", "armv7l"): None, ("FreeBSD", "amd64"): None, ("MINGW64_NT-10.0", "x86_64"): None}
    tools_there = {n: shutil.which(n) for n in ("sh", "sed", "mktemp", "rm", "chmod", "cat", "sha256sum", "shasum", "openssl", "perl")}; bad = collections.Counter(); seen = collections.Counter()
    for k in range(CASES):
        shutil.rmtree(here / "c", ignore_errors=True); c = here / "c"; (c / "bin").mkdir(parents=True); (c / "tmp").mkdir(); (c / "home").mkdir()
        made = [p for p in ("linux-x64", "linux-arm64", "macos-arm64", "macos-x64") if rng.random() < .9] or ["linux-x64"]; code = rng.choice([0, 0, 1, 130]); old = rng.random() < .1
        for p in made: put(c / "programs" / f"operalibre-install-{p}", f'#!/bin/sh\n[ "$1" != --help ] || exit {int(old)}\nprintf "%s|" {p} "$@"; echo; cat; umask; exit {code}\n# {rng.random()}\n')
        put(c / "programs/SHA256SUMS.txt", "x")
        done = subprocess.run([TOOLS, "installer", "--programs", c / "programs", "--tag", "v1.2.3", "--repository", "Some/Where", "--output", c / "install.sh"], cwd=root, env=clean, capture_output=True, text=True)
        if done.returncode: bad[done.stderr] += 1; continue
        machine = rng.choice(list(machines)[:4] * 3 + list(machines)); translated = machine == ("Darwin", "x86_64") and rng.random() < .5; platform = "macos-arm64" if translated else machines[machine]
        fetcher = rng.choice(["curl", "curl", "wget", "both", "none"]); summer = rng.choice(["sha256sum", "shasum", "openssl"]); harm = rng.choice([None] * 6 + ["other", "short", "fails"]); blocked = rng.random() < .15
        for n, at in tools_there.items():
            if at and (n not in ("sha256sum", "shasum", "openssl") or n == summer): (c / "bin" / n).symlink_to(at)
        put(c / "bin/uname", f'#!/bin/sh\ncase "$1" in -s) echo "{machine[0]}" ;; -m) echo "{machine[1]}" ;; esac\n', 0o755); put(c / "bin/sysctl", f'#!/bin/sh\n{"echo 1" if translated else "exit 1"}\n', 0o755)
        get = f'''#!/bin/sh\nfor a; do case "$last" in -o|-O) out=$a ;; esac; last=$a; done\necho "$last" >> "{c}/asked"\n[ "{harm}" != fails ] || exit 22\ncat "{c}/programs/${{last##*/}}" > "$out" || exit 22\n[ "{harm}" != other ] || echo "# more" >> "$out"\n[ "{harm}" != short ] || printf '#!/bin/sh' > "$out"\n'''
        # wget has its address last as well.
        for n in ("curl", "wget"):
            if fetcher in (n, "both"): put(c / "bin" / n, get, 0o755)
        # A folder where nothing may be run is played by one that cannot be written to.
        if blocked: (c / "tmp").chmod(0o500)
        given = rng.choice([[], ["--yes"], ["--dir", "a b", "$HOME", "'q\"", ""], ["--library=/x y/*"]])
        # Busybox is asked only whether it can read the file: it prefers its own programs to the stand-ins.
        if k == 0 and shutil.which("busybox"): subprocess.run([shutil.which("busybox"), "sh", "-n", c / "install.sh"], check=True)
        shell = rng.choice([s for s in (["dash"], ["bash", "--posix"], ["bash"]) if shutil.which(s[0])]); shell = [shutil.which(shell[0]), *shell[1:]]
        ran = subprocess.run([*shell, "-s", "--", *given], input=(c / "install.sh").read_bytes() + b"\necho AFTER\n", cwd=c, env={"PATH": str(c / "bin"), "HOME": str(c / "home"), "TMPDIR": str(c / "tmp")}, capture_output=True); said, why = ran.stdout.decode(), ran.stderr.decode()
        asked = (c / "asked").read_text().split() if (c / "asked").exists() else []; (c / "tmp").chmod(0o700); left = [str(p) for d in ("tmp", "home") for p in (c / d).iterdir()]
        refusal = "no package" if platform is None and machine[0] != "MINGW64_NT-10.0" else "For Windows" if platform is None else "no installer for this computer" if platform not in made else "curl or wget" if fetcher == "none" else "could not be downloaded" if harm == "fails" else "is not the one" if harm else "does not run" if old else None
        mask = f"{os.umask(0o22):04o}"; os.umask(int(mask, 8))
        if refusal: good = ran.returncode == 1 and refusal in why and why.startswith("Error: ") and not said
        else: good = ran.returncode == code and said == "|".join([platform, *given]) + "|\n" + mask + "\n" and not why and asked == [f"https://github.com/Some/Where/releases/download/v1.2.3/operalibre-install-{platform}"]
        seen[refusal or "runs"] += 1
        if not good or left: bad[f"{machine} {fetcher} {summer} {harm} blocked={blocked} {shell} {given}: wanted {refusal or code}, got {ran.returncode} {said!r} {why!r} {asked} left {left}"] += 1
    for args in (["--tag", 'v1"$(x)'], ["--repository", "a b"], ["--programs", str(root)], ["--output", ""]):
        base = {"--programs": str(here / "c/programs"), "--tag": "v1", "--repository": "a/b", "--output": str(here / "never")}; base.update(dict([args]))
        done = subprocess.run([TOOLS, "installer", *[x for p in base.items() for x in p]], cwd=root, env=clean, capture_output=True, text=True)
        if done.returncode != 1 or (here / "never").exists(): bad[f"tools installer takes {args}"] += 1
    put(c / "programs/operalibre-install-windows-x64"); bad["takes a computer it does not know"] += subprocess.run([TOOLS, "installer", "--programs", c / "programs", "--tag", "v1", "--repository", "a/b", "--output", here / "never"], cwd=root, env=clean, capture_output=True).returncode != 1
    note("the start of the installer", not +bad, f"{CASES} computers, {dict(seen)}" + "".join(f"\n      {k}" for k in list(+bad)[:4]))


def main():
    if not ONLY or "own" in ONLY or any("/" in o or "_" in o for o in ONLY): own_tests()
    checkout("original")
    for f in families:
        if ONLY and f.__name__ not in ONLY: continue
        f(random.Random(f"{SEED} {f.__name__}"))
    for (name, theirs), ours in sorted(words.items()): (work / "words.txt").open("a").write(f"{name}: {theirs!r}\n" + "".join(f"      {o!r}\n" for o in sorted(ours)))
    print("all the same" if not failed else f"{failed} different"); print(f"what both said when they refused: {work / 'words.txt'}")
    sys.exit(bool(failed))


if __name__ == "__main__": main()
