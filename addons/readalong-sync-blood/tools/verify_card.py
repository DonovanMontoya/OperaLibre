#!/usr/bin/env python3
"""verify_card.py RECOGNIZER MODELS_FOLDER [KNOWN_DIR] [--driver=FOLDER_OF_LIBCUDA]   the graphics card, and everything that can be wrong with it.

Without KNOWN_DIR: the trial run with a driver that is missing, too old, fails at any of its functions or answers nonsense. Needs neither
a card nor the larger model. With KNOWN_DIR (from make_known.py) and the larger model: a book's sounds with such drivers. With a card, whose
driver's library is in the system or in --driver: its words beside the processor's, and a failure at any moment."""
import difflib, json, os, pathlib, random, re, shutil, subprocess, sys, tempfile
rec, models = map(os.path.abspath, sys.argv[1:3]); more = [a for a in sys.argv[3:] if not a.startswith('--')]; known = pathlib.Path(more[0]).resolve() if more else None
driver = next((a[9:] for a in sys.argv if a.startswith('--driver=')), None); T = pathlib.Path(tempfile.mkdtemp(prefix='opl-card-')); good = bad = 0; FAST, LARGE = 'parakeet-tdt-110m', 'parakeet-tdt-0.6b-v2'; MARK = '@operalibre-recognizer '
def check(w, ok, extra=''):
    global good, bad; good += bool(ok); bad += not ok; print('ok  ' if ok else 'FAIL', w, '' if ok else str(extra)[:700], flush=True)
