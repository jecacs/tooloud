# Editing a score with guitar tracks

## Open the example

Choose **Guitar duo, 20 bars** from **Open a score**. In **Global view**, select **Guitar 2** or its cell in bar 1, click the opening high E in TAB, then type **2** and press **Enter**. TAB shows fret 2 and the staff shows written F♯5 for the same selected note. Switch to **Guitar 1** to see its open string. The second guitar also has a note on beat 2.

Track buttons in **Inspector** and **Global view** keep the current musical position when they switch tracks. A bar cell moves to the start of its bar on that track. Use the map's arrow keys to reach another cell or the bar-number row, then use Enter or Space to activate it. The focused cell, the editing caret and the MIDI preview position have distinct markers. When both panels are hidden, the document strip holds the track buttons.

Note entry resumes when the requested track and bar window are drawn. A redraw of the same bar window during ordinary note edits keeps rapid input available.

## Manage the active track

[Add, reorder or remove a guitar](../../apps/desktop/README.md#manage-guitar-tracks) or [a standard bass](standard-bass.md) in the Track inspector. The map follows the new order. Listening settings follow a surviving part across a move. Deleting its row removes its preview controls, including any active solo. Undo restores the music with fresh default controls for that part. [The window checks](../../apps/desktop/test/track-window.chrome.ts) exercise track actions on the same score.

## Work with the whole score

A track displays all its staves together with the linked TAB where available. Note edits follow the active staff. Select a bar number or drag across the map to select a range on all tracks. The **Edit** and **Bar** menus show that scope for whole-bar commands. Each accepted operation uses one history entry, and replacing occupied bars requires confirmation even when the occupied bar is on another track.

The palette's note and rest removal is available after clearing the bar selection. Use **Clear contents on all tracks** or press **Delete** with the whole-bar selection active to clear the selected bars.

MIDI preview plays all tracks through the shared volume. Save records both parts as one project. Reopening starts a new session with fresh drawing handles, clipboard and history.

The same editor controls apply when opening a supported multitrack GP7 or GP8 container after source review. The editable multipart import profile is one to eight standard six-string guitars with shared measures. Read the review for the file's eligibility, omissions and techniques.

## Reproduce the checks

Use the repository's [desktop setup](../../apps/desktop/README.md#set-up-once).

```sh
npm run typecheck
npm test -- apps/desktop/test/track-panels.test.ts apps/desktop/test/panels.test.ts apps/desktop/test/frame.test.ts
npm run test:chrome -- apps/desktop/test/tracks.chrome.ts
```

The Chrome tests use the desktop bridge, the [original two-guitar GP fixture](../../tests/fixtures/import/tracks/README.md) and an offline preview context. The tests cover the all-track MIDI plan and desktop interactions in Chrome. Audible playback and native Apple Silicon window behavior require separate checks.
