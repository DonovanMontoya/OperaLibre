#!/usr/bin/env python3
"""verify_checks.py TOOLS PROBE [MUTATIONS=1500] [SEED=1]   compares `tools` with the scripts in script/ci.

The originals' own tests ask the Blood version through PROBE. Then both look at the repository as it was after its last
merges, and at files with planted faults. (One known difference: for Python a rare blank like U+2028 is a blank between two
words as well.) Nothing here reaches GitHub: a stand-in for `gh` answers."""
import contextlib, io, json, os, pathlib, random, re, shutil, socketserver, subprocess, sys, tempfile, threading, types, unittest

TOOLS, PROBE = (str(pathlib.Path(p).resolve()) for p in sys.argv[1:3])
COUNT, SEED = int(sys.argv[3]) if len(sys.argv) > 3 else 1500, int(sys.argv[4]) if len(sys.argv) > 4 else 1
ROOT = pathlib.Path(__file__).resolve().parents[1]; CI = ROOT / "script/ci"
sys.path.insert(0, str(CI)); sys.dont_write_bytecode = True
import check_actions_settings, check_repo_invariants as rules, retry_lost_runners, select_checks

RULES = {"check_workflow_action_pinning": "pinned_actions", "check_no_forbidden_tracked_files": "never_tracked", "check_case_distinct_module_names": "names_apart",
         "check_no_cross_crate_path_includes": "sources_within_crates", "check_rust_crates_deny_allow_attributes": "no_bare_allow", "check_server_config_parity": "known_settings",
         "check_mapping_revision_literal": "plain_revision", "check_playback_speed_parity": "same_speeds", "check_ffmpeg_protocol_whitelist": "files_only_media",
         "check_no_unannotated_test_sleeps": "no_sleeping_tests", "check_web_no_import_cycles": "no_import_cycles", "check_api_routes_documented": "documented_routes",
         "check_verification_configs_exist": "models_exist", "check_blood_server_contract": "one_contract"}
WITH_FILES = {"never_tracked", "names_apart", "sources_within_crates", "no_bare_allow"}
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-checks-")); failed = 0


def note(name, good, more=""):
    global failed
    failed += not good
    print(f"{'ok  ' if good else 'FAIL'} {name}{': ' + str(more) if more else ''}", flush=True)


def probe(name, where="", parts=(), **more):   # An answer to a line, so one that holds a line end comes back as two.
    done = subprocess.run([PROBE, name, str(where)], input="".join(p + "\0" for p in parts).encode(), capture_output=True, **more)
    if done.returncode: raise RuntimeError(done.stderr.decode())
    return done.stdout.decode().splitlines()


# A stand-in for `gh` that asks a function in this process.
class Asked(socketserver.StreamRequestHandler):
    def handle(self):
        try: said = json.dumps(self.server.get(json.loads(self.rfile.readline())))
        except Exception as e: self.server.trouble.append(e); said = ""
        self.wfile.write(said.encode())


@contextlib.contextmanager
def answering(get):
    place = tempfile.mkdtemp(dir=work); path = f"{place}/gh.sock"
    with socketserver.ThreadingUnixStreamServer(path, Asked) as s:
        s.get, s.trouble = get, []
        threading.Thread(target=s.serve_forever, kwargs={"poll_interval": .01}, daemon=True).start()
        gh = pathlib.Path(place, "gh"); gh.write_text(f"#!{sys.executable} -I\nimport json,socket,sys\ns=socket.socket(socket.AF_UNIX);s.connect({path!r});s.sendall(json.dumps(sys.argv[1:]).encode()+b'\\n')\n"
                                                      "said=b''.join(iter(lambda:s.recv(65536),b''));sys.stdout.buffer.write(said);sys.exit(not said)\n"); gh.chmod(0o755)
        try: yield {**os.environ, "PATH": f"{place}:{os.environ['PATH']}"}
        finally: s.shutdown()
        if s.trouble: raise s.trouble[0]


HERE = "repos/{owner}/{repo}/"
LISTS = {"actions/secrets": "secrets", "environments": "environments", "environments/release/deployment-branch-policies": "branch_policies", "environments/release/secrets": "secrets"}


