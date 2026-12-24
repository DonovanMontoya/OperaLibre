#!/bin/bash
# objects.sh ENTRY TARGET OUT [exe|staticlib]   translates an app for a Mac or iPhone on this computer and compiles every part. TARGET is
# aarch64-apple-darwin, ios-arm64 or ios-sim-arm64. Links nothing: that needs Apple's SDK. Run it through run.sh.
set -e -o pipefail
cd "$(dirname "$0")/.."; rm -rf "$3"; mkdir -p "$3" out/sdk-stand-in/usr/lib
echo '{"Version":"26.0","CanonicalName":"iphoneos26.0"}' > out/sdk-stand-in/SDKSettings.json
export BLOOD_IOS_SDK=$PWD/out/sdk-stand-in BLOOD_IOS_SIMULATOR_SDK=$PWD/out/sdk-stand-in
blood build "$1" --emit ir --target "$2" -o "$3"
clang=${BLOOD_CC:-clang}; triple=$(sed -n 's/^target triple = "\(.*\)"/\1/p' "$3"/*.ll | head -1)
[ "$triple" = aarch64-apple-darwin ] && triple=arm64-apple-macosx13.0
ls "$3"/*.ll | xargs -P 3 -I{} "$clang" -c -Os --target="$triple" -Wno-override-module {} -o {}.o
python3 tools/macho.py "$3"
