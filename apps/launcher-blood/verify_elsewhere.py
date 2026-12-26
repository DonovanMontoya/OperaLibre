#!/usr/bin/env python3
"""Starts, stops and updates a made-up server through the launcher on macOS or Windows (or Linux), laid out as a release is there.

    verify_elsewhere.py LAUNCHER

Needs rustc for the made-up server, which is the one of script/test_managed_handoff.py. That script is for Linux only. Everything
happens in a scratch folder, and only processes started from there are ended."""
import os, pathlib, re, shutil, socket, sqlite3, subprocess, sys, tempfile, time

LAUNCHER = pathlib.Path(sys.argv[1]).resolve(); WIN, MAC = sys.platform == "win32", sys.platform == "darwin"
HOST = "127.0.0.1"  # Also used by the shared health check.
source = (pathlib.Path(__file__).resolve().parents[2] / "script/test_managed_handoff.py").read_text()
part = lambda a, b: source[source.index(a):source.index(b)]
import json, urllib.request
exec(part("SERVER = r'''", "with tempfile.TemporaryDirectory("))  # The server, its data hook and the helpers.
work = pathlib.Path(tempfile.mkdtemp(prefix="opl elsewhere ")).resolve(); good = bad = 0  # A blank in the path, as in "Program Files".
EXE = ".exe" if WIN else ""; SERVER_NAME, UPDATER = "operalibre-server" + EXE, "operalibre-updater" + EXE
inside = lambda n: pathlib.Path(f"{n}.exe") if WIN else pathlib.Path(f"{n}.app/Contents/MacOS/operalibre-launcher") if MAC else pathlib.Path({"Open OperaLibre": "open-operalibre", "Stop OperaLibre": "stop-operalibre"}[n])
OPEN, STOP = inside("Open OperaLibre"), inside("Stop OperaLibre")


def check(what, ok, note=""):
    global good, bad
    good, bad = good + bool(ok), bad + (not ok)
    print("ok  " if ok else "FAIL", what, "" if ok else str(note)[:1500], flush=True)


def runs(pid):
    if WIN: return str(pid) in subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/NH"], capture_output=True, text=True).stdout
    s = subprocess.run(["ps", "-p", str(pid), "-o", "stat="], capture_output=True, text=True).stdout.strip()
    return bool(s) and s[0] != "Z"


def end(pid):
    if not runs(pid): return
    subprocess.run(["taskkill", "/PID", str(pid), "/F"] if WIN else ["kill", "-9", str(pid)], capture_output=True)


binary = work / ("fake" + EXE); (work / "fake.rs").write_text(SERVER.replace('Command::new("python3")', f"Command::new({json.dumps(sys.executable)})")); hook = work / "hook.py"; hook.write_text(DATA_HOOK)
subprocess.run(["rustc", "--edition=2024", str(work / "fake.rs"), "-o", str(binary)], check=True)


# Without what would open a window: the launcher shows its errors that way. On Windows it needs PowerShell for more than that.
tools = work / "tools"; tools.mkdir()
if not WIN:
    for n in ("ps", "sh", "python3"): (tools / n).symlink_to(shutil.which(n))


class Place:
    def __init__(s, name, **faults):
        s.root = work / name; s.package = s.root / "package"
        for d in (s.root / "data", s.root / "web", s.package / "web"): d.mkdir(parents=True)
        with socket.socket() as k: k.bind((HOST, 0)); s.port = k.getsockname()[1]
        (s.root / "server.config").write_text(f"port = {s.port}\ndata_dir = data\n"); (s.root / "VERSION.txt").write_text("1.0.0\n"); (s.package / "VERSION.txt").write_text("2.0.0\n"); seed_data(s.root / "data")
        for d in (s.root, s.package): shutil.copy2(binary, d / SERVER_NAME)
        for d in (OPEN, STOP): (s.root / d).parent.mkdir(parents=True, exist_ok=True); shutil.copy2(LAUNCHER, s.root / d)
        shutil.copy2(LAUNCHER, s.package / UPDATER); s.pids = set()
        s.env = dict(os.environ, TEST_ADDRESS=f"{HOST}:{s.port}", TEST_DATA_HOOK=str(hook), OPERALIBRE_NO_BROWSER="1", **({} if WIN else {"PATH": str(tools)}), **faults)

    def do(s, what, *more, wait=90):
        with open(s.root / "said", "w+") as f: r = subprocess.run([str(s.root / what), *more], env=s.env, cwd=work, stdout=f, stderr=f, timeout=wait); f.seek(0); r.args = r.args[0][-40:], *more, "said: " + f.read(), *(f"{n}: {(s.root / n).read_text()[-400:]}" for n in ("LAUNCH-ERROR.txt", "data/server.log") if (s.root / n).exists()); return r
    def pid(s):
        try: n = int((s.root / "data/operalibre-server.pid").read_text()); s.pids.add(n); return n
        except (OSError, ValueError): return None

    def update(s):
        old = s.pid(); p = subprocess.Popen([str(s.package / UPDATER), "--apply-update", str(s.package), "--install-root", str(s.root), "--server-pid", str(old), "--port", str(s.port), "--layout", "combined"], env=s.env, stdout=open(s.root / "said", "w"), stderr=subprocess.STDOUT)
        time.sleep(0.5); end(old); p.wait(timeout=120); out = (s.root / "said").read_text(); s.pid()
        return p.returncode, out, (s.root / "data/update-result.txt").read_text() if (s.root / "data/update-result.txt").exists() else ""

    def over(s):
        for n in s.pids: end(n)