def blood_settings(get):
    def asked(args):
        assert args[0] == "api" and args[1].startswith(HERE), args
        path = args[1][len(HERE):]; paged = args[2:] == ["--paginate", "--slurp"]
        assert paged == (path in LISTS), args
        if not paged: return get(path)
        every = get(path, LISTS[path])   # In two pages, as GitHub gives a long list.
        return [{LISTS[path]: every[:1], "total_count": len(every)}, {LISTS[path]: every[1:]}]
    with answering(asked) as env: return probe("settings", env=env)


def blood_retry(get, now):
    def asked(args): assert args[0] == "api" and len(args) == 2 and args[1].startswith(HERE), args; return get(args[1][len(HERE):])
    with answering(asked) as env: return [{"id": int(n)} for n in probe("retry", now.strftime("%Y-%m-%dT%H:%M:%SZ"), env=env)]


def blood_rule(name):
    def ask(root, tracked_files=None):
        if name in WITH_FILES: return probe(name, root, tracked_files if tracked_files is not None else rules._git_tracked_files(root))
        return probe(name, root)
    return ask


def blood_select(paths):
    said = dict(l.split("=") for l in probe("select", parts=paths) if l)
    chosen = {k for k, v in said.items() if v == "true" and k != "metadata_only"}
    assert said.keys() == select_checks.CHECKS | {"metadata_only"} and (said["metadata_only"] == "true") == (not chosen), said
    return chosen


def chosen_by(program, **env):
    """What the workflow gets to read."""
    file = work / "select.txt"; file.write_text("before=1\n"); subprocess.run(program, env={**os.environ, "GITHUB_OUTPUT": str(file), **env}, check=True, cwd=ROOT)
    return file.read_text()


def blood_select_push(base, head):
    said = chosen_by([TOOLS, "select"], GITHUB_EVENT_NAME="push", GITHUB_SHA=head, **({} if base is None else {"PUSH_BASE": base}))
    return {l.split("=")[0] for l in said.splitlines() if l.endswith("=true")} - {"metadata_only"}


STAND_INS = {
    "check_repo_invariants": {"REPO_ROOT": rules.REPO_ROOT, **{theirs: blood_rule(ours) for theirs, ours in RULES.items()}},
    "check_actions_settings": {"check_settings": blood_settings},
    "retry_lost_runners": {"runs_to_retry": blood_retry},
    "select_checks": {**{k: getattr(select_checks, k) for k in ("CHECKS", "FORMAL_INPUTS", "VERSION_FILES")}, "select": blood_select, "select_push": blood_select_push,
                      "only_package_version": lambda *a: probe("version", a[0], a[1:]) == ["true"]},
}


def original_tests():
    for name, own in STAND_INS.items():
        real = sys.modules[name]; stand_in = types.ModuleType(name); vars(stand_in).update(own); sys.modules[name] = stand_in
        for source in (CI / f"{n}.py" for n in {"check_repo_invariants": ["test_repo_invariants"], "check_actions_settings": ["test_actions_settings"], "select_checks": ["test_select_checks", "test_push_selection"]}.get(name, [f"test_{name}"])):
            test = types.ModuleType(f"asks_{name}"); test.__file__ = str(source); exec(compile(source.read_text(), str(source), "exec"), vars(test))
            said = io.StringIO(); done = unittest.TextTestRunner(said).run(unittest.defaultTestLoader.loadTestsFromModule(test))
            note(f"{source.name} against Blood", done.wasSuccessful() and done.testsRun > 3, f"{done.testsRun} tests"); done.wasSuccessful() or print(said.getvalue())
        sys.modules[name] = real


def git(*args, where=ROOT): return subprocess.check_output(["git", "-C", str(where), *args]).decode()


# GitHub checks a pull request out as one merge, whose first parent is the main branch, and fetches nothing else.
MAIN = "origin/main" if subprocess.run(["git", "-C", str(ROOT), "rev-parse", "-q", "--verify", "origin/main"], capture_output=True).returncode == 0 else "HEAD^1"


