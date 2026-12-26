# Follow playback in the score and TAB

Open **Guitar riff, 256 bars**, go to bar 16 and start MIDI preview. **Follow playback** turns on for this Play. The sheet keeps the written bar and its linked staff and TAB in view when they fit. In an overwide bar it scrolls sideways as the green line approaches an edge. Bar 17 can appear in the sheet while the caret and score map still show the original editing page.

The playback page is read-only. The sheet labels it **Playback view · Read only** and offers **Return to editing**. Clicking the playback ink returns to the editor. Use a separate click to select a note after the editor returns. While the editing target is out of sight, note changes, clipboard commands and history actions are unavailable. The score continues to accept intentional navigation and Space for Stop.

Scrolling takes over the viewport for this Play. The **Follow playback** toggle resumes from the live bar when input is ready. Finish or cancel a typed fret or an open score decision before resuming. Turning following off returns to the edit page. Stop, the end of preview and score replacement also return to the editor. A track change continues the current preview on the same timeline and gives the editor control of the viewport. The loop retains the range captured at Play. The next Play starts with following enabled.

If you scroll a pending fret out of view during preview, using a bar navigation control or choosing a track brings the same fret back into view and returns keyboard focus to the score. The footer keeps showing the current bar. Use the control again with the fret visible to navigate. **Return to editing** also brings the fret back, and Stop is available while it is out of view.

## What changes during playback

The audio clock and its [written anchors](score-playhead.md) drive the marker. In the loaded page it uses the editor's installed drawing. Beyond that page the sheet requests at most 16 bars around the playing position. The Rust session supplies the projection for the current revision, active staff and voice. The final window can overlap the editable page so its last bar lands at the end of the score.

The sheet keeps one read and one passive layout in flight. A newer demand replaces the one waiting behind each active operation. It checks read and drawing ownership before showing either one, including when a new Play starts at the same bar. The editing drawing stays mounted. Playback page requests leave the caret, range, Undo history and project status alone. If a current read or layout fails or misses its deadline, the sheet returns to the editor and offers another attempt through **Follow playback**.

## Verification

The [page and owner controls](../../apps/desktop/test/follow.test.ts) exercise the ordinary boundary, final-page overlap, a reversed muted loop, late responses, same-revision replay, invalid projections, timeout, replacement and viewport offsets. The [mounted controls](../../apps/desktop/test/follow.chrome.ts) use the Rust session, the linked renderer and a silent 48 kHz clock. They hold the read and layout across the boundary, check the installed line against the ink and viewport, and attempt input while the editing target is unavailable.

```sh
npm test -- apps/desktop/test/follow.test.ts apps/desktop/test/playhead.test.ts
npm run test:chrome -- apps/desktop/test/follow.chrome.ts apps/desktop/test/playhead.chrome.ts
```

Native Apple Silicon and physical audio output require separate verification.
