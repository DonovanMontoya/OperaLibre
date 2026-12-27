#!/usr/bin/env python3
"""score.py KNOWN_DIR ANSWERS_DIR...   how far the times of `align` are from the known ones of make_known.py."""
import json, pathlib, statistics, sys
known = pathlib.Path(sys.argv[1])
def flat(t, kind, up=None):
    for e in t:
        if e['type'] == kind: yield e
        elif e.get('timeline'): yield from flat(e['timeline'], kind)
def line(name, d, more=''):
    if not d: return f'{name:26} nothing'
    d = sorted(d); return f'{name:26} {len(d):5} median {statistics.median(d) * 1000:4.0f} ms  p95 {d[int(len(d) * .95)] * 1000:5.0f}  worst {d[-1] * 1000:6.0f}  over 0.5 s {sum(x > .5 for x in d):3}{more}'
for where in map(pathlib.Path, sys.argv[2:]):
    print(where); S, E, F, lean = [], [], [], []
    for k in sorted(known.glob('*.json')):
        a = where / k.name
        if not a.exists(): print(f'  {k.stem}: no answer'); continue
        rows = json.loads(k.read_text()); got = json.loads(a.read_text()); w = [x for x in flat(got, 'word') if 'startOffsetUtf16' in x]; s, e, f = [], [], []; missing = 0; unread = []; i = 0; seen = set()
        for r in rows:
            mine = [x for x in w if r['at'] <= x['startOffsetUtf16'] < r['at'] + len(r['text']) and any(c.isalnum() for c in x['text'])]
            if not mine: missing += 1; continue
            if not r['read']: unread.append(max(x['endTime'] for x in mine) - mine[0]['startTime']); continue
            if r['start'] is not None:
                d = mine[0]['startTime'] - r['start']; s.append(abs(d)); lean.append(d)
                if r['sentence'] not in seen: f.append(abs(d))
            seen.add(r['sentence'])
            if r['end'] is not None: e.append(abs(mine[-1]['endTime'] - r['end']))
        order = all(x['startTime'] <= x['endTime'] for x in w) and all(x['startTime'] <= y['startTime'] for x, y in zip(w, w[1:]))
        print('  ' + line(k.stem, s, f'  missing {missing}' + (f'  unread words last {sum(unread):.1f} s' if unread else '') + ('' if order else '  OUT OF ORDER'))); S += s; E += e; F += f
    if S: print('  ' + line('ALL word starts', S, f'  lean {statistics.median(lean) * 1000:+.0f} ms')); print('  ' + line('ALL word ends', E)); print('  ' + line('ALL sentence starts', F))
