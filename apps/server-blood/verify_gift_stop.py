"""Attacks on stopping a gift, found in a security review: the real broker code stands behind a proxy that can be slow.
Usage: python3 verify_gift_stop.py PATCHED_RUST_SERVER BLOOD_SERVER GIFTPROBE SCRATCH_DIR CASE...   Without a CASE, all but `guess`, which shows what the design tells a broker."""
import pathlib, sys
src = (pathlib.Path(__file__).resolve().parent / "verify_sending.py").read_text(); top, end = src.split("chosen_cases = ", 1)
exec(compile(top, str(pathlib.Path(__file__).resolve().parent / "verify_sending.py"), "exec"))
import http.server as hs
cases.clear(); slow = {}
class Proxy(hs.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_POST(s):
        raw = s.rfile.read(int(s.headers.get("content-length") or 0)); action = s.path.split("/")[1]; wait = slow.get(action, slow.get("*", 0)); time.sleep(wait)
        try:
            c = http.client.HTTPConnection("127.0.0.1", int(ORIGIN.rsplit(":", 1)[1]), timeout=20); c.request("POST", s.path, raw, {k: v for k, v in s.headers.items() if k.lower() in ("content-type", "authorization")}); x = c.getresponse(); d = x.read()
            s.send_response(x.status)
            for k in ("content-type", "x-signaling-generation"):
                if x.headers.get(k): s.send_header(k, x.headers[k])
            if x.status != 204: s.send_header("content-length", str(len(d)))
            s.end_headers(); s.wfile.write(d)
        except OSError: s.close_connection = True
proxy = hs.ThreadingHTTPServer(("127.0.0.1", 0), Proxy); proxy.daemon_threads = True; threading.Thread(target=proxy.serve_forever, daemon=True).start(); SECURE = f"http://127.0.0.1:{proxy.server_port}"
R.stop(); setup(B, brokerOrigin=SECURE)
def bo():
    """A second account that exists, whatever the case before did to it."""
    x = B.ask("POST", "/api/users", {"username": "Bo", "password": PW})
    if x[0] == 200: B.ids["Bo"] = x[1]["id"]
    B.keys["Bo"] = B.ask("POST", "/api/auth/login", {"username": "Bo", "password": PW})[1]["token"]; assert B.ask("GET", "/api/auth/me", who="Bo")[0] == 200
size = lambda g: g.into.stat().st_size if g.into.exists() else 0
class Drip:
    """Lets a receiving program run for a moment at a time, so that a small book takes minutes."""
    def __init__(s, g, on=.004, off=.35): s.g, s.go = g, True; s.t = threading.Thread(target=s.run, args=(on, off), daemon=True); s.t.start()
    def run(s, on, off):
        while s.go and s.g.side.p.poll() is None: os.kill(s.g.side.p.pid, signal.SIGSTOP); time.sleep(off); os.kill(s.g.side.p.pid, signal.SIGCONT); time.sleep(on)
    def end(s): s.go = False; s.t.join(2); s.g.side.p.poll() is None and os.kill(s.g.side.p.pid, signal.SIGCONT); s.g.side.end()
def patient(m, p, b=None, who="Ann"):
    c = http.client.HTTPConnection("127.0.0.1", B.port, timeout=150); d = json.dumps(b) if b is not None else None; c.request(m, p, d, {"Authorization": f"Bearer {B.keys[who]}", "X-Forwarded-Proto": "https", **({"Content-Type": "application/json"} if d else {})}); x = c.getresponse(); d = x.read(); c.close(); return x.status, d.decode("utf-8", "replace")[:200]
def flowing(name):
    x = give(B, "Big"); assert x[0] == 200, x; g = Guest(x[1]["giftUrl"], name=name); g.open(); g.meet(); until(lambda: size(g) > 200_000); return x, g, Drip(g)
def watch(g, act, limit=75):
    """Does `act` beside the transfer. Answers what it said, when, and what arrived from the moment it was asked."""
    t = time.time(); at = size(g); said = []; h = threading.Thread(target=lambda: said.append((act(), round(time.time() - t, 1)))); h.start(); h.join(limit); a = size(g); time.sleep(3); return said, at, a, size(g)

@case
def revoke_waits():
    """Someone else's revocation waits for a slow broker. The owner's own revocation waits behind it."""
    bo(); others = [give(B, "Plain", who="Bo") for _ in range(2)]; assert all(o[0] == 200 for o in others), others; x, g, d = flowing("rev"); slow.update(cleanup=20, reserve=20)
    for o in others: threading.Thread(target=patient, args=("DELETE", "/api/shares/" + o[1]["managementToken"], None, "Bo"), daemon=True).start()
    time.sleep(1.5); said, before, after, later = watch(g, lambda: patient("DELETE", "/api/shares/" + x[1]["managementToken"])); d.end(); slow.clear()
    check(f"a gift taken back stops at once (asked at {before} bytes, answered {said}, {after} bytes by then, {later} three seconds later)", after - before < 2_000_000 and later - after < 200_000 and sent(B, x)["revoked"], (said, sent(B, x)["revoked"]))
@case
def switch_waits():
    """The owner's cleanup waits for a slow broker. Turning gifts off waits behind it."""
    bo(); others = [give(B, "Plain", who="Bo") for _ in range(2)]; assert all(o[0] == 200 for o in others), others; x, g, d = flowing("swi"); tell("/test/down1"); [patient("DELETE", "/api/shares/" + o[1]["managementToken"], None, "Bo") for o in others]; tell("/test/down0"); slow.update(cleanup=20, reserve=20)
    threading.Thread(target=patient, args=("POST", f"{C}/cleanup", {}), daemon=True).start(); time.sleep(1.5); said, before, after, later = watch(g, lambda: patient("PUT", f"{SWITCH}/enabled", {"enabled": False})); on = B.ask("GET", SWITCH)[1]["enabled"]; d.end(); slow.clear()
    check(f"turning gifts off stops them at once (asked at {before} bytes, answered {said}, {after} bytes by then, {later} three seconds later, still on: {on})", after - before < 2_000_000 and later - after < 200_000 and not on, said); B.ask("PUT", f"{SWITCH}/enabled", {"enabled": True})
@case
def withdraw_waits():
    """An account is deleted while the owner's cleanup waits for a slow broker."""
    bo(); y = give(B, "Plain", who="Bo"); assert y[0] == 200, y; g = Guest(y[1]["giftUrl"], name="wit"); g.open(); mine = [give(B, "Plain") for _ in range(3)]; tell("/test/down1"); [patient("DELETE", "/api/shares/" + o[1]["managementToken"]) for o in mine]; tell("/test/down0"); slow.update(cleanup=20, reserve=20)
    h = threading.Thread(target=patient, args=("POST", f"{C}/cleanup", {})); h.start(); time.sleep(1.5); t = time.time(); c = patient("DELETE", f"/api/users/{B.ids['Bo']}"); took = time.time() - t; h.join(); slow.clear(); time.sleep(3); rev = sent(B, y)["revoked"]; live = len(senders(B))
    try: said = g.take(limit=20)
    except AssertionError as e: said = {"error": f"refused {e}"}
    check(f"the gift of a deleted account is not sent (deleted: {c[0]} after {took:.0f} s; with the broker well again, revoked: {rev}, processes: {live}, recipient: { {k: said.get(k) for k in ('received', 'error')} })", c[0] in (200, 204) and rev and "received" not in said, said)
@case
def start_race():
    """A sender's account goes while their gift is being made."""
    bo(); slow.update(claim=4); got = []; h = threading.Thread(target=lambda: got.append(give(B, "Plain", who="Bo"))); h.start(); until(lambda: any(not y["revoked"] for y in B.doc(GIFTS) or [])); time.sleep(1); c = patient("DELETE", f"/api/users/{B.ids['Bo']}"); d = B.doc(GIFTS)[-1]; h.join(); slow.clear(); x = got[0]; live = len(senders(B)); said = "no link"
    if x[0] == 200: g = Guest(x[1]["giftUrl"], name="race"); g.open(); said = g.take(limit=20)
    check(f"a gift revoked while it was made is not sent (account gone: {c[0]}, revoked: {d['revoked']}, made: {x[0]}, processes: {live}, recipient: {said if isinstance(said, str) else {k: said.get(k) for k in ('received', 'error')}})", c[0] in (200, 204) and x[0] != 401 and d["revoked"] and "received" not in said, (c, x, said))
@case
def resume_race():
    """A gift is taken back while a restarted server is about to send it on."""
    setup(B, brokerOrigin=SECURE, retainSenderState=True); x = give(B, "Plain"); assert x[0] == 200, x; g = Guest(x[1]["giftUrl"], name="resu"); g.open(); B.stop(); B.start(); assert not senders(B); slow.update(session=4); got = []; h = threading.Thread(target=lambda: got.append(patient("POST", f"{C}/recover", {}))); h.start(); time.sleep(2); c = patient("DELETE", "/api/shares/" + x[1]["managementToken"]); h.join(); slow.clear(); live = len(senders(B)); rev = sent(B, x)["revoked"]
    try: said = g.take(limit=20)
    except AssertionError as e: said = {"error": f"refused {e}"}
    check(f"a gift taken back while it is resumed is not sent (taken back: {c}, revoked: {rev}, recover: {got}, processes: {live}, recipient: { {k: said.get(k) for k in ('received', 'error')} })", "received" not in said, said)
@case
def tarpit():
    """A broker that takes connections and does not answer. The sender promises to stop after five seconds."""
    x, g, d = flowing("tar"); slow["*"] = 60; t = time.time(); until(lambda: not (lambda a: (time.sleep(1.2), size(g) > a)[1])(size(g)), 45); took = time.time() - t; d.end(); slow.clear(); check(f"sending stops within about 5 s when the broker falls silent ({took:.0f} s)", took < 8, took)
@case
def one_of_many():
    """Every process has its own pipe: ending one must not need the others to end. And no key where others can read it."""
    x = [give(B, "Plain", [chosen("Plain")[0]]) for _ in range(4)]; assert all(y[0] == 200 for y in x), x; p = senders(B); keys = [dict(urllib.parse.parse_qsl(y[1]["giftUrl"].partition("#")[2]))["key"] for y in x]
    seen = b"".join(pathlib.Path(f"/proc/{q}/{n}").read_bytes() for q in p for n in ("cmdline", "environ")); check("no key or room in arguments or environment", not any(k.encode() in seen for k in keys) and SECRET.encode() not in seen); t = time.time(); c = patient("DELETE", "/api/shares/" + x[0][1]["managementToken"]); gone = until(lambda: len(senders(B)) == 3, 8); check(f"the first of four ends alone, in {time.time() - t:.1f} s", c[0] == 204 and gone, (c, len(senders(B)))); print("   core limit:", [l for l in pathlib.Path(f"/proc/{senders(B)[0]}/limits").read_text().splitlines() if "core" in l], pathlib.Path("/proc/sys/kernel/core_pattern").read_text().strip()); print("   files left:", sorted((str(f.relative_to(B.data)), oct(f.stat().st_mode & 0o777)) for f in B.data.rglob("*") if f.is_file() and ("gift" in str(f) or "download-temp" in str(f))))
@case
def guess():
    """A broker without the link's key asks whether the archive begins with bytes it guesses, and reads the offer."""
    x = give(B, "Plain"); g = Guest(x[1]["giftUrl"], name="gue"); g.open(); real = g.key; g.key = bytes(32); g.begin(); out = []
    for n, p in (("right", b"PK\3\4"), ("wrong", b"PK\3\5")):
        if out: g.begin()
        g.send(1, "ready", {"challenge": b64(os.urandom(32)), "resume": {"offset": 4, "prefixSha256": hx(p)}}); m = until(lambda: json.loads(g.ask("poll", generation=g.n, after=0)[1] or b"[]"), 9); out.append((n, json.loads(unb64(json.loads(m[0]["message"])["payload"])) if m else None))
    a, b = out[0][1], out[1][1]; check(f"a broker learns nothing about the book (right guess answered: {a is not None}, wrong guess answered: {b is not None}, archive hash and size in the clear: {a and (a['archiveSha256'][:12], a['archiveSize'])})", (a is None) == (b is None) and not a, "")
if not WANT: cases.pop("guess")
exec(compile("chosen_cases = " + end, "end", "exec"))
