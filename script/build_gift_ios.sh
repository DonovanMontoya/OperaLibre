#!/bin/bash
set -euo pipefail
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
root="$SRCROOT/../../../.."
libraries=()
for arch in $ARCHS; do
    case "$PLATFORM_NAME/$arch" in
        iphoneos/arm64) target=aarch64-apple-ios ;;
        iphonesimulator/arm64) target=aarch64-apple-ios-sim ;;
        iphonesimulator/x86_64) target=x86_64-apple-ios ;;
        *) echo "Unsupported gift archive target: $PLATFORM_NAME/$arch" >&2; exit 1 ;;
    esac
    rustup target add "$target"
    cargo build --locked --release --manifest-path "$root/crates/gift-archive/Cargo.toml" \
        --target "$target" --target-dir "$TARGET_TEMP_DIR/gift-rust"
    libraries+=("$TARGET_TEMP_DIR/gift-rust/$target/release/liboperalibre_gift_archive.a")
done
xcrun lipo -create "${libraries[@]}" -output "$BUILT_PRODUCTS_DIR/liboperalibre_gift_archive.a"