def scenario(name, act, **faults):
    p = Place(name, **faults)
    try: act(p)
    except Exception as e: check(f"{name}: runs to its end", False, repr(e))
    finally: p.pid(); p.over()


def plain(p):
    r = p.do(OPEN); a = p.pid(); check("it starts", r.returncode == 0 and healthy(p.port) and a and runs(a), (r, (p.root / "data/server.log").read_text() if (p.root / "data/server.log").exists() else ""))
    r = p.do(OPEN); check("a second start finds it running", r.returncode == 0 and p.pid() == a, r)
    r = p.do(STOP); check("it stops", r.returncode == 0 and not runs(a) and p.pid() is None, r)
    r = p.do(STOP); check("stopping nothing is no error", r.returncode == 0, r)
    r = p.do(OPEN, "--stop"); check("--stop does the same", r.returncode == 0, r)
    if not WIN: check("the data is for its owner only", (p.root / "data").stat().st_mode & 0o777 == 0o700 and (p.root / "data/server.log").stat().st_mode & 0o777 == 0o600)


def stranger(p):
    other = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"]); (p.root / "data/operalibre-server.pid").write_text(str(other.pid)); r = p.do(STOP)
    check("a number that is somebody else's by now is left alone", r.returncode == 1 and "no longer belongs" in (p.root / "LAUNCH-ERROR.txt").read_text() and other.poll() is None, r); other.kill(); other.wait()
    (p.root / SERVER_NAME).unlink(); r = p.do(OPEN); check("a missing server is named", r.returncode == 1 and "is missing" in (p.root / "LAUNCH-ERROR.txt").read_text(), r)


def service(p):
    r = p.do(OPEN, "--service-start"); check("--service-start is for Linux", r.returncode == 1 and "only on Linux" in (p.root / "LAUNCH-ERROR.txt").read_text(), r)


def success(p):
    kept = p.root / "data/update-backups/1000"; (kept / "web/assets/deep").mkdir(parents=True); (kept / "web/assets/deep/x.js").write_text("x"); (kept / ".completed").write_text("")
    p.do(OPEN); (p.root / OPEN).write_bytes(b"old"); code, out, said = p.update()
    check("an update succeeds", code == 0 and said.startswith("Succeeded: 2.0.0") and healthy(p.port), (code, out, said)); check("with the new version and its data", (p.root / "VERSION.txt").read_text().strip() == "2.0.0" and read_data(p.root / "data") == (4, 1, ["before-update", "new-build"]))
    check("the launchers are new too", (p.root / OPEN).read_bytes() == LAUNCHER.read_bytes() and (p.root / STOP).read_bytes() == LAUNCHER.read_bytes()); check("an older copy is gone, all of it", not kept.exists(), [str(x) for x in kept.rglob("*")]); a = p.pid(); r = p.do(STOP); check("and the new one stops the new server", r.returncode == 0 and not runs(a), r)


def back(p):
    p.do(OPEN); code, out, said = p.update()
    check("an update that fails goes back", code == 1 and said.startswith("Failed:") and healthy(p.port) and (p.root / "VERSION.txt").read_text().strip() == "1.0.0", (code, out, said)); check("with the data of before", read_data(p.root / "data") == (4, 1, ["before-update"]), read_data(p.root / "data"))


def lost(p):
    p.do(OPEN); code, out, said = p.update(); check("a lost answer is asked for again", code == 0 and said.startswith("Succeeded"), (code, out, said))


try:
    scenario("plain", plain); scenario("stranger", stranger)
    if WIN or MAC: scenario("service", service)
    scenario("success", success); scenario("back", back, TEST_UNAVAILABLE_NEW="1", TEST_UPGRADE_DATA="1"); scenario("lost", lost, TEST_LOSE_COMMIT_REPLY="once")
finally: shutil.rmtree(work, ignore_errors=True)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
