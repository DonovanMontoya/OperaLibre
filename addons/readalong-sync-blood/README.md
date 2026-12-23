# The read-along add-on in Blood

One program in the place of Node, `recognize.mjs`, sherpa-onnx, ONNX Runtime, echogarden and whisper.cpp, on the processor:
- the recogniser's commands (`plan`, `serve`, `transcribe --model=`, `probe`, `check`) with the same replies and files;
- echogarden's `align`, `detect-speech-language` and `transcribe --engine=whisper`, as far as the servers use them.

`ADDON.json` shows how the add-on is described when this is all of it: `cli` and `recognizer` are both this program, and the
servers need no change. `addon-shim.mjs` is for an add-on that keeps Node: shipped as `recognize.mjs`, it becomes this program.

| File | What it does |
|---|---|
| `onnx.blood` | reads the model files (protobuf), checking every length |
| `sound.blood` | the picture of the sound: 80 pitches every 10 ms |
| `encoder.blood` | the FastConformer encoder |
| `decoder.blood` | the text network, the joiner and the greedy search with times |
| `ggml.blood`, `whisper.blood` | reads whisper.cpp's model files; Whisper's encoder and decoder |
| `listener.blood` | what echogarden does around Whisper: silence, choosing pieces, times, words |
| `kernel.blood` | the matrix products, 8-bit and 32-bit |
| `vector.blood` | rounding, normalising, softmax and the curved functions |
| `words.blood`, `wave.blood` | cutting, words, timeline JSON; WAV and resampling |
| `script.blood`, `language.blood` | the text: words, sentences, numbers as they are read, its language |
| `match.blood`, `fine.blood`, `align.blood` | alignment |
| `models.blood`, `plan.blood`, `main.blood` | finding models, choosing them, the commands |

## What the servers ask of the add-on
Both servers run the same command lines (`apps/server/src/sync/{aligner,runtime,planning}.rs`, `chapter_notes.rs:644`;
`apps/server-blood/server/{aligner,notes}.blood`). `CLI` is `cli` of `ADDON.json` followed by its `cliArgs`. Every call
ends with `--overwrite`. The folder of the add-on's ffmpeg comes first on PATH.

| Call | Then read |
|---|---|
| `CLI align AUDIO TEXT.txt OUT.json [--language=xx] --overwrite` | `OUT.json` |
| `CLI detect-speech-language AUDIO OUT.json --overwrite` | `OUT.json` |
| `CLI transcribe AUDIO OUT.json --engine=whisper --whisper.model=M [--language=xx] --overwrite` | `OUT.json` |
| `cli recognize.mjs plan OUT.json [--language=xx] [--gpu] --overwrite` | `OUT.json` |
| `cli recognize.mjs serve --model=M [--idle=30]` | a reply line for each request line |

- AUDIO is 16 kHz mono 16-bit WAV cut by ffmpeg: up to 360 s for `align` and recognition, 30 s for the language.
- `xx` is two letters, from the book. It is left out when the book does not say. `M` is `tiny.en` and, for a second try and
  for chapter notes, `base.en`; for other languages than English `tiny` and `base`. When a chapter is tried with a larger
  model it is `small.en` or `small`. English books use Parakeet (`serve`)
  first where `plan` offers it, with `base.en` for the second try.
- Timelines (`crates/alignment/src/timeline.rs`): a list, or an object with a `timeline`, of `{type, text, startTime, endTime,
  startOffsetUtf16?, endOffsetUtf16?, timeline?}`. Other fields are ignored. From `align` it uses the entries of type
  `sentence`: text, times, and the first place inside it, which decides the chapter of the EPUB. From their `word`s it uses text
  and times. Each word's text must be found in the sentence's, in order. A sentence or word that does not end after it
  starts is dropped. From `transcribe` it uses every `word`; chapter notes use the `sentence`s, or else the `segment`s.
- The server corrects single words of `align` with what it heard itself when they differ by 0.25 s or more.
- Language: a list of `{language, languageName, probability}`. The highest counts, from 0.6 on.
- Failure is an exit code other than 0. The last 12 lines of the error output are shown to the owner, and
  `sync_report.rs:130` looks in them for `language identifier`, `timed out` and the like. Exit 0 without a file counts as a
  crash, and so do signals and the codes 134, 137 and 139. An answer without sentences ends as "no usable sentence fragments".
- One call may take two hours. A sync that is stopped kills the program; the server removes its scratch folder.

