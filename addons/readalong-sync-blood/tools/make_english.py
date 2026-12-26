#!/usr/bin/env python3
"""Makes recognizer/english.blood: how English words are spoken, and what the sounds of English are usually like.

    make_english.py CMUDICT ENGLISH.blood                     only the words anew; the sounds stay as they are in the file
    make_english.py CMUDICT ENGLISH.blood RECOGNIZER FOLDER.. the sounds too, from the recordings NAME.wav with their texts NAME.txt

CMUDICT is `cmudict.dict` of the CMU Pronouncing Dictionary (https://github.com/cmusphinx/cmudict). The recordings are lined up by
RECOGNIZER as it is, four at a time, and what it takes for each sound is averaged, every reader counting about the same. So a new table
leans on the one before it: build the program and do it again, until the numbers stay. From an empty table that took about six times.
Use recordings that anyone may use for this, such as LibriVox's, and never the ones that measure how good the result is."""
import concurrent.futures, os, pathlib, re, subprocess, sys, tempfile

SIGNS = dict(AA='a', AE='&', AH='u', AO='O', AW='W', AY='y', EH='e', ER='R', EY='A', IH='i', IY='I', OW='o', OY='Q', UH='q', UW='U', B='b', CH='C', D='d', DH='D', F='f', G='g', HH='h',
             JH='J', K='k', L='l', M='m', N='n', NG='N', P='p', R='r', S='s', SH='S', T='t', TH='T', V='v', W='w', Y='j', Z='z', ZH='Z')
PARTS, DIMS = 3, 24
# The program drops apostrophes. Where that makes two words one, these are the ones that stories have more of.
WITH_APOSTROPHE = {'ill', 'shell', 'wont', 'id', 'cant', 'hed', 'shed', 'im', 'ive', 'youre', 'dont'}

def words(dictionary):
    plain, marked = {}, {}
    for line in dictionary.read_text(encoding='utf-8').splitlines():
        word, *sounds = line.split('#')[0].split() or ['']
        bare = word.replace("'", '')
        # "read(2)" is another way to say it. The first one is taken.
        if sounds and re.fullmatch('[a-z]+', bare): (marked if "'" in word else plain).setdefault(bare, ''.join(SIGNS[s.rstrip('012')] for s in sounds))
    return {**marked, **plain, **{w: marked[w] for w in WITH_APOSTROPHE if w in marked}}

def sums(program, sound, out):
    subprocess.run([program, 'align', sound, sound.with_suffix('.txt'), f'{out}.json', '--language=en', f'--sums={out}.sums', '--overwrite'], check=True, env={**os.environ, 'BLOOD_THREADS': '2'})
    return [float(x) for x in pathlib.Path(f'{out}.sums').read_text().split()]

def usual(program, folders):
    sounds = [s for f in folders for s in sorted(pathlib.Path(f).glob('*.wav')) if s.with_suffix('.txt').exists()]
    if not sounds: sys.exit('make_english.py: no recordings with texts')
    with tempfile.TemporaryDirectory() as scratch, concurrent.futures.ThreadPoolExecutor(4) as four: read = list(four.map(lambda i: sums(program, sounds[i], f'{scratch}/{i}'), range(len(sounds))))
    rows = []
    for k in range(1 + PARTS * len(SIGNS)):
        # Frames, times said, sums.
        each = [r[k * (2 + DIMS):(k + 1) * (2 + DIMS)] for r in read]; each = [e for e in each if e[0]]
        weigh = [e[0] / (e[0] + 20) for e in each]
        lasts = max(sum(e[0] for e in each) / sum(e[1] for e in each), 1.2)
        rows.append([lasts] + [sum(w * e[2 + d] / e[0] for w, e in zip(weigh, each)) / sum(weigh) for d in range(DIMS)])
    print(f'{len(sounds)} recordings, {sum(r[k * (2 + DIMS)] for r in read for k in range(len(rows))) / 360000:.1f} hours')
    return ['    ' + ', '.join(f'{x:.4g}f32' if '.' in f'{x:.4g}' or 'e' in f'{x:.4g}' else f'{x:.4g}.0f32' for x in row) + ',' for row in rows]

if __name__ == '__main__':
    if len(sys.argv) < 3 or len(sys.argv) == 4: sys.exit(__doc__)
    file = pathlib.Path(sys.argv[2])
    table = usual(sys.argv[3], sys.argv[4:]) if len(sys.argv) > 4 else [l for l in file.read_text(encoding='utf-8').splitlines() if re.match(r' {4}-?\d', l)]
    spoken = words(pathlib.Path(sys.argv[1]))
    file.write_bytes(f'''/// Spoken English. Made by tools/make_english.py; change that, not this.
/// The words are from the CMU Pronouncing Dictionary, Copyright (C) 1993-2015 Carnegie Mellon University. All rights reserved.
/// Its licence is in notices/THIRD-PARTY.md. The sounds were learned from LibriVox recordings, which are in the public domain.
namespace recognizer

/// A sign for every sound.
pub const SIGNS: str = "{''.join(SIGNS.values())}"

/// For quiet, and then for the beginning, middle and end of every sound: how many hundredths of a second it lasts, and
/// how its numbers (`describe` in fine.blood) lie beside those of all speech, in the middle.
pub const USUAL: [f32; {len(table) * (1 + DIMS)}] = [
{chr(10).join(table)}
]

/// {len(spoken)} words in lower case without apostrophes, sorted, each with its sounds.
pub const WORDS: str = "{''.join(f'{w} {s}{chr(10)}' for w, s in sorted(spoken.items()))}"
'''.encode())
