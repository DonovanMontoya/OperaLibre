#!/usr/bin/env python3
"""verify_dev.py TOOLS PROBE SERVER WEB [WORK]   compares `tools serve` and `tools testenv` with script/dev.mjs and script/testenv/run.mjs.

SERVER is a server for this machine, built already, and WEB a built web app. Both programs get the same server, so what
differs is their own doing. Start it cut off from the internet: it uses the fixed ports of a test environment (4957,
5173 and 5197), and nothing here needs more than this machine. ffmpeg and Node have to be there."""
import collections, concurrent.futures, contextlib, hashlib, http.client, json, os, pathlib, random, re, shutil, signal, socket, subprocess, sys, tempfile, time

TOOLS, PROBE, SERVER, WEB = (str(pathlib.Path(p).resolve()) for p in sys.argv[1:5])
ROOT = pathlib.Path(__file__).resolve().parents[1]; work = pathlib.Path(sys.argv[5]).resolve() if len(sys.argv) > 5 else pathlib.Path(tempfile.mkdtemp(prefix="opl-dev-"))
work.mkdir(exist_ok=True); failed = 0


def note(name, good, more=""):
    global failed
    failed += not good
    print(f"{'ok  ' if good else 'FAIL'} {name}{': ' + str(more)[:600] if more != '' else ''}", flush=True)


# Neither may find the real Libation, npm or a browser: a folder with only what they need, and a home of their own.
tools = work / "bin"; home = work / "home"; shutil.rmtree(tools, True); tools.mkdir(); home.mkdir(exist_ok=True)
for name in ("ffmpeg", "ffprobe", "node", "sh", "cp", "env", "bash"): (tools / name).symlink_to(shutil.which(name))
(tools / "cargo").write_text(f"""#!/bin/sh
[ "$1" = run ] && exec {SERVER}
echo '{json.dumps({"reason": "compiler-artifact", "target": {"name": "operalibre-server"}, "executable": SERVER})}'
"""); (tools / "cargo").chmod(0o755)
# Vite stands in the original's way only to be started; what it does with the session is in its own settings.
vite = work / "modules/vite"; (vite / "bin").mkdir(parents=True, exist_ok=True); (vite / "package.json").write_text('{"name": "vite", "version": "0.0.0"}')
(vite / "bin/vite.js").write_text("""console.log("VITE", JSON.stringify([process.argv.slice(2), process.cwd(), Object.fromEntries(Object.entries(process.env).filter(([k]) => /^(OPERALIBRE|LIBATION)_/.test(k)))])); setInterval(() => {}, 1e6);\n""")
CLEAN = {"PATH": str(tools), "NODE_PATH": str(work / "modules"), "HOME": str(home), "PLAYWRIGHT_BROWSERS_PATH": str(work / "none"), "LANG": "C.UTF-8"}
running = []


def ask(port, path, method="GET", body=None, headers={}, whole=False):
    c = http.client.HTTPConnection("127.0.0.1" if port != 5197 and port != 5173 else "localhost", port, timeout=60)
    c.request(method, path, body, headers); r = c.getresponse(); data = r.read(); c.close()
    if whole: return r.status, dict(r.getheaders()), data
    try: return r.status, json.loads(data)
    except ValueError: return r.status, data.decode("utf-8", "replace")


def listening(port):
    with socket.socket() as s: s.settimeout(1); return s.connect_ex(("127.0.0.1", port)) == 0


class Run:
    """One of the two, started as somebody would in a terminal."""
    def __init__(s, whose, *args, folder=None, wait=True, **env):
        s.log = work / f"{whose}.log"; s.out = open(s.log, "w"); s.folder = folder or work / whose
        cmd = ["node", str(ROOT / "script/testenv/run.mjs"), *args] if whose == "theirs" else [TOOLS, "testenv", *args, *([] if "--web" in args else ["--web", WEB])]
        s.p = subprocess.Popen(cmd, cwd=ROOT, env={**CLEAN, "OPERALIBRE_TESTENV_DIR": str(s.folder), **env}, stdin=subprocess.DEVNULL, stdout=s.out, stderr=subprocess.STDOUT, start_new_session=True); running.append(s)
        began = time.time()
        while wait and s.p.poll() is None and "Ctrl-C stops it" not in s.said() and time.time() - began < 600: time.sleep(.05)
        s.took = time.time() - began
    def said(s): return s.log.read_text()
    def stop(s, how=signal.SIGTERM, group=False):
        if s.p.poll() is None: (os.killpg if group else os.kill)(s.p.pid, how)
        code = s.p.wait(60); s.out.close()
        with contextlib.suppress(ProcessLookupError): os.killpg(s.p.pid, signal.SIGKILL); return code, "left something behind"
        return code, "nothing left"


