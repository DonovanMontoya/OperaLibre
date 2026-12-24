# Trade-offs, weak spots and gaps in the Blood launcher

"Rust" is `apps/launcher`. All 12 scenarios of `script/test_managed_handoff.py` pass with it (2026-12-23), and
`verify_launcher.py` finds the same messages, exit codes and files as Rust in 23 other situations.

| Median of 5, a real server with an empty library | Rust (optimised) | Blood |
|---|---|---|
| Start until ready | 304 ms | 64 ms |
| Stop | 307 ms | 22 ms |
| Program | 1.55 MB | 0.65 MB (`--opt s`) |

Rust's times are mostly its waits between looks.

## Different on purpose

- **It has no database engine.** Rust carries SQLite to copy one file and read one number. `sqlite.blood` does just
  that: it copies the database and its log, joins the two as SQLite would, and reads `schema_version`. The copy is as
  large as the original, where Rust's `VACUUM INTO` packs it. `verify_copy.py` compares it with SQLite on 400 random
  databases with unfinished and damaged logs, and on 60 copies made while another program writes: 1,182 checks pass.
- **A database without a log that another program is in the middle of writing (`-journal`) is refused.** The server
  always keeps a log.
- **It looks every 20 ms, not every 250 or 300 ms,** whether a server is up or gone.
- **Process numbers 0 and 1 are refused** in the saved PID file. Signalling their "group" would reach the launcher
  itself or every process of the user. Rust does not check.
- **A supervised or updated installation is resolved to its full path first.**
- **The log and the error note are never open to the group.** In Rust that depends on the umask.

## Gaps

- **macOS and Windows are written but never ran.** `verify_targets.py` compiles the launcher for Windows and for Macs with
  Apple's processors, and finds nothing in the Windows program that Windows lacks. What it says of processes there is read
  by functions with tests; the tools behind them (`ps`, `tasklist`, `powershell`, `taskkill`) were not asked.
- `verify_elsewhere.py` lays out an installation as macOS or Windows has it and starts, stops and updates it. It passes on Linux
  (15 checks), and waits for the other two.
- **No Intel Macs.** Blood 0.0.19 does not compile for them. Rust does.
- On macOS and Windows it looks five times a second, not fifty, because each look starts another program.
- Paths that are not UTF-8 are not supported.
- Not tested yet: a full disk, a power cut in the middle of an update, a database of several GB, the message window.
