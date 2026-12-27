#!/usr/bin/env python3
"""verify_whisper.py RECOGNIZER ggml-tiny.bin SPEECH.wav [sound|model|weights]   damaged models, sounds without speech, and
arguments, for `detect-speech-language` and `transcribe --engine=whisper`: a refusal or an answer, never a crash.
Use only local fixtures here. verify_fetch.py covers missing models in its isolated network."""
import json, os, pathlib, random, resource, shutil, signal, struct, subprocess, sys, tempfile, time, wave
if len(sys.argv) < 4: sys.exit('Usage: verify_whisper.py RECOGNIZER ggml-tiny.bin SPEECH.wav [sound|model|weights]')
rec, good, wav = map(os.path.abspath, sys.argv[1:4])
for fixture in (good, wav):
    if not pathlib.Path(fixture).is_file(): sys.exit(f'Missing local fixture: {fixture}')
only = sys.argv[4:] or ['sound', 'model', 'weights']; bad = 0; r = random.Random(9)
tmp = tempfile.TemporaryDirectory(prefix='opl-whisper-')
T = pathlib.Path(tmp.name); M = T / 'm'; M.mkdir()
# Keep models beside the installed program from overriding the test copy.
rec = shutil.copy2(rec, M / 'recognizer')
env = {'HOME': str(T), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': str(M)}
def check(what, ok, more=''):
    global bad; bad += not ok; print(('ok   ' if ok else 'FAIL ') + what, more, flush=True)
APART = []
def run(*a, limit=100):
    o = T / 'o.json'; o.unlink(missing_ok=True); t = time.time(); p = subprocess.run([*APART, rec, *map(str, a), '--overwrite'], env=env, capture_output=True, text=True, timeout=limit); p.took = time.time() - t; p.out = json.loads(o.read_text()) if o.exists() else None; return p
hear = lambda s, *more: run('transcribe', s, T / 'o.json', '--engine=whisper', '--whisper.model=tiny', *(more or ['--language=en'])); tell = lambda s: run('detect-speech-language', s, T / 'o.json')
fine = lambda p: p.returncode in (0, 1) and (p.returncode == 1) == (p.out is None) and (p.returncode == 0 or p.stderr.strip() != '')
copy = M / 'ggml-tiny.bin'
shutil.copyfile(good, copy)
with wave.open(wav) as f: speech = f.readframes(16000 * 12)
def sound(name, data):
    with wave.open(str(T / name), 'wb') as f: f.setnchannels(1); f.setsampwidth(2); f.setframerate(16000); f.writeframes(data)
    return T / name
short = sound('short.wav', speech)
if 'sound' in only:
    for what, s in (('silence', bytes(960000)), ('no sound', b''), ('one sample', b'\1\0'), ('a tenth of a second', speech[8000:11200])):
        s = sound('s.wav', s); p, q = tell(s), hear(s); check(f'{what}: an answer', p.returncode == q.returncode == 0 and isinstance(p.out, list) and isinstance(q.out, list), f'{len(p.out or [])} languages, {len(q.out or [])} paragraphs, {q.took:.1f}s')
    s = sound('s.wav', b''.join(struct.pack('<h', int(r.gauss(0, 3000))) for _ in range(16000 * 65))); p, q = tell(s), hear(s); check('65 seconds of noise: an answer in time', p.returncode == q.returncode == 0 and q.took < 60, f'{q.took:.1f}s')
    s = sound('s.wav', b''.join(struct.pack('<h', 20000 if i // 40 % 2 else -20000) for i in range(16000 * 35))); q = hear(s); check('35 seconds of a loud tone', q.returncode == 0 and q.took < 60, f'{q.took:.1f}s')
    many = lambda q: sum(len(s['timeline']) for g in q.out for s in g['timeline']) if q.out else 0; full = many(hear(short, '--language=en'))
    for by in (.3, .1, .01):
        n = many(hear(sound('s.wav', b''.join(struct.pack('<h', round(x * by)) for x, in struct.iter_unpack('<h', speech))), '--language=en')); check(f'speech at {by} of its volume: as many words', full > 20 and abs(n - full) <= full * .1, f'{n} for {full}')
    p = hear(short, '--language=tlh'); check('a language no one knows', p.returncode == 1 and "language identifier 'tlh'" in p.stderr)
    p = hear(short, '--language=de'); check('English heard as German: an answer', p.returncode == 0)
    p = hear(short, '--x'); check('no language given: it is found', p.returncode == 0 and len(p.out) == 1)
    p = run('transcribe', short, T / 'o.json', '--engine=whisper', '--whisper.model=huge'); check('a model no one knows', p.returncode == 1 and 'huge' in p.stderr, p.stderr.strip())
    (T / 'de.txt').write_text('Als der Morgen kam, lag der Hafen noch im Nebel. Der alte Fischer stand am Ufer und zählte die Boote. Gestern waren es siebzehn gewesen, heute nur sechzehn.')
    p = run('align', short, T / 'de.txt', T / 'o.json', '--language=de'); w = [x for g in p.out for s in g['timeline'] for x in s['timeline']] if p.out else []; check('a text that is not understood lies along the speech, in order', p.returncode == 0 and len(w) == 28 and all(a['startTime'] <= b['startTime'] for a, b in zip(w, w[1:])), len(w))
    (T / 'de.txt').write_text('Guten Tag.')
    p = run('align', short, T / 'de.txt', T / 'o.json', '--language=de'); check('two words that no one said: an empty timeline', p.returncode == 0 and p.out == [])
    halves = 0
    for i in range(6):
        o = T / 'k.json'; o.write_text('[]'); q = subprocess.Popen([rec, 'transcribe', str(short), str(o), '--engine=whisper', '--whisper.model=tiny', '--language=en'], env=env, stderr=subprocess.DEVNULL); time.sleep(.2 * i + .05); q.send_signal(signal.SIGKILL); q.wait()
        try: json.loads(o.read_text())
        except ValueError: halves += 1
    check('stopped at six moments: never half an answer', halves == 0)
# One copy is changed in place and mended again: the file is large.
size = copy.stat().st_size
def changed(at, data, act):
    with open(copy, 'r+b') as f: f.seek(at); old = f.read(len(data)); f.seek(at); f.write(data)
    try: return act(short)
    finally:
        with open(copy, 'r+b') as f: f.seek(at); f.write(old)
# Where everything lies.
with open(good, 'rb') as f:
    i = lambda n: struct.unpack(f'<{n}i', f.read(4 * n)); i(12); a, b = i(2); f.seek(a * b * 4, 1); words = f.tell(); n, = i(1)
    for _ in range(n): k, = i(1); f.seek(k, 1)
    parts = []
    while h := f.read(12):
        at = f.tell() - 12; d, k, t = struct.unpack('<3i', h); dims = i(d); name = f.read(k).decode(); c = 1
        for x in dims: c *= x
        parts.append((name, at, f.tell(), c * (2 if t else 4), t)); f.seek(parts[-1][3], 1)
if 'model' in only:
    codes = {}
    for at in [*range(0, 48, 4), 48, 52, words, words + 4, parts[0][1], parts[0][1] + 4, parts[0][1] + 8, parts[0][1] + 12, parts[5][1] + 12, parts[9][1] + 16]:
        for v in (0, 1, 0x7fffffff, 0xffffffff): p = changed(at, struct.pack('<I', v), tell); codes[p.returncode] = codes.get(p.returncode, 0) + 1; bad += (not fine(p)); fine(p) or print('     at', at, v, p.returncode, p.stderr[-200:])
    check('every count of the description changed: a refusal', set(codes) == {1} or set(codes) == {0, 1} and codes[0] < 12, str(codes))
    for cut in (0, 3, 40, 60000, words + 1000, parts[3][1] + 5, size // 2, size - 1):
        # It asks for the whole one then. Here it must not get it.
        os.truncate(copy, cut); APART[:] = ['unshare', '-Urn']; p = tell(short); APART.clear(); check(f'the first {cut} bytes only: refused', p.returncode == 1 and p.out is None and 'could not be reached' in p.stderr, p.stderr.strip()[:70]); shutil.copyfile(good, copy)
if 'weights' in only:
    find = lambda s: next(p for p in parts if p[0] == s)
    for name in ('encoder.blocks.1.attn_ln.weight', 'decoder.blocks.2.mlp_ln.bias', 'decoder.token_embedding.weight', 'encoder.conv1.weight', 'decoder.positional_embedding'):
        for what, bits in (('nan', (b'\0\0\xc0\x7f', b'\0\x7e')), ('infinity', (b'\0\0\x80\x7f', b'\0\x7c'))):
            _, _, at, long, half = find(name); p = changed(at, bits[half] * (long // len(bits[half]) if long < 5000 else 300), hear); check(f'{what} in {name}: refused', fine(p) and p.returncode == 1, f'exit {p.returncode}, {p.took:.1f}s')
    for name in ('decoder.blocks.0.cross_attn.query.weight', 'encoder.blocks.3.mlp.0.weight', 'decoder.blocks.3.attn.out.weight'):
        _, _, at, long, half = find(name); p = changed(at, r.randbytes(long), hear); check(f'nonsense in {name}: no crash', fine(p) and p.took < 60, f'exit {p.returncode}, {p.took:.1f}s')
tmp.cleanup(); print('most memory', resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024, 'MB; failures', bad); sys.exit(bool(bad))
