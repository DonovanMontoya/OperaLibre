# Trade-offs, weak spots and gaps in the read-along add-on

"The reference" is `recognize.mjs` in `addons/readalong-sync` with sherpa-onnx. Stable releases still offer that
add-on; nightlies offer this one. `tools/package_addon.py` builds this one, without Node, and both servers install it.

## Measured on 2026-12-23

All sound was made by speech programs, with noise, echo, silence, very short clips and several file formats. The two
programs took turns on a busy machine.

| | This program | The reference |
|---|---|---|
| Words heard in 30 s pieces | 2,410 | the same 2,410; two times differ |
| Words in 15 s pieces, one thread | 2,409 | 2,408 of them the same |
| Times faster than the recording, 4 threads (222 s, four rounds in turns, 2026-12-25) | 54 | 26 to 30 |
| Processor time for that | 13 s | 30 to 35 s |
| The same with all 12 threads, as it was by mistake | 60 to 71 | |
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

## A small book on a real server

`tools/verify_server.py` makes a book of three chapters with known times, installs an add-on and lets a server sync it
(2026-12-25, 93 s of sound, two runs each):

| | Blood server, this add-on | Rust server, today's add-on |
|---|---|---|
| Sentences found | 19 of 19 | 19 of 19 |
| Error in the middle of the list | 200 ms | 225 ms |
| Worst error | 300 ms | 840 ms |
| Time | 3.4 and 3.6 s | 10.9 and 10.9 s |

A part of the error is the silence with which the voice begins each sentence. Until 2026-12-25 this table said 50 s for today's add-on. That was the
test's fault: it installed the add-on as a link, with which `recognize.mjs` does nothing, and the server used Whisper instead.

## A whole book read by people

*Alice in Wonderland* as several readers recorded it for LibriVox (12 chapters, 2 hours 59 minutes) with Project Gutenberg's EPUB, in one file with
chapters (`BOOK=` of `verify_server.py`, 2026-12-25, one run each, Whisper `base.en` there for second opinions):

| | Blood server, this add-on | Rust server, this add-on | Rust server, today's add-on |
|---|---|---|---|
| Time | 8 min 39 s | 8 min 34 s | 14 min 57 s |
| Sentences with a place | 1,775 | the same 1,775 | 1,778 |
| Memory of the add-on's largest process | 309 MB | 309 MB | 828 MB |

With this add-on both servers made the same map, to the last digit. 1,764 sentences are in it and in the one of today's add-on, 2 ms apart in the
middle and under 220 ms for 19 of 20. 64 are over a second apart. There `tools/compare_maps.py` let a third program hear the sound, echogarden's Whisper
`small.en`: **44 times it heard the sentence where this add-on puts it, 3 times where today's does,** and 17 times neither or nothing, mostly headings and
a song. Most of the 44 are at the beginning of a chapter, where the reader first tells about LibriVox: today's spreads the chapter's first
sentences over that. Without Whisper, as on a server that cannot fetch it, it is 41 to 0 of 56, in 6 min 31 s.

Both leave the first 48 seconds without places. A sync begins with the first sentence that is heard word for word, and this reader changes the
first three a little.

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
puts 10,034 of 10,406 within half a second, echogarden 7,917. It does clearly better in 59 cases and worse in 6. Neither crashed.

Those languages are still spelled from their letters. This program is the slower one there: it has to hear the words first, and echogarden does not.

## Whisper and the language

| Medians of two rounds, taking turns | This program | echogarden |
|---|---|---|
| Lining up 238 s | **4.5 s**, 210 MB | 3.3 s, 394 MB |
| Lining up 73 s | 1.5 s, 184 MB | 1.6 s, 277 MB |
| Telling the language of 30 s | 0.3 s, 131 MB | 1.5 s, 350 MB |
| Whisper `tiny.en`, 73 s | 2.3 s, 163 MB | 6.7 s, 553 MB |
| Whisper `base.en`, 73 s | 5.0 s, 282 MB | 14.5 s, 681 MB |
| Whisper `base.en`, five readers of 90 s, each | 4.4 to 5.3 s, 283 MB | 9.5 to 10.5 s, 692 MB |
| Whisper `small.en`, the same | 14.9 to 16.9 s, 779 MB | 27.4 to 29.8 s, 1,276 MB |

On those five readers `small.en` heard all of echogarden's 1,139 words, 1,113 of them within 20 ms, and in one recording the last 14 words too, which echogarden left
out. `base.en` heard 1,164 of 1,167 the same.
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

- With an NVIDIA card on Linux it runs the larger model at full precision. Here the card works with the same 8-bit weights as the processor.
- Hindi and Persian, which Whisper `base` hardly understands: there the sentences lie several seconds off, with echogarden mostly within two.

