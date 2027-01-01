# Changing written dynamics in GP7

On Linux, import the [standard-guitar exercise](../../tests/fixtures/import/dynamics/explicit-levels.gp), review the report and choose **Open imported score**. The first chord is forte, the next quarter rest carries piano and the later attack is mezzo-forte. The score shows the two attack marks. The **Written dynamics in bar 1** list also shows the piano on the rest. The last quarter rest has no mark.

The preview uses the written levels at attacks and keeps rests silent. Only the low string of the opening chord uses palm mute. Select the later attack on the staff or in TAB, change its fret, Undo and Redo the edit, then Save and reopen. The three staff marks remain at their original written positions.

## Editable profile

This path requires an explicitly identified GP7 score with one standard-tuned, six-string guitar, zero capo, one staff and one written voice. Each bar must have complete written rhythm in a linear grid without pickups, repeats or a blank suffix. The opening tempo may be absent or a single constant quarter-note rate at the start. Ties are outside this profile.

Every sounding beat needs an explicit supported level when the written levels change. Written rests may have marks or be unmarked. Supported levels run from `ppp` through `fff`. The importer checks pitches, stops and each applicable tone articulation under the ordinary guitar rules. It also checks the precise position, level and ownership of each explicit mark against the pinned reader and the reconstructed score. Reader playback and display ticks may round short notes. The score uses exact written fractions, including double-dotted 128ths in ordinary time and as 3:2 triplets. Other preserved ratios stay review-only under the existing rhythm limitation.

Marks retain their staff scope. The editor uses its own notation for dynamics and uses the written list for a mark on a silent rest. The printed source metronome style and tempo label are omitted under the ordinary opening-tempo policy. Unsupported musical or display features still appear in the import report. Changing dynamics require a major-key source in this profile. A minor key signature and its written levels can be preserved for review.

## Focused checks

Run these commands from the repository root with the desktop dependencies and pinned Rust toolchain installed.

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --bins --locked --offline
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --lib --test import_dynamics --test import_diagnostics --test import_modern --test import_paired --test import_rhythm
npm test -- apps/desktop/test/import-gp.test.ts
npm run test:chrome -- --maxWorkers=2 apps/desktop/test/import-dynamics.chrome.ts apps/desktop/test/dynamics.chrome.ts
```

The Linux host tests check the planned velocities and silent rests at 44.1 kHz and 48 kHz. The Chrome test exercises the mounted editor, including notation, TAB and the written list. Physical audio and native Apple Silicon remain separate qualification checks.
