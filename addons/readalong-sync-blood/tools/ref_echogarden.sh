#!/bin/bash
# ref_echogarden.sh ARGS...   runs the installed echogarden (the reference) without a network and with a scratch HOME, whose
# package folder is a link to the owner's, which it then only reads.
A=/srv/operalibre-app/addons/readalong-sync; H="${REF_HOME:-/tmp/opl-align/home}"; mkdir -p "$H/.local/share/echogarden"
[ -e "$H/.local/share/echogarden/packages" ] || ln -s ~/.local/share/echogarden/packages "$H/.local/share/echogarden/packages"
exec "$(dirname "$(readlink -f "$0")")/../../offline.sh" env -i HOME="$H" PATH=$A/node_modules/ffmpeg-static $A/runtime/node $A/node_modules/echogarden/dist/cli/CLILauncher.js "$@" --overwrite
