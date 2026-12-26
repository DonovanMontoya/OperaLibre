#!/usr/bin/env python3
"""compare.py RECOGNIZER SOUND_FOLDER MODELS_FOLDER [REFERENCE_CACHE]
Puts every sound file through this recogniser and the reference (tools/ref.sh) with one `serve` process each, and counts
the words and times that agree. The reference's answers are kept in REFERENCE_CACHE. Then the cases that go wrong."""
import json, os, subprocess, sys, tempfile, time, pathlib, shutil, struct
rec, sounds, models = map(os.path.abspath, sys.argv[1:4])
cache = pathlib.Path(sys.argv[4] if len(sys.argv) > 4 else tempfile.mkdtemp(prefix='opl-ref-')); cache.mkdir(exist_ok=True)
here = pathlib.Path(__file__).parent; MARK = '@operalibre-recognizer '
scratch = tempfile.mkdtemp(prefix='opl-speech-')
env = {'HOME': scratch, 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': models}
class Serve:
    def __init__(s, cmd, env=None): s.p = subprocess.Popen(cmd + ['serve', '--model=parakeet-tdt-110m'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True)
    def ask(s, line):
        s.p.stdin.write((line if isinstance(line, str) else json.dumps(line)) + '\n'); s.p.stdin.flush()
        for l in s.p.stdout:
            if l.startswith(MARK): return json.loads(l[len(MARK):])
        return {'gone': s.p.wait()}
    def end(s): s.p.stdin.close(); return s.p.wait(20)
def words(p): return [(w['text'], w['startTime'], w['endTime']) for s in json.load(open(p)) for w in s['timeline']]
bad = 0
def check(what, ok, more=''):
    global bad; bad += not ok; print(('ok   ' if ok else 'FAIL ') + what, more)
ours = Serve([rec], env); theirs = None
files = sorted(p for p in os.listdir(sounds) if not p.endswith('.txt')); total = same = timed = exact = 0
for n in files:
    src, o, r = f'{sounds}/{n}', f'{scratch}/{n}.json', cache / f'{n}.json'
    if not r.exists() and not (cache / f'{n}.error').exists():
        theirs = theirs or Serve(['bash', str(here / 'ref.sh')]); a = theirs.ask({'audio': src, 'output': str(r)})
        if not a.get('ok'):
            (cache / f'{n}.error').write_text(json.dumps(a)); r.unlink(missing_ok=True)
            if 'gone' in a: theirs = None
    t = time.time(); a = ours.ask({'audio': src, 'output': o}); t = time.time() - t
    if not r.exists(): print(f'     {n}: reference {(cache / f"{n}.error").read_text()[:90]}; ours {str(a)[:90]}'); continue
    if not a.get('ok'): check(n, False, str(a)); continue
    A, B = words(o), words(r); import difflib
    m = [b for b in difflib.SequenceMatcher(None, [w[0] for w in A], [w[0] for w in B], autojunk=False).get_matching_blocks()]
    w = sum(b.size for b in m); tm = sum(A[b.a + k][1:] == B[b.b + k][1:] for b in m for k in range(b.size))
    e = open(o, 'rb').read() == open(r, 'rb').read(); total += len(B); same += w; timed += tm; exact += e
    print(f'     {n:16} {len(B):4} words in reference, {len(A):4} ours, {w:4} same, {tm:4} with the same times, file {"identical" if e else "differs"}, {t:.2f}s')
print(f'ALL {total} words, {same} the same, {timed} with the same times; {exact} files byte for byte identical')
if theirs: theirs.end()
check('a request that is not JSON is refused', ours.ask('nonsense').get('ok') is False)
check('a missing file is refused', ours.ask({'audio': '/nowhere.wav', 'output': f'{scratch}/x.json'}).get('ok') is False)
open(f'{scratch}/junk.mp3', 'wb').write(os.urandom(5000)); a = ours.ask({'audio': f'{scratch}/junk.mp3', 'output': f'{scratch}/x.json'}); check('a file ffmpeg cannot read is refused', a.get('ok') is False, a.get('error', '')[:70])
check('an output that cannot be written is refused', ours.ask({'audio': f'{sounds}/short3000.wav', 'output': '/nowhere/x.json'}).get('ok') is False)
check('and the next request is still served', ours.ask({'audio': f'{sounds}/one_slt.wav', 'output': f'{scratch}/again.json'}).get('ok') is True and len(words(f'{scratch}/again.json')) > 40)
check('it ends with its input', ours.end() == 0)
t = time.time(); p = subprocess.run([rec, 'serve', '--model=parakeet-tdt-110m', '--idle=1'], stdin=subprocess.PIPE if False else os.pipe()[0], env=env, capture_output=True); t = time.time() - t; check('it leaves when idle', p.returncode == 0 and .9 < t < 5, f'{t:.1f}s')
run = lambda *a, e=env: subprocess.run([rec, *a], env=e, capture_output=True, text=True, timeout=60)
check('no command: usage', run().returncode == 1 and 'Usage' in run().stderr)
check('unknown model', run('transcribe', 'a', 'b', '--model=x').stderr.strip() == 'Unknown speech model: x')
p = run('serve', '--model=parakeet-tdt-0.6b-v2'); check('a model that is neither there nor to be had (run this without a network)', p.returncode == 1 and 'could not be reached' in p.stderr, p.stderr)
check('check', run('check').returncode == 0)
M = pathlib.Path(models) / 'parakeet-tdt-110m'; D = pathlib.Path(scratch) / 'm' / 'parakeet-tdt-110m'; D.mkdir(parents=True); e2 = {**env, 'OPERALIBRE_READALONG_MODELS': str(D.parent)}
def fresh():
    for f in M.iterdir(): (D / f.name).unlink(missing_ok=True); (D / f.name).symlink_to(f)
def damage(name, change, speech=False):
    fresh(); b = bytearray((M / name).read_bytes()); change(b); (D / name).unlink(); (D / name).write_bytes(b); return run('transcribe', f'{sounds}/one_slt.wav', f'{scratch}/d.json', '--model=parakeet-tdt-110m', e=e2) if speech else run('check', e=e2)
p = damage('joiner.int8.onnx', lambda b: b.pop()); check('a model file one byte short is not used', p.returncode == 1 and 'not installed' in p.stderr)
import random; random.seed(5); codes = {}
for i in range(24):
    n = ('decoder.int8.onnx', 'joiner.int8.onnx', 'tokens.txt')[i % 3]
    def c(b):
        for _ in range(20): b[random.randrange(min(len(b), 4000 if i % 2 else len(b)))] = random.randrange(256)
    p = damage(n, c, True); codes[p.returncode] = codes.get(p.returncode, 0) + 1
    if p.returncode not in (0, 1): print('     code', p.returncode, n, p.stderr[-200:])
check('24 damaged files of the right size: a plain refusal or still usable, never a crash', set(codes) <= {0, 1}, str(codes))
# Numbers no sound can give: not a number, and infinity, in the offsets and gains of every graph, with real speech.
for n, at in (('encoder.int8.onnx', 21300723), ('encoder.int8.onnx', 21296530), ('encoder.int8.onnx', 21291213), ('joiner.int8.onnx', 8856), ('joiner.int8.onnx', 6265), ('decoder.int8.onnx', 1218)):
    for what, bits in (('nan', b'\x00\x00\xc0\x7f'), ('infinity', b'\x00\x00\x80\x7f')):
        def put(b): b[at:at + 4] = bits
        p = damage(n, put, True); check(f'{what} in {n} at {at}: no crash', p.returncode in (0, 1), f'exit {p.returncode} {p.stderr.strip()[:70]}')
def zeros(b): b[1000:200000] = bytes(199000)
p = damage('encoder.int8.onnx', zeros); check('an encoder with a blank stretch is refused', p.returncode == 1, p.stderr.strip()[:80])
shutil.rmtree(scratch); print('failures', bad); sys.exit(bool(bad))
