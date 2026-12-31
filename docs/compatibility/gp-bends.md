# Open and edit a GP7 bend

On Linux, choose **Import score…** and select the [two-string exercise](../../tests/fixtures/import/bends/gp7-early-sibling.gp). Review the file, then choose **Open imported score**. The first chord contains two G notes. Only the G on string 1 at fret 3 rises to A. String 2 at fret 8 holds its G. The two notes remain separately selectable on the staff and TAB.

1. Choose **Save project**. Select fret 3 on string 1, then choose **Bend**. Look for a rise of two semitones by 50% and a horizontal line to the end of the note.
2. Change the middle time to 73%. Leave the height at two semitones. Choose **Apply** and play the bar. The pitch now reaches A later. Undo brings back the earlier bend, and Redo restores 73%.
3. Save again. Compare the two Saves. One note changed. Its fret and written pitch stayed the same. Reopen the project and check the middle point through the staff.
4. Try the [reused note exercise](../../tests/fixtures/import/bends/gp7-reused.gp). Retiming the first occurrence leaves the later one intact.

## Supported music

The file must be a versioned GP7 ZIP with one standard six-string acoustic guitar, no capo, one staff and one voice. Use full 4/4 bars of plain quarter notes, chords or written quarter rests. The supported acoustic programs are 24 and 25. The profile requires a major key and uniform dynamics. An explicit opening tempo must be positive. The usual tuning, key and source checks still apply.

A qualifying GP7 file can still open when the review discloses omitted archive, score, track, staff or bar presentation. Review those disclosures before choosing **Open imported score**.

| Shape | What the file must describe |
| --- | --- |
| Bend | A rise from zero to a positive height, with optional intermediate timing or a plateau. |
| Pre-bend | The same raised height at both ends. |
| Release | A raised start returning to zero by the end of the note. |
| Bend and release | A rise from zero to a peak or a plateau, then a return to zero. |

The editor keeps the source timing of each supported [bend](bend.md). A bent tone needs a stopped string with a matching fret, written pitch and sounding pitch. Supported spellings on a bent tone use a natural, one flat or one sharp. The initial rise in a pre-bend changes the sound while the fret and written pitch stay at the original note.

This profile excludes ties, slides, other techniques, changing dynamics, pickups, repeats and additional voices or tracks. A source outside the profile stays in review or is refused. The [incomplete example](../../tests/fixtures/import/bends/gp7-missing-marker.gp) cannot open for editing. A refusal leaves the active score and its history intact. GP5, GPX and GP8 have separate admission rules.

## Import checks

GPIF offsets are percentages. A height of 25 source units equals a quarter tone, so 100 source units means two semitones. The worker checks the source declaration before converting it. It requires the marker and explicit endpoints. The source values must be integers or decimal forms with up to eight zeros after the decimal point. Interior offsets are ordered whole percentages between 1 and 99. One or two interior offsets share one positive height. The pinned reader can discard an intermediate point on a rise or duplicate a single peak. The worker checks the corresponding reader result at that exact occurrence and keeps the original points. It matches chord members by physical string, including unisons.

Rust checks the original container and source identity. The bounded worker supplies a checked score projection. Before creating a project, the desktop session checks the upload identity, carrier, declared profile and agreement between the projected notes and the worker’s evidence. The new tab uses the existing score, [local preview](song-preview.md) and project history. Save writes a Too Loud project. The source archive stays untouched.

Use the [original synthetic fixtures](../../tests/fixtures/import/bends/README.md) to check agreement, unsupported source shapes, re-editing and fresh open. Run these commands from the repository root with desktop dependencies installed.

```sh
python3 -IB tests/fixtures/import/bends/generate_bends.py --check
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_bends
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import-bends.chrome.ts
```

These exercises do not qualify every vendor export, playback through external instruments or native macOS import.
