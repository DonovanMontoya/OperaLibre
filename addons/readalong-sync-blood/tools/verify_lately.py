#!/usr/bin/env python3
"""verify_lately.py RECOGNIZER KNOWN_DIR MODELS_FOLDER [right|parts]   `align` after `serve` has heard the same sound.

right: it takes the words only when the samples are the same, leaves nothing behind, and answers as it would without.
parts: how far the words of a part are from their known times, with what was heard of the whole and without."""
import json, os, pathlib, random, resource, shutil, statistics, subprocess, sys, tempfile, time, wave
rec, known, models = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(), os.path.abspath(sys.argv[3]); what = sys.argv[4:] or ['right', 'parts']
T = pathlib.Path(tempfile.mkdtemp(prefix='opl-lately-')); env = {'HOME': str(T), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': models}; good = bad = 0; MARK = '@operalibre-recognizer '
def check(w, ok, more=''):
    global good, bad; good += bool(ok); bad += not ok; print('ok  ' if ok else 'FAIL', w, '' if ok else str(more)[:600], flush=True)
class Serve:
    def __init__(s, model='parakeet-tdt-110m'): s.p = subprocess.Popen([rec, 'x/recognizer', 'serve', f'--model={model}'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env, text=True)
    def hear(s, audio, output):
        s.p.stdin.write(json.dumps({'audio': str(audio), 'output': str(output)}) + '\n'); s.p.stdin.flush()
        for l in s.p.stdout:
            if l.startswith(MARK): assert json.loads(l[len(MARK):])['ok'], l; return
        raise SystemExit('the recogniser is gone')
    def end(s): s.p.stdin.close(); return s.p.wait(20)
def align(audio, text, out):
    """The answer, and the processor time. Hearing 20 s takes more than half a second of it, remembering far less."""
    a = resource.getrusage(resource.RUSAGE_CHILDREN); p = subprocess.run([rec, 'align', audio, text, out, '--language=en', '--overwrite'], env=env, capture_output=True, text=True); b = resource.getrusage(resource.RUSAGE_CHILDREN); assert p.returncode == 0, p.stderr
    return pathlib.Path(out).read_bytes(), b.ru_utime + b.ru_stime - a.ru_utime - a.ru_stime
def sound(n):
    w = wave.open(str(known / f'{n}.wav')); assert w.getframerate() == 16000 and w.getnchannels() == 1; return w.readframes(w.getnframes())
def put(path, data):
    with wave.open(str(path), 'wb') as w: w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000); w.writeframes(data)
    return path
left = lambda d: sorted(p.name for p in d.iterdir() if p.name.startswith('.heard-'))

def right():
    d, e = T / 'scratch', T / 'elsewhere'; d.mkdir(); e.mkdir(); s = Serve(); all_ = sound('storm_slt'); text = d / 't.txt'; text.write_text((known / 'storm_slt.txt').read_text()); short = all_[:32000 * 40]
    whole = put(d / 'a.wav', short); put(e / 'a.wav', short); fresh, slow = align(e / 'a.wav', text, e / 'o.json'); s.hear(whole, d / 'r.json'); got, fast = align(whole, text, d / 'o.json')
    check(f'the same sound: the same answer, {slow:.2f} s of processor before and {fast:.2f} s now', got == fresh and fast < slow / 2, (slow, fast)); print('     remembered:', [(n, (d / n).stat().st_size) for n in left(d)]); limit = slow / 2
    changed = bytearray(short); changed[32000 * 20] ^= 1
    for name, data, there in (('its beginning', short[:32000 * 30], True), ('from 0.8 s on', short[25600:], True), ('a part from an odd sample on', short[2 * 12347:2 * 500001], True), ('the same with one bit changed', bytes(changed), False), ('longer than what was heard', all_[:32000 * 41], False), ('two samples too long', short + b'\0\0\0\0', False), ('another sound', sound('storm_rms')[:32000 * 30], False), ('silence', bytes(32000 * 30), False)):
        f = put(d / 'p.wav', data); f2 = put(e / 'p.wav', data); a, t = align(f, text, d / 'p.json'); b, t2 = align(f2, text, e / 'p.json')
        if there: check(f'{name}: taken ({t:.2f} s for {t2:.2f})', t < t2 / 2, (t, t2))
        else: check(f'{name}: heard anew, the same answer', a == b and (t > t2 / 2 or name == 'silence'), (t, t2))
    keep = left(d); body = json.loads((d / keep[0]).read_text()); f = put(d / 'p.wav', short); want = align(f2 := put(e / 'p.wav', short), text, e / 'p.json')[0]
    def with_file(name, data):
        for n in left(d): (d / n).unlink()
        (d / keep[0]).write_bytes(data); a, t = align(f, text, d / 'p.json'); check(f'{name}: not used, no harm', a == want and t > limit, t)
    whole_text = json.dumps(body).encode(); with_file('half a file', whole_text[:len(whole_text) // 2]); with_file('noise', os.urandom(50000)); with_file('an empty one', b''); with_file('another edition', json.dumps({**body, 'edition': 'x'}).encode()); with_file('cut into other pieces', json.dumps({**body, 'piece_seconds': 15}).encode()); with_file('too few hashes', json.dumps({**body, 'tenths': body['tenths'][:-16]}).encode()); with_file('one hash changed', json.dumps({**body, 'tenths': body['tenths'][:1600] + '0' * 16 + body['tenths'][1616:]}).encode())
    # A server gives a whole track from the library itself, where anybody's files may lie, and has the answer elsewhere.
    for n in left(d): (d / n).unlink()
    (d / keep[0]).write_bytes(whole_text); a, t = align(f, text, d / 'p.json'); check('the file as it was: used', a == want and t < limit, t); a, t = align(f, text, e / 'q.json'); check('the answer goes to another folder: not used', a == want and t > limit, t)
    many = json.dumps({**body, 'samples': 1600 << 17, 'tenths': '0' * (16 << 17), 'words': []}).encode()
    for n in range(20): (d / f'.heard-2-{n}').write_bytes(many)
    (d / keep[0]).unlink(); a, t2 = align(f, text, d / 'p.json'); check('twenty files of two megabytes: no more than eight read, no harm', a == want and t2 < t + 1.5, (t, t2))
    for n in left(d): (d / n).unlink()
    # A pipe nobody writes to would be waited for, and a file without end read until the memory is full.
    os.mkfifo(d / '.heard-1-0'); (d / '.heard-1-1').symlink_to('/dev/zero')
    with open(d / '.heard-1-2', 'wb') as b: b.truncate(1 << 40)
    a, t = align(f, text, d / 'p.json'); check('a pipe, a device and a file of a terabyte: not read, no harm', a == want and t > limit, t)
    for n in left(d): (d / n).unlink()
    other = T / 'answers'; other.mkdir(); s.hear(whole, other / 'r.json'); check('an answer that goes elsewhere: nothing is left in either folder', not left(d) and not left(other), (left(d), left(other)))
    for i in range(9): s.hear(put(d / 'q.wav', all_[32000 * i:32000 * (i + 3)]), d / 'q.json')
    check('no more than six are kept', len(left(d)) == 6, left(d)); check('and none at the end', s.end() == 0 and not left(d), left(d))
    s = Serve(); s.hear(whole, d / 'r.json'); s.p.kill(); s.p.wait(); check('killed: what is left still serves', align(whole, text, d / 'o.json')[0] == fresh and len(left(d)) == 1)

def parts():
    """As a server does it: `serve` hears a window, `align` gets the part from one sentence to another."""
    random.seed(4); d, e = T / 'w', T / 'n'; d.mkdir(); e.mkdir(); s = Serve(); far = {'with': [], 'without': []}; cost = {'with': 0, 'without': 0}; missing = {'with': 0, 'without': 0}; total = 0
    for n in ('alice_slt', 'alice_rms', 'fast_slt', 'storm_awb', 'ledger_slt', 'noisy_rms', 'room_awb', 'storm_rms'):
        data, k, text = sound(n), json.loads((known / f'{n}.json').read_text()), (known / f'{n}.txt').read_text(); s.hear(put(d / 'w.wav', data), d / 'r.json')
        firsts = [i for i, w in enumerate(k) if i == 0 or w['sentence'] != k[i - 1]['sentence']]
        for _ in range(2):
            a = random.choice(firsts[:len(firsts) // 3 + 1]); b = random.choice(firsts[-(len(firsts) // 3 + 1):]); b = b if b > a + 30 else len(k); ws = k[a:b]; begin = max(0, round((ws[0]['start'] - .3) * 100) / 100); end = min(len(data) / 32000, ws[-1]['end'] + .2); cut = data[int(begin * 16000) * 2:int(end * 16000) * 2]; t = text[ws[0]['at']:k[b]['at'] if b < len(k) else len(text)]; total += len(ws)
            for f, how in ((d, 'with'), (e, 'without')):
                (f / 't.txt').write_text(t); o, c = align(put(f / 'p.wav', cut), f / 't.txt', f / 'o.json'); cost[how] += c; got = []
                def walk(x):
                    for y in x:
                        if y['type'] == 'word': got.append(y)
                        else: walk(y.get('timeline', []))
                walk(json.loads(o)); at = {len(t.encode('utf-16-le')[:y['startOffsetUtf16'] * 2].decode('utf-16-le')): y['startTime'] for y in got if y['endTime'] > y['startTime']}
                for w in ws:
                    if not w.get('read', True): continue
                    x = at.get(w['at'] - ws[0]['at'])
                    if x is None: missing[how] += 1
                    else: far[how].append(abs(x + begin - w['start']))
    s.end()
    for how, x in far.items(): x.sort(); print(f'     {how:8} memory: {len(x)} of {total} words, median {statistics.median(x) * 1000:.0f} ms, 99% {x[int(len(x) * .99)] * 1000:.0f} ms, worst {x[-1] * 1000:.0f} ms, {sum(q > .5 for q in x)} off by more than 0.5 s, {missing[how]} without a time; {cost[how]:.1f} s of processor')
    a, b = far['with'], far['without']; check('as good with what was heard before', statistics.median(a) <= statistics.median(b) + .001 and a[int(len(a) * .99)] <= b[int(len(b) * .99)] + .02 and sum(q > .5 for q in a) <= sum(q > .5 for q in b) and missing['with'] <= missing['without'] + 2)
for w in what: print(f'== {w}', flush=True); {'right': right, 'parts': parts}[w]()
shutil.rmtree(T); print(f'{good} ok, {bad} failed'); sys.exit(bad > 0)
