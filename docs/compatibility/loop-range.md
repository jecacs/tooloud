# Repeat selected bars in MIDI preview

In the long-guitar example, leave the caret in bar 1 and select bar 2 in the score map. Turn on **Loop bar** and press **Play MIDI preview**. The header shows **Loop 2 · All tracks** and playback starts at bar 2. Stop, Shift-select bar 3, and Play to loop bars 2–3. Selecting the endpoints in reverse order gives the same loop. With no selection, Loop uses the caret bar. With Loop off, Play starts at the caret and continues through the performance.

Loop uses all tracks in the acknowledged score revision. The header keeps the captured range during startup and playback. You can choose a new range while the current one plays. Stop keeps the Loop toggle enabled, and the next Play uses the new selection. The preview adds no project edit or Undo entry.

## Performed range

Each Play also captures the [preview speed](practice-speed.md). An ordinary fractional loop can move a boundary by one frame between passes. This keeps the clock aligned to the exact elapsed time over many repetitions.

The selection can cover up to 64 written bars. Playback starts at the first performed occurrence of the lower bar number and requires the following performed bars to run in order through the upper number. If that first passage jumps away before the end of the range, the preview explains the refusal. The prepared MIDI timeline determines each bar's length.

The preview plays existing holds over one continuous span. A hold crossing the start sounds from the loop entry, and any hold crossing the exclusive end releases there. Holds play continuously across internal barlines. Silent bars can occur within the range. A silent range or a surviving one-frame hold is refused before the audio graph is created.

## Verification

The [editor and sample-clock controls](../../apps/desktop/test/loop-range.test.ts) exercise normalized selection, caret fallback, first-occurrence traversal, frozen ownership, silence, clipping and two wraps. The [mounted and offline render controls](../../apps/desktop/test/loop-range.chrome.ts) exercise the displayed target and the audio at the range boundaries. They use mocked output or offline rendering.

Run the focused checks from the repository root with the desktop dependencies and pinned Rust toolchain available.

```sh
npm test -- apps/desktop/test/loop-range.test.ts apps/desktop/test/preview.test.ts
npm run test:chrome -- apps/desktop/test/loop-range.chrome.ts apps/desktop/test/preview.chrome.ts
```

Native Apple Silicon and physical audio output require separate qualification.
