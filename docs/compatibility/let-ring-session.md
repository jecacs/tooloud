# Let ring in the desktop session

An ordinary fretted note carries its own Let ring mark. Select a tone of a chord or a note in one guitar part and the edit affects that note alone. Refretting preserves its identity and mark. Duplicating the bar creates independent notes and copies their marks.

## Session contract

The existing `submit` call accepts `{"do":"setLetRing","note":"<issued note name>","enabled":true}` in an `edit` action. Use `enabled: false` to clear the mark. The session resolves the name and submits `Command::SetLetRing` through the open project's command service. An already managed project uses the same durable writer as the other note edits. The core owns note eligibility and the mark. The page carries `letRing: true` on the marked note and omits the field on all unmarked notes. The receipt reports an ordinary edit transaction with empty creation lists.

An exact retry returns the original receipt and the current page. After Undo, replaying the old request leaves the undone page and its redo step intact. A fresh request that matches the current value returns `unchanged` at the current revision. An unknown note name or a rejected batch leaves the score, history and dirty state intact. The first Save adopts the editing session with its current history. Reopening a saved copy starts a fresh session history with the saved marks.

The existing preview call reads the committed revision. For three contiguous quarter notes at 120 quarter notes per minute and 48 kHz, the first-string note starting at frame 0 releases at frame 24,000 when unmarked. With Let ring it continues through the second-string note and releases at the first-string reattack at frame 48,000. Replacing the middle note with a rest ends the marked note at frame 24,000. [Playback plan behavior](let-ring-playback.md)

## Headless checks

The original built-in guitar duo, piano, and a three-note exercise entered through the session API are covered by the [wire tests](../../apps/desktop/session/tests/let_ring.rs). Run both profiles from the repository root.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test let_ring
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test let_ring
```

This evidence covers the Rust session, local project storage and preview frame planning on Linux. Browser interaction, the native window, Apple Silicon and sound from an audio device require their own checks.
