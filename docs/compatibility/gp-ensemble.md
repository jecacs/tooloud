# Edit the second voice on another guitar

Try the original [GP8 exercise](../../tests/fixtures/import/ensemble/mixed.gp) or the [GP7 exercise](../../tests/fixtures/import/ensemble/mixed-gp7.gp). Each has two guitars and two 4/4 bars. The first guitar has one voice. The second has two.

1. Choose **Import score…**, select the file and read the review. Check the version and the reported omissions. Choose **Open imported score**.
2. Select the second guitar in the global view, then **Voice 2**. The first bar begins with a dotted eighth rest in that voice. Locate the sixteenth note immediately after it. Selecting the D5 on the staff should also mark fret 3 on string 2 in TAB.
3. Enter fret 4. In preview this note rises from D4 to D♯4. The earlier rest, the other voice and the first guitar keep their timing. Check the second bar. Its corresponding fret is still 3.
4. Undo, then Redo. Save and reopen the project. Return to the second guitar and **Voice 2** to check both bars.

At 120 quarter notes per minute, the sixteenth starts 0.375 seconds into each bar. At 48 kHz, the two attacks begin at frames 18,000 and 114,000. They have separate identities even though both bars in the source reuse the same beat definition.

Open the [GP8 chord exercise](../../tests/fixtures/import/ensemble/chords.gp) or the [GP7 chord exercise](../../tests/fixtures/import/ensemble/chords-gp7.gp) to edit one member of a chord. In Guitar 2, **Voice 2**, advance to the first quarter after the sixteenth. Select either D5 or G4 on the staff or select its fret on TAB. Change string 2 from fret 3 to fret 4. The open third string keeps its pitch and both tones still start and end together. The rest, the sixteenth and the five other written chords retain their original notes. Undo, Redo, Save and reopen to check the same quarter.

## Which files open

Use an explicitly versioned GP7 or GP8 file with two to eight acoustic guitars. The guitars share one sequence of complete metered bars, major keys and a written opening quarter-note tempo. Each guitar has one treble staff, the usual written octave transposition, six strings in standard tuning, no capo and a matching acoustic program of 24 or 25. Track numbers follow the master track order. The review describes omitted names, sound settings and presentation. Playback uses the editor's own guitar preview.

Each track keeps its original voices throughout. In the source, a paired bar lists the two voice references followed by two inactive entries (`-1 -1`). A guitar can use **Voice 1** alone or **Voice 1** and **Voice 2** together. In a score with a pair, every occupied voice must fill every bar with ordinary single notes, two-tone quarter chords and written rests. Each chord must be undotted and untupleted, with both pitches explicitly spelled on different strings and at different sounding pitches. Each beat needs an explicit dynamic, constant within the guitar. The guitars may have different levels. A voice can rest for a whole bar if another voice on the same guitar plays. Missing time, a missing voice, a beat with an empty note list and a written rest are different cases. Only the written rest counts toward the duration of a silent passage.

Both voices of one guitar must remain playable together. They cannot overlap on one physical string or hold one sounding pitch at the same time. Different guitars may play in unison. Check their separate [track controls](track-window.md) by muting the guitars in turn.

This combination excludes pickups, tuplets, larger chords, chord diagrams, slash notation, changing dynamics, ties, grace notes, techniques, repeat directions and blank endings. A rejected track prevents opening the entire import. Resolve any issue in the source and review it again. The separate rules for [a single two-voice guitar](gp8-paired-voices.md) and [one voice per guitar](gp-track-projection.md) still apply to their respective files.

## Verification and identity

The [source check](../../apps/desktop/session/src/import/gp/preflight.rs) follows the actual references for each original staff bar. The [pinned reader](../../apps/desktop/import/read-gp.mjs) supplies the note ownership and timings for comparison. Each quarter has 960 ticks. The check covers the initial rest as well as the first attack. The importer compares the effective supported beaming rule on each bar and discloses omitted source layout.

The [Host](../../apps/desktop/session/src/import/gp/pair.rs) checks every part in order, including the single-voice guitars. It verifies the complete written events, rests, source locations, pitch and stop agreement, shared grid and dynamic scope before allocating an editable project. A two-tone chord occupies one written event and uses one dynamic in its voice. Both members count toward the sounding-tone budget. The score-wide limits include 32,768 written events and 65,536 beat and tone occurrences combined. Each staff also has a 16,384-mark dynamics limit. Input, projection and result byte limits can apply first. A failed or cancelled import leaves the existing project and history intact.

From the repository root with the [desktop prerequisites](../../apps/desktop/README.md#set-up-once) installed, check the generated exercises and the supervised imports.

```sh
python3 -IB tests/fixtures/import/ensemble/generate_ensemble.py --check
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_ensemble --test import_paired --test import_tracks
npm run test:chrome -- apps/desktop/test/import-ensemble.chrome.ts
```

The [fixture notes](../../tests/fixtures/import/ensemble/README.md) describe the four original files. The checks cover that source profile on Linux. Files exported by other applications, physical audio and Apple Silicon need separate qualification.
