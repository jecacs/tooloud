# Palm mute in the desktop session

Select a fretted tone in the linked score or TAB to mark it Palm mute. Another tone of the same chord can carry Let ring. To switch techniques on one tone, clear its current mark before applying the other. The score validates each edit in order, and a rejected edit leaves the whole batch unapplied.

## Session contract

The existing `submit` call accepts `{"do":"setPalmMute","note":"<issued note name>","enabled":true}` in an `edit` action. Each entry in the batch must be a JSON object with a string `do` field. Supply the boolean `false` to clear the mark. A Palm mute edit requires each of its three fields exactly once and rejects extra fields. The session resolves the name and submits `Command::SetPalmMute` to the same project service used for other note edits. The core owns note eligibility and the mark. The page includes `palmMute: true` only on marked notes. The receipt for a changed mark contains empty note and event creation lists.

An exact retry after Undo returns the original receipt and the current page. An edit that already matches the mark reports `unchanged` and preserves Redo. Refretting preserves the note and its mark. Copy captures the mark at the time of copying. Paste before and Duplicate create their own notes from the captured or selected bars respectively. A rejected edit leaves the current revision, history and clipboard intact.

The first Save adopts the current history. Subsequent edits to the managed project use its durable writer. Reopen starts a fresh session history with the marks from the saved version. Accepting recovery opens the recoverable marks in a fresh session and leaves the project dirty until Save.

An untied quarter note at 120 quarters per minute releases at frame 12,000 at 48 kHz or frame 11,025 at 44.1 kHz when marked Palm mute. The ordinary quarter at the same onset releases at frame 24,000 or frame 22,050 respectively. The two-guitar exercise checks overlapping open E attacks on separate routes and an ordinary sibling tone in the edited chord. In a separate mixed chord check, the Let ring sibling continues until the end of the contiguous passage. The cursor follows the same written anchors through these edits. [Let ring session behavior](let-ring-session.md)

## Headless checks

Run the [Palm mute](../../apps/desktop/session/tests/palm_mute.rs) and [Let ring](../../apps/desktop/session/tests/let_ring.rs) wire tests from the repository root.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test palm_mute --test let_ring
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test palm_mute --test let_ring
```

These checks use the built-in synthetic scores, a temporary local project library and the Rust preview plan. Browser interaction, the native window, Apple Silicon and sound from an audio device require their own checks.
