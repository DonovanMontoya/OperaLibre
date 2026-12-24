# Trade-offs, weak spots and gaps in the read-along add-on

"The reference" is `recognize.mjs` in `addons/readalong-sync` with sherpa-onnx. The add-on is still built and shipped
as before; this one has to be put in its place by hand.

## Measured on 2026-12-23

All sound was made by speech programs, with noise, echo, silence, very short clips and several file formats. The two
programs took turns on a busy machine.

| | This program | The reference |
|---|---|---|
| Words heard in 30 s pieces | 2,410 | the same 2,410; two times differ |
| Words in 15 s pieces, one thread | 2,409 | 2,408 of them the same |
| Times faster than the recording, 4 threads | 60 to 71 | 26 to 37 |
| Times faster, 1 thread | 18 to 21 | 14 to 18 |
| Memory for a recording of 222 s | 212 MB | 490 MB |
| `check`: loading and one second of silence | 0.09 to 0.15 s | 2.1 to 3.3 s |
| Size | 0.94 MB | 33 MB of packages |

## A person reading

The demo's excerpt from Alice, read for LibriVox (127 s, 460 words; 2026-12-23, one run each on a busy machine):

| | This add-on | Today's add-on |
|---|---|---|
| Recognised words | 457, the same ones at the same times | 457 |
| Recognising, time and memory | 3.2 s, 190 MB | 7.7 s, 458 MB |
| Lining up, time and memory | 3.7 s, 191 MB | **2.9 s**, 330 MB |
| Nearest word to each of 38 places where the voice sets in after a pause: middle, 90% | 10 ms, 30 ms | 12 ms, 80 ms |

Where the voice sets in was measured from the loudness. Between pauses there is nothing to measure against; there the two differ
by 30 ms in the middle and by 0.5 s at most.

## A whole book on a real server

`tools/verify_server.py` makes a book of three chapters with known times, installs an add-on and lets a server sync it
(2026-12-23, 93 s of sound, one run each on a busy machine):

| | Blood server, this add-on | Rust server, today's add-on |
|---|---|---|
| Sentences found | 19 of 19 | 19 of 19 |
| Error in the middle of the list | 200 ms | 300 ms |
| Worst error | 300 ms | 840 ms |
| Time | 8.8 s | 50 s |

A part of the error is the silence with which the voice begins each sentence. The Rust server works with this add-on as it is:
the same places, 7.4 s.

## Lining up a text with its sound

echogarden compares the recording with a voice it makes itself (eSpeak). This program hears the words, matches them with the
text and then places each word on the sound. Start of each word against known times, 14 English recordings with 4,526 words:

| | This program | echogarden |
|---|---|---|
| Error in the middle of the list | 8 ms | 20 ms |
| Worst error | 0.48 s | 9.6 s |
| Words off by more than 0.5 s | 0 | 71 |

66 of the 71 are in two recordings where speech is missing from the text, or text is not read. The limits in this program
were chosen on the same recordings, so other ones may do a little worse. In six recordings in other languages (414 words)
the middle error is 20 ms, the worst 0.76 s, and 3 words are off by more than 0.5 s.

## Whisper and the language

| Medians of two rounds, taking turns | This program | echogarden |
|---|---|---|
| Lining up 238 s | **4.5 s**, 210 MB | 3.3 s, 394 MB |
| Lining up 73 s | 1.5 s, 184 MB | 1.6 s, 277 MB |
| Telling the language of 30 s | 0.3 s, 131 MB | 1.5 s, 350 MB |
| Whisper `tiny.en`, 73 s | 2.3 s, 163 MB | 6.7 s, 553 MB |
| Whisper `base.en`, 73 s | 5.0 s, 282 MB | 14.5 s, 681 MB |

The language was the same in all 7 recordings. `tiny` and `tiny.en` heard the same words. `base` and `base.en` differ where they
are unsure, at worst 43 of 66 words the same in French; over 18 runs both find 3,187 of 4,008 known words.

## Trade-offs made on purpose

- **Lining up hears the recording again,** though the server has often just done so. That costs 3 to 5 times the processor
  time and makes long pieces slower than with echogarden. The server could hand over the words it has.
- A text that nobody reads, and silence, give an empty timeline. echogarden spreads the text over the sound.
- An opening quote belongs to its own sentence, and "St." or "No. 7" do not end one.

- **The text network adds exactly.** The reference clips some sums at 16 bits on processors without VNNI. A word's time
  differs now and then because of it.
- Tables of positions are kept between pieces: about 28 MB for about 6% less work.

## Where the reference is still better

- It runs on processors without AVX2, on ARM, on Macs and on Windows. This program needs Linux on x64 with AVX2.
- It can use a graphics card, and it downloads its models. Whisper `small` was never tried here.

## Not tested well, or not at all

- **Two minutes of one reader** are all the human speech it has heard, and the longest book that was synced had three chapters of half a minute.
- The larger model (0.6B) has never run. `plan` offers it when its files are there, as the reference does, with a limit for
  speed that was set for the reference.
- One word's end time differs for a reason nobody has found, and the differences in 15 s pieces were not followed up.
- Damage inside a model file that leaves its size alone goes unnoticed, as in the reference. About 160 damaged files did
  not crash it.

## Not ported

Downloading models (they are used when they are there), and the graphics card. The add-on's package is still made with Node in
it; `ADDON.json` here shows one without.
