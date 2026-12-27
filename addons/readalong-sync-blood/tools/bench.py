#!/usr/bin/env python3
"""bench.py RECOGNIZER MODELS_FOLDER ROUNDS KNOWN_DIR   time and memory beside echogarden, taking turns on the same files."""
import os, pathlib, statistics, subprocess, sys, tempfile, time
rec, models, rounds, K = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), int(sys.argv[3]), pathlib.Path(sys.argv[4]).resolve(); ref = str(pathlib.Path(__file__).with_name('ref_echogarden.sh').resolve()); T = tempfile.mkdtemp(prefix='opl-bench-')
def run(cmd):
    t = time.time(); p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env={**os.environ, 'OPERALIBRE_READALONG_MODELS': models}); _, code, u = os.wait4(p.pid, 0); assert code == 0, cmd; return time.time() - t, u.ru_utime + u.ru_stime, u.ru_maxrss / 1024
w = lambda m, n: ['transcribe', f'{K}/{n}.wav', f'{T}/o.json', '--engine=whisper', f'--whisper.model={m}', '--language=en']
for what, a in (('align, 238 s', ['align', f'{K}/alice_slt.wav', f'{K}/alice_slt.txt', f'{T}/o.json', '--language=en']), ('align, 73 s', ['align', f'{K}/storm_slt.wav', f'{K}/storm_slt.txt', f'{T}/o.json', '--language=en']), ('language, 30 s', ['detect-speech-language', f'{T}/l.wav', f'{T}/o.json']), ('tiny.en, 73 s', w('tiny.en', 'storm_slt')), ('base.en, 73 s', w('base.en', 'storm_slt'))):
    subprocess.run(['ffmpeg', '-nostdin', '-loglevel', 'error', '-y', '-i', f'{K}/storm_slt.wav', '-t', '30', '-c:a', 'pcm_s16le', f'{T}/l.wav']); us, them = [], []
    for _ in range(rounds): us.append(run([rec, *a])); them.append(run([ref, *a]))
    m = lambda x: '%5.2f s, %5.1f s of processor, %4.0f MB' % tuple(statistics.median(c) for c in zip(*x)); print(f'{what:16} ours {m(us)}   echogarden {m(them)}')
