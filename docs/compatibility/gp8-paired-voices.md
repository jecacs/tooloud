# Edit two complete Guitar Pro 8 voices

Too Loud can open an explicitly identified GP8 score with two complete written voices on one standard acoustic guitar. Review the import and choose **Open imported score** to work on the score. Voice 1 and Voice 2 keep their own timing, string and fret choices, spelled written and sounding pitches, and scoped dynamics. The notation and TAB panes share the same notes.

## Try it

1. Import [the two-bar GP8 exercise](../../tests/fixtures/import/paired/two-voices.gp) on Linux. Review the file and any omissions.
2. Choose **Open imported score**. Check **Voice 1** and **Voice 2** in the score, then select **Voice 2**. In the first bar, select the string-2 fret-3 sixteenth note after the dotted eighth. Select its notehead and then its TAB number to see the same D5.
3. Enter fret 4. The selected attack changes and the other written events keep their stops, timing and identities. Undo and Redo the edit, then Save and reopen the project.
4. Preview the passage. Both voices play at the opening tempo with their written dynamics. The editor displays existing voice-scoped dynamics and keeps multi-voice dynamics read-only.

## Qualified source

- One staff on one standard six-string guitar, zero capo, octave-down written transposition and explicitly declared matching acoustic MIDI program 24 or 25.
- Exactly the original slots 1 and 2, with both lanes filled in every bar. Each beat has one ordinary tone, a representable written value, an exact position in the GP reader and one explicit dynamic. The same written dynamic level applies throughout the guitar. The two lanes can share onsets.
- One opening quarter-note tempo and a linear major-key grid. This two-voice profile excludes rests, chords, gaps, placeholder lanes, ties, grace notes, tuplets, techniques, pickups, repeats and overlapping use of a physical string or performed key. A note may reattack a key exactly when the preceding sound releases.
- Supported master beaming starts with one recognized base followed by consecutive positive groups. Literal trailing zeros can follow the positive groups. Too Loud keeps the written rhythm and discloses the omission of source beaming and layout. Preset and appearance disclosures remain part of the import review.

Unsupported extra voices keep the existing GP refusal. Each measure may contain up to 32 quarter notes of time. The reader retains the established archive, definition, density and response limits. The session checks the reconstructed note locations, measure grid, opening tempo and scoped markings against the worker’s source-bound proof before preparing the score. Build the window, session, worker and reader from the same revision so they use the same import capabilities. The existing project format stores the paired voices and scoped marks after Save.

## Focused Linux checks

Run from the application root with the desktop dependencies and pinned Rust toolchain installed.

```bash
cargo build --manifest-path apps/desktop/session/Cargo.toml --bins --locked --offline
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_paired --lib
npm run test:chrome -- --maxWorkers=2 apps/desktop/test/import-paired.chrome.ts
```

The tests cover the supervised import, the serialized proof, exact timing and dynamics, source and model inconsistencies, stale and cancelled reviews, playback at 44.1 and 48 kHz, and a linked edit followed by Save and reopen. The Chrome case measures font ink at coincident dynamics. Native macOS interaction and physical audio remain unverified.
