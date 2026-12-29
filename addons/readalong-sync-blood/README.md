# The read-along add-on in Blood

One program in the place of Node, `recognize.mjs`, sherpa-onnx, ONNX Runtime, echogarden and whisper.cpp, on the processor or, where that is sooner, on a graphics card:
- the recogniser's commands (`plan`, `serve`, `transcribe --model=`, `fetch`, `probe`, `check`) with the same replies and files;
- echogarden's `align`, `detect-speech-language` and `transcribe --engine=whisper`, as far as the servers use them.

`ADDON.json` shows how the add-on is described when this is all of it: `cli` and `recognizer` are both this program, and the
servers need no change. `addon-shim.mjs` is for an add-on that keeps Node: shipped as `recognize.mjs`, it becomes this program.
Not on Windows, where no program can take the place of another.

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
| `vector.blood` | rounding, normalising, softmax and the curved functions |
| `words.blood`, `wave.blood` | cutting, words, timeline JSON; WAV and resampling |
| `script.blood`, `language.blood` | the text: words, sentences, numbers as they are read, its language |
| `match.blood`, `fine.blood`, `align.blood` | alignment |
| `english.blood` | how 121,735 English words are spoken, and what the sounds of English are usually like (generated) |
| `sparse.blood` | alignment that hears only a little of the sound: [SPARSE.md](SPARSE.md) |
| `models.blood`, `plan.blood`, `main.blood` | finding models, choosing them, the commands |
| `fetch.blood` | fetching models |
| `lately.blood` | the words `serve` leaves for `align` |
| `card*`, `whisper_card.blood`, `encoder_card.blood` | the graphics card, see below |

## What the servers ask of the add-on
The server runs these command lines (`apps/server/src/sync/{aligner,runtime,planning}.rs`, `chapter_notes.rs`), and so does the
Blood server of pull request 715, "both servers" below. `CLI` is `cli` of `ADDON.json` followed by its `cliArgs`. Every call
has `--overwrite`. The folder of the add-on's ffmpeg comes first on PATH.

| Call | Then read |
|---|---|
| `CLI align AUDIO TEXT.txt OUT.json [--language=xx] --overwrite` | `OUT.json` |
| `CLI sparse TRACK TEXT.txt OUT.json --from=S --to=S --or-say-why --overwrite` | `OUT.json` |
| `CLI detect-speech-language AUDIO OUT.json --overwrite` | `OUT.json` |
| `CLI transcribe AUDIO OUT.json --engine=whisper --whisper.model=M [--language=xx] --overwrite` | `OUT.json` |
| `cli recognize.mjs plan OUT.json [--language=xx] [--gpu] --overwrite` | `OUT.json` |
| `cli recognize.mjs serve --model=M [--idle=30]` | a reply line for each request line |

- AUDIO is 16 kHz mono 16-bit WAV cut by ffmpeg: up to 360 s for `align` and recognition, 30 s for the language.
- `sparse` is asked first, for whole chapters or files, when the owner has turned quick alignment on. That setting is only there when
  `ADDON.json` has `"quickAlignment": true`. TRACK is the audiobook's own file. An answer that is not to be trusted is
  `{"timeline":[],"refused":"fit"}` (or `much`, `ends`, `nothing`, `memory`) with exit code 0, and the server then uses `align`. Only the Rust
  server asks for it so far.
- `xx` is two letters, from the book. It is left out when the book does not say. `M` is `tiny.en` and, for a second try and
  for chapter notes, `base.en`; for other languages than English `tiny` and `base`. When a chapter is tried with a larger
  model it is `small.en` or `small`. English books use Parakeet (`serve`)
  first where `plan` offers it, with `base.en` for the second try.
