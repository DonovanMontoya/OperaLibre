#!/usr/bin/env python3
"""verify_align.py RECOGNIZER KNOWN_DIR MODELS_FOLDER   `align` as the servers call it: its answers have the shape they
read, and whatever is wrong with the sound, the text or the arguments ends in a refusal or an empty timeline."""
import json, os, pathlib, random, resource, signal, subprocess, sys, tempfile, time, wave
rec, known, models = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]), os.path.abspath(sys.argv[3])
T = pathlib.Path(tempfile.mkdtemp(prefix='opl-align-')); env = {'HOME': str(T), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': models}; bad = 0
def check(what, ok, more=''):
    global bad; bad += not ok; print(('ok   ' if ok else 'FAIL ') + what, more)
def run(*a, limit=90):
    out = T / 'o.json'; out.unlink(missing_ok=True); t = time.time(); r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
    p = subprocess.run([rec, *map(str, a)], env=env, capture_output=True, text=True, timeout=limit); p.took = time.time() - t
    p.out = json.loads(out.read_text()) if out.exists() else None; return p
def align(sound, text, *more, **k):
    f = T / 't.txt'
    if isinstance(text, str): f.write_text(text)
    elif isinstance(text, bytes): f.write_bytes(text)
    else: f = text
    return run('align', sound, f, T / 'o.json', *more, '--overwrite', **k)
def flat(t, kind):
    for e in t:
        if e['type'] == kind: yield e
        elif 'timeline' in e: yield from flat(e['timeline'], kind)
def u16(s, a, b): return s.encode('utf-16-le')[a * 2:b * 2].decode('utf-16-le')
def shape(text, t):
    """What crates/alignment/src/timeline.rs needs to find: words in their sentences, places in the text, times in order."""
    last = 0; w = list(flat(t, 'word')); s = list(flat(t, 'sentence'))
    if ''.join(x['text'] for x in s) != text: return 'sentences are not the text'
    for x in s:
        flatt = ' '.join(x['text'].split()); at = 0
        for y in x['timeline']:
            at = flatt.find(y['text'], at)
            if at < 0: return f'{y["text"]!r} is not in its sentence'
            at += len(y['text'])
        if x['startTime'] != x['timeline'][0]['startTime'] or x['endTime'] != x['timeline'][-1]['endTime']: return 'a sentence is not as long as its words'
    for y in w:
        if u16(text, y['startOffsetUtf16'], y['endOffsetUtf16']) != y['text']: return f'{y["text"]!r} is elsewhere'
        if not last <= y['startTime'] <= y['endTime']: return 'times go back'
        last = y['startTime']
    return ''
storm, ledger = known / 'storm_rms', known / 'ledger_awb'; text = pathlib.Path(f'{storm}.txt').read_text(); wav = f'{storm}.wav'
for k in storm, ledger:
    t = pathlib.Path(f'{k}.txt').read_text(); p = align(f'{k}.wav', t, '--language=en'); e = shape(t, p.out or []); check(f'{k.name}: words, sentences and places', p.returncode == 0 and not e, e)
fancy = text.replace("'", '’').replace('light', 'light 😀 “naïve”', 3); p = align(wav, fancy, '--language=en'); e = shape(fancy, p.out or []); check('curly quotes, accents and emoji keep their UTF-16 places', not e, e)
p = align(wav, text); check('no language given, English text', p.returncode == 0 and shape(text, p.out) == '')
p = align(wav, text, '--language=tlh'); check('an unknown language: the words the server looks for', p.returncode == 1 and "Couldn't parse language identifier 'tlh'" in p.stderr and p.out is None, p.stderr.strip())
for what, a, t in (('no arguments', ('align',), None), ('a missing recording', ('align', T / 'none.wav', f'{storm}.txt', T / 'o.json'), None), ('a missing text', ('align', wav, T / 'none.txt', T / 'o.json'), None), ('an answer that cannot be written', ('align', wav, f'{storm}.txt', '/nowhere/o.json'), None)):
    p = run(*a); check(f'{what}: refused', p.returncode == 1 and p.stderr.strip() != '', p.stderr.strip()[:90])
for what, t in (('empty text', ''), ('text without words', '... — !\n\n"?"'), ('spaces', ' \n' * 5000)):
    p = align(wav, t, '--language=en'); check(f'{what}: an empty timeline', p.returncode == 0 and p.out == [], p.stderr[:90])
def sound(name, data, rate=16000):
    with wave.open(str(T / name), 'wb') as f: f.setnchannels(1); f.setsampwidth(2); f.setframerate(rate); f.writeframes(data)
    return T / name
r = random.Random(3); body = pathlib.Path(wav).read_bytes()
for what, s in (('silence', sound('a.wav', bytes(320000))), ('noise', sound('b.wav', r.randbytes(320000))), ('no sound at all', sound('c.wav', b'')), ('one sample', sound('d.wav', b'\1\0'))):
    p = align(s, text, '--language=en'); check(f'{what}: an empty timeline', p.returncode == 0 and p.out == [], f'{p.took:.1f}s {p.stderr[:80]}')
p = align(wav, pathlib.Path(f'{ledger}.txt').read_text(), '--language=en'); check('the text of another recording: an answer in order', p.returncode == 0 and shape(pathlib.Path(f'{ledger}.txt').read_text(), p.out or []) in ('', 'sentences are not the text'), f'{len(list(flat(p.out or [], "word")))} words')
for what, b in (('a header alone', body[:44]), ('half a header', body[:20]), ('cut off in the middle', body[:len(body) // 3]), ('bytes of nonsense', r.randbytes(50000)), ('an empty file', b'')):
    (T / 'x.wav').write_bytes(b); p = align(T / 'x.wav', text, '--language=en'); check(f'recording: {what}: no crash', p.returncode in (0, 1), f'exit {p.returncode} {p.stderr.strip()[:70]!r}')
codes = set()
for i in range(12):
    b = bytearray(body[:400000]); [b.__setitem__(r.randrange(44 if i % 2 else len(b)), r.randrange(256)) for _ in range(6)]; (T / 'x.wav').write_bytes(b); codes.add(align(T / 'x.wav', text, '--language=en').returncode)
check('12 recordings with changed bytes: no crash', codes <= {0, 1}, str(codes))
p = align(wav, b'\xff\xfe\x00bad \x80 text', '--language=en'); check('text that is not UTF-8: refused', p.returncode == 1, p.stderr.strip()[:70])
big = (text + '\n') * 3000; p = align(wav, big, '--language=en'); check(f'{len(big) / 1e6:.1f} MB of text that repeats', p.returncode == 0, f'{p.took:.1f}s, {len(list(flat(p.out or [], "word")))} words')
words = text.split(); other = ' '.join(r.choice(words) + r.choice('abcdefgh') for _ in range(300000)); both = other + '\n\n' + text + '\n\n' + other
p = align(wav, both, '--language=en'); w = {y['startOffsetUtf16'] - len(other) - 2: y for y in flat(p.out or [], 'word')}; rows = json.loads(pathlib.Path(f'{storm}.json').read_text()); good = sum(abs(w[x['at']]['startTime'] - x['start']) < .1 for x in rows if x['at'] in w)
check(f'the text in the middle of {len(both) / 1e6:.1f} MB of other text is found', good > .9 * len(rows), f'{good} of {len(rows)} words within 0.1 s, {p.took:.1f}s')
p = align(wav, 'x' * 5_000_000 + ' ' + text, '--language=en'); check('a word of five million letters', p.returncode == 0, f'{p.took:.1f}s')
p = align(wav, '9' * 200000 + ' ' + '1,' * 100000 + '7 ' + text, '--language=en'); check('numbers of two hundred thousand digits', p.returncode == 0, f'{p.took:.1f}s')
halves = 0
for i in range(8):
    o = T / 'k.json'; o.write_text('[]'); (T / 't.txt').write_text(text); q = subprocess.Popen([rec, 'align', wav, str(T / 't.txt'), str(o), '--language=en'], env=env, stderr=subprocess.DEVNULL); time.sleep(.25 * i + .05); q.send_signal(signal.SIGKILL); q.wait()
    try: json.loads(o.read_text())
    except ValueError: halves += 1
check('stopped at eight moments: never half an answer', halves == 0)
# The part it writes first has the program's number in its name, and somebody may have put a link of that name there.
mine = T / 'mine.txt'; mine.write_text('not for you'); links = [T / f'l.json.{i}.part' for i in range(os.getpid(), os.getpid() + 3000)]
for l in links: l.symlink_to(mine)
p = subprocess.run([rec, 'align', wav, T / 't.txt', T / 'l.json', '--language=en', '--overwrite'], env=env, capture_output=True, text=True); used = sum(not l.is_symlink() for l in links)
check('a link in the place of the part: the file it leads to stays as it was', p.returncode == 0 and used == 1 and mine.read_text() == 'not for you' and (T / 'l.json').read_text().startswith('['), f'{used} used')
q = subprocess.Popen([rec, 'serve', '--model=parakeet-tdt-110m'], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL); t = time.time()
try:
    for _ in range(400): q.stdin.write(b'x' * 65536); q.stdin.flush()
except OSError: pass
said = q.stdout.read(); q.wait(30); check('a request without an end: refused, and the end', b'"ok":false' in said and time.time() - t < 30, f'{said[-60:]} after {time.time() - t:.1f} s')
print('most memory', resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024, 'MB'); subprocess.run(['rm', '-r', str(T)]); print('failures', bad); sys.exit(bool(bad))
