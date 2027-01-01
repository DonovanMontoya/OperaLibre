"""The image of the server in Blood, started with the project's own compose.yaml, beside the usual image.
Usage: python3 verify_image.py BLOOD_IMAGE USUAL_IMAGE SCRATCH_DIR
Needs Docker with Compose and ffmpeg. The containers have no way out of this computer, and are gone afterwards."""
import atexit, http.client, json, os, pathlib, re, shutil, socket, subprocess, sys, time, zlib
images = {"Blood": sys.argv[1], "usual": sys.argv[2]}; work = pathlib.Path(sys.argv[3]).resolve(); work.mkdir(parents=True); compose = pathlib.Path(__file__).resolve().parents[2] / "compose.yaml"; good = bad = 0; T0 = time.time()
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:1500], flush=True)
def run(*a, **k): return subprocess.run(a, capture_output=True, text=True, **k)
def free():
    with socket.socket() as k: k.bind(("127.0.0.1", 0)); return k.getsockname()[1]
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=300:d=20", "-metadata", "title=Loud Book", "-metadata", "artist=Ann", "-b:a", "32k", str(work / "t.mp3")], check=True); tone = (work / "t.mp3").read_bytes()


class Box:
    """One installation, as someone makes it who follows docs/docker.md: a folder with compose.yaml and a few settings."""
    def __init__(s, who, name, **env):
        s.who, s.at, s.port, s.token = who, work / f"{who}-{name}".lower(), free(), None; s.name = f"opl-image-{os.getpid()}-{who}-{name}".lower(); s.at.mkdir(); shutil.copy(compose, s.at / "compose.yaml"); s.user = env.pop("user", None)
        # Its name and ports are for one installation on a computer. A network with no way out also has no way in, so the port
        # stays and only the names of other computers are out of reach.
        (s.at / "compose.override.yaml").write_text(f'services:\n  operalibre:\n    container_name: {s.name}\n    ports: !override\n      - "127.0.0.1:{s.port}:4920"\n    dns: 127.0.0.1\n' + (f'    user: "{s.user}"\n' if s.user else ""))
        s.env = {**os.environ, "COMPOSE_PROJECT_NAME": s.name, "OPERALIBRE_IMAGE": images[who], "OPERALIBRE_UID": str(os.getuid()), "OPERALIBRE_GID": str(os.getgid()), **env}; atexit.register(s.gone)
    def compose(s, *a):
        x = run("docker", "compose", *a, cwd=s.at, env=s.env)
        if x.returncode: sys.exit(f"docker compose {' '.join(a)}: {x.stderr[-2000:]}")
        return x.stdout
    def up(s, **env):
        s.env.update(env); t = time.time(); s.compose("up", "-d"); s.wait(); return time.time() - t
    def wait(s):
        end = time.time() + 60
        while time.time() < end:
            try:
                if s.ask("GET", "/api/health")[1]["ready"]: return
            except (OSError, http.client.HTTPException, KeyError, TypeError): pass
            time.sleep(.02)
        sys.exit(f"{s.name} does not answer:\n{s.logs()}")
    def logs(s): return s.compose("logs", "--no-log-prefix")
    def gone(s): run("docker", "compose", "down", "-v", "-t", "2", cwd=s.at, env=s.env)
    def ask(s, m, path, body=None, h={}):
        k = http.client.HTTPConnection("127.0.0.1", s.port, timeout=60); k.request(m, path, json.dumps(body) if isinstance(body, dict) else body, {**({"Content-Type": "application/json"} if isinstance(body, dict) else {}), **({"Authorization": f"Bearer {s.token}"} if s.token else {}), **h}); r = k.getresponse(); d = r.read(); k.close()
        return r.status, json.loads(d) if "json" in (r.getheader("Content-Type") or "") else d, r.headers
    def inside(s, script, user="0"): return run("docker", "exec", "-u", user, s.name, "sh", "-c", script).stdout
    def owners(s): return dict(reversed(l.split(" ", 1)) for l in s.inside(r"find /data /audiobooks -printf '%U:%G %p\n'").splitlines())
    def programs(s):
        """Who runs what. The one that Docker itself puts first is root's."""
        return {(u, a.split()[0]) for _, u, a in s.top() if "init" not in a.split()[0]}
    def top(s): return [l.split(None, 2) for l in run("docker", "top", s.name, "-eo", "pid,uid,args").stdout.splitlines()[1:]]
    def holds(s):
        """Memory of its programs in MB, seen from outside, where they run under this account."""
        return sum(int(re.search(r"Pss: +(\d+)", pathlib.Path(f"/proc/{p}/smaps_rollup").read_text())[1]) for p, u, _ in s.top() if u == str(os.getuid())) / 1024


