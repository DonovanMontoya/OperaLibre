#!/usr/bin/env python3
"""[JUDGE=FOLDER] compare_maps.py A.json B.json SOUND_FOLDER   two maps of one real book (MAP=... verify_server.py), and how well each fits.

Nobody has written down when each sentence of a real book is spoken. Known without that are how far the maps are apart, and how
far a sentence's beginning is from the end of a pause, which the sound alone tells. With JUDGE a third program, echogarden's
Whisper small.en, hears every place where the maps are over a second apart; what it heard is kept in FOLDER."""
import array, difflib, json, math, os, pathlib, re, subprocess, sys

names = [pathlib.Path(a).stem for a in sys.argv[1:3]]; made = [json.loads(pathlib.Path(a).read_text()) for a in sys.argv[1:3]]
sounds = [(f, a, b) for f, (_, a, b) in zip(sorted(x for x in pathlib.Path(sys.argv[3]).iterdir() if x.suffix in (".mp3", ".m4a", ".wav", ".flac")), made[0]["chapters"])]
RATE, STEP = 8000, 80  # Ten milliseconds.
ends = []
for sound, begin, _ in sounds:
    raw = array.array("h", subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", sound, "-ac", "1", "-ar", str(RATE), "-f", "s16le", "-"], check=True, capture_output=True).stdout)
    loud = [math.sqrt(sum(s * s for s in raw[i:i + STEP]) / STEP) for i in range(0, len(raw) - STEP, STEP)]
    limit = sorted(loud)[len(loud) * 3 // 4] / 8; quiet = 0  # An eighth of what the voice has.
    for i, l in enumerate(loud):
        if l >= limit:
            if quiet >= 25: ends.append(begin + i * STEP / RATE)
            quiet = 0
        else: quiet += 1


def share(v, p): return sorted(v)[min(len(v) - 1, int(len(v) * p))] * 1000 if v else math.nan
def plain(s): return re.sub(r"[^a-z0-9 ]", "", re.sub("[—-]", " ", s.lower())).split()


places = []
for name, m in zip(names, made):
    f = m["map"]["fragments"]; seen = {}; far = [min(abs(x["startSeconds"] - e) for e in ends) for x in f if ends]
    for x in f: seen.setdefault((x["href"], x["text"]), []).append(x["startSeconds"])
    places.append(seen)
    print(f"{name}: {len(f)} places, {sum(len(x['text'].split()) for x in f)} words, {sum(x['endSeconds'] - x['startSeconds'] for x in f):.0f} s, made in {m['took']:.0f} s; "
          f"from the end of a pause: middle {share(far, .5):.0f} ms, 9 of 10 under {share(far, .9):.0f} ms, over a second {sum(x > 1 for x in far)}")
both = [(a, b, k[1]) for k in places[0] if k in places[1] for a, b in zip(places[0][k], places[1][k])]
apart = [abs(a - b) for a, b, _ in both]; disputed = sorted(x for x, d in zip(both, apart) if d > 1)
print(f"in both: {len(both)}; apart: middle {share(apart, .5):.0f} ms, 19 of 20 under {share(apart, .95):.0f} ms, over a second {len(disputed)}")
for i in (0, 1): print(f"only in {names[i]}: {sum(k not in places[1 - i] for k in places[i])}")
if "JUDGE" not in os.environ: [print(f"{a:9.2f} {b:9.2f}  {t[:90]!r}") for a, b, t in disputed]; sys.exit()

kept = pathlib.Path(os.environ["JUDGE"]); kept.mkdir(exist_ok=True); groups, verdicts = [], []
for x in disputed:  # Neighbours are heard together, a minute and a half at most.
    low, high = min(x[:2]), max(x[:2])
    if groups and low - groups[-1][1] < 20 and high - groups[-1][0] < 75: groups[-1][1] = max(high, groups[-1][1]); groups[-1][2].append(x)
    else: groups.append([low, high, [x]])
for low, high, them in groups:
    low, high = max(0, low - 6), high + 14; answer = kept / f"{low:.2f}-{high:.2f}.json"
    if not answer.exists():
        parts = [(f, max(0, low - a), min(b, high) - a) for f, a, b in sounds if b > low and a < high]; wav = answer.with_suffix(".wav")
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-y", *[str(x) for f, a, b in parts for x in ("-ss", a, "-to", b, "-i", f)], "-filter_complex",
                        "".join(f"[{i}:a]aresample=16000,aformat=channel_layouts=mono[p{i}];" for i in range(len(parts))) + "".join(f"[p{i}]" for i in range(len(parts))) + f"concat=n={len(parts)}:v=0:a=1", wav], check=True)
        subprocess.run([pathlib.Path(__file__).with_name("ref_echogarden.sh").resolve(), "transcribe", wav, answer, "--engine=whisper", "--whisper.model=small.en", "--language=en"], check=True, capture_output=True)
    heard, open_ = [], json.loads(answer.read_text())
    while open_:
        e = open_.pop(0)
        if e["type"] == "word": heard += [(w, e["startTime"] + low) for w in plain(e["text"])]
        else: open_ = e.get("timeline", []) + open_
    for a, b, text in them:
        want = plain(text)[:6]
        if not want or not heard: verdicts.append("not heard"); continue  # Nothing to compare, as in a sentence without a Latin letter.
        like, at = max(((difflib.SequenceMatcher(None, " ".join(want), " ".join(w for w, _ in heard[i:i + len(want)])).ratio() + 0.05 * (heard[i][0] == want[0]), t) for i, (_, t) in enumerate(heard)), key=lambda x: x[0], default=(0, low))
        near = [abs(t - at) <= 0.8 for t in (a, b)]
        verdicts.append("not heard" if like < 0.75 else "both" if all(near) else names[near.index(True)] if any(near) else "neither")
        print(f"{verdicts[-1]:12} {a:9.2f} {b:9.2f}, heard at {at:9.2f}  {text[:70]!r}")
print("fits what was heard:", ", ".join(f"{v} {verdicts.count(v)}" for v in dict.fromkeys(verdicts)))