## Alignment
echogarden reads the text aloud with eSpeak and compares the two sounds. `align` listens instead:
1. The recogniser hears the words, each to the nearest 80 ms and about 70 ms late.
2. `match.blood` lays them beside the text, both taken apart into spoken words ("1887" is three).
3. `fine.blood` spells the words in rough sounds, learns from this one recording what each sound is like, and lays them along it
   to the hundredth of a second. Text that was not heard goes in as a guess where there is room, and the sound decides.
4. What is still missing gets the silence between its neighbours, at a normal reading speed. Where there is none it gets no
   time, and the server leaves it out.

English is heard by Parakeet, other languages by Whisper `base` or else `tiny`. If less than half of the text is
recognised there, all of it is laid along the stretches in which someone speaks, with step 3 alone. Below a quarter
the text is taken for the wrong one and the timeline is empty. Without a Whisper model another language is refused. Without `--language` the text is looked at first and then the sound.

How far words begin from the known times, on fourteen recordings (4526 words; four flite voices, with noise, echo, haste, unread
and foreign passages): median 8 ms, worst 475 ms, none off by more than 0.5 s. echogarden: 20 ms, 9.6 s, 71 words.

When nothing of the text is heard the timeline is empty. echogarden spreads the text over the silence instead.
Sentences are cut as echogarden cuts them but for two things: a quote that opens a sentence belongs to it, and "St.", "No. 7" and
the like do not end one.

## Whisper
echogarden 3.4.0 runs Whisper with whisper.cpp and its GGML files, not with ONNX. Those files are read where echogarden put them
(`~/.local/share/echogarden/packages`), or from the models folder as `ggml-<id>.bin`; nothing is written there. Kept as they are,
because the text depends on them: rounding to 16-bit floats before each product, the seed of the random choice, and that the
decoder's places skip one after the prompt. echogarden asks for "high" accuracy of times, but too late: whisper.cpp has already
been told to use the few heads OpenAI chose. So this uses those.

Different on purpose: a part that ends with a time below one second goes on by a second, where the reference can stand still for
ever, and weights that give no number are refused.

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

Measured in turns with echogarden on the same recordings (`bench.py`, medians, a busy laptop):

| | this | echogarden |
|---|---|---|
| `align`, 238 s of speech | 4.5 s, 21 s of processor, 210 MB | 3.3 s, 4 s of processor, 394 MB |
| `align`, 73 s | 1.5 s, 7 s, 184 MB | 1.6 s, 2 s, 277 MB |
| language, 30 s | 0.3 s, 1.3 s, 131 MB | 1.5 s, 4.3 s, 350 MB |
| Whisper `tiny.en`, 73 s | 2.3 s, 9 s, 163 MB | 6.7 s, 23 s, 553 MB |
| Whisper `base.en`, 73 s | 5.0 s, 20 s, 282 MB | 14.5 s, 51 s, 681 MB |

`align` costs more processor time because it hears the recording; nine tenths of it is that. The server has often heard the same
stretch just before, but has no way to hand the words over.

## Tests
`blood test --release`, then with the scripts in `tools/`:
- `make_audio.sh DIR` makes the recordings (synthetic speech, noise, silence, very short files).
- `compare.py RECOGNIZER DIR MODELS` puts them through both programs and tries what can go wrong.
- `known_times.c`, `make_known.py` and `score.py`: recordings in which the time of every word is known, because the synthesiser
  says so, and how far an aligner is from it.
- `bench.py`: time and memory beside echogarden, in turns.
- `verify_align.py`: the form of the answers, and everything that can be wrong with sound, text and arguments.
- `compare_whisper.py`: Whisper and the language beside echogarden's own answers (`ref_echogarden.sh`), word by word.
- `verify_server.py SERVER ADDON_FOLDER [PACKAGES]`: a book synced by a real server, Blood or Rust, with an installed add-on.
- `verify_whisper.py`: damaged models, sound without speech, being stopped.
- `whisper_tap.mjs` and `judge whisper`: scores and attention, number by number, beside whisper.cpp's.
- `damage_encoder.py` changes the encoder file's description.
- `ort_tap.c` and `judge` compare every graph number by number; `tap_model.py` adds inner numbers to what a model answers.

## Not here
The graphics card and downloading models. The 0.6B model has never been run: nothing in the code is
tied to the small model's sizes, but only a test can show that it works.
