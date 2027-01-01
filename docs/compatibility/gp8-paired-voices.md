# Edit two complete Guitar Pro 7 or 8 voices

Too Loud can open an explicitly versioned GP7 or GP8 score with two complete written voices on one standard acoustic guitar. Review the import and choose **Open imported score** to work on the score. Voice 1 and Voice 2 keep their own timing, written rests, string and fret choices, spelled written and sounding pitches, and scoped dynamics. The notation and TAB panes share the same notes.

For a score with several guitars, see [Voice 2 on another track](gp-ensemble.md).

## Try it

1. Import [the two-bar GP8 exercise](../../tests/fixtures/import/paired/two-voices.gp) on Linux. Review the file and any omissions.
2. Choose **Open imported score**. Check **Voice 1** and **Voice 2** in the score, then select **Voice 2**. In the first bar, select the string-2 fret-3 sixteenth note after the dotted eighth. Select its notehead and then its TAB number to see the same D5.
3. Enter fret 4. The selected attack changes and the other written events keep their stops, timing and identities. Undo and Redo the edit, then Save and reopen the project.
4. Preview the passage. Both voices play at the opening tempo with their written dynamics. The editor displays existing voice-scoped dynamics and keeps multi-voice dynamics read-only.
5. Import [the same exercise with written rests](../../tests/fixtures/import/paired/with-rest.gp). Voice 2 now opens both bars with a dotted eighth rest, and its sixteenth note keeps its place, notehead and TAB number. The page prints dynamics on attacks. The bar’s list of written dynamics also shows the mezzo-forte of the rest.

## Qualified source

- An explicit GPIF version in major 7 or 8. Any encoding declaration must agree with the version. An encoding declaration alone does not qualify a pair.
- One staff on one standard six-string guitar, zero capo, octave-down written transposition and explicitly declared matching acoustic MIDI program 24 or 25.
- Exactly the original slots 1 and 2, with both lanes filled in every bar. Each beat is one ordinary tone or a written rest. It has a representable written value, an exact position in the GP reader and one explicit dynamic. The same written dynamic level applies throughout the guitar, including its rests. The two lanes can share onsets.
- Silence has to be written, and it has two limits. No voice can be empty or missing in a bar, and at least one voice sounds in every bar. One voice can therefore rest for a whole bar while the other plays. Too Loud does not add rests for missing time. A beat with an empty note list does not count as a rest.
- One opening quarter-note tempo and a linear major-key grid. This two-voice profile excludes chords, gaps, placeholder lanes, ties, grace notes, tuplets, techniques, pickups, repeats and overlapping use of a physical string or performed key. A note may reattack a key exactly when the preceding sound releases.
- Supported master beaming starts with one recognized base followed by consecutive positive groups. Literal trailing zeros can follow the positive groups. Too Loud keeps the written rhythm and discloses the omission of source beaming and layout. Preset and appearance disclosures remain part of the import review.
- A literal `MultiVoice` display value of `0` is eligible in GP8. A qualified steel-string preset with the supported concert hall setting is eligible in GP7. The review discloses omitted presentation and preset data.

A GP review identifies the affected source position when a third voice is present or a paired voice uses unsupported notation. On a single paired guitar, a chord, a nonuniform dynamic or Let ring receives the corresponding explanation at its source beat. When both voices contain only written rests, the import review names the bar and the first voice whose rests fall short of or extend beyond that bar. If both voices fill the bar exactly, the review names the bar and asks for a sounding note in at least one voice. If a beat has an empty note list, the review names the first such beat and says that a written rest must omit the `Notes` element.

Each measure may contain up to 32 quarter notes of time. The reader retains the established archive, definition, density and response limits. Every rest counts as a written event in the density limits. Before preparing the score, the session checks the exact source identity, format and version as well as the reconstructed note locations, rests, measure grid, opening tempo and scoped markings against the worker’s proof. Build the window, session, worker and reader from the same revision so they use the same import capabilities. The existing project format stores the paired voices and scoped marks after Save.

## Focused Linux checks

Run from the application root with the desktop dependencies and pinned Rust toolchain installed.

```bash
cargo build --manifest-path apps/desktop/session/Cargo.toml --bins --locked --offline
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_paired --lib
npm run test:chrome -- --maxWorkers=2 apps/desktop/test/import-paired.chrome.ts
```

The tests cover the supervised import, the serialized proof, exact timing, rests and dynamics, source and model inconsistencies, stale and cancelled reviews, playback at 44.1 and 48 kHz, and a linked edit followed by Save and reopen. The Chrome cases measure font ink at coincident dynamics and follow a drawn rest and the attack after it. The GP7 cases change the declarations of the original synthetic GP8 exercises to version 7.2 and encoding GP7. They compare both versions through approval, editing, Undo, Redo and a fresh reopen. Guitar Pro 7 exports, native macOS interaction and physical audio remain unverified.
