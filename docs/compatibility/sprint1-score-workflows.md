# Score import and whole-bar editing

## First playable example

On Linux, build the [editor and worker](../../apps/desktop/README.md#review-an-imported-score). Import [the single-note guitar fixture](../../tests/fixtures/import/guitar.musicxml). Accept the review, click the open string in the first bar of the TAB and press Ctrl+Shift+C to copy the bar. Type 2, press Enter, then Save. Choose **Edit → Duplicate**. The second bar contains the edited F♯. Select bar 2 in the number row and choose **Edit → Paste**. Cancel once to keep both F♯ notes. Paste again and approve replacement. Bar 1 keeps F♯ and bar 2 plays the original E. Undo and Redo change only the second bar. Save, reopen the project and play it again.

The example exercises three different lifetimes. The saved project retains the music. The open session retains the whole-bar clipboard and Undo history across Save. Reopening starts a new session with an empty whole-bar clipboard and fresh history. Sound comes from the local MIDI preview. Guitar presets and effects require separate support.

## Import coverage

Choose **Import score…** and read the review. Accepting a supported import creates an editable scratch score in a [new tab](../../apps/desktop/README.md#work-with-several-scores). Declining preserves the current document. The original source file stays unchanged. Saving writes a Too Loud project.

| File | Current coverage |
|---|---|
| MusicXML, MXL | The [numbered guitar profile](s3-import.md#numbered-guitar-voices-in-musicxml-and-mxl) requires voice 1 and accepts complete written voices 2 through 4 in their original slots. |
| GP5, GPX | [Legacy import](import-legacy.md) checks the source fields and guitar setup. GPX is the Guitar Pro 6 filesystem format. |
| GP7, GP8 | [Modern import](import-modern.md) checks the container and score declarations, including supported static playback data and independently sounded notes under diagrams. |

The [current track profile](gp-track-projection.md) covers one through eight standard six-string guitars in GP7 and GP8. Each guitar has one staff, one voice, zero capo and supported ordinary rhythms. Multipart files need an explicit matching GP version. For one acoustic guitar, the separate [GP7 and GP8 two-voice profile](gp8-paired-voices.md) also preserves independently timed attacks and voice-scoped dynamics in complete bars. GP5 and GPX retain the single-guitar profile. Read the omissions even when a score can open. Other ensembles, effects, articulations and tempo changes require further work. A different file with the same extension may stay in review or be refused. Preview and edit qualification covers the supported profile. Import currently requires the Linux worker.

For a second walkthrough, [edit a two-guitar project](../../apps/desktop/README.md#edit-two-guitars).

## Choose and edit a range

Select a bar number in **Global view**. Shift-click another number or extend the selection in the score. Drag across the overview to select a range. Clicking a single track cell moves the caret. With the score focused, use Control on Linux and Command on macOS for the letter shortcuts. The macOS bindings still need native verification.

| Action | Result |
|---|---|
| Shift plus Control or Command and Left or Right | Extend across whole bars, including the edge of a loaded window. |
| **Edit → Copy** or **Cut** (C or X with the modifier) | Capture exact events and written rests. Cut also clears their contents while keeping the grid. |
| **Edit → Paste** (V with the modifier) | Replace an equal number of bars with matching meters. Occupied bars require confirmation. A longer copy at a single bar inserts before it. |
| **Edit → Paste before** (Shift and V with the modifier) | Insert new bars ahead of the selection. |
| **Edit → Duplicate** (D with the modifier) | Insert an independent copy after the range. |
| **Edit → Clear contents** | Clear the events in explicitly selected bars and retain the measures and clipboard. |
| **Bar** menu | Insert a bar before or after the target, or confirm deletion of whole bars. At least one bar must remain. |

Right-click for the measure menu. Escape dismisses the menu. A range can span multiple visible staff systems. At a bare caret, **Edit → Clear bar contents** addresses the bar and shows the all-tracks scope when applicable. Delete at a written caret addresses the current note or event. To copy or cut the entire current bar without selecting it, hold Shift with the platform modifier and C or X. An ordinary Copy on a written event takes just [that event](../../apps/desktop/README.md#edit-a-passage). The selection highlight covers linked notation and TAB. The note outline still identifies the active note.

## Editing contract

The [desktop session](measure-session.md) owns the clipboard and interprets selected bars. Each musical action uses the [same transaction service](measure-placement.md) and [durable history checks](measure-storage.md) as note editing. Copy preserves the captured content even if the source changes. The destination gets fresh note and event identities. Staff markings stay with their destination. One effective action adds one Undo step. These gestures are local to the musician's active document. The in-memory clipboard and interactive confirmations provide no authority for an external caller or an AI proposal.

The current limit is 64 bars per gesture, subject to event and identity budgets. Use complete metered bars in one supported pitched or fretted part or across [a supported guitar ensemble](track-session.md#whole-bars). Repeats, ties, grace events, unpitched parts, audio media and other unsupported structures can prevent a whole-bar edit. A refusal leaves the music unchanged.

## Reproduce the checks

Use the locked [development setup](../../apps/desktop/README.md#set-up-once) and run from the repository root.

```sh
cargo test --locked --offline -p librecompose-project-core --test measure_paste
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline --test measure_edits
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test measures --test import_legacy --test import_modern
npm test -- apps/desktop/test/measure-editor.test.ts apps/desktop/test/measure-keys.test.ts apps/desktop/test/measure-overlay.test.ts
./scripts/check-desktop.sh
npm run test:chrome -- apps/desktop/test/measure-workspace.chrome.ts apps/desktop/test/import.chrome.ts apps/desktop/test/workspace.chrome.ts
```

The Chrome suite requires a local preview listener and a browser. Check pointer targets, menu positioning, focus, clipping, selection across the window boundary and shortcut handling on the running desktop as well. A static view or a session test alone cannot establish those results. Native Apple Silicon qualification is outstanding.
