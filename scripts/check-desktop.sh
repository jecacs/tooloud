#!/usr/bin/env bash
# Checks everything of the desktop that needs no native WebView: the Rust
# session, the TypeScript packages, their tests against that session and the
# built window. Run `npm ci` once before. See apps/desktop/README.md.
set -euo pipefail
CDPATH= cd -- "$(dirname -- "$0")/.."

export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true

# Inherited Node test filters can silently skip these cases.
NODE_OPTIONS= node apps/desktop/src-tauri/linux/webview.test.mjs

session=apps/desktop/session/Cargo.toml
cargo fmt --manifest-path "$session" --check
cargo clippy --manifest-path "$session" --all-targets --locked -- -D warnings
cargo build --manifest-path "$session" --locked --bins
cargo test --manifest-path "$session" --locked
npm run check

# What the build must carry, and what the page may ask of the native window.
for notice in Bravura-OFL.txt alphaTab-notice.txt licenses.md; do
  [[ -s apps/desktop/dist/$notice ]] || { echo "The build lacks $notice." >&2; exit 1; }
done
[[ $(node -p 'require("./apps/desktop/src-tauri/capabilities/editor.json").permissions.join()') == score ]] ||
  { echo "The page may ask for more than the score." >&2; exit 1; }
node --input-type=module <<'JS'
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const scope = readFileSync("apps/desktop/src-tauri/permissions/score.toml", "utf8");
const commands = JSON.parse(scope.match(/^commands\.allow\s*=\s*(\[[^\]]*\])/m)?.[1] ?? "null");
assert.deepEqual(commands?.sort(), [
  "open", "read", "overview", "submit", "preview", "score_export", "project",
  "import_start", "import_chunk", "import_finish", "import_status", "import_cancel", "import_accept",
].sort());
JS
