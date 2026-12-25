# Let ring in the project core

[Score editing](../plan/editor.md#s4) · [Project history](../adr/0005-project-history.md)

In an original two-tone guitar chord, mark the first string Let ring. The mark
belongs to that note. Its chord mate keeps its own state. The note keeps its
identity, event, pitch, fingering and exact written time. Notation and
tablature still identify the same source note.

`Command::SetLetRing { note, enabled }` assigns the value through the local
edit transaction. Repeating the current value leaves the revision and history
unchanged. Retrying an accepted request returns its receipt. Undo and Redo
restore the mark with its note. Measure copies and placed chord contents retain
the mark under fresh identities.

`FrettedNote` stores the value and defaults to unmarked.
`NoteDescription::let_ring()` exposes it to consumers. Existing pitch,
accidental, fingering and retuning edits preserve it. Eligibility is limited
to ordinary fretted notes. The command refuses grace notes, and project
validation refuses supplied grace content carrying the mark. Direct marking
requires the trusted local edit path because scoped proposals and work
versions do not expose this command.

The [original chord tests](../../crates/project-core/tests/editing_core/let_ring.rs)
cover the mark and its unmarked neighbour, exact time and shared identities,
history and retries, pitch and stop changes, copies, invalid targets, and
the command's authorization boundary. Storage round trips, sounding release
and desktop interaction have their own acceptance checks.
