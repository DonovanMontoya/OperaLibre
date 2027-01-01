#!/bin/sh
# Blood's linker, with a list of what every number in the code stands for. split/ needs it, and leaves it out again.
exec "${WASM_LD:-wasm-ld}" "$@" -O2 --emit-relocs
