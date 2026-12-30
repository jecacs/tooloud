# Score window corrections

## Sheet scrolling and visible edits

The sheet scrolls the drawing. The surrounding score region anchors the notice for deferred bar commands and the live text describing the caret. The live text has a clipped, absolutely positioned box after the music in document order. Its former static position added 52 pixels of document overflow for a blank score at 1280 × 800. The long guitar example brought the document height to 1736 pixels in a 1440 × 900 viewport.

Explicit insets pin the clipped box within the score region, and its text remains available to assistive technology. The deferred-command notice stays in view while the sheet is scrolled. Horizontal scroll margins use the paper's side padding so a line that fits the paper can return to its left edge. An attached warning has enough width to reach its beat near the far edge of a bar. A wider warning can keep its own content width up to the existing limit.

## Scroll the score while a panel is open

In the Linux desktop window, scroll a long score and open the [import review](../../apps/desktop/README.md#review-an-imported-score). Scroll through the report. The sheet's scrollbar should stay behind the report. Decline the import and scroll the score again to see the thumb return.

For the other side of the window, scroll the editing palette, open **Project library** and [compare two Saves](../../apps/desktop/README.md#compare-two-saves). Close Saved versions once with Escape. The project list remains readable. Close the library to see the palette's scrollbar again when you scroll.

On Linux, WebKit can paint a floating thumb above another panel even when the panel receives the pointer. The [window](../../apps/desktop/src/workspace/DocumentWindow.tsx) checks the space used by scrollbars in a separate scrollbox. If they use no layout space, the [frame](../../apps/desktop/src/workspace/frame.css) hides the underlying sheet bar during import review and the palette bar while the library is open. The panels keep their own scrolling. You can scroll the visible part of the underlying area with the wheel. Close the panel to drag the underlying thumb. Scrollbars that reserve space keep their usual layout.

## Reproduce the checks

Use the [desktop setup](../../apps/desktop/README.md#set-up-once) and run from the repository root.

```sh
npm run typecheck
npm run test:chrome -- apps/desktop/test/overlay-scrollbars.chrome.ts
npm test -- apps/desktop/test/measure-overlay.test.ts apps/desktop/test/measure-editor.test.ts apps/desktop/test/frame.test.ts apps/desktop/test/preview.test.ts
npm run test:chrome -- apps/desktop/test/workspace.chrome.ts apps/desktop/test/layout.chrome.ts apps/desktop/test/preview.chrome.ts apps/desktop/test/dense.chrome.ts apps/desktop/test/ledger.chrome.ts
```

The browser checks use the real Rust session. The pane test saves into a temporary project library that the suite removes after closing the browser. At 1440 × 900 open the long guitar example and go to bar 16. The caret and the frame should be visible with vertical scroll on the sheet and zero overflow on either document axis. At 720 × 480 repeat at 200 percent with each side pane. The layout test holds a zoom redraw after scrolling to bar 16 and presses Cut. The notice stays inside the visible paper and clears when the drawing settles. No edit is submitted. Use the existing dense bars to check the TAB fret target, the clef and ledger space when returning to a line that fits, and the warning for fret 23. The line check measures paper width on a full-width sheet and with both side panes open. The redraw check keeps the selected fingering visible until it is committed to both representations.

The waveform checks load the production preview transport as a Vite-served browser module. The single-note controls at 44.1 and 48 kHz and the bar-loop control use `OfflineAudioContext`. Their evidence covers rendered buffers in Chrome. Native window and hardware playback qualification require their own runs.
