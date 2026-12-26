# Bar action scope

The footer shows the bar caret and the target of whole-bar actions. **Bar actions** shows the current bar until you select one or more bars. One explicitly selected bar is shown as **Selected bar**. A range is shown from the earlier bar to the later bar in either selection direction. The footer shows **All tracks** for a score with multiple tracks and **1 track** for a single-track score.

## Try it with two guitars

1. Choose **Guitar duo, 20 bars** from **Open a score**. Select **Guitar 2** and move the caret to bar 2. The footer shows **Bar actions · Current bar 2 · All tracks**.
2. Select the bar 1 number in **Global view**. The caret remains in bar 2. The action target becomes **Bar actions · Selected bar 1 · All tracks**. You can close the map and Inspector and read the same target with **Edit** closed or open.
3. Focus the score and press Ctrl+X on Linux or ⌘X on macOS. Cut copies bar 1 and clears its contents on both guitars. The score still has 20 bars. Undo restores the original notes on both guitars. See [Editing a score with guitar tracks](track-window.md#work-with-the-whole-score).

The footer reads the acknowledged bar selection and caret from the editor, including endpoints across pages. The target gets room before the shortcut hints. Bar notices wrap under the target as needed and are announced in the same status region. The footer reserves that space while the notice is present so the notice stays clear of the score and map. This display follows the existing [whole-bar actions](sprint1-score-workflows.md#editing-contract).

## Checks

```sh
npm test -- apps/desktop/test/bar-scope.test.ts
npm run typecheck
npm run test:chrome -- apps/desktop/test/bar-scope.chrome.ts
```

The unit tests render the status from real Rust session state. The mounted check measures the text and clipping at 720 × 480, 1280 × 800 and 1440 × 900. It exercises Cut and Undo on the two-guitar exercise and checks the footer across the 16-to-17 page boundary and at the end of the long single-guitar exercise. Another case withholds one Copy receipt at 720 × 480. It checks that the full recovery notice remains visible beside the selection context and that Enter retries the same operation. Native Apple Silicon keyboard and window qualification remains open.
