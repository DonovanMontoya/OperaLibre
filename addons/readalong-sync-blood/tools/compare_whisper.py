#!/usr/bin/env python3
"""compare_whisper.py RECOGNIZER CACHE MODEL:LANGUAGE:SOUND.wav...   language detection and Whisper beside echogarden's, with
the options the server passes. MODEL "language" asks for the language. The reference's answers are kept in CACHE."""
import difflib, json, os, pathlib, resource, subprocess, sys, tempfile, time
rec, cache = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]); cache.mkdir(exist_ok=True, parents=True); ref = pathlib.Path(__file__).with_name('ref_echogarden.sh').resolve()
scratch = pathlib.Path(tempfile.mkdtemp(prefix='opl-whisper-')); (scratch / 'p').mkdir()
env = {'HOME': os.environ['HOME'], 'PATH': '/usr/bin'}
def flat(t, kind):
    for e in t:
        if e['type'] == kind: yield e
        elif 'timeline' in e: yield from flat(e['timeline'], kind)
def words(t): return [(''.join(c for c in w['text'].lower() if c.isalnum()), w['startTime'], w['endTime']) for w in flat(t, 'word') if any(c.isalnum() for c in w['text'])]
def run(cmd, out, **k):
    t = time.time(); p = subprocess.Popen([*map(str, cmd)], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, **k); err = p.stderr.read(); _, code, use = os.wait4(p.pid, 0); t = time.time() - t
    return (json.loads(pathlib.Path(out).read_text()) if code == 0 else err.decode()[-300:]), t, use.ru_maxrss // 1024
total = same = near = same_sentences = 0; gaps = []; ta = tb = 0
for case in sys.argv[3:]:
    model, lang, sound = case.split(':'); name = f'{model}-{lang}-{pathlib.Path(sound).stem}'; r, o = cache / f'{name}.json', scratch / f'{name}.json'
    args = lambda out: ['detect-speech-language', os.path.abspath(sound), out] if model == 'language' else ['transcribe', os.path.abspath(sound), out, '--engine=whisper', f'--whisper.model={model}', *([f'--language={lang}'] if lang else [])]
    info = cache / f'{name}.time'
    if not info.exists(): b, t, mb = run([ref, *args(r)], r); info.write_text(json.dumps([t, mb, b if isinstance(b, str) else '']))
    t2, mb2, err = json.loads(info.read_text()); a, t, mb = run([rec, *args(o), '--overwrite'], o, env=env); ta += t; tb += t2
    if isinstance(a, str) or err: print(f'{name}: ours {a if isinstance(a, str) else "answers"!r}; reference {err!r}'); continue
    b = json.loads(r.read_text())
    if model == 'language':
        P, Q = ({x['language']: x['probability'] for x in y} for y in (a, b)); worst = max((abs(P[k] - Q[k]) for k in Q), default=0)
        print(f'{name:28} ours {a[0]["language"] if a else None} {a[0]["probability"] if a else 0:.4f}, reference {b[0]["language"] if b else None} {b[0]["probability"] if b else 0:.4f}, largest gap {worst:.4f}, names {"same" if {(x["language"], x["languageName"]) for x in a} == {(x["language"], x["languageName"]) for x in b} else "DIFFER"}  {t:.2f}s {mb} MB, reference {t2:.2f}s {mb2} MB'); continue
    A, B = words(a), words(b); m = difflib.SequenceMatcher(None, [w[0] for w in A], [w[0] for w in B], autojunk=False).get_matching_blocks(); s = sum(x.size for x in m)
    g = [max(abs(A[x.a + k][i] - B[x.b + k][i]) for i in (1, 2)) for x in m for k in range(x.size)]; n = sum(x < .0215 for x in g); total += len(B); same += s; near += n; gaps += g
    print(f'{name:28} {len(B):4} words, ours {len(A):4}, {s:4} the same, {n:4} of them within 20 ms, worst {max(g, default=0):.2f}s; sentences {len(list(flat(a, "sentence")))}/{len(list(flat(b, "sentence")))}  {t:.2f}s {mb} MB, reference {t2:.2f}s {mb2} MB')
    if os.environ.get('SHOW') and s < max(len(A), len(B)):
        for op, i, j, k, l in difflib.SequenceMatcher(None, [w[0] for w in A], [w[0] for w in B], autojunk=False).get_opcodes():
            if op != 'equal': print('      ours', [w[:2] for w in A[i:j]][:12], 'reference', [w[:2] for w in B[k:l]][:12])
print(f'ALL {total} words, {same} the same, {near} within 20 ms; ours {ta:.1f}s, reference {tb:.1f}s'); subprocess.run(['rm', '-r', str(scratch)])
