#!/bin/sh
# Builds the rustls library the server is linked with, into lib/. Once is enough until rustls/ changes.
set -e; cd "$(dirname "$0")"
# Windows does not bring Visual C++'s runtime, so the program holds what it needs of it, and this library must be made for that.
case "$(uname -s)" in MINGW*|MSYS*) export RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static" ;; esac
out="${CARGO_TARGET_DIR:-$PWD/lib/target}"
CARGO_TARGET_DIR="$out" cargo build --release --locked --manifest-path rustls/Cargo.toml "$@"
mkdir -p lib; for f in libopera_shield.a opera_shield.lib; do if [ -f "$out/release/$f" ]; then cp "$out/release/$f" lib/; fi; done
