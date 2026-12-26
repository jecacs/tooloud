# Shared sections

[Mark a section](../../apps/desktop/README.md#mark-a-section) to name a rehearsal point. One label belongs to the beginning of a written measure on the [shared timeline](../../crates/project-core/src/timeline.rs). It applies to every track and every occurrence. The same text can appear on other measures. Labels do not change playback order, notes, TAB, tempo or the mix.

## Identity and history

The palette targets the measure at the note cursor. A click on a printed label targets the measure that supplied that label in the current drawing. The editor opens the full name, even if the sheet shows an abbreviation. The cursor and selected tone stay in place. Opening and cancelling a draft leave history unchanged. Use the track map to navigate to a marked bar.

The local editor sends a single `setSection` edit with the issued measure name and its current one-based number, a label, the expected revision and an operation ID. The session checks both parts of the address. An empty string explicitly removes the label. The editor keeps this action separate from accidentally clearing the text field. A changed score cannot redirect the draft to a different measure. A lost reply can be checked using the same operation. Section editing is local. It does not expose label text or grant new editing rights to external callers.

| Action | Result |
|---|---|
| Insert a measure before the mark | The label follows the original measure to its new number. |
| Copy, Cut, Clear or Paste over bars | Events move or change. Labels stay with surviving measures. |
| Duplicate or Paste before | New bars start without a label. |
| Delete a measure | Its label is removed with it. Undo restores both. |

## Storage and display

The [snapshot codec](../../crates/project-io/src/codec.rs) keeps the existing bytes for measures without labels. A marked measure includes its label. The [operation log](../../crates/project-io/src/operation.rs) records setting, replacing and removing it. Older builds can refuse a marked project or a recent section operation. Keep the current build to read these projects and their history. The 8 MiB project snapshot limit still applies. Shorten a label or remove other content before retrying an edit that would exceed it.

The score and [overview](../../apps/desktop/session/src/overview.rs) receive labels only for the measures they project. The editor checks overlapping bars against the active page before using an overview reply. A mark occupies a point on the grid, so bar selection and track changes never use its text as an identifier. Local section editing does not extend the supported import profile.

See [core tests](../../crates/project-core/tests/sections.rs), [storage tests](../../crates/project-io/tests/sections.rs), [session tests](../../apps/desktop/session/tests/sections.rs), [dialog behavior](../../apps/desktop/test/sections.chrome.ts), [editing on the sheet](../../apps/desktop/test/section-ink.chrome.ts) and [track navigation](../../apps/desktop/test/section-map.chrome.ts).
