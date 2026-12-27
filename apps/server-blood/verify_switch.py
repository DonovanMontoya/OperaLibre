"""An owner changes from the Rust server to this one and back, as the button in Administration does it: both real servers, the real
updater, the same data, and use on each of them in between. Nothing that was done on either side may be lost.
Usage: python3 verify_switch.py PATCHED_RUST_SERVER BLOOD_SERVER SCRATCH_DIR RUST_LAUNCHER [BLOOD_LAUNCHER]
The Rust server has rust-updates.patch; the release page and its keys are made here (verify_updates.py)."""
import os, pathlib, sys
here = pathlib.Path(__file__).resolve().parent; whole = (here / "verify_updates.py").read_text(); blood_launcher = sys.argv[5] if len(sys.argv) > 5 else sys.argv[4]; sys.argv = sys.argv[:5]
exec(compile(whole[:whole.index("def manifests():")], "verify_updates.py", "exec"))
DATA = {"dataCompatibility": {"databaseSchema": 5, "storageVersion": 1}}
made = {}

def server_package(engine, version, exe=None, mark=None, tag=""):
    """A release's package with one of the servers, its web app and an updater."""
    name = f"{engine}-{version}{tag}.tar.gz"
    if name not in made:
        d = work / "made" / name; p = d / "pkg"; (p / "web").mkdir(parents=True); (p / "web/index.html").write_text(f"<title>web {engine} {version}</title>"); (p / "web/VERSION.txt").write_text(version + "\n"); (p / "VERSION.txt").write_text(version + "\n")
        mark = engine if mark is None else mark; (p / "UPDATE.json").write_text(json.dumps({"schemaVersion": 1, "version": version, "platform": HERE, **({"engine": mark} if mark == "blood" else {})}))
        for n, x in (("operalibre-server", exe or (rust if engine == "rust" else blood)), ("operalibre-updater", launcher if engine == "rust" else blood_launcher)): (p / n).write_text(x) if x.startswith("#!") else shutil.copy2(x, p / n); (p / n).chmod(0o755)
        f = d / "p.tar.gz"
        with tarfile.open(f, "w:gz", compresslevel=1) as t: t.add(p, "pkg")
        web.put(name, f); made[name] = (hashlib.sha256(f.read_bytes()).hexdigest(), f.stat().st_size)
    sha, size = made[name]; return package("server" if engine == "rust" else "server-blood", name, None, version, sha=sha, size=size)
def release(version="2.0.0", data=DATA, **odd): offer(manifest(version, [odd.get(e) or server_package(e, version) for e in ("rust", "blood") if odd.get(e) != "none"], **data))

LAYOUT = os.environ.get("LAYOUT", "whole")  # `apart`: the web app is served from elsewhere, so a change leaves it alone.
def page(e, v): return f"web {e} {v}" if LAYOUT == "whole" else "web 2.0.0"
s = Server("rust", "switch", LAYOUT, start=False, version="2.0.0"); s.version = str(s.root / "VERSION.txt")
for n in range(4): (s.lib / f"Book {n}").mkdir(); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine=300:d={30 + n}", "-b:a", "16k", "-metadata", f"album=Book {n}", str(s.lib / f"Book {n}/a.mp3")], check=True)
s.start(); s.setup(); ids = {b["title"]: b["id"] for b in s.ask("GET", "/api/books")[1]}; me = {"tok": s.tok}
def as_user(who, m, p, b=None): mine, s.tok = s.tok, me[who]; r = s.ask(m, p, b); s.tok = mine; return r
def engine(): return s.ask("GET", f"{S}/channel")[1].get("engine")
def log(): return (s.data / "update.log").read_text()[-900:] if (s.data / "update.log").exists() else ""
def up(): s.pid = int((s.data / "operalibre-server.pid").read_text()); return s.ask("GET", "/api/health")[1]["ready"] and s.ask("GET", "/api/books")[0] == 200
def result(): f = s.data / "update-result.txt"; return f.read_text().strip() if f.exists() else ""
def change(to, version="2.0.0"):
    """Asks for the other server and waits until something answers again."""
    (s.data / "update-result.txt").unlink(missing_ok=True); was = s.pid; r = s.ask("POST", f"{S}/install", {"channel": "stable", "version": version, "engine": to})
    if r[0] != 200: return r
    t = time.time(); ok = until(lambda: result() and up() and s.pid != was, 90); s.kind = engine() or s.kind; return (200 if ok else 0, round(time.time() - t, 1), result(), "" if ok else log() + (s.home / "log").read_text()[-900:])

