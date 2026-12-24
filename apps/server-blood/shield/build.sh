#!/bin/sh
# Builds the rustls library the server is linked with, into lib/. Once is enough until rustls/ changes.
set -e; cd "$(dirname "$0")"
out="${CARGO_TARGET_DIR:-$PWD/lib/target}"
CARGO_TARGET_DIR="$out" cargo build --release --locked --manifest-path rustls/Cargo.toml "$@"
mkdir -p lib; cp "$out/release/libopera_shield.a" lib/
