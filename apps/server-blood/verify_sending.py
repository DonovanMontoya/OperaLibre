"""Sending book gifts, with either server, the broker's real code and recipients that are not this package: webrtc-rs and
Chromium. Usage: python3 verify_sending.py PATCHED_RUST_SERVER BLOOD_SERVER GIFTPROBE SCRATCH_DIR [CASE...]
Set up by the first part of verify_gifts.py, on the same made-up library and in the same closed network. Needs what
verify_rtc.py needs. GIFT_ARCHIVE names crates/gift-archive built as a library, the phone apps' own check of an archive."""
import os, pathlib, sys
HERE = pathlib.Path(__file__).resolve().parent; WANT = sys.argv[5:]; argv = sys.argv; sys.argv = sys.argv[:5]
if os.environ.get("OPL_ALONE") != "1":
    os.environ["OPL_ALONE"] = "1"; import subprocess as sp
    # An authority of this test's own, which only programs started below will find among the ones they trust.
    tls = pathlib.Path(sys.argv[4] + "-tls").resolve(); tls.mkdir(parents=True); ssl = lambda *a: sp.run(["openssl", *a], cwd=tls, check=True, capture_output=True); (tls / "ext").write_text("subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature\nbasicConstraints=critical,CA:FALSE\n")
    ssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-subj", "/CN=gift test", "-days", "3", "-addext", "keyUsage=critical,keyCertSign"); ssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "site.key", "-out", "site.csr", "-subj", "/CN=localhost"); ssl("x509", "-req", "-in", "site.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-extfile", "ext", "-out", "site.pem")
    system = pathlib.Path("/etc/ssl/certs/ca-certificates.crt"); (tls / "all.pem").write_bytes(system.read_bytes() + (tls / "ca.pem").read_bytes()); os.environ["TLS"] = str(tls / "site")
    os.execvp("unshare", ["unshare", "-rnm", "sh", "-c", f'mount --bind "{tls}/all.pem" {system} && ' + 'ip link set lo up && ip link add own0 type dummy && ip addr add 10.77.0.1/32 dev own0 && ip link set own0 up multicast on && ip route add 224.0.0.0/4 dev own0 && exec "$@"', "sh", sys.executable, *argv])
first_part = (HERE / "verify_gifts.py").read_text().split("\n# The switch.\n")[0]; mark = "# Books and accounts get random ids"; assert mark in first_part
# One more book, that takes a moment to send.
exec(compile(first_part.replace(mark, 'track(lib / "Big" / "big.mp3", "Big", "Big"); f = open(lib / "Big" / "big.mp3", "ab"); [f.write(r.randbytes(1 << 20)) for _ in range(40)]; f.close()\n' + mark, 1), "verify_gifts.py", "exec"))
sys.path.insert(0, str(HERE / "rtctest"))
import base64, ctypes, io, signal, urllib.parse, urllib.request
from pairs import Side, receiver; from turn import Turn
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
b64 = lambda b: base64.urlsafe_b64encode(b).decode().rstrip("="); unb64 = lambda s: base64.urlsafe_b64decode(s + "=" * (-len(s) % 4)); hx = lambda b: hashlib.sha256(b).hexdigest()
worker = os.environ.get("BROKER_WORKER") or str(pathlib.Path.home() / "Documents/OperaLibre-blood-trial/rust-gifts/apps/server/src/share_broker_worker.json")
node = subprocess.Popen(["node", str(HERE / "rtctest/broker.mjs"), worker], stdout=subprocess.PIPE, env={**os.environ, "OWNER_SECRET": SECRET}); atexit.register(node.kill); ORIGIN, SECURE = node.stdout.readline().decode().split()
def tell(path, body=None, method="POST"):
    try:
        with urllib.request.urlopen(urllib.request.Request(ORIGIN + path, json.dumps(body or {}).encode(), {"content-type": "application/json"}, method=method), timeout=20) as x: return x.status, x.read(), x.headers
    except urllib.error.HTTPError as e: return e.code, e.read(), e.headers

