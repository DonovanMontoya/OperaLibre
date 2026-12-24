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

- **On Windows it runs in CI only** (2026-12-24, `.github/workflows/blood-launcher.yml`): Linux translates it, Windows links it, and
  `verify_elsewhere.py` starts, stops, updates and goes back with a made-up server, 15 checks. The first run found that it looked
  for its folder in the wrong place, since Blood's paths know only `/`. Not tried there: a real server, the message window,
  starting with the computer, a signed package from a release, and any Windows but the one GitHub has.
- **On macOS it ran with a made-up server only** (2026-12-23, macOS 27.2): its 7 unit tests and the 16 checks of
  `verify_elsewhere.py` pass, among them an update and one that fails and goes back. Not tried there: a real server, the
  message window, a signed package from a release.
- **On Intel Macs it runs in CI only** (2026-12-24, macOS 15): the same workflow, all 17 checks pass. Blood 0.0.19 has no
  compiler for them, so Linux translates it and the Mac makes one program of it (`script/ci/link_blood.py`).
- On macOS and Windows it looks five times a second, not fifty, because each look starts another program.
- Paths that are not UTF-8 are not supported.
- Not tested yet: a full disk, a power cut in the middle of an update, a database of several GB, the message window.