def history():
    commits = git("log", "--first-parent", "--format=%H", "-40", MAIN).split(); same = 0; picked = set()
    both = [sys.executable, str(CI / "select_checks.py")], [TOOLS, "select"]
    for head in commits:
        theirs, ours = (chosen_by(p, GITHUB_EVENT_NAME="pull_request", BASE_SHA=f"{head}^1", HEAD_SHA=head) for p in both)
        same += theirs == ours; picked.add(theirs)
    note("select, for what was merged", same == len(commits) and len(picked) > 2, f"{same} of {len(commits)} the same, {len(picked)} different answers")
    # Several at once, one after a rewrite, a new branch, one whose past is not here, and what starts by the clock.
    rng = random.Random(SEED + 2); same = 0; picked = set(); pushes = [(commits[n + rng.randrange(1, 9)], commits[n]) for n in range(0, len(commits) - 9, 2)] + [(commits[0], commits[5]), ("", commits[0]), ("0" * 40, commits[0]), ("12" * 20, commits[0]), (commits[0], commits[0])]
    for event, (before, head) in [("push", p) for p in pushes] + [("schedule", pushes[0]), ("workflow_dispatch", pushes[0])]:
        theirs, ours = (chosen_by(p, GITHUB_EVENT_NAME=event, PUSH_BASE=before, GITHUB_SHA=head) for p in both)
        same += theirs == ours; picked.add(theirs)
    note("select, for what was pushed", same == len(pushes) + 2 and len(picked) > 2, f"{same} of {len(pushes) + 2} the same, {len(picked)} different answers")
    # The rules on old trees: each has other files and, before a rule was there, breaks it.
    same, found = 0, 0; trees = commits[::8] + git("log", "--first-parent", "--format=%H", "--skip=60", "-240", MAIN).split()[::60]
    for commit in trees:
        tree = work / "tree"; tree.mkdir(); archive = subprocess.Popen(["git", "-C", str(ROOT), "archive", commit], stdout=subprocess.PIPE)
        subprocess.run(["tar", "-x", "-C", str(tree)], stdin=archive.stdout, check=True); assert archive.wait() == 0
        subprocess.run("git init -q && git add -A", shell=True, cwd=tree, check=True)
        theirs = [f"ERROR: {e}" for e in rules.run_all_checks(tree)]; blood = subprocess.run([TOOLS, "invariants", str(tree)], capture_output=True, text=True)
        good = blood.stderr.splitlines() == theirs and blood.returncode == bool(theirs); same += good; found += len(theirs); shutil.rmtree(tree)
        if not good: print("\n".join(sorted(set(theirs) ^ set(blood.stderr.splitlines()))[:10]))
    note("invariants, on older trees", same == len(trees) and found > 0, f"{same} of {len(trees)} the same, {found} complaints")


