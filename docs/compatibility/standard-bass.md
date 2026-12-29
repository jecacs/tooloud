# Write a four-string bass line

Choose **Bass, 4 strings** in **Open a score** for eight empty 4/4 bars in a neutral key. To put the same instrument beside a guitar, stop playback, open **Track actions** in the Track inspector and choose **Bass, 4 strings** under **Guitar preset**. Choose **Add bass**. The new track shares the score's bars, tempo and rehearsal points.

## Find the notes

Start on the lowest TAB line and enter an open fourth string. Select the same note on the staff. The octave-down bass clef shows E2 and preview plays E1. String 1 is the highest line.

| TAB string | Written open | Sounding open | MIDI key |
| --- | --- | --- | --- |
| 1 | G3 | G2 | 43 |
| 2 | D3 | D2 | 38 |
| 3 | A2 | A1 | 33 |
| 4 | E2 | E1 | 28 |

Use frets 0 through 20. The open third string and fret 5 of string 4 both sound A1. Check the string and fret on the TAB when choosing a fingering from the staff. On string 1, fret 20 sounds D♯4 in the opening key. The written accidental can change with the key. [Changing clef](bar-context.md) moves the written notes without changing the instrument's sounding octave.

## Hear the parts separately

In the Track inspector, choose **Play tuning** to hear the open strings from low to high. This preset has fixed tuning and no capo. A compatible guitar in the same project keeps its own setup controls.

1. On a standard guitar, place a quarter on string 6, fret 0, on beat 1. Add a bass.
2. On the bass, put a quarter on string 4, fret 12, at the same position. Both notes sound E2.
3. Start MIDI preview and mute each part in turn in **Global view**. Both tracks have their own listening controls. Stop and change only the bass fret to 0. It now sounds one octave below the guitar.
4. Save the project, close it and reopen it. Select the bass row to verify the four TAB strings, open E and independent guitar part.

Desktop preview uses the existing synthesized sound. Its track mix is for listening. The pitches, stops and parts belong to the written project.

## Score and history

You can combine up to eight supported guitars and basses in total. [Track and voice commands](track-editor.md) work in written order without audio tracks. Whole-bar edits affect the shared grid. Each track keeps its own notes, voices and fingering. A [repeat](repeat-sections.md) applies across the ensemble. Clear repeats before making structural changes.

The local editor identifies the standard bass from the full fretted setup, including the sounding tuning and written transposition. A saved instrument with exactly those values uses the same profile. An explicitly written clef takes precedence over the instrument's default. No instrument conversion or tuning migration is required.

Use a compatible reader when returning to working changes or retained history. Older versions can reject a pending bass addition. Even if they open a later Save, they can show the previous default clef on a staff without an explicit mark or lack the mixed-track controls. Adding a local bass does not change import eligibility.

## Checks

From the repository root with the [desktop prerequisites](../../apps/desktop/README.md#set-up-once) installed, check the operation record, session, editor, linked drawing and offline pitch measurements.

```sh
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline --test standard_bass
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test standard_bass
npm test -- apps/desktop/test/standard-bass.test.ts
npm run test:chrome -- apps/desktop/test/standard-bass.chrome.ts apps/desktop/test/standard-bass-sound.chrome.ts
```
