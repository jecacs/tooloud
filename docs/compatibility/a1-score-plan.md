# A1a · Compile a score into A3 playback

A1a prepares a full stopped-state score at one committed revision. It uses the [A3 Rust executor](a3-linear-dispatch.md) and the [A2a synthetic exchange](a2a-dry-first-handoff.md). The input is an immutable project, one command session, an output rate, explicit routes and a stopped device and graph configuration. The [original fixture](../../native/audio-host/fixtures/score_passage.rs) contains a standard open guitar, a two-staff piano and optional synthetic media ranges.

## Play the shared passage

From the repository root with the pinned Rust toolchain and offline dependencies:

```sh
cargo test --locked --offline -p librecompose-audio-host --test score_plan shared_passage -- --exact --nocapture
cargo run --locked --offline --release -p librecompose-audio-host --example score_trace
cargo run --locked --offline --release -p librecompose-audio-host --example score_trace -- 1 44100
```

All intervals are half-open. The passage uses 120 QPM from the start and 96 from quarter 16. The same source note appears once even when both notation and tablature display it.

| Performance quarters | Keys | 48 kHz frames | 44.1 kHz frames |
| --- | --- | --- | --- |
| 0–1 | g1, 64 | 0–24,000 | 0–22,050 |
| 2–3 | 64, 59 | 48,000–72,000 | 44,100–66,150 |
| 4–5 | 60, 64, 48 | 96,000–120,000 | 88,200–110,250 |
| 16–20 | 64 | 384,000–504,000 | 352,800–463,050 |
| 20–21 | 64 | 504,000–534,000 | 463,050–490,613 |
| 31–32 | 64 | 834,000–864,000 | 766,238–793,800 |

The negative control assigns a quarter to every release. Through A3 at 48 kHz it releases the tied note at 414,000, short of the expected 504,000. The settled test reconstructs every span from A3's block and reset records for periods of 64, 127, 256 and 1,024 frames. It checks each subblock's linear playhead and quarter position, release before adjacent attack and exactly one Stop per recipient with all keys and sustain cleared. Changing g1 to fret 2 through CommandService changes its key to 66. Undo returns it to 64 and Redo returns it to 66. A preparation from an earlier revision is refused. The existing A3 600-frame control remains a separate test.

## Compilation and routing

The safe [playback-plan crate](../../crates/playback-plan/src/lib.rs) uses project-core only. It indexes written descriptions once and joins the explicit playback attacks to their source note, event, part and voice. It follows each resolved tie edge on the current form once. The last note's end offset in its occurrence supplies the release position. The core rounds the starts, ends and context anchors from absolute elapsed time. The plan retains the exact note positions, output frames, tied segment identities, instrument assignments and source ranges.

Written tempo and repeat marks produce separate diagnostics. The explicit form and linear tempo map drive playback. Grace events produce a separate unsupported realization diagnostic. Written-position dynamics are indexed by staff and voice. The later written mark applies, with voice precedence at an equal position. The provisional velocities for ppp through fff are 16, 32, 48, 64, 80, 96, 112 and 127. The default is mf. Percussion uses the selected kit's mapping and refuses unmapped attacks. The pitched and fretted keys come from the core sounding pitch. The neutral plan carries velocity and instrument assignment. A3's controlled markers carry channel and key.

Each used part has one explicit destination slot and channel 0–15. Each used source has one slot. Duplicate, missing and unused bindings are errors. A3 requires two distinct nonzero targets on bus 0. The score controller checks each numeric project, session and source identity against its typed counterpart. Clips keep their track, clip and source identities, source sample rate and source range. A3 accepts clips within the score's output frame range at the selected rate, with disjoint output intervals on each recipient.

A performed Dead stroke stops native score compilation with `UnsupportedDeadStroke`. The [desktop preview](articulation-sound.md) has a separate unpitched voice. Strictly overlapping pitched spans on one destination, channel and key form a single hold. The first attack supplies velocity and the latest contributor end supplies release. Each suppressed attack has a diagnostic and the hold retains the stable list of contributors. Simultaneous events preserve source order. Adjacent spans remain separate even at an independently rounded boundary. Explicit sustain switches require a routed channel and unique output frames on that route. Exclusive-end or collapsed transitions are refused. A3 orders releases before sustain-off and reattacks. Terminal reset owns each release that lands at the exclusive end and supplies any remaining sustain-off and one Stop per recipient.

