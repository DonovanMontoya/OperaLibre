"""The server under systemd with the settings of release/systemd/operalibre.service, as a unit of this user that is gone afterwards.
Usage: python3 verify_systemd.py BLOOD_SERVER LAUNCHER SCRATCH_DIR (not below /tmp, which such a unit has of its own)"""
import atexit, http.client, json, os, pathlib, re, shutil, signal, socket, subprocess, sys, threading, time
exe, launcher, root = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); (root / "library/Book").mkdir(parents=True); (root / "data").mkdir(); (root / "home").mkdir(); good = bad = 0; UNIT = f"opl-test-{os.getpid()}"; PW = "correct horse battery"
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def ctl(*a): return subprocess.run(["systemctl", "--user", *a], capture_output=True, text=True, timeout=120)
shutil.copy2(exe, root / "operalibre-server"); [shutil.copy2(launcher, root / n) for n in ("operalibre-service", "stop-operalibre")]; (root / "library/Book/a.mp3").write_bytes(b"\xff\xfb\x90\x00" + os.urandom(400_000))
with socket.socket() as k: k.bind(("127.0.0.1", 0)); PORT = k.getsockname()[1]
(root / "server.config").write_text(f"port = {PORT}\nlibrary_root = library\ndata_dir = data\nlibation_auto_refresh_hours = 0\n")
unit = (pathlib.Path(__file__).parent / "../../release/systemd/operalibre.service").read_text(); keep = [l for l in unit.split("[Service]")[1].split("[Install]")[0].splitlines() if "=" in l and not l.startswith("#")]
# What a user's own manager cannot do, or what names the real place.
drop = ("User", "Group", "WorkingDirectory", "ExecStart", "ReadWritePaths", "ProtectHome", "Type"); props = [f"--property={l}" for l in keep if l.split("=")[0] not in drop] + [f"--property=WorkingDirectory={root}", f"--property=ReadWritePaths={root}"]; print("     " + " ".join(l for l in keep if l.split("=")[0] not in drop))
atexit.register(lambda: (ctl("stop", UNIT), ctl("reset-failed", UNIT)))
x = subprocess.run(["systemd-run", "--user", "-q", "--no-block", f"--unit={UNIT}", "--property=StartLimitIntervalSec=0", *props, f"--setenv=HOME={root / 'home'}", "--setenv=PATH=/none", str(root / "operalibre-service"), "--service-start"], capture_output=True, text=True); check("the unit starts", x.returncode == 0, x.stderr)
def ask(m, path, b=None, tok=None):
    c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
    try: c.request(m, path, json.dumps(b) if b is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {tok}"} if tok else {})}); x = c.getresponse(); return x.status, json.loads(x.read() or b"null")
    finally: c.close()
def up(most=20):
    t = time.time()
    while time.time() - t < most:
        try:
            if ask("GET", "/api/health")[1]["ready"]: return time.time() - t
        except (OSError, http.client.HTTPException, ValueError): pass
        time.sleep(.02)
def main(): return int(ctl("show", "-p", "MainPID", "--value", UNIT).stdout or 0)
def ours(): return sorted(int(q.name) for q in pathlib.Path("/proc").iterdir() if q.name.isdigit() and (lambda e: e.startswith(str(root)))(os.readlink(q / "exe") if os.access(q / "exe", os.R_OK) else ""))
t = up(); check(f"it answers ({t and round(t, 2)} s)", t is not None, ctl("status", UNIT).stdout[-600:]); tok = ask("POST", "/api/auth/setup", {"username": "ann", "password": PW})[1]["token"]; b = ask("GET", "/api/books", tok=tok)[1][0]
check("systemd watches the first process, which the launcher knows too", main() == int((root / "data/operalibre-server.pid").read_text()) and len(ours()) == 3, (main(), ours()))
gone = []; times = []
for i in range(12):
    at = 1 + i / 4; s = ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][0]["id"], "positionSeconds": at, "intentionalSeek": True}, tok)[0]; old = ours(); r = ctl("restart", UNIT); t = up(); times.append(t or 99)
    p = ask("GET", f"/api/books/{b['id']}/progress", tok=tok)[1] if t else None
    if r.returncode or not t or not p or p["positionSeconds"] != at: gone.append((i, r.stderr[:100], t, p, s))
    time.sleep(.3)
    if set(old) & set(ours()) or len(ours()) != 3: gone.append((i, "processes", old, ours()))
j = subprocess.run(["journalctl", "--user", "-u", UNIT, "--no-pager", "-o", "cat"], capture_output=True, text=True).stdout; check("systemd finds nothing left over between them", "remains running" not in j and "left-over" not in j, j[-600:])
check(f"12 restarts, each with the last place kept (up again after {max(times):.2f} s at most)", not gone, gone[:3])
m = main(); os.kill(m, signal.SIGKILL); t = time.time(); time.sleep(.2); w = up(30); check(f"killed, systemd starts it again ({w and time.time() - t:.1f} s)", w and main() not in (0, m), (main(), m)); time.sleep(1); check("nothing of the killed one stays", len(ours()) == 3, ours())
held = socket.create_connection(("127.0.0.1", PORT)); held.sendall(f"GET /api/books/{b['id']}/tracks/{b['tracks'][0]['id']}/stream HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {tok}\r\n\r\n".encode()); held.recv(100); t = time.time(); r = ctl("stop", UNIT); n = 0
while ours() and time.time() - t < 15: time.sleep(.05)
check(f"stopping it leaves nothing, even with a listener ({time.time() - t:.1f} s)", r.returncode == 0 and not ours(), (r.stderr, ours()))
print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