class Guest:
    """The recipient, as apps/web/src does it: giftRecipientTransport, giftRecipientRecovery and giftRecoveryPeer."""
    def __init__(s, link, far="rust", name="guest"):
        q = dict(urllib.parse.parse_qsl(link.partition("#")[2])); s.link = q; s.far = far; s.cap = json.loads(unb64(q["gift"])); s.claim = json.loads(s.cap["payload"]); s.room = s.claim["room"]; s.key = unb64(q["key"]); s.sign = Ed25519PublicKey.from_public_bytes(unb64(q["signing"])); s.secret = b64(os.urandom(32)); s.n = 0; s.side = None
        s.into = work / f"{name}-{s.room[:8]}.zip"; assert q["broker"] in (ORIGIN, SECURE)
    def ask(s, action, **k): return tell(f"/{action}/{s.room}", {**s.cap, "recoverySecret": s.secret, **k})
    def open(s):
        c, b, _ = tell(f"/preview-read/{s.room}", s.cap); p = json.loads(b); e = json.loads(AESGCM(s.key).decrypt(unb64(p["nonce"]), unb64(p["ciphertext"]), b"operalibre-gift-preview-v1")); raw = unb64(e["payload"]); s.sign.verify(unb64(e["signature"]), raw); s.shown = json.loads(raw); assert s.shown["giftId"] == s.link["id"] and s.shown["room"] == s.room; return s.shown
    def begin(s):
        """The first acceptance claims the room; every attempt takes a new generation."""
        if not s.n: x = tell(f"/recovery-claim/{s.room}", {**s.cap, "recoverySecret": s.secret}); assert x[0] == 204, x
        x = s.ask("recovery-successor", nonce=b64(os.urandom(24))); assert x[0] == 200, x; new = json.loads(x[1]); g = json.loads(s.ask("session")[1])["generation"]
        x = s.ask("resume", nextPayload=new["payload"], nextSignature=new["signature"], generation=g); assert x[0] == 204, x; s.cap = {k: new[k] for k in ("payload", "signature")}; s.n = int(x[2]["x-signaling-generation"])
    def send(s, i, kind, m): x = s.ask("send", generation=s.n, sequence=i, kind=kind, message=json.dumps(m, separators=(",", ":"))); assert x[0] == 204, x
    def meet(s, stop=None, forge=False, prefix=None, limit=30, offset=None):
        """Up to the point where the book begins to arrive. Answers the signed offer."""
        s.begin(); had = s.into.read_bytes() if s.into.exists() else b""; s.challenge = b64(os.urandom(32)); at = len(had) if offset is None else offset
        s.send(1, "ready", {"challenge": s.challenge, "resume": {"offset": at, "prefixSha256": prefix or hx(had)}}); t = time.time()
        while time.time() - t < limit:
            x = json.loads(s.ask("poll", generation=s.n, after=0)[1] or b"[]")
            if x: break
            time.sleep(.1)
        else: return None
        e = json.loads(x[0]["message"]); raw = unb64(e["payload"]); s.sign.verify(unb64(e["signature"]), b"operalibre-gift-peer-offer-v1\0" + raw); o = json.loads(raw); assert o["challenge"] == s.challenge and o["offset"] == at and o["archiveSha256"] == s.shown["archiveSha256"] and o["generation"] == s.n and len(o["offer"]) <= 4096, o
        ice = [{"urls": i["urls"], "username": i.get("username", ""), "credential": i.get("credential", "")} for i in s.shown["connectivity"]["iceServers"]]; env = {"INTO": s.into, **({"STOP_AFTER": stop} if stop else {}), **({"RELAY_ONLY": 1} if s.shown["connectivity"]["iceTransportPolicy"] == "relay" else {})}
        s.side = Side(receiver(s.far, json.dumps(ice)), **env); s.side.tell(o["offer"]); answer = s.side.line(20); assert "sdp" in answer, answer; d = json.dumps(answer, separators=(",", ":"))
        told = "\n".join(map(str, ("operalibre-peer-proof-v1", s.room, o["giftId"], o["expiresAt"], s.n, o["archiveSize"], o["archiveSha256"], at, o["prefixSha256"], s.challenge, hx(o["offer"].encode()), hx(d.encode())))); mac = lambda k, m: hmac.new(k, m, hashlib.sha256).digest(); proof = mac(mac(s.key, b"operalibre-peer-proof-key-v1"), told.encode())
        s.send(2, "answer", {"descriptionJson": d, "proof": b64(proof[:-1] + bytes([proof[-1] ^ 1]) if forge else proof)}); return o
    def take(s, limit=60, **k):
        """One whole attempt. Answers what the receiving program said last."""
        if s.meet(**k) is None: return {"error": "no offer"}
        try:
            said = s.side.line(limit)
            # It says goodbye after its last word, and a sender that does not hear that waits for it to come back.
            if "received" in said: s.side.p.wait(15)
            return said
        finally: s.side.end()