- Timelines (`apps/server/crates/alignment/src/timeline.rs`): a list, or an object with a `timeline`, of `{type, text, startTime, endTime,
  startOffsetUtf16?, endOffsetUtf16?, timeline?}`. Other fields are ignored. From `align` it uses the entries of type
  `sentence`: text, times, and the first place inside it, which decides the chapter of the EPUB. From their `word`s it uses text
  and times. Each word's text must be found in the sentence's, in order. A sentence or word that does not end after it
  starts is dropped. From `transcribe` it uses every `word`; chapter notes use the `sentence`s, or else the `segment`s.
- The server corrects single words of `align` with what it heard itself when they differ by 0.25 s or more.
- Language: a list of `{language, languageName, probability}`. The highest counts, from 0.6 on.
- Failure is an exit code other than 0. The last 12 lines of the error output are shown to the owner, and
  `sync_report.rs` looks in them for `language identifier`, `timed out` and the like. Exit 0 without a file counts as a
  crash, and so do signals and the codes 134, 137 and 139. An answer without sentences ends as "no usable sentence fragments".
- One call may take two hours. A sync that is stopped kills the program; the server removes its scratch folder.

## Alignment
echogarden reads the text aloud with eSpeak and compares the two sounds. `align` listens instead:
1. The recogniser hears the words, each to the nearest 80 ms and about 70 ms late.
2. `match.blood` lays them beside the text, both taken apart into spoken words ("1887" is three). How a number is said in other
   languages than English is not known here: there "2" stays "2", and what was heard in its place ("deux") is taken for it. A word or two that match only by
   chance are let go: those that leave the text beside them no time to be read, when without them it fits. Whisper now and then
   hears nothing for ten seconds or more, or writes the same words over and over at one moment, and goes on with an "and" that is
   not the next one in the text.
3. `fine.blood` spells the words in sounds, learns from this one recording what each sound is like, and lays them along it
   to the hundredth of a second. Text that was not heard goes in as a guess where there is room, and the sound decides. Text that
   takes as long to read as there is time was read, also when something else was heard for it.
   English words are spelled as the CMU Pronouncing Dictionary says; what is not in it, and other languages, roughly from the letters.
   For English it is also known beforehand what each sound is usually like, so a short or rare one need not be learned from nothing.
4. What is still missing gets the silence between its neighbours, at a normal reading speed. Where there is none it gets no
   time, and the server leaves it out.

English is heard by Parakeet, other languages by Whisper `base` or else `tiny`. If less than half of the text is
recognised there, and less than half of what is recognised is in the text, the phrases that were understood stay where they were heard and all
other text is laid along the stretches between them in which someone speaks, with step 3 alone. So a language Whisper knows badly, such as Hindi,
still gets its times, only less exact ones. A text that no one could read in that time gives an empty timeline. Without a Whisper model another language is refused. Without `--language` the text is looked at first and then the sound.

How far words begin from their known times (2026-12-25). "Before" is this program with rough spelling only:

| | words | middle | 95% | more than 0.1 s off |
|---|---|---|---|---|
| a person, timed by hand, never used for choosing anything | 1,586 | **9 ms**, before 16 | **45 ms**, before 101 | **10**, before 81 |
| the same person, used for choosing the settings | 1,664 | 9 ms, before 16 | 42 ms, before 107 | 10, before 95 |
| fourteen made recordings: noise, echo, haste, unread and foreign passages | 4,526 | 6 ms, before 8 | 26 ms, before 51 | 8, before 47 |

In all the English ones together two words are more than 0.5 s off. echogarden on the fourteen: 20 ms in the middle, 71 words more than 0.5 s off.
`tools/make_english.py` makes `english.blood` out of the dictionary and of recordings, and `tools/english_readers.txt` names the 36
LibriVox chapters it learned from. `align --sums=FILE` is what it asks of the program.

Other languages, heard by Whisper `base`: readings of three minutes by 59 volunteers of LibriVox (Multilingual LibriSpeech), 24,795 words in German,
Spanish, French, Polish and Portuguese. The Montreal Forced Aligner gave the times. It was not believed where Whisper and Parakeet, each by
itself, both heard the words elsewhere (less than 1% of them), mostly where a reader says something that is not in the text:

