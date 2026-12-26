# Lining up a text by hearing only a little of it

The server uses it when the owner turns on "Quick alignment for English books". It is off otherwise, and `align` answers as before.

    recognizer sparse AUDIO TEXT.txt OUT.json [--from=S --to=S] [--or-say-why] [--share=PERCENT --window=SECONDS] [--fixed] [--no-fallback] [--trace]

`align` recognises the whole recording. `sparse` recognises a few short windows, finds them in the text, learns from them what this
narrator's sounds are like, and lays the rest of the text along the sound with that alone (`recognizer/sparse.blood`). It starts from the
same two tables as `align`: how English words are spoken, and what the sounds of English are usually like (`english.blood`). English only.
Without options it uses `--share=4 --window=6`. With `--trace` it also writes a score for each word to `OUT.json.odd`.

- Credits at either end are heard until some of the text is, up to 90 seconds, and do not count against what may be heard.
- At least four windows must be in the text, more in long recordings.
- The text is laid roughly first and then more finely near the last answer, long stretches in overlapping pieces.
- Where words fit the sound badly, a window was no use, or text was passed over, 5 seconds are heard there. If that settles nothing, all
  that lies between the believed words around the place is heard, up to 48 seconds at a time. `--fixed` turns listening again off.
- The same happens where more is said than the words laid there account for, by a dozen words at a time and this narrator's own pace.
  That is what a passage looks like that is read but not in the text.
- Many words in a row that are not in the text are marked as speech to lay no text on.
- "XI" after "chapter", or on a line of its own, is read as a number.

An answer that cannot be trusted is thrown away and the whole recording is heard, as `align` does; `--trace` keeps it in `OUT.json.raw`.
That happens when text still lies where the sound does not fit it, or speech is left over ("fit"), when nearly half had to be heard anyway
("much"), when the text was not found near the beginning or the end ("ends"), or not at all ("nothing"). `--no-fallback` only says so.

The server asks with `--from`, `--to` and `--or-say-why`:
- AUDIO is the audiobook's own file. The add-on has ffmpeg read pieces of 10 minutes side by side; one ffmpeg for a whole book took
  longer than everything else together.
- An answer that cannot be trusted becomes `{"timeline":[],"refused":"fit"}`, and the server hears the chapter whole in its own way.
- Text that nobody seems to read is left out: sentences laid at more than 40 letters a second, 60 letters or more in a row.
- It refuses ("memory") when the recording would need more than half of the computer's memory, at 125,000 bytes a second.

It uses as many threads as `align`: half of the cores, 8 at most. With 16 the two books below were no faster and took twice the
processor time. The answer is the same with any number.

## Wholly new readers, 2026-12-25
A last check after everything was done: 27 LibriVox readers who are in no other test here and not among those the sound table was learned
from, one chapter each, 12.8 hours. Books and chapters were fixed before any result. The yardstick is this add-on's `align`.

| | `sparse` |
|---|---|
| Refused | 0 of 27 |
| Heard | 7.5% |
| 95 of 100 words are within | 30 ms |
| Off by more than 0.1 s | 1.1% |
| Off by more than 0.5 s | 100 of 115,884 (0.09%) |
| Off by more than 2 s | 30 |
| With a passage missing from each text | 0.12% off by more than 0.5 s, 1 refused |
| All 27, one after the other | 33 s, `align` 220 s (6.8x) |

Three more were picked. Two were dropped before the test, as the recording was of another book or a children's version. The third, Gulliver
told to children, had the text of the real book and was refused.

## Final test of the limits, 2026-12-25
The limits were chosen on other recordings. The code was then frozen and run once on these. The yardstick is this add-on's `align`, so its
mistakes count as mistakes of `sparse`. These recordings had also been the final test of an earlier version, before the
pronunciations came in, so they were not wholly new; nothing was chosen by them.

22 LibriVox readers, one chapter each, 8.0 hours, text cut from Gutenberg's books:

| | Now | The version before |
|---|---|---|
| Fell back | 0 of 22 | 0 of 22 |
| Heard | 9.4% | 12.4% |
| Middle error of a word's start | below 10 ms | 10 ms |
| 95 of 100 words are within | 30 ms | 80 ms |
| Off by more than 0.1 s | 1.3% | 3.8% |
| Off by more than 0.5 s | 119 of 76,446 (0.16%) | 215 (0.28%) |
| Off by more than 2 s | 34 | 38 |
| All 22, one after the other | 26 s, `align` 162 s (6.2x) | |

The same recordings with a passage of 400 to 4,000 letters taken out of the text, or one of another book put in:

| | Refused | Off by more than 0.5 s | The version before |
|---|---|---|---|
| Passage missing | 2 of 22 | 146 (0.21%) | 1,169 (1.68%), 1 refused |
| Passage put in | 0 of 22 | 131 (0.17%) | 189 (0.25%) |

Four recordings with the text of another book, translation or edition were all refused.

Two whole LibriVox books with one reader each, Gutenberg's text, each as one recording: The Phantom of the Opera (8.65 hours, 85,584
words) and Looking Backward (7.75 hours, 78,174 words).

| Against `align` | Phantom | Looking Backward |
|---|---|---|
| Time | 30 s, `align` 223 s | 31 s, `align` 167 s |
| Processor time | 190 s, `align` 1,583 s | 193 s, `align` 1,193 s |
| Memory | 3.0 GB, `align` 3.9 GB | 2.8 GB, `align` 3.5 GB |
| Middle error of a word's start | below 10 ms | below 10 ms |
| 95 of 100 words are within | 40 ms | 30 ms |
| Words that are read, off by more than 0.5 s | 371 of 83,241 (0.45%) | 171 of 77,973 (0.22%) |

Both books have footnotes, a contents page and the like that nobody reads. Words there have no right place, and most of those off by more
than 0.5 s are such words. Words that `align` itself squeezes together are not counted.

All times are from WSL on a Ryzen 9 5900X, some of them with other work going on.

The same books through the Rust server, from the click to the finished map:

| | Quick | Setting off |
|---|---|---|
| Looking Backward, one MP3 | 43 s | 1,184 s |
| Phantom, one MP3 | 45 s | not run |
| Phantom, 28 MP3s and an EPUB with a file for each chapter | 115 s | not run |

No chapter fell back and all were graded good. One of the 28 is too short for it and was heard whole. With the setting off the server
hears overlapping windows with the larger speech model and checks doubtful ones again. Of 77,724 words of Looking Backward in both maps
45 (0.06%) are more than 0.5 s apart, 2 more than 2 s; the middle difference is 70 ms.

With known times (`make_known.py`): 6 ms in the middle, 0.8 to 0.9% of the words off by more than 0.1 s, 4 words by more than 0.5 s (`align`: 6 ms, 0.2%, none). These
recordings were used to choose the limits.

## Weak spots
- Words that are off alone are mostly short ones beside a pause, put on its wrong side.
- A chapter number that is read before the credits, or not at all, may be placed after them.
- LibriVox only, one reader at a time. No music, no several voices in one scene, no other language, no bought audiobook.
- Recordings under about two minutes are heard to a third or more, so little is saved there.
- It keeps the picture of the whole recording in memory, about 0.4 GB for each hour.
- It can only be as good as the text it is given. Where an EPUB has several chapters in a file and the audiobook a file for each, the
  server cannot always cut the text to match. Such a chapter is refused and heard whole, which takes longer than without the setting.

## Again
    tools/make_known.py KNOWN_TIMES known
    tools/sparse_run.py RECOGNIZER out '--share=4 --window=6' known
    tools/score.py known out