GIFTS, SETUP, SWITCH, C = "share-invitations", "share-owner-configuration-v1", "/api/experimental-features/book-gifts", "/api/admin/shares/config"
[s.ask("PUT", f"{SWITCH}/enabled", {"enabled": True}) for s in servers]
def setup(s, **k): s.put_doc(SETUP, {"version": 1, "brokerOrigin": ORIGIN, "ownerSecret": SECRET, "allowReaders": True, "retainSenderState": False, "autoRecoverSenders": False, "connectivity": {}, **k})
[setup(s) for s in servers]; ids = {b["title"]: b["id"] for b in R.ask("GET", "/api/books")[1]}; inv = {t: R.ask("GET", f"/api/books/{i}/gift-inventory")[1] for t, i in ids.items() if t != "Long words"}
chosen = lambda t: [a["id"] for a in inv[t]["assets"] if a["available"] and a["kind"] != "metadata"]
def give(s, t, a=None, who="Ann", **k): tell("/test/calm"); return s.ask("POST", "/api/shares/selected", {"bookId": ids[t], "selectedAssetIds": a or chosen(t), "expiresInSeconds": 3600, **k}, who=who)
def until(f, limit=15):
    t = time.time()
    while time.time() - t < limit:
        x = f()
        if x: return x
        time.sleep(.05)
    return f()
def senders(s): return [p for p in s.processes() if b"send-gift" in pathlib.Path(f"/proc/{p}/cmdline").read_bytes()]
sent = lambda s, x: next(g for g in s.doc(GIFTS) if g["tokenDigest"] == b64(hashlib.sha256(x[1]["managementToken"].encode()).digest()))
native = None
if os.environ.get("GIFT_ARCHIVE"): native = ctypes.CDLL(os.environ["GIFT_ARCHIVE"]).ol_gift_directory; native.restype = ctypes.c_bool
def fits(g, t, a=None):
    """What arrived is the book's own files, under their names and hashes, and the phones would open it."""
    z = zipfile.ZipFile(g.into); want = {x["name"]: (x["size"], x["sha256"]) for x in g.shown["assets"]}; got = {i.filename: (i.file_size, hx(z.read(i))) for i in z.infolist()}; src = {hx(p.read_bytes()) for p in lib.rglob("*") if p.is_file()}
    return hx(g.into.read_bytes()) == g.shown["archiveSha256"] and want == got and all(v[1] in src for k, v in got.items() if not k.startswith(("cover.", "metadata.json"))) and (native is None or native(str(g.into).encode(), len(got))) and all(i.compress_type == 0 for i in z.infolist())