def token(folder, user="owner"): return json.loads((folder / "sessions.json").read_text())[user]


def everything(folder):
    """What there is in an environment, with what is new in every one taken out."""
    ids = {}; text = lambda p: (folder / p).read_text().replace(str(folder), "HOME")
    files = {str(p.relative_to(folder)): hashlib.sha256(p.read_bytes()).hexdigest() for top in ("library", "covers", "libation") for p in sorted((folder / top).rglob("*")) if p.is_file()}
    people = {}
    for u in ("owner", "reader"): said = ask(4957, "/api/auth/login", "POST", json.dumps({"username": u, "password": "operalibre-test"}), {"Content-Type": "application/json"}); people[u] = said[1]["token"]; ids[said[1]["user"]["id"]] = u
    api = lambda who, path: ask(4957, path, headers={"Authorization": f"Bearer {people[who]}"})[1]
    accounts = {ids[u]: json.loads((folder / "data/libro-accounts" / f"{hashlib.sha256(u.encode()).hexdigest()}.json").read_text()) for u in ids}
    books = sorted(api("owner", "/api/books"), key=lambda b: b["title"]); [ids.__setitem__(b["id"], b["title"]) for b in books]
    def plain(v):
        if isinstance(v, dict): return {k: plain(x) for k, x in v.items() if not re.search(r"(At|_at|At Ms|modified|updated|added|requested)$", k, re.I)}
        if isinstance(v, list): return [plain(x) for x in v]
        if isinstance(v, str):
            for i, name in ids.items(): v = v.replace(i, name)
            # Those of tracks and chapters come from the path of the file, and tokens are drawn anew.
            return re.sub(r"\b([0-9a-f]{16}|[0-9a-f]{32})\b|^[\w-]{43}$", "ID", v).replace(str(folder), "HOME")
        return v
    shops = {f"{who} {path}": plain(api(who, path)) for who in people for path in ("/api/libation/books", "/api/libation/requests", "/api/users", "/api/me/libro", "/api/auth/status")}
    return {"files": files, "config": text("server.config"), "stand-in": text("fake-libation.sh"), "runs": os.stat(folder / "fake-libation.sh").st_mode & 0o777, "export": json.loads(text("libation-export.json")), "libro": accounts, "marker": text("operalibre-testenv.marker"),
            "sessions": os.stat(folder / "sessions.json").st_mode & 0o777, "books": [plain(b) for b in books], "details": [plain(api("owner", f"/api/books/{b['id']}")) for b in books[:12]], **shops}


def compare_environments():
    [shutil.rmtree(work / n, True) for n in ("theirs", "ours")]; theirs = Run("theirs"); note("the original starts", "Ctrl-C stops it" in theirs.said(), f"{theirs.took:.1f} s" if theirs.p.poll() is None else theirs.said()[-500:]); a = everything(theirs.folder); note("the original stops", theirs.stop() == (0, "nothing left"))
    ours = Run("ours", "--server", SERVER); note("Blood starts", "Ctrl-C stops it" in ours.said(), f"{ours.took:.1f} s" if ours.p.poll() is None else ours.said()[-500:]); b = everything(ours.folder)
    note("the same library, down to the byte", a["files"] == b["files"] and len(a["files"]) == 172, f"{len(b['files'])} files")
    for k in a:
        if k != "files": note(f"the same: {k}", a[k] == b[k] and a[k] not in ([], {}, None), "" if a[k] == b[k] else [(x, y) for x, y in zip(str(a[k]).split(","), str(b[k]).split(",")) if x != y][:4])
    note("the series are there", sum(1 for x in b["details"] if "Teixcalaan" in json.dumps(x)) == 2)
    tidy = lambda run: [re.sub(r"\S*/(ours|theirs)\b", "HOME", l) for l in run.said().splitlines() if l.strip()]
    a, b = [l for l in tidy(theirs) if "Building the server" not in l and "VITE" not in l and "plain colour" not in l], [l for l in tidy(ours) if "plain colour" not in l]; note("both say the same", a == b, [l for l in a if l not in b] + ["|"] + [l for l in b if l not in a])
    return ours


