# A3 evidence · Dispatch a prepared passage

[Audio plan](../plan/audio.md#a3) · [Device periods](../adr/0007-device-period-handoff.md) · [Architecture](../architecture/09-audio-engine.md#execute-one-device-period)

This branch starts at `b22a21b4513c7734bc3d52cd9614f34b9f6cad7d`. The host is a Linux headless fixture with silent event markers and numerical test buffers. A musician's prepared passage keeps its timing across varying device periods and across a disposable worker restart. Rust owns the only editable project and its Undo and Redo history.

## Run the fixture

Use the pinned Rust 1.100.1 toolchain and a native linker. Run these commands from the application root.

```sh
cargo test --locked --offline -p librecompose-audio-host --test dispatch splits_600_at_256 -- --exact
cargo run --locked --offline --release -p librecompose-audio-host --example dispatch_trace
cargo test --locked --offline -p librecompose-audio-host
cargo test --locked --offline --release -p librecompose-audio-host
cargo test --locked --offline --release -p librecompose-audio-handoff-process --test a3_allocations
```

The first command selects one case. A2a gives the worker `[1000, 1600)` at 48 kHz. With a capacity of 256 frames and a 120 QPM context at quarter 2, the expected subblocks are `(1000, 256, 2)`, `(1256, 256, 754/375)` and `(1512, 88, 758/375)`. Each destination receives offsets `[0, 255, 255]`, `[0]` and `[87]`, with release before reattack at 1255. Frame 1600 belongs to the next offer. The process example uses the same restart harness as the host suite.

The initial test failed through the real worker with one `(1000, 600)` slice. The settled dispatch suite also rejects a substituted constant playhead and a repeated event at a slice boundary. The successor plays the completed 600-frame predecessor only when lengths match. A 599-frame successor reports `OtherLength` and emits positive zero.

## Dispatch contract

The checked plan is an immutable Rust value. Its descriptor binds project, session and document revision to device epoch and negotiated rate, plan identity, graph and audio-state revisions, processor targets and buses, controlled graph latency and source metadata. A1 supplies ordered, placed changes and events, an exclusive render end, exact context anchors, and source intervals with their rate and identity. The core playback projection supplies attacks and occurrences. It leaves release, instrument routing and source rate to the adapter. Convert each absolute placement once before preparing the plan. Keep source ranges in source frames.

Version 1 accepts two inputs, two outputs and two distinct controlled targets on bus 0. Slice and offer limits are each between 1 and 65,536 frames. Clip ranges on a target must be disjoint, and the source rate must equal the negotiated rate. Context anchors carry integer QPM and exact rational quarter positions. A non-navigation anchor preserves integer playhead continuity and accepts a quarter discrepancy smaller than one frame at the previous tempo, as can arise from independently rounding absolute frame anchors. The new context starts at its supplied quarter position. The event bound is the busiest half-open slice window across both targets plus one release per distinct attacked key, one reset per used sustain channel and two stop markers. The reserve is conservative because a gap can skip planned releases. The controlled processor tracks one down-key state per target, channel and key. Independent voices on the same key require richer routing. Trace storage has its own limit and a drop counter, independent of event delivery.

A2a owns the region, callback, dry capture queue, offer slot, copy to the monitor and exchange status. The host owns the prepared plan and all processing storage, including scratch output and delay memory. A2a's `Given.first` is a monotonic unsigned device frame. The host maps it to a signed prepared frame, then obtains the musical context, including any explicit navigation jump. Each local event offset is relative to the start of its half-open subblock. The A2a sequence can wrap and the numeric generation can recur in a fresh region. Neither substitutes for the position or the opaque worker registration.

The worker reads inputs while it holds the slot, cuts at capacity and context boundaries, then merges event positions and clipped source range starts in local-offset order for the two controlled processors. Releases come before reattacks, and events precede clip ranges at a shared offset. Render end excludes the tail. After success it writes each complete output and gives back the period. After a controlled failure the period is given back with positive zero on every channel and the worker reports a separate error. A2a can report `Played` for that completed silence. The A2a callback independently handles priming, a wrong successor length, a deadline miss and an offer made to an old generation.

An explicit stop releases active keys and sustain once per destination and clears delayed state. A refused offer after stop preserves that terminal state. A skipped device interval releases state at the next available point and seeks the prepared timeline by absolute position. It skips past missed events. The fixture accepts prepared navigation anchors and resumes from a checked position. Reconstruction of missing processor history after an arbitrary seek, gap or process death remains unsupported. The restart example uses a restart point that can rebuild the controlled state. The delay fixture aligns the faster branch once. Graph latency is reported in frames independently of exchange latency and hardware correction.

## Worker lifetime and history

The control side prepares while stopped, then acknowledges the complete current descriptor and registration after restore. A failed restore or stale acknowledgment leaves playback fenced. After a committed document edit the last acknowledged descriptor remains inspectable and the mismatch is visible. The restarted worker does not submit a document operation. A retry of an accepted edit returns its original receipt, including after Undo. A changed retry conflicts, and a fresh stale edit fails before mutation. The single edit, Undo and Redo each advance the document once.

A worker that exits with a slot cannot give it back. The disposable process uses `RegionFile`, `WorkerProcess::start` and `from_starter` with fixture configuration fixed at spawn. Worker status travels one way outside held work. Readiness, trace reads and the blocking reap have outer deadlines. The held-exit fixture returns status 73 after taking a slot. The live controls time out or close the status line and exercise forced termination of the owned child. EOF and expiration are observations. Reclamation uses `Gone` from successful reap. The same callback moves forward to device `[2200, 2800)`, explicitly mapped to project `[1000, 1600)`. The test compares normalized events, clip ranges, 1,200 output samples and controlled readback with a clean reference.

## Numerical controls

[Dispatch](../../native/audio-host/tests/dispatch.rs) · [Real project and lifecycle](../../native/audio-host/tests/lifecycle.rs) · [Graph latency](../../native/audio-host/tests/latency.rs) · [Dry backpressure](../../native/audio-host/tests/backpressure.rs)

| Control | Expected observation |
| --- | --- |
| A2a walkthrough | 6,656 numbered dry frames in each exchange mode. |
| JUCE 9.0.7 offline graph probe | 20 exact summed impulse passes. The oversized graph-owned call supplies the same playhead three times. Explicit caller splitting yields `1000, 1256, 1512`. The first explicit slice records one `calloc` and the final one records one `malloc` in the probe’s linked-object wrappers. |
| Core playback | The repeated note attacks at 96,000 and 480,000 at 48 kHz. The take spans `[0, 768000)` once and the linked source `[0, 96000)` appears only at `[480000, 576000)`. Attack precedes the clip at the shared boundary. |
| Core tempo | Quarters 16, 20 and 32 land at 384,000, 504,000 and 864,000 at 48 kHz, and 352,800, 463,050 and 793,800 at 44.1 kHz. 176 QPM at 11/2 rounds to 82,688 at 44.1 kHz. The worker starts the new tempo at that frame and keeps held keys active. |
| Semantic cuts | On `[1000, 1600)` the starts are `1000, 1256, 1300, 1380, 1440` for capacity, tempo, meter and navigation. The exclusive end is 1520 and the tail is positive zero on both channels. A second-slice failure silences the entire period, and the next offer is usable. |
| Gap and stop | A 64-frame gap `[1064, 1128)` crosses a live hold and delayed sample and lands at navigation. Both destinations release and reset once, and the missing event stays skipped. Stopping at 1256 releases both held keys and sustain per destination at local offset zero. |
| Graph delay | Capacities 64, 127, 256 and 1024, each with delays 0, 37, 512, 777 and 0 over 4096 frames. At each marker plus the reported delay the sum is exactly `+0.5`. Every other frame is positive zero. A dirty 777-frame graph is stopped, retired and replaced on the same callback by a zero-latency generation. |
| Dry backpressure | A 128-frame queue admits the first two 64-frame periods, then publishes `[128, 192)` as a gap and ends at 192. With a larger queue a held or late worker leaves every numbered dry frame intact. |

Reproduce the starting controls with the core test and the A2a walkthrough. Run the separate graph probe when the read-only JUCE reference is available.

```sh
cargo test --locked --offline -p librecompose-project-core --test time_and_placement playback::a_repeated_note_attacks_once_per_pass_and_a_take_plays_once -- --exact
cargo run --release --locked --offline -p librecompose-audio-handoff --example walkthrough
TRACE_HEAP=1 CXX=clang++ bash docs/research/probes/run_graph_probe.sh
```

## Held work and timing

The process test's existing Rust allocator rig counts allocation, zeroed allocation, reallocation and free together on the actual processing thread. Each worker first measures five known allocator operations outside the measured interval. The test measures from before real `Worker::take` through `complete`, then checks evidence outside that interval. It covers 562 completed steady, variable, burst and stop periods, plus 10 cold, failure, recovery and replacement periods. It observes zero allocator operations. The exact numerical paths include 20 warm-ups per pattern, then 200 fixed periods, 200 varying periods, 50 bursts of size 256 and 20 bursts of size 600. The four events in each burst use quarter-period offsets.

The separate monotonic trial uses `Polling` with a 50% same-period deadline, a 48 kHz device thread and a concurrent processing thread. The allocation counter and syscall tracing are absent. The executor retains normal bounded trace recording as part of this fixture workload. Clock reads and the timing sample store are outside `Executor::run`. The callback distribution includes the exchange and any wait. The worker distribution measures take through complete for work it received. The schedule covers 80 warm-up and 470 measured offers. A missed deadline can coexist with successful return of the slot.

```sh
cargo test --locked --offline --release -p librecompose-audio-host --test workloads uninstrumented_monotonic_thread_trial -- --exact --nocapture
```

In the settled release trial the worker returned all 550 slots. The callback reported zero missed deadlines and zero `NoSlot` results. The maxima including warm-ups were 57,172 ns for the callback and 21,131 ns for the worker. An earlier development trial with the same schedule observed two misses in 550 offers, both at one frame. The table excludes warm-ups and uses nanoseconds throughout.

| Workload and frames | Offers / returned | Callback p50 / p95 / p99 / max | Worker p50 / p95 / p99 / max | Misses |
| --- | ---: | --- | --- | ---: |
| Steady, 256 | 200 / 200 | 5800 / 15070 / 32761 / 57172 | 2380 / 7260 / 12690 / 14951 | 0 |
| Variable, 1 | 50 / 50 | 2890 / 4400 / 9131 / 9131 | 560 / 990 / 1760 / 1760 | 0 |
| Variable, 127 | 50 / 50 | 4471 / 5981 / 9690 / 9690 | 1500 / 2290 / 4050 / 4050 | 0 |
| Variable, 128 | 50 / 50 | 3470 / 4350 / 6610 / 6610 | 1350 / 1980 / 2970 / 2970 | 0 |
| Variable, 256 | 50 / 50 | 5331 / 20591 / 30481 / 30481 | 2280 / 3770 / 4481 / 4481 | 0 |
| Burst, 256 | 50 / 50 | 5770 / 6600 / 19430 / 19430 | 2370 / 3350 / 9880 / 9880 | 0 |
| Burst, 600 | 20 / 20 | 12830 / 22111 / 28861 / 28861 | 6310 / 11731 / 14191 / 14191 | 0 |

Lock evidence is separate. Source inspection covers the concrete executor and the two A2a local shared-memory endpoints used by the trial. Their held path uses prepared arrays and vector storage, bounded arithmetic and shared-region atomics. Lifecycle readiness locking and scheduling waits are outside this interval. The restricted shell rejected GDB process tracing, so this run has no syscall lock trace or evidence about uncontended lock attempts in other implementations. Real-time qualification remains open.

## Check the settled branch

CachyOS Linux x86_64, kernel `7.3.9-1-cachyos`, AMD Ryzen 9 5950X, Rust and Cargo 1.100.1. The developer shell's local IPC policy rejects the process mapping, so the process gates use the approved local shell. The JUCE probe runs separately against the existing reference checkout. The Rust build needs no reference checkout or registry package.

```sh
./scripts/doctor.sh
flock -w 1800 ../tooloud-linux-assignment ./scripts/check.sh
flock -w 1800 ../tooloud-linux-assignment cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
flock -w 1800 ../tooloud-linux-assignment cargo test --release --locked --offline -p librecompose-audio-handoff --lib -- --ignored --nocapture
cargo test --release --locked --offline -p librecompose-audio-handoff-process --example fault_run
```

Each workspace profile passed 1,116 checks. This includes the 1,078 existing checks, 36 host cases and two A3 allocator tests. The host checks include four process restart and watchdog cases. The four initially ignored A2a walks passed in the separate release run. Both focused fault-accounting tests in the A2a example passed. Formatting, Clippy, rustdoc with warnings denied and the local links and anchors passed. The focused 600-frame and timing commands each selected one case.

The independent source review found three dispatch gaps. Regressions now cover the rounded tempo anchor, clip and marker ordering by offset, and the terminal stop across malformed and failed offers. The affected 27 debug cases passed on the reviewer’s separate run, followed by both full workspace profiles on the corrected sources.

## Next gate

Review the fixture contract with A1's bounded compiler and P1's persisted session. A2b still owns supervisory policy, scanner integration and worker placement. G1 must qualify real-time behavior, lock instrumentation, exchange deadlines and hardware correction with the chosen processes, device and plug-ins. Native Apple Silicon build and runtime evidence remain pending.