code = pathlib.Path(__file__).with_name('fake_card.c')
for name, flags in (('fake', []), ('old', ['-DOLD'])): (T / name).mkdir(); subprocess.run(['gcc', '-shared', '-fPIC', '-O1', *flags, str(code), '-o', str(T / name / 'libcuda.so.1'), '-ldl'], check=True)
(T / 'empty').mkdir(); (T / 'empty' / 'libcuda.so.1').write_text('no library')
def run(args, library='fake', **env):
    where = {'LD_LIBRARY_PATH': str(T / library) if library in ('fake', 'old', 'empty') else library} if library else {}
    return subprocess.run([rec, 'x/recognizer', *args], env={'HOME': str(T), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': models, **where, **{k: str(v) for k, v in env.items()}}, capture_output=True, text=True, timeout=600)
NAMES = ['cuInit', 'cuDeviceGet', 'cuCtxCreate_v2', 'cuModuleLoadData', 'cuModuleGetFunction', 'cuMemAllocHost_v2', 'cuMemAlloc_v2', 'cuMemsetD8_v2', 'cuMemcpyHtoD_v2', 'cuMemcpyDtoH_v2', 'cuLaunchKernel']
TOLD = re.compile(r"the graphics card's driver says: .+ \(999\)")

print('== the trial run', flush=True); probe = ['probe', FAST, '--provider=cuda', '--once']
def refused(what, why, **how): p = run(probe, **how); check(f'{what}: refused, with the reason', p.returncode == 1 and not p.stdout and re.search(why, p.stderr) and p.stderr.count('\n') == 1, (p.returncode, p.stdout, p.stderr))
for n in NAMES: refused(f'{n} fails', TOLD, FAIL_NAME=n)
refused('a driver without one of the functions', 'not one this recognizer knows', library='old')
refused('a file that is no library', 'libcuda.so.1, which is part of|driver says', library='empty')
refused('a card that answers with nothing but 0', 'answers are wrong'); refused('a card that answers with small nonsense', 'answers are wrong', FILL=60); refused('a card that answers with what is no number', 'no number', FILL=255)
p = run(['probe', FAST, '--provider=cpu', '--once'], library='old'); check('the processor does not ask for a card', p.returncode == 0 and json.loads(p.stdout)['speed'] > 0, p.stderr)
p = run(['probe', FAST, '--provider=tpu']); check('another provider is refused', p.returncode == 1 and 'cuda' in p.stderr, p.stderr)
if os.path.exists('/proc/driver/nvidia/version') and pathlib.Path(models, LARGE).exists():
    p = run(['plan', str(T / 'plan.json'), '--language=en', '--gpu'], FAIL_NAME='cuCtxCreate_v2'); x = json.loads((T / 'plan.json').read_text()); check('a plan with a card that fails: the processor, and why', p.returncode == 0 and LARGE + '-gpu' not in (x['model'], x['retryModel']) and x['model'] and ('told to fail' in x['note'] or 'less than' in x['note']), x)

def words(path):
    def walk(t):
        for e in t:
            if e['type'] == 'word': yield e
            else: yield from walk(e.get('timeline', []))
    return list(walk(json.loads(pathlib.Path(path).read_text())))
def hear(name, out, model=LARGE + '-gpu', **how): p = run(['transcribe', str(known / f'{name}.wav'), str(T / out), f'--model={model}'], **how); return p, (T / out).read_bytes() if (T / out).exists() else b''
def alike(a, b):
    a, b = ([w['text'].lower() for w in words(T / x)] for x in (a, b)); return 2 * sum(m.size for m in difflib.SequenceMatcher(None, a, b, autojunk=False).get_matching_blocks()) / max(1, len(a) + len(b))
def once(text): return text.count('The graphics card cannot be used, so the processor goes on: ') == 1 and text.count('\n') == 1
if known:
    print('== a book, with a driver that fails', flush=True); S = 'changed_rms'; p, own = hear(S, 'own.json', LARGE, library=None); check('the processor alone', p.returncode == 0 and len(words(T / 'own.json')) > 100, p.stderr)
    for n in NAMES: p, got = hear(S, 'o.json', FAIL_NAME=n); check(f'{n} fails: the processor\'s words, and the reason once', p.returncode == 0 and got == own and once(p.stderr) and TOLD.search(p.stderr), (p.returncode, p.stderr, got == own))
    p, got = hear(S, 'o.json', FILL=255); check('no numbers: the processor\'s words', p.returncode == 0 and got == own and once(p.stderr) and 'no number' in p.stderr, p.stderr)
card = run(probe, library=driver).returncode == 0 if known else False
if card:
    where = next((str(pathlib.Path(d) / 'libcuda.so.1') for d in ([driver] if driver else []) + ['/usr/lib/x86_64-linux-gnu', '/usr/lib64', '/usr/lib'] if (pathlib.Path(d) / 'libcuda.so.1').exists())); print('== a card', flush=True); random.seed(5)
    for n in (S, 'storm_slt', 'noisy_rms', 'ledger_awb'):
        hear(n, 'own2.json', LARGE, library=None); p, _ = hear(n, 'card.json', library=driver); same = alike('own2.json', 'card.json'); check(f'{n}: {same:.1%} of the processor\'s words', p.returncode == 0 and not p.stderr and same > .97, p.stderr)
    p, first = hear(S, 'a.json', REAL=where, COUNT=T / 'n'); total = int((T / 'n').read_text()); p, again = hear(S, 'b.json', library=driver); check(f'the same answer twice, through {total} calls of the driver', first == again, p.stderr)
    for at in sorted(random.sample(range(1, total), 24)): p, got = hear(S, 'o.json', REAL=where, FAIL_AT=at); same = alike('own.json', 'o.json') if got else 0; check(f'call {at} fails: {same:.1%} of the processor\'s words, and the reason once', p.returncode == 0 and same > .97 and once(p.stderr), (p.returncode, p.stderr))
    q = subprocess.Popen([rec, 'x/recognizer', 'serve', f'--model={LARGE}-gpu'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env={'HOME': str(T), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': models, 'LD_LIBRARY_PATH': str(T / 'fake'), 'REAL': where, 'FAIL_AT': str(total + 200)}); answers = []
    for i, n in enumerate((S, S, 'storm_slt', S)):
        q.stdin.write(json.dumps({'audio': str(known / f'{n}.wav'), 'output': str(T / f's{i}.json')}) + '\n'); q.stdin.flush()
        for l in q.stdout:
            if l.startswith(MARK): answers.append(json.loads(l[len(MARK):])['ok']); break
    q.stdin.close(); said = q.stderr.read(); q.wait(30); check('`serve`: a card that goes in the second sound; it and the others are answered, the reason comes once', answers == [True] * 4 and once(said) and (T / 's0.json').read_bytes() == first and (T / 's3.json').read_bytes() == own and alike('own.json', 's1.json') > .97, (answers, said))
elif known: print('   no card here that works')
shutil.rmtree(T); print(f'{good} ok, {bad} failed'); sys.exit(bad > 0)
