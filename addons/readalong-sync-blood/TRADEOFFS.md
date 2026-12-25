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
| Times faster than the recording, 4 threads (222 s, four rounds in turns, 2026-12-25) | 54 | 26 to 30 |
| Processor time for that | 13 s | 30 to 35 s |
| The same with all 12 threads, as it was by mistake | 60 to 71 | |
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
| Whisper `base.en`, five readers of 90 s, each | 4.4 to 5.3 s, 283 MB | 9.5 to 10.5 s, 692 MB |
| Whisper `small.en`, the same | 14.9 to 16.9 s, 779 MB | 27.4 to 29.8 s, 1,276 MB |

On those five readers `small.en` heard all of echogarden's 1,139 words, 1,113 of them within 20 ms, and in one recording the last 14 words too, which echogarden left
out. `base.en` heard 1,164 of 1,167 the same.
The language was the same in all 7 recordings. `tiny` and `tiny.en` heard the same words. `base` and `base.en` differ where they
are unsure, at worst 43 of 66 words the same in French; over 18 runs both find 3,187 of 4,008 known words.

## Trade-offs made on purpose

- **Lining up hears the recording again only when it has to.** `serve` leaves the words of its last six sounds in the server's scratch folder,
  with a hash for each tenth of a second. `align` takes them only when every tenth is the same, and otherwise listens itself. A 386 s chapter: 11.7 s instead of 19.8, with today's add-on 61 s, one run each.
- A text that nobody reads, and silence, give an empty timeline. echogarden spreads the text over the sound.
- An opening quote belongs to its own sentence, and "St." or "No. 7" do not end one.

- **The text network adds exactly.** The reference clips some sums at 16 bits on processors without VNNI. A word's time
  differs now and then because of it.
- Tables of positions are kept between pieces: about 28 MB for about 6% less work.

- **The graphics card rounds less than the processor.** Weights are the same 8 bits, but what goes through them stays in floats, so 9 of about 4,700 words are others
  than on the processor. Today's add-on uses another file for the card, all in floats, 2.5 GB. By known words the three are alike (4,529, 4,532 and 4,524 of 4,632).

## Where the reference is still better

Nothing known since it uses graphics cards.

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
models there, lets it hear 26 recordings, line up four and use Whisper, and compares all 2,952 words and their times with Linux on x64.
What differs between the systems is in `recognizer/system.blood`.

Both add-ons in turns on GitHub's machines (`tools/race.py`, 683 s of speech, two rounds, starting anew for each recording, 2026-12-25), as many times
as fast as speech. A second number is another run on another machine:

| | This program | Today's |
|---|---|---|
| Linux on x64 | 56 to 88 | 21 to 36 |
| Linux on ARM (Neoverse) | 59 to 61 | 24 to 25 |
| Windows on x64 | 45 | 14 |
| Mac with Apple silicon | 44 | 23 |
| Mac with Intel | 17 to 18 | 6 |

ARM managed only 12 until its products were written for the instruction it has for bytes. Processors without that, such as the Raspberry Pi 4's, still
work the old way, and nobody has measured one.

**It was meant to use four threads and used all there are,** since Blood reads that limit before the program can set it: 25 s of processor time
instead of 13 for 222 s of speech, only a second sooner, while somebody may be listening. It starts itself once more with the limit now.
Measurements from before that date were made with all of them unless they say otherwise.

## Not tested well, or not at all

- **One narrated book in English** is all the human speech it has heard, read clearly and without music. No other language was tried with a person's voice.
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
  without checking it. `verify_fetch.py` tries 66 things with made-up servers.
- The small model and Whisper `tiny` were also fetched from the real addresses (2026-12-23). That showed what the made-up
  server had not: the real archive names its files differently, and nothing came out of it. Of the 0.6B model only the
  published hashes were compared.
- It needs glibc 2.34 or newer (Debian 12, Ubuntu 22.04), and `tar` and `bzip2` to fetch the small model. The package has it already.

## The graphics card

Written on 2026-12-25, tried on one card, a GTX 1060 for laptops with 6 GB. How it works is in the README.

| Both on that card | This add-on | Today's |
|---|---|---|
| Three hours of *Alice* read by several people, the whole sync, each with its own server | 5.0 min | 7.4 min |
| The same on the processor | 8.6 min | 15 min |
| Memory on the card | 1.0 GB | 4.4 GB |
| To fetch, beside what the processor needs | nothing (661 MB if the larger model is not there) | 2.9 GB |
| To install beforehand | NVIDIA's driver | the driver, CUDA 12 and cuDNN 9 |
| When the card fails in the middle of a book | the processor goes on (24 moments tried) | not tried |

1,765 sentences are in both maps of that book, 30 ms apart in the middle. 71 are over a second apart. A third program, Whisper `small.en`, heard 31 of them where this
add-on puts them and 14 where today's does; it did not hear 17, and 9 it heard elsewhere.

- **Not proven:** other cards, above all much newer ones. The code is of a kind that NVIDIA promises to run on them. A card that hears wrongly is found by the trial, and
  one that fails is replaced by the processor, whatever it is. AMD and Intel cards are not used, as in today's add-on, nor is any card on Windows.
- Nothing in GitHub's checks has a card. There the driver is one that fails on purpose or answers nonsense.
- This machine's own driver was half updated and refuses every program until it is restarted. The measurements used the library that fits the running driver, from
  a folder of its own, for both add-ons.
