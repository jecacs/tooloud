# 0005 — Session undo, saved versions and recovery

20 December 2026 · D-07 · Option C selected by the owner · [Development plan](../development.md#decisions-and-failure-responses) · [Commands](../architecture/06-command-system.md) · [Storage](../architecture/13-storage-and-recovery.md)

## Decision

A musician can undo an edit during a session and return to an earlier saved mix months later. These actions have different lifetimes. Crash recovery has a third purpose, to preserve work that may never have been saved deliberately. This decision resolves the open save model in D-07 and extends [ADR 0003](0003-foundations.md#commands-and-durable-identity). Rust remains the only project authority.

| Mechanism | Musician's action | Lifetime and result |
|---|---|---|
| Session history | Undo or Redo one accepted edit or batch | The current open session. Restore content and IDs at a newer revision. A fresh edit clears redo. Closing ends both stacks. |
| Saved versions | Explicitly save, inspect differences, audition or restore an earlier version | Keep each confirmed version available across sessions. A later save or restore preserves prior versions and their referenced media. |
| Recovery journal | Resume interrupted work | Recover the last confirmed working state and operation receipts separately from explicitly saved versions. Offer recovery after interruption. Never automatically promote recovered work to a saved version. |

A document revision orders changes. An operation ID identifies a request across retries. A transaction ID identifies its accepted change. A saved version identifies a confirmed snapshot. These identities serve different purposes. An [AI work version](0004-ai-studio.md#from-an-idea-to-one-edit) is a candidate until accepted. Only a separate Save records an explicit project version.

## Session rules

- An effective edit, Undo or Redo publishes one newer revision. A batch has one undo step. Restore existing entity IDs with their original meaning. Keep selections and layout outside history.
- A failed request or an edit with no change to the complete musical state leaves the revision and both stacks intact. Compare spelling, fingering and explicit overrides as well as sound. A deliberate enharmonic edit can change the document even when MIDI is unchanged.
- Undo leaves the original operation receipt intact. An identical retry after Undo returns its original outcome without reapplying the edit or changing the redo stack. Reusing the same operation ID with different intent is a conflict. The ID is bound when the service accepts the request, including a request that changes nothing. A rejected request records no receipt and binds nothing, so the client can correct it and send it again under the same ID. This sentence clarifies the rule after the [M0.3 architecture review](../compatibility/m0.3-command-history.md#architecture-review) and changes no decision.
- Save leaves both stacks intact and records exactly the snapshot that finished saving. A failed save keeps the previous saved version. Later edits remain unsaved even if a save of an older snapshot completes. Returning to the saved content through Undo can be clean at a newer revision.
- Closing a changed session offers Save, Discard or Cancel. A failed Save leaves the session open. Discard explicitly records the disposition of the unsaved work before closing. Cancel keeps the session open and its history intact. Discard never deletes original recordings or earlier versions.

## Reopening and comparison

Normal open starts at the selected saved version with empty undo and redo stacks. Accepting recovery also starts a fresh session with empty stacks. Preserve a clear distinction between unsaved recovered changes and the last confirmed save. Recovery respects recorded discards and reconciles take registrations. Neither recovery nor restoring a version silently renews permissions or replays commands.

Compare saved versions by stable entity identity and musical content. For sound comparison use each version's acknowledged sound state, sources, routing and plugin identities. Compare the same passage at matched audition level. If a plugin, media file or verified sound state is unavailable, explain the limitation and retain the musical comparison. Never silently substitute the current mix.

Restoring a saved version into an open project is one undoable change to the working document at a newer revision. Preserve later saved versions. The musician can save the result as a new version. Merely inspecting or auditioning another version changes neither the document nor its history.

## Implementation and evidence

| Step | Required proof |
|---|---|
| [M0.3](../plan/core.md#m03) | In memory only. Edit `g1` from fret 0 to 2, Undo, retry the original edit, then Redo. Observe fret 0 after the retry and fret 2 after Redo. A new service session opened on a snapshot starts with empty stacks. No disk, Save API, version browser or recovery journal is required. |
| [P1](../plan/project-and-mcp.md#p1) | Save V1, edit and save V2, then reopen. Undo cannot reach the previous session. Compare V1 and V2, restore V1, undo the restore and verify both saved versions remain. Exercise interrupted writes, unsaved recovery and explicit discard. |
| [P2](../plan/project-and-mcp.md#p2), [A6](../plan/audio.md#a6) and [S5](../plan/editor.md#s5) | Restore and audition two versions with different acknowledged sounds. Verify failed restoration is visible. Compare local excerpts without changing the active mix or interrupting a take. |

The storage backend, space usage and sound reproducibility require separate evidence in their owning packages. Preserve references needed to restore saved versions. Keep the existing single-writer, receipt and original-media guarantees.
