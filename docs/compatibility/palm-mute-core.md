# Palm mute in the project core

[Let ring](let-ring-core.md) · [Score editing](../plan/editor.md#s4) · [Project history](../adr/0005-project-history.md)

In a two-tone guitar chord, the first string can carry Let ring and the second
can carry Palm mute. Each mark belongs to its own tone. Setting a mark keeps
the note and event identities, written time, pitch, fingering and attack.
Notation and tablature keep referring to the same source note.

`Command::SetPalmMute { note, enabled }` assigns the mark through a trusted
local edit transaction and reports `CommandResult::PalmMuteChanged { note }`.
Setting the existing value leaves the revision and history intact. A retry of
an accepted request returns its receipt, including after Undo. Undo and Redo
restore the mark with the source note. A previous proposal that read the
edited voice in that bar becomes stale. Proposals and work versions have no
direct Palm mute command authority.

`FrettedNote` stores the Boolean flag, with an unmarked default.
`NoteDescription::palm_mute()` exposes it on the ordinary note description.
Pitch, accidental, fret, string and retuning edits retain existing flags.
Chord copies and event placements carry them to new, independently editable
notes. The state belongs to the project snapshot and adds no separate command
history or allocation.

An ordinary fretted note can carry one of the two marks. To switch marks,
clear the current mark first. Both operations can run in one ordered
transaction. The shared note validation refuses contradictory content in a
project or a placed event. A mark assignment to a grace note or to another
instrument family is refused even when the requested value is false.
Supplied grace notes carrying Palm mute are refused during project
construction. Ties keep their edges and core attack suppression.

The [synthetic core tests](../../crates/project-core/tests/editing_core/palm_mute.rs)
exercise exact chord identities and timing, stable history and operation
replay, rejected batches, copy independence, fretted edits and both retuning
policies, scoped authorization, stale review and ties. Storage, import,
linked editor interaction and preview duration have their own acceptance
checks.

```sh
cargo test --offline --locked -p librecompose-project-core palm_mute
cargo test --locked --offline -p librecompose-project-core --test editing_core
```
