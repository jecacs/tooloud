# Ties in the desktop editor

[Try the Tie control](../../apps/desktop/README.md#tie-two-notes) on a note in a linear score. The [desktop session](../../apps/desktop/session/src/ties.rs) matches sounding pitch and exact time in the selected voice. A tone may have one incoming and one outgoing tie in a chain. A new edge requires a free destination. An occupied matching string cannot redirect the link to a different string.

The window sends one local `setTie` edit with the issued source and destination names, a Boolean `enabled` value and the usual operation and revision checks. Rust validates the current score before applying the existing add or remove command. A repeated operation reads its original receipt. A stale toggle cannot switch to a different tone. The editor limits changes to linear form without branching ties. The [notation adapter](../../packages/notation-adapter/src/ties.ts) draws both visible ends or the continuation at a system or page boundary. Neither selection nor fret text depends on the arc.

## Remove an incoming tie

Select the continuation on the staff or in TAB and choose **Remove tie from previous note** in the Rhythm palette. The button accepts keyboard focus and can be activated with Space or Enter. The selection and keyboard focus return to the sheet. In a chain, this removes only the link into the selected tone and keeps its outgoing tie. **Tie** (**T**) continues to control the outgoing link.

The continuation can start a page while the source lies on the previous page. The session accepts removal when the exact existing destination is visible on the active staff and voice. Creating a tie still requires its source to be in the current window.

## Sound and copy

At 120 BPM two contiguous tied quarters give one attack lasting a second. The first attack determines the velocity. The [playback plan](../../crates/playback-plan/src/compile.rs) remains responsible for duration and rearticulation.

The selected tone shows which tie has a MusicXML export limit, including an offered next note. MusicXML export in Too Loud requires matching written spelling and fingering at both ends. An equal-pitch tie across two strings can still be edited, saved and played as one held tone.

[Whole-bar editing](measure-session.md) keeps internal edges only. A capture of just the first bar of a two-bar tie contains no link to the original destination. Paste and Duplicate use zero-based command and tone indices to resolve fresh endpoint IDs in the same transaction. Each recreated tie counts toward the 256-command limit. An insertion that would split a surviving tie is refused. Unrelated ties stay in place.

## Storage

The [snapshot codec](../../crates/project-io/src/codec.rs) stores a bounded collection of endpoint pairs when ties are present. Untied snapshots keep their old representation. The [writer](../../crates/project-io/src/operation.rs) records adding and removing ties. Use the same build to reopen these scores. An older reader can reject a tied snapshot or a recent tie edit, even after the visible arc was removed. Local editing does not extend the accepted GP or MusicXML import profiles.

Existing identity retirement rules still apply. An invalid relative reference can fail before allocation. If an earlier insertion in the batch has already issued an identity and a later tie is rejected, the service can retire that identity. The rejected batch leaves the score and Undo history unchanged.
