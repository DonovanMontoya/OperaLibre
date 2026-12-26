"""One WebRTC data channel (rtc/) over a network of its own, bad in every way it can be, with webrtc-rs and with Chromium.
Usage: python3 verify_rtc.py SCRATCH_DIR [CASE...]   All cases but `big`, or those whose names begin with one of the words. Needs
build/rtcprobe (blood build rtcprobe.main), build/rustpeer (see rtctest/rustpeer) and a Playwright Chromium.
SENDER=rust runs the same cases with the Rust sender, to show that the tests are fair."""
import os, sys
if os.environ.get("OPL_ALONE") != "1": os.environ["OPL_ALONE"] = "1"; os.execvp("unshare", ["unshare", "-rn", "sh", "-c", 'ip link set lo up && ip link add own0 type dummy && ip addr add 10.77.0.1/32 dev own0 && ip link set own0 up multicast on && ip route add 224.0.0.0/4 dev own0 && exec "$@"', "sh", sys.executable, *sys.argv])
import concurrent.futures, json, pathlib, subprocess, random, re, threading, time, hashlib
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent / "rtctest"))
from pairs import *; from udprelay import Relay; from turn import Turn
work = pathlib.Path(sys.argv[1]).resolve(); work.mkdir(parents=True, exist_ok=True); want = sys.argv[2:]; good = bad = 0; WHO = os.environ.get("SENDER", "blood"); FARS = os.environ.get("FARS", "rust chromium").split()
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", f"{WHO}: {n}", "" if ok else str(note)[:700], flush=True)
def file(size):
    p = work / f"{size}.bin"
    if not p.exists():
        r = random.Random(size); t = p.with_suffix(f".{os.getpid()}")
        with open(t, "wb") as f:
            left = size; block = r.randbytes(1 << 20)
            while left: n = min(left, 1 << 20); f.write((left).to_bytes(8, "big") + block[8:n] if n >= 8 else block[:n]); left -= n
        t.rename(p)
    return p
def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        while b := f.read(1 << 20): h.update(b)
    return h.hexdigest()
def run(far, size, relay=None, ice=("[]", "[]"), limit=50, answer=lambda d: d, env={}, far_env={}, during=None):
    p = file(size); a, b = Side(sender(WHO, p, ice[0]), **env), Side(receiver(far, ice[1]), **far_env); t = time.monotonic()
    try:
        if during: x, y = meet(a, b, relay, answer, limit, lambda: during(a, b))
        else: x, y = meet(a, b, relay, answer, limit)
        x["took"] = round(time.monotonic() - t, 1); x["kb"] = a.most; x["cpu"] = a.cpu(); return x, y, p
    finally:
        a.end(); b.end()
        if relay: relay.close()
def whole(n, x, y, p): check(n, x.get("sha256") == y.get("sha256") == sha(p), (x, y)); return x.get("sha256") == y.get("sha256") == sha(p)
def ice(*servers): return json.dumps([{"urls": [u], "username": n, "credential": w} for u, n, w in servers])

def each(f):
    """Cases that mostly wait run for all receivers at once."""
    ts = [threading.Thread(target=f, args=(far,)) for far in FARS]; [t.start() for t in ts]; [t.join() for t in ts]
def turned(d): d = dict(d); d["sdp"] = re.sub(r"(a=fingerprint:sha-256 )(..)", lambda m: m[1] + ("00" if m[2] != "00" else "11"), d["sdp"]); return d
cases = {}
def case(f): cases[f.__name__.replace("_", "-")] = f; return f
@case
def plain():
    for far in FARS: x, y, p = run(far, 5_000_000); whole(f"5 MB to {far}, directly", x, y, p)
@case
def one_byte():
    for far in FARS: x, y, p = run(far, 1); whole(f"one byte to {far}", x, y, p)
def through(n, size, **how):
    for far in FARS:
        r = Relay(**how); x, y, p = run(far, size, r); whole(f"{n} to {far} ({x.get('took')} s, {r.dropped} dropped, {x.get('resent', '-')} sent again)", x, y, p)
@case
def loss(): through("3 MB with 2 % lost", 3_000_000, loss=.02)
@case
def much_loss(): through("400 KB with 12 % lost", 400_000, loss=.12, seed=3)
@case
def disorder(): through("3 MB with 5 % late by 30 ms and 3 ms of jitter", 3_000_000, late=.05, jitter=.003)
@case
def double(): through("3 MB with 20 % sent twice", 3_000_000, double=.2)
@case
def delay(): through("2 MB with 80 ms each way", 2_000_000, delay=.08)
@case
def everything(): through("1 MB with loss, doubles, delay and disorder", 1_000_000, loss=.03, double=.05, late=.05, delay=.02, jitter=.01, seed=5)
@case
def vanish():
    def one(far):
        r = Relay()
        def cut(a, b): time.sleep(1.2); r.dead = True
        x, y, p = run(far, 600_000_000, r, limit=45, during=cut)
        check(f"a silent network ends the sending in {x.get('took')} s", "error" in x and x["error"] != "silent", (x, y))
    each(one)
@case
def gone():
    def one(far):
        x, y, p = run(far, 20_000_000, limit=45, far_env={"STOP_AFTER": 3_000_000}); check(f"{far} that stops in the middle ends the sending in {x.get('took')} s", y.get("vanished") and "error" in x and x["error"] != "silent", (x, y))
    each(one)
@case
def fingerprint():
    def one(far): x, y, p = run(far, 1000, answer=turned, limit=12); check(f"nothing is sent to {far} when the fingerprint was changed", "sent" not in x and "received" not in y and "error" in x and x["error"] != "silent", (x, y))
    each(one)
