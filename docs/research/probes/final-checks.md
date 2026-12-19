# Final audit · evidence and reproduction

19 December 2026 · [Findings and verdicts](../final-audit.md)

Run from the repository root in a disposable Linux workspace. The tests use generated material. The [six reference HEADs](README.md) matched the checked revisions. Host was CachyOS x86_64, Rust 1.100.1, Clang 23.1.7, Node 26.15.0, Python 3.14.10 and SQLite 3.55.0. CLion could not bind its directory-lock socket in this restricted environment. The FFI run used its bundled CMake 4.4.2 and Ninja 1.13.2. No CLion import or debugger session is claimed.

## New checks

```sh
python3 -B docs/research/probes/final_checks.py
```

The [script](final_checks.py) uses the standard library, a C compiler, pthreads, zlib and the unchanged [C journal writer](../independent-audit/probes/recording/journal_probe.c). Verified the synthetic six-channel, 48 kHz PCM24 signal at every frame after recovery. The writer rounds its generated duration up to a 256-frame boundary. Recovered 6,144 frames with zero mismatches. SQLite represents only the project receipt boundary. A child exits at a prescribed point via `_exit`. No power is removed. Scratch was on tmpfs.

| Observation | Result |
|---|---|
| 176 QPM at 11/2 quarters, 44,100 Hz | Exact 165375/2 → 82,688. Rounded period and the decomposed conversion of the resulting ticks both give 82,687. |
| Positive expression width at 192 kHz and offset denominator 2³¹ | 124 bits at 4.6 hours, 128 at 48 hours. The latter exceeds signed i128. |
| Exit after closure or in an uncommitted link transaction | A scan that skips closed takes misses both. Reconciling all registrations makes one offer in each case across two passes with simulated acceptance. |
| Exit after link commit and before response | Zero offers, exactly one receipt. Original file digest unchanged in all three cases. |

**Additional width check.** I reran the [external exp15](../independent-audit/probes/timing/exp15_fine_unit_i128.py) with its original seed and inputs. To repeat, copy that file and its sibling `timeref.py` to scratch, set `peak = over = 0` beside `maxbits = 0` inside the scale loop, add these two counters immediately before the `got` calculation and print `k, peak, over` beside the final print.

```python
peak = max(peak, abs(2*num+den).bit_length())
over += abs(2*num+den) > I128
```

| Exponent k | Comparisons | Peak bits in 2 × num + den | Exceeding signed i128 | Frame mismatches |
|---|---:|---:|---:|---:|
| 0 | 1,785,770 | 66 | 0 | 599,829 |
| 16 | 1,785,155 | 82 | 0 | 3 |
| 32 | 1,786,195 | 98 | 0 | 0 |

Only 26 exact ties occur in the last row. The additional 176 QPM tie is outside that sample. The [other 58,200 checks](../audit-summary-review/probes/own_timing_check.out.txt) contained zero exact ties. Preserve a deterministic tie suite in M0.5.

## Repeated component experiments

| Component and procedure | Observed result and boundary |
|---|---|
| [Graph probe](README.md#juce-graph), `TRACE_HEAP=1 CXX=clang++ bash docs/research/probes/run_graph_probe.sh` | 20 exact sums. Observed 1000/1000/1000 versus 1000/1256/1512 sample positions. Wrapped allocator calls on the first and final explicit chunks. Offline synthetic nodes only. |
| [Realtime allocation probe](../independent-audit/probes/realtime-juce/rt_alloc_probe.cpp), selected scenarios below | With warmup, fixed 256 × 200 control had no observed allocator calls. MIDI fan-out 256 × 50 produced 50 reallocations and 50 frees. Oversized 600 × 20 had 39 malloc, 40 realloc and 80 free calls. Call stacks passed through graph processing. This instrumentation counts calls and includes the feed loop. |
| [Original alphaTab test](README.md#notation), then `node musicxml_semantics.mjs "$CORE"` and `node alphatab-model-probe.mjs "$CORE"` in the external import and domain probe directories | Used the integrity-checked 1.9.0 core module. All six smoke checks passed. Both new outputs matched the retained [XML results](../independent-audit/probes/import/musicxml_semantics.out.jsonl) and [domain results](../independent-audit/probes/domain/alphatab-model-probe.log) byte for byte. These are selected examples in Node, with no GUI. |
| [Rust MCP mock](../independent-audit/probes/mcp/README.md), scratch copy, `cargo build --offline --locked --release -j4`, negotiate, idempotency, conflict, scope, cancel, audio 100000 | Initialize reported 2025-11-25 and discovery 2026-07-28. A lost reply replayed tx-2 across reconnect. Reuse with changed arguments failed. Revoked replay was denied. Unrelated-edit result 0/20 global versus 20/20 regional. Decoded 100,000 bytes. The mock build emitted warnings. No model or real desktop participated. |
| [FFI exp1](../independent-audit/probes/ffi/exp1-boundary), scratch copy, release Rust and debug C++ host, only `layout`, `sum`, `panic_guarded` | ABI 1, size/alignment 16/8. Sum 60, poison −1, null span −2, guarded panic −1. Default panic hook emitted text. No unguarded abort, realtime guarantee or macOS run. |

For the targeted Linux allocation trace, build against the same JUCE modules as the project graph probe. In a scratch copy of the external probe keep only its `fixed-256`, `midi-fanout-2-nodes` and `midi-fanout-2-nodes-oversize-600` scenario calls in the entry point, with 20 warmup calls of 256 frames. The run used Clang with `-std=c++17 -O2 -g -fno-omit-frame-pointer -DNDEBUG`, headless JUCE with VST3 disabled, and the probe's own allocator interposition. Do not mix it with the original probe's linker wrappers. No device module or scheduling changes were needed.

Everything else cited from the external reports is retained evidence or source inspection. In particular, this pass did not rerun Tracktion, fault-injected VST3s, the large-file matrix, realtime scheduling, physical loopback or power-loss tests.