| | middle | 95% | more than 0.1 s off | more than 1 s off |
|---|---|---|---|---|
| this program | **20 ms** | **130 ms** | **6.8%** | **0.4%** |
| this program before it let chance matches go | 20 ms | 230 ms | 9.6% | 2.2% |
| echogarden | 30 ms | 290 ms | 14.7% | 0.6% |
| 15 of the readers, never used for choosing anything: this program, before, echogarden | 20, 20, 30 ms | 143, 220, 300 ms | 8.1, 10.1, 14.3% | 0.3, 1.7, 0.5% |

For 16 readers of Dutch and Italian that aligner is itself wrong too often to count by it (6 to 10%). Where two of echogarden, this program with Whisper
and this program with Parakeet agree on a word, this program with Whisper is the odd one out for 0.3% of them or less, echogarden for 1.6 to 4%.

`parakeet-tdt-0.6b-v3`, which hears 25 languages, was tried in Whisper's place on the same readings. It is a little better in German and Spanish, and
no better on the whole: it takes some French for English or hears nothing for half a minute. It is 670 MB instead of 148 and needs 1.5 GB of memory instead of 0.3.

32 languages, one clip of about 80 s each, seven sentences or so by as many people (FLEURS, 2026-12-25). Only the beginning and end of each sentence
are known. A word is right when it lies within its own sentence:

| | this program | echogarden |
|---|---|---|
| all words | **94%** | 88% |
| sentences whose beginning and end are within 2 s, of 252 | **178** | 159 |
| clearly ahead | English, Korean, Hebrew, Croatian, Japanese, Thai, Ukrainian | Hindi (74 and 92%), Persian (75 and 88%), Vietnamese (93 and 99%) |

In the other 22 the two are within five of a hundred words of each other. Scripts without spaces are matched sign by sign. Whisper is kept to the script of the text, because of
itself it writes Hindi in Latin or Arabic letters.

When nothing is said the timeline is empty. echogarden spreads the text over the silence instead.
Sentences are cut as echogarden cuts them but for two things: a quote that opens a sentence belongs to it, and "St.", "No. 7" and
the like do not end one.

## What was just heard
A server has a window recognised by `serve` and then calls `align` with the same window, or with the part of it that ends in a pause.
Hearing it again was nine tenths of the work. So `serve` leaves the words of its last six sounds beside the sound file, as
`.heard-*`, 10 to 60 KB each, with a hash of every tenth of a second. `align` looks for its own samples there, at any offset. It takes the words
only when every whole tenth is the same; anything else is heard as before. For the same sound the answer is the same to the byte.

- Files are only left where the answer goes to the folder the sound is in, as servers do it. They go when `serve` ends, or with
  the server's scratch folder when it was killed.
- They are only looked for under the same condition. A server gives a whole track from the library itself and has the answer elsewhere, and
  files with these names there are not ours. No more than 8 MB of them are read.
- Only the small model's words are kept, because those are the ones `align` would hear.
- A sound that was cut at another place by a resampler has other samples and is heard again.

## Fetching models
`fetch ID FOLDER` puts a model into `FOLDER/ID`. `plan`, `serve` and `transcribe --model=` fetch into the cache what they miss, when today's
add-on does. Addresses, sizes and SHA-256 are the ones in `recognize.mjs`, in `models.blood`.

- HTTPS only, also after a redirect, with the system's certificates. A request holds the host, `User-Agent: blood` and the place to go on from.
- A file grows as `NAME.part` and gets its name when its SHA-256 is right. A broken line is taken up again up to four times in a row, and
  by the next call. A part stays when the network failed, and goes when its bytes are wrong or the disk is full.
- The folder is locked while one process fetches. Others wait and then find the files there.
- The small model comes as an archive, pinned like the files in it, so only the right one is ever unpacked. `tar` and `bzip2` do that. An installed add-on has the files.
- Whisper comes from whisper.cpp's own authors (`huggingface.co/ggerganov/whisper.cpp`, one fixed revision, MIT), when a server first asks for a size.
  Sizes and SHA-256 are those that page publishes. echogarden fetches archives of the same files without checking them.
