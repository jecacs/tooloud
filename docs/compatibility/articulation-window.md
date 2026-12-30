# Edit a guitar articulation in the score and TAB

Select a fretted note in the staff or TAB. In the **Notes** palette, choose
**Dead note**, **Staccato**, **Accent**, **Heavy accent** or **Tenuto**.
The button stays pressed for the selected tone. The Track inspector lists its
**Technique** beside its fingering. After activating the button, the keyboard
returns to the score.

For [Ghost notes, harmonics and tremolo picking](fretted-techniques.md), use **Playing techniques** on one selected note. The inspector identifies the base pitch, touch position and preview pitch of an active harmonic.

Each tone of a chord can carry its own mark. A tone with an articulation shows a clear
instruction and offers just its active technique button. Use that button to
clear the mark before choosing another. The same rule applies to **Let ring**
and **Palm mute**. [Vibrato](note-vibrato.md) offers a direct change between its two widths.

A dead note has an X head on the staff and an `x` on its TAB string.
Either sign selects the same tone. The preview plays an unpitched stroke.
The caret and inspector still report its fingering. Changing the fret keeps
the mark on that tone. Clearing the mark reveals the current fret and restores
pitched preview.

Technique controls require the score drawing for the selected note to be
current. Finish pending fret entry, resolve a question, or clear a bar range
to edit the selected tone. Import review, project prompts and a read-only
playback page also disable the controls. Stop or return to editing to work on
the edit page again. A successful edit that advances the revision stops the
current preview.

One toggle takes one Undo or Redo step. Whole-bar copy and paste preserve each
tone's mark under an independent identity. Save and reopen to keep the marks
with the written music.

## Verify the linked editor

Use the repository's [desktop setup](../../apps/desktop/README.md#set-up-once).
The focused tests use the real Rust session. The mounted tests exercise the
built-in two-guitar score, the original mixed-articulation GP8 exercise, the
keyboard order and the passive playback page with a silent clock.

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm run typecheck
npm test -- apps/desktop/test/articulation.test.ts apps/desktop/test/palm-mute.test.ts apps/desktop/test/let-ring.test.ts
npm run test:chrome -- apps/desktop/test/articulation.chrome.ts apps/desktop/test/palm-mute.chrome.ts apps/desktop/test/let-ring.chrome.ts apps/desktop/test/window.chrome.ts
```

See also [linked rendering](articulation-rendering.md),
[playback behavior](articulation-playback.md) and
[playback follow](playback-follow.md).