def cover(book, n):
    """An uploaded cover, which lies in a file of its own."""
    f = work / "cover.png"; subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"color=c=0x{(n * 2654435 + 1193046) & 0xffffff:06x}:s=64x64:d=1", "-frames:v", "1", str(f)], check=True)
    c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); c.request("POST", f"/api/books/{book}/cover", b'--B0\r\nContent-Disposition: form-data; name="file"; filename="c.png"\r\nContent-Type: image/png\r\n\r\n' + f.read_bytes() + b"\r\n--B0--\r\n", {"Content-Type": "multipart/form-data; boundary=B0", "Authorization": f"Bearer {s.tok}"}); x = c.getresponse(); x.read(); c.close(); return x.status
ROUND = [0]
def use():
    """What people do in a day, different every time."""
    ROUND[0] += 1; n = ROUND[0]; o = []
    who = f"reader{n}"; r = s.ask("POST", "/api/users", {"username": who, "password": PW}); o.append(r[0]); r = s.ask("POST", "/api/auth/login", {"username": who, "password": PW}, tok=False); o.append(r[0]); me[who] = r[1]["token"]
    for i, (title, b) in enumerate(ids.items()):
        t = s.ask("GET", f"/api/books/{b}")[1]["tracks"][0]["id"]
        for u in ["tok", *[k for k in me if k != "tok"]]:
            at = (7 * n + 3 * i + len(u)) % 28; o.append(as_user(u, "PUT", f"/api/books/{b}/progress", {"trackId": t, "positionSeconds": at, "bookPositionSeconds": at, "durationSeconds": 30 + i, "intentionalSeek": True})[0])
        o.append(s.ask("POST", f"/api/books/{b}/clips", {"startSeconds": n, "endSeconds": n + 5, "note": f"clip é {n}"})[0]); o.append(s.ask("PUT", f"/api/books/{b}/rating", {"rating": ["loved", "liked", "fine"][(n + i) % 3]})[0])
    b = list(ids.values()); o += [s.ask("PUT", f"/api/books/{b[n % 4]}/metadata", {"title": f"Renamed {n} é", "genres": [f"G{n}"]})[0], s.ask("PUT", f"/api/books/{b[n % 4]}/volume", {"volumeGain": .5 + n / 20})[0], s.ask("PUT", f"/api/books/{b[(n + 1) % 4]}/completion", {"finished": bool(n % 2)})[0], s.ask("PUT", "/api/experimental-features/agent-access/enabled", {"enabled": bool(n % 2)})[0]]
    # Somebody really listens: after a jump to where it starts, the place moves with the clock.
    t = s.ask("GET", f"/api/books/{b[0]}")[1]["tracks"][0]["id"]; at = 2 * n
    for k in range(4): o.append(as_user(who, "PUT", f"/api/books/{b[0]}/progress", {"trackId": t, "positionSeconds": at + k * .5, "bookPositionSeconds": at + k * .5, "durationSeconds": 30, "intentionalSeek": k == 0, "recording": {"id": f"{n:032x}", "sequence": k + 1}})[0]); time.sleep(.5)
    o.append(as_user(who, "POST", "/api/me/listening-events", {"kind": "skipForward", "fromSeconds": 5, "toSeconds": 20, "source": "button", "bookId": b[0], "tzOffsetMinutes": 60})[0])
    o.append(cover(b[(n + 2) % 4], n)); o += [s.ask("PUT", "/api/me/avatar", {"avatar": ["red-fox", None][n % 2]})[0], s.ask("PUT", "/api/me/progress-sharing", {"shareProgress": True, "announceFinishes": bool(n % 2)})[0]]
    r = s.ask("POST", "/api/me/agent-tokens", {"name": f"helper {n}", "scopes": ["library"]}); o.append(r[0] if n % 2 else 200)
    (s.lib / f"Added {n}").mkdir(); shutil.copy(s.lib / "Book 0/a.mp3", s.lib / f"Added {n}/a.mp3"); subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine={400 + n}:d=9", "-b:a", "16k", "-metadata", f"album=Added {n}", str(s.lib / f"Added {n}/a.mp3")], check=True); o.append(s.ask("POST", "/api/library/rescan")[0]); assert until(lambda: any(x["title"] == f"Added {n}" for x in s.ask("GET", "/api/books")[1]), 30)
    return o
