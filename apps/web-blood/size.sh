#!/bin/bash
# size.sh OUT_DIR NAME...: how many bytes each rulesize module takes over `wire`, which only reads and writes the server's
# JSON, and `wire` over a module that does nothing. One at a time: two builds of one workspace
# stop each other. Run through light.sh.
here=$(cd "$(dirname "$0")" && pwd); cd "$here" || exit 1; out=$1; shift
set -e; for m in ${BASE-none wire} "$@"; do blood build rulesize.$m --emit cdylib --symbols --target wasm32-unknown-unknown --opt 3 -o "$out/$m.wasm" > "$out/$m.log" 2>&1 || { cat "$out/$m.log"; exit 1; }; done
b() { node "$here/wasm_size.mjs" "$out/$1.wasm"; }
echo "wire: $(($(b wire) - $(b none))) bytes"
for m in "$@"; do echo "$m: $(($(b $m) - $(b wire))) bytes"; done
