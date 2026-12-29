# Bend one string

On a standard guitar, enter fret **3** on string 1. Select it in the TAB and choose **Bend** under **Playing techniques**. In the dialog choose **Bend**, then **Apply**. The pitch now rises from G to A. The TAB still reads 3 and the staff still shows written G5.

Choose **Play MIDI preview** from the beginning of the bar. At 120 quarter notes per minute a quarter note lasts half a second. The initial bend reaches A halfway through the note, after 250 ms. To delay the arrival, stop playback, select the same note on the staff and change the second point’s time to 75%. Play again. You should hear the pitch reach A after 375 ms.

## Shape the curve

The horizontal axis follows the note from 0% to 100%. The vertical axis measures the rise above the fretted pitch in semitones. Two semitones make one whole tone. Each section travels at a constant rate in cents. A horizontal section holds the pitch steady. The miniature curve next to a note shows the peak in cents. A circled number identifies the string on the staff and on a TAB shape moved to clear a neighboring mark.

| Starting shape | What you hear |
| --- | --- |
| Bend | Start at the fret, rise two semitones by the middle of the note, then hold. |
| Pre-bend | Attack two semitones above the fret and keep that pitch. |
| Release | Attack two semitones above the fret and lower the pitch to the fret. |
| Bend and release | Rise two semitones by the middle of the note, then return to the fret. |

Drag a point or enter its time and height. The first and last times stay fixed. Interior times use whole percentages in increasing order. Add or remove interior points to use between two and four points in total. Heights run from 0 to 6 semitones in half-semitone steps. At least one point must rise above the fret.

**Apply** writes the complete shape in one edit. **Clear** removes the bend when you apply the change. **Cancel** or Escape leaves the score alone before submission. One Undo reverses an applied edit. If the editor offers **Check edit result**, let it resolve that operation before making another edit.

## Play a chord

Add string 2 at fret **8** beside fret **3** on string 1. Both strings sound G4. Bend just the first string. The second G stays in place. Each bent attack gets its own pitch path and retains its written rhythm and velocity. Changing [practice speed](practice-speed.md) stretches the entire curve with the note. Each loop pass uses its own exact start and end frames.

Select a single stopped tone whose fret matches its sounding pitch and fits the current tuning and capo. The bend must stay within the MIDI pitch range. Clear any tie, [transition](fretted-transitions.md), Let ring, Palm mute, articulation or [vibrato](note-vibrato.md) on that tone first. Clear [tremolo-bar vibrato](tremolo-bar-vibrato.md) on the shared attack. Open strings, grace notes and rests cannot carry a bend. A different tone in the chord can keep its own technique. If another voice uses the same string at the same time, you can still adjust or clear the bend. The string conflict warning remains until you resolve the overlap.

## Save and compare

Save a rising bend, move its middle point and save again. Compare these two versions. Look for one changed note and the two different times even if both versions start and finish at the same pitches. A copied beat or bar carries the shape to the new note. Restoring an earlier Save brings back its own curve. A recovered working copy can include unsaved changes.

The Rust project stores a curve on the fretted note. Each point is a pair of integers giving its time percentage and its height in quarter tones. For example, `[[0,0],[50,4],[100,4]]` is the starting Bend. The local editor sends one `setBend` edit with the current note name and a required `bend` value, either a curve or the string `"off"`. This action uses the current linked selection and grants no automation permissions.

Unmarked records keep their encoding. A marked snapshot includes the optional `bend` array. The placed note uses the same array in its fourth slot. No database migration is needed. Earlier readers may refuse marked projects, operations or recovery data. Clearing a shape leaves earlier marked versions in history, so keep a compatible application for those versions.

Try a [GP7 score with an existing bend](gp-bends.md) to edit the same points after import.

## Checks

From the repository root with desktop dependencies installed, check the session, linked editor and offline instrument.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test bend --test bend_preview
npm test -- apps/desktop/test/bend.test.ts apps/desktop/test/bend-sound.test.ts
npm run test:chrome -- apps/desktop/test/bend.chrome.ts apps/desktop/test/bend-sound.chrome.ts packages/notation-adapter/test/bend.chrome.ts
```

These checks exercise the local editor and desktop preview. Physical listening, external MIDI output and other instruments need separate qualification.
