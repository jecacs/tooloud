#!/usr/bin/env bash
# Offline checks for a provisioned development checkout.
set -euo pipefail

usage() {
  printf 'Usage: %s [--chrome] [--native]\n' "${0##*/}"
  printf '%s\n' 'Runs the common, desktop session, storage and capture checks.' \
    'Add --chrome for the full mounted Chrome suite.' \
    'Add --native for the Tauri build and host tests with the system WebView.'
}

chrome=false
native=false
for flag in "$@"; do
  case "$flag" in
    --chrome) chrome=true ;;
    --native) native=true ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'Unknown option: %s\n' "$flag" >&2; usage >&2; exit 2 ;;
  esac
done

CDPATH= cd -- "$(dirname -- "$0")/.."
export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true
export npm_config_offline=true NPM_CONFIG_UPDATE_NOTIFIER=false

run() {
  local label=$1 result
  shift
  printf '\nRUN %s\n' "$label"
  if "$@"; then
    printf 'PASS %s\n' "$label"
  else
    result=$?
    printf 'FAIL %s (exit %d)\n' "$label" "$result" >&2
    exit "$result"
  fi
}

if "$native"; then
  case "$(uname -s)" in
    Linux|Darwin) ;;
    *) printf 'FAIL native host prerequisite: Linux or macOS required\n' >&2; exit 1 ;;
  esac
else
  printf 'SKIP native host build and tests (use --native)\n'
fi
if ! "$chrome"; then
  printf 'SKIP mounted Chrome suite (use --chrome)\n'
fi
printf '%s\n' 'SKIP normally ignored fixtures (see individual package instructions)' \
  'SKIP native window interaction, physical devices and distribution qualification (separate checks)'

run 'common Rust workspace' bash scripts/check.sh
for manifest in crates/project-io/Cargo.toml crates/capture/Cargo.toml; do
  run "$manifest format" cargo fmt --manifest-path "$manifest" --all --check
  run "$manifest Clippy" cargo clippy --manifest-path "$manifest" --all-targets --locked --offline -- -D warnings
  run "$manifest tests" cargo test --manifest-path "$manifest" --locked --offline
done
run 'desktop session, TypeScript and assets' bash scripts/check-desktop.sh
if "$chrome"; then
  run 'mounted Chrome suite' npm run test:chrome
fi
if "$native"; then
  manifest=apps/desktop/src-tauri/Cargo.toml
  run "$manifest format" cargo fmt --manifest-path "$manifest" --check
  run "$manifest release build" cargo build --manifest-path "$manifest" --release --locked --offline --bin too-loud
  run "$manifest release host tests" cargo test --manifest-path "$manifest" --release --locked --offline --lib
  run "$manifest release Clippy" cargo clippy --manifest-path "$manifest" --release --all-targets --locked --offline -- -D warnings
fi
