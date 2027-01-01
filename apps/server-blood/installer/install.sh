#!/usr/bin/env sh
# Installs OperaLibre on macOS and Linux:
#
#   curl -fsSL https://github.com/DonovanMontoya/OperaLibre/releases/latest/download/install.sh | sh
#
# Options go after `sh -s --`, for example `| sh -s -- --dir ~/OperaLibre --yes`; `--help` lists them.
#
# This only fetches the installer for this computer, checks that it is the one this file was made for, and runs it. The
# installer then checks the signature of what it installs. `tools installer` puts the addresses and digests in.
set -eu

from="@FROM@"
sums="
@SUMS@
"
guide="https://donovanmontoya.github.io/OperaLibre/installing-a-release.html"

fail() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

has() { command -v "$1" >/dev/null 2>&1; }

platform() {
  case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux ;;
    MINGW* | MSYS* | CYGWIN*) fail "This installs on macOS and Linux. For Windows see $guide" ;;
    *) fail "OperaLibre has no package for $(uname -s). See $guide" ;;
  esac
  case "$(uname -m)" in
    x86_64 | amd64) kind=x64 ;;
    arm64 | aarch64) kind=arm64 ;;
    *) fail "OperaLibre has no package for this processor ($(uname -m)). See $guide" ;;
  esac
  # A terminal that runs as an Intel program on an Apple chip.
  if [ "$os-$kind" = macos-x64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then kind=arm64; fi
  printf '%s\n' "$os-$kind"
}

fetch() {
  if has curl; then
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 -o "$2" "$1"
  elif has wget; then
    wget -q -O "$2" "$1"
  else
    fail "curl or wget is required."
  fi
}

digest() {
  if has sha256sum; then
    sha256sum <"$1"
  elif has shasum; then
    shasum -a 256 <"$1"
  elif has openssl; then
    openssl dgst -sha256 -r <"$1"
  else
    fail "sha256sum, shasum or openssl is required."
  fi
}

# Everything is in a function, so that nothing runs before the whole file is here.
main() {
  name="operalibre-install-$(platform)"
  sum=$(printf '%s\n' "$sums" | sed -n "s/^\([0-9a-f]\{64\}\)  $name\$/\1/p")
  [ -n "$sum" ] || fail "This release has no installer for this computer ($name). See $guide"

  place=
  trap '[ -z "$place" ] || rm -rf "$place"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM HUP
  # Some computers run nothing from the folder for temporary files.
  for parent in "${TMPDIR:-/tmp}" "${HOME:-}"; do
    [ -n "$parent" ] || continue
    made=$(mktemp -d "${parent%/}/operalibre-install.XXXXXX" 2>/dev/null) || continue
    [ -z "$place" ] || rm -rf "$place"
    place=$made
    printf '#!/bin/sh\n' >"$place/try"
    chmod 700 "$place/try"
    if "$place/try" 2>/dev/null; then break; fi
  done
  [ -n "$place" ] || fail "No folder for temporary files can be written to."

  fetch "$from$name" "$place/$name" || fail "The installer could not be downloaded from $from$name"
  is=$(digest "$place/$name")
  [ "${is%% *}" = "$sum" ] || fail "The installer that was downloaded is not the one this release was made with. Nothing was installed."
  chmod 700 "$place/$name"
  "$place/$name" --help >/dev/null 2>&1 || fail "The installer does not run on this computer. Its system may be too old. See $guide"

  # The installer asks on the terminal itself. What comes in here may be the rest of this file.
  code=0
  "$place/$name" "$@" </dev/null || code=$?
  exit "$code"
}

main "$@"
