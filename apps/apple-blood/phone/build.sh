#!/bin/bash
# build.sh OUT REPO WEB [simulator|phone|archive] [roll-call|run]   on a Mac with Apple's processor, Xcode and Blood: builds the iPhone
# app around the built web page in WEB, with pictures, rights, widgets and names from REPO, a checkout of OperaLibre. `simulator` needs
# no account and uses the one that is open, or SIM, its number. `phone` signs for the team's phones and installs on DEVICE, the name or number that `xcrun devicectl list devices` shows. `archive` makes
# OUT/OperaLibre.xcarchive for the store; BUILD has to be higher there than any build before. DEBUG=1 lets Safari look into the page.
# ASIDE=1 makes an app of its own, "Opera Blood", that stands beside the real one and shares nothing with it.
set -euo pipefail
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "This needs a Mac with Apple's processor." >&2; exit 1; }
command -v blood > /dev/null || { echo "Blood has to be on the PATH." >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); out=${1:?missing OUT}; repo=$(cd "$2" && pwd); web=$(cd "$3" && pwd); kind=${4:-simulator}
case $kind in
    simulator) target=ios-sim-arm64 sdk=iphonesimulator ;;
    phone|archive) target=ios-arm64 sdk=iphoneos ;;
    *) echo "simulator, phone or archive?" >&2; exit 2 ;;
esac
conf=Release; [ -n "${DEBUG:-}" ] && conf=Debug
python3 "$here/../tools/names.py" --check "$here/app" "$repo/apps/web/ios/App"
python3 "$here/tools/project.py" "$repo/apps/web/ios" "$web" "$out" "${BUILD:-1}"
out=$(CDPATH= cd -P -- "$out" && pwd -P)
export IPHONEOS_DEPLOYMENT_TARGET=17.0
mkdir -p "$out/lib/$sdk"
(cd "$here/.." && blood check && blood build phone/app --emit staticlib --target "$target" --opt s --emit-header "$out/lib/blood.h" -o "$out/lib/$sdk/libopera.a")
[ -n "${ASIDE:-}" ] || python3 "$here/tools/verify_project.py" "$repo/apps/web/ios" "$out"
sh "$repo/script/check_ios_export_compliance.sh" "$out/App/Info.plist"
x=(xcodebuild -project "$out/OperaLibre.xcodeproj" -scheme App -configuration "$conf" -derivedDataPath "$out/derived")
app=$out/derived/Build/Products/$conf-$sdk/OperaLibre.app; id=com.donovanmontoya.operalibre${ASIDE:+-aside}
case $kind in
    simulator)
        # Xcode signs for this Mac alone. It writes the app's rights into a section only the simulator reads; in the signature itself
        # macOS would refuse to start the app, since CarPlay is a right Apple has to grant.
        "${x[@]}" -destination "generic/platform=iOS Simulator" CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= PROVISIONING_PROFILE_SPECIFIER= build
        xcrun simctl install "${SIM:-booted}" "$app"
        case "${5:-}" in roll-call) xcrun simctl launch --console-pty "${SIM:-booted}" $id --roll-call ;; run) xcrun simctl launch --console-pty "${SIM:-booted}" $id ;; esac ;;
    phone)
        "${x[@]}" -destination "generic/platform=iOS" -allowProvisioningUpdates build
        [ -n "${DEVICE:-}" ] || { echo "Built $app. Name a phone in DEVICE to install it."; exit 0; }
        xcrun devicectl device install app --device "$DEVICE" "$app"
        case "${5:-}" in roll-call) xcrun devicectl device process launch --console --terminate-existing --device "$DEVICE" $id --roll-call ;; run) xcrun devicectl device process launch --console --terminate-existing --device "$DEVICE" $id ;; esac ;;
    archive)
        "${x[@]}" -destination "generic/platform=iOS" -allowProvisioningUpdates -archivePath "$out/OperaLibre.xcarchive" archive
        app=$out/OperaLibre.xcarchive/Products/Applications/OperaLibre.app
        # Names the store refuses must not be asked of the system.
        if nm -u "$app/OperaLibre" | grep -E '__ulock_|__getdirentries64'; then echo "error: private names are asked of the system" >&2; exit 1; fi
        # Blood finds this one by its name while the app runs, so it has to survive the archive's strip.
        nm -gU "$app/OperaLibre" | grep -q ' ___ulock_wait$' || { echo "error: the archive lost __ulock_wait: waits would find the system's" >&2; exit 1; } ;;
esac
# The App Store reads these too.
nm -u "$app/OperaLibre" | grep -E '__ulock_|__getdirentries64' && echo "warning: private names are asked of the system"
size "$app/OperaLibre"; du -sh "$app"