@case
def stranger():
    """Someone in the middle who has the ICE password, and a certificate of their own."""
    def one(far):
        third = Side(receiver("rust")); held = {}
        def swap(d): held["d"] = d; return {**d, "sdp": re.sub(r"a=fingerprint:.*", re.search(r"a=fingerprint:.*", held["true"])[0], d["sdp"])}
        p = file(1000); a, b = Side(sender(WHO, p)), Side(receiver(far)); offer = json.dumps(a.line(15)); third.tell(offer); b.tell(offer)
        held["true"] = third.line(20)["sdp"].replace("\r", ""); a.tell(swap({**(d := b.line(20)), "sdp": d["sdp"].replace("\r", "").replace("\n", "\r\n")})); x, y = a.line(12), b.line(3)
        for s in (a, b, third): s.end()
        check(f"nothing is sent to a stranger in {far} with another certificate", "sent" not in x and "received" not in y and "error" in x and x["error"] != "silent", (x, y))
    each(one)
@case
def garbage():
    """Every datagram is joined by broken ones: changed, cut, lengthened, repeated, old, and pure noise."""
    for far in FARS:
        r = random.Random(11); old = []; count = [0]
        def change(way, d):
            old.append(d); old[:] = old[-300:]; out = [d]
            for _ in range(4):
                b = bytearray(r.choice(old)); how = r.randrange(6)
                if how == 0: b[r.randrange(len(b))] ^= 1 << r.randrange(8)
                elif how == 1: b = b[:r.randrange(len(b))]
                elif how == 2: b += r.randbytes(r.randrange(1, 300))
                elif how == 3: b[r.randrange(min(len(b), 60))] = 255
                elif how == 4: b = bytearray([r.choice([b[0], 0, 1, 20, 21, 22, 23, 64, 128])]) + r.randbytes(r.randrange(1200))
                out.insert(r.randrange(len(out) + 1), bytes(b)); count[0] += 1
            return out
        x, y, p = run(far, 6_000_000, Relay(change=lambda w, d: change(w, d) if w == "<" else d)); whole(f"6 MB from {far} among {count[0]} broken datagrams, {x.get('kb')} KB of memory at most", x, y, p)
@case
def relayed():
    for far in FARS:
        t = Turn({"me": "my word", "you": "your word"}); me, you = ice((f"turn:10.77.0.1:{t.port}?transport=udp", "me", "my word")), ice((f"turn:10.77.0.1:{t.port}?transport=udp", "you", "your word"))
        x, y, p = run(far, 1_500_000, ice=(me, you), env={"RELAY_ONLY": 1}, far_env={"RELAY_ONLY": 1}); time.sleep(.2)
        whole(f"1.5 MB to {far} with both sides behind a relay", x, y, p); check("the relay carried it and got its address back", t.passed > 2000 and t.refused == 0 and t.freed >= 1, (t.passed, t.refused, t.freed)); t.close()
@case
def relay_stale():
    for far in FARS[:1]:
        t = Turn({"me": "my word", "you": "your word"}, stale=1, life=20); me, you = ice((f"turn:10.77.0.1:{t.port}", "me", "my word")), ice((f"turn:10.77.0.1:{t.port}", "you", "your word"))
        x, y, p = run(far, 1_500_000, ice=(me, "[]"), env={"RELAY_ONLY": 1}); whole(f"1.5 MB through a relay that keeps asking again ({t.stales} times)", x, y, p); check("it did ask again", t.stales > 0, t.stales); t.close()
@case
def relay_refuses():
    for far in FARS[:1]:
        t = Turn({"me": "my word"}); x, y, p = run(far, 1000, ice=(ice((f"turn:10.77.0.1:{t.port}", "me", "a wrong word"), ("stun:10.77.0.1:9", "", "")), "[]")); whole("a relay that refuses and a server that is silent do not stop a direct way", x, y, p); check("and it was not asked for ever", 0 < t.refused < 12, t.refused); t.close()
@case
def reflexive():
    t = Turn(); a = Side(sender(WHO, file(1000), ice((f"stun:10.77.0.1:{t.port}", "", "")))); o = a.line(15); a.end(); t.close(); check("a STUN server is asked in time", "candidate" in o.get("sdp", ""), o)
@case
def wrap():
    if WHO == "blood":
        for far in FARS: x, y, p = run(far, 4_000_000, env={"FIRST_PIECE": 4294967000}); whole(f"4 MB to {far} while the numbers of pieces start over", x, y, p)
@case
def big():
    """Over 65536 messages each way, where the numbers of messages start over."""
    size = int(os.environ.get("BIG", 1_200_000_000))
    for far in FARS: x, y, p = run(far, size, limit=900); whole(f"{size / 1e9:.1f} GB to {far} in {x.get('seconds', 0):.0f} s, {x.get('kb')} KB of memory at most", x, y, p)
chosen = [n for n in cases if (any(n.startswith(w) for w in want) if want else n != "big")]
if len(chosen) == 1:
    try: cases[chosen[0]]()
    except Exception as e: check(chosen[0], False, repr(e))
    print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
# They mostly wait, so JOBS of them run at once, each by itself and for no longer than LIMIT seconds.
def one(n):
    try: x = subprocess.run([sys.executable, __file__, str(work), n], capture_output=True, text=True, timeout=int(os.environ.get("LIMIT", 100))); return x.stdout
    except subprocess.TimeoutExpired as e: return (e.stdout or b"").decode() + f"FAIL {WHO}: {n} took too long\n"
with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("JOBS", 4))) as pool:
    for out in pool.map(one, chosen):
        for l in out.splitlines():
            if l.startswith(("ok  ", "FAIL")): good += l.startswith("ok"); bad += l.startswith("FAIL"); print(l, flush=True)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
