"""Runs a sender and a receiver as two programs and carries their descriptions between them."""
import json, os, pathlib, select, subprocess, time
HERE = pathlib.Path(__file__).resolve().parent; BUILD = pathlib.Path(os.environ.get("RTC_BUILD", HERE.parent / "build"))
RUST, BLOOD = str(BUILD / "rustpeer/release/rustpeer"), str(BUILD / "rtcprobe")
def playwright():
    return os.environ.get("PLAYWRIGHT") or str(next(pathlib.Path.home().glob("Documents/GitHub/OperaLibre/node_modules/playwright-core")))
def browser():
    return os.environ.get("CHROMIUM") or str(sorted(pathlib.Path.home().glob(".cache/ms-playwright/chromium_headless_shell-*/*/chrome-headless-shell"))[-1])
def sender(kind, path, ice="[]"): return [{"rust": RUST, "blood": BLOOD}[kind], "send", str(path), ice]
def receiver(kind, ice="[]"): return [RUST, "recv", ice] if kind == "rust" else ["node", str(HERE / "chromium.mjs"), ice]
class Side:
    def __init__(s, command, **env):
        e = {**os.environ, "PLAYWRIGHT": playwright(), "CHROMIUM": browser(), **{k: str(v) for k, v in env.items()}}
        s.p = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE if not os.environ.get("LOUD") else None, env=e); s.left = b""; s.most = 0
    def line(s, limit):
        end = time.monotonic() + limit
        while b"\n" not in s.left:
            if not select.select([s.p.stdout], [], [], max(0, min(0.05, end - time.monotonic())))[0]:
                s.measure()
                if time.monotonic() > end: return {"error": "silent"}
                continue
            got = os.read(s.p.stdout.fileno(), 65536)
            if not got: return {"error": f"gone, exit {s.p.wait()}"}
            s.left += got
        text, s.left = s.left.split(b"\n", 1)
        return json.loads(text)
    def measure(s):
        try:
            for l in open(f"/proc/{s.p.pid}/status"):
                if l.startswith("VmHWM"): s.most = int(l.split()[1])
        except OSError: pass
    def tell(s, value):
        try: s.p.stdin.write((value if isinstance(value, str) else json.dumps(value)).encode() + b"\n"); s.p.stdin.flush()
        except OSError: pass
    def cpu(s):
        try: f = open(f"/proc/{s.p.pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
        except OSError: return 0
    def end(s):
        if s.p.poll() is None: s.p.kill()
        s.p.wait()
        for f in (s.p.stdin, s.p.stdout, s.p.stderr):
            if f:
                try: f.close()
                except OSError: pass
def meet(a, b, relay=None, answer=lambda d: d, limit=60, during=None):
    """Answers what each said last. `answer` may change the answer on its way."""
    offer = json.dumps(a.line(15))
    b.tell(relay.through(offer, True) if relay else offer)
    said = b.line(20)
    if "error" in said: return said, said
    said = json.dumps(answer(said))
    if relay: said = relay.through(said, False); relay.start()
    a.tell(said)
    if during: during()
    x = a.line(limit); y = b.line(min(limit, 15) if "error" in x else limit)
    return x, y
