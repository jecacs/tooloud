# Accidentals shared by voices

## Read across voices

Start a standard guitar in G major. On string 1, enter fret 1 at beat 1 in Voice 2 and again at beat 3 in Voice 1. Both notes are written F5. The first F has a natural because the key signature sets F sharp. The second F carries that natural through the same measure. Both TAB labels read 1 and select their own note in the staff.

Try the same passage in C major with fret 2 on beat 1 and fret 1 on beat 3. The first note needs a sharp and the second needs a natural. Changing which voice plays first leaves the signs in the same musical order.

Accidentals carry between voices on the same line or space, in the same octave and staff. Each measure starts from its effective written key. A receiving tied note follows that measure's ordinary accidental rule. Identical spellings at the same onset share one required sign. When two different alterations occupy the same staff position at the exact same onset, alphaTab draws that onset. The next unambiguous attack on that position prints its alteration again, including an alteration already in the key signature. The simultaneous heads can still coincide.

## Renderer compatibility

Rust supplies the written pitch, key, exact onset and note identity. The [adapter](../../packages/notation-adapter/src/accidentals.ts) plans signs for written positions used by more than one voice. It uses exact quarter-note fractions and the note objects of the current drawing.

The pinned alphaTab 1.9.0 page layout exposes a private staff factory through `createEmptyStaffSystem` and `staff._factory`. The [adapter](../../packages/notation-adapter/src/technique-heads.ts) decorates the standard score factory for each system, using the same hook as the technique heads. It calls the native `accidentalHelper.applyAccidental` to register staff steps and then supplies the planned sign before glyph measurement. If the helper is missing on a planned bar, the layout reports an error and the last usable drawing stays on the page.

On an alphaTab upgrade, verify the factory's score ID and the helper's timing and registration. Run the [layout regressions](../../packages/notation-adapter/test/accidentals.test.ts) and the [mounted Chrome drawing checks](../../packages/notation-adapter/test/drawing.chrome.ts). The latter check the actual Bravura ink, key signature and linked staff and TAB hits, including after zoom. Also run the notation adapter suites for crowded spacing, technique heads, ties and voice focus.
