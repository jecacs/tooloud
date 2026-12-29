# Open GP7 slides, Hammer-ons and Pull-offs

Try the generated [Shift slide](../../tests/fixtures/import/transitions/shift-up.gp), [Legato slide](../../tests/fixtures/import/transitions/legato-down.gp), [Hammer-on](../../tests/fixtures/import/transitions/hammer-up.gp) and [Pull-off](../../tests/fixtures/import/transitions/pull-down.gp) examples.

1. Choose **Import score…**, select the file and review the result. Choose **Open imported score**.
2. Select the first note on string 1 through the staff or TAB. Both views show the same connection. In the [two-string exercise](../../tests/fixtures/import/transitions/sibling-shift.gp) the slide belongs to string 6 and the other string keeps its original stop.
3. Choose a different eligible technique, click the active one to clear the pair and use Undo. Save and reopen to check the connection. In the [reused-source exercise](../../tests/fixtures/import/transitions/reused-origin-definition.gp), editing the first link leaves the later occurrence intact.

Choose **Play MIDI preview** to [hear the connection](fretted-transitions.md#hear-the-difference). Both slides glide into the next note. Only Shift slide picks it again. Hammer-ons and Pull-offs change pitch on the beat without another pick.

## Which files qualify

The supported input is an explicitly identified GP7 ZIP with one standard-tuned six-string acoustic guitar (program 24 or 25), no capo, one staff and one voice. The import review identifies a program setting it leaves behind. Existing key, tempo and guitar setup checks still apply. Use full, linear 4/4 bars with ordinary quarter notes, chords and quarter rests. Both ends of the connection must be in the same bar in the source file. The editor can also create a link across a bar line after import.

Both stops must be on the same string, at different frets, in consecutive attacks. A Shift or Legato slide can rise or fall. A Hammer-on goes up, a Pull-off goes down. A slide must declare exactly one supported outgoing kind. Hammer-on and Pull-off require both the source and destination declarations. The worker checks those declarations against the reader’s actual links at each written occurrence. The session checks the upload identity, carrier and consistent evidence before installing the score.

Missing or conflicting declarations, an inferred destination across a rest, other slide types, extra voices, repeats, changing dynamics, other techniques on the imported guitar and combinations outside the profile keep the file out of editing. An unmarked score and a score with [written vibrato](gp-vibrato.md) have their own acceptance rules.

## Checks

The [generated fixtures](../../tests/fixtures/import/transitions/README.md) include controls that the reader alone can interpret identically even though their written declarations differ.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_transitions
npm run test:chrome -- apps/desktop/test/import-transitions.chrome.ts
```
