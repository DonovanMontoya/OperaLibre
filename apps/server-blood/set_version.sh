#!/bin/sh
# set_version.sh VERSION: makes the next build that release. Run it before `blood build`, in a copy that is not committed.
set -eu; cd "$(dirname "$0")"; v=${1#v}
printf '%s\n' "$v" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.+-]+)?$' || { echo "$v is not a version" >&2; exit 1; }
sed -E -e "s|(const VERSION: str = \")[^\"]*|\\1$v|" -e "s|(operalibre-blood-server/)[^;]*|\\1$v|" server/version.blood > server/version.new
mv server/version.new server/version.blood
