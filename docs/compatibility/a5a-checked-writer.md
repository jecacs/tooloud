# A5a · Recovering a dry take after the writer exits

[Run the example](../../crates/capture/README.md) · [Recording](../architecture/10-recording-pipeline.md#a5a-writer) · [Recovery](../architecture/13-storage-and-recovery.md#a5a-test-store) · [A2a](a2a-dry-first-handoff.md#the-interfaces-for-the-next-packages) · [A5](../plan/audio.md#a5) · [P1](../plan/project-and-mcp.md#p1)

## Dry recording through an effect process exit

**Linux x86_64, 27 December 2026.** The [explicit process checks](../../crates/capture/README.md#checked-take-across-a-dsp-process-exit) run the checked writer on the same handoff as two successive synthetic effect processes. The first leaves an offer unfinished. After verifying the exit, the fixture attaches its successor. At 48 kHz it presents six 256-frame periods, starting at device frame 1,024. The sixth period closes the take. The [test](../../crates/capture/src/writer/dsp_continuity.rs) checks every wet sample, recovered dry frame and placement against the generated inputs.

| Dry queue capacity | Verified dry frames | Device gap | Recovered state |
|---:|---:|---|---|
| 1,024 frames | 1,280 | None | Complete |
| 512 frames | 1,024 | 1,792 through 2,047 inclusive | Closed with a gap |

Both runs have three silent wet periods, or 768 frames. In the shorter queue the successor processes the same period that the dry writer misses. The writer records that gap explicitly. Recovery exposes the missing interval and packs the verified frames contiguously.

The ordinary test command skips the five process tests. Build the matching helper and use the exact selectors linked above in both profiles. The checks include an interrupted schedule, an expired writer hold and simulated failures to reserve a reaper or duplicate its watchdog socket. A failed hold bars replacement. The fixture reclaims a registration only after reaping an owned child or proving startup created no child. On disputed custody the fixture retains the original directory. Separate [directory-limit controls](../../crates/capture/README.md#full-directory-limits) exercise the storage boundary.

These results cover generated input, a test-only mapped region and local files. Live capture, hardware alignment, real plugins and power-loss durability need separate qualification.

**Original Linux checkpoint, 25 December 2026.** Branch `a5a-checked-writer` starts at `b22a21b4513c7734bc3d52cd9614f34b9f6cad7d` with A2a and AI1. The [capture workspace](../../crates/capture/Cargo.toml) builds separately against the existing A2a crate. The outer manifest, lock, callback and consumer are unchanged. Only generated frame counters and finite sample patterns enter these experiments.

## First proof

From the repository root with Rust 1.100.1, a native linker and the locked crates cached, run

```sh
export RUSTUP_AUTO_INSTALL=0 CARGO_BUILD_JOBS=6 TMPDIR=/tmp
m=crates/capture/Cargo.toml
cargo run --manifest-path "$m" --locked --offline --release --example recover_take
cargo test --manifest-path "$m" --locked --offline --test recovery closed_take_is_offered_once -- --exact --nocapture
```

The [example](../../crates/capture/examples/recover_take.rs) exercises normal close and reopen. The [process test](../../crates/capture/tests/recovery.rs) lets the writer reach the synchronized close marker, defers a competing scan, then interrupts the child before attachment. A different process opens the same store. An open-only control missed this closed take and failed the pending-offer assertion. Scanning every registration recovered it. Acceptance committed operation 31 at decision generation 1. A rescan and the identical retry returned the same attachment receipt. The test compares the originals byte for byte and checks that there is exactly one recovered file.

| Observation | Result |
|---|---|
| Input | Six synthetic channels at 48 kHz, period 256, marker `8 × device frame + zero-based channel + 1`. The selection is `[1, 0]`. |
| Admission | Four periods pass before arm. Periods 4 through 29 fill the held queue with 6,656 frames. The closing callback reports no take. End is `Stopped` at 7,680. |
| Files | 13 full segments of 512 frames, 12 rollovers, zero gaps and zero unverified bytes. The recovered WAV has 53,248 payload bytes. |
| Bit comparison | All pairs from `[8194, 8193]` through `[61434, 61433]` match. An additional independent libsndfile 1.2.2 read of the example decoded all 6,656 pairs with zero mismatches. |
| Coordinates | Device `[1024, 7680)`, source and recovered file `[0, 6656)`, project `[47904, 54560)`. With a 256-frame source offset the same file maps to source `[256, 6912)` and project `[48160, 54816)`. |

The [registration](../../crates/capture/src/lib.rs) carries saved or unsaved lineage, distinct take and source IDs, device epoch, rate, ordered input indices, format, segment limit and placement. If the actual first frame is D, source frame at d is S + (d − D), where S is the initial source offset. Project frame is A + L + source frame, with A = 48,000 at source zero and L = −96. Both clocks are 48 kHz. The [placement controls](../../crates/capture/tests/placement.rs) cover negative project frames, checked source arithmetic and signed narrowing. The synthetic residual is zero frames. No physical latency or graph correction was measured.

## Admission and shutdown

The [recorder](../../crates/capture/src/writer.rs) prepares the A2a endpoints. The recorder owns the original callback and lends access to its period method. The `Store` constructor binds the existing private root once, including relative and symlink spellings. A failed binding stays an error and does not acquire custody. A nonblocking, exclusive lock on the stable `.capture.lock` inode serializes the whole fixture store, including scans and decisions. The take directory, canonical registration and separate source reservation must be synchronized before arming new input. An ID already reserved by an interrupted request cannot silently start a new take.

A writer thread owns the consumer across takes. It checks `Began` against the registration and confirms the actual origin before writing samples. It consumes positive reads of up to 4,096 frames, copies the borrowed interleaved bits before the next read and accounts in complete frames. The callback never executes a hook or file operation. Control and writer share control access outside the callback. A writer fault requests Stop, suspends further media acknowledgments and accounts for discarded input through the real end. A known capacity limit also accounts for the discarded suffix. At most one frame is dequeued to establish that input was excluded at the cutoff. The writer releases a started take once after finalization or checked abandonment. Collection timeout leaves the writer in charge. Dropping the recorder closes the device and joins the writer.

An empty read alone means no news. A failed arm, acknowledged cancellation or proven device quiescence before start can terminate a registration without a consumer event. A started take drains to `Ended` or `Interrupted`, including when the start won a cancellation race. An unresolved refused tail reports the last accepted device position without claiming an extent for rejected input. The writer preserves prior checked ranges and leaves that journal without a close record. A missing terminal marker remains interrupted. An explicit no-verified-data outcome carries the evidence even when no complete range survived.

## Files and confirmation

The [disk adapter](../../crates/capture/src/disk.rs) uses immutable record names under `take-<decimal ID>`. Each record starts with `A5AR`, little-endian version 1, payload length and CRC32 as three 32-bit words. Its typed JSON payload is bounded to 1 MiB. The first progress record `p-0` establishes the origin or cancellation. Subsequent records bind sequence, take, source, registration checksum and previous record checksum. A media range binds device start, number of frames, segment, frame offset, byte count and payload CRC. A gap advances the device and source coordinates without adding samples. The close record binds the exclusive end and reason.

The [writer](../../crates/capture/src/media/writer.rs) creates each `s-<index>.wav` once. The [fixed WAV layout](../../crates/capture/src/media/wav.rs) has a 12-byte RIFF/WAVE prefix, a 16-byte `fmt ` payload (tag 3), a four-byte `fact` frame count and `data` at byte 48. Samples start at byte 56. The fixture accepts 1–16 distinct inputs and 1–1,048,576 frames per segment. Header sizes use checked RIFF arithmetic, including the 48-byte overhead in the RIFF size. A single recovered WAV must fit too. The six-channel boundary test accepts 178,956,968 frames and rejects one more without allocating a multi-gigabyte file. The fixture caps progress at 65,536 records per take and admits up to 32 takes so a single scan can return every extent map in bounded memory.

The consumer read size only controls transfer. The ordinary writer combines contiguous reads into one checked range of at most 4,096 frames, capped by the remaining segment capacity and representable file and timeline boundaries. A gap takes one progress record and consumes device, source and project time. It adds no packed samples. The writer flushes known preceding data before a gap or terminal event. A process exit can leave one aggregate without a checked checkpoint, at most 4,096 frames or about 85.3 ms at 48 kHz, in addition to samples still in the pre-existing queue or device period. Original partial writes stay in their segments.

A contiguous take has 65,534 Audio or Gap slots after reserving Origin and a terminal slot. Divide those slots by the number of checkpoints per complete segment, then count the frames in any remaining partial segment. The checked capacity also applies the recovered RIFF byte and frame limits and the source, project and actual device coordinate headroom. See [the fixture capacity entry point](../../crates/capture/README.md#a5a--recover-a-dry-take). A zero-room read observation distinguishes an ordinary end at the exact limit from excluded input. If capacity excludes input, the writer requests Stop, reports the checked boundary and seals the segment. Recovery keeps the existing interrupted status and the confirmed prefix. An ordinary end at the exact boundary can still use its reserved Closed record.

1. Account for attempted frames and actual payload bytes separately. Positive short writes advance only by the returned count. Zero progress fails immediately. At most eight interruptions are retried per transfer.
2. Sync complete media and confirm a new segment's directory entry. Count those frames separately from journal-confirmed frames. Rollover checks length, writes the final header, syncs and checks descriptor close before proceeding.
3. Write each complete record to a fresh `.staged-` name. Sync and check close, then publish by a hard link that cannot replace an existing name. Remove the staging name and sync the directory before acknowledgment. A staged record never establishes a commit. A visible publication with failed directory sync or lost reply leaves the result unknown.
4. Under fresh custody the [scanner](../../crates/capture/src/media/scan.rs) rechecks identities, order, coordinate limits, chunk layout, exact byte ranges and checksums. It re-establishes synchronization of surviving dependencies and records before confirming them. Failed synchronization leaves uncertainty. A torn last record cannot advance the prefix. Unverified byte intervals remain in the originals. Variable header lengths alone can neither truncate verified audio nor confirm a physical tail.
5. The [disposition store](../../crates/capture/src/recovery.rs) publishes a fresh recovered WAV with a stable generation and digest. Its extent map distinguishes original source coordinates from packed file frames. The store revalidates the offer and readable media under the same lock before deciding. Record `d-1` commits attachment, explicit unplacement or discard together with the receipt. An Undo at `d-2` names the initial attachment and leaves the source unplaced. A retry of the original operation returns its own receipt. A changed operation with the same accepted ID conflicts.

For pending recovery, a damaged derived WAV may be bypassed by up to four numbered siblings of the same journal generation and digest. The scanner verifies and reuses an existing candidate before publishing another. Original media and damaged derivatives remain in place. A decision on an alternate explicitly records its index and replays only that copy. Ordinary decisions that select the canonical recovered WAV retain the original encoding. A full-copy decision can select the same filename and still carries an extended selection. The previous fixture reader reopened and replayed the ordinary decision and refused the alternate, salvage and full-copy decisions. The cross-version check left the fixture files byte-identical.

Pending recovery can advance through checked journal records even when one original media payload is positively unavailable. It reports known missing Audio ranges with their journal ordinals, and preserves both the following healthy ranges and the original device gaps. The recovered file packs verified samples without filling device-time gaps. Hard errors and uncertain synchronization remain visible. A committed extended selection pins its precise omissions and the verified media name. A full-copy decision requires the exact complete recovered copy to verify again against the closed structural journal. A partial selection checks the previously admitted originals and the exact selected artifact. Older fixtures retain their verified-prefix decisions. New salvage selections and observations are checked against the one-MiB decision payload limit before returning an offer or publishing its media. Each generation's alternate limit covers all selections together.

The source reservation is an independent checked record of take, lineage and source ID. It supplements the registration only for arming. Checksum damage to a prior registration can leave its source reserved by the verified counterpart. A damaged legacy registration without a valid witness, conflicting identities and unresolved I/O block registration of a new source. An intact legacy registration remains readable. A source reservation cannot recover audio or authorize a placement.

The pinned dependencies are local to this workspace. The safe owned-descriptor close in nix 0.32.0 (MIT, default features disabled) permits checking the OS result exactly once. Serde 1.0.230 with derive and serde_json 1.0.157 provide typed, inspectable records. crc32fast 1.5.6 detects accidental damage in records and media. These three crates offer MIT or Apache-2.0 terms. They add registry sources and build-time derive machinery to the offline cache. The [lockfile](../../crates/capture/Cargo.lock) fixes the transitive versions. CRC detects accidental changes and provides no authentication. Use only a trusted, private fixture root on a local filesystem supporting locks, hard links and directory sync.

## Process exits and recovery

The [supervisor](../../crates/capture/tests/recovery/process.rs) and [cut schedules](../../crates/capture/tests/recovery/matrix.rs) use a private directory per fixture. Each child identifies the exact cut with a complete witness, waits for the parent and exits with status 78 without normal cleanup. The parent checks the status and reaps the child. Ordinary success cases exit with status 0. The barriers and child deadlines are 20 seconds. Only the test supervisor can terminate its disposable child.

| Cut or control | Recovered frames and retained evidence |
|---|---|
| Registration confirmed before first callback | No verified data, no invented origin, interrupted registration |
| First range staged | Origin 1,024, no verified data, bytes `[56, 2104)` unverified in segment 0 |
| Second range staged, or its published record truncated to 17 bytes | Device `[1024, 1280)`, 256 frames. Segment 0 bytes `[2104, 4152)` remain unverified. A torn record reports damage at sequence 2. |
| Second range visible before directory sync | Reconciliation verifies `[1024, 1536)`, 512 frames. Without successful resynchronization the result stays unknown. |
| Immediately before and after the first segment seal | 512 verified frames on either side despite header counts of 0 and 512. The 6,144 frames beyond the checkpoint were still in flight, a 128 ms window. |
| First range in segment 1 staged or visible | 512 or 768 frames respectively. In the first case segment 1 retains unverified bytes `[56, 2104)`. |
| Stale 16,384-frame header over 48,000 physical frames | All 48,000 frames recover when all ranges are journaled. With only 16,384 confirmed, only `[0, 16384)` recovers. Segment 0 bytes `[131128, 384056)` stay unverified. |
| Signed finite fractions and zero | All 512 stereo frames match the literal bit patterns for −0.375, +0.125, −0.0 and +0.0. |
| Sparse tail | A 4,294,967,296-byte unverified suffix stays untouched. Two stereo frames recover into a 72-byte file. |

In the stale-tail fixture, the writer had staged a checkpoint at 20,480 frames. The test injected the remaining physical suffix and the obsolete length fields before exit. That fixture held back all consumer reads until 48,000 frames had been admitted into a 65,536-frame queue. Its peak was 48,000 with no drops. The largest observed distance from the last acknowledged checkpoint to the end of admitted input was **31,616 frames, 658.667 ms**. The second-range cuts used a 6,656-frame peak with 6,400 frames since acknowledgment, 133.333 ms. These are deliberately forced device-frame distances. They give no real-time guarantee for a storage device.

The [decision tests](../../crates/capture/tests/decisions.rs) exercise two existing offers, attachment against discard in either order, competing Undo operations, explicit unplacement, changed intent and exact retries. While publication holds custody a competitor gets `Busy`. After release, revalidation rejects a stale change. An invalid adjacent registration remains untouched while a healthy take recovers. An unreadable existing decision can prevent confirming that a new operation ID is free. The fixture checks up to two decisions per take under the store lock.

| Exit point | Offers across two scans, accepting the first possible offer | Receipts before Undo |
|---|---:|---:|
| After checked close before attachment | 1 | 1 |
| With a synchronized decision staged before linking | 1 | 1 |
| After the attachment commit before the reply | 0 | 1 |

A lost recovered-file acknowledgment reuses the same verified file. A lost decision acknowledgment returns its existing receipt after resynchronization. An exact accepted retry after Undo leaves the current disposition unplaced. A corrupted recovered file or an alias of original media cannot pass acceptance.

An I/O error during the first verification after linking leaves the recovered WAV's confirmation unknown. A fresh scan can verify that same file and issue a pending offer. The regression forces an open failure at this boundary, then checks the specific I/O error on an existing WAV and verifies reuse with the same inode and exact bytes once access returns. The journals and original media stay intact throughout.

### Review corrections

Independent review identified a difference between the evidence observed at acceptance and the result of a later inspection. With the verified audio unchanged, a longer unverified suffix could change the returned receipt and make the original retry or Undo conflict. The regression reproduces this by changing three unverified bytes to 19 across two segments and adding a torn progress record after the accepted prefix.

The initial decision now retains its observation of the original files together with the verified generation reference. Receipt reconstruction still verifies the journal prefix, extent map and recovered WAV under custody. The accepted observation stays fixed for exact retries and Undo. `Store::evidence` reports the latest condition of the originals separately. A pending offer still has to match current observations. The same 1 MiB record bound applies to the decision, so an observation too large to encode cannot receive a successful commit acknowledgment.

Two further regressions cover identity on reopen. A symlink alias of the same store must produce the same canonical media path and the same receipt. An inconsistent receipt carrying a valid checksum cannot turn an interrupted prefix into a closed one or change its end reason. The scanner keeps the verified journal status separately from any damage observed beyond that prefix.

### Reopening at the directory limit

The [directory budget](../../crates/capture/src/disk/inventory.rs) preserves the 65,536 progress slots and 65,536 original segment slots within the existing allowance of 131,080 ordinary entries. The eight extra ordinary slots cover registration, record stages, recovered names, media staging directories and any other names. Each of the two decisions reserves its committed name and 1,024 canonical staging names. This gives a hard ceiling of 133,130 entries, including records that remain linked to their stages after an interrupted acknowledgment. A journal starts in a fresh directory, has one stage in flight and stops publishing at its first fault. Directory walks are needed for scans and decisions and never run for each recorded frame.

Publishing a first recovered WAV requires two available ordinary entries for the private staging directory and the published name. With 131,078 ordinary entries a first publication can complete. At 131,079 or 131,080 entries a new recovery fails before creating a name. A verified WAV can reopen even at the limit. The scanner accepts a single link, or two links when the second is a regular `recovered.wav` in the same take's real recovery staging directory with matching device and inode. This retains a valid WAV interrupted immediately after linking and refuses even byte-identical aliases of adjacent original segments or unexplained extra links.

On the previous implementation, eight failed decision stages followed by acknowledged attachment left 131,081 names and blocked both fresh scan and exact retry. Seven failed stages allowed attachment and retry but then blocked reopening the acknowledged Undo at 131,081 names. The corrected store reopened both schedules and replayed both operations, leaving the current disposition unplaced. The maximum-length journal used 65,534 single-frame segments and 65,536 progress records. The [full-size tests](../../crates/capture/README.md#full-directory-limits) exercise the ordinary cap and both last usable decision stages with separate directory-sync failures. Exhausting either staging namespace safely refuses its next decision. The recovery process test exits after the hard link with both names present at the ordinary cap, then verifies exact WAV bytes and exclusive custody after reopening.

A new operation searches each peer's bounded decision namespace before claiming an ID. An unsupported decision name makes that claim indeterminate. An exact accepted retry remains possible on its healthy take, and a damaged peer segment leaves an otherwise readable namespace usable. A well-formed progress filename after a confirmed close or cancellation marks damage before the scanner reads the record. The current evidence reports that damage and the original receipt still describes the accepted prefix. An eligible record before the terminal still requires matching identity.

The ownership tests change working directory before arm and inside a registration hook. The absolute and relative schedules both put all 256 frames in the original root. A second recorder stays idle when the first closes either before its first period or after the consumer confirms its origin. It can then record and close independently. The former direct endpoint swap now fails to compile at the swap, and the same period forwarding used by the valid example still compiles and runs.

## Queue pressure and injected I/O

The [lifecycle controls](../../crates/capture/tests/lifecycle.rs) hold a 1,024-frame queue for six 256-frame periods, drain exactly one period and admit one more. The peak is 1,024, with 1,280 admitted, 512 dropped, one gap and `Stopped` at 1,792. Device `[0, 1024)` and `[1536, 1792)` recover to packed file frames `[0, 1280)`. The gap `[1024, 1536)` occupies project frames `[48928, 49440)`. The second range starts at 49,440. The incomplete take has two rollovers at 512 frames per segment.

With a 16,384-frame queue and a [worker holding its first DSP block](../../crates/capture/src/writer/tests.rs), all 1,792 frames survived in order. Peak occupancy reached 1,792 with no drops and the take stopped at 1,792.

With a pause inside the first writer call, four more periods filled a 1,024-frame queue and another was dropped. The writer kept `[0, 1280)`, reported the trailing gap `[1280, 1536)` and stopped at 1,536. There was no indefinite host I/O stall.

Each of these [fault controls](../../crates/capture/tests/faults.rs) submits two 256-frame stereo writes. On a payload or sync fault, a third admitted period must be drained without another write. The report identifies `[256, 768)` as unacknowledged, with `Stopped` at 768. The short-write and final-close cases stop at 512. Each case checks one close attempt and a successful subsequent take. Simulated disk full uses an injected ENOSPC.

| Injection | Payload calls including retries | Payload bytes written | Recovered frames from zero | Unverified payload bytes |
|---|---:|---:|---:|---:|
| Seven-byte short write then success | 3 | 4,096 | 512 | 0 |
| Zero progress | 2 | 2,048 | 256 | 0 |
| Nine consecutive interrupted calls | 10 | 2,048 | 256 | 0 |
| Five bytes then ENOSPC | 3 | 2,053 | 256 | 5 |
| ENOSPC | 2 | 2,048 | 256 | 0 |
| Second media sync fails | 2 | 4,096 | 256 | 2,048 |
| Checked close fails | 2 | 4,096 | 512, interrupted | 0 |

A separate fixture flushes 512 frames to the first segment. The first write to the next segment fails with ENOSPC. The writer confirms exactly `[0, 512)`, reports `[512, 768)` as discarded, stops at 768 and rearms successfully. If the very first write makes no progress, the scan returns no verified data.

For a complete second progress record followed by an injected stage sync failure, 512 frames reached media sync and only 256 were acknowledged and recovered. Failing directory sync after publication left the same acknowledgment count. Fresh reconciliation recovered 512 after checking all dependencies. The same schedule on a receipt leaves either a pending offer or one surviving decision. No automatic Save occurs.

## Verification and next gate

All paths below are relative to the application root. The [crate README](../../crates/capture/README.md#verification) lists every standalone check, including the example. Run the existing root checks separately. On a shared machine, use a common local lock directory for the three heavy commands and release the lock between runs. On a dedicated machine the commands can run directly.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
cargo test --release --locked --offline -p librecompose-audio-handoff --lib -- --ignored --nocapture
cargo test --release --locked --offline -p librecompose-audio-handoff-process --example fault_run
git diff --check
git diff --cached --check
```

The implementation and tests at `ab374b94877c10a2da027ee1e7b910217b4b1965` passed the separate capture gates, including the focused one-test selection, formatting, Clippy, private-item documentation with warnings denied and the release example. Both profiles passed 73 tests each with no skips.

| Standalone suite | Debug | Release |
|---|---:|---:|
| Library, including the stalled worker and control races | 16 | 16 |
| Dispositions | 23 | 23 |
| Writer faults | 9 | 9 |
| Lifecycle and queue | 9 | 9 |
| Placement | 3 | 3 |
| Recovery process schedules | 12 | 12 |
| Rustdoc example | 1 | 1 |

The root suites passed 1,078 tests in each profile. The receipt correction only changed the standalone workspace and explanatory documentation. All standalone gates ran again after the correction. All four long schedule walks omitted by those suites passed separately in release, along with two fault-accounting tests. Both documentation builds passed with warnings denied. The first restricted root run returned EPERM during worker startup in four existing process tests. The numbers above come from complete reruns in a local shell with IPC available. The shared lock was released between heavy suites. The doctor found all required tools. CMake, Ninja and WebKitGTK development files were absent and optional for these checks.

The directory, ownership and first-verification corrections pass 86 standalone checks in each profile, including the callback swap compile-fail test. Each profile leaves the two full-size cases for the separate release invocations in the crate README. The standalone formatting, Clippy, private-item documentation and release example also pass. The release recovery suite passed 20 consecutive runs alongside a full-size observer.

The [existing research probes](../research/probes/README.md) serve as controls. The exact A2a queue test selected one case. The Python probe verified 6,144 frames with zero mismatches and returned 1/1/0 offers. The C++ probe on libsndfile 1.2.2 found only 16,384 readable frames for stale nonzero headers over 48,000 physical frames in both PCM24 and FLOAT. The A5a writer uses IEEE float32 only.

```sh
cargo test --locked --offline -p librecompose-audio-handoff --test scripted take::a_full_queue_drops_whole_periods_and_the_gap_can_be_stated -- --exact
python3 -B docs/research/probes/final_checks.py
probe=$(mktemp -d)
c++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Werror docs/research/probes/recording_probe.cpp $(pkg-config --cflags --libs sndfile) -o "$probe/recording-probe"
"$probe/recording-probe"
```

Remove only the disposable probe directory after the run. The Rust fixtures remove their own private roots. The controls ran on Linux x86_64, CachyOS, Rust 1.100.1, with `/tmp` on tmpfs. The segment and journal tests exercise real local files, checked OS calls and injected failures on this filesystem. An in-flight descriptor inherited at process spawn could briefly delay the second lock acquisition. An explicit unlock on normal relinquishment fixed a reproducible duplicate-descriptor case. Thirty consecutive runs of the twelve process tests then passed.

**Still open.** The next integration decision is how P1 will consume the registration and disposition contract once A3 is available. The private fixture chooses no shipping storage format or durable project backend. First repeat the capture gates and filesystem behavior on native Apple Silicon. A5 live waits for A4 and P1, physical alignment and the [qualification gates](../development.md#qualification-gates). G1 device and plugin measurements, G2 installed macOS checks and G3 power-loss experiments remain open. No device, plugin, power cut, permanent I/O hang, long production load, Save, or MCP operation is exercised here.
