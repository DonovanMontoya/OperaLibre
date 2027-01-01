# OperaLibre server in Blood

A port of `apps/server` to [Blood](https://github.com/anomalyco/blood) 0.0.19. The Rust server is the reference and is not changed. Nothing in a release or in CI uses this one yet.

- `TRADEOFFS.md`: measured speed and size against Rust, what was traded for what, weak spots and gaps.
- `UPDATES.md`: how a Blood server takes part in signed updates, and why its packages are listed as `server-blood`.
- `installer/`, `follow/` and `streaming/` are programs beside the server: the installer, the follow-along tools and the streaming
  benchmark. Each has a README of its own.
- `Dockerfile` makes an image of the server and the web app that takes the same `compose.yaml` as the usual one. `container/` is
  the program that runs first in it, in place of `release/docker-entrypoint.sh`.
- `../launcher-blood` starts, stops and updates either server. `../web-blood` is the web app.

```sh
./shield/build.sh                      # once: rustls, for requests to other services; needs Rust
blood check                            # in this folder
blood test
BLOOD_CPU=generic blood build operalibre.main -o /tmp/operalibre-server
OPERALIBRE_SERVER_CONFIG=/path/to/server.config /tmp/operalibre-server
```

Without `BLOOD_CPU=generic` the program stops at once on processors without AVX2, and on ARM on a Raspberry Pi 4. It is no faster without it. Everything that others will run is built that way.

For macOS, Windows and Linux on ARM, `blood build server --release --emit ir --target ...` translates it on Linux, and `../../script/ci/link_blood.py` finishes the program on that system. `.github/workflows/blood-server.yml` does this for each of them and runs the comparisons there (`elsewhere.py`). What differs between the systems is in `server/system.blood`.

`verify_*.py` run both servers side by side on made-up libraries and compare the answers. Each file says what it needs in its first lines, and `verify_all.sh` runs them all. Some need a Rust server patched to talk to stand-ins for outside services: see `reference/`. Give the tests a `PATH` with only `ffmpeg` and `ffprobe`, or they will find a real Libation.