LOOKS = ("/api/books", "/api/users", "/api/profile/stats", "/api/profile/sessions", "/api/me/agent-tokens", "/api/experimental-features/agent-access", "/api/auth/status")
def everything():
    """All that either server can say about its data."""
    o = {p: s.ask("GET", p) for p in LOOKS}; k = s.ask("GET", "/api/admin/backup"); o["backup"] = k
    for u in me: o[f"places of {u}"] = {t: as_user(u, "GET", f"/api/books/{b}/progress") for t, b in ids.items()}
    for t, b in ids.items(): o[f"book {t}"] = [s.ask("GET", f"/api/books/{b}{x}") for x in ("", "/rating", "/clips")]
    return o
# When a backup was made, and how many scans there were: every start scans once.
LOOSE = {"lastSeenScan", "scanCounter", "scan"}
def tidy(v): return {k: tidy(x) for k, x in v.items() if k not in LOOSE and (k != "createdAt" or "formatVersion" not in v)} if isinstance(v, dict) else [tidy(x) for x in v] if isinstance(v, (list, tuple)) else round(v, 4) if isinstance(v, float) else v
def gap(a, b, at=""):
    if isinstance(a, dict) and isinstance(b, dict): return [x for k in {**a, **b} for x in ([f"{at}.{k}: {'gone' if k in a else 'new'} {str(a.get(k, b.get(k)))[:80]}"] if (k in a) != (k in b) else gap(a[k], b[k], f"{at}.{k}"))]
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b): return [x for i, y in enumerate(zip(a, b)) for x in gap(*y, f"{at}[{i}]")]
    return [] if a == b else [f"{at}: {str(a)[:160]} -> {str(b)[:160]}"]
# The backup has what is in library-identities.json. The rest here are notes a running server keeps for itself, and small covers it can make again.
OWN = r"operalibre\.db|covers/(thumb|display|normalized\.json$)|updates|update-|update\.lock|scan-reading|sync-jobs\.json|library-identities\.json|operalibre-server\.pid|.*\.log$"
def files(): return {str(p.relative_to(s.data)): hashlib.sha256(p.read_bytes()).hexdigest()[:12] for p in s.data.rglob("*") if p.is_file() and not re.match(OWN, str(p.relative_to(s.data)))}
def config(): return (s.root / "server.config").read_text()

# What is offered.
release(); r = s.ask("GET", f"{S}?refresh=true")[1]; check("the Rust server offers this one, at the same version", r["engine"] == "rust" and r["otherServer"] == {"engine": "blood", "version": "2.0.0", "canSwitch": True, "message": None} and not r["updateAvailable"], r)
release(rust="none")
r = s.ask("GET", f"{S}?refresh=true")[1]
check("Blood is not offered without a matching return package", r["otherServer"] is None, r)
r = change("blood")
check("a direct switch cannot bypass the missing return package", r[0] == 400 and engine() == "rust", r)
release(blood="none"); r = s.ask("GET", f"{S}?refresh=true")[1]; check("and nothing when a release has none", r["otherServer"] is None, r); r = change("blood"); check("nor can it be asked for", r[0] == 400, r)
release(data={}); r = s.ask("GET", f"{S}?refresh=true")[1]["otherServer"]; check("without a promise about the data it is refused", not r["canSwitch"] and "cannot safely use" in r["message"], r); r = change("blood"); check("and not installed", r[0] == 400 and "cannot safely use" in r[1]["message"], r)
release(data={"dataCompatibility": {"databaseSchema": 6, "storageVersion": 1}}); r = change("blood"); check("nor with another kind of data", r[0] == 400, r)
release(blood=server_package("blood", "2.0.0", rust, "rust", "-wrong")); r = change("blood"); check("a package with the wrong server inside is refused, and the server stays up", r[0] == 400 and "another kind of server" in r[1]["message"] and s.ask("GET", "/api/books")[0] == 200 and engine() == "rust", r)
release(); r = s.ask("POST", f"{S}/install", {"engine": "java"}); check("an unknown server is refused", r[0] == 422, r); r = s.ask("POST", f"{S}/install", {"channel": "stable", "version": "2.0.0"}); check("an ordinary update at the same version changes nothing", r[0] == 400 and "up to date" in r[1]["message"], r)

