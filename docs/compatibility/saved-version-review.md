# Local saved score review

An open managed project can list its explicit Saves and compare two saved score snapshots through the existing desktop project command. The first example saves a guitar note at fret 0, changes the same note to fret 2, saves again and reopens the project. Its comparison reports one changed note with written E5 → F♯5 and MIDI 64 → 66. Unsaved working edits can remain in the tab while the musician reviews the pair.

The host binds a read to the named live session and its expected working revision. It uses that session's attached writer. Reading saved history has no effect on the working score, session Undo and Redo, or any unrelated import or pending recovery offer. A scratch score has no attached saved history. An accepted recovery can browse its earlier Saves or return an empty list if no explicit Save exists.

## Panel behavior

[Compare two Saves](../../apps/desktop/README.md#compare-two-saves) from the current project's library. A page contains up to 20 Saves, oldest first. You can select one side, change pages and choose the other side. The two sides can refer to the same Save. A later explicit Save refreshes the listing. Comparison cannot overwrite the current version or apply an edit. A separate [Restore action](restore-save.md) uses the explicit Before choice and asks for confirmation before replacing the working score.

The [reader](../../apps/desktop/src/session/saved-version-reads.ts) allows one outstanding history call per window and keeps at most the newest pending request. A five-second wait covers an entire navigation action, even when reaching an earlier page requires several forward reads. Leaving the view retires its result immediately. A timed-out call still holds its slot until the transport settles. The [panel](../../apps/desktop/src/editor/SavedVersionsPanel.tsx) validates the live tab, project, revision, saved head and selected pair before displaying results. Switching away and back invalidates the earlier view. Private desktop history does not grant access to external controllers.

## Desktop requests

- `listVersions` starts with the session and revision. It returns up to 20 Save IDs in ascending order, the current saved head, and the next exclusive cursor. The initial head is null when the history is empty. The next cursor is null at the end. Continuations supply both the cursor and the head from the initial listing. The host checks both against the addressed project.
- `compareVersions` takes the session, revision, expected saved head and an ordered pair of Save IDs. The same Save may appear twice. The host echoes the addressed session, revision, head and ordered pair. Each reply includes the total counts and up to 32 ordered sample rows for ordinary notes and 32 for ordinary rhythmic events, with the respective omitted counts. Each sample has a stable identity and side-specific facts. Locations refer to their own saved snapshots.
- Save IDs are 48 lowercase hexadecimal characters. A newly confirmed Save can produce a different ID at the same working revision and with identical content. Continue a list or compare a selected pair only while its head is current. Refresh when that head changes. Replaying a previous Save returns its original receipt.

A comparison reports score, timeline, media and song metadata flags independently of its rows. A dynamics mark or grace-only change can change the score flag with no ordinary note or event rows. A row can represent a change beyond the fields it displays. Equality requires every count and flag to be clear.

## Limits

Registered originals cause a local review refusal before original files are accessed. Comparison also refuses audio tracks in either selected snapshot, including when the current snapshot has no tracks. The listing checks saved membership without decoding snapshot payloads. Comparisons admit up to 1 MiB of stored payload across the ordered pair. Larger pairs still support listing. The normal 8 MiB storage limit continues to apply to each Save. The complete comparison response is capped at 64 KiB. A confirmed Restore returns an ordinary editor page and its receipt separately from these history reads.

[Host coverage](../../apps/desktop/session/tests/saved_versions.rs) includes replay, pagination and dirty working state. [Controller tests](../../apps/desktop/test/saved-versions.test.ts) exercise delayed and malformed replies. [Mounted checks](../../apps/desktop/test/saved-versions.chrome.ts) verify the comparison, keyboard navigation, reconciliation and focus in the live window. [Session history, saved versions and recovery](../adr/0005-project-history.md)