- `parakeet-tdt-0.6b-v2-gpu` is refused. It is today's add-on's copy of the larger model for NVIDIA's own library, and here the card runs the usual files.

## The package
`tools/package_addon.py` makes it, without Node: the program, ffmpeg with its licence, the small model, notices, `ADDON.json`. It fails when the packaged
program cannot start or cannot hear. The same files give the same archive, byte for byte. The program needs glibc 2.34 (Debian 12, Ubuntu 22.04), Windows 10 or macOS 15, and nothing
that has to be installed first.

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
- Pieces of 30 s are heard side by side, a thread for each. Sharing out every step of one piece cost a seventh of the time in waiting.
  So more threads need more memory, about 50 MB each.
- `plan.blood` takes half the processor's threads, but at least 4 where there are 5 and at most 8, and no more than there are GiB of memory.
  The number has to be in the environment before a Blood program starts, so it starts itself once more with it.
- Weights stay in the mapped file and are unpacked one matrix at a time into a buffer all threads share.
- LLVM 19 takes `sum + madd(a, b)` apart and loses the one instruction for it. The small arrays in `six` and `line`
  prevent that. After any change there: `objdump -d` must show 12 `vpmaddwd` in `six` and no `vpmovsxwd`.
- ARM multiplies bytes in fours instead (`fours.blood`). There every sum of `six_fours` needs a name of its own: with small
  arrays its loop has 73 instructions, with names 41, 24 of them `udot`.
- In a hot loop, cut out what one round reads and index into that. A check on every load made the program half as fast.
- `blood check` accepts code that the build refuses (a struct holding a slice, kept in a `Vec`): build before trusting it.

238 s of speech, `align` with nothing heard before, in turns on a busy Ryzen 9 5900X (2026-12-25): 3.8 s in the middle of five runs, best 2.0, with
540 MB. Before the pieces went side by side, with all of the processor's threads: 6.8 s, best 3.0, 228 MB. With 4 threads each: 2.2 s against 2.7 at best. The words are the same to the byte.

Older numbers, in turns with echogarden on the same recordings (`bench.py`, medians, a busy laptop, 2026-12-23):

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
Used where there is one, without a setting, for the encoder of the English models and for all of Whisper but its picture of the sound. It goes
through Vulkan 1.0, which the drivers of NVIDIA, AMD and Intel bring on Windows and Linux: nothing is installed or fetched, and a system
without it only finds no library. Macs have no Vulkan, so there the processor does everything.

**Whether it is used is tried, not assumed.** The first time a model could need the card, the program starts itself once more (`probe MODEL --provider=card`) and
lets both hear the same thirty seconds. The card is taken only when its answers are as good and the whole sound is done sooner with it,
getting ready included. That goes into `card-MODEL.json` in the cache of models and holds for that card and that driver. A failed or slower card is
tried again after a day. One that is missing, or whose driver never answered, is looked for after an hour. Sounds below 20 s stay on the processor.

On Linux whoever runs the server needs access to `/dev/dri/renderD*` for cards from AMD and Intel, on most systems by being in the group
`render`: `sudo usermod -aG render USER`, and a new login. `plan --gpu` says so when a card is refused.

What can go wrong with a driver, and what then happens (`tools/fake_vulkan.c` does each of these on purpose):
- It crashes or hangs when it is opened: that was the other program. It gets 15 s to say it is there and 90 s in all.
- It waits for the desktop: NVIDIA's asks it first when `DISPLAY` names one, and on a laptop whose desktop did not answer it never came back. Nothing is
  shown here, so the program takes `DISPLAY` and `WAYLAND_DISPLAY` out of its environment before it opens Vulkan.
