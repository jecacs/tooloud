# Follow pick directions in a GP7 score

On Linux, import the [one-bar exercise](../../tests/fixtures/import/pick-stroke/repeated.gp). Check the review and choose **Open imported score**. The first four eighth notes show alternating upstrokes and downstrokes above TAB. The following three-note chord and rest have no pick sign.

1. Select the first note on the staff, then select its open first string in TAB. The Track inspector shows **Pick stroke** and **Upstroke** for the same attack. The next note shows **Downstroke**.
2. Change only the first fret to 2. The third note still uses the open first string, even though the file reuses a beat definition. Undo and Redo the change.
3. Save, close and reopen. Check the four signs and the two different first-string frets. Compare with the [plain exercise](../../tests/fixtures/import/pick-stroke/plain.gp).

The signs guide picking. Preview plays the same pitches, levels and timings as it does without the signs. The inspector displays the direction. Adding, changing or clearing the direction directly is outside this version.

## Which files qualify

The direction must appear once on its beat in a ZIP file with an explicit GP7 version. The importer accepts **Up** and **Down** on individual sounding notes of one standard six-string acoustic guitar with no capo, one treble staff and Voice 1. Complete 4/4 bars in a major key can include ordinary undotted whole, half, quarter, eighth and sixteenth notes and written rests. Unmarked chords are allowed. The score can have one constant opening quarter-note tempo and uniform written dynamics. The ordinary tuning, pitch, fret, meter and source checks still apply.

A direction on a chord or rest, a brush stroke, a missing or ambiguous direction, ties, other techniques, changing levels, chord diagrams, slash notation, pickups and repeats fall outside this import profile. The [review](gp-diagnostics.md#pick-direction) still reports omitted layout, routing and sound settings. A direction cannot override another reason for refusing to open the score.

## Edits, saved versions and interchange

Each written occurrence owns its direction. Changing the duration, retuning or adding a tone preserves it. Selecting either tone of the resulting chord shows the shared direction. Copying an attack creates an independent occurrence. Deleting its last note removes the sign with the event.

A [saved project](../../apps/desktop/README.md) keeps the signs through version comparison, restore and recovery. Unmarked scores use their previous representation. Keep a compatible build for marked snapshots and edit history. Older builds can refuse those records even if a later edit removes the mark. Keep an earlier unmarked version separately when a return to an older reader is necessary.

[MIDI and MusicXML export](score-export.md#check-the-limits-before-writing) stops when the score contains a pick direction. The review identifies the affected passage before any file is written.

## Linux checks

Run from the application root with the pinned Rust toolchain and desktop dependencies.

```sh
python3 -IB tests/fixtures/import/pick-stroke/generate.py --check
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_pick_stroke --test import_diagnostics
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline --test pick_stroke
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm test -- apps/desktop/test/import-gp.test.ts packages/notation-adapter/test/pick-stroke.test.ts
npm run test:chrome -- --maxWorkers=1 apps/desktop/test/import-pick-stroke.chrome.ts
```

See the [generated controls](../../tests/fixtures/import/pick-stroke/README.md). Native Apple Silicon and listening through physical devices require separate checks.
