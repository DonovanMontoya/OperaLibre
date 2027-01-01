#!/usr/bin/env python3
"""Runs the same situations through two launchers and compares what each says and leaves behind.

    verify_launcher.py RUST_LAUNCHER BLOOD_LAUNCHER SERVER

SERVER is a real OperaLibre server, used to measure starting and stopping. Everything happens in a scratch folder. The
updates themselves are covered by script/test_managed_handoff.py.
"""
import os, pathlib, re, shutil, signal, socket, subprocess, sys, tempfile, time

RUST, BLOOD, SERVER = (pathlib.Path(a).resolve() for a in sys.argv[1:4])
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-launcher-"))
good = bad = 0
# Without zenity, which would warn that there is no display.
tools = work / "tools"; tools.mkdir()
for n in ("sh", "kill", "sleep", "python3", "env"): (tools / n).symlink_to(shutil.which(n))

FAKE = r'''#!/usr/bin/env python3
import http.server, json, os, sys, time
mode = open("mode").read().split()
if mode[0] == "die": sys.exit(int(mode[1]))
if mode[0] == "kill": os.kill(os.getpid(), int(mode[1]))
open("seen", "w").write(json.dumps({"cwd": os.getcwd(), "trial": os.environ.get("OPERALIBRE_UPDATE_TRIAL"), "leader": os.getpgid(0) == os.getpid()}))
start = time.time()
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = {"ok": True, "ready": time.time() - start > 0.5} if mode[0] == "ok" else {"ok": True, "ready": False, "catalogueError": True}
        b = json.dumps(b).encode(); self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
print("server output", flush=True)
http.server.HTTPServer(("127.0.0.1", int(mode[-1])), H).serve_forever()
'''


def check(name, ok, seen=""):
    global good, bad
    if ok: good += 1
    else: bad += 1; print("FAIL", name, str(seen)[:700])


def port():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]


def alive(pid):
    try: return open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()[0] not in "ZX"
    except OSError: return False


def tree(root):
    out = {}
    for p in sorted(root.rglob("*")):
        out[str(p.relative_to(root))] = (oct(p.stat().st_mode & 0o777), p.read_text(errors="replace") if p.is_file() and p.stat().st_size < 65536 else None)
    return out


def situation(name, launcher, args, prepare, own="open-operalibre", env=None):
    """Runs one launcher in a fresh installation. Returns what can be compared, with ports, folders and numbers blotted out."""
    root = work / f"{name}-{'b' if launcher == BLOOD else 'r'}"; root.mkdir(); p = port()
    shutil.copy2(launcher, root / own)
    started = prepare(root, p); started = started if isinstance(started, list) else []
    r = subprocess.run([root / own, *args], capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL, cwd="/",
        env={"PATH": str(tools), "HOME": str(root), "OPERALIBRE_NO_BROWSER": "1", **(env or {})})
    pid = None
    for f in root.rglob("operalibre-server.pid"): pid = int(f.read_text()) if f.read_text().isdigit() else None
    left = [alive(x.pid) for x in started]
    if pid and pid > 1 and alive(pid) and str(root) in open(f"/proc/{pid}/cmdline").read() + os.readlink(f"/proc/{pid}/cwd"): os.kill(pid, signal.SIGKILL)
    for x in started:
        if x.poll() is None: x.kill()
        x.wait()
    files = tree(root); files.pop(own)
    lines = [f"exit {r.returncode}", f"others alive {left}", *("out " + x for x in r.stdout.splitlines()), *("err " + x for x in r.stderr.splitlines())]
    for name, (mode, text) in files.items(): lines.append(f"file {name} {mode} {re.sub('^[0-9]+$', 'PID', text or '') if name.endswith('.pid') else text}")
    return [re.sub(r"(process(?: ID)?) \d+", r"\1 N", x.replace(str(root), "ROOT").replace(str(p), "PORT")) for x in lines]


def installed(root, p, mode="ok", config="port = {p}\n"):
    (root / "operalibre-server").write_text(FAKE); (root / "operalibre-server").chmod(0o755)
    (root / "mode").write_text(f"{mode} {p}"); (root / "server.config").write_text(config.format(p=p))


def pid_file(root, text): (root / "data").mkdir(exist_ok=True); (root / "data/operalibre-server.pid").write_text(text)


def other(root):
    x = subprocess.Popen(["sleep", "60"]); pid_file(root, str(x.pid)); return [x]