# There and back, with use on both sides.
a = use(); check("used on the Rust server", all(x in (200, 201, 202, 204) for x in a), a); r = as_user("reader1", "POST", f"{S}/install", {"engine": "blood"}); check("a reader cannot change it", r[0] == 403, r); kept = config()
for hop in range(6):
    to = OTHER[s.kind]; time.sleep(1); one, disk = tidy(everything()), files(); heard = one["backup"][1]["data"]; check(f"{hop + 1}: there is listening to lose", all(heard.get(k) for k in ("activity", "progress")), {k: str(v)[:80] for k, v in heard.items()}) if hop == 0 else None; r = change(to); check(f"{hop + 1}: over to {to} ({r[1]} s)", r[0] == 200 and engine() == to and r[2] == "Succeeded: 2.0.0", r)
    if engine() != to: break
    two = tidy(everything()); d = gap(one, two); check(f"{hop + 1}: accounts, sessions, places, clips, ratings, titles and settings are all there", not d, "\n  " + "\n  ".join(d[:12])); x = gap(disk, files()); check(f"{hop + 1}: and so are the files beside the database", not x, x[:8])
    check(f"{hop + 1}: the web app that belongs there, and the configuration stayed", page(to, "2.0.0") in s.ask("GET", "/", tok=False)[1] and config() == kept); a = use(); check(f"{hop + 1}: used on the {to} server", all(x in (200, 201, 202, 204) for x in a), a)

# The other server does not start: the one before comes back by itself.
for n in range(2):
    on, to = s.kind, OTHER[s.kind]; time.sleep(1); one = tidy(everything()); release(**{to: server_package(to, "2.0.0", "#!/bin/sh\nexit 1\n", None, "-broken")}); r = change(to); check(f"a {to} server that does not start: {on} is back", r[0] == 200 and engine() == on and r[2].startswith("Failed: The update failed and OperaLibre restored"), r)
    r = s.ask("GET", S)[1]; check("and says so", r["lastUpdateResult"].startswith("Failed") and r["engine"] == on, r); d = gap(one, tidy(everything())); check("with everything in it", not d, d[:8]); release(); r = change(to); check(f"a good one can still be put in ({r[1]} s)", r[0] == 200 and engine() == to, r)

# One that starts, reads and scans the data, and dies before it is trusted.
for n in range(2):
    on, to = s.kind, OTHER[s.kind]; time.sleep(1); one = tidy(everything()); release(**{to: server_package(to, "2.0.0", f"#!/bin/sh\ntimeout -s KILL 2 {rust if to == 'rust' else blood} \"$@\"\nexit 1\n", None, "-dying")}); r = change(to); check(f"a {to} server that dies while it starts: {on} is back", r[0] == 200 and engine() == on and r[2].startswith("Failed"), r); d = gap(one, tidy(everything())); check("with everything in it", not d, d[:8]); release(); r = change(to); assert r[0] == 200, r

