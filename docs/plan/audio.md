# Native audio, recording and rendering

[Development plan](../development.md) · [A2a](#a2), [A3](#a3), [A1a](#a1) and [A5a](#a5) have synthetic or headless results on Linux. See [process placement](../architecture/08-processes-and-threads.md), [audio blocks](../architecture/09-audio-engine.md), [recording](../architecture/10-recording-pipeline.md) and [VST3](../architecture/11-plugin-hosting.md). Proposed module paths become build targets only when their first implementation needs them. Record exact source revisions, settings, commands and observed failures with each package.

Apply the [native checks in ADR 0002](../adr/0002-architecture-check.md#engine-ownership-and-callbacks) at the named steps. Use [ADR 0003](../adr/0003-foundations.md#native-boundary) for current ownership and [ADR 0007](../adr/0007-device-period-handoff.md) for the handoff of a device period. A3 fixes the dispatch contract early. Real hardware and plugin qualification follows separately at G1.

## A1

**Compile the supported score into deterministic native playback.**

Prerequisites are M0.5, S1 and the A3 dispatch contract.

[A1a](../compatibility/a1-score-plan.md) uses `crates/playback-plan` and the score adapter in `native/audio-host`. It compiles immutable project projections and exercises stopped playback with a synthetic runtime. A separate `crates/playback-runtime` remains a proposed location if native integration needs it. Keep the score editable through the project core.

**Native start on Linux.** Inspect the [written intent rule](../compatibility/a1-score-plan.md#written-intent-at-native-start) and [stopped handoff tests](../../native/audio-host/tests/score_plan.rs). A current ticket carrying unsupported written tempos, repeats or grace events is refused before a worker can register. A supported revision still needs the old worker’s return proof. Physical playback remains open.

1. Expand supported repeats into bounded performance occurrences. Compile tempo segments, ties, dynamics, sustain, percussion mappings and basic instrument profiles. Preserve source IDs and occurrence IDs. Include per-track clip segments, bounded disk read-ahead, rate conversion and an underrun policy. Prepare replaceable ranges with a generation and one invalidation rule for tempo/repeat changes.
2. Convert absolute musical positions to frames at the negotiated sample rate with one final rounding. Dispatch through half-open blocks and split at prepared capacity, tempo, meter and navigation boundaries. Supply a fresh playhead for each subblock. Verify the [600-frame control](../research/probes/README.md#juce-graph).
3. Prepare event storage away from processing. Order note-off before adjacent reattack. For strictly overlapping equal keys on a single channel, test a merged hold with an explicit lost-attack diagnostic. Include controller restoration and stop events when preflighting the 2,048-message limit in the [reviewed JUCE path](../research/architecture-review.md#playback-and-juce-907).
4. Define a narrow Rust/native event interface with explicit ownership, sizes and lifetimes. Contain panics and exceptions at its boundary. Isolate unsafe exports from the safe Rust core. Use one aggregate Rust static library per native binary, generated headers and version/size/alignment/offset checks. No foreign unwind. Keep callbacks panic-free and guard fallible control entries.

Pass when identical inputs generate identical plans, guitar views produce one attack, ties produce no second attack, and the shared passage reaches frames 384,000, 504,000 and 864,000 at 48 kHz. At each of 44.1 and 48 kHz, blocks of 64/127/256/1024 frames must reconstruct identical absolute event frames for that rate. Density overflow must fail explicitly while preserving required note-offs. Record expected event tables, fixture provenance and callback allocation checks. Keep the runtime independent of the UI and the device.

## A2

**Run an isolated VST3 helper with a supervised lifecycle.**

**A2a** is the handoff of one device period, with a synthetic device, effect and plan. It copies numbered dry input to a bounded queue before DSP. The device callback never invokes plugins. A generation and a number name each offer, a deadline bounds the wait, and silence stands for missing, stale or non-finite output. The buffers are bounded, and no slot is used again while a late worker owns it. A lease ends a take that nobody controls any more.

**State** · Reviewed and [corrected on main](../compatibility/a2a-dry-first-handoff.md#architecture-follow-up) on Linux x86_64. The monitoring decision remains with the owner. The [evidence](../compatibility/a2a-dry-first-handoff.md) covers scripted time, a worker on a thread and a worker in another process that gets killed. [ADR 0007](../adr/0007-device-period-handoff.md) records the decisions. `crates/audio-handoff` holds the rules in safe Rust. `crates/audio-handoff-process` maps the shared memory, starts and reaps a worker process and holds all `unsafe` code. Two things stand in for the product: a mapped file for the shared memory, and polling for the wake-up. [D-01](../development.md#decisions-and-failure-responses) stays open.

Check [JUCE licensing](../../THIRD-PARTY-NOTICES.md#juce-before-integration) before incorporating JUCE into a product target.

**A2b** adds the scanner, test plugin and real host checks below. Prioritize a reproducible native arm64 build of the helper and scanner and the host checks on Apple Silicon. Linux x86_64 builds and runtime checks can proceed in parallel or when a Mac is unavailable. Exercise an intentionally failing processor before real instruments. Test with a C linker and separately provisioned CMake and Ninja outside the IDE.

The input handoff belongs to `crates/audio-handoff`, for a worker on a thread and in a process alike. Proposed ownership of A2b covers `native/audio-host`, which calls that contract through an adapter, a Rust control harness with the real supervisor, and `crates/ipc-protocol` when needed. Pin the native dependency and build configuration after the first successful build.

1. Build helper startup, capability negotiation, shutdown and supervision. Define bounded framing, partial reads, malformed requests, EOF and request deadlines. Separate protocol traffic from plugin stdout.
2. Track session, document, graph, plan, instance and audio-state revisions. Reject incompatible activation. Keep plugin preparation, editors, state capture and retirement on the required owning thread, with processing quiescent for lifecycle changes.
3. Scan each candidate in a child process with a timeout. Preserve metadata for accepted plugins and diagnostics for failed candidates.
4. Load user-installed native Surge XT and one effect. Send eight notes at specified offsets, open and reopen editors, change a preset, capture state and restore into a fresh instance.

Pass when deterministic processor output matches the event table, repeated stop/start leaves no notes or sustain active, and restored state matches the captured configuration. A hanging or crashing scanner must leave the controller usable. Helper loss must invalidate its session and preserve the Rust document. Confirm audible output through an explicitly selected device. Exercise CoreAudio and native VST3 editor windows on Apple Silicon. Record actual plugins, CPU architecture, display backend, compiler and audio route per platform. Retain the discovered class, version, supported parameters, flags and readback behavior for [AI3](ai-studio.md#ai3). A working preset window alone proves no agent control. Use a controlled plugin to test failed state capture, rejected restore and plugin-initiated reload, latency and I/O changes. Repeat during playback in A4 and capture in A5. Keep build and runtime results separate. Mark checks still awaiting evidence as **not run**.

## A3

**Qualify one minimal executor interface before binding the plan or file format.**

The [Linux A3 fixture](../compatibility/a3-linear-dispatch.md) defines the Rust dispatch contract. [A1a](../compatibility/a1-score-plan.md) supplies a compiler and stopped-state score controller. [P1a](../compatibility/p1-saved-score.md) covers provisional document storage. Restoring persisted native sound state, real plugin hosting and hardware qualification remain open.

Needs the A2a synthetic exchange only. Its [worker's side](../compatibility/a2a-dry-first-handoff.md#the-interfaces-for-the-next-packages) is where the executor stands. Events and the playhead reach it with the plan or as an extension of the offer under a new version of the layout. Use deterministic fixtures to extend the A1 plan and its connection to persisted P1 state.

Use a disposable harness under `native/audio-host`. Keep the initial executor linear. A derived Tracktion Edit is excluded. Compare low-level schedulers separately before M2.3 if measured loads justify one.

1. Exercise a preallocated linear chain with direct event delivery against the JUCE reference traces using the same Rust fixture with tempo, media and stable identities.
2. Compare scheduled events, clip placement, plugin state, latency reporting, render boundaries and reconstruction after worker exit. Return engine changes as explicit Rust transactions without a second user history.
3. Test capture queue exhaustion, input delivery during DSP overload, lifecycle threads and scanner configuration. Trace heap use and lock contention during variable-size processing before accepting the realtime path. Include the warmed fixed-size two-branch MIDI case and stop bursts. Check the first block after graph replacement.
4. Record the dispatch ABI, one latency owner, graph description and unresolved gaps. Recheck with the A1 plan and P1 persisted session during integration.

Pass when the fixture executor reproduces the expected session after restart and every accepted mutation has one authoritative history. Lost timing, silent state substitution or independently editable histories fail the candidate. A synthetic queue test cannot certify real recording performance. Preserve comparable fixtures, event traces and build recipes as decision evidence.

## A4

**Play the arrangement through the selected engine and linear mixer.**

Requires A1, A2, A3 and G1 evidence for the selected setup. Prioritize CoreAudio on Apple Silicon for the physical loopback with measured deadlines and a real instrument and effect. Qualify Linux on its own setup. Record input gaps separately from audible monitoring dropouts. Vary DSP load, buffer size, restart and scheduling availability. Fail undocumented gaps or stale output.

Include the desktop worker controller in integration tests. Own transport, device configuration and graph execution in `native/audio-host`, consuming the A1 plan and revision protocol.

1. Implement play, stop, seek, loop and metronome. Define held-note retriggering after seek, controller restoration and note termination at loop boundaries. Supply coherent tempo, meter, PPQ and transport context.
2. Route one instrument and insert chain per part, audio clips, gain, pan, mute and solo to a stereo master. Reject unsupported buses. Use the selected graph compensation once and rebuild latency changes while stopped.
3. Handle device-epoch, rate/block changes and device loss through acknowledged reconfiguration. Maintain one latency map for delayed graph paths, with measured hardware correction separately applied once. Allow live mixer controls. Refuse unsafe edits visibly until range swaps pass loop, held-note and stale-generation tests. Never interrupt capture for an edit. Keep the device counter independent of musical jumps. Derive cursor telemetry from occurrence history and output latency.

Pass when boundary event tests remain sample-correct across callback sizes, synthetic delayed paths align, and stop/seek/loop leave no hanging notes. Stale graph/plan activation must fail. Exercise live controls, editor reopening and reconnect without losing project data. Record xruns, processing times and actual backend. Physical loopback establishes placement error and variance separately from graph latency.

## A5

**Capture and recover a dry take with checked progress.**

[A5a](../compatibility/a5a-checked-writer.md) uses a generator and disposable files in the [standalone capture workspace](../../crates/capture/README.md). The [DSP exit exercise](../compatibility/a5a-checked-writer.md#dry-recording-through-an-effect-process-exit) checks dry input and explicit gaps across a worker replacement on Linux. **A5 live** needs A4 and P1. Prioritize live capture on Apple Silicon with CoreAudio. Before relying on capture, qualify the journal by G3 and verify native permissions on the target platform (G2 on macOS).

The bounded input handoff is in `crates/audio-handoff`, and the writer stands at its [consumer](../compatibility/a2a-dry-first-handoff.md#the-interfaces-for-the-next-packages). The checked media writer and journal belong to `crates/capture`. Keep A5a independent of P1 through an explicit registration and disposition contract. Recovery must wait until the writer has relinquished the take, including when a new desktop opens the same project.

1. Durably register take identity, channels, format, source offsets, project position and latency correction before admitting input, including in an unsaved project. Test interruption before the first progress checkpoint. Copy dry inputs before optional DSP into preallocated bounded buffers.
2. Drain on a writer thread. Use complete channel frames, bounded segments and checked file descriptors. Separate attempted, confirmed and unconfirmed extents. A stalled or zero-progress write must never spin forever. Check write counts, errors, synchronization and close. Advance durable checkpoints only after confirmation and record discontinuities explicitly.
3. Generate distinct synthetic channels. Inject queue exhaustion, slow writes, short writes, disk errors and process exit using expendable data. Recover validated complete frames into new media while preserving the original. Cover interrupted segment rollover and the [closed but unattached take](../research/final-audit.md#take-closure-and-project-attachment).
4. Record two explicitly selected live inputs during arrangement playback. Measure loopback placement and distinguish hardware monitoring from software monitoring.

Pass when synthetic samples, channel identity, frame ranges and recovered timeline position match expectations. A stale nonzero WAV header must not hide a recoverable tail. Write failure must identify an incomplete take without discarding earlier audio. Record queue occupancy, checkpoint loss window and residual alignment error. Qualify segment boundaries beyond 4 GiB and the promised DSP-failure behavior before live use. M3 repeats them at production load with six-input and one-hour tests. A same-process experiment cannot pass a crash-continuity requirement.

[AI6](ai-studio.md#ai6) adds scoped transport actions and durable start deduplication to A5. [AI12](practice.md#ai12) uses a separate volatile practice observer, with no recording or persistence implied. Preserve dry capture priority and test that ending a lesson leaves an active take untouched.

## A6

The [desktop score exporter](../compatibility/score-export.md) already writes local files from the current working score. The work below also needs the studio graph, mix and renderer.

**Export an acknowledged snapshot with aligned stems and master.**

Prerequisites are A4 and P2.

Own rendering and MIDI export alongside `native/audio-host` and `crates/playback-plan`. P2 supplies coherent document, mix and plugin state.

1. Borrow the idle worker exclusively, capture the acknowledged snapshot, prepare offline mode and render the requested interval. Reprepare explicitly for offline processing and ensure clean delay lines. Keep processed auditions and [AI4](ai-studio.md#ai4) measurements local. B2 authorizes dry excerpts only. [AI5](ai-studio.md#ai5) adds a separate qualified processed-data path. Playback or capture in progress returns busy. Restore live preparation and state after success, cancellation or failure.
2. Define stems by routing tap, capture shared paths in one pass where possible, export stems and stereo WAV from one origin, trim common graph delay, preserve requested channels and bound tails. Write temporary output and publish only completed files.
3. Export supported MIDI events with tempo, meter and repeat traversal. Report unsupported performance mappings.
4. Measure sample peak, RMS, integrated loudness and true peak with named algorithms and reference fixtures. Expose silence, clipping and measurement limits explicitly.
5. For [saved version comparison](../adr/0005-project-history.md#reopening-and-comparison), render the same passage from each version's acknowledged sources and sound state. Match audition level separately from delivery gain. Report unavailable comparisons and restore current playback state on every exit.

Pass when deterministic unity paths null within the declared numerical tolerance, stems share exact start frames, sample counts include the stated tail policy, and MIDI events match A1 expectations. Cancelled or failed jobs must leave no successful partial export and release the worker in a usable state. Compare realtime and offline controlled processors, without demanding bit equality from randomized instruments. Record fixture tolerances and metric results. Broader mastering evaluation and platform qualification continue in M3 and M4.
