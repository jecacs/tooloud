# Open GP7 slides, Hammer-ons and Pull-offs

Try the generated [Shift slide](../../tests/fixtures/import/transitions/shift-up.gp), [Legato slide](../../tests/fixtures/import/transitions/legato-down.gp), [Hammer-on](../../tests/fixtures/import/transitions/hammer-up.gp) and [Pull-off](../../tests/fixtures/import/transitions/pull-down.gp) examples.

1. Choose **Import score…**, select the file and review the result. Choose **Open imported score**.
2. Select the first note on string 1 through the staff or TAB. Both views show the same connection. In the [two-string exercise](../../tests/fixtures/import/transitions/sibling-shift.gp) the slide belongs to string 6 and the other string keeps its original stop.
3. Choose a different eligible technique, click the active one to clear the pair and use Undo. Save and reopen to check the connection. In the [reused-source exercise](../../tests/fixtures/import/transitions/reused-origin-definition.gp), editing the first link leaves the later occurrence intact.

Choose **Play MIDI preview** to [hear the connection](fretted-transitions.md#hear-the-difference). Both slides glide into the next note. Only Shift slide picks it again. Hammer-ons and Pull-offs change pitch on the beat without another pick.

## Follow a phrase across the bar line

On Linux, open the [two-bar exercise](../../tests/fixtures/import/transitions/cross-bar.gp). The open first string on beat 4 slides to fret 3 on the first beat of bar 2. Select the open string and change **Shift slide** to **Legato slide**. Play both bars. Undo the change and listen for the new pick on the downbeat. Save the score and reopen it to check the connection on the staff and TAB.

The [five-note phrase](../../tests/fixtures/import/transitions/mixed-chain.gp) starts on beat 3 of bar 1. Follow string 1 from fret 7 to 0, 3, 5 and 7. The Pull-off ends on the open string. From there, a Shift slide crosses the bar line. A Legato slide and Hammer-on complete the phrase. A single note can end one connection and begin the next.

## Separate two strings at the same pitch

Import the [unison exercise](../../tests/fixtures/import/transitions/sibling-vibrato.gp). On beat 4 of bar 1 the open first string and fret 5 on string 2 both sound E4. Select each fret in TAB to see which technique belongs to it.

| String | Mark | What to check |
|---|---|---|
| 1 | Shift slide | Follow the open E to fret 3 at the start of bar 2. |
| 2 | Wide vibrato | Change it to **Slight vibrato**. The first string keeps its slide. |

Play both bars, then undo the width change. Save and reopen. Check both strings again.

## Which files qualify

The supported input is an explicitly identified GP7 ZIP with one standard-tuned six-string acoustic guitar (program 24 or 25), no capo, one staff and one voice. The import review identifies a program setting it leaves behind. Existing key, tempo and guitar setup checks still apply. Use full, linear 4/4 bars with ordinary quarter notes, chords and quarter rests. The next note can start on the following beat of the same bar or on beat 1 immediately after beat 4. A rest or a missing stop on that string breaks the connection. The [editor](fretted-transitions.md#cross-a-bar-line) can also create connections across a change of meter.

A qualifying GP7 file can still open when the review discloses omitted archive, score, track, staff or bar presentation. Review those disclosures before choosing **Open imported score**.

Both stops must be on the same string, at different frets, in consecutive attacks. A Shift or Legato slide can rise or fall. A Hammer-on goes up, a Pull-off goes down. A slide must declare exactly one supported outgoing kind. Hammer-on and Pull-off require both the source and destination declarations. The worker checks those declarations against the reader’s actual links at each written occurrence. The session checks the upload identity, carrier and consistent evidence before installing the score.

A separate note may carry Slight or Wide vibrato, including another string in either chord. The note must be clear of every connection. A vibrato mark on either end of a link or a tremolo-bar gesture anywhere in the connected score keeps this combination out of editing. Files with [vibrato alone](gp-vibrato.md) have their own rhythm and format rules.

Missing or conflicting declarations, other slide types, extra voices, repeats, changing dynamics and other unsupported combinations keep the score out of editing. The review retains the reason when the file cannot open with its written techniques intact.

## Checks

The [generated fixtures](../../tests/fixtures/import/transitions/README.md) include controls that the reader alone can interpret identically even though their written declarations differ.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_transitions --test import_connected
npm run test:chrome -- apps/desktop/test/import-transitions.chrome.ts apps/desktop/test/import-connected.chrome.ts
```
