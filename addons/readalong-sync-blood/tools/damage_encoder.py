#!/usr/bin/env python3
"""damage_encoder.py RECOGNIZER MODEL_FOLDER [ROUNDS]   changes bytes in the parts of the encoder file that describe the
model (its steps, names and shapes), keeping its size, and sees that the program refuses or copes, and never crashes."""
import os, pathlib, random, re, shutil, subprocess, sys, tempfile
rec, model, n = sys.argv[1], pathlib.Path(sys.argv[2]), int(sys.argv[3]) if len(sys.argv) > 3 else 40
top = tempfile.mkdtemp(prefix='opl-damage-'); d = pathlib.Path(top) / model.name; d.mkdir()
for f in model.iterdir(): shutil.copy(f, d) if f.name.startswith('encoder') else (d / f.name).symlink_to(f)
p = d / 'encoder.int8.onnx'; size = p.stat().st_size; random.seed(11); codes = {}
# Everything that is not a tensor's own numbers: the list of steps, the names, the shapes.
listed = subprocess.run([sys.executable, '-I', pathlib.Path(__file__).with_name('onnx_dump.py'), p, '--weights', '--nodes'], capture_output=True, text=True).stdout
raw = sorted((int(a), int(b)) for a, b in re.findall(r"raw \((\d+), (\d+)\)", listed))
big = p.read_bytes().find(b'onnx::Slice_1228')  # the table of positions, 20 MB, is a constant among the steps
raw = sorted(raw + ([(big + 64, raw[0][0] - 200)] if big > 0 else [])); gaps, at = [], 0
for x, y in raw:
    if x > at: gaps.append((at, x))
    at = max(at, y)
gaps.append((at, size)); spots = [i for x, y in gaps for i in range(x, y)]
print('bytes that describe the model:', len(spots))
f = open(p, 'r+b')
for i in range(n):
    at = random.choice(spots); at = min(at, size - 16); f.seek(at); old = f.read(16); new = bytearray(old)
    for _ in range(random.choice((1, 3, 10))): new[random.randrange(16)] = random.randrange(256)
    f.seek(at); f.write(new); f.flush()
    r = subprocess.run([rec, 'check'], env={'HOME': top, 'OPERALIBRE_READALONG_MODELS': top}, capture_output=True, text=True, timeout=60)
    codes[r.returncode] = codes.get(r.returncode, 0) + 1
    if r.returncode not in (0, 1): print('CRASH', r.returncode, at, r.stderr[-300:])
    f.seek(at); f.write(old); f.flush()
shutil.rmtree(top); print(f'{n} damaged encoders:', codes); sys.exit(not set(codes) <= {0, 1})
