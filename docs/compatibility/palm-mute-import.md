# Palm mute in Guitar Pro import

Too Loud preserves Palm mute on the individual fretted note that carries it in a qualifying Guitar Pro 7 or 8 file. One chord can have Palm mute on one string and [Let ring](let-ring-import.md) on another. Both keep their original pitch, fingering, written duration and attack. Reusing the same source note definition creates an independent note in each written occurrence.

Import review discloses preview behavior for each retained mark. Palm mute shortens the sounded note to approximate damping with the same guitar sound. Let ring can extend a note within the performed bar, up to a same-string attack or silence.

## Qualification

The original file needs an explicit matching GP7 or GP8 version and must pass the supported guitar profile. Palm mute is one GPIF note property named `PalmMuted` with exactly one empty plain `Enable` child and no additional attributes or text in the property. Duplicate or malformed markers and simultaneous Palm mute and Let ring on one tone make the score ineligible and identify the source beat. The track's static `PalmMute` setting remains subject to [preset disclosure](import-modern.md).

Other import restrictions still apply. The score remains ineligible when a written rest [changes the part's dynamic](gp-diagnostics.md). GP5 and GPX retain their existing profiles. The worker does not infer a modern mark from an encoding description or import it through MusicXML or MXL.

A pickup or written repeat remains available for review with its original structure. The review identifies the display restriction and discloses the omission of the affected marks from that projection. When an incomplete measure is found during reconstruction, the review retains the verified marks and identifies the underfilled measure. Both kinds of structural restriction block opening the score for editing.

The bounded worker compares the note marks with the pinned reader and matches marked chords by source string, fret and pitch. It carries the verified mark and stop together through the generated MusicXML note child. Chord members share the source beat location by the time the worker returns the candidate.

The temporary schema 5 envelope includes one [inventory of marked occurrences](articulation-import.md#reader-agreement-and-reconstruction). Each entry contains the kind, written MIDI pitch, part, staff, measure, voice, beat, string and fret. The session requires that the projected marked notes match the inventory in both directions, including each note's location in the reconstructed score. It rejects unknown note fields, duplicate or inconsistent proof entries and earlier envelope schemas. The source comparison remains the worker's responsibility. The inventory is used only during import.

## Original exercise and checks

[The original GP8 exercise](../../tests/fixtures/import/palm-mute/mixed.gp) starts with open low E carrying Palm mute and open high E carrying Let ring in the same chord. Regenerate it with `python3 tests/fixtures/import/palm-mute/generate_palm_mute.py`. The generator derives the score from the repository's [Let ring exercise](../../tests/fixtures/import/let-ring/ring.gp) and writes ZIP members with fixed timestamps.

[Worker and reconstruction tests](../../apps/desktop/session/tests/import_palm_mute.rs) cover explicit GP7 and GP8, reordered chords, each mark alone, shared definitions across guitars, static track settings, malformed properties, version requirements, structural review, unknown note fields and inconsistent proof. [Projection tests](../../apps/desktop/session/src/import/gp/projection.rs) vary the reader's flags independently of the source. [Legacy](../../apps/desktop/session/tests/import_legacy.rs), [diagnostics](../../apps/desktop/session/tests/import_diagnostics.rs) and [Let ring](../../apps/desktop/session/tests/import_let_ring.rs) tests cover legacy refusals, dynamics and XML/MXL boundaries.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --offline --locked --test import_palm_mute
```
