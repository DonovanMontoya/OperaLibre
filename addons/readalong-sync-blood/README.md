# The read-along add-on's speech recogniser in Blood

Takes the place of `addons/readalong-sync/recognize.mjs` on the processor: the same commands (`plan`, `serve`,
`transcribe`, `probe`, `check`), replies and timeline files, without Node, sherpa-onnx or ONNX Runtime.
`addon-shim.mjs` ships as `recognize.mjs`: it turns the Node process into this program, so the servers need no change.

| File | What it does |
|---|---|
| `onnx.blood` | reads the model files (protobuf), checking every length |
| `sound.blood` | the picture of the sound: 80 pitches every 10 ms |
| `encoder.blood` | the FastConformer encoder |
| `decoder.blood` | the text network, the joiner and the greedy search with times |
| `kernel.blood` | the matrix products, 8-bit and 32-bit |
| `vector.blood` | rounding, normalising, softmax and the curved functions |
| `words.blood`, `wave.blood` | cutting, words, timeline JSON; WAV and resampling |
| `models.blood`, `plan.blood`, `main.blood` | finding models, choosing them, the commands |

## Exact on purpose
A quantised model magnifies the last bit: one rounding that differs changes a word now and then. So every step rounds as
the reference does, down to the order of its sums. What that took, none of it documented anywhere:
- Features: Kaldi's "povey" window, 0 to 7600 Hz, `log(x + 2^-24)`, kissfft with the sums in the order its compiler chose,
  and glibc's `logf`, which is not always the nearest number.
- Four of the five normalisations of a layer use Welford's running mean. The last one, which ONNX Runtime joins with the
  addition before it, uses plain sums.
- Softmax adds its eight running sums in pairs.

One difference is kept. The reference's text network multiplies with an instruction that clips sums at 16 bits on
processors without VNNI. This program gives the exact sum. `tools/lstm_overflow.py` shows it.

## Speed
- Weights stay in the mapped file and are unpacked one matrix at a time into a buffer all threads share.
- LLVM 19 takes `sum + madd(a, b)` apart and loses the one instruction for it. The small arrays in `six` and `line`
  prevent that. After any change there: `objdump -d` must show 12 `vpmaddwd` in `six` and no `vpmovsxwd`.
- In a hot loop, cut out what one round reads and index into that. A check on every load made the program half as fast.
- `blood check` accepts code that the build refuses (a struct holding a slice, kept in a `Vec`): build before trusting it.

## Tests
`blood test --release`, then with the scripts in `tools/`:
- `make_audio.sh DIR` makes the recordings (synthetic speech, noise, silence, very short files).
- `compare.py RECOGNIZER DIR MODELS` puts them through both programs and tries what can go wrong.
- `damage_encoder.py` changes the encoder file's description.
- `ort_tap.c` and `judge` compare every graph number by number; `tap_model.py` adds inner numbers to what a model answers.

## Not here
The graphics card, downloading models, and forced alignment. The 0.6B model has never been run: nothing in the code is
tied to the small model's sizes, but only a test can show that it works.