cases = {}
def case(f): cases[f.__name__.replace("_", "-")] = f; return f
@case
def alike():
    """The same gift from each server: what is stored, shown and delivered."""
    for t, extra in (("Plain", {"personalMessage": "Enjoy “this”"}), ("Tracks", {}), ("Audio 雪 only", {})):
        seen = []
        for s in servers:
            x = give(s, t, **extra)
            if x[0] != 200: check(f"{s.kind} makes a gift of {t}", False, x); break
            g = Guest(x[1]["giftUrl"], name=f"{s.kind}-{t[:4]}"); g.open(); said = g.take(); d = sent(s, x)
            check(f"{s.kind} sends {t} ({said.get('received')} bytes)", said.get("received") and fits(g, t), said)
            hide = lambda v: {k: ("*" if k in ("tokenDigest", "createdAt", "expiresAt", "room", "archiveSize", "archiveSha256", "giftId", "dataBase64", "assets", "totalBytes") else hide(w)) for k, w in v.items()} if isinstance(v, dict) else [hide(w) for w in v] if isinstance(v, list) else v
            files = lambda v: sorted((a.get("name") or a["fileName"], a["kind"], "" if a["kind"] == "cover" else a["sha256"], a.get("id")) for a in v)
            with contextlib.closing(sqlite3.connect(s.data / "operalibre.db", timeout=20)) as q: e = q.execute("SELECT kind, book_id, tz_offset_minutes, detail FROM listening_events ORDER BY at_ms DESC").fetchone()
            seen.append((hide(d), files(d["manifest"]["assets"]), hide(g.shown), files(g.shown["assets"]), sorted(x[1]), e, d["manifest"]["totalBytes"] == sum(a["sizeBytes"] for a in d["manifest"]["assets"]), x[1]["giftUrl"].split("#")[0], [k for k, _ in urllib.parse.parse_qsl(x[1]["giftUrl"].partition("#")[2])], x[1]["expiresAt"] - int(time.time()) > 3500))
        if len(seen) == 2: check(f"both store and show {t} alike", seen[0] == seen[1], [a for a in zip(*seen) if a[0] != a[1]])
    check("the button shows on both", *(lambda a, b: (a == b and b["canSend"], (a, b)))(*(s.ask("GET", SWITCH)[1] for s in servers))); check("no process is left", until(lambda: not senders(B)), senders(B)); check("and no archive", until(lambda: not list((B.data / "download-temp").glob("*"))), list((B.data / "download-temp").glob("*")))
@case
def chromium():
    x = give(B, "Plain"); g = Guest(x[1]["giftUrl"], "chromium"); g.open(); said = g.take(); check(f"Chromium gets a gift whole ({said.get('received')} bytes, {said.get('dtls')})", said.get("sha256") == g.shown["archiveSha256"], said)
@case
def https():
    setup(B, brokerOrigin=SECURE); x = give(B, "Plain"); check("a broker over HTTPS takes a gift", x[0] == 200, x); g = Guest(x[1]["giftUrl"], name="https"); g.open(); said = g.take(); check("and it arrives", g.link["broker"] == SECURE and fits(g, "Plain"), said); o = B.ask("POST", f"{C}/check", {})[1]; check("the owner's check finds that broker", o["broker"] == "ready", o); setup(B)
    setup(B, brokerOrigin=SECURE.replace("localhost", "127.0.0.1")); x = give(B, "Plain"); check("one whose certificate names something else gets nothing", x[0] == 503, x); setup(B)
@case
def resume():
    x = give(B, "Big"); g = Guest(x[1]["giftUrl"], name="resume"); g.open(); a = g.take(stop=9_000_000); had = g.into.stat().st_size; said = g.take(); check(f"a recipient that lost its connection at {had} bytes goes on from there", a.get("vanished") and said.get("messages", 9e9) < 4000 and fits(g, "Big"), (a, said))
    x = give(B, "Plain"); g = Guest(x[1]["giftUrl"], name="wrong"); g.open(); said = g.take(prefix="0" * 64, offset=5, limit=6); check("a recipient with other bytes gets no offer", said == {"error": "no offer"}, said); said = g.take(); check("and may begin again", fits(g, "Plain"), said)
@case
def forged():
    x = give(B, "Plain"); g = Guest(x[1]["giftUrl"], name="forged"); g.open(); said = g.take(forge=True, limit=8); check("an answer with a false proof gets nothing", "received" not in said and not g.into.exists() or g.into.stat().st_size == 0, said); said = g.take(); check("the real recipient still does", fits(g, "Plain"), said)