# An ordinary update never crosses over.
for n in range(2):
    on = s.kind; v = f"2.{n + 1}.0"; release(v); r = s.ask("GET", f"{S}?refresh=true")[1]; check(f"{on}: {v} is offered for it, and the other server as well", r["updateAvailable"] and r["canAutoUpdate"] and r["otherServer"]["version"] == v, r); r = change(on, v); check(f"{on}: the update stays with {on}", r[0] == 200 and engine() == on and s.ask("GET", S)[1]["currentVersion"] == v and page(on, v) in s.ask("GET", "/", tok=False)[1], r)
    if n == 0: time.sleep(1); one = tidy(everything()); r = change(OTHER[on], v); d = gap(one, tidy(everything())); check("and over again after it, with everything", r[0] == 200 and engine() == OTHER[on] and not d, (r, d[:8]))
v = "2.3.0"; on = s.kind; release(v); r = change(OTHER[on], v); check("an update and a change of server in one go", r[0] == 200 and engine() == OTHER[on] and s.ask("GET", S)[1]["currentVersion"] == v, r)
db = sqlite3.connect(f"file:{s.data}/operalibre.db?mode=ro", uri=True); check("the database is sound", db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"); db.close()
s.stop()

# As a release does it: packages of the release's own script, and servers that go by the version they were built with.
repo = here.parents[1]; own = re.search(r'VERSION: str = "([^"]+)"', (here / "server/version.blood").read_text())[1]
def packed(e, version=own, kind=None, exe=None):
    name = f"operalibre-{version}-{'combined' if e == 'rust' else 'blood'}-{HERE}"; d = work / "packed"; d.mkdir(exist_ok=True)
    x = subprocess.run(["node", "script/package_release.mjs", "--kind", kind or {"rust": "combined", "blood": "blood"}[e], "--platform", HERE, "--binary", exe or {"rust": rust, "blood": blood}[e], "--launcher", launcher if e == "rust" else blood_launcher, "--web", str(work / "page"), "--output", str(d / name), "--version", version], cwd=repo, capture_output=True, text=True)
    if x.returncode: return x.stderr
    f = d / f"{name}.tar.gz"; subprocess.run(["tar", "-C", str(d), "-czf", str(f), name], check=True); web.put(f.name, f)
    return package("server" if e == "rust" else "server-blood", f.name, None, version, sha=hashlib.sha256(f.read_bytes()).hexdigest(), size=f.stat().st_size, root=name)
(work / "page").mkdir(); (work / "page/index.html").write_text("<title>web of the release</title>"); (work / "page/VERSION.txt").write_text(own + "\n"); (work / "page/assets").mkdir()
both_ = {e: packed(e) for e in ("rust", "blood")}; check("the release's script packs both servers", all(callable(p) for p in both_.values()), both_)
for what, a, why in (("the Rust server as the Blood one", {"e": "blood", "exe": rust}, "needs the server written in Blood"), ("the Blood server as the Rust one", {"e": "rust", "exe": blood}, "only be packaged with"), ("a Blood server built as another version", {"e": "blood", "version": "9.9.9"}, "was built as")): x = packed(**a); check(f"but not {what}", not callable(x) and why in x, x)
if all(callable(p) for p in both_.values()):
    s = Server("rust", "real", LAYOUT, start=False, version=own); s.env = lambda s=s: {k: v for k, v in Server.env(s).items() if k != "OPERALIBRE_TEST_VERSION"}; ids = {}
    for n in range(4): (s.lib / f"Book {n}").mkdir(); shutil.copy(work / "switch-rust/library" / f"Book {n}/a.mp3", s.lib / f"Book {n}/a.mp3")
    s.start(); s.setup(); ids = {b["title"]: b["id"] for b in s.ask("GET", "/api/books")[1]}; me = {"tok": s.tok}; release(own, rust=both_["rust"], blood=both_["blood"]); use()
    for hop in range(4):
        to = OTHER[s.kind]; r = s.ask("GET", f"{S}?refresh=true")[1]; check(f"with its own version, {s.kind} offers {to}", r["otherServer"]["canSwitch"] and r["currentVersion"] == own, r); time.sleep(1); one = tidy(everything()); r = change(to, own); d = gap(one, tidy(everything())); check(f"and changes to it ({r[1]} s), with everything", r[0] == 200 and engine() == to and not d, (r, d[:8])); use()
    s.stop()
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