def uses(ours):
    """What a browser gets, and how signing in and out behaves."""
    status = lambda **h: ask(5197, "/api/auth/status", headers=h)[1]["user"]
    note("signed in as the owner without a word", status()["username"] == "owner")
    note("a cookie of another sign-in does not matter", status(Cookie="operalibre_session=nonsense")["username"] == "owner")
    note("an assistant brings its own key", ask(5197, "/api/books", headers={"Authorization": "Bearer olagent_wrong"})[0] == 401)
    note("the page", ask(5197, "/", whole=True)[2] == pathlib.Path(WEB, "index.html").read_bytes()); note("a page inside the app", ask(5197, "/book/some%20book", whole=True)[2] == pathlib.Path(WEB, "index.html").read_bytes())
    kinds = {}
    for p in sorted(pathlib.Path(WEB).rglob("*")):
        if p.is_file(): s, h, d = ask(5197, "/" + str(p.relative_to(WEB)), whole=True); kinds.setdefault(p.suffix, set()).add((h.get("Content-Type"), s == 200 and d == p.read_bytes()))
    note("every file of the app", all(len(v) == 1 and next(iter(v))[1] for v in kinds.values()), {k: next(iter(v))[0] for k, v in kinds.items()})
    for bad in ("/../../server.config", "/%2e%2e/%2e%2e/server.config", "/assets/..%2f..%2fserver.config", "/none.js"): note(f"nothing at {bad}", ask(5197, bad)[0] in (400, 404))
    s, _, d = ask(5197, "/api/books", whole=True); book = next(b for b in json.loads(d) if b["title"] == "Dune")
    where = f"/api/books/{book['id']}/tracks/{ask(5197, f'/api/books/{book['id']}')[1]['tracks'][0]['id']}/stream"
    direct = ask(4957, where, headers={"Authorization": f"Bearer {token(ours.folder)}", "Range": "bytes=1000-50999"}, whole=True); through = ask(5197, where, headers={"Range": "bytes=1000-50999"}, whole=True)
    note("part of a recording", direct[0] == through[0] == 206 and direct[2] == through[2] and len(through[2]) == 50000, (where, direct[0], through[0], len(through[2])))
    # Saving where one is: a change, which the server only takes from a page of its own address.
    put = ask(5197, f"/api/books/{book['id']}/progress", "PUT", json.dumps({"position": 12.5, "duration": 300}), {"Content-Type": "application/json", "Origin": "http://localhost:5197", "Referer": "http://localhost:5197/"}); note("a change arrives", put[0] in (200, 204, 400, 422), put)
    with concurrent.futures.ThreadPoolExecutor(120) as pool: got = list(pool.map(lambda _: ask(5197, "/api/books", whole=True), range(240)))
    note("120 at once", all(g[0] == 200 for g in got), collections.Counter((g[0], g[2][:120] if g[0] != 200 else b"") for g in got))
    note("signing out ends only this", ask(5197, "/api/auth/logout", "POST")[0] == 204 and ask(5197, "/api/auth/status")[1]["user"] is None)
    # Now the browser's own sign-in counts, cookies and all.
    s, h, d = ask(5197, "/api/auth/login", "POST", json.dumps({"username": "reader", "password": "operalibre-test"}), {"Content-Type": "application/json", "Origin": "http://localhost:5197"}, whole=True); cookie = (h.get("set-cookie") or h.get("Set-Cookie") or "").split(";")[0]
    note("signing in as somebody else", s == 200 and cookie and status(Cookie=cookie)["username"] == "reader", (s, cookie[:30]))
    out = ask(5197, "/api/auth/logout", "POST", headers={"Cookie": cookie, "Origin": "http://localhost:5197"}); note("and out again, with a cookie, from this address", out[0] == 200, out)
    note("the owner's session still counts", ask(4957, "/api/auth/status", headers={"Authorization": f"Bearer {token(ours.folder)}"})[1]["user"]["username"] == "owner")


