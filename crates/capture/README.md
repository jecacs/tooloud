# A5a · Recover a dry take

From the repository root, run the generated example on a local Unix filesystem with the pinned Rust toolchain, a native linker and the locked crates cached.

```sh
export RUSTUP_AUTO_INSTALL=0 CARGO_BUILD_JOBS=6 TMPDIR=/tmp
m=crates/capture/Cargo.toml
cargo run --manifest-path "$m" --locked --offline --release --example recover_take
```

[The example](examples/recover_take.rs) records only synthetic counters on inputs 1 and 0, in that order. It closes the take, opens a new store, checks the recovered WAV, accepts the offer and checks the same receipt on another scan. Expect 6,656 frames in 13 segments, device frames `1024..7680` and project frames `47904..54560`. All ranges are half open. The [first process test](tests/recovery.rs) exits at the closed marker while the writer still holds custody. A separate process recovers the take.

A refused input tail leaves the verified take prefix interrupted. The writer reports its last accepted device position. Reopen to inspect the available ranges before making a placement decision.

The ordinary writer aggregates up to 4,096 contiguous channel frames per checked range, regardless of the reader's smaller transfer size. Gaps, segment boundaries and a known end flush the applicable range. A process exit can leave up to one aggregate of frames without an acknowledged checkpoint, in addition to the queue and the device call. The original segment retains any bytes already written.

Use `Store::contiguous_capacity` with the registration and actual starting device frame. It returns the supported uninterrupted length, effective checkpoint target and tightest bound. `Registration::contiguous_capacity` reports the frame count with default store settings. For two inputs at 48 kHz with 32,768-frame segments and ordinary timeline headroom, the cap is 268,427,264 frames, approximately 93 minutes and 12 seconds. Smaller or nonaligned segment sizes and additional gap records consume journal capacity sooner. The recovered WAV size and representable time coordinates also bound the result. At a known capacity boundary the writer reads at most one frame to establish that input was excluded. It reports the checked cutoff and accounts for later discarded ranges before leaving an interrupted prefix for recovery. A take that ends exactly at the limit can still publish its ordinary close.

When a pending recovered WAV is damaged and the originals verify, the store can offer a checked alternate file. Both files stay in place. If an original range fails its media check but the journal verifies, a pending offer can keep the other individually verified ranges and identify the exact missing audio. An earlier full recovered WAV can provide those samples only when its whole contents verify against the complete closed journal. A committed decision continues to require its exact verified file and extent selection. Each new registration also records its source reservation before input starts. Recording another take requires verifiable source identities for the existing take directories.

## Verification

This crate is a standalone workspace so it can build alongside other A2a consumers. The outer workspace checks do not select it. Run both sets of gates from the application root. The [evidence page](../../docs/compatibility/a5a-checked-writer.md) records the platform, schedules, failure cases and root checks. The lockfile was created once with `cargo generate-lockfile --manifest-path "$m" --offline`.

```sh
m=crates/capture/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test recovery closed_take_is_offered_once -- --exact
cargo fmt --manifest-path "$m" --all --check
cargo clippy --manifest-path "$m" --locked --offline --all-targets -- -D warnings
cargo test --manifest-path "$m" --locked --offline
cargo test --manifest-path "$m" --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --manifest-path "$m" --locked --offline --no-deps --document-private-items
cargo run --manifest-path "$m" --locked --offline --release --example recover_take
```

The example and process tests create private temporary directories. The owner removes its own tree on return after comparisons and child reaping. A killed supervisor can leave its fixture behind. Keep any such tree until the interruption has been investigated. The library never removes an original take.

### Checked take across a DSP process exit

On 64-bit Unix, explicitly run the five ignored library tests from the application root. The helper is an ordinary executable built from the same checkout and profile as the test. A local private temporary directory and the `timeout` utility are required. Run the following in Bash with the pinned toolchain and offline dependencies.

