#!/bin/sh
# Starts the container's command as PUID:PGID (default 1000:1000), so people
# don't have to prepare folder owners before the first start. A container
# started with `--user` already runs unprivileged and is left alone.
set -eu

if [ "$(id -u)" != 0 ]; then
  exec "$@"
fi

uid="${PUID:-1000}"
gid="${PGID:-1000}"
data="${OPERALIBRE_DATA_DIR:-/data}"
library="${OPERALIBRE_LIBRARY:-/audiobooks}"

# The data folder belongs to the server. Docker creates a missing bind-mount
# folder as root, and a moved installation may have another owner.
mkdir -p "$data"
if [ "$(stat -c %u:%g "$data")" != "$uid:$gid" ]; then
  echo "operalibre: giving $data to $uid:$gid" >&2
  chown -R "$uid:$gid" "$data"
fi

# Owners inside an existing library are never changed. Only an empty folder
# that Docker just created as root is handed to the server, so uploads work.
if [ -d "$library" ] && [ "$(stat -c %u "$library")" = 0 ] && [ -z "$(ls -A "$library")" ]; then
  chown "$uid:$gid" "$library"
fi

exec setpriv --reuid="$uid" --regid="$gid" --clear-groups -- "$@"