- It runs out of memory, loses the device, or answers with what is no number, in the middle of a sound: the processor hears the pieces that were lost and
  all after them, and the card is left alone for a day.
- It takes the program down later: every sound is noted before the card hears it and crossed off when it ends, also in `serve`. After two without an end the trial is done
  again, as the driver may have been updated since, or somebody only stopped listening. After five the card is left alone for a day.

| File | What it does |
|---|---|
| `card/*.comp`, `card/*.glsl` | the programs for the card |
| `card_programs.c` | the same, translated by `tools/card_programs.py` with `glslangValidator`; `--check` says whether they still belong together |
| `card.c` | Vulkan, opened at run time, because Blood cannot call a function it found with `dlopen` |
| `card.blood` | the steps of a model, as the programs above |
| `whisper_card.blood`, `encoder_card.blood` | Whisper and the English encoder out of these steps |
| `card_use.blood` | the trial, and when the card is used |

`OPERALIBRE_RECOGNIZER_CARD=off` keeps it to the processor. For tests, `software` takes Mesa's Vulkan for processors and `on` a card without a trial.

The card's words are not the processor's to the bit. The processor rounds the English encoder's numbers to 8 bits at every step because it is faster so. The card
has no need to, and keeps 16-bit floats. That moves its answers by a tenth of their spread, all of it the processor's rounding: with
eight times finer steps there it is a fiftieth. Weights and sums are half floats, and the programs round them themselves:
Vulkan leaves the direction to the driver, NVIDIA's cuts off, and Whisper heard other words because of it.

## Tests
`blood test --release`, then with the scripts in `tools/`:
- `make_audio.sh DIR` makes the recordings (synthetic speech, noise, silence, very short files).
- `compare.py RECOGNIZER DIR MODELS` puts them through both programs and tries what can go wrong.
- `known_times.c`, `make_known.py` and `score.py`: recordings in which the time of every word is known, because the synthesiser
  says so, and how far an aligner is from it.
- `make_hand.py`: the same out of Carnegie Mellon's recordings of a person, timed by hand (`dbs_kdt`). They are for research and private use only, so
  they are not here, and nothing the program holds may be learned from them.
- `make_foreign.py`: the same in six other languages, spoken by eSpeak NG.
- `bench.py`: time and memory beside echogarden, in turns.
- `verify_align.py`: the form of the answers, and everything that can be wrong with sound, text and arguments.
- `compare_whisper.py`: Whisper and the language beside echogarden's own answers (`ref_echogarden.sh`), word by word.
- `verify_server.py SERVER ADDON_FOLDER [PACKAGES]`: a book synced by a real server, Blood or Rust, with an installed add-on. `BOOK=` takes a real one,
  and `compare_maps.py` compares two of its maps, with Whisper as the judge where they are apart. `MADE=` keeps the book for a system whose ffmpeg cannot speak.
- `verify_elsewhere.py`: the program on another system beside its answers on Linux x64, and how it behaves for a server. CI runs it on all five.
- `verify_whisper.py`: damaged models, sound without speech, being stopped.
- `verify_card.py RECOGNIZER MODELS SPEECH.wav [layout] [answers] [faults] [lasting]`: the card's programs, its words beside the processor's, and drivers that misbehave
  (`fake_vulkan.c`). It needs Mesa's Vulkan for processors (`mesa-vulkan-drivers`) and no card.
- `card_programs.py [--check]` translates the programs for the card.
- `whisper_tap.mjs` and `judge whisper`: scores and attention, number by number, beside whisper.cpp's.
- `verify_fetch.py`: fetching from a made-up github.com and huggingface.co, and everything a server, a disk or a signal can do to it.
- `verify_package.py`: a Blood or Rust server installs the package from a made-up release.
- `verify_lately.py`: `align` after `serve`: when it may take the words, and whether they are as good.
- `damage_encoder.py` changes the encoder file's description.
- `ort_tap.c` and `judge` compare every graph number by number; `tap_model.py` adds inner numbers to what a model answers.
