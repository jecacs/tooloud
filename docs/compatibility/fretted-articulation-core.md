# Per-tone fretted articulation in the project core

[Let ring](let-ring-core.md) · [Palm mute](palm-mute-core.md) · [Project history](../adr/0005-project-history.md)

A guitarist can mark one tone of an ordinary chord Dead and mark another
Accent. Both edits keep the original note and event identities, written
rhythm, pitch and fretted position. The linked score and TAB retain the same
source note. Clearing Dead restores the plain articulation on that same stop.
The preview derives the transient from the Dead marking.

`FrettedArticulation` represents Dead, Staccato, Accent, HeavyAccent,
Tenuto, Ghost, natural and artificial harmonics, and three rates of tremolo picking. `FrettedNote::articulation()` and `NoteDescription::articulation()`
provide the mark. Newly entered tones start plain. Fret, pitch, string and
retuning edits must preserve a valid mark and its required pitch guarantees. A copied bar carries each mark to a fresh note
identity and the copy can be edited independently.

An ordinary fretted tone can carry one mark, including Let ring,
Palm mute or [written vibrato](note-vibrato.md). `Command::SetArticulation { note, articulation,
enabled }` sets or clears only the named articulation. Enabling a conflict
fails. Reapplying the same mark or clearing an absent mark leaves revision and
history intact. Switch marks by clearing the old mark before setting the new
one in the same transaction. The core rejects conflicting content during
project construction and ordinary event placement. Grace notes cannot carry
these marks. Both setting and clearing require an ordinary fretted note.

Dead, Ghost, harmonics and tremolo picking cannot be tied. Remove the ties
before enabling one of these marks or clear the mark before adding a tie. Commands validate in order
and a failure leaves the musical snapshot and history intact. Staccato, Accent, Heavy accent and Tenuto
preserve existing tie edges and the core's attack suppression.
Project assembly uses the existing tie endpoint index, and the draft builds
a count of incident ties when a command first needs to check Dead.

For [harmonics](fretted-techniques.md), the ordinary MIDI number still describes the stopped pitch. The attack projection supplies the overtone. Pitch-preserving changes must retain both. The fretted setup limits the physical touch, including the capo. A picked tremolo needs more than one subdivision of effective duration. Neither a later edit nor a stored record may silently discard a conflicting mark.

The command is available to trusted local edits and reports
`CommandResult::ArticulationChanged { note }` in a changed batch. Proposals,
delegated edits and work stages cannot issue it. A changed articulation
invalidates a reviewed proposal that depended on the edited cell. Undo and
Redo restore the mark with its source note. Exact retries after Undo return
the original receipt without reapplying the edit.

The [synthetic core controls](../../crates/project-core/tests/editing_core/articulation.rs)
cover editing, copy, validation, history and access. Preview, storage, import
and desktop interaction have separate compatibility checks.

```sh
cargo test --locked --offline -p librecompose-project-core articulation
cargo test --locked --offline -p librecompose-project-core --test editing_core
```