## Older PCs

Many small servers have no AVX2. Measured on 2026-12-25 in a virtual machine with four processors that says it has none, 291 s of speech, median of three:

| | This program | Today's |
|---|---|---|
| Neither AVX nor AVX2 (`Westmere`) | 14.1 s, 21 times as fast as speech | 25.0 s, 12 times |
| AVX only (`IvyBridge`) | 14.7 s, 20 times | 24.2 s, 12 times |

**The build for such processors had been unusable,** and the tests on a newer machine did not show it: those 291 s took more than 14 minutes. The
instruction that multiplies and adds in one step was missing, and C's library did it number by number. That library has the instruction for itself
where the processor does, so on this laptop the build merely looked slow. Test it on `qemu-system-x86_64 -cpu Westmere`, not only here.

## Other systems

Since 2026-12-25 it also runs on Windows, Macs and Linux on ARM; until then nobody had tried. `.github/workflows/blood-readalong.yml` fetches the
models there, lets it hear 23 recordings, line up four in English and one with Whisper, and compares every word with Linux on x64. Its times may be 0.08 s apart, and
in the one recording that ffmpeg has to make 16 kHz of, a word may differ.
What differs between the systems is in `recognizer/system.blood`. Then the Rust server of the same commit, with the add-on installed as a release would, syncs a small book there.

Windows cannot put another program in the place of a running one, so there two processes run: the one the server started, and the one with the right number of
threads. The first puts both in a job, so that the second ends too when the server ends the first.

Both add-ons in turns on GitHub's machines (`tools/race.py`, 683 s of speech, two rounds, starting anew for each recording, 2026-12-25), as many times
as fast as speech. Two numbers are the slowest and the fastest of several runs, each on another machine:

| | This program | Today's |
|---|---|---|
| Linux on x64 | 48 to 88 | 18 to 36 |
| Linux on ARM (Neoverse) | 59 to 68 | 24 to 25 |
| Windows on x64 | 42 to 45 | 14 |
| Mac with Apple silicon | 44 | 23 |
| Mac with Intel | 17 to 18 | 6 |

ARM managed only 12 until its products were written for the instruction it has for bytes. Processors without that, such as the Raspberry Pi 4's, still
work the old way, and nobody has measured one.

## Not tested well, or not at all

- **One person** is all the human speech whose words were timed by hand. Twenty LibriVox readers (6.7 hours, none of them learned from) were lined up too, but there only
  the places after a pause can be checked: 3,849 of them, 10 ms off in the middle, 50 ms at 95%, as before.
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

## The graphics card

Used through Vulkan since 2026-12-25, on Windows and Linux, when a trial on the machine has shown that it pays (README, "The graphics card"). Today's
add-on uses one on Linux only, from NVIDIA only, with CUDA 12 and cuDNN 9 installed by hand and about 2.5 GB more to fetch. This needs the driver alone.

Measured on 2026-12-26 on a laptop with a GTX 1060 Max-Q beside a Core i7-8750H, Linux. The whole program, start to end, the middle one of three rounds in turns:

| | Processor | Card | Words the same | Furthest apart |
|---|---|---|---|---|
| German, 86 s, Whisper `base` | 4.42 s | 1.73 s | 181 of 181 | 0.00 s |
| French, 83 s, Whisper `base` | 5.14 s | 1.87 s | 230 of 230 | 0.02 s |
| English, 86 s, the small model | 1.43 s | 0.68 s | 236 of 239 | 0.08 s |
| English, 86 s, the larger model | 7.46 s | 2.40 s | 241 of 241 | 0.08 s |
| English, an hour, the small model, two rounds | 58.1 s | 20.3 s | | |
| German, `align`, one run each, an earlier build | 4.21 s | 1.71 s, and 2.86 s with the trial the first time | | |

The three words that differ are `light` and `twice` without their commas, and `traveller` for `traveler`.

- The hour takes 621 MB at most with the card and 627 without. It was 771 before the card was given as many pieces at a time as there are threads, and grew with the
  length. The time is the same within 2 %.
- An RTX 2080 beside a Ryzen 3 3100, Windows, took 2.07 s in the place of 3.73 s for the German with the first version of the programs for the card. The products and the
  rounding were written anew after that. The new ones have not run on Windows.
- **No card from AMD or Intel has worked with it yet**, for want of a machine that lets us at one.
- The laptop's NVIDIA driver had been updated without a restart. The library that came with the update does not find the card then, and the processor does the work after
  0.5 s. The figures above are with the library that belongs to the driver that was running.
- A Mac's graphics are not used. That would need Metal, or a library that translates Vulkan for it.
- With a card the larger English model may lead where the processor alone would be too slow for it.
