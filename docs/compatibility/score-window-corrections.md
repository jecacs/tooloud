# Score window corrections

## Sheet scrolling and visible edits

The sheet scrolls the drawing. The surrounding score region anchors the notice for deferred bar commands and the live text describing the caret. The live text has a clipped, absolutely positioned box after the music in document order. Its former static position added 52 pixels of document overflow for a blank score at 1280 × 800. The long guitar example brought the document height to 1736 pixels in a 1440 × 900 viewport.

Explicit insets pin the clipped box within the score region, and its text remains available to assistive technology. The deferred-command notice stays in view while the sheet is scrolled. Horizontal scroll margins use the paper's side padding so a line that fits the paper can return to its left edge. An attached warning has enough width to reach its beat near the far edge of a bar. A wider warning can keep its own content width up to the existing limit.

## Reproduce the checks

Use the [desktop setup](../../apps/desktop/README.md#set-up-once) and run from the repository root.

```sh
npm run typecheck
npm test -- apps/desktop/test/measure-overlay.test.ts apps/desktop/test/measure-editor.test.ts apps/desktop/test/frame.test.ts apps/desktop/test/preview.test.ts
npm run test:chrome -- apps/desktop/test/workspace.chrome.ts apps/desktop/test/layout.chrome.ts apps/desktop/test/preview.chrome.ts apps/desktop/test/dense.chrome.ts apps/desktop/test/ledger.chrome.ts
```

The browser checks use the real Rust session. The pane test saves into a temporary project library that the suite removes after closing the browser. At 1440 × 900 open the long guitar example and go to bar 16. The caret and the frame should be visible with vertical scroll on the sheet and zero overflow on either document axis. At 720 × 480 repeat at 200 percent with each side pane. The layout test holds a zoom redraw after scrolling to bar 16 and presses Cut. The notice stays inside the visible paper and clears when the drawing settles. No edit is submitted. Use the existing dense bars to check the TAB fret target, the clef and ledger space when returning to a line that fits, and the warning for fret 23. The line check measures paper width on a full-width sheet and with both side panes open. The redraw check keeps the selected fingering visible until it is committed to both representations.

The waveform checks load the production preview transport as a Vite-served browser module. The single-note controls at 44.1 and 48 kHz and the bar-loop control use `OfflineAudioContext`. Their evidence covers rendered buffers in Chrome. Native window and hardware playback qualification require their own runs.