# What is put into a file to see whether both read it alike.
PIECES = {
    ".rs": ['#[path = "../../../shared/x.rs"]\nmod x;\n', 'include!("../../../y.rs");', "#[cfg(test)]\n", "#[cfg(test)]", "#[test]\n", '"', "'", "'a", "'\"'", "/*", "*/", "//", "{", "}", "(", ")", "[", "]", ";", "\\", 'r#"', '"#', "b'\"'", "#[", "\n", ",",
            "Command::new(ffmpeg)", 'Command::new("ffprobe")', "Command::new(&tools.ffmpeg)\n", "FFMPEG_TRACK_INPUT_OPTIONS", "// allow-unwhitelisted-media-tool: x\n", '.route("/api/none/{id}", get(x))', '.route(\n "/api/{*path}"', "mod t {", "fn f() {}", "é", "// a\u2028b\n", "\r\n", "\x0c", "path", "include"],
    ".ts": ['import { a } from "./App";\n', 'import type { A } from "./App";\n', "import './auth.js'\n", 'export * from "./library";', "export { type A, b } from './api.ts';", "import {type as x} from './api';", "/*", "*/", "//", '"', "'", "`", "\\", "\n", ";", "{", "}", "await page.waitForTimeout(5);\n", "// allow-sleep: why\n", "type ", "as", "from", "é", "\r\n"],
    ".toml": ["[package]\n", "[lints.clippy]\n", 'allow_attributes = "deny"\n', 'allow_attributes = {level = "forbid"}\n', "[[bin]]\n", '"', "'", "#", "\n", "=", "x = 1\n", "x = [1, 'a', {b = 2}]\n", 'x = """a\n\\  \n b"""\n', "x = 0x1F\n", "x = 1_000\n", "x = 01\n", "a.b = 1\n", "[a.b]\n", "é", "]", "[", ",", "\\u00e9", "x = 1979-05-27T07:32:00Z\n", "true", "x = +1.50e3\n", "x = -0\n"],
    ".yml": ["      - uses: actions/checkout@v4\n", "uses: a/b@" + "0" * 40 + "\n", "uses: 'a/b@" + "f" * 40 + "'\n", "uses: ./x\n", "uses: docker://x\n", "    secrets: inherit\n", "secrets: 'inherit'\n", "#", "uses:", "\n", "'", '"', " ", "uses: a@" + "A" * 40 + "\n"],
    ".swift": ["playbackRates: [Double] = [1, 2]\n", "[Double]", "[", "]", "1.25,", "\n", "="],
    ".md": ["/api/x/{y}", "`", "\n", "/api/", "|", "port"],
    ".config": ["# new_key = 1\n", "no-such = 2\n", "=", "#", "\n", "## port=1\n"],
    ".sh": ['"a/b.tla|c.cfg|x"\n', '"', "|", "\n", '"progress-replay/ProgressReplay.tla|none.cfg|pass"\n'],
    ".blood": ['VERSION: str = "9.9.9"\n', "const SCHEMA_VERSION: u64 = 99\n", '"', ";", "1", "operalibre-blood-server/8.8.8;"],
    ".json": [],
}
PIECES[".tsx"] = PIECES[".ts"]
PLACES = [("pinned_actions", ".github/workflows/*.yml"), ("sources_within_crates", "apps/*/src/**/*.rs"), ("no_bare_allow", "**/Cargo.toml"), ("known_settings", "apps/server/src/config.rs"), ("known_settings", "server.config.example"),
          ("known_settings", "docs/configuration.md"), ("plain_revision", "apps/server/crates/alignment/src/lib.rs"), ("same_speeds", "apps/web/src/playbackSpeed.ts"), ("same_speeds", "apps/web/ios/App/App/CarPlayCoordinator.swift"),
          ("files_only_media", "apps/server/src/**/*.rs"), ("files_only_media", "apps/server/crates/*/src/**/*.rs"), ("no_sleeping_tests", "apps/web/test/**/*.ts"), ("no_import_cycles", "apps/web/src/*.ts"), ("no_import_cycles", "apps/web/src/*.tsx"),
          ("documented_routes", "apps/server/src/app.rs"), ("documented_routes", "docs/api.md"), ("models_exist", "verification/run.sh"), ("one_contract", "apps/server-blood/server/version.blood"), ("one_contract", "apps/server-blood/server/schema.blood")]
THEIRS = {ours: theirs for theirs, ours in RULES.items()}


def spoil(rng, text, ending):
    near = [m.start() for m in re.finditer(r"include!|#\[path|Command::new|\.route\(|cfg\(test\)|import |uses:|\[lints|allow_attributes|PRESETS|playbackRates|allowed_keys|MAPPING_REVISION|VERSION|\.tla|/api/", text)]
    for _ in range(rng.choice([1, 1, 1, 2, 3, 6])):
        at = min(len(text), max(0, rng.choice(near) + rng.randint(-30, 80))) if near and rng.random() < .7 else rng.randint(0, len(text))
        how = rng.random()
        if how < .65 and PIECES[ending]: text = text[:at] + rng.choice(PIECES[ending]) + text[at:]
        elif how < .85: text = text[:at] + text[at + rng.choice([1, 1, 2, 5, 30, 200]):]
        else: end = at + rng.choice([5, 40, 300]); text = text[:end] + text[at:end] + text[end:]
    return text


