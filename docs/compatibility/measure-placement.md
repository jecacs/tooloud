# Placing captured notation in the score

A trusted desktop edit can place captured chords and explicit rests in existing measures or in measures inserted by that same edit. Several placements, structural changes and event deletions can share a single Undo step. The core applies them in command order through the existing [command service](../../crates/project-core/src/service.rs).

## Destination and identities

[PlaceEvent](../../crates/project-core/src/command.rs) receives a voice, a measure reference, an exact local offset, a written duration and an ordered list of note contents. The service creates one ordinary event and allocates its note identities in that order. An empty list creates a rest. Positions without events remain gaps. Captured values preserve sounding spelling, fingering and written overrides. The destination instrument still determines whether the contents are valid there.

Use `MeasureRef::Existing` for a measure from the current snapshot. Use `MeasureRef::Inserted` with the zero-based index of an earlier `InsertMeasure` in the same edit. Indices count every command, including placements and deletions. The lookup also checks that the measure remains in the draft. The earlier rule against guessing fresh IDs applies to `Existing`. A placed event can be addressed inside the same edit through `EventRef::Inserted`. A later edit can address the event and notes by their issued identities.

The placement has no access to the source bars. A later source edit leaves the captured values available to the desktop caller. `CopyMeasures` continues to read the current draft when that command runs.

## Validation and history

Placement uses the ordinary note and event checks for the destination instrument, voice capacity, exact end, measure length and overlap. Chord size is checked before constructing notes. Whole-project validation checks the final draft, including conflicts between notes across events and voices. A missing string, instrument mismatch or incompatible written override rejects the entire edit. For representable pitches with an unreachable fret, conflicting fingering or shared string, `Playability::Report` keeps the supplied contents and returns diagnostics. `Playability::Require` refuses the edit and identifies which commands contributed to the findings.

An accepted edit updates the changed cells and spans through the normal history path. Undo and Redo restore the snapshots and their identities. An identical retry returns the original receipt, including after Undo. A stale new request or a failure anywhere in the batch leaves the published score and history intact. The service retires provisional identities exposed by a refusal.

## Scope and evidence

The core command is available to trusted `Action::Edit` callers. Trusted proposals, delegated proposals and delegated work stages reject it before applying any command in the batch. The [core tests](../../crates/project-core/tests/measure_paste.rs) exercise these entry points and use original guitar, bass and piano examples. The tests cover the existing duration, note and voice limits, identity retirement, and an ordinary edit to freshly placed notes.

This page covers in-memory command behavior. Clipboard state, eligibility, replacement confirmation and the stricter whole-measure gesture limits belong to the desktop session. Durable results, Save and reopen, preview audio and window interaction require their respective integration checks.
