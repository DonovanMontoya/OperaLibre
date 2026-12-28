#!/usr/bin/env python3
"""sparse_run.py RECOGNIZER OUT 'SETTINGS' DIR...   runs `sparse` over every recording of the folders, four at
a time, and adds up what it heard. SETTINGS are its options. Score the answers in OUT with score.py."""
import concurrent.futures, json, pathlib, subprocess, sys
exe, out, options = sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3].split(); out.mkdir(parents=True, exist_ok=True)
jobs = [w for d in sys.argv[4:] for w in sorted(pathlib.Path(d).glob('*.wav')) if w.with_suffix('.txt').exists()]
def one(w):
    r = subprocess.run([exe, 'sparse', w, w.with_suffix('.txt'), out / f'{w.stem}.json', '--trace', *options], capture_output=True, text=True, timeout=100)
    return w.stem, r.returncode, r.stderr.strip().splitlines()[-1:] or ['']
total = heard = 0
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    for name, code, said in pool.map(one, jobs):
        if code: print(f'  {name}: failed {code} {said[0][:200]}'); continue
        if not said[0]: print(f'  {name}: turned away, there is no sound'); continue
        e = json.loads(said[0]); total += e['total']; heard += e['heard']
        print(f"  {name:12} {e['total']:6.0f} s, heard {e['heard'] / e['total'] * 100:4.1f}% in {e['windows']} windows, {e['good']} of use; hearing {e['hearing']:.2f} s, laying {e['laying']:.2f} s" + (f"; NOT TRUSTED ({e['why']}), all heard in {e['again']:.2f} s" if e['why'] else ''))
print(f'  all: heard {heard / max(total, 1) * 100:.1f}% of {total:.0f} s')
