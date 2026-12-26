"""A small relay for tests (TURN over UDP), after share_connectivity_local_turn.rs in apps/server, which webrtc-rs is tested
with. It checks names, passwords and hashes, and only passes data to places it was given leave for."""
import base64, hashlib, hmac, os, select, socket, struct, threading, time, zlib
HERE, REALM, COOKIE = "10.77.0.1", b"operalibre-local-turn-test", bytes.fromhex("2112a442")
class Turn(threading.Thread):
    """`users` is {name: password}, or `secret` for names that end in time (coturn's REST rule). `stale` makes every
    nonce last that many requests. `denied` are addresses it will not reach."""
    def __init__(s, users=None, secret=None, stale=0, life=600, denied=()):
        super().__init__(daemon=True); s.users, s.secret, s.stale, s.life, s.denied = users or {}, secret, stale, life, denied
        s.k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.k.bind((HERE, 0)); s.port = s.k.getsockname()[1]
        s.held = {}; s.given = s.passed = s.refused = s.renewed = s.stales = s.freed = 0; s.stop = False; s.nonce = os.urandom(8).hex().encode(); s.used = 0; s.names = set(); s.start()
    @staticmethod
    def place(a, t): return b"\0\1" + struct.pack(">H", a[1] ^ 0x2112) + bytes(x ^ y for x, y in zip(socket.inet_aton(a[0]), COOKIE))
    @staticmethod
    def read_place(v): return socket.inet_ntoa(bytes(x ^ y for x, y in zip(v[4:8], COOKIE))), struct.unpack(">H", v[2:4])[0] ^ 0x2112
    @staticmethod
    def packet(kind, t, parts, key=None):
        raw = struct.pack(">HH", kind, 0) + COOKIE + t
        for k, v in parts: raw += struct.pack(">HH", k, len(v)) + v + bytes(-len(v) % 4)
        if key:
            raw = raw[:2] + struct.pack(">H", len(raw) - 20 + 24) + raw[4:]
            raw += struct.pack(">HH", 8, 20) + hmac.new(key, raw, hashlib.sha1).digest()
        return raw[:2] + struct.pack(">H", len(raw) - 20) + raw[4:]
    def run(s):
        while not s.stop:
            back = {h["k"]: a for a, h in s.held.items()}
            for k in select.select([s.k, *back], [], [], 0.05)[0]:
                try: d, a = k.recvfrom(4096)
                except OSError: continue
                if k is s.k: s.take(d, a)
                else:
                    h = s.held.get(back[k])
                    if not h or a[0] not in h["may"]: continue
                    s.passed += 1; n = next((n for n, p in h["ways"].items() if p == a), None)
                    s.k.sendto(struct.pack(">HH", n, len(d)) + d if n else s.packet(0x17, os.urandom(12), [(0x12, s.place(a, 0)), (0x13, d)]), back[k])
    def take(s, d, a):
        h = s.held.get(a)
        if len(d) >= 4 and 0x40 <= d[0] < 0x80:
            n, size = struct.unpack(">HH", d[:4])
            if h and n in h["ways"] and size <= len(d) - 4: s.passed += 1; h["k"].sendto(d[4:4 + size], h["ways"][n])
            return
        if len(d) < 20 or d[4:8] != COOKIE: return
        kind, t, at, v, end = struct.unpack(">H", d[:2])[0], d[8:20], 20, {}, None
        while at + 4 <= len(d):
            k, size = struct.unpack(">HH", d[at:at + 4])
            if k == 8: end = at
            v.setdefault(k, d[at + 4:at + 4 + size]); at += 4 + (size + 3) // 4 * 4
        if kind == 1: s.k.sendto(s.packet(0x101, t, [(0x20, s.place(a, t))]), a); return
        if kind == 0x16:
            p = s.read_place(v[0x12])
            if h and p[0] in h["may"]: s.passed += 1; h["k"].sendto(v[0x13], p)
            return
        no = lambda code, *more: s.k.sendto(s.packet(kind | 0x110, t, [(9, b"\0\0" + bytes([code // 100, code % 100])), *more]), a)
        if end is None: no(401, (0x14, REALM), (0x15, s.nonce)); return
        name = v.get(6, b"").decode(); s.names.add(name); word = s.users.get(name)
        if s.secret and int(name.split(":")[0]) > time.time(): word = base64.b64encode(hmac.new(s.secret.encode(), name.encode(), hashlib.sha1).digest()).decode()
        key = hashlib.md5(f"{name}:{REALM.decode()}:{word}".encode()).digest()
        told = d[:2] + struct.pack(">H", end + 4) + d[4:end]
        if not word or v.get(0x14) != REALM or not hmac.compare_digest(hmac.new(key, told, hashlib.sha1).digest(), v[8]): s.refused += 1; no(401, (0x14, REALM), (0x15, s.nonce)); return
        s.used += 1
        if v.get(0x15) != s.nonce or (s.stale and s.used > s.stale): s.stales += 1; s.used = 0; s.nonce = os.urandom(8).hex().encode(); no(438, (0x14, REALM), (0x15, s.nonce)); return
        yes = lambda *more: s.k.sendto(s.packet(kind | 0x100, t, list(more), key), a)
        if kind == 3:
            if not h: k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.bind((HERE, 0)); h = s.held[a] = {"k": k, "may": set(), "ways": {}}; s.given += 1
            yes((0x16, s.place(h["k"].getsockname(), t)), (0x20, s.place(a, t)), (0xd, struct.pack(">I", s.life)))
        elif not h: no(437)
        elif kind == 4:
            life = struct.unpack(">I", v.get(0xd, struct.pack(">I", s.life)))[0]; s.renewed += 1; yes((0xd, struct.pack(">I", min(life, s.life))))
            if life == 0: s.freed += 1; s.held.pop(a)["k"].close()
        elif kind in (8, 9):
            p = s.read_place(v[0x12])
            if p[0] in s.denied: s.k.sendto(s.packet(kind | 0x110, t, [(9, b"\0\0\4\3")], key), a); return
            h["may"].add(p[0])
            if kind == 9: h["ways"][struct.unpack(">H", v[0xc][:2])[0]] = p
            yes()
    def close(s): s.stop = True; s.join(1); s.k.close(); [h["k"].close() for h in s.held.values()]
