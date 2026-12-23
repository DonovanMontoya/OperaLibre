#!/bin/bash
# Puts the web app in a folder that a server can serve. Usage: ./build.sh OUT REACT_DIST
# The stylesheets, fonts and pictures are those of apps/web, taken from its build.
set -e; cd "$(dirname "$0")"; mkdir -p "$1/assets"
cp -r "$2/fonts" "$2/fonts.css" "$2/icons" "$2/manifest.webmanifest" "$2/appearance-boot.js" "$1/"
sheet=$(grep -o 'assets/index-[^"]*\.css' "$2/index.html" | head -1); cp "$2/$sheet" "$1/assets/app.css"; cp "$2"/assets/*.woff2 "$1/assets/" 2>/dev/null || true
blood build app.page_open --target wasm32-unknown-unknown --emit cdylib --opt 3 -o "$1/assets/app.wasm"
cp host/host.js "$1/assets/host.js"
sed -e 's#<script type="module"[^>]*></script>#<script type="module">import { open } from "./assets/host.js"; open(fetch("./assets/app.wasm"), document.getElementById("root"));</script>#' -e '/modulepreload/d' -e "s#$sheet#assets/app.css#" "$2/index.html" > "$1/index.html"
