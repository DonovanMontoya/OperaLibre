"""How much a server does while nobody asks for anything, and while one person listens: threads woken a second, and processor time.
A server that looks for work many times a second keeps a small computer warm and a laptop's battery busy.
Usage: python3 verify_idle.py RUST_SERVER BLOOD_SERVER SCRATCH_DIR [SECONDS=60]"""
import http.client, json, os, pathlib, shutil, socket, subprocess, sys, time
import processes
work, SECONDS = pathlib.Path(sys.argv[3]).resolve(), int((sys.argv + ["60"])[4]); bad = 0
# Under this many a second no single loop is looking for work.
QUIET, LISTENING = 10, 40


def check(name, ok, note=""):
    global bad; bad += not ok; print("ok  " if ok else "FAIL", name, "" if ok else note, flush=True)


def family(pid): return [pid] + [q for k in processes.kids(pid) for q in family(k)]


def woken(pids):
    """How often each thread went to sleep, and was woken again."""
    out = {}
    for p in pids:
        for t in pathlib.Path(f"/proc/{p}/task").iterdir():
            try: out[t.name] = int((t / "status").read_text().split("\nvoluntary_ctxt_switches:")[1].split()[0])
            except FileNotFoundError: pass
    return out


def measure(top, seconds, each=lambda: None):
    who = family(top); a, spent, began = woken(who), sum(map(processes.busy, who)), time.time()
    while time.time() - began < seconds: each(); time.sleep(2)
    b, took = woken(who), time.time() - began
    per = {t: (n - a.get(t, 0)) / took for t, n in b.items()}
    return sum(per.values()), (sum(map(processes.busy, who)) - spent) / took * 100, sorted(per.values(), reverse=True)[:8]


def run(name, exe):
    home = work / name; book = home / "library/Ann Author/A Book"; book.mkdir(parents=True); (home / "bin").mkdir()
    for tool in ("ffmpeg", "ffprobe"): (home / "bin" / tool).symlink_to(shutil.which(tool))
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=300:d=600", "-b:a", "64k", str(book / "a.mp3")], check=True)
    with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
    (home / "c").write_text(f"port = {port}\nlibrary_root = {home / 'library'}\ndata_dir = {home / 'data'}\n")
    p = subprocess.Popen([exe], env={"PATH": str(home / "bin"), "HOME": str(home), "OPERALIBRE_SERVER_CONFIG": str(home / "c")}, cwd=home, stdout=open(home / "log", "w"), stderr=subprocess.STDOUT)
    line = http.client.HTTPConnection("127.0.0.1", port, timeout=30); token = None

    def ask(method, path, body=None, **head):
        line.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json", **({"Authorization": f"Bearer {token}"} if token else {}), **head})
        with line.getresponse() as r: data = r.read(); return json.loads(data) if "json" in r.getheader("content-type", "") else data
    try:
        for _ in range(600):
            try:
                if ask("GET", "/api/health")["ready"]: break
            except (OSError, http.client.HTTPException): line.close()
            time.sleep(.1)
        token = ask("POST", "/api/auth/setup", {"username": "ann", "password": "correct horse battery"})["token"]
        b = ask("GET", "/api/books")[0]; track = b["tracks"][0]["id"]; time.sleep(15); at = 0

        def listen():
            nonlocal at
            at += 2; ask("PUT", f"/api/books/{b['id']}/progress", {"trackId": track, "positionSeconds": at})
            ask("GET", f"/api/books/{b['id']}/tracks/{track}/stream", Range=f"bytes={at * 8000}-{at * 8000 + 15999}")
        line.close(); quiet = measure(p.pid, SECONDS); busy = measure(p.pid, SECONDS, listen)
        for what, (wakes, share, most) in (("nobody there", quiet), ("one listener", busy)): print(f"     {name}, {what}: {wakes:.1f} threads woken a second, {share:.2f} % of a processor; most by one thread: {', '.join(f'{m:.1f}' for m in most)}", flush=True)
        return quiet[0], busy[0]
    finally: line.close(); p.terminate(); p.wait(30)


rust, blood = run("rust", sys.argv[1]), run("blood", sys.argv[2])
check("nothing looks for work while nobody is there", blood[0] < QUIET, f"{blood[0]:.1f} threads woken a second, Rust {rust[0]:.1f}")
check("one listener wakes only what answers", blood[1] < LISTENING, f"{blood[1]:.1f} threads woken a second, Rust {rust[1]:.1f}")
if not bad: shutil.rmtree(work)
sys.exit(bad > 0)
