#!/bin/bash
# library.sh TARGET OUT   builds the iPhone app's static library here, where Apple's libtool is missing: a stand-in in a file system of
# this command's own takes the parts it is handed. OUT gets the parts, and macho.py reads them. Links nothing. Run it through run.sh.
set -e -o pipefail
cd "$(dirname "$0")/.."; rm -rf "$2"; mkdir -p "$2" out/sdk-stand-in/usr/lib; out=$(cd "$2" && pwd)
echo '{"Version":"26.0","CanonicalName":"iphoneos26.0"}' > out/sdk-stand-in/SDKSettings.json
export BLOOD_IOS_SDK=$PWD/out/sdk-stand-in BLOOD_IOS_SIMULATOR_SDK=$PWD/out/sdk-stand-in OUT=$out TARGET=$1
own=$(mktemp -d /tmp/opl-XXXX); export own; mkdir "$own/up" "$own/work"
cat > "$own/up/libtool" <<'S'
#!/bin/bash
echo "$@" > "$OUT/asked.txt"
while [ $# -gt 0 ]; do case $1 in -o) shift; to=$1 ;; -filelist) shift; while read -r f; do all+=("${f%%,*}"); done < "$1" ;; *.o|*.a) all+=("$1") ;; esac; shift; done
i=0; for f in "${all[@]}"; do i=$((i + 1)); cp "$f" "$OUT/$i-$(basename "$f")"; done; ar qcS "$to" "${all[@]}"
S
chmod +x "$own/up/libtool"
unshare -Urm bash -c 'mount -t overlay overlay -o "lowerdir=/usr/bin,upperdir=$own/up,workdir=$own/work" /usr/bin && exec blood build phone/app --emit staticlib --target "$TARGET" --opt s --emit-header "$OUT/blood.h" -o "$OUT/libopera.a"'
python3 tools/macho.py "$out"
# The way in fits the header.
cc -fsyntax-only -Wall -Wextra -Werror -I"$out" phone/swift/held.c
