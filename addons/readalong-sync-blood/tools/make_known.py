#!/usr/bin/env python3
"""make_known.py KNOWN_TIMES DIR   makes recordings whose every word has a known time, with the text to align them with.
KNOWN_TIMES is the program of known_times.c. For each case: NAME.wav, NAME.txt and NAME.json, a list of the written
words: where the word lies in the text (UTF-16), the word, and its start and end, or null for a word nobody reads."""
import array, json, math, os, pathlib, random, re, subprocess, sys, wave
prog, out = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]); out.mkdir(parents=True, exist_ok=True)
texts = pathlib.Path(__file__).parent / 'texts'; RATE = 16000
def alnum(s): return ''.join(c for c in s.lower() if c.isalnum())
def sentences(text):
    """Pieces of the text with where they start. Cut after . ! ? and at empty lines; 'Mr.' and the like stay whole."""
    at = 0
    for m in re.finditer(r'(?<!Mr)(?<!Mrs)(?<!Dr)(?<!St)(?<!No)[.!?]+["”]?\s+|\n\n+|$', text):
        if text[at:m.end()].strip(): yield at, text[at:m.end()]
        at = m.end()
def speak(voice, parts):
    pcm = out / 'pcm'; pcm.mkdir(exist_ok=True)
    said = [re.sub(r'\s+', ' ', p.replace('—', ', ').replace('“', '"').replace('”', '"').replace('’', "'").replace('£', '')).strip() for p in parts]
    got = subprocess.run([prog, voice, str(pcm)], input='\n'.join(said) + '\n', capture_output=True, text=True, check=True).stdout
    words = [[] for _ in parts]
    for l in got.splitlines(): s, a, b, w, t = l.split('\t'); words[int(s)].append((float(a), float(b), w, t))
    sound = [array.array('h', (pcm / f'{i}.pcm').read_bytes()) for i in range(len(parts))]
    return words, sound
def times(piece, words):
    """The start and end of every run of characters between spaces."""
    got, k = [], 0
    for m in re.finditer(r'\S+', piece):
        want = alnum(m.group()); first = k; have = ''
        if not want: continue
        while k < len(words) and have != want:
            token = alnum(words[k][3]); whole = alnum(words[k][2]) == token; have += token; k += 1
            if not whole:
                while k < len(words) and words[k][3] == words[k - 1][3] and alnum(words[k][2]) != alnum(words[k][3]): k += 1
        if have != want: raise SystemExit(f'lost at {m.group()!r}: {have!r} {words[first:k + 3]}')
        got.append((m.start(), m.group(), words[first][0], words[k - 1][1]))
    return got
def u16(s): return len(s.encode('utf-16-le')) // 2
def make(name, voice, text, unread=(), extra={}, change=lambda s: s, before=0.0, seed=1):
    """`unread`: numbers of the sentences nobody reads. `extra`: speech before a sentence that is not in the text."""
    r = random.Random(seed); parts = list(sentences(text)); plan = []
    for i, (at, p) in enumerate(parts):
        if i in extra: plan.append((None, extra[i]))
        if i not in unread: plan.append((i, change(p)))
    if len(parts) in extra: plan.append((None, extra[len(parts)]))
    words, sound = speak(voice, [p for _, p in plan]); pcm = array.array('h', bytes(2 * int(before * RATE))); known = {}
    for (i, p), w, s in zip(plan, words, sound):
        base = len(pcm) / RATE; pcm.extend(s); pcm.extend(bytes(2 * int(r.uniform(.05, .9) * RATE)))
        if i is None: continue
        if change(parts[i][1]) != parts[i][1]:   # Read otherwise: only the first and last word have a known time.
            m = list(re.finditer(r'\S+', parts[i][1])); known[i] = {m[0].start(): (base + w[0][0], None), m[-1].start(): (None, base + w[-1][1])}; continue
        known[i] = {a: (base + b, base + e) for a, _, b, e in times(p, w)}
    rows = []
    for i, (at, p) in enumerate(parts):
        for m in re.finditer(r'\S+', p):
            if not alnum(m.group()): continue
            t = known.get(i, {}).get(m.start(), (None, None))
            rows.append({'at': u16(text[:at + m.start()]), 'text': m.group(), 'start': t[0] and round(t[0], 4), 'end': t[1] and round(t[1], 4), 'sentence': i, 'read': i in known})
    with wave.open(str(out / f'{name}.wav'), 'wb') as f: f.setnchannels(1); f.setsampwidth(2); f.setframerate(RATE); f.writeframes(pcm.tobytes())
    (out / f'{name}.txt').write_text(text); (out / f'{name}.json').write_text(json.dumps(rows))
    print(f'{name:14} {len(pcm) / RATE:6.1f} s, {len(rows)} words, {sum(x["start"] is not None for x in rows)} starts known')
def spoil(name, new, filters, stretch=1.0):
    subprocess.run(['ffmpeg', '-nostdin', '-loglevel', 'error', '-y', '-i', str(out / f'{name}.wav'), '-filter_complex', filters, '-ar', '16000', '-ac', '1', '-c:a', 'pcm_s16le', str(out / f'{new}.wav')], check=True)
    rows = json.loads((out / f'{name}.json').read_text())
    for x in rows:
        for k in 'start', 'end':
            if x[k] is not None: x[k] = round(x[k] / stretch, 4)
    (out / f'{new}.json').write_text(json.dumps(rows)); (out / f'{new}.txt').write_text((out / f'{name}.txt').read_text()); print(f'{new:14} from {name}')
storm, alice, ledger = ((texts / f'{n}.txt').read_text() for n in ('storm', 'alice', 'ledger'))
for v in 'slt', 'rms', 'awb', 'kal16': make(f'storm_{v}', v, storm, seed=len(v) + ord(v[0]))
make('alice_slt', 'slt', alice, seed=2); make('alice_rms', 'rms', alice, seed=3)
make('ledger_slt', 'slt', ledger, seed=4); make('ledger_awb', 'awb', ledger, seed=5)
make('unread_rms', 'rms', alice, unread={0, 5, 12, 13, 14, 26, 27, 40}, seed=6)
make('extra_slt', 'slt', storm, extra={0: 'This is a recording for the public domain. For more information, or to volunteer, please visit our website. Recorded by a synthetic voice.', 6: 'The narrator takes a short break here, and turns over the page.', 14: 'End of the chapter. Thank you for listening.'}, before=4.0, seed=7)
def otherwise(s):
    for a, b in (('walked', 'went'), ('horses', 'ponies'), ('gloves', 'mittens'), ('perfectly', 'quite'), ('traveller', 'stranger'), ('carried the sound', 'took the noise')): s = s.replace(a, b)
    return s
make('changed_rms', 'rms', storm, change=otherwise, seed=8)
spoil('storm_rms', 'noisy_rms', 'anoisesrc=r=16000:a=0.03:c=pink:s=7[n];[0][n]amix=inputs=2:duration=first:normalize=0')
spoil('alice_slt', 'fast_slt', '[0]atempo=1.3', 1.3)
spoil('storm_awb', 'room_awb', '[0]aecho=0.8:0.7:40|70:0.3|0.2')
