# Save and reopen Let ring

The writer keeps Let ring with the individual fretted note that the musician
marked. The note keeps its identity and written rhythm. A placed or copied
chord carries each tone's own flag. Refretting a marked tone preserves the flag.
An explicit Save retains that version, and a checked reopen starts a new
session with empty Undo and Redo stacks. [Project history](../adr/0005-project-history.md)
defines the lifetime of those stacks, saved versions and recovery.

Setting or clearing the flag is an absolute assignment to an existing note.
Repeating a set at the current revision leaves the document and history intact.
An exact retry of a prior request returns its recorded outcome, including
after Undo or reopening. Operation conflicts, stale requests and writer scope
checks follow the same rules as [other score edits](song-storage.md).

## Record compatibility

Snapshot note objects append `"let_ring":true` for marked notes. A literal note
inside a `place_event` operation appends `true` to the existing array of
sounding pitch, fret stop and written override. Omission represents an
unmarked note in either record, preserving the bytes from previous writers.
A present flag must be the JSON literal `true` and requires a fret stop.
An explicit `false`, a null flag or extra members invalidate the record.

The `set_let_ring` operation takes an array with the note ID and a required
boolean. Here `false` requests a clear. The durable receipt retains the
existing transaction result with no assigned IDs for this edit. The typed
core result identifies the changed note. The desktop reply identifies the
transaction and lists no newly created notes or events.

Previously written unmarked snapshots and operations remain readable with
their original encodings. Previous readers reject the marked field,
the longer placed-note array and the new operation name. A reader with Let
ring support is required for those records. The SQLite schema and snapshot
version remain unchanged.

## Linux checks

The [writer integration tests](../../crates/project-io/tests/let_ring.rs)
exercise one chord tone, Save and fresh-process reopen, Undo and Redo, an exact
retry, conflict and rejection handling, and recovery of a marked placement.
They also verify a later fret edit and the saved version after a clear. The
[snapshot](../../crates/project-io/src/codec.rs) and
[operation](../../crates/project-io/src/operation.rs) tests check canonical bytes
and reject malformed or contradictory records.

```sh
io=crates/project-io/Cargo.toml
cargo test --manifest-path "$io" --locked --offline
cargo test --manifest-path "$io" --locked --offline --release
```