def lives(ours):
    other = Run("second", "--server", SERVER, folder=ours.folder, wait=False); other.p.wait(30); note("a second one is refused", other.p.returncode == 1 and "already running" in other.said(), other.said())
    kept = token(ours.folder); note("Ctrl-C ends it", ours.stop(signal.SIGINT, group=True) == (0, "nothing left") and not listening(4957)); note("the lock is gone", not (ours.folder / "testenv.lock").exists())
    before = {str(p): p.stat().st_mtime_ns for p in (ours.folder / "library").rglob("*.mp3")}
    r = Run("ours", "--server", SERVER, "--as", "reader"); note("a second run is quick", r.took < 10, f"{r.took:.1f} s"); note("as the reader", ask(5197, "/api/auth/status")[1]["user"]["username"] == "reader" and "Signed in as reader" in r.said()); note("the owner's session is kept", token(ours.folder) == kept)
    note("the library is kept", before == {str(p): p.stat().st_mtime_ns for p in (ours.folder / "library").rglob("*.mp3")}); again = token(ours.folder, "reader"); r.stop()
    r = Run("ours", "--server", SERVER, "--login"); note("--login asks", ask(5197, "/api/auth/status")[1]["user"] is None and "Sign in with either" in r.said()); r.stop()
    r = Run("ours", "--server", SERVER, "--as=reader"); note("the session is used again", token(ours.folder, "reader") == again); shutil.copy(ours.folder / "sessions.json", work / "s.json")
    # The server ends: so does the rest, and says so.
    pid = int((ours.folder / "server.pid").read_text()); os.kill(pid, signal.SIGKILL); code = r.p.wait(30); note("when the server ends, all does", code == 1 and "The server stopped (signal)" in r.said() and not listening(5197), r.said()[-60:])
    r = Run("ours", "--server", SERVER); server = int((ours.folder / "server.pid").read_text()); os.kill(r.p.pid, signal.SIGKILL); r.p.wait(); alone = listening(4957); x = Run("ours", "--server", SERVER, wait=False); x.p.wait(30)
    note("a server that was left behind is named", not alone or f"kill {server}" in x.said(), x.said() if alone else "it ended with its parent"); [os.kill(server, signal.SIGTERM) for _ in range(alone)]
    while listening(4957): time.sleep(.05)
    r = Run("ours", "--server", SERVER); note("a lock that was left behind is taken over", r.p.poll() is None and ask(5197, "/api/auth/status")[0] == 200); r.stop()
    strange = work / "strange"; shutil.rmtree(strange, True); strange.mkdir(); (strange / "letter.txt").write_text("mine")
    for more in ([], ["--reset"]): r = Run("strange", "--server", SERVER, *more, wait=False); r.p.wait(30); note(f"somebody else's folder is left alone {more}", r.p.returncode == 1 and "left alone" in r.said() and sorted(p.name for p in strange.iterdir()) == ["letter.txt"], r.said())
    (ours.folder / "data/mark").write_text("x"); (ours.folder / ".ready").unlink(); r = Run("ours", "--server", SERVER); note("one that was not finished is made anew", not (ours.folder / "data/mark").exists() and "Generating 50" in r.said(), f"{r.took:.1f} s"); r.stop()
    r = Run("broken", "--server", str(tools / "nothing"), folder=ours.folder, wait=False); r.p.wait(30); note("a server that is not there", r.p.returncode == 1, r.said().splitlines()[-1:]); (work / "bad").write_text("#!/bin/sh\necho sorry; exit 3\n"); (work / "bad").chmod(0o755)
    r = Run("broken", "--server", str(work / "bad"), folder=ours.folder, wait=False); r.p.wait(60); note("a server that does not start", r.p.returncode == 1 and "could not start" in r.said() and "sorry" in (ours.folder / "server.log").read_text(), r.said().splitlines()[-1:])


