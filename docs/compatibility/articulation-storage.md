# Save and reopen fretted articulations

The [single-tone articulations](fretted-articulation-core.md) persist on individual fretted tones. A chord can carry different articulations on separate strings. A
placed or copied tone retains its own stop, sounding pitch, written spelling
and mark. Each copy receives its own note identity. Clearing a mark on the
copy leaves the source tone intact.

The command names the tone and the kind to set or clear. Enabling a second
mark on the same tone is refused, including when that tone has Let ring or
Palm mute. Clearing a kind that the tone lacks leaves its content and history
intact. An effective edit keeps the existing note and event IDs. An exact
retry returns the original receipt after Undo or after reopening. Changing
the kind or boolean while reusing an accepted operation ID is a conflict.

Adoption preserves the scratch score and its live history. Explicit Save
retains a version for later reopen and comparison. Interrupted unsaved work
is offered separately from the last saved version. Reopening or accepting
recovery starts a fresh session with empty Undo and Redo stacks. See
[Project history](../adr/0005-project-history.md).

## Record compatibility

| Record | Canonical encoding |
|---|---|
| Snapshot note | Append `"articulation":"dead"` with the exact kind. Omit the field for a tone without an articulation. |
| Placed tone | Append the kind string as the fourth element after sounding pitch, fret stop and written override. |
| Set or clear | `set_articulation` takes an array of the note ID, kind string and required boolean. `false` clears the named kind. |

The original strings are `dead`, `staccato`, `accent`, `heavy_accent` and
`tenuto`. The [additional choices](fretted-techniques.md) use `ghost`,
`natural_harmonic`, `artificial_harmonic`, `tremolo_eighth`,
`tremolo_sixteenth` and `tremolo_thirty_second`. A harmonic pitch or an
expanded series of strokes is derived when needed. Each mark requires a fret stop. Explicit nulls, unknown kinds,
competing marks and noncanonical records are rejected. The durable edit
receipt uses the existing transaction format without assigned IDs.

The SQLite schema and snapshot format remain at version 1. Unmarked records
and the existing [Let ring](let-ring-storage.md) and
[Palm mute](palm-mute-storage.md) encodings retain their canonical bytes.
A reader that knows the original five articulations can reject a newer
kind in the existing articulation field or `set_articulation` operation.
A clear still records the kind it removes. An earlier reader may open an
unmarked current score but refuse to compare or restore an older marked
Save. Use a reader that understands the entire history. Snapshots are bounded to 8 MiB. Operation envelopes and results
are bounded to 128 KiB each.

## Linux checks

The [writer tests](../../crates/project-io/tests/articulation.rs) cover
mixed chords, independent copies, adoption, Undo and Redo, exact retries,
conflicts, two saved versions and recovery. The
[snapshot](../../crates/project-io/src/codec.rs) and
[operation](../../crates/project-io/src/operation.rs) tests check canonical
record bytes, legacy fingerprints and malformed records. The
[process interruption test](../../crates/project-io/src/writer/tests.rs)
verifies that both the note change and its receipt survive an exit after
the durable commit, and that neither is published before that commit.

```sh
io=crates/project-io/Cargo.toml
cargo test --manifest-path "$io" --locked --offline articulation
cargo test --manifest-path "$io" --locked --offline palm_mute
cargo test --manifest-path "$io" --locked --offline let_ring
cargo test --manifest-path "$io" --locked --offline process_exit_around_edit_save_and_discard_commits
cargo fmt --manifest-path "$io" -- --check
cargo clippy --manifest-path "$io" --locked --offline --all-targets -- -D warnings
```
