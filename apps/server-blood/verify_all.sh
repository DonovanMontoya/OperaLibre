#!/bin/bash
# Build the Blood server and compare it with the Rust one. Scratch data goes in a new directory.
# Usage: [JOBS=3] ./verify_all.sh RUST_SERVER RUST_TAG_ORACLE PATCHED_RUST_SERVER RUST_ALIGN_ORACLE UPDATES_RUST_SERVER LAUNCHER GIFTS_RUST_SERVER RUST_TESTS (see verify_gifts.py, verify_updates.py, verify_make.py, verify_libro.py, verify_follow.py and verify_corpus.py)
set -u; export BLOOD_CPU=generic; cd "$(dirname "$0")"; O=$(mktemp -d /tmp/opl-verify.XXXX); echo "logs in $O"
[ -f shield/lib/libopera_shield.a ] || ./shield/build.sh || exit 1
blood check && blood build operalibre.main -o "$O/server" && blood build tagprobe.main -o "$O/tagprobe" && blood build docprobe.main -o "$O/docprobe" && blood build webprobe.main -o "$O/webprobe" && blood build probe.main -o "$O/probe" && blood build giftprobe.main -o "$O/giftprobe" && blood build followprobe.main -o "$O/followprobe" && for p in installer follow streaming container; do blood build $p.main -o "$O/$p" || exit 1; done && mkdir "$O/rtc" && blood build rtcprobe.main -o "$O/rtc/rtcprobe" || exit 1
python3 verify_tags.py "$O/tagprobe" "$2" "$O/tags" > "$O/tags.log" 2>&1 || bad=1
declare -A job
run() { name=$1; shift; while [ "$(jobs -rp | wc -l)" -ge "${JOBS:-3}" ]; do sleep .2; done; timeout 1500 "$@" > "$O/$name.log" 2>&1 & job[$name]=$!; }
run unit blood test --timeout 120
run accounts python3 -I verify_accounts.py "$1" "$O/server" "$O/accounts"
run safety python3 -W ignore verify_safety.py "$1" "$O/server" "$O/safety"
run hostile python3 -W ignore verify_hostile.py "$1" "$O/server" "$O/hostile"
run storage python3 -W ignore verify_storage.py "$1" "$O/server" "$O/storage"
run library python3 verify_library.py "$1" "$O/server" "$O/tags" "$O/library"
run progress python3 verify_progress.py "$1" "$O/server" "$O/tags" "$O/progress"
run admin python3 verify_admin.py "$1" "$O/server" "$O/admin"
run history python3 verify_history.py "$1" "$O/server" "$O/history"
run year python3 verify_year.py "$1" "$O/server" "$O/year"
run files python3 verify_files.py "$1" "$O/server" "$O/files"
run backup python3 verify_backup.py "$1" "$O/server" "$O/backup"
run cue python3 verify_cue.py "$1" "$O/server" "$O/cue"
run ebooks python3 -W ignore verify_ebooks.py "$1" "$O/server" "$O/ebooks"
run zips python3 -W ignore verify_zips.py "$1" "$O/server" "$O/zips"
run documents python3 -W ignore verify_documents.py "$O/docprobe" "$O/documents"
run shelf python3 verify_shelf.py "$1" "$O/server" "$O/shelf"
run routes python3 verify_routes.py "$1" "$O/server" "$O/routes"
run agents python3 verify_agents.py "$1" "$O/server" "$O/agents"
run audio python3 verify_audio.py "$1" "$O/server" "$O/audio"
run packets python3 verify_packets.py "$1" "$O/server" "$O/packets"
run delivery python3 verify_delivery.py "$1" "$O/server" "$O/delivery"
run libation python3 verify_libation.py "$1" "$O/server" "$O/libation"
run libro python3 verify_libro.py "$3" "$O/server" "$O/libro"
run sync python3 verify_sync.py "$1" "$O/server" "$O/sync" 90
run notes python3 verify_notes.py "$3" "$O/server" "$O/notes"
run legacy python3 verify_legacy.py "$1" "$O/server" "$O/legacy"
run export python3 verify_export.py "$1" "$O/server" "$O/export"
run zones python3 verify_zones.py "$O/probe"
run https python3 verify_https.py "$O/webprobe" "$O/https"
run names unshare -rm python3 verify_names.py "$O/server" "$O/names"
run kept python3 verify_kept.py "$O/server" "$O/kept"
run installer python3 verify_install.py "$O/installer" "$O/install" 120
run streaming python3 verify_streaming.py "$O/streaming" "$O/stream"
run container python3 verify_container.py "$O/container"
run corpus python3 verify_corpus.py "$O/follow" "$8" "$O/corpus" 6
run media python3 -I verify_media.py "$O/server" "$O/media"
for n in "${!job[@]}"; do wait "${job[$n]}" || bad=1; done
# These watch the clock or the processes, so each has the machine to itself.
alone() { name=$1; shift; timeout 1500 "$@" > "$O/$name.log" 2>&1 || bad=1; }
alone crash python3 verify_crash.py "$O/server" "$O/tags" "$O/crash"
alone follow python3 verify_follow.py "$O/followprobe" "$4" "$O/following" 4000
alone serving python3 verify_serving.py "$O/server" "$O/serving"
alone make python3 verify_make.py "$1" "$O/server" "$O/make" 8 "$3"
alone idle python3 verify_idle.py "$1" "$O/server" "$O/idle"
alone updates python3 verify_updates.py "$5" "$O/server" "$O/updates" "$6"
(cd ../launcher-blood && blood build launcher.main -o "$O/launcher") || bad=1
alone switch python3 verify_switch.py "$5" "$O/server" "$O/switch" "$6" "$O/launcher"
# A service does not see /tmp, so this one's folder is elsewhere.
E=$(mktemp -d "$HOME/.cache/opl-service.XXXX"); alone service python3 -W ignore verify_switch_service.py "$5" "$O/server" "$E" "$6"; rm -rf "${E:?}"
alone gifts python3 verify_gifts.py "$7" "$O/server" "$O/giftprobe" "$O/gifts"
# These need a second WebRTC peer: CARGO_TARGET_DIR=build/rustpeer cargo build --offline --release --manifest-path rtctest/rustpeer/Cargo.toml
if [ -x build/rustpeer/release/rustpeer ]; then
  ln -s "$PWD/build/rustpeer" "$O/rtc/rustpeer"; export RTC_BUILD="$O/rtc"
  alone rtc python3 verify_rtc.py "$O/rtcdata"
  alone sending python3 verify_sending.py "$7" "$O/server" "$O/giftprobe" "$O/sending"
  alone giftstop python3 verify_gift_stop.py "$7" "$O/server" "$O/giftprobe" "$O/giftstop"
else echo "build/rustpeer is missing: rtc and sending were not tested" | tee "$O/rtc.log" "$O/giftstop.log" > "$O/sending.log"; bad=1; fi
alone move python3 verify_move.py "$1" "$O/server" "$O/move"
for n in tags kept crash idle unit accounts safety hostile storage admin history year files backup cue ebooks zips documents shelf agents audio packets delivery libation libro follow sync notes legacy export zones serving make updates switch service gifts rtc sending giftstop move https library progress media installer streaming corpus; do echo "== $n: $(grep -vE '^ *$' "$O/$n.log" | tail -1 | cut -c1-200)"; grep -A3 '^FAIL' "$O/$n.log" | cut -c1-500 | head -12; done
exit "${bad:-0}"
