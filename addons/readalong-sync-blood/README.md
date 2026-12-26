# The read-along add-on in Blood

One program in the place of Node, `recognize.mjs`, sherpa-onnx, ONNX Runtime, echogarden and whisper.cpp, on the processor or, for the larger English model, an NVIDIA graphics card:
- the recogniser's commands (`plan`, `serve`, `transcribe --model=`, `fetch`, `probe`, `check`) with the same replies and files;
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
| `fours.blood` | the 8-bit product for ARM, which has an instruction for bytes |
| `card.blood`, `card_code.blood` | the encoder on a graphics card: the driver's functions, and the programs for the card |
| `vector.blood` | rounding, normalising, softmax and the curved functions |
| `words.blood`, `wave.blood` | cutting, words, timeline JSON; WAV and resampling |
| `script.blood`, `language.blood` | the text: words, sentences, numbers as they are read, its language |
| `match.blood`, `fine.blood`, `align.blood` | alignment |
| `models.blood`, `plan.blood`, `main.blood` | finding models, choosing them, the commands |
| `fetch.blood` | fetching models |
| `lately.blood` | the words `serve` leaves for `align` |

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

## What was just heard
A server has a window recognised by `serve` and then calls `align` with the same window, or with the part of it that ends in a pause.
Hearing it again was nine tenths of the work. So `serve` leaves the words of its last six sounds beside the sound file, as
`.heard-*`, 10 to 60 KB each, with a hash of every tenth of a second. `align` looks for its own samples there, at any offset. It takes the words
only when every whole tenth is the same; anything else is heard as before. For the same sound the answer is the same to the byte.

- Files are only left where the answer goes to the folder the sound is in, as servers do it. They go when `serve` ends, or with
  the server's scratch folder when it was killed.
- The larger model's words are kept too. They come 45 ms later than the small one's, which is taken off, and place a text as well (worst 348 ms, none off by more than 0.5 s).
- A sound that was cut at another place by a resampler has other samples and is heard again.

## Fetching models
`fetch ID FOLDER` puts a model into `FOLDER/ID`. `plan`, `serve` and `transcribe --model=` fetch into the cache what they miss, when today's
add-on does. Addresses, sizes and SHA-256 are the ones in `recognize.mjs`, in `models.blood`.

- HTTPS only, also after a redirect, with the system's certificates. A request holds the host, `User-Agent: blood` and the place to go on from.
- A file grows as `NAME.part` and gets its name when its SHA-256 is right. A broken line is taken up again up to four times in a row, and
  by the next call. A part stays when the network failed, and goes when its bytes are wrong or the disk is full.
- The folder is locked while one process fetches. Others wait and then find the files there.
- The small model comes as an archive. Only the files in it are pinned, `tar` and `bzip2` take them out, and it starts anew each time. An installed add-on has them.
- Whisper comes from whisper.cpp's own authors (`huggingface.co/ggerganov/whisper.cpp`, one fixed revision, MIT), when a server first asks for a size.
  Sizes and SHA-256 are those that page publishes. echogarden fetches archives of the same files without checking them.
- `parakeet-tdt-0.6b-v2-gpu`, the name servers know the model for graphics cards by, is the larger model's own files here (661 MB). Today's add-on fetches 2.5 GB
  for it and 394 MB of programs, and needs CUDA 12 and cuDNN 9 installed.

## The package
`tools/package_addon.py` makes it, without Node: the program, ffmpeg with its licence, the small model, notices, `ADDON.json`. It fails when the packaged
program cannot start or cannot hear. The same files give the same archive, byte for byte. The program needs glibc 2.34 (Debian 12, Ubuntu 22.04).

For Linux and Windows the package holds two builds: `recognizer`, made with `BLOOD_CPU=generic`, runs everywhere and starts `recognizer-quick`
beside it where the processor has AVX2 or, on ARM, the dot product of bytes. Every Mac has them and needs that one only. Everything but
`recognizer-quick` for Linux on x64 is translated there (`blood build recognizer --release --emit ir --target ...`) and linked on the system itself by
`script/ci/link_blood.py FOLDER OUT --two-steps`. Without that option the build for older PCs works, but needs longer than the speech lasts.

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

Without AVX2 there is no instruction that multiplies and adds in one step, and asking C's library for it, number by number, took
three times as long, on a truly old processor surely more. `script/ci/link_blood.py` lets that build take two steps, so it rounds in its own way. Of
4,765 words 18 are others and 374 have another time, and it hears as many of the 4,632 known ones rightly (4,419).

## Speed
- Weights stay in the mapped file and are unpacked one matrix at a time into a buffer all threads share.
- LLVM 19 takes `sum + madd(a, b)` apart and loses the one instruction for it. The small arrays in `six` and `line`
  prevent that. After any change there: `objdump -d` must show 12 `vpmaddwd` in `six` and no `vpmovsxwd`.