def addresses():
    """Where the server listens, for settings of every kind."""
    rng = random.Random(3); parts = ["port", "PORT", "Port", "host", "HOST", "ho-st", "=", " = ", "4000", "+04000", "65535", "65536", "-1", "4e3", "", " ", '"', "'", "127.0.0.1", "0.0.0.0", "::", "::1", "localhost", "192.168.1.5", "#", "\n", "\r\n", "\n", "library_root = /x\n", "port = 4957\n", "host = ::\n", "é", "1_0", "0x10", "99999999999999999999"]
    cases = [[None, {}], ["", {}], ["port = 4000\n", {}], ["# old\r\nport = 4920\r\n PORT = ' +04000 '\r\n", {"PORT": "invalid"}], ['port = " "\n', {"PORT": " 4000 "}]]
    for _ in range(3000): cases.append(["".join(rng.choice(parts) for _ in range(rng.randint(1, 9))) if rng.random() < .8 else f"port = {rng.choice(parts)}\nhost = {rng.choice(parts)}", {k: rng.choice(parts).replace("\n", "") for k in ("PORT", "HOST") if rng.random() < .3}])
    script = work / "ask.mjs"; script.write_text(f"""import {{ devProxyTarget }} from {json.dumps(str(ROOT / 'script/dev_proxy.mjs'))}; import {{ readFileSync, writeFileSync, rmSync }} from "node:fs";
const out = []; for (const [text, env] of JSON.parse(readFileSync(process.argv[2], "utf8"))) {{ rmSync(process.argv[3] + "/server.config", {{ force: true }}); if (text !== null) writeFileSync(process.argv[3] + "/server.config", text);
  try {{ out.push(devProxyTarget(env, process.argv[3])); }} catch (e) {{ out.push("! " + e.message); }} }} console.log(JSON.stringify(out));""")
    (work / "cases.json").write_text(json.dumps(cases)); (work / "config").mkdir(exist_ok=True); theirs = json.loads(subprocess.check_output(["node", str(script), str(work / "cases.json"), str(work / "config")]))
    ours = subprocess.run([PROBE, "addresses"], input="".join(f"{'-' if t is None else '+' + t}\0{e.get('PORT', '')}\0{e.get('HOST', '')}\0" for t, e in cases).encode(), capture_output=True, check=True).stdout.decode().splitlines()
    wrong = [(c, a, b) for c, a, b in zip(cases, theirs, ours) if a != b]; note("where the server listens", not wrong and len(ours) == len(cases) and len(set(theirs)) > 40, wrong[:3] or f"{len(cases)} settings, {len(set(theirs))} answers")


