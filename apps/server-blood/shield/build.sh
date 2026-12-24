#!/bin/sh
# Builds the rustls library the server is linked with, into lib/. Once is enough until rustls/ changes.
set -e; cd "$(dirname "$0")"
out="${CARGO_TARGET_DIR:-$PWD/lib/target}"
CARGO_TARGET_DIR="$out" cargo build --release --locked --manifest-path rustls/Cargo.toml "$@"
mkdir -p lib; for f in libopera_shield.a opera_shield.lib; do if [ -f "$out/release/$f" ]; then cp "$out/release/$f" lib/; fi; done
