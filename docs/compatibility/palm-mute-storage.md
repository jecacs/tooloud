# Save and reopen Palm mute

Each fretted tone keeps its own mark through Save, reopening and recovery. A chord can contain a Palm mute tone and a Let ring tone on different strings. Applying both marks to one tone is refused. Clear the first mark before setting the other, or issue both edits in that order in one atomic batch.

Setting or clearing Palm mute is an absolute assignment to an existing note. The edit keeps its note and event identities and creates no assigned IDs. An effective assignment produces one Undo step. A request that repeats the current value leaves the revision and the Undo and Redo stacks intact. Reusing an accepted operation ID for a different payload yields an operation conflict. An exact retry after Undo or after reopening returns the original receipt.

Adopting a score into managed storage retains the marks and the live session's Undo and Redo stacks. Explicit Save preserves each confirmed version. Reopening starts a fresh session with empty stacks. The recovery offer keeps interrupted work separately from the last saved version. See [Project history](../adr/0005-project-history.md).

## Record compatibility

| Record | Canonical encoding |
|---|---|
| Snapshot tone with Palm mute | Append `"palm_mute":true` to the note object. Omission represents absence. |
| Unmarked placed tone | The three-element array of sounding pitch, fret stop and written override. |
| Placed tone with Let ring | The existing array with a fourth element `true`. |
| Placed tone with Palm mute | The same three fields followed by the string `"palm_mute"`. |
| Set or clear Palm mute | `set_palm_mute` with an array containing the note ID and a required boolean. `false` clears the mark. |

Both marks require a fret stop. Snapshot mark fields accept only literal `true` when present. Placed marks accept exactly their listed fourth element. Contradictory, malformed and noncanonical record data are refused.

The SQLite schema and snapshot format remain at version 1. Unmarked and [Let ring](let-ring-storage.md) snapshots, placements, operations and receipts retain their original canonical bytes. Earlier readers reject any Palm mute record they attempt to decode. A retained Palm mute operation, including a clear, requires a reader that understands its tag even if the current note is unmarked. Snapshot records are bounded to 8 MiB, and operation envelopes and results to 128 KiB each.

## Linux checks

The [writer tests](../../crates/project-io/tests/palm_mute.rs) cover a mixed chord, a single placed tone, adoption, explicit Save, V1 and V2, reopening, recovery, Undo and exact retries. The [snapshot](../../crates/project-io/src/codec.rs) and [operation](../../crates/project-io/src/operation.rs) tests compare canonical bytes against the previous writer's fingerprints, exercise old record shapes and reject malformed or oversized input.

```sh
io=crates/project-io/Cargo.toml
cargo test --manifest-path "$io" --locked --offline palm_mute
cargo test --manifest-path "$io" --locked --offline let_ring
cargo fmt --manifest-path "$io" -- --check
cargo clippy --manifest-path "$io" --locked --offline --all-targets -- -D warnings
```
