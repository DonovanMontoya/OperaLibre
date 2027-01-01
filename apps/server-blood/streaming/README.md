# The streaming benchmark in Blood

What `script/performance/streaming` does with Node, Python and Rust, as one program: it makes the audio, serves it as slowly as a
phone line, builds the app that plays it, and sums up what the app measured. `script/performance/streaming/README.md` tells how to
measure. The app itself stays Swift, because it is Apple's player that is measured.

```sh
blood build streaming.main --release -o streaming-program
./streaming-program                    # lists the commands
```

| Command | Instead of |
| --- | --- |
| `prepare`, `build` | `fixture.py prepare`, `fixture.py build` |
| `serve`, `report` | `server.mjs`, `report.mjs` |
| `compact`, `packet` | the small Rust programs that `fixture.py` writes and compiles |

`prepare --transport compact` and `packet` use the server's own code, so what is measured is what the server would send.

```sh
python3 verify_streaming.py ./streaming-program /tmp/new-folder [SEED]
```

## Different

- `--transport compact` works. The original has not compiled since the server's own errors and limits moved into
  `apps/server/src/compact_audio.rs`; the comparison uses the last version of that file that stood alone.
- `--baseline PROGRAM` takes an older build of this program, where `--baseline-compactor` took a Rust file.
- Every connection takes one request and is closed. An app that keeps connections open is measured with one more round trip on
  this computer, which takes less than a millisecond.
- Packed answers are up to 3 % larger or smaller, from another deflate.

## Not tested

- On a Mac. Xcode's programs were stand-ins: the orders they got were the same.
