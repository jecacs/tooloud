# Restore a saved score

Open a managed score and choose **Project library → Saved versions**. Choose a Save under **Before** and select **Restore Save N…**. You can compare two Saves from the same panel before deciding. The Before choice stays selected when you page through the list.

The confirmation names the project and Save. Restore replaces the working score, including unsaved edits. Cancel or Escape keeps the working score and its history. When Restore changes the score, Undo returns to the previous working content in one step and Redo reapplies the change. Restoring identical content keeps both stacks and the editing position. Existing Saves stay in the library. Press **Save project** separately to record the restored content as a new Save.

Stop MIDI preview and finish open input, drag, import, or project decisions before restoring. The chosen Save and the latest Save are checked together. If the latest Save changes while you decide, open Saved versions again and select the source from the refreshed list.

## Check a pending result

If the result is unknown, use **Check Restore result** beside the project library. It checks the original operation, including when a delayed reply and a check reach the project in a different order. While the outcome is unknown, the editor blocks score edits, preview, import, Save, switching scores and closing the document or window. Two outstanding deliveries can temporarily make checking unavailable. Check again when the action becomes available.

Storage uncertainty offers **Leave for recovery**. If the named score or connection remains unavailable, restart Too Loud and open the project to check for recovery. Recovery is not guaranteed. The desktop continues to show the last confirmed working view until it can verify a result or the session ends.

## Supported projects

Restore is available for a managed desktop score with no registered original recordings or audio tracks. The selected Save and the latest Save together must fit within a 1 MiB stored snapshot budget. If you select the latest Save itself, the [size check](../../crates/project-io/src/writer.rs) counts that snapshot twice. Restore uses the existing project file format and the same writer and working history as Save and Undo. A result check after Undo can return the original receipt alongside the newer working score. The desktop keeps that newer score and its history.

## Qualification

The Linux checks use an original guitar example. Save open E, save it again at fret 2, reopen, enter fret 5, and restore the first Save. Verify the same note identity, Undo to fret 5, Redo to open E and a separate third Save. The [managed writer tests](../../apps/desktop/session/tests/saved_versions.rs) and [mounted Chrome tests](../../apps/desktop/test/restore-version.chrome.ts) use isolated libraries. Native Apple Silicon and power-loss qualification remain open.
