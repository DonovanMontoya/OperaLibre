"""The change of servers with the settings of release/systemd/operalibre.service. Such a service has a /tmp of its own, and systemd removes
it as soon as the old server is gone, while the updater still has to start the new one there.
Usage: python3 verify_switch_service.py PATCHED_RUST_SERVER BLOOD_SERVER SCRATCH_DIR RUST_LAUNCHER   (SCRATCH_DIR not below /tmp)
The service runs as a unit of this user and has a network of its own, which the second half of this program enters too."""
import atexit, os, pathlib, re, shutil, subprocess, sys, time
here = pathlib.Path(__file__).resolve().parent; whole = (here / "verify_switch.py").read_text(); INSIDE = os.environ.get("SWITCH_SERVICE")
RELEASES, PORT, base = 18999, 24920, pathlib.Path(sys.argv[3]).resolve(); app = base / "app"; UNIT = INSIDE or f"opl-test-switch-{os.getpid()}"
def ctl(*a): return subprocess.run(["systemctl", "--user", *a], capture_output=True, text=True, timeout=120).stdout.strip()
def programs(): return [int(q.name) for q in pathlib.Path("/proc").iterdir() if q.name.isdigit() and os.access(q / "exe", os.R_OK) and os.readlink(q / "exe").startswith(str(app))]

if not INSIDE:
    assert not str(base).startswith("/tmp/"), "the service would not find SCRATCH_DIR"
    rust, launcher = sys.argv[1], sys.argv[4]; (base / "library").mkdir(parents=True); app.mkdir(); (app / "data").mkdir(); (app / "web").mkdir(); (base / "bin").mkdir()
    for q in ("ffmpeg", "ffprobe", "kill"): (base / "bin" / q).symlink_to(shutil.which(q))
    for n in range(3): (base / f"library/Book {n}").mkdir(); subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine=300:d={30 + n}", "-b:a", "16k", "-metadata", f"album=Book {n}", str(base / f"library/Book {n}/a.mp3")], check=True)
    shutil.copy2(rust, app / "operalibre-server"); [shutil.copy2(launcher, app / n) for n in ("operalibre-service", "stop-operalibre", "operalibre-updater")]; (app / "web/index.html").write_text("<title>web 2.0.0</title>"); (app / "VERSION.txt").write_text("2.0.0\n")
    (app / "server.config").write_text(f"port = {PORT}\nlibrary_root = {base / 'library'}\ndata_dir = data\nweb_dist_dir = web\nlibation_auto_refresh_hours = 0\nmin_download_free_gib = 0\n")
    keep = [l for l in (here / "../../release/systemd/operalibre.service").read_text().split("[Service]")[1].split("[Install]")[0].splitlines() if "=" in l and not l.startswith("#")]
    # What a user's own manager cannot do, or what names the real place.
    keep = [l for l in keep if l.split("=")[0] not in ("User", "Group", "WorkingDirectory", "ExecStart", "ReadWritePaths", "ProtectHome", "Type")]; assert "PrivateTmp=true" in keep
    head = whole[:whole.index("DATA = ")]; key = subprocess.run([sys.executable, "-c", "import base64; from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey as K; from cryptography.hazmat.primitives.serialization import Encoding as E, PublicFormat as F; print(base64.b64encode(K.from_private_bytes(bytes([11]) * 32).public_key().public_bytes(E.Raw, F.Raw)).decode())"], capture_output=True, text=True, check=True).stdout.strip()
    env = {"PATH": base / "bin", "HOME": base, "OPERALIBRE_NO_BROWSER": 1, "OPERALIBRE_TEST_FAULTS": 1, "OPERALIBRE_TEST_UPDATES": f"http://127.0.0.1:{RELEASES}/rust/", "OPERALIBRE_TEST_UPDATE_KEYS": key, "OPERALIBRE_TEST_VERSION": "2.0.0"}
    def away():
        for p in programs(): os.kill(p, 15)
        end = time.time() + 20
        while programs() and time.time() < end: time.sleep(.1)
        for p in programs(): os.kill(p, 9)
        ctl("stop", UNIT); ctl("reset-failed", UNIT)
    atexit.register(away)
    subprocess.run(["systemd-run", "--user", "-q", "--no-block", f"--unit={UNIT}", *(f"--property={l}" for l in keep), "--property=PrivateNetwork=true", f"--property=WorkingDirectory={app}", f"--property=ReadWritePaths={base}", *(f"--setenv={k}={v}" for k, v in env.items()), str(app / "operalibre-service"), "--service-start"], check=True)
    end = time.time() + 30
    while not (main := int(ctl("show", "-p", "MainPID", "--value", UNIT) or 0)) or not (app / "data/operalibre-server.pid").exists():
        assert time.time() < end, ctl("status", UNIT); time.sleep(.1)
    sys.exit(subprocess.run(["nsenter", "-t", str(main), "-U", "-n", "--preserve-credentials", sys.executable, "-W", "ignore", __file__, *sys.argv[1:]], env={**os.environ, "SWITCH_SERVICE": UNIT}).returncode)

# From here on inside the service's network. The scratch folder of the shared part is one of its own.
sys.argv[3] = str(base / "driver"); fixed = whole[:whole.index("LAYOUT = ")].replace('(here / "verify_updates.py").read_text()', f'''(here / "verify_updates.py").read_text().replace('(("127.0.0.1", 0), Page)', '(("127.0.0.1", {RELEASES}), Page)')'''); assert str(RELEASES) in fixed
exec(compile(fixed, "verify_switch.py", "exec"))
s = Server.__new__(Server); s.kind, s.home, s.root, s.data, s.port, s.tok = "rust", base, app, app / "data", PORT, None
def ready(): return s.ask("GET", "/api/health")[1]["ready"] and int((s.data / "operalibre-server.pid").read_text())
assert until(ready, 40), "never ready"; s.setup(); books = until(lambda: len(b := s.ask("GET", "/api/books")[1]) == 3 and b); release("2.0.0"); at = 0
def engine(): return s.ask("GET", f"{S}/channel")[1].get("engine")
check("the service starts the Rust server", engine() == "rust" and len(books) == 3)
for turn, to in enumerate(("blood", "rust", "blood", "rust")):
    at += 3.5; b = books[turn % 3]; r = s.ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": b["tracks"][0]["id"], "positionSeconds": at, "intentionalSeek": True}); was = ready(); (s.data / "update-result.txt").unlink(missing_ok=True)
    r = s.ask("POST", f"{S}/install", {"channel": "stable", "version": "2.0.0", "engine": to}); t = time.time(); done = until(lambda: (s.data / "update-result.txt").read_text().strip(), 90); now = until(lambda: ready() != was and ready(), 30)
    log = "\n".join((s.data / n).read_text()[-900:] for n in ("update.log", "server.log") if (s.data / n).exists())
    check(f"turn {turn + 1}: to the {to} server ({time.time() - t:.1f} s)", r[0] == 200 and now and engine() == to, (r, done, engine(), log))
    p = s.ask("GET", f"/api/books/{b['id']}/progress")[1]; check(f"turn {turn + 1}: the place is there", isinstance(p, dict) and p.get("positionSeconds") == at, p)
    print("     its /tmp is", "there" if now and os.path.isdir(f"/proc/{now}/root/tmp/.") and os.stat(f"/proc/{now}/root/tmp").st_nlink else "gone", flush=True)
print(f"\n{good} ok, {bad} failed"); sys.stdout.flush(); os._exit(bad > 0)
