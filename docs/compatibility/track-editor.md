# Track selection in the score editor

## Edit the two-guitar exercise

Run the [desktop score workspace](../../apps/desktop/README.md#score-workspace) and open **Guitar duo, 20 bars**. Select the second guitar, pick the open first string in bar 1 and type 2 followed by Enter. Its TAB shows fret 2 and its staff shows written F♯5. The first guitar still plays its open string. Click the edited note on the staff and raise it by a semitone. Its TAB now shows fret 3. Undo and Redo follow the affected region. When history takes you to a different track and lands on a single fretted note, the caret follows that note's string so the next fret edit targets the same note.

A track button keeps the current bar and exact onset in empty time. When the destination has a note or rest covering that position, the caret goes to its start. Clicking a cell in Global view selects the track and the first caret stop in the indicated bar. Switching tracks keeps a whole-bar range at the same score revision and closes its previous confirmation. Whole-bar edits target the shared grid. Note, rest and duration gestures use the active staff.

## Session behavior

The ordered editor queue settles a waiting fret on the original staff before leaving it. A refused edit leaves that staff active. A question remains open for the musician to answer or cancel. An activation reports success when the requested placement is installed or already active. A blocked activation or invalid page returns failure and prevents its dependent keys from editing the previous staff. A delayed click aimed at a different part must be made again on the current sheet.

Note input admitted by the sheet also carries the active part and ordered bars into the queue. An intervening move to another window, a track change through history, or a score replacement discards input meant for the previous sheet, even if a later move returns to the original part and bars. Rapid input within the same part and bar window can continue across successful edits and between staves in that part. Once the new sheet is ready, a fresh edit uses its current position.

Rust returns the caret stops, voices and session authority. The editor checks the complete ordered stop list against the destination voice in the current window before switching. The check covers event identity, gap boundaries, empty-time grids, a kept exact onset and each stop's position within its drawing cell. A neighboring voice can supply the actual bar end for a short terminal gap. If the projection supplies only an upper bound for that gap, the editor checks that the returned positions stay within bounds and in order. A successful read installs navigation fields and retains the current score, saved project status, clipboard and history metadata from the editor's acknowledged actions. The full score and Rust session remain shared by history, bar commands and playback. Track navigation alone leaves the current preview running.

## Run the focused checks

Use the [locked desktop setup](../../apps/desktop/README.md#set-up-once) and run from the project root.

```sh
npm run typecheck
npm test -- apps/desktop/test/track-editor.test.ts apps/desktop/test/queue.test.ts apps/desktop/test/measure-editor.test.ts apps/desktop/test/typing.test.ts apps/desktop/test/answers.test.ts apps/desktop/test/song.test.ts
```

The track tests run the Rust session with the original guitar exercise. Delayed, invalid and failed replies use test ports around that session. The preview continuity test uses a recording player. Mounted focus and drawing, the imported-file workflow, audible playback and native qualification have separate checks.
