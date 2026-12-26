# Song information

A musician can [edit three credits together](../../apps/desktop/README.md#edit-song-information) without moving the selected note. Try changing the title and artist on the second guitar. The document tab uses the title. The inspector and first system show all supplied fields, including the music credit. The next window of bars omits the heading. The tab falls back to the score label or project number when the title is empty. That label is never written to the project.

## One project edit

The dialog holds a draft for one session and revision. Apply sends one edit through the existing desktop submission and waits for Rust to accept it. Cancel sends nothing. Editing a fret, previewing a passage or handling a project decision takes precedence. Closing the dialog after Apply returns to the score. Save records the accepted values in a project version. If an edit would put a managed snapshot over 8 MiB, the editor keeps the previous values and lets the musician shorten the credits or cancel. Reopening or accepting recovered work begins a fresh Undo history.

The desktop edit has this shape inside the edits array.

```json
{"do":"setSongMetadata","title":"Night Current","artist":"Harbor Lines","author":"Lena Ash"}
```

All three strings are required. The desktop refuses a mixed batch. Empty strings clear fields. Each field accepts up to 160 Unicode scalar values. The [core value](../../crates/project-core/src/project.rs) rejects surrounding whitespace, control characters, line and paragraph separators, U+202A through U+202E and U+2066 through U+2069. It preserves accepted text without normalization. The project shares immutable credit strings across snapshots. Without credits, the value needs no text allocation.

An effective replacement changes one revision. It leaves the score, timeline, media, assigned identities and musical edit region alone. Undo restores the previous set. An identical replacement preserves Redo. Replaying a request uses the original operation ID, intent and requested position. A successful replay returns the original receipt alongside the current page. Conflicting reuse is refused. A stale draft requires an explicit reload before another edit.

Only trusted local edits can write these credits. Ordinary independent note proposals keep the current credits on approval. Whole-document reads and audition still require the original revision. The trusted in-process proposal delegate reads complete project snapshots, including these fields. Keep whole snapshots local. The filtered work view and external permissions are unchanged. See [the command system](../architecture/06-command-system.md) and [studio authorization](../adr/0004-ai-studio.md).

## Record compatibility

The [snapshot codec](../../crates/project-io/src/codec.rs) keeps format 1 and the existing SQLite schema. A nonempty set appends a `song_metadata` object with `title`, `artist` and `author`. With all three empty, the object is absent and legacy snapshot bytes and fingerprints stay unchanged. Canonical decoding rejects a null, incomplete, extra-field or redundant empty object. The durable `set_song_metadata` edit always carries the complete object, including an explicit clear. Version comparison reports `song_metadata_changed` separately from musical differences.

Use a reader that understands the new records. An earlier build rejects an unfamiliar field or operation when it reads one. A clear can still leave an incompatible recovery record. An earlier reader may open a later plain saved head while older versions remain incompatible. Clearing the fields does not erase the project history. Keep a compatible build for all such versions. There is no bulk conversion.

## Linux checks

- [Core](../../crates/project-core/tests/song_metadata.rs) covers atomicity, scalar limits, stable identities, proposals and Undo.
- [Storage](../../crates/project-io/tests/song_metadata.rs) covers exact legacy bytes, saved differences, malformed records and replay across processes.
- [Session](../../apps/desktop/session/tests/song_metadata.rs) checks strict wire values, adoption, precise positions, recovery and clearing.
- [Editor](../../apps/desktop/test/song-information.test.ts) exercises stale and lost replies against the Rust process. [Window](../../apps/desktop/test/song-information.chrome.ts) follows one edit through tab, paper, inspector, Undo, Save and reopening. [First system](../../apps/desktop/test/score-heading.chrome.ts) covers linked ink, mixed scripts, missing rows and playback.

Use the [checkout checks](../../AGENTS.md#verification) and run `cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline` separately. The desktop and session must come from the same build. Source credit import, printed pagination, macOS input and Apple Silicon qualification remain open.