@case
def revoke():
    for n, act in (("taken back", lambda x: B.ask("DELETE", "/api/shares/" + x[1]["managementToken"])), ("switched off", lambda x: B.ask("PUT", f"{SWITCH}/enabled", {"enabled": False}))):
        x = give(B, "Big"); g = Guest(x[1]["giftUrl"], name=n[:5]); g.open(); g.meet(); until(lambda: g.into.exists() and g.into.stat().st_size > 1_000_000); t = time.time(); c = act(x); said = g.side.line(15); g.side.end(); d = sent(B, x)
        check(f"{n} while it is sent: it stops in {time.time() - t:.1f} s ({c[0]})", c[0] in (200, 204) and "received" not in said and until(lambda: not senders(B), 6), (c, said, senders(B)))
        if n == "taken back": check("its room is cleaned up at once", d["revoked"] and d["brokerRooms"] == [] and g.ask("session")[0] == 403, d)
    B.ask("PUT", f"{SWITCH}/enabled", {"enabled": True}); x = give(B, "Plain", who="Bo"); B.ask("DELETE", f"/api/users/{B.ids['Bo']}"); check("a sender who goes takes the gift along", until(lambda: not senders(B), 6) and sent(B, x)["brokerRooms"] == [], sent(B, x))
@case
def crash():
    """The process that sends is killed as a trap would end it."""
    x = give(B, "Big"); g = Guest(x[1]["giftUrl"], name="crash"); g.open(); before = set(B.processes()) - set(senders(B)); g.meet(); until(lambda: g.into.exists() and g.into.stat().st_size > 1_000_000); os.kill(senders(B)[0], signal.SIGABRT); g.side.end(); check("another process takes its place", until(lambda: senders(B)), B.log.read_text()[-300:]); said = g.take(); check("the recipient goes on and gets all", fits(g, "Big"), said); check("the server itself never noticed", before <= set(B.processes()), (before, B.processes()))
def hand(first, second, n):
    """A gift begun by one server goes on with the other, on the same data."""
    first.stop(); shutil.rmtree(first.data / "gift-sender-recovery", ignore_errors=True); first.put_doc(GIFTS, []); first.start()
    setup(first, retainSenderState=True, autoRecoverSenders=True); x = give(first, "Big"); g = Guest(x[1]["giftUrl"], name=n[:5]); g.open(); a = g.take(stop=9_000_000); kept = json.loads((first.data / "gift-sender-recovery/index.json").read_text()); first.stop()
    s = Server(second, first.data, name=f"after-{first.kind}-{second}"); s.keys = dict(first.keys); s.ids = first.ids; i = lambda: json.loads((s.data / "gift-sender-recovery/index.json").read_text())["records"]; until(lambda: i()[0].get("producer") != kept["records"][0]["producer"] and not i()[0].get("pendingProducer"), 20); said = g.take()
    check(f"{n}, from byte {9_000_000 // 16384 * 16384 + 16384}", a.get("vanished") and fits(g, "Big"), (a, said)); check(f"{n}: nothing is kept afterwards", until(lambda: i() == [] and not list((s.data / "gift-sender-recovery").glob("*.zip")), 10), i()); d = s.data / "gift-sender-recovery"; check(f"{n}: and it was private", d.stat().st_mode & 63 == 0 and all(p.stat().st_mode & 63 == 0 for p in d.iterdir()), oct(d.stat().st_mode)); s.stop(); first.start()
