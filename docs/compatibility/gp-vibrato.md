# Open and edit written vibrato

A qualifying GP7 or GPX score can carry [vibrato on a single note](note-vibrato.md) and [tremolo-bar vibrato on a whole attack](tremolo-bar-vibrato.md). Each can be Slight or Wide. [MIDI preview](vibrato-preview.md) follows the two widths independently on each sounding note.

## Try the generated exercises

Open [GP7](../../tests/fixtures/import/vibrato/mixed-reused.gp), [uncompressed GPX](../../tests/fixtures/import/vibrato/mixed-reused-bcfs.gpx) or [compressed GPX](../../tests/fixtures/import/vibrato/mixed-reused-bcfz.gpx). Review the file, then choose **Open imported score**.

1. Select the open high E on beat 1 through the staff or TAB. Its note vibrato is Slight. Tremolo-bar vibrato is Wide on the entire chord. The low E keeps Palm mute in GP7 or Dead in GPX.
2. Set the high E to Wide. Select it on beat 3. That note still has Slight, even though the file reuses the same source definition.
3. Clear the shared gesture on beat 1. Check that the mark on beat 3 remains Wide. On beat 4 the attack has Slight, string 2 fret 1 has Wide and the open first string has no note vibrato.
4. Undo and redo the change. Save and reopen. Check the same places and the first note in bar 2, which has Slight but no shared gesture.

The [fixture guide](../../tests/fixtures/import/vibrato/README.md) includes reversed chord and definition order. The same marks should stay on the same strings and attacks in both versions.

## Hear a compound bar

Open the generated [GP7](../../tests/fixtures/import/vibrato/compound-reversed.gp), [BCFS](../../tests/fixtures/import/vibrato/compound-reversed-bcfs.gpx) or [BCFZ](../../tests/fixtures/import/vibrato/compound-reversed-bcfz.gpx) version in 12/8. The first bar contains four dotted quarters. Check the written rest at the second pulse. Turn on Count-in and Metronome to [practise with four pulses](practice-click.md#count-into-98-or-128). Editing the first occurrence keeps the original second occurrence intact.

## Combine a slide with note vibrato

In a [GP7 unison](gp-transitions.md#separate-two-strings-at-the-same-pitch), one string can slide while another string at the same pitch carries its own vibrato. Choose the string in TAB before changing the width. The combined import requires the narrower [transition profile](gp-transitions.md#which-files-qualify). It excludes tremolo-bar gestures and vibrato on an endpoint.

## Scope of editable import

This extension covers explicitly identified GP7 and GP6 GPX with one standard-tuned six-string acoustic guitar without a capo, one staff, voice 1 and complete linear bars in 2/2, 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8. Notes and written rests may use different durations. Ordinary and dotted values must fit the editor and occupy an exact number of reader ticks at 960 ticks per quarter note. Each bar must add up to its written meter. For example, four dotted quarters fill 12/8. The meter for 2/2 stays distinct from 4/4 even though both require four quarter notes of time. Existing checks on tuning, sound, notation, rhythm and dynamics still apply. The verified examples use GPIF 7.2 and 6.1.4. They are generated exercises.

A vibrato declaration on a note needs an unambiguous owner with no other technique on that tone. A shared mark needs a sounding attack. A chord can include a Dead sibling. Repeated declarations, missing or unknown widths, a shared mark on a rest or all-Dead chord, or disagreement about the written owner keep the file out of editing. Marked files with ties, multiple voices, repeats, tuplets, incomplete bars or unsupported carriers still require [review](gp-diagnostics.md#vibrato). Unmarked files keep their separate import profiles.

## Verification

The source walk checks declarations before the reader can normalize them. Each written occurrence is checked by location, meter, written value, dot count, onset and duration, including rests. Timing starts again at zero in each bar. Each chord tone is identified by its string, fret and pitch. The worker reads the musical declarations. The session checks the upload’s content identity and container, then compares the worker’s evidence with the reconstructed score before installation. Only explicit approval opens an editable document.

Run the [Host scenarios](../../apps/desktop/session/tests/import_vibrato.rs) and [mounted walkthrough](../../apps/desktop/test/import-vibrato.chrome.ts) from the repository root after installing the locked desktop dependencies.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_vibrato
npm run test:chrome -- apps/desktop/test/import-vibrato.chrome.ts
```