```bash
set -euo pipefail
unset CARGO_TARGET_DIR
m=crates/capture/Cargo.toml
for profile in debug release; do
  opt=()
  if [[ "$profile" = release ]]; then opt=(--release); fi
  cargo build --manifest-path "$m" --locked --offline "${opt[@]}" --example dsp_worker
  worker="$PWD/crates/capture/target/$profile/examples/dsp_worker"
  test -x "$worker"
  for case in checked_take_across_worker_exit interrupt_while_writer_is_held \
    expired_hold_prevents_successor reaper_refusal_keeps_custody watchdog_failure_still_reaps; do
    TOO_LOUD_A5_WORKER="$worker" timeout --kill-after=5s 120s \
      cargo test --manifest-path "$m" --locked --offline "${opt[@]}" --lib \
      "writer::dsp_continuity::$case" -- --ignored --exact --nocapture |
      grep -F 'test result: ok. 1 passed'
  done
  status=0
  diagnostic=$(env -u TOO_LOUD_A5_WORKER timeout --kill-after=5s 120s \
    cargo test --manifest-path "$m" --locked --offline "${opt[@]}" --lib \
    writer::dsp_continuity::checked_take_across_worker_exit -- --ignored --exact --nocapture \
    2>&1) || status=$?
  test "$status" = 101
  grep -F 'TOO_LOUD_A5_WORKER is required' <<<"$diagnostic"
  grep -F '0 passed; 1 failed' <<<"$diagnostic"
done
```

The continuity test replaces a real child that exits holding a period. It verifies every wet sample and the recovered dry WAV from the same six generated periods, then repeats the schedule with a smaller queue. Expect 1,280 dry frames in the ample case and 1,024 in the overflow case, with device frames `1792..2048` marked missing only in the latter. Both recoveries remain pending.

The interrupt test releases a held writer, reaps its child and joins the writer before removing the fixture. The expiry control aborts the writer's held acknowledgment after reaping the first child, verifies that replacement attempts never reach process launch and inspects the retained original under exclusive custody. The reaper refusal control verifies that reservation failure prevents any child launch. The missing helper check fails before starting a process. A watchdog timeout fails the gate. Retain any reported unresolved fixture for diagnosis.

The watchdog error control injects socket duplication failure after startup. It checks that the original error prevents replacement and that the reserved reaper still waits for the owned child, both after a scripted exit and after canceling a live child waiting for its next offer.

### Full directory limits

The default suites exercise the adjacent staging indices. Run these two additional release tests sequentially. On Linux, use a fresh private `TMPDIR` on a local filesystem with at least 2,200,000 KiB and 250,000 inodes available. Each test can create over 130,000 entries. Keep the fixture for diagnosis if the watchdog fires.

```sh
m=crates/capture/Cargo.toml
timeout --signal=TERM --kill-after=5s 240s cargo test --manifest-path "$m" --locked --offline --release --test decisions limits::full_journal_and_full_directory_replay_both_decisions -- --exact --ignored --nocapture
timeout --signal=TERM --kill-after=5s 240s cargo test --manifest-path "$m" --locked --offline --release --test recovery limits::recovered_media_needs_two_names_and_reopens_at_the_limit_after_exit -- --exact --ignored --nocapture
```

The first test fills the journal and both decision namespaces and checks replay after losing each acknowledgment. The second test leaves the recovered WAV and its staging directory linked at the directory limit, then checks that the WAV reopens byte for byte after the child exits.

## Scope

[Recording](../../docs/architecture/10-recording-pipeline.md#a5a-writer) uses the [A2a consumer](../audio-handoff/src/capture.rs). [Recovery](../../docs/architecture/13-storage-and-recovery.md#a5a-test-store) uses a disposable, single-lineage test store. It has no project command execution, automatic Save, device access or plugin. Process-exit results apply only to the fixture filesystem. Live A5 and the P1 format remain open.