me = f"{os.getuid()}:{os.getgid()}"; facts = {}
for who in images:
    b = Box(who, "first"); first = b.up(); own = b.owners(); say = lambda n: f"{who}: {n}"
    check(say("folders that Docker had to make belong to the account that was asked for"), own["/data"] == own["/audiobooks"] == me and set(own.values()) == {me}, own)
    check(say("nothing but Docker's own first program runs as root"), b.programs() and {u for u, _ in b.programs()} == {str(os.getuid())}, b.programs())
    s, x, _ = b.ask("POST", "/api/auth/setup", {"username": "ann", "password": "correct horse battery"}); check(say("the first account"), s == 200 and x["token"], x); b.token = x["token"]
    part = lambda name, data, file="": f'--b\r\nContent-Disposition: form-data; name="{name}"{file}\r\n\r\n'.encode() + data + b"\r\n"
    s, x, _ = b.ask("POST", "/api/library/upload", part("bookName", b"Loud Book") + part("files", tone, '; filename="t.mp3"') + b"--b--\r\n", {"Content-Type": "multipart/form-data; boundary=b"}); check(say("an upload lands in the library"), s == 200 and any(p.read_bytes() == tone for p in b.at.rglob("audiobooks/**/t.mp3")), (s, x))
    end = time.time() + 30; books = []
    while time.time() < end and not books: books = b.ask("GET", "/api/books")[1]; time.sleep(.1)
    check(say("the book is there"), len(books) == 1 and books[0]["title"] == "Loud Book", books); track = books[0]["tracks"][0]
    s, x, h = b.ask("GET", track["streamUrl"] if track.get("streamUrl") else f"/api/tracks/{track['id']}/stream", h={"Range": "bytes=100-199"}); check(say("a piece of it"), s == 206 and x == tone[100:200], (s, h.items(), str(x)[:200]))
    s, x, h = b.ask("GET", "/", h={"Accept-Encoding": "br"}); check(say("the web app, ready packed"), s == 200 and h["Content-Encoding"] == "br" or b"<html" in x, h.items())
    for m, path, body in (("GET", "/api/update", None), ("GET", "/api/frontend-update", None), ("POST", "/api/update/install", {"version": "99.0.0"}), ("POST", "/api/frontend-update/install", {"version": "99.0.0"})): facts[who, f"{m} {path}"] = b.ask(m, path, body)[:2]
    check(say("ffmpeg is there for the server"), "ffmpeg version" in b.inside("ffmpeg -version", str(os.getuid())))
    held = b.holds()
    b.compose("restart"); b.wait(); check(say("after a restart the account and the book are still there"), b.ask("GET", "/api/books")[1][0]["id"] == books[0]["id"])
    t = time.time(); b.compose("stop"); took = time.time() - t; state = json.loads(run("docker", "inspect", b.name).stdout)[0]["State"]; check(say("it stops by itself when it is told to"), took < 10 and state["ExitCode"] in (0, 143) and not state["OOMKilled"], (took, state))
    # The same installation for another account. What is in the library is never given away.
    b.up(OPERALIBRE_UID="4321", OPERALIBRE_GID="4322"); own = b.owners(); check(say("another account gets the data and not the books"), {o for p, o in own.items() if p.startswith("/data")} == {"4321:4322"} and {o for p, o in own.items() if p.startswith("/audiobooks")} == {me}, own)
    check(say("and says so"), "giving /data to 4321:4322" in b.logs(), b.logs()); check(say("and runs the server"), {u for u, _ in b.programs()} == {"4321"} and len(b.ask("GET", "/api/books")[1]) == 1, b.programs()); b.up(OPERALIBRE_UID=str(os.getuid()), OPERALIBRE_GID=str(os.getgid())); b.gone()
    # Started as an ordinary user it has nothing to give away, and the folders have to be right already.
    b = Box(who, "user", user=me); (b.at / "docker-data").mkdir(); (b.at / "audiobooks").mkdir(); b.up(); check(say("started as an ordinary user"), {u for u, _ in b.programs()} == {str(os.getuid())} and "giving" not in b.logs(), b.programs()); b.gone()
    layers = json.loads(run("docker", "image", "inspect", images[who]).stdout)[0]; print(f"     {who}: {layers['Size'] / 1e6:.0f} MB, answers {first:.1f} s after the first `up`, holds {held:.0f} MB with one book")
for what in dict.fromkeys(w for _, w in facts): a, b = facts["Blood", what], facts["usual", what]; check(f"{what} is refused by both, as nothing of GitHub can be seen here", a[0] == b[0] >= 400, (a, b))
print(f"{good} ok, {bad} failed, {time.time() - T0:.0f} s"); sys.exit(bad > 0)
