# Export a score to MIDI or MusicXML

Use the native editor on Linux to give another musician a local copy. MIDI follows the performance through the repeats. MusicXML keeps the written bars and their repeat signs.

## Try one bar

1. Choose **Import score…** and select the [one-bar guitar exercise](../../tests/fixtures/import/guitar.musicxml). Review it and choose **Open imported score**. Stop playback and finish any pending fret entry.
2. Open **Song** in the inspector and choose **Export score…**. Select MIDI and enter **First exercise** as the file name. Leave out the extension.
3. Choose **Review export**. Check the score revision, part count, destination, file name and reported limitations. The review itself creates no file. Choose **Export file** to create **First exercise.mid**.
4. Repeat with MusicXML to create **First exercise.musicxml**. The different extensions let both files keep the same stem.
5. In a MIDI reader, check a single E4 on the first beat and silence through the end of the bar. In a notation reader, check written E5, string 1 at fret 0, and three quarter rests. The guitar sounds an octave below the writing.

Find both files in **Too Loud Exports** in your home folder. On Linux the first approved write can create this directory. The editor needs permission to create a private directory with read, write and search access for the owner. It will refuse a name that points to a different object or a shared directory. Use a new name for each version. The editor keeps existing files intact. Use letters and numbers with optional spaces, hyphens or underscores inside the name. Start and end with a letter or number. The limit is 80 UTF-8 bytes.

Use a local filesystem. On Linux the export directory and the configured project library must be separate locations on the same verified mount. This initial file check can also decline two unrelated directories on separate volumes. If the editor cannot verify the locations, it leaves the destination alone. On macOS, automatic creation is unavailable. The folder must already exist with owner-only permissions (0700). Native Apple Silicon checks are pending.

## Export one quiet chord member

1. In a standard guitar score with no capo, enter a quarter-note chord using open strings 1 and 2. Select string 2 and turn on **Ghost note** in **Playing techniques**.
2. Open **Song**, choose **Export score…**, and choose **Review export** for MIDI. The review counts one written ghost sign that MIDI omits. Choose **Export file**, then check the first beat in a MIDI reader. String 1 sounds E4 (key 64) at the default velocity 80. String 2 sounds B3 (key 59) at velocity 40. Both end after one quarter note.
3. Review MusicXML and check its disclosure about quieter playback. Approve the file and open it in a notation reader. The written E5 and B4 share one quarter-note onset. Only B4 on string 2 at fret 0 has a parenthesized notehead. The linked score keeps both original notes and the mark.

## What goes into the file

The export covers the entire working score, including committed edits since the latest Save. A scratch score can be exported before its first Save. A selection, current page, playback speed, practice loop, mute or solo has no effect on the file. Export leaves the project and Undo history in place. Undo cannot remove a file you exported.

| Feature | MIDI | MusicXML |
|---|---|---|
| Time | One track per part, with a separate tempo and meter track. Includes silent tails. | Written measures, meter, tempo and voice positions. |
| Pitch and fingering | Sounding pitches and velocities. Overlapping unisons on the same route can share an attack. | Written pitch, octave transposition, technical string and fret. |
| Repeats | The played visits, including the return to an earlier bar. | Counted repeats and supported first and second endings. |
| Rests | Elapsed silence. | Authored rests stay distinct from gaps in a voice. |
| Ties | A held sound over the joined spans. | Matching written connections where the same endpoints can be named on every relevant pass. |
| Ghost notes | A separate attack plays at half its effective velocity, rounded up to at least 1. The written sign is omitted. | The marked notehead has parentheses. The quieter playback is omitted. |

Try the [two endings](repeat-sections.md) and check the order 1, 2, 1, 3, 4 in MIDI. The XML score has four written bars. With a [bass and a guitar](standard-bass.md), compare the bass at fret 12 of string 4 with the guitar at fret 0 of string 6. Both play E2, on separate channels. Moving only the bass to fret 0 takes it down an octave.

## Check the limits before writing

A score with [beat text](gp-beat-text.md) cannot be exported to either format yet. The review groups these events under one reason. It counts each annotated event once and identifies the first affected part, bar and voice without copying the instruction into the message.

An [imported pick direction](gp-pick-stroke.md) blocks both formats. The review identifies the affected part, bar and voice. The project keeps the mark. No export file is created.

This first profile covers one to eight supported guitar and bass parts with complete bars. It uses generated part names. Private song credits and section labels stay out of the exported files. MusicXML export blocks ties whose endpoints change written spelling or fingering. The editor identifies the affected tie before you open export review. Existing stored cross-string ties keep their original playback and notation. The review reports omissions that affect this score. In MIDI, check the counts and first locations of omitted written key signatures, clefs and dynamic signs. Tied or overlapping notes can share an attack, so a mark inside one held sound may have no independent effect. Audio, effects and a particular instrument sound are outside these formats here.

MusicXML uses a single notation staff for each part. To reproduce the stops, set up the same tuning and capo in the receiving program. Frets are relative to the capo. The file omits the separate printed TAB staff, instrument tuning, capo setting and highest fret. Keep the Too Loud project as the editable original. How another application displays a technical fingering depends on its format support. Too Loud can read the octave-only transposition the export writes. Reopening for editing still requires the explicit tuning and other fields in the [MusicXML import profile](s3-import.md#numbered-guitar-voices-in-musicxml-and-mxl).

Ghost disclosures count each written mark once, including a marked note played several times in a repeat. On the same MIDI part, overlapping notes of the same pitch keep the first attack's velocity and the latest release. The review also counts suppressed attacks. Check the exported MusicXML mark in a notation reader and keep the Too Loud project for further editing.

Dead strokes, bends, slides, Hammer-ons, Pull-offs, both kinds of vibrato, [harmonics and tremolo picking](fretted-techniques.md) prevent export. In a score with a ghost note and one of these techniques, the review reports the technique that blocks writing. Unsupported arrangements and rhythms that cannot be represented exactly also stop the write. Cancelling leaves the music unchanged.

## If the answer is delayed

You can cancel before approving the file. Once the write begins, let it finish. **Check result** asks about the same decision. **Resolve without retry** lets a queued write be cancelled if it has yet to start. An already completed write keeps its result. If the editor cannot confirm the outcome after interruption, inspect the displayed destination before choosing a new name. Choosing **Leave without confirmation** disables further exports in the current app session. Check the destination manually and restart the app before a new review. A previously confirmed write records what happened at that time. A later move or deletion outside the editor does not cause a replacement.

The regular browser preview has no write destination. See [the local file boundary](../architecture/14-rendering-and-export.md#local-score-files) for the development checks.

## Checks

From the repository root with the [desktop prerequisites](../../apps/desktop/README.md#set-up-once) installed, run the session tests and mounted checks.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --lib score_export
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test score_export
npm test -- apps/desktop/test/score-export.test.ts
npm run test:chrome -- apps/desktop/test/score-export.chrome.ts
```
