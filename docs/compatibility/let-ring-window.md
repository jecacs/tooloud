# Let ring in the score editor

Click a fretted tone in the staff or TAB and choose **Let ring** in the editing
palette. The button stays pressed for that tone, and the Track inspector shows
**Technique** with **Let ring** beside its fingering. The score prints the
effect above the TAB. In a chord, click each tone to see its own button and
inspector state. Click the button again to clear the mark.

The action is available when the selected tone is on the current drawing.
Finish an open fingering question or fret entry, clear a bar range, or wait for
a redraw to select the tone on the new drawing. An edit that encounters a
newer score revision requires a deliberate new action on that revision.

Changing the fret keeps the original tone and its mark. Undo or Redo takes one
step for each toggle. Duplicating the bar copies its marked tones and gives
the copies independent note identities. Save and reopen to keep the marks
in the saved project.

The [preview plan](let-ring-playback.md) releases a marked tone at the next
same-string attack in its voice, an earlier silence or the end of the bar.
Written length and linked staff and TAB positions still follow the score.

## Reproduce the checks

Use the repository's [desktop setup](../../apps/desktop/README.md#set-up-once).

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm run typecheck
npm test -- apps/desktop/test/let-ring.test.ts packages/notation-adapter/test/let-ring.test.ts
npm run test:chrome -- apps/desktop/test/let-ring.chrome.ts
```

The unit tests use the real Rust session and alphaTab's SVG and hit geometry.
The Chrome suite uses a disposable project library, an offline preview context
and an [original GP8 exercise](../../tests/fixtures/import/let-ring/ring.gp).
Native window interaction and audible output have separate verification.
