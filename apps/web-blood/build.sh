#!/bin/bash
# Puts the web app in a folder that a server can serve. Usage: ./build.sh OUT REACT_DIST
# The stylesheets, fonts and pictures are those of apps/web, taken from its build.
set -e; cd "$(dirname "$0")"; mkdir -p "$1/assets"
cp -r "$2/fonts" "$2/fonts.css" "$2/icons" "$2/manifest.webmanifest" "$2/appearance-boot.js" "$2/demo" "$1/"
sheet=$(grep -o 'assets/index-[^"]*\.css' "$2/index.html" | head -1); cp "$2/$sheet" "$1/assets/app.css"; cp "$2"/assets/*.woff2 "$1/assets/" 2>/dev/null || true
# NAMES=names also lists what is in each part. For size, a quarter smaller than --opt 3. What few open loads as parts of its own; see parts.txt.
work=$(mktemp -d); trap 'rm -r "$work"' EXIT
WASM_LD="${BLOOD_WASM_LD:-wasm-ld}" BLOOD_WASM_LD="$PWD/tools/wasm-ld.sh" blood build app.page_open --target wasm32-unknown-unknown --emit cdylib --opt ${OPT-z} -o "$work/app.wasm"
# The splitter hardly ever changes, so one that was built from the same source is used again.
mkdir -p .blood; split=$PWD/.blood/split-$(cat split/*.blood | sha256sum | cut -c1-16)
[ -x "$split" ] || { blood build split.main --release -o "$work/split"; mv "$work/split" "$split"; }
"$split" "$work/app.wasm" parts.txt "$1/assets" $NAMES
sed "s#version: \"dev\"#version: \"$(cat "$2/VERSION.txt" 2>/dev/null || echo dev)\"#" host/host.js > "$1/assets/host.js"
cp "$2"/assets/Wrapped-*.css "$1/assets/year.css"
cp "$2/assets/native-app-styles.css" "$1/assets/"
cp "$2"/assets/GiftShareDialog-*.css "$1/assets/gift.css"; cp "$2"/assets/Admin-*.css "$1/assets/gift-setup.css"
cp "$2"/assets/NativeGiftShell-*.css "$1/assets/gift-screen.css"
cp host/gift.js host/popout.css host/stage.js host/reader.js host/phone.js host/drag.js host/year.glsl "$1/assets/"
sed -e 's#<script type="module"[^>]*></script>#<script type="module">import { open } from "./assets/host.js"; open(fetch("./assets/app.wasm"), document.getElementById("root"));</script>#' -e '/modulepreload/d' -e "s#$sheet#assets/app.css#" "$2/index.html" > "$1/index.html"
