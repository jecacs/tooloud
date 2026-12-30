# Open a GP7 score with a padded grouping rule

On Linux, choose **Import score…** and select [padded.gp](../../tests/fixtures/import/beat-annotations/padded.gp). Read the layout notice, then choose **Open imported score**. There are four bars of 2/4. The first three each contain two attacks. The fourth is a full measure of empty space.

1. Select the first string at the start of bar 4 and enter fret 5. Undo the entry. The measure returns to empty space with no written rest.
2. Redo, Save and reopen to check the new note. To keep the original empty ending, Undo before saving instead.
3. Compare the [positive grouping control](../../tests/fixtures/import/beat-annotations/positive.gp) with the padded exercise. Both follow the same rhythm at 120 quarter notes per minute. The original blank ending still occupies a second of preview time.
4. Open [the eighth-note variant](../../tests/fixtures/import/beat-annotations/padded-eighths.gp). Look for two pairs of beamed notes in each occupied bar.

## What the importer checks

Some files reserve extra slots after the last group of notes. A trailing zero in this layout list creates no note, silence or extra time. The importer can recognize one explicit grouping repeated throughout an ordinary GP7 score, including on each [blank measure at the end](gp-blank-bars.md). It checks the original meter, group sizes and the reader's effective grouping on each bar. The editor keeps the written values and uses its own beam layout. The report discloses the omission of source layout settings.

The new profile covers an explicitly identified GP7 ZIP, one standard six-string acoustic guitar without a capo, one treble staff and Voice 1. It requires a constant 2/4 or 4/4 meter, a major key, complete ordinary rhythm before any blank ending and a simple tempo and dynamic pattern. The source must have a supported base and consecutive group numbers. The positive groups must fill the meter exactly. Padding must come last. A missing or changed rule, interior zero, all-zero grouping, incorrect count or disagreement with the reader cannot qualify through this path.

Previously supported unpadded grouping and [paired voices](gp8-paired-voices.md) retain their own checks. Other controls such as repeats, ties and new combinations of techniques remain outside this extension.

## Linux checks

Run from the application root with the desktop dependencies and pinned Rust tools.

```sh
python3 -IB tests/fixtures/import/beat-annotations/generate.py --check
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_annotations --test import_blank_bars --test import_ensemble
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm run test:chrome -- --maxWorkers=1 apps/desktop/test/import-annotations.chrome.ts
```
