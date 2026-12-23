"""Local times in every time zone of this system, against Python's own reader of the same files.
Usage: python3 verify_zones.py BLOOD_PROBE"""
import datetime as D, pathlib, random, subprocess, sys, zoneinfo
probe, r = sys.argv[1], random.Random(5); root = pathlib.Path("/usr/share/zoneinfo"); U = D.timezone.utc; E = D.datetime(1970, 1, 1); lines, want, names = [], [], []
def on_day(z, day, minute):
    """The Rust server's rule: the first of two such times, or the first real minute after a gap."""
    for late in range(181):
        w = E + D.timedelta(days=day, minutes=minute + late); found = []
        for fold in (0, 1):
            u = w.replace(tzinfo=z, fold=fold).astimezone(U)
            if u.astimezone(z).replace(tzinfo=None) == w: found.append(int(u.timestamp()))
        if found: return min(found)
for n in sorted(zoneinfo.available_timezones()):
    f = root / n
    if n in ("Factory", "localtime") or not f.is_file(): continue
    z = zoneinfo.ZoneInfo(n); at = [r.randrange(-3 * 10**9, 6 * 10**9) for _ in range(40)] + [r.randrange(17 * 10**8, 22 * 10**8) for _ in range(40)]
    # The days clocks change matter most: look for them, and ask about the minutes around.
    days = [r.randrange(18000, 24000) for _ in range(20)]; off = lambda d: (E.replace(tzinfo=U) + D.timedelta(days=d)).astimezone(z).utcoffset()
    turns = [d for y in (2025, 2026, 2027, 2036, 2040, 2099) for d in range((D.date(y, 1, 1) - D.date(1970, 1, 1)).days, (D.date(y + 1, 1, 1) - D.date(1970, 1, 1)).days) if off(d) != off(d + 1)]
    mins = [(d + s) * 1440 + r.randrange(1440) for d in days for s in (0,)] + [(d + s) * 1440 + m for d in turns for s in (-1, 0, 1) for m in (0, 30, 60, 90, 119, 120, 121, 150, 179, 180, 210, 1439)]
    lines.append(f"zone\t{f}\t{' '.join(map(str, at))}\tat"); want.append(" ".join(str(int((E.replace(tzinfo=U) + D.timedelta(seconds=t)).astimezone(z).utcoffset().total_seconds())) for t in at))
    lines.append(f"zone\t{f}\t{' '.join(map(str, mins))}\tday"); want.append(" ".join(str(on_day(z, m // 1440, m % 1440)).replace("None", "none") for m in mins)); names += [n, n]
bad = pathlib.Path(sys.argv[0]).resolve(); good_file = (root / "Europe/Amsterdam").read_bytes(); import tempfile; t = pathlib.Path(tempfile.mkdtemp())
for i in range(300):
    b = bytearray(good_file); [b.__setitem__(r.randrange(len(b)), r.randrange(256)) for _ in range(r.choice([1, 3, 30]))]; p = t / str(i); p.write_bytes(b[:r.randrange(len(b))] if i % 3 == 0 else b); lines.append(f"zone\t{p}\t0 1767225600 9999999999\t{r.choice(['at', 'day'])}")
p = subprocess.run([probe], input="\n".join(lines) + "\n", capture_output=True, text=True); got = p.stdout.splitlines(); wrong = [(n, w[:200], g[:200]) for n, w, g in zip(names, want, got) if w != g]
print(f"{len(names) // 2} zones, {sum(len(w.split()) for w in want)} answers, {len(wrong)} lines differ, {len(got) - len(want)} of 300 damaged files answered without a crash", wrong[:3], p.stderr[:300]); sys.exit(bool(wrong) or len(got) != len(lines))
