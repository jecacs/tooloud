#!/usr/bin/env bash
# Assemble one local Linux no-bundle runtime from an explicit matching pair.
set -euo pipefail
umask 077

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

if [[ $# != 3 ]]; then
  printf 'Usage: %s <too-loud-or-session-stdio> <import-worker> <new-directory>\n' "${0##*/}" >&2
  exit 2
fi
[[ $(uname -s) == Linux ]] || fail 'Local import staging requires Linux.'

host=$1
worker=$2
host_name=${host##*/}
if [[ $host_name != too-loud && $host_name != session-stdio ]]; then
  fail 'Select an explicit too-loud or session-stdio executable.'
fi
[[ ${worker##*/} == import-worker ]] || fail 'Select an explicit import-worker executable.'
for binary in "$host" "$worker"; do
  [[ -f $binary && -x $binary && ! -L $binary ]] || fail "Not a regular executable: $binary"
done

app=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
package=$app/node_modules/@coderline/alphatab
resolved_package=$(CDPATH= cd -- "$package" && pwd -P) || fail 'The locked alphaTab package is unavailable.'
[[ $resolved_package == "$package" ]] || fail 'The local alphaTab package resolves outside its expected directory.'
resource_files=(dist/alphaTab.core.mjs LICENSE LICENSE.header dist/font/Bravura-OFL.txt)
for file in package.json "${resource_files[@]}"; do
  [[ -f $package/$file && -s $package/$file && ! -L $package/$file ]] ||
    fail "Missing regular alphaTab file: $file"
  [[ $(realpath -- "$package/$file") == "$package/$file" ]] ||
    fail "alphaTab file resolves outside its expected location: $file"
done
NODE_OPTIONS= NODE_PATH= node --input-type=module - "$app" "$package" <<'JS'
import { readFileSync } from "node:fs";
const [, , app, packagePath] = process.argv;
const installed = JSON.parse(readFileSync(`${packagePath}/package.json`, "utf8"));
const lock = JSON.parse(readFileSync(`${app}/package-lock.json`, "utf8"));
const locked = lock.packages["node_modules/@coderline/alphatab"];
if (installed.name !== "@coderline/alphatab" ||
    installed.version !== locked?.version ||
    installed.exports?.["./core"]?.import !== "./dist/alphaTab.core.mjs") {
  console.error("The installed alphaTab package does not match the locked reader layout.");
  process.exitCode = 1;
}
JS

requested_parent=$(dirname -- "$3")
parent=$(CDPATH= cd -- "$requested_parent" && pwd -P) || fail 'Choose an existing destination parent.'
[[ $(realpath -s -- "$requested_parent") == "$parent" ]] ||
  fail 'The destination parent must not redirect through a symlink.'
name=$(basename -- "$3")
[[ $name != . && $name != .. && $name != / ]] || fail 'Choose a new stage directory.'
destination=$parent/$name
runtime=$destination/import-runtime
mkdir -- "$destination" || fail 'The stage destination already exists or could not be created.'

clean_partial() {
  local result=$?
  if (( result != 0 )); then
    rm -f -- "$destination/$host_name" "$runtime/import-worker" "$runtime/read-gp.mjs" \
      "$runtime/alphaTab.core.mjs" "$runtime/alphaTab-LICENSE" "$runtime/alphaTab-LICENSE.header" \
      "$runtime/Bravura-OFL.txt"
    rmdir -- "$runtime" "$destination" 2>/dev/null || true
  fi
}
trap clean_partial EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir -- "$runtime"
install -m 700 -- "$host" "$destination/$host_name"
install -m 700 -- "$worker" "$runtime/import-worker"
install -m 600 -- "$app/apps/desktop/import/read-gp.mjs" "$runtime/read-gp.mjs"
install -m 600 -- "$package/dist/alphaTab.core.mjs" "$runtime/alphaTab.core.mjs"
install -m 600 -- "$package/LICENSE" "$runtime/alphaTab-LICENSE"
install -m 600 -- "$package/LICENSE.header" "$runtime/alphaTab-LICENSE.header"
install -m 600 -- "$package/dist/font/Bravura-OFL.txt" "$runtime/Bravura-OFL.txt"
printf 'Staged local Linux executable %s\n' "$destination/$host_name"