@case
def rust_to_blood(): hand(R, "blood", "a gift Rust began is sent on by Blood")
@case
def blood_to_rust(): hand(B, "rust", "a gift Blood began is sent on by Rust")
@case
def blood_again(): hand(B, "blood", "a gift Blood began is sent on after a restart")
@case
def relay():
    t = Turn(secret=TURN); c = {"relayAllowed": True, "requireRelay": True, "iceServers": [{"urls": [f"turn:10.77.0.1:{t.port}?transport=udp"], "turnRestSecret": TURN}]}
    for s in servers:
        setup(s, connectivity=c); before = t.passed; x = give(s, "Plain"); g = Guest(x[1]["giftUrl"], name=f"relay-{s.kind}"); g.open(); said = g.take(); check(f"{s.kind} sends through a relay only", fits(g, "Plain") and t.passed - before > 20 and TURN not in json.dumps(g.shown), (said, t.passed, t.refused))
    check("each side had a name of its own, that ends", {n.split(":")[3] for n in t.names} == {"sender", "recipient"} and len(t.names) == 4, t.names); o = [{k: v for k, v in s.ask("POST", f"{C}/check", {})[1].items() if k != "checkedAt"} for s in servers]; check(f"the owner's check finds the relay ({o[1]})", o[0] == o[1] and o[1]["relay"] == "working", o)
    [setup(s, connectivity={"iceServers": [{"urls": [f"stun:10.77.0.1:{t.port}"]}]}) for s in servers]; o = [s.ask("POST", f"{C}/check", {})[1]["publicAddress"] for s in servers]; check("and the public address", o == ["working"] * 2, o); t.close()
    [setup(s, connectivity={"iceServers": [{"urls": ["stun:10.77.0.1:9"]}]}) for s in servers[1:]]; o = B.ask("POST", f"{C}/check", {})[1]["publicAddress"]; check("a server that is silent is said to be", o == "noAnswer", o); [setup(s) for s in servers]
@case
def limits():
    for s in servers: s.put_doc(GIFTS, [])
    before = set(senders(B)); made, other = [[give(s, "Plain", [chosen("Plain")[0]]) for _ in range(4)] for s in (B, R)]; check("each gift is sent by a process of its own", len(set(senders(B)) - before) == 4, (before, senders(B)))
    for s in servers: s.put_doc(GIFTS, s.doc(GIFTS) + [{**s.doc(GIFTS)[0], "tokenDigest": f"digest_{i:036}", "brokerRooms": []} for i in range(11)])
    x = [[give(s, "Plain", [chosen("Plain")[0]]) for _ in range(2)] for s in (B, R)]; check("sixteen gifts from one person, and no more", [y[0] for q in x for y in q] == [200, 429] * 2 and x[0][1] == x[1][1], x); made.append(x[0][0]); other.append(x[1][0])
    kb = sum(int(re.search(r"Pss:\s+(\d+)", pathlib.Path(f"/proc/{p}/smaps_rollup").read_text())[1]) for p in senders(B)); check(f"which take {kb // len(senders(B))} KB each", kb // len(senders(B)) < 6000, kb)
    for s, m in ((B, made), (R, other)): x = [s.ask("DELETE", "/api/shares/" + q[1]["managementToken"])[0] for q in m]; check(f"{s.kind} takes them all back", x == [204] * 5, x)
    tell("/test/down1"); x = [give(s, "Plain") for s in servers]; tell("/test/down0"); d = [s.doc(GIFTS)[-1] for s in servers]; check("without a broker nothing is sent, and what is left is cleaned up later", x[0] == x[1] and x[1][0] == 503 and all(g["revoked"] and len(g["brokerRooms"]) == 1 for g in d), (x, d)); o = [s.ask("POST", f"{C}/cleanup", {}) for s in servers]; check("by the owner's cleanup", o[0] == o[1] and o[1][1]["pending"] == 0, o)
    old = B.doc(GIFTS); (lib / "Plain" / "plain.epub").rename(work / "away"); x = [give(s, "Plain") for s in servers]; (work / "away").rename(lib / "Plain" / "plain.epub"); check("a file that is gone is not sent", x[0] == x[1] and x[1][0] == 400 and B.doc(GIFTS) == old, x)
chosen_cases = [n for n in cases if any(n.startswith(w) for w in WANT)] if WANT else list(cases)
for n in chosen_cases:
    try: cases[n]()
    except Exception as e:
        import traceback; check(n, False, traceback.format_exc()[-900:])
logs = "".join(p.read_text(errors="replace") for p in work.glob("*/log")); check("no key, name or address in the logs", not any(x in logs for x in (SECRET, TURN, "10.77.0.1", "candidate")), logs[-400:]); print("-- Blood's log:", *[l for l in B.log.read_text().splitlines() if "gift" in l][-12:], sep="\n   ")
[s.stop() for s in servers]; print(f"\n{good} ok, {bad} failed"); sys.exit(bad > 0)
