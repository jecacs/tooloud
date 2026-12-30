# Ghost notes, harmonics and tremolo picking

Select a single note on the staff or in TAB. In **Playing techniques**, choose a mark. Use the same button again to clear it. To change to a different mark or picking rate, clear the active one first.

## Hear a natural harmonic

1. Open a standard guitar score and enter a quarter note on string 1 at fret 7.
2. Select the 7 in TAB and choose **Natural harmonic**. Check the diamond and the same selected note on the staff.
3. Open **Track**. The written note is B5. An ordinary stop at fret 7 sounds B4 (MIDI 71). Touching the string at fret 7 gives the harmonic B5 (MIDI 83).
4. Choose **Play MIDI preview**. Stop, select the diamond on the staff and clear **Natural harmonic**. Listen again. The same note now sounds an octave lower. Use Undo to restore the harmonic.

The written note and fret record the base position throughout. Compare the positions on the open first string of a standard guitar without a capo.

| Touch fret | Harmonic in preview | Sound of the ordinary stop |
|---|---|---|
| 5 | E6 | A4 |
| 7 | B5 | B4 |
| 12 | E5 | E5 |
| 19 | B5 | B5 |
| 24, where available | E6 | E6 |

The preview approximates the partials in equal temperament. At some positions the pitches coincide. Listen for a smoother, sine-shaped tone. The touch must fit the actual instrument. Fret numbers are relative to the capo.

## Touch an octave above a stopped note

On the same guitar, select fret 3 on string 1 and choose **Artificial harmonic**. Stop at 3 and touch at 15. The base sound is G4. Listen for G5. This tool uses a touch twelve frets above a positive stopped fret. On a 22-fret neck without a capo it works up to fret 10. A capo reduces the space available for the touch.

A pitch-preserving change of string or tuning must keep the actual harmonic as well as the pitch of the base note. The same stopped pitch at another fret can give a different harmonic. Clear the mark before a move that cannot preserve both.

## Make one note quieter

Choose **Ghost note** on one member of a chord. Look for parentheses in the staff and TAB. The selected string keeps its pitch and duration. Its preview velocity is half the normal value, rounded up. With the default velocity of 80, it plays at 40. Another string at the same pitch keeps its own attack. A [Dead note](articulation-window.md) instead sounds as an unpitched stroke.

[Export a quiet chord member](score-export.md#export-one-quiet-chord-member) to check the two formats. MIDI preserves the reduced velocity of a separate attack and omits the written sign. Overlapping unisons on the same MIDI part can share the first attack. MusicXML keeps the parentheses on the marked member and omits the playback reduction.

## Repeat a pick within a note

At 120 quarter notes per minute a quarter lasts half a second. Choose a rate on a single quarter note and listen to one string.

| Choice | Attacks during the quarter | Interval at this tempo |
|---|---|---|
| **Tremolo picking, eighths** | 2 | 250 ms |
| **Tremolo picking, sixteenths** | 4 | 125 ms |
| **Tremolo picking, thirty-seconds** | 8 | 62.5 ms |

The strokes start on the written onset and stop at the note's original end. A short last stroke fills the remainder. The note must be longer than the chosen interval. A shorter duration change may require clearing the mark first. Each visit through a repeat starts the pattern again. Tempo changes and practice speed move the attacks with the music.

The score keeps one note and one set of caret positions. A chord mate can sustain over all the strokes. [Tremolo-bar vibrato](tremolo-bar-vibrato.md) changes the pitch of the entire sounding chord.

## Editing and compatibility

Use one ordinary fretted tone with a valid stop. Grace notes, rests, ties and slide or legato endpoints cannot take these marks. Clear another mark on the same tone or a shared tremolo-bar gesture first. The controls apply to individual notes only. Beat and measure copies retain marks on their new tones when the destination supports the stops.

Save a version, change the mark and save again. Compare the note on the two versions. On a fresh open, select the marked string in TAB and verify the corresponding staff note. Use a compatible reader for the project and its history. Earlier readers can refuse a saved version or operation that contains one of the new values even if the latest score has since been cleared.

Harmonics and tremolo picking are available in the linked editor and desktop preview. An [export review](score-export.md) lists these techniques as blockers in MIDI and MusicXML even when the score also contains exportable ghost notes. Clear unsupported marks on a separate working copy if a simpler file is appropriate.

## Checks

From the repository root with the [desktop prerequisites](../../apps/desktop/README.md#set-up-once) installed, check the project history, session facts, performed timing, drawing and window behavior.

```sh
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline --test fretted_techniques
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test fretted_techniques --test fretted_technique_preview
npm test -- apps/desktop/test/fretted-techniques.test.ts packages/notation-adapter/test/fretted-techniques.test.ts apps/desktop/test/fretted-technique-sound.test.ts
npm run test:chrome -- apps/desktop/test/fretted-techniques.chrome.ts packages/notation-adapter/test/fretted-techniques.chrome.ts apps/desktop/test/fretted-technique-sound.chrome.ts
```
