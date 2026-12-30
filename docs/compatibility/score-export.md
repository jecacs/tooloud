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

## What goes into the file

The export covers the entire working score, including committed edits since the latest Save. A scratch score can be exported before its first Save. A selection, current page, playback speed, practice loop, mute or solo has no effect on the file. Export leaves the project and Undo history in place. Undo cannot remove a file you exported.

| Feature | MIDI | MusicXML |
|---|---|---|
| Time | One track per part, with a separate tempo and meter track. Includes silent tails. | Written measures, meter, tempo and voice positions. |
| Pitch and fingering | Sounding pitches and velocities. Overlapping unisons on the same route can share an attack. | Written pitch, octave transposition, technical string and fret. |
| Repeats | The played visits, including the return to an earlier bar. | Counted repeats and supported first and second endings. |
| Rests | Elapsed silence. | Authored rests stay distinct from gaps in a voice. |
| Ties | A held sound over the joined spans. | Matching written connections where the same endpoints can be named on every relevant pass. |

Try the [two endings](repeat-sections.md) and check the order 1, 2, 1, 3, 4 in MIDI. The XML score has four written bars. With a [bass and a guitar](standard-bass.md), compare the bass at fret 12 of string 4 with the guitar at fret 0 of string 6. Both play E2, on separate channels. Moving only the bass to fret 0 takes it down an octave.

## Check the limits before writing

This first profile covers one to eight supported guitar and bass parts with complete bars. It uses generated part names. Private song credits and section labels stay out of the exported files. The review reports omissions that affect this score. In MIDI, check the counts and first locations of omitted written key signatures, clefs and dynamic signs. Tied or overlapping notes can share an attack, so a mark inside one held sound may have no independent effect. Audio, effects and a particular instrument sound are outside these formats here.

MusicXML uses a single notation staff for each part. To reproduce the stops, set up the same tuning and capo in the receiving program. Frets are relative to the capo. The file omits the separate printed TAB staff, instrument tuning, capo setting and highest fret. Keep the Too Loud project as the editable original. How another application displays a technical fingering and what the Too Loud importer can reopen depend on their respective format support.

Dead strokes, bends, slides, Hammer-ons, Pull-offs, both kinds of vibrato, [ghost notes, harmonics and tremolo picking](fretted-techniques.md) currently prevent this export. The review identifies affected material. Unsupported arrangements and rhythms that cannot be represented exactly also stop the write. A score that opens in the editor can therefore require more work before export. Cancelling leaves the music unchanged.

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