def beside():
    """`tools serve` with a server that only says what it was asked."""
    echo = work / "echo"; echo.write_text(f"""#!{sys.executable} -I
import http.server, json, os, socketserver, time
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_GET(s):
        if s.path == "/api/news":
            s.send_response(200); s.send_header("Content-Type", "text/event-stream"); s.end_headers()
            for n in range(5): s.wfile.write(f"data: {{n}} {{time.time()}}\\n\\n".encode()); s.wfile.flush(); time.sleep(.2)
            s.close_connection = True; return
        n = int(s.headers.get("Content-Length") or 0); got = 0
        while got < n: got += len(s.rfile.read(min(n - got, 1 << 20)))
        d = json.dumps({{"path": s.path, "method": s.command, "headers": [[k, v] for k, v in s.headers.items()], "body": got, "cwd": os.getcwd(), "config": os.environ.get("OPERALIBRE_SERVER_CONFIG")}}).encode()
        s.send_response(200); s.send_header("Content-Type", "application/json"); s.send_header("Content-Length", str(len(d))); s.end_headers(); s.wfile.write(d)
    do_POST = do_PUT = do_GET
class S(socketserver.ThreadingTCPServer): allow_reuse_address = True; daemon_threads = True
S(("127.0.0.1", 4777), H).serve_forever()
"""); echo.chmod(0o755); (work / "own.config").write_text("port = 4777\nhost = 0.0.0.0\n")
    p = subprocess.Popen([TOOLS, "serve", "--server", str(echo), "--web", WEB], cwd=ROOT / "script", env={**CLEAN, "OPERALIBRE_SERVER_CONFIG": os.path.relpath(work / "own.config", ROOT / "script")}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    while not (listening(4777) and listening(5173)): time.sleep(.05); assert p.poll() is None, p.stdout.read()
    s, d = ask(5173, "/api/x?y=%20z", "POST", b"hello", {"Origin": "http://localhost:5173", "Referer": "http://localhost:5173/library", "Cookie": "session=test", "Authorization": "Bearer mine", "X-Other": "a: b"}); h = {k.lower(): v for k, v in d["headers"]}
    note("what the server gets", (d["path"], d["method"], d["body"], h["host"], h["origin"], h["referer"], h["cookie"], h["authorization"], h["x-other"]) == ("/api/x?y=%20z", "POST", 5, "127.0.0.1:4777", "http://127.0.0.1:4777", "http://127.0.0.1:4777/", "session=test", "Bearer mine", "a: b"), d)
    note("the same settings, whole", d["config"] == str(work / "own.config") and d["cwd"] == str(ROOT), (d["config"], d["cwd"]))
    began = time.time(); s, d = ask(5173, "/api/up", "PUT", bytes(300_000_000)); note("300 MB sent", d["body"] == 300_000_000, f"{time.time() - began:.1f} s")
    c = http.client.HTTPConnection("localhost", 5173); c.request("GET", "/api/news"); r = c.getresponse(); late = []
    for _ in range(5): late.append(time.time() - float(r.readline().split()[2])); r.readline()
    note("news arrives as it is sent", max(late) < .1, f"{max(late) * 1000:.0f} ms late at most"); c.close()
    os.kill(p.pid, signal.SIGTERM); note("and ends", p.wait(30) == 0 and not listening(4777)); print("     ", p.stdout.read().decode().strip())
    q = subprocess.run([TOOLS, "serve", "--server", str(echo), "--web", WEB], cwd=ROOT, env={**CLEAN, "OPERALIBRE_SERVER_CONFIG": "none.config"}, capture_output=True, text=True, timeout=30); note("settings that are not there", q.returncode == 1 and "none.config cannot be read" in q.stderr, q.stderr)


def with_vite(ours):
    """Both start Vite alike. For that the checkout is a small stand-in with a Vite of its own."""
    small = work / "checkout"; (small / "apps/server").mkdir(parents=True, exist_ok=True); (small / "apps/web").mkdir(exist_ok=True); (small / "apps/server/Cargo.toml").write_text(""); shutil.copytree(vite, small / "node_modules/vite", dirs_exist_ok=True)
    def started(cmd, cwd):
        p = subprocess.Popen(cmd, cwd=cwd, env={**CLEAN, "OPERALIBRE_TESTENV_DIR": str(ours.folder), "OPERALIBRE_ODD": "1", "LIBATION_ODD": "1"}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True); said = b""
        while b"VITE" not in said or b"Ctrl-C stops" not in said: said += (l := p.stdout.readline()); assert l, said
        p.terminate(); code = p.wait(60); return code, json.loads(re.search(rb"VITE (.*)", said)[1])
    a, b = started(["node", str(ROOT / "script/testenv/run.mjs")], ROOT), started([TOOLS, "testenv"], small / "apps/web"); b[1][1] = b[1][1].replace(str(small), str(ROOT))
    note("Vite is started alike", a == b and a[0] == 0 and b[1][2]["OPERALIBRE_DEV_SESSION_TOKEN"] == token(ours.folder) and set(b[1][2]) == {"OPERALIBRE_DEV_SESSION_TOKEN", "OPERALIBRE_SERVER_CONFIG"}, (a, b))


def catalogue():
    script = work / "books.mjs"; script.write_text(f'import * as c from {json.dumps(str(ROOT / "script/testenv/catalog.mjs"))}; console.log(JSON.stringify([c.library, c.audible.map((a) => [...a.slice(0, 9), !!a[9]]), c.libroAccounts, c.libro]));')
    note("the catalogue", json.loads(subprocess.check_output(["node", str(script)])) == json.loads(subprocess.check_output([PROBE, "catalogue"])))


try:
    if listening(4957) or listening(5197): sys.exit("The ports of a test environment are in use.")
    catalogue(); addresses(); beside(); ours = compare_environments(); uses(ours); lives(ours); with_vite(ours)
finally:
    for r in running:
        with contextlib.suppress(ProcessLookupError): os.killpg(r.p.pid, signal.SIGKILL)
print(f"{failed} failed, files in {work}" if failed else "all as it should be"); sys.exit(bool(failed))