- ARM multiplies bytes in fours instead (`fours.blood`). There every sum of `six_fours` needs a name of its own: with small
  arrays its loop has 73 instructions, with names 41, 24 of them `udot`.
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

These are for `align` on its own. After `serve` has heard the same sound, `align`
needs 0.08 s of processor time for 40 s of speech instead of 4 s. A chapter of 386 s synced by a server (2026-12-23, one run each):

| | time | processor, with making the test's book |
|---|---|---|
| Blood server, before | 19.8 s | 124 s |
| Blood server, now | 11.7 s | 76 s |
| Rust server, now | 9.7 s | |
| Rust server, today's add-on | 61.1 s | 213 s |

## The graphics card
`plan --gpu`, which a server asks for when the owner has turned the switch on, tries the card in a process of its own. If that works the larger model leads the book, on
the card. It needs Linux on x64 and NVIDIA's driver, nothing else: `libcuda.so.1` is looked for while the program runs, and its functions are called by their
addresses (`@indirect`). The same program starts where there is none. The programs for the card are text (PTX) that `card_code.blood` writes and the driver compiles, about a
second the first time and nothing after that. They ask for a Maxwell card or newer (`sm_50`).

- **The same model file.** Weights stay 8 bits on the card and become floats as they are read. What goes through them is not rounded to 8 bits as on the
  processor, because floats are as fast there. So the words are not always the processor's: 9 of about 4,700 differ, and as many of the known ones are right.
  Against ONNX Runtime with that rounding taken out (`tools/unrounded.py`) the encoder's answer is 0.0002 % off.
- **The trial proves the answer, not only the speed.** One second of sound is heard by the card and by the processor. They differ by 6 to 25 % because of that
  rounding. More than half, and the card is refused.
- **A card that fails under way costs nothing but time.** The processor takes over with that piece and stays, the reason goes to the server's log, and the card's
  memory is given back. An answer with something in it that is no number counts as a failure.
- The card begins with the next piece while the processor writes down the last one. That made it a third faster.
- A thread's sums lie in the card's shared memory by input, then quarter, then thread. Any order in which threads want different rows of one bank at a time is
  half as fast (460 instead of 1,040 billion products a second).
- A product fills whole tiles of 64 rows and 128 columns. The rows and columns past the end are read, so they must be numbers, and must not be written: one
  layer after the other made them larger until they were none.

On a GTX 1060 (2026-12-25), both with the 0.6B model on the card, in turns:

| | this | today's add-on |
|---|---|---|
| 29 minutes of speech, 14 recordings, model already there | 17.1 s, 8.8 s of processor | 26.4 s, 32 s |
| Its first answer | 2.4 s | 5.6 s |
| Memory on the card | 1.0 GB | 4.4 GB |
| Memory of its own beside it | 60 MB | 700 MB |
| Known words heard, of 4,632 | 4,529 | 4,524 |
| A book of three hours, synced by a server | 5.0 min | 7.4 min |

## Tests
`blood test --release`, then with the scripts in `tools/`:
- `make_audio.sh DIR` makes the recordings (synthetic speech, noise, silence, very short files).
- `compare.py RECOGNIZER DIR MODELS` puts them through both programs and tries what can go wrong.
- `known_times.c`, `make_known.py` and `score.py`: recordings in which the time of every word is known, because the synthesiser
  says so, and how far an aligner is from it.
- `bench.py`: time and memory beside echogarden, in turns.
- `verify_align.py`: the form of the answers, and everything that can be wrong with sound, text and arguments.
- `compare_whisper.py`: Whisper and the language beside echogarden's own answers (`ref_echogarden.sh`), word by word.
- `verify_server.py SERVER ADDON_FOLDER [PACKAGES]`: a book synced by a real server, Blood or Rust, with an installed add-on. `BOOK=` takes a real one,
  and `compare_maps.py` compares two of its maps, with Whisper as the judge where they are apart.
- `verify_whisper.py`: damaged models, sound without speech, being stopped.
- `whisper_tap.mjs` and `judge whisper`: scores and attention, number by number, beside whisper.cpp's.
- `verify_fetch.py`: fetching from a made-up github.com and huggingface.co, and everything a server, a disk or a signal can do to it.
- `verify_package.py`: a Blood or Rust server installs the package from a made-up release.
- `verify_lately.py`: `align` after `serve`: when it may take the words, and whether they are as good.
- `damage_encoder.py` changes the encoder file's description.
- `verify_card.py`: the graphics card with a driver that fails at any of its functions, at any moment, or answers nonsense (`fake_card.c`); needs no card for that.
- `ort_tap.c` and `judge` compare every graph number by number; `tap_model.py` adds inner numbers to what a model answers, `unrounded.py` takes the 8-bit
  rounding out of it. `judge card MODEL_FOLDER SOUND.wav` puts the card beside the processor, `judge code FILE.ptx` writes the card's programs.
