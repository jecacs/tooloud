# Save and reopen whole-measure edits

The managed writer commits bar insertion, bar deletion and placement of written
events through the active command service. Insertions put a regular metered bar
into the performance form at the requested position. Its length is the meter's
nominal length. A placed event targets an existing measure or the result of an
earlier insertion in the same batch. Empty contents place an explicit rest.
Placed notes retain their sounding spelling, optional written spelling
override, fingering and order.

One gesture is one Undo step. The editor can move an inherited clef, written
key or dynamic to an existing successor inside the deletion transaction.
The host chooses which markings to carry forward. The writer persists those
commands in the order submitted, along with the deletion.

The live receipt returns all core command results. The durable receipt retains
the new measure ID for each insertion, then the event and ordered tone IDs for
each placed event at its command position. A rest has an event ID and zero tone
IDs. Looking up an exact request after reopening returns the original durable
outcome. Undo and Redo during the open session preserve the assigned IDs.
Explicit Save retains a version, and reopening it starts a fresh session with
empty Undo and Redo stacks.

The writer checks the 256-command, 16-tone placed chord and 1,024-issued-ID
limits before submitting these edits to the core. The 128 KiB envelope and
result limits and 8 MiB project snapshot limit still apply. The snapshot
format and prior operation encodings are preserved. Reading a newly written
measure or marking operation requires a reader that understands its intent.
The existing [score storage profile](song-storage.md) describes the project
features supported by the managed writer.

## Linux verification

The [measure tests](../../crates/project-io/tests/measure_edits.rs) check
literal note placement after a source edit, explicit rests, IDs and spelling
across Undo, Redo, two Saves and reopening, and rejection of a batch that
would fail after placing an event. They also check preserving staff context,
deleting the last bar, and the exact 1,024-ID limit. The
[operation tests](../../crates/project-io/src/operation.rs) verify canonical
records, invalid assignments and the maximum encoded result size.
The [writer tests](../../crates/project-io/src/writer/tests.rs) interrupt the
writer process on each side of a structural edit commit and distinguish a lost
reply from an uncommitted request after reopening.

```sh
io=crates/project-io/Cargo.toml
cargo test --manifest-path "$io" --locked --offline --test measure_edits
cargo test --manifest-path "$io" --locked --offline
cargo test --manifest-path "$io" --locked --offline --release
```

These process interruption checks use disposable original fixtures and local
SQLite. Native Apple Silicon and physical power-loss behavior require their
own qualification.