def planted():
    rng = random.Random(SEED); tree = work / "spoilt"; tracked = git("ls-files", "-z").split("\0")[:-1]
    for f in tracked:
        if re.search(r"\.(rs|tsx?|toml|ya?ml|swift|md|sh|tla|cfg|blood|json|example)$", f): (tree / f).parent.mkdir(parents=True, exist_ok=True); shutil.copyfile(ROOT / f, tree / f)
    spots = [(rule, sorted(tree.glob(where))) for rule, where in PLACES]; assert all(files for _, files in spots), [r for r, f in spots if not f]
    counts, seen, wrong = {}, {}, {}
    for n in range(COUNT * 4):
        if n >= COUNT:   # A rule that has given one answer only gets more tries.
            spots = [(r, f) for r, f in spots if len(seen[r]) < 2]
            if not spots: break
        rule, files = spots[n % len(spots)]; file = rng.choice(files); before = file.read_bytes()
        weight = re.compile(rb"ffmpeg|ffprobe|include|path")
        if rule in ("files_only_media", "sources_within_crates") and rng.random() < .8: file = rng.choice([f for f in files if weight.search(f.read_bytes())] or files); before = file.read_bytes()
        text = before.decode()
        if rule == "no_import_cycles" and rng.random() < .5:   # Chance alone seldom closes a circle: import a file that imports this one.
            users = [f for f in files if f != file and re.search(rf"""from ['"]\./{re.escape(file.stem)}['"]""", f.read_text())]
            if users: text = f'import {{ z }} from "./{rng.choice(users).stem}";\n{text}'
        file.write_bytes(spoil(rng, text, ".config" if file.suffix == ".example" else file.suffix).encode())
        args = (tree, tracked) if rule in WITH_FILES else (tree,)
        try: theirs = getattr(rules, THEIRS[rule])(*args)
        except Exception as e: theirs = [f"Python gave up: {type(e).__name__}"]
        ours = blood_rule(rule)(*args)
        # Where TOML cannot be read, each says why in its own words.
        cut = lambda errors: [re.sub(r"(cannot parse Cargo manifest).*", r"\1", e, flags=re.S) for e in errors if e]
        theirs, ours = ([l for l in "\n".join(cut(e)).splitlines() if l] for e in (theirs, ours))   # A complaint may hold line ends.
        counts[rule] = counts.get(rule, 0) + 1; seen.setdefault(rule, set()).add(tuple(theirs))
        if theirs != ours and not (theirs and theirs[0].startswith("Python gave up")):
            wrong[rule] = wrong.get(rule, 0) + 1
            if wrong[rule] <= 2: kept = work / f"wrong-{rule}-{n}{file.suffix}"; shutil.copyfile(file, kept); print(f"     {file.relative_to(tree)} as {kept}\n       Python {theirs[:3]}\n       Blood  {ours[:3]}")
        file.write_bytes(before)
    for rule in counts: note(f"{rule}, with planted faults", not wrong.get(rule) and len(seen[rule]) > 1, f"{counts[rule] - wrong.get(rule, 0)} of {counts[rule]} the same, {len(seen[rule])} different answers")


def paths():
    """Single files, as they are and under names that only look like others."""
    rng = random.Random(SEED + 3); every = sorted({*git("ls-files", "-z").split("\0")[:-1], *select_checks.GIFT_CONTRACT_INPUTS}); same = 0; picked = set()
    for _ in range(COUNT):
        some = [rng.choice(every) for _ in range(rng.choice([1, 1, 1, 2, 4]))]
        if rng.random() < .5: folder, _, name = some[0].rpartition("/"); some[0] = f"{folder or rng.choice(['apps/web/src', 'apps/web/test/deep'])}/{rng.choice(['gift', 'Gift', 'GIFT', 'agift', 'gif', ''])}{name}"
        theirs, ours = select_checks.select(some), blood_select(some); same += theirs == ours; picked.add(frozenset(theirs))
        if theirs != ours: print(f"     {some}: Python {sorted(theirs)}, Blood {sorted(ours)}")
    note("select, for made-up changes", same == COUNT and len(picked) > 9, f"{same} of {COUNT} the same, {len(picked)} different answers")


def manifests():
    rng = random.Random(SEED + 1); same = answers = 0
    for n in range(COUNT):
        path = rng.choice(sorted(select_checks.VERSION_FILES)); before = (ROOT / path).read_text()
        after = re.sub(r'(name = "operalibre-\w+"\nversion = ")[^"]+', r"\g<1>9.8.7", before) if rng.random() < .8 else before
        if rng.random() < .7: after = spoil(rng, after, ".toml")
        theirs = select_checks.only_package_version(path, before, after); ours = probe("version", path, [before, after]) == ["true"]
        same += theirs == ours; answers += theirs
        if theirs != ours and n - same < 3: kept = work / f"wrong-version-{n}.toml"; kept.write_text(after); print(f"     {path} as {kept}: Python {theirs}, Blood {ours}")
    note("our own version in a manifest", same == COUNT and 0 < answers < COUNT, f"{same} of {COUNT} the same, {answers} of them ours only")


original_tests(); history(); paths(); planted(); manifests()
note("this repository", subprocess.run([TOOLS, "invariants"], cwd=CI, capture_output=True, text=True).stdout == "All repository invariant checks passed.\n")
if failed: print(f"{failed} failed, files in {work}")
else: shutil.rmtree(work); print("all the same")
sys.exit(bool(failed))
