#!/bin/bash
# Puts the web app in a folder that a server can serve. Usage: ./build.sh OUT REACT_DIST
# The stylesheets, fonts and pictures are those of apps/web, taken from its build.
set -e; cd "$(dirname "$0")"; mkdir -p "$1/assets"
cp -r "$2/fonts" "$2/fonts.css" "$2/icons" "$2/manifest.webmanifest" "$2/appearance-boot.js" "$2/demo" "$1/"
work=$(mktemp -d); trap 'rm -r "$work"' EXIT; mkdir -p .blood; to=$work/assets; mkdir "$to"
sheet=$(grep -o 'assets/index-[^"]*\.css' "$2/index.html" | head -1); cat "$2/$sheet" host/lists.css > "$to/app.css"; cp "$2"/assets/*.woff2 "$to/" 2>/dev/null || true
# NAMES=names also lists what is in each part. For size, a quarter smaller than --opt 3. What few open loads as parts of its own; see parts.txt.
# Keep the Wasm-only compiler wrapper away from the native splitter below.
(
  # slim/ takes a fifth more off. It knows how this Blood writes programs down; with another one, or PLAIN=1, it is left out.
  if [ -z "$PLAIN" ] && blood --version | grep -q '^blood 0\.0\.19 '; then
    slim=$PWD/.blood/slim-$(cat slim/*.blood tools/cc.sh | sha256sum | cut -c1-16)
    [ -x "$slim/clang" ] || { blood build slim.main --release -o "$work/slim"; mkdir -p "$slim"; mv "$work/slim" "$slim/slim"; { cat tools/cc.sh; echo "# $slim"; } > "$slim/clang"; chmod +x "$slim/clang"; }
    export SLIM_CC="${BLOOD_CC:-clang}" BLOOD_CC="$slim/clang"
  else echo "without slim/: the program is larger than it need be"; fi
  # BLOOD_CPU is for native programs. With `generic` LLVM crashes on this one.
  WASM_LD="${BLOOD_WASM_LD:-wasm-ld}" BLOOD_WASM_LD="$PWD/tools/wasm-ld.sh" env -u BLOOD_CPU blood build app.page_open --target wasm32-unknown-unknown --emit cdylib --opt ${OPT-z} -o "$work/app.wasm"
)
# The splitter hardly ever changes, so one that was built from the same source is used again.
split=$PWD/.blood/split-$(cat split/*.blood | sha256sum | cut -c1-16)
[ -x "$split" ] || { blood build split.main --release -o "$work/split"; mv "$work/split" "$split"; }
"$split" "$work/app.wasm" parts.txt "$to" $NAMES
# Native update checks read the same version that the host reports. A development
# build with no marker must not inherit the version of an earlier release.
version=dev
if [ -f "$2/VERSION.txt" ]; then
  version=$(cat "$2/VERSION.txt")
  cp "$2/VERSION.txt" "$1/VERSION.txt"
else
  rm -f "$1/VERSION.txt" "$1/VERSION.txt.br" "$1/VERSION.txt.gz"
fi
sed "s#version: \"dev\"#version: \"$version\"#" host/host.js > "$to/host.js"
cp "$2"/assets/Wrapped-*.css "$to/year.css"
cp "$2/assets/native-app-styles.css" "$to/"
cp "$2"/assets/GiftShareDialog-*.css "$to/gift.css"; cp "$2"/assets/Admin-*.css "$to/gift-setup.css"
cp "$2"/assets/NativeGiftShell-*.css "$to/gift-screen.css"
cp host/gift.js host/popout.css host/stage.js host/reader.js host/phone.js host/drag.js host/year.glsl "$to/"
# Both servers tell browsers to keep what is in assets/ for a year, so the folder is named after what is in it.
name=$(cd "$to"; find . -type f ! -name '*.txt' | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -c1-16)
for old in "$1"/assets/*/host.js; do if [ -e "$old" ]; then rm -r "$(dirname "$old")"; fi; done; mv "$to" "$1/assets/$name"
# Both servers allow same-origin scripts only. This file also identifies a Blood shell.
cat > "$1/blood-entry.js" <<EOF
import { open } from "./assets/$name/host.js";
open(fetch(new URL("./assets/$name/app.wasm", import.meta.url)), document.getElementById("root"));
EOF
sed -e "s#<script type=\"module\"[^>]*></script>#<script type=\"module\" src=\"./blood-entry.js?v=$name\"></script>#" -e '/modulepreload/d' -e "s#$sheet#assets/@/app.css#" -e "s#/@/#/$name/#g" "$2/index.html" > "$1/index.html"
# Compressed copies for a server to send; ones of an earlier build must not stay. Without them a browser gets three times as much.
find "$1" \( -name '*.br' -o -name '*.gz' \) -print0 | while IFS= read -r -d '' f; do if [ -e "${f%.*}" ]; then rm "$f"; fi; done
if [ "$OPERALIBRE_PRECOMPRESS" = 1 ]; then node tools/pack.mjs "$1"; fi
