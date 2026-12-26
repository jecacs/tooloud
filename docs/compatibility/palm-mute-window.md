# Palm mute in the score editor

Select a fretted note in the staff or TAB and choose **Palm mute** next to
**Let ring**. The button stays pressed for that tone, the Track inspector
shows **Technique** with **Palm mute** beside its fingering, and the drawing
prints **P.M.** above the TAB. The keyboard returns to the score after the
action. Select another tone of the chord to see its own technique.

Click the active button again to clear the mark. When a tone already has
**Let ring** or **Palm mute**, clear that mark before applying the other.
A chord can show both marks when they belong to different notes. The score
labels indicate the beat. The linked selection, palette and inspector identify
the mark on the selected tone.

Technique edits require a selected fretted note on the current drawing.
The technique buttons are unavailable while the import panel is open.
Finish any fret entry or fingering question, clear a bar range, or wait for
the new drawing to select the target. When a newer revision invalidates the
action, select the tone on the new drawing and make a deliberate edit.

A fret change keeps the mark on the same note. Each toggle takes one Undo or
Redo step. Copy and paste preserve each tone's technique under an independent
note identity. Save and reopen to keep the marks in the saved project.
The [preview plan](palm-mute-playback.md) determines the release of a marked
note independently of its written value.

## Reproduce the checks

Use the repository's [desktop setup](../../apps/desktop/README.md#set-up-once).

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm run typecheck
npm test -- apps/desktop/test/palm-mute.test.ts apps/desktop/test/let-ring.test.ts packages/notation-adapter/test/palm-mute.test.ts packages/notation-adapter/test/let-ring.test.ts
npm run test:chrome -- apps/desktop/test/palm-mute.chrome.ts apps/desktop/test/let-ring.chrome.ts apps/desktop/test/window.chrome.ts
```

The focused tests use the real Rust session and alphaTab's SVG and hit
geometry. The mounted exercises use keyboard and pointer input on the
built-in two-guitar score and an [original GP8 exercise](../../tests/fixtures/import/palm-mute/mixed.gp).
Native window interaction and audible output have separate verification.
