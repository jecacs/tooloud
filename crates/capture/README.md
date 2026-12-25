# A5a · Recover a dry take

From the repository root, run the generated example on a local Unix filesystem with the pinned Rust toolchain, a native linker and the locked crates cached.

```sh
export RUSTUP_AUTO_INSTALL=0 CARGO_BUILD_JOBS=6 TMPDIR=/tmp
m=crates/capture/Cargo.toml
cargo run --manifest-path "$m" --locked --offline --release --example recover_take
```

[The example](examples/recover_take.rs) records only synthetic counters on inputs 1 and 0, in that order. It closes the take, opens a new store, checks the recovered WAV, accepts the offer and checks the same receipt on another scan. Expect 6,656 frames in 13 segments, device frames `1024..7680` and project frames `47904..54560`. All ranges are half open. The [first process test](tests/recovery.rs) exits at the closed marker while the writer still holds custody. A separate process recovers the take.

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
