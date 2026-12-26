# The follow-along tools in Blood

What `script/follow-along` does with Python, Node and Cargo, as one program: it checks read-along maps against real books that
have to stay private. `script/follow-along/README.md` tells what it is for and how to read what it finds; the timer and the
weekly worker still use the originals.

```sh
blood build follow.main --release -o follow-program
./follow-program                       # lists the commands
```

| Command | Instead of |
| --- | --- |
| `inventory`, `plan`, `run` | `corpus.py` |
| `reference`, `compare` | `audit.py` |
| `bundle`, `relocate` | `bundle.py export`, `bundle.py relocate` |
| `recognize`, `verify`, `worker`, `audio-faults` | `recognition_cache.py`, `verify.py`, `worker.py`, `audio_faults.py` |

The server's own matching is part of the program, so it starts no Cargo and no Rust test. The rule for the word that is shown is
a copy of the one in the web app; `verify_corpus.py` holds it against `reader-selection.mjs`.

```sh
python3 verify_corpus.py ./follow-program RUST_TESTS /tmp/new-folder ROUNDS [SEED]
```

RUST_TESTS is what `cargo test --locked --no-run --manifest-path ../server/Cargo.toml` built.

## Speed

The real book named below, twice in turns on Linux x64 with nothing else running:

| | Originals | Blood |
| --- | --- | --- |
| `run` | 141 and 157 s | 124 and 141 s |
| `compare` | 0.70 s | 0.18 s |
| `inventory` | 0.06 s | 0.01 s |

Most of `run` is speech recognition by Echogarden, which both start.

## Different on purpose

- Everything it writes can only be read by the one who ran it. The originals leave that to the system's settings, and the maps
  hold the text of the books.
- One e-book that cannot be read no longer ends the whole inventory. It is listed with what is wrong.
- A plan names the program by its digest (`source`, `auditSha256`) and not each file of the source. There is no `readerSourceSha256`.
- The worker makes its copy of the source with `git` and not with `git archive` and `tar`. Its settings can name a built
  `program`, or the `blood` to build it with.
- Letters: signs that are put on top of others, circled letters and signs newer than Python's tables count a little differently.
- The words of its errors are its own.

## Not tested

- The weekly worker ran with made-up `git` hosts and `npm`, never as a service.
- One real book was compared, a public-domain recording with three chapters: the same chapters were chosen, all aligned words
  were the same and both audits agreed. The large private library was not used.