## Stopped-state handoff

The [score adapter](../../native/audio-host/src/score/mod.rs) observes committed revisions and requests single-use tickets. Each ticket captures its exact project snapshot, session, routing, graph and audio-state revisions, target inventory, saved processor state, limits, epoch and rate. The controller issues a fresh process-local generation even for routing changes at the same document revision. The same generation controls admission of the result to Lifecycle and admission of the restored worker acknowledgment. Edit observation, a new selection or cancellation retires earlier tickets. A changed device rate or epoch requires a new compatible owner. Stop and retirement still require the previous worker's return proof. Failed preparations leave the earlier acknowledgment visible as history.

### Written intent at native start

`Ticket::compile` can return an inspectable plan with diagnostics for written tempo marks, repeat marks or grace events. `ScoreLifecycle::start` first checks the ticket's generation. For a current compilation, it refuses the first unsupported diagnostic in compiler order and reports its count as `UnsupportedWrittenTempos`, `UnsupportedRepeatMarks` or `UnsupportedGraceEvents`. The count measures presence, including marks equivalent to the operative step tempo or occurrence form and grace events outside the performed form. `SuppressedAttack` describes a supported hold and can accompany a successful start. Compilation errors such as a performed Dead stroke still occur before the start check.

A refusal consumes that attempt before any new worker is registered, restored or attached. The earlier acknowledgment remains available as history and its replay is rejected. A detached worker still has to return its proof before any supported replacement can start. After the previous worker has retired, the 48 kHz synthetic controls verify that Undo allows a supported start whose A2a worker generation is exactly one greater than the previous worker's generation in the same epoch.

The native score owner also refuses performed bend, note vibrato, tremolo-bar
vibrato, tremolo picking and reachable fretted transitions. The refusal
identifies the affected note, event or transition and follows the checks above.
Harmonic keys and the durations derived for ties, Let ring, Palm mute and
Staccato still reach A3. The A3 attack marker sends the channel and key. Ghost,
accent, heavy accent, tenuto and written dynamics have velocities in the
neutral score plan, but A3 dispatch does not transmit those velocities or
encode playing timbre. The desktop preview retains its separate performance
of these gestures.

### First taken period

A restored score starts at project frame zero on the first period actually taken by its worker. Detached periods, idle polls and offers that expire before the first take leave the score at its origin. A3's fixed-mapping callers still supply their absolute device-to-project mapping during preparation. The score path uses the provisional device interval for stop admission until the first take. It then checks the entire actual interval and applies the earlier of the mapped end and any accepted absolute device stop. A mapping overflow returns the taken slot as silence with `ProcessError::FrameMapping` and terminates that worker's score once.

A successful attachment consumes the pending acknowledgment. Replaying a consumed or older acknowledgment leaves the attached worker eligible for offers, including when the replay supplies a different scanner inventory. A mismatch on the original pending acknowledgment retires the selection and requires a fresh ticket.

The activation controls use a quarter-note F4 at frame zero on recipient Second, channel 9. With 0/0, 1/0, 0/1 and 3/5 detached periods before and after restore, the first device frames are 0, 64, 64 and 512. The project frame is zero each time. The note releases 24,000 frames after that origin and both recipients stop at origin plus 96,000. The separate expired-offer control starts at device 64 after the callback misses the offer at zero. A later missed period reports one gap and playhead progression continues. With the first device period starting at `u64::MAX - 256`, the interval is refused and later offers complete in silence. The representable neighbor stops at `u64::MAX`. Executor controls also cover a first take before the provisional origin and a processor failure in the first taken slice.

The [A3 lowering](../../native/audio-host/src/score/lower.rs) cuts at occurrence and tempo boundaries and uses the occurrence's meter. Exact coincident cuts coalesce. Distinct cuts rounded to the same frame are refused. Every context advances the same project frame axis through repeat-backs or alternate endings. Meter must be explicit, and active tempo anchors must have integer QPM in the A3 range. A beat-anchored clip follows the tempo and an elapsed-time take runs once through repeated music.

## Preparation limits and evidence

