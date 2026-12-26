#!/bin/bash
# build.sh OUT_FOLDER WEB_DIST VERSION [run|roll-call]   on a Mac with Apple's processor and Xcode: builds OUT_FOLDER/OperaLibre.app around the
# built web pages in WEB_DIST. VERSION is the server's, as X.Y.Z. IDENTITY signs it with that certificate; without one it is signed for this Mac only.
# SWIFT, the folder apps/macos, checks the names against the Swift sources first. ICON names the .icns file, else the one from apps/macos/Resources is looked for beside this checkout.
set -euo pipefail
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "This needs a Mac with Apple's processor. Blood does not build for Intel Macs." >&2; exit 1; }
command -v blood > /dev/null || { echo "Blood has to be on the PATH." >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); mkdir -p "$1"; out=$(cd "$1" && pwd); web=$(cd "$2" && pwd); version=${3%%-*}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "VERSION has to be X.Y.Z" >&2; exit 1; }
[ -f "$web/index.html" ] || { echo "$web holds no built web pages." >&2; exit 1; }
icon=${ICON:-$here/../../macos/Resources/OperaLibre.icns}
app=$out/OperaLibre.app; rm -rf "$app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/Web"
if [ -n "${SWIFT:-}" ]; then python3 "$here/../tools/names.py" --check "$here/app" "$SWIFT"; fi
export MACOSX_DEPLOYMENT_TARGET=13.0
(cd "$here/.." && blood check && blood build macapp.main --opt s --target aarch64-apple-darwin -o "$app/Contents/MacOS/OperaLibre")
cp -R "$web/." "$app/Contents/Resources/Web/"; [ -f "$icon" ] && cp "$icon" "$app/Contents/Resources/OperaLibre.icns"
sed "s/VERSION/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"; plutil -lint "$app/Contents/Info.plist"
codesign --force ${IDENTITY:+--options runtime} --sign "${IDENTITY:--}" "$app"; codesign --verify --strict --verbose "$app"
otool -L "$app/Contents/MacOS/OperaLibre"; ls -l "$app/Contents/MacOS/OperaLibre"
case "${4:-}" in roll-call) "$app/Contents/MacOS/OperaLibre" --roll-call ;; run) open -n "$app" ;; esac
