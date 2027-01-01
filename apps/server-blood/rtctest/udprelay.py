"""A bad network between two peers: loses, repeats, delays, reorders and changes datagrams, and can stop altogether.
Each peer only learns the relay's address, so nothing goes around it."""
import heapq, json, random, re, select, socket, threading, time
HERE = "10.77.0.1"

class Relay(threading.Thread):
    """`loss`, `double`, `late` are chances. `delay` and `jitter` are seconds. `change(direction, data)` answers what to
    pass on instead: bytes, a list of them, or None. Directions are ">" to the receiver and "<" to the sender."""
    def __init__(s, loss=0, double=0, late=0, delay=0, jitter=0, change=None, seed=1, keep=0):
        super().__init__(daemon=True)
        s.loss, s.double, s.late, s.delay, s.jitter, s.change, s.keep = loss, double, late, delay, jitter, change, keep
        s.r = random.Random(seed); s.dump = []; s.count = {">": 0, "<": 0}; s.dropped = 0; s.dead = False; s.stop = False
        s.front, s.back = socket.socket(socket.AF_INET, socket.SOCK_DGRAM), socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        for k in (s.front, s.back): k.bind((HERE, 0)); k.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20); k.setblocking(False)
        s.sender = s.receiver = None; s.queue = []; s.n = 0
    def through(s, description, front):
        """The same description with only the relay's address in it. `front` is the side the receiver sees."""
        d = json.loads(description); found = re.findall(r"a=candidate:\S+ 1 udp \d+ (\S+) (\d+) typ host", d["sdp"], re.I)
        place = (found[0][0], int(found[0][1])) if found and not found[0][0].endswith(".local") else None
        if front: s.sender = place
        else: s.receiver = place
        port = (s.front if front else s.back).getsockname()[1]
        kept = [l for l in d["sdp"].split("\r\n") if l and not l.startswith(("a=candidate", "a=end-of"))]
        d["sdp"] = "\r\n".join(kept + [f"a=candidate:1 1 udp 2130706431 {HERE} {port} typ host", ""])
        return json.dumps(d)
    def run(s):
        while not s.stop:
            wait = max(0, s.queue[0][0] - time.monotonic()) if s.queue else 0.05
            for k in select.select([s.front, s.back], [], [], min(wait, 0.05))[0]:
                for _ in range(64):
                    try: data, place = k.recvfrom(4096)
                    except BlockingIOError: break
                    way = "<" if k is s.front else ">"
                    if way == "<": s.receiver = place
                    else: s.sender = place
                    s.take(way, data)
            now = time.monotonic()
            while s.queue and s.queue[0][0] <= now:
                _, _, way, data = heapq.heappop(s.queue)
                to = s.receiver if way == ">" else s.sender
                if to and not s.dead:
                    try: (s.front if way == ">" else s.back).sendto(data, to)
                    except OSError: pass
    def take(s, way, data):
        s.count[way] += 1
        if len(s.dump) < s.keep: s.dump.append((time.monotonic(), way, data))
        out = s.change(way, data) if s.change else data
        for d in ([] if out is None else [out] if isinstance(out, bytes) else out):
            if s.r.random() < s.loss: s.dropped += 1; continue
            for _ in range(2 if s.r.random() < s.double else 1):
                at = time.monotonic() + s.delay + s.r.random() * s.jitter + (0.03 if s.r.random() < s.late else 0)
                s.n += 1; heapq.heappush(s.queue, (at, s.n, way, d))
    def close(s): s.stop = True; s.ident and s.join(2); s.front.close(); s.back.close()
