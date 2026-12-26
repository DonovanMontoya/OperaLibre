# Trade-offs, weak spots and gaps in the read-along add-on

"The reference" is `recognize.mjs` in `addons/readalong-sync` with sherpa-onnx. Releases still build that
add-on. `tools/package_addon.py` builds this one, without Node, and both servers install it.

## Measured on 2026-12-23

All sound was made by speech programs, with noise, echo, silence, very short clips and several file formats. The two
programs took turns on a busy machine.

| | This program | The reference |
|---|---|---|
| Words heard in 30 s pieces | 2,410 | the same 2,410; two times differ |
| Words in 15 s pieces, one thread | 2,409 | 2,408 of them the same |
| Times faster than the recording, 4 threads | 60 to 71 | 26 to 37 |
| Times faster, 1 thread | 18 to 21 | 14 to 18 |
| Memory for a recording of 222 s, 4 threads | 212 MB, since 2026-12-25 365 MB | 490 MB |
| `check`: loading and one second of silence | 0.09 to 0.15 s | 2.1 to 3.3 s |
| Size | 4.6 MB, of which 1.9 MB are English words | 33 MB of packages |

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
text and then places each word on the sound. Start of each word against known times, 14 English recordings with 4,526 words
(this program 2026-12-25):

| | This program | echogarden |
|---|---|---|
| Error in the middle of the list | 6 ms | 20 ms |
| Worst error | 0.47 s | 9.6 s |
| Words off by more than 0.5 s | 0 | 71 |

66 of the 71 are in two recordings where speech is missing from the text, or text is not read. The limits in this program
were chosen on the same recordings, so other ones may do a little worse. On 1,586 words of a person, timed by hand and kept
apart until the end, the middle error is 9 ms, 10 words are off by more than 0.1 s and one by more than 0.5 s.
Other languages, 59 volunteers of LibriVox reading German, Spanish, French, Polish and Portuguese, 24,795 words (README.md says how they were timed):

| | This program, with Whisper `base` | echogarden |
|---|---|---|
| Error in the middle of the list | 20 ms | 30 ms |
| Words off by more than 0.1 s | 6.8% | 14.7% |
| Words off by more than 1 s | 0.4% | 0.6% |
| Three minutes of sound | 10 to 12 s, 0.3 GB | 3 to 5 s, 0.4 GB |

150 random cases (2026-12-25): pieces of 3 to 90 s of those readings and of the English ones, with up to three things done to the sound or the text: noise, a
very quiet or clipped recording, silence, foreign speech, unread or missing text, everything twice, typing errors, emoji, other file formats. Of the words whose time is known this program
puts 10,039 of 10,406 within half a second, echogarden 7,917. It does clearly better in 59 cases and worse in 6. Neither crashed.

Those languages are still spelled from their letters. This program is the slower one there: it has to hear the words first, and echogarden does not.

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

- **More memory for speed.** Every thread hears a piece of its own: 540 MB with 8 threads instead of 228. Fewer threads need less
  (`BLOOD_THREADS`), and a machine with little memory gets fewer.
- **1.9 MB of English words inside the program**, so that there is no file that can be missing.
- **Lining up hears the recording again only when it has to.** `serve` leaves the words of its last six sounds in the server's scratch folder,
  with a hash for each tenth of a second. `align` takes them only when every tenth is the same, and otherwise listens itself. That
  works with the small model only. A 386 s chapter: 11.7 s instead of 19.8, with today's add-on 61 s, one run each.
- Silence, and a text far too long or too short for the speech, give an empty timeline. echogarden spreads the text over the sound. Another text of the right
  length is spread here too, except in English: it cannot be told from a language that Whisper hears badly.
- A sentence of which nothing was heard, and which nobody could have read in the time there is, gets no length, and the server leaves it out. echogarden gives it slivers.
- An opening quote belongs to its own sentence, and "St." or "No. 7" do not end one.

- **The text network adds exactly.** The reference clips some sums at 16 bits on processors without VNNI. A word's time
  differs now and then because of it.
- Tables of positions are kept between pieces: about 28 MB for about 6% less work.

## Where the reference is still better

- It runs on processors without AVX2, on ARM, on Macs and on Windows. This program needs Linux on x64 with AVX2.
- It can use a graphics card. Whisper `small` was never tried here.
- Hindi and Persian, which Whisper `base` hardly understands: there the sentences lie several seconds off, with echogarden mostly within two.

## Not tested well, or not at all

- **One person** is all the human speech whose words were timed by hand. Twenty LibriVox readers (6.7 hours, none of them learned from) were lined up too, but there only
  the places after a pause can be checked: 3,849 of them, 10 ms off in the middle, 50 ms at 95%, as before.
- The longest book that was synced had three chapters of half a minute.
- The larger model (0.6B) heard synthetic speech only: 4,532 of 4,722 known words, today's 4,528, with 701 MB of memory instead of
  1,045 for 20 s clips. No sync was led by it.
- One word's end time differs for a reason nobody has found, and the differences in 15 s pieces were not followed up.
- Damage inside a model file that leaves its size alone goes unnoticed, as in the reference. About 160 damaged files did
  not crash it.

## Models and the package

| | This add-on | Today's |
|---|---|---|
| Package | 135 MB | about 370 MB |
| Installed | 219 MB | 825 MB |

- Every model is pinned by size and SHA-256, Whisper too, by the hashes whisper.cpp's authors publish. Today's add-on fetches Whisper
  without checking it. `verify_fetch.py` tries about 70 things with made-up servers.
- The small model and Whisper `tiny` were also fetched from the real addresses (2026-12-23). That showed what the made-up
  server had not: the real archive names its files differently, and nothing came out of it. Of the 0.6B model only the
  published hashes were compared.
- It needs glibc 2.34 or newer (Debian 12, Ubuntu 22.04), and `tar` and `bzip2` to fetch the small model. The package has it already.

## Not ported

The graphics card. Our own code ran the encoder's products on a GTX 1060 with right sums (`tools/gpu_trial`), but 73 s of speech with
the 0.6B model would take about 3.5 s instead of 4.8 by estimate, and the small model takes 1.2 s on the processor. Today's add-on
gains more with its own libraries: 168 s instead of 280 to 290 for 86 minutes, measured once before.