The compiler admits at most 65,536 written descriptions and 65,536 performed note occurrences plus clips, including suppressed tie continuations. The preflight also allows up to 65,536 dynamics, grace events, routes and explicit sustain switches, each counted independently. Clip count times source catalog size is capped at 4,194,304 before calling core playback, since the current core searches the catalog for each clip. The compiler indexes its own media join. The validated core permits at most 65,536 occurrence starts and 4,096 tempo changes before the context cut merge. Tie traversal and contributor storage are bounded by the occurrence preflight. The highly tied test has 38,400 attacks and 76,800 written occurrences. It fails before expanding the playback list or tie continuations.

A3's existing preflight validates a capacity-sized half-open window across both targets. The reserve adds one release per distinct attacked key and channel per target, one sustain-off per sustained route and two Stops. A1a caps the result at 2,048 typed Rust markers. The boundary fixture delivers 1,023 ordinary markers and 1,025 reset markers. Adding a sustain-off in the same window requires 2,049 and fails before a new worker starts. The linear score adapter emits explicit sustain switches and A3's existing reset. Arbitrary seek and controller restoration remain future transport work. A future MIDI transport needs its own byte budget and packet overhead checks. At three bytes per channel message, 2,048 such messages would contain 6,144 payload bytes.

The [neutral tests](../../crates/playback-plan/tests/compile.rs) cover transitive overlap, dynamics parity, mapped percussion, transposed clarinet, written intent, tied expansion and refusal cases. The [conformance tests](../../native/audio-host/tests/score_plan.rs) observe alternate endings, repeat-back ties, the tie-free control, pickup, triplets, meter and tempo cuts, both sustain paths and stale worker fencing. The 48 kHz take stays at frame 384,000 after the tempo edit. The beat clip moves from 384,000 to 480,000. Both ranges pass once through the repeated score and use different recipients. The adapter refuses mismatched source rates, overlapping clips on one target, out-of-range placement and invalid context or route inputs.

The [allocation test](../../crates/audio-handoff-process/tests/a1_allocations.rs) uses the calibrated A3 counter around real callback and held-worker calls before and after stopped-state replacement. It checks 845 initial and 939 replacement calls, including a delayed first take in each build. Both builds also check two detached callbacks and a no-offer worker call before attachment. Both sets of callback and held-worker calls record zero allocations, reallocations or frees in release. Preparation and restore have separate allocator counts.

```sh
cargo test --locked --offline -p librecompose-playback-plan
cargo test --locked --offline -p librecompose-audio-host --test score_plan
cargo test --locked --offline -p librecompose-audio-host --test score_plan activation_refuses_unsupported_written_intent_before_worker_registration -- --exact
cargo test --locked --offline -p librecompose-audio-host --test score_plan activation_ -- --nocapture
cargo test --locked --offline --release -p librecompose-playback-plan
cargo test --locked --offline --release -p librecompose-audio-host --test score_plan
cargo test --locked --offline --release -p librecompose-audio-handoff-process --test a1_allocations -- --nocapture
./scripts/doctor.sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
```

## Example measurements

One Linux x86_64 release run per row used 48 kHz, 1,024-frame periods and a 256-frame processor limit. The `score_trace` example times preparation and restore before dispatch, and measures calls around the held worker. It prints and drains the trace after each call.

| Form | Notes / holds / contexts / clips | Neutral record bytes | Prepare / restore, µs | Held calls / total dispatch, µs | Process peak RSS, KiB |
| --- | --- | ---: | ---: | ---: | ---: |
| One pass | 9 / 9 / 8 / 2 | 4,328 | 210 / 10 | 845 / 8,723 | 3,040 |
| Eight passes | 72 / 72 / 64 / 2 | 32,384 | 525 / 9 | 7,408 / 63,657 | 3,044 |

Neutral record bytes count populated records and their nested segment and contributor arrays. Process peak RSS also includes the executable, project, compiled storage, exchange and trace buffer. It is a coarse observation from a fresh process for each row. Timings describe these synthetic runs. After building the release example, repeat the rows with Zsh:

```sh
zsh -fc 'TIMEFMT="peak_rss_kib=%M"; time target/release/examples/score_trace 1 48000'
zsh -fc 'TIMEFMT="peak_rss_kib=%M"; time target/release/examples/score_trace 8 48000'
```

## Remaining A1 work

This checkpoint covers the Linux x86_64 synthetic Rust path. Apple Silicon verification, disk read-ahead, resampling, underrun qualification, incremental range replacement and the native ABI remain open. Real synths, plugin state, device audio and JUCE buffer qualification require their own gates. The package remains in progress.
