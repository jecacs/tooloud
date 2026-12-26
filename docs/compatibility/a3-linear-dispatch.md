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
cargo test --locked --offline --release -p librecompose-audio-host --test restart
cargo test --locked --offline --release -p librecompose-audio-handoff-process --test a3_allocations
```

The first command selects one case. A2a gives the worker `[1000, 1600)` at 48 kHz. With a capacity of 256 frames and a 120 QPM context at quarter 2, the expected subblocks are `(1000, 256, 2)`, `(1256, 256, 754/375)` and `(1512, 88, 758/375)`. Each destination receives offsets `[0, 255, 255]`, `[0]` and `[87]`, with release before reattack at 1255. Frame 1600 belongs to the next offer. The process example uses the same restart harness as the host suite. The explicit restart command runs all four cases. The custom runner supports `--list` and runs the whole suite for other arguments.

The initial test failed through the real worker with one `(1000, 600)` slice. The settled dispatch suite also rejects a substituted constant playhead and a repeated event at a slice boundary. The successor plays the completed 600-frame predecessor only when lengths match. A 599-frame successor reports `OtherLength` and emits positive zero.

## Dispatch contract

The checked plan is an immutable Rust value. Its descriptor binds project, session and document revision to device epoch and negotiated rate, plan identity, graph and audio-state revisions, processor targets and buses, controlled graph latency and source metadata. A1 supplies ordered, placed changes and events, an exclusive render end, exact context anchors, and source intervals with their rate and identity. The core playback projection supplies attacks and occurrences. It leaves release, instrument routing and source rate to the adapter. Convert each absolute placement once before preparing the plan. Keep source ranges in source frames.

Version 1 accepts two inputs, two outputs and two distinct controlled targets on bus 0. Slice and offer limits are each between 1 and 65,536 frames. Clip ranges on a target must be disjoint, and the source rate must equal the negotiated rate. Context anchors carry integer QPM and exact rational quarter positions. A non-navigation anchor preserves integer playhead continuity and accepts a quarter discrepancy smaller than one frame at the previous tempo, as can arise from independently rounding absolute frame anchors. The new context starts at its supplied quarter position. The event bound is the busiest half-open slice window across both targets plus one release per distinct attacked key, one reset per used sustain channel and two stop markers. The reserve is conservative because a gap can skip planned releases. The controlled processor tracks one down-key state per target, channel and key. Independent voices on the same key require richer routing. Trace storage has its own limit and a drop counter, independent of event delivery.

A2a owns the region, callback, dry capture queue, offer slot, copy to the monitor and exchange status. The host owns the prepared plan and all processing storage, including scratch output and delay memory. A2a's `Given.first` is a monotonic unsigned device frame. The host maps it to a signed prepared frame, then obtains the musical context, including any explicit navigation jump. Each local event offset is relative to the start of its half-open subblock. The A2a sequence can wrap and the numeric generation can recur in a fresh region. Neither substitutes for the position or the opaque worker registration.

The worker reads inputs while it holds the slot, cuts at capacity and context boundaries, then merges event positions and clipped source range starts in local-offset order for the two controlled processors. Releases come before reattacks, and events precede clip ranges at a shared offset. Render end excludes the tail. After success it writes each complete output and gives back the period. After a controlled failure the period is given back with positive zero on every channel and the worker reports a separate error. A2a can report `Played` for that completed silence. The A2a callback independently handles priming, a wrong successor length, a deadline miss and an offer made to an old generation.

An explicit stop or natural render end releases active keys and sustain once per destination and clears both delay lines. When the cutoff equals the exclusive end of an offer, a separate reset at that frame delivers the releases, sustain-off and Stop at local offset zero before the worker completes. Samples, clips and ordinary events stay half-open. A failure at the final offer still completes with its original typed error and whole-period positive zero. An offer after stop preserves that terminal state. The host records a gap before checking the executor’s period size, so a refused offer can still report an observed skipped interval. A skipped device interval releases state at the next available point and seeks the prepared timeline by absolute position. It skips past missed events. The fixture accepts prepared navigation anchors and resumes from a checked position. Reconstruction of missing processor history after an arbitrary seek, gap or process death remains unsupported. The restart example uses a restart point that can rebuild the controlled state. The delay fixture aligns the faster branch once. Graph latency is reported in frames independently of exchange latency and hardware correction.

## Worker lifetime and history

The control side prepares while stopped, then acknowledges the complete current descriptor and registration after restore. A failed restore or stale acknowledgment leaves playback fenced. After a committed document edit the last acknowledged descriptor remains inspectable and the mismatch is visible. The restarted worker does not submit a document operation. A retry of an accepted edit returns its original receipt, including after Undo. A changed retry conflicts, and a fresh stale edit fails before mutation. The single edit, Undo and Redo each advance the document once.

Explicit stop and destruction of the sole control owner both detach the A2a generation. An exchange that already took a snapshot of the previous generation may still post an offer. Output acceptance rechecks the current generation separately. A callback that has already accepted a result can finish, and a worker can continue holding an offer it already took. Owner destruction provides no proof of worker termination.

The local endpoint owns its registration through start and restore. On destruction it withdraws readiness, consumes the real A2a endpoint and deposits the resulting proof in its own registration. An explicit return keeps its proof by value until the caller retires the worker or discards the proof. The control owner can collect deposited proof after detaching, on stop or at the next prepare. A worker that is still live or a return that is still with the caller keeps the registration outstanding. The same region can retire 65 abandoned registrations and process the first period with generation 66.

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
| Gap and stop | A 64-frame gap `[1064, 1128)` crosses a live hold and delayed sample and lands at navigation. Both destinations release and reset once, and the missing event stays skipped. The raw executor also reports the gap when the next 600-frame offer exceeds its 256-frame period capacity. Stopping at 1256 releases both held keys and sustain per destination at local offset zero, including for a period ending exactly there. |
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

The separate monotonic trial uses `Polling` with a 50% same-period deadline, a 48 kHz device thread and a concurrent processing thread. The schedule covers 550 callback periods, including 80 warm-ups. Callback and worker observation storage is reserved before the paced loop. The trial aggregates by workload and frame count after the worker joins. The executor retains bounded trace recording. The worker measurement covers take through complete, with timing capture and trace clearing outside `Executor::run`. A2a starts its deadline at callback entry, excluding scheduled wake-up delay. The callback measurement includes the exchange and any wait.

In this fixture the worker is attached and all periods fit a slot. `NoSlot` happens before publication, so posted offers equal scheduled periods minus `NoSlot`. An offer can be withdrawn before the worker takes it. A worker can also complete after the callback reports a miss. Completion totals describe returned work and do not diagnose a leak.

```sh
cargo test --locked --offline --release -p librecompose-audio-host --test workloads uninstrumented_monotonic_thread_trial -- --exact --nocapture
```

All three consecutive release trials on the corrected source selected one case and passed. Each trial ran separately under the shared test lock. The counts include warm-ups.

| Trial | Scheduled | Posted | Worker completed | Played | Missed | NoSlot | Workload with misses |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 550 | 550 | 550 | 549 | 1 | 0 | variable, 1 frame |
| 2 | 550 | 550 | 550 | 547 | 3 | 0 | variable, 1 frame |
| 3 | 550 | 550 | 550 | 550 | 0 | 0 | None |

The distributions are p50 / p95 / p99 / maximum in nanoseconds. In every row, scheduled equals posted and `NoSlot` is zero. Played equals posted minus misses.

| Trial | Workload | Frames | Posted / returned | Callback | Worker | Missed |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | steady warmup | 256 | 20 / 20 | 7701 / 9720 / 9941 / 9941 | 3630 / 5300 / 6681 / 6681 | 0 |
| 1 | steady | 256 | 200 / 200 | 7410 / 11711 / 13691 / 14321 | 3310 / 7610 / 9630 / 9880 | 0 |
| 1 | variable warmup | 256 | 20 / 20 | 7420 / 8341 / 10151 / 10151 | 3290 / 4890 / 6981 / 6981 | 0 |
| 1 | variable | 1 | 50 / 50 | 2700 / 8320 / 24661 / 24661 | 880 / 2180 / 6900 / 6900 | 1 |
| 1 | variable | 127 | 50 / 50 | 5391 / 9831 / 49842 / 49842 | 2280 / 5240 / 9760 / 9760 | 0 |
| 1 | variable | 128 | 50 / 50 | 5280 / 7971 / 17870 / 17870 | 2190 / 3230 / 5591 / 5591 | 0 |
| 1 | variable | 256 | 50 / 50 | 7180 / 10360 / 12780 / 12780 | 3270 / 5870 / 8910 / 8910 | 0 |
| 1 | burst-256 warmup | 256 | 20 / 20 | 12291 / 24481 / 26401 / 26401 | 6120 / 8341 / 10530 / 10530 | 0 |
| 1 | burst-256 | 256 | 50 / 50 | 6000 / 7450 / 8010 / 8010 | 2701 / 3540 / 3920 / 3920 | 0 |
| 1 | burst-600 warmup | 256 | 20 / 20 | 6051 / 8700 / 8781 / 8781 | 2660 / 5100 / 5711 / 5711 | 0 |
| 1 | burst-600 | 600 | 20 / 20 | 11100 / 12201 / 12670 / 12670 | 5561 / 5840 / 6211 / 6211 | 0 |
| 2 | steady warmup | 256 | 20 / 20 | 6490 / 16511 / 20631 / 20631 | 3470 / 7700 / 11030 / 11030 | 0 |
| 2 | steady | 256 | 200 / 200 | 6670 / 22820 / 42652 / 202758 | 2790 / 7310 / 12901 / 21471 | 0 |
| 2 | variable warmup | 256 | 20 / 20 | 9481 / 17911 / 259049 / 259049 | 4080 / 7130 / 8771 / 8771 | 0 |
| 2 | variable | 1 | 50 / 50 | 2530 / 15760 / 21391 / 21391 | 660 / 6020 / 11460 / 11460 | 3 |
| 2 | variable | 127 | 50 / 50 | 4390 / 15010 / 35461 / 35461 | 1710 / 3020 / 21401 / 21401 | 0 |
| 2 | variable | 128 | 50 / 50 | 3501 / 12220 / 15351 / 15351 | 1460 / 5640 / 7941 / 7941 | 0 |
| 2 | variable | 256 | 50 / 50 | 5570 / 22931 / 37471 / 37471 | 2530 / 10960 / 14480 / 14480 | 0 |
| 2 | burst-256 warmup | 256 | 20 / 20 | 6200 / 10931 / 11891 / 11891 | 3001 / 4930 / 6640 / 6640 | 0 |
| 2 | burst-256 | 256 | 50 / 50 | 5930 / 9210 / 9581 / 9581 | 2830 / 5450 / 6000 / 6000 | 0 |
| 2 | burst-600 warmup | 256 | 20 / 20 | 6370 / 10011 / 10230 / 10230 | 3410 / 5170 / 5780 / 5780 | 0 |
| 2 | burst-600 | 600 | 20 / 20 | 12600 / 16381 / 19040 / 19040 | 7370 / 9080 / 9580 / 9580 | 0 |
| 3 | steady warmup | 256 | 20 / 20 | 8130 / 22651 / 26921 / 26921 | 3610 / 10621 / 13600 / 13600 | 0 |
| 3 | steady | 256 | 200 / 200 | 5410 / 8250 / 9151 / 18090 | 2410 / 3180 / 4210 / 5431 | 0 |
| 3 | variable warmup | 256 | 20 / 20 | 7421 / 18911 / 18981 / 18981 | 3831 / 9961 / 10700 / 10700 | 0 |
| 3 | variable | 1 | 50 / 50 | 2070 / 3610 / 3920 / 3920 | 550 / 1170 / 1450 / 1450 | 0 |
| 3 | variable | 127 | 50 / 50 | 3831 / 5751 / 6531 / 6531 | 1530 / 2390 / 2821 / 2821 | 0 |
| 3 | variable | 128 | 50 / 50 | 3440 / 4061 / 4290 / 4290 | 1440 / 1570 / 1781 / 1781 | 0 |
| 3 | variable | 256 | 50 / 50 | 5090 / 7031 / 9940 / 9940 | 2440 / 3051 / 3300 / 3300 | 0 |
| 3 | burst-256 warmup | 256 | 20 / 20 | 6750 / 13281 / 18281 / 18281 | 2550 / 6470 / 14871 / 14871 | 0 |
| 3 | burst-256 | 256 | 50 / 50 | 5950 / 9181 / 11090 / 11090 | 2520 / 3670 / 4100 / 4100 | 0 |
| 3 | burst-600 warmup | 256 | 20 / 20 | 7000 / 15781 / 18970 / 18970 | 2760 / 5730 / 6480 / 6480 | 0 |
| 3 | burst-600 | 600 | 20 / 20 | 13360 / 24761 / 26061 / 26061 | 6110 / 9520 / 9611 / 9611 | 0 |

On the earlier `f3aca93208dbe927f66bcc5a95f6713593b7cc80` source, one recorded writer trial returned all 550 offers and reported zero misses. Its maxima were 57,172 ns for the callback and 21,131 ns for the worker. A separate development trial returned all 550 offers and missed two at one frame. Another development trial returned all 550 offers and missed 25, including 19 at one frame, four at 127 and two at 128. Its callback maximum was 3,712,728 ns. Six independent release trials of that source observed 4, 1, 0, 0, 0 and 2 misses, all at one frame, with 3,297 completions from 3,300 offers. None of those nine historical trials reported `NoSlot`.

Lock evidence is separate. Source inspection covers the concrete executor and the two A2a local shared-memory endpoints used by the trial. Their held path uses prepared arrays and vector storage, bounded arithmetic and shared-region atomics. Lifecycle readiness locking and scheduling waits are outside this interval. The restricted shell rejected GDB process tracing, so this evidence comes from source inspection. The timing trial uses no active dry capture, device or real plugin. G1 real-time qualification remains open.

## Check the settled branch

CachyOS Linux x86_64, kernel `7.3.9-1-cachyos`, AMD Ryzen 9 5950X, Rust and Cargo 1.100.1. The writer's restricted shell denied the restart worker's region mapping with `EPERM`. The independent process and workspace checks ran successfully on a verified export in an approved local shell. The JUCE probe runs separately against the existing reference checkout. The Rust build needs no reference checkout or registry package.

```sh
./scripts/doctor.sh
flock -w 1800 ../tooloud-linux-assignment ./scripts/check.sh
flock -w 1800 ../tooloud-linux-assignment cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
flock -w 1800 ../tooloud-linux-assignment cargo test --release --locked --offline -p librecompose-audio-handoff --lib -- --ignored --nocapture
cargo test --release --locked --offline -p librecompose-audio-handoff-process --example fault_run
```

At `f3aca93208dbe927f66bcc5a95f6713593b7cc80`, each workspace profile passed 1,116 checks. This includes the 1,078 existing checks, 36 host cases and two A3 allocator tests. The host checks include four process restart and watchdog cases. The four initially ignored A2a walks passed in the separate release run. Both focused fault-accounting tests in the A2a example passed. Formatting, Clippy, rustdoc with warnings denied and the local links and anchors passed. The focused 600-frame and timing commands each selected one case.

The initial independent source review found three dispatch gaps. Regressions now cover the rounded tempo anchor, clip and marker ordering by offset, and the terminal stop across malformed and failed offers. The affected 27 debug cases passed on the reviewer’s separate run, followed by both full workspace profiles on the corrected sources.

At `6c9c32e408486ff64e332413f5b96381dcf5e39e`, the independent debug and release workspace runs each passed 1,135 tests. They included 55 host cases, up from 36, and both allocator cases. The four A2a walks omitted by default passed in their separate release run. Both fault-accounting tests passed. The focused 600-frame dispatch selected one case, and the standalone restart suite passed all four cases. The dispatch example retained the 256, 256 and 88 frame splits and matched 1,200 samples against the clean reference after a held-slot worker exit and reap. The two calibrated allocator cases observed zero operations in 572 measured calls. Formatting, Clippy, rustdoc with warnings denied and the local links and anchors passed.

The independent boundary and return-proof suites passed 15 of 15 and 5 of 5 cases in each profile. On `f3aca93208dbe927f66bcc5a95f6713593b7cc80`, the same suites had nine and three expected failures per profile. A separate observer passed all 72 terminal-boundary combinations in debug and release. On the base, all 36 exact-boundary combinations failed and the 36 inside-cutoff controls passed. Four further local endpoint lifetime cases passed in each profile.

## Next gate

Review the fixture contract with A1's bounded compiler and P1's persisted session. A2b still owns supervisory policy, scanner integration and worker placement. G1 must qualify real-time behavior, lock instrumentation, exchange deadlines and hardware correction with the chosen processes, device and plug-ins. Native Apple Silicon build and runtime evidence remain pending.
