#!/bin/bash
# Puts the broker in a folder: broker.wasm, the program, and the two files a Worker needs in JavaScript. Usage: ./build.sh OUT
set -e; cd "$(dirname "$0")"; mkdir -p "$1" .blood; out=$(realpath "$1")
# The web app's slim/ makes the program a fifth smaller. It knows how this Blood writes programs down; with another one it is left out.
if [ -z "$PLAIN" ] && blood --version | grep -q '^blood 0\.0\.19 '; then
  web=../apps/web-blood; slim=$PWD/.blood/slim-$(cat $web/slim/*.blood $web/tools/cc.sh | sha256sum | cut -c1-16)
  [ -x "$slim/clang" ] || { mkdir -p "$slim"; (cd $web; blood build slim.main --release -o "$slim/slim"); { cat $web/tools/cc.sh; echo "# $slim"; } > "$slim/clang"; chmod +x "$slim/clang"; }
  export SLIM_CC="${BLOOD_CC:-clang}" BLOOD_CC="$slim/clang"
fi
blood build broker.broker_room --target wasm32-unknown-unknown --emit cdylib --opt ${OPT-z} -o "$out/broker.wasm"
cp host/*.js "$out/"