CASES = {
    "starts": ([], lambda r, p: installed(r, p)),
    "starts-with-a-trial-token-around": ([], lambda r, p: installed(r, p), "open-operalibre", {"OPERALIBRE_UPDATE_TRIAL": "old"}),
    "data-dir-in-config": ([], lambda r, p: installed(r, p, config="# port = 1\nPORT = '{p}'\ndata-dir = \"my data\"\n")),
    "server-missing": ([], lambda r, p: (r / "server.config").write_text(f"port = {p}")),
    "server-is-a-folder": ([], lambda r, p: ((r / "server.config").write_text(f"port = {p}"), (r / "operalibre-server").mkdir()) and None),
    "server-cannot-run": ([], lambda r, p: (installed(r, p), (r / "operalibre-server").chmod(0o644)) and None),
    "server-dies": ([], lambda r, p: installed(r, p, "die 3")),
    "server-is-killed": ([], lambda r, p: installed(r, p, "kill 9")),
    "library-missing": ([], lambda r, p: installed(r, p, "broken")),
    "data-is-a-file": ([], lambda r, p: (installed(r, p), (r / "data").write_text("x")) and None),
    "stop-nothing": (["--stop"], lambda r, p: installed(r, p)),
    "stop-by-name": ([], lambda r, p: (installed(r, p), pid_file(r, "abc")) and None, "stop-operalibre"),
    "stop-bad-number": (["--stop"], lambda r, p: (installed(r, p), pid_file(r, "-5")) and None),
    "stop-gone": (["--stop"], lambda r, p: (installed(r, p), pid_file(r, "4194000")) and None),
    "stop-somebody-else": (["--stop"], lambda r, p: (installed(r, p), other(r))[1]),
    "supervised-without-server": (["--service-start"], lambda r, p: (r / "server.config").write_text(f"port = {p}")),
    "update-without-root": (["--apply-update", "/none"], lambda r, p: None),
}
for name, extra in {
    "update-without-pid": [], "update-bad-pid": ["--server-pid", "x", "--port", "1"], "update-without-port": ["--server-pid", "1"],
    "update-bad-port": ["--server-pid", "1", "--port", "70000"], "update-bad-layout": ["--server-pid", "1", "--port", "1", "--layout", "odd"],
    "update-no-package": ["--server-pid", "1", "--port", "1"],
}.items():
    CASES[name] = (extra, None)

for name, c in CASES.items():

    seen = []
    for launcher in (RUST, BLOOD):
        args, prepare, own, env = (list(c) + ["open-operalibre", None][len(c) - 2:])[:4]
        if prepare is None:
            # These name their own installation, which only exists once the run has begun.
            root = work / f"{name}-{'b' if launcher == BLOOD else 'r'}"
            args = ["--apply-update", str(root / "package"), "--install-root", str(root), *args]
            prepare = lambda r, p: installed(r, p)
        seen.append(situation(name, launcher, args, prepare, own, env))
    # On purpose: the log and the error note are never open to the group. Rust leaves that to the umask.
    modes = [re.search(r"^file \S*(?:server\.log|LAUNCH-ERROR\.txt) (\S+)", x) for x in seen[1]]
    check(name + ": private files", all(m is None or m[1] in ("0o600", "0o644") for m in modes), seen[1])
    seen = [[re.sub(r"^(file \S*(?:server\.log|LAUNCH-ERROR\.txt)) \S+", r"\1", x) for x in one] for one in seen]
    check(name, seen[0] == seen[1], "".join(f"\n  rust  {x!r}" for x in seen[0] if x not in seen[1]) + "".join(f"\n  blood {x!r}" for x in seen[1] if x not in seen[0]))

# How long a person waits, with a real server and an empty library.
times = {}
for turn in range(5):
    for who, launcher in (("rust", RUST), ("blood", BLOOD)):
        root = work / f"time-{who}-{turn}"; root.mkdir(); p = port(); shutil.copy2(SERVER, root / "operalibre-server"); shutil.copy2(launcher, root / "open-operalibre")
        (root / "library").mkdir(); (root / "server.config").write_text(f"port = {p}\nlibation_auto_refresh_hours = 0\n"); env = {"PATH": "/none", "HOME": str(root), "OPERALIBRE_NO_BROWSER": "1"}
        t = time.time(); a = subprocess.run([root / "open-operalibre"], env=env, capture_output=True, text=True, timeout=60); up = time.time() - t
        pid = int((root / "data/operalibre-server.pid").read_text()); check("a real server starts", a.returncode == 0 and alive(pid), a.stderr + (root / "data/server.log").read_text())
        env["PATH"] = str(tools)  # Rust runs the kill program.
        t = time.time(); b = subprocess.run([root / "open-operalibre", "--stop"], env=env, capture_output=True, text=True, timeout=60); down = time.time() - t
        check("a real server stops", b.returncode == 0 and not alive(pid) and not (root / "data/operalibre-server.pid").exists(), b.stderr)
        times.setdefault(who, []).append((up, down))
for who, t in times.items(): print(f"{who}: start {sorted(x[0] for x in t)[2] * 1000:.0f} ms, stop {sorted(x[1] for x in t)[2] * 1000:.0f} ms")
shutil.rmtree(work)
print(f"{good} ok, {bad} failed")
sys.exit(bad > 0)
