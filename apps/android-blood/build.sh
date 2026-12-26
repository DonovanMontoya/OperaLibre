#!/bin/bash
# build.sh OUT.apk WEB_DIST [arm64-v8a|x86_64|both] [debug]   packs the app with javac, d8 and aapt2 alone, signed with the test lab's key ($ANDROID_LAB, else ~/Android-Test-Lab).
# GIFTS=on switches the gifts on, LIBRO=http://... stands in for Libro.fm,
# TRIP=on makes a check fail when the page shows,
# ROOT=test-root.pem trusts the authority in that file of the app's own folder too, VERSION_CODE and VERSION_NAME set the version. Needs no network, NDK, Gradle or AndroidX. `debug` lets tests look inside the page.
set -e
here=$(cd "$(dirname "$0")" && pwd); out=$(realpath -m "$1"); web=$(realpath "$2"); abis=${3:-arm64-v8a}; [ "$abis" = both ] && abis="arm64-v8a x86_64"
code=${VERSION_CODE:-1030302}; name=${VERSION_NAME:-1.3.4}
command -v blood > /dev/null || { echo "Blood has to be on the PATH." >&2; exit 1; }
lab=${ANDROID_LAB:-$HOME/Android-Test-Lab}
cd "$here"; w=$here/out/$(basename "$out" .apk); rm -rf "$w"; mkdir -p "$w/classes" "$w/lib"
# Both are for tests, and set back whatever happens.
flip() { sed -i -e "s/GIFTS_ON: bool = .*/GIFTS_ON: bool = $1/" -e "s#LIBRO: str = .*#LIBRO: str = \"$2\"#" -e "s#TEST_ROOT: str = .*#TEST_ROOT: str = \"$3\"#" -e "s/TRIPS: bool = .*/TRIPS: bool = $4/" "$here/app/switch.blood"; }
if [ -n "$GIFTS$LIBRO$ROOT$TRIP" ]; then trap 'flip false https://libro.fm "" false' EXIT; flip "$([ "$GIFTS" = on ] && echo true || echo false)" "${LIBRO:-https://libro.fm}" "$ROOT" "$([ "$TRIP" = on ] && echo true || echo false)"; fi
for abi in $abis; do
    [ -f toolchain/out/$abi/libc.so ] && [ toolchain/out/$abi/libc.so -nt toolchain/names-c.txt ] && [ toolchain/out/$abi/support.o -nt toolchain/support.c ] || toolchain/stand-in.sh $abi
    target=aarch64-linux-android; [ $abi = x86_64 ] && target=x86_64-unknown-linux-gnu
    mkdir -p "$w/lib/$abi"
    BLOOD_CC=$here/toolchain/cc-$abi blood build app --emit cdylib --opt s --target $target -o "$w/lib/$abi/liboperalibre.so"
done
# Only now: this also moves the cache folder, and Blood keeps its packages in the usual one.
source "$lab/env.sh"; bt=$ANDROID_HOME/build-tools/36.0.0; jar=$ANDROID_HOME/platforms/android-36/android.jar
javac -source 11 -target 11 -nowarn -Xlint:-options -cp "$jar" -d "$w/classes" app/java/com/operalibre/mobile/*.java
"$bt/d8" --release --min-api 28 --lib "$jar" --output "$w" $(find "$w/classes" -name '*.class')
sed -e "s/VERSION_CODE/$code/; s/VERSION_NAME/$name/" app/AndroidManifest.xml > "$w/AndroidManifest.xml"
[ "$4" = debug ] && sed -i 's/<application/<application android:debuggable="true"/' "$w/AndroidManifest.xml"
"$bt/aapt2" compile --dir app/res -o "$w/res.zip"
mkdir -p "$w/assets"; cp -r "$web" "$w/assets/public"
"$bt/aapt2" link -o "$w/app.zip" -I "$jar" --manifest "$w/AndroidManifest.xml" -A "$w/assets" "$w/res.zip" --auto-add-overlay
cd "$w"; zip -q9 app.zip classes.dex; zip -q0r app.zip lib
"$bt/zipalign" -P 16 -f 4 app.zip aligned.apk
"$bt/apksigner" sign --ks "$ANDROID_LAB_ROOT/user/debug.keystore" --ks-pass pass:android --key-pass pass:android --v4-signing-enabled false --out "$out" aligned.apk
ls -la "$out" lib/*/*.so classes.dex
