#!/usr/bin/env bash
# Checks everything of the desktop that needs no native WebView: the Rust
# session, the TypeScript packages, their tests against that session and the
# built window. Run `npm ci` once before. See apps/desktop/README.md.
set -euo pipefail
CDPATH= cd -- "$(dirname -- "$0")/.."

export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true
session=apps/desktop/session/Cargo.toml
cargo fmt --manifest-path "$session" --check
cargo clippy --manifest-path "$session" --all-targets --locked -- -D warnings
cargo test --manifest-path "$session" --locked
npm run check
