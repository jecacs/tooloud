#!/usr/bin/env bash
# Runs a command as if webkit2gtk-4.1 were installed. It needs no root and
# changes nothing outside of its own folder in ~/.cache.
#
# This is a detour. The official step on Arch Linux is one command:
#
#   sudo pacman -S webkit2gtk-4.1
#
# After that, run the same commands without this script. The detour needs
# pacman, bubblewrap 0.11 or later and unprivileged user namespaces. After a
# system update, remove the packages and fetch them again.
#
#   local-webkit.sh fetch [PACKAGE]    get webkit2gtk-4.1 or another package
#   local-webkit.sh run COMMAND ...    run a command that finds them in /usr
#   local-webkit.sh remove             delete all of them
set -euo pipefail

home="${TOO_LOUD_WEBKIT:-${XDG_CACHE_HOME:-$HOME/.cache}/too-loud-s2/webkit}"

# Pacman names the package and the dependencies that this system lacks. It
# also knows the checksum and the signature of each one.
fetch() {
  local list file sum signature address new
  list="$(pacman -Sp --print-format '%f %h %g %l' "${1:-webkit2gtk-4.1}")"
  mkdir -p "$home/roots"
  while read -r file sum signature address; do
    [ -d "$home/roots/$file" ] && continue
    new="$(mktemp --directory "$home/new.XXXXXX")"
    curl --fail --location --silent --show-error --output "$new/$file" "$address"
    echo "$sum  $new/$file" | sha256sum --check
    base64 --decode <<<"$signature" >"$new/$file.sig"
    pacman-key --verify "$new/$file.sig" "$new/$file"
    # Only the files under usr. The install scripts of a package never run.
    mkdir "$new/root"
    bsdtar --extract --file "$new/$file" --directory "$new/root" usr
    mv "$new/root" "$home/roots/$file"
    rm -r "$new"
  done <<<"$list"
}

# WebKitGTK starts its helper processes from a fixed path in /usr/lib. So the
# packages lie over /usr, read-only and only for this command.
run() {
  local root layers=(--overlay-src /usr)
  for root in "$home"/roots/*/usr; do
    layers+=(--overlay-src "$root")
  done
  exec bwrap --dev-bind / / "${layers[@]}" --ro-overlay /usr --die-with-parent -- "$@"
}

command="${1:-help}"
shift || true
case "$command" in
  fetch) fetch "$@" ;;
  run) run "$@" ;;
  remove) rm -rf "${home:?}/roots" "${home:?}"/new.* ;;
  *) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//;p}' "$0" ;;
esac
