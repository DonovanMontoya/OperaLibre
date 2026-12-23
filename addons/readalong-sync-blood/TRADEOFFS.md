# Trade-offs, weak spots and gaps in the speech recogniser

"The reference" is `recognize.mjs` in `addons/readalong-sync` with sherpa-onnx. Nothing uses this program yet: the add-on is
still built and shipped as before.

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

## Trade-offs made on purpose

- **The text network adds exactly.** The reference clips some sums at 16 bits on processors without VNNI. A word's time
  differs now and then because of it.
- Tables of positions are kept between pieces: about 28 MB for about 6% less work.

## Where the reference is still better

- It runs on processors without AVX2, on ARM, on Macs and on Windows. This program needs Linux on x64 with AVX2.
- It can use a graphics card, and it downloads its models.

## Not tested well, or not at all

- **No person reading a book has been heard.** Nor has a server synced a whole book with it.
- The larger model (0.6B) has never run. `plan` offers it when its files are there, as the reference does, with a limit for
  speed that was set for the reference.
- One word's end time differs for a reason nobody has found, and the differences in 15 s pieces were not followed up.
- Damage inside a model file that leaves its size alone goes unnoticed, as in the reference. About 160 damaged files did
  not crash it.

## Not ported

Forced alignment (the add-on's use of echogarden) and everything the add-on does around it. Node stays for that.
