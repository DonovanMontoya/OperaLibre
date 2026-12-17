#!/usr/bin/env bash
set -euo pipefail

# Build and launch the native Rune OperaLibre desktop client on macOS.
# Usage:
#   ./script/run_desktop.sh              # Build release macOS .app bundle and launch it
#   ./script/run_desktop.sh --demo       # Launch directly into the built-in Demo Library
#   ./script/run_desktop.sh --debug      # Fast debug build + run directly in terminal

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

MODE="release"
LAUNCH=true
PASS_ARGS=()
for arg in "$@"; do
  case "$arg" in
    --debug|debug) MODE="debug" ;;
    --build-only) LAUNCH=false ;;
    *) PASS_ARGS+=("$arg") ;;
  esac
done

if [[ "$MODE" == "debug" ]]; then
  exec cargo run --manifest-path apps/desktop/Cargo.toml -- "${PASS_ARGS[@]}"
fi

echo "Building OperaLibre Desktop (Rune, release)..."
cargo build --release --locked --manifest-path apps/desktop/Cargo.toml

APP_NAME="OperaLibre Desktop"
BUNDLE_ID="com.operalibre.desktop"
APP_BUNDLE="$ROOT_DIR/dist/$APP_NAME.app"
APP_CONTENTS="$APP_BUNDLE/Contents"
APP_MACOS="$APP_CONTENTS/MacOS"
APP_RESOURCES="$APP_CONTENTS/Resources"
APP_BINARY="$APP_MACOS/operalibre-desktop"

APP_VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' apps/server/Cargo.toml | head -n 1)"
APP_VERSION="${APP_VERSION%%-*}"
APP_VERSION="${APP_VERSION:-0.1.0}"

rm -rf "$APP_BUNDLE"
mkdir -p "$APP_MACOS" "$APP_RESOURCES"
cp "$ROOT_DIR/apps/desktop/target/release/operalibre-desktop" "$APP_BINARY"
chmod +x "$APP_BINARY"
swiftc -O -target "$(uname -m)-apple-macos13" \
  apps/desktop/macos/Update.swift apps/macos/Sources/OperaLibre/ReleaseSignature.swift \
  -o "$APP_MACOS/operalibre-desktop-updater"

ICON_ENTRY=""
if [[ -f "$ROOT_DIR/apps/macos/Resources/OperaLibre.icns" ]]; then
  cp "$ROOT_DIR/apps/macos/Resources/OperaLibre.icns" "$APP_RESOURCES/OperaLibre.icns"
  ICON_ENTRY="    <key>CFBundleIconFile</key>
    <string>OperaLibre</string>"
fi

cat > "$APP_CONTENTS/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundleDisplayName</key>
    <string>OperaLibre</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleExecutable</key>
    <string>operalibre-desktop</string>
    <key>CFBundleURLTypes</key>
    <array><dict>
        <key>CFBundleURLName</key>
        <string>$BUNDLE_ID.gift</string>
        <key>CFBundleURLSchemes</key>
        <array><string>operalibre</string></array>
    </dict></array>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$APP_VERSION</string>
    <key>CFBundleVersion</key>
    <string>$APP_VERSION</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
$ICON_ENTRY
</dict>
</plist>
EOF

codesign --force --sign - "$APP_BUNDLE"
if [[ "$LAUNCH" == false ]]; then
  printf '%s\n' "$APP_BUNDLE"
  exit
fi

echo "Launching $APP_BUNDLE..."
if [[ ${#PASS_ARGS[@]} -gt 0 ]]; then
  open -n "$APP_BUNDLE" --args "${PASS_ARGS[@]}"
else
  open -n "$APP_BUNDLE"
fi
