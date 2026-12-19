# MCP probe (audit 09, AI and MCP)

`rmcp-probe/` — a mock "desktop authority + bridge" MCP server (`src/bin/lc_server.rs`) and a
scenario-driving client (`src/bin/lc_client.rs`), both on rmcp 3.15.0 over stdio. Synthetic data
only: no DAW, no audio device, no model, no user files. Results are discussed in
`../../ai-and-mcp.md`, section 10 (X1–X6).

Build and run (Linux, rustc 1.100.1; copy the directory to a scratch location first):

    cargo build --release -j 6
    mkdir -p run
    export LC_SERVER_BIN=$PWD/target/release/lc_server LC_DIR=$PWD/run
    target/release/lc_client negotiate     # X6, writes wire-*.jsonl captures
    target/release/lc_client idempotency   # X1 (wire capture wire-idem.*)
    target/release/lc_client conflict      # X2
    target/release/lc_client scope         # X3
    target/release/lc_client cancel        # X4
    for n in 100000 1000000 5000000 10000000 12000000 12500000 12580000 12600000 13000000 15000000 20000000; do
      target/release/lc_client audio $n; done   # X5

`logs/` holds the outputs of the audit run on 2026-12-18 (`*.log` are JSON lines, `*.stderr`
server diagnostics, `wire-*.jsonl` raw stdio traffic, `build-deps.log` the first dependency build).
