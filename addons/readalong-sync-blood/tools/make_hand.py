#!/usr/bin/env python3
"""make_hand.py KED_FOLDER DIR   makes recordings of a person, with the time of every word as someone marked it by hand.
KED_FOLDER is `cmu_us_ked_timit` out of http://festvox.org/dbs/dbs_kdt.html: 450 sentences by one American reader, "hand labelled and
carefully corrected". Its licence is for research, education and individual use, so it is fetched by whoever measures and is not here.
Every other group of sentences goes to DIR/tune, on which limits may be chosen, and the rest to DIR/test, on which they may not.
Writes what make_known.py writes, for score.py."""
import array, json, pathlib, re, sys, wave
ked, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]); RATE, GROUP = 16000, 45
def alnum(s): return ''.join(c for c in s.lower() if c.isalnum())
def words_of(f):
    """Name, start and end of each word. A word lies over its syllables, and those over their sounds; a sound begins where the one before ends."""
    text = f.read_text(errors='replace'); items = {}; up = {}; down = {}; after = {}; item = {}
    for m in re.finditer(r'^(\d+) (id .*)$', text, re.M): items[int(m[1])] = dict(p.split(' ', 1) for p in m[2].strip(' ;').split(' ; ') if ' ' in p)
    def rows(name): return [tuple(map(int, l.split())) for l in re.search(rf'^Relation {name} .*?\n(.*?)^End_of_Relation', text, re.M | re.S)[1].splitlines()]
    seg = rows('Segment'); ends = {i: float(items[i]['end']) for _, i, *_ in seg}; node = {n: i for n, i, *_ in seg}; before = {i: ends[node[p]] if p else 0.0 for _, i, _, _, _, p in seg}
    for n, i, u, d, nx, _ in rows('SylStructure'): item[n], up[n], down[n], after[n] = i, u, d, nx
    def sounds(n):
        if item[n] in ends: yield item[n]
        k = down[n]
        while k: yield from sounds(k); k = after[k]
    # Only the first below a node points up, and words are the ones that nothing points down to.
    first = [n for n in item if 'wordlab' in items[item[n]]]; got = []
    for n in first:
        s = list(sounds(n))
        if s: got.append((items[item[n]]['name'].strip('"'), min(before[x] for x in s), max(ends[x] for x in s)))
    return sorted(got, key=lambda w: w[1])
said = {m[1]: m[2] for m in re.finditer(r'^\( *(\S+) "(.*)" *\)$', (ked / 'etc/txt.done.data').read_text(), re.M)}
used, left = [], 0
for name in sorted(said):
    f = ked / f'festival/utts.hand/{name}.utt'; text = said[name].replace('\\', '')
    if not f.exists(): left += 1; continue
    w, runs = words_of(f), [m for m in re.finditer(r'\S+', text) if alnum(m.group())]; k, rows = 0, []
    for m in runs:   # "o'clock" and the like may be two words there.
        have, a = '', k
        while k < len(w) and len(have) < len(alnum(m.group())): have += alnum(w[k][0]); k += 1
        if have != alnum(m.group()): break
        rows.append((m.start(), m.group(), w[a][1], w[k - 1][2]))
    if len(rows) != len(runs) or k != len(w): left += 1; continue
    used.append((name, text, rows))
print(f'{len(used)} sentences, {left} left out because their text and labels differ')
for g in range(0, len(used), GROUP):
    where = out / ('tune' if g // GROUP % 2 == 0 else 'test'); where.mkdir(parents=True, exist_ok=True); pcm, text, table = array.array('h'), '', []
    for i, (name, t, rows) in enumerate(used[g:g + GROUP]):
        with wave.open(str(ked / f'wav/{name}.wav')) as f: assert f.getframerate() == RATE and f.getnchannels() == 1; s = array.array('h', f.readframes(f.getnframes()))
        base = len(pcm) / RATE; pcm.extend(s)
        for at, word, a, b in rows: table.append({'at': len(text) + at, 'text': word, 'start': round(base + a, 4), 'end': round(base + b, 4), 'sentence': i, 'read': True})
        text += t + ('\n\n' if i % 6 == 5 else ' ')
    n = f'ked_{g // GROUP:02}'
    with wave.open(str(where / f'{n}.wav'), 'wb') as f: f.setnchannels(1); f.setsampwidth(2); f.setframerate(RATE); f.writeframes(pcm.tobytes())
    (where / f'{n}.txt').write_text(text); (where / f'{n}.json').write_text(json.dumps(table)); print(f'{where.name}/{n} {len(pcm) / RATE:6.1f} s, {len(table)} words')
