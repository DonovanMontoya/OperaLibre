#!/bin/bash
# objects.sh ENTRY TARGET OUT [exe|staticlib]   translates an app for a Mac or iPhone on this computer and compiles every part. TARGET is
# aarch64-apple-darwin, ios-arm64 or ios-sim-arm64. Links nothing: that needs Apple's SDK. Run it through run.sh.
set -euo pipefail
here=$(CDPATH= cd -P -- "$(dirname -- "$0")/.." && pwd -P)
out=$(python3 "$here/tools/output.py" objects "${3:?missing OUT}")
cd "$here"
own=$(mktemp -d /tmp/opl-objects.XXXXXXXX)
trap 'rm -rf -- "$own"' EXIT
mkdir -p "$own/parts" "$own/sdk/usr/lib"
echo '{"Version":"26.0","CanonicalName":"iphoneos26.0"}' > "$own/sdk/SDKSettings.json"
export BLOOD_IOS_SDK=$own/sdk BLOOD_IOS_SIMULATOR_SDK=$own/sdk
blood build "$1" --emit ir --target "$2" -o "$own/parts"
parts=("$own/parts"/*.ll)
clang=${BLOOD_CC:-clang}; triple=$(sed -n 's/^target triple = "\(.*\)"/\1/p' "${parts[0]}")
[ "$triple" = aarch64-apple-darwin ] && triple=arm64-apple-macosx13.0
printf '%s\0' "${parts[@]}" | xargs -0 -P 3 -I{} "$clang" -c -Os --target="$triple" -Wno-override-module {} -o {}.o
python3 tools/macho.py "$own/parts"
python3 tools/output.py objects "$out" "$own/parts"
