# Per-note articulations in Guitar Pro import

Too Loud preserves Dead, Staccato, Accent, Heavy accent and Tenuto on individual fretted notes in qualifying Guitar Pro scores. Each tone keeps its original pitch, string, fret, written duration and note identity. A musician can clear a mark on one chord tone independently of its neighbors. Each written use of a shared source definition has its own note identity.

## Qualified source

A qualifying GP7 or GP8 file needs an explicit `GPVersion` matching its checked ZIP format. The GPIF note property `Muted` needs exactly one empty plain `Enable` child and only the `name` attribute on the property. A plain `Accent` element on the note accepts these four values after trimming XML whitespace.

| GPIF `Accent` text | Too Loud |
| --- | --- |
| `1` | Staccato |
| `4` | Heavy accent |
| `8` | Accent |
| `16` | Tenuto |

Duplicate markers, combined or unknown accent bits, and competing marks on the same tone make the score ineligible. One chord can carry different marks on different strings, including [Let ring](let-ring-import.md) and [Palm mute](palm-mute-import.md). `AntiAccent`, beat effects and static preset settings follow the existing source checks.

One otherwise eligible GP6 guitar in a checked BCFS or BCFZ filesystem can import Dead. The review carries the exact GPIF version when present. GP6 files without a declaration keep their format identification from the filesystem alone. Staccato, accents, Tenuto, Let ring and Palm mute remain review-only in GP6. The GP5, unidentified GP, MusicXML and MXL profiles retain their existing restrictions.

The existing [track qualification](gp-track-qualification.md) applies. For a pickup or a written repeat, the review shows the source structure and discloses the omission of these marks from the review projection. For an incomplete measure found during reconstruction, the review keeps verified marks and reports the underfill. A qualifying GP7 or GP8 may also carry a verified terminal span of blank measures.

## Reader agreement and reconstruction

The worker checks the original GPIF and compares each tone's exact mark with the pinned reader. The reader supplies explicit Dead, Staccato, accent, Let ring and Palm mute fields for every tone. For a marked chord the worker matches the physical strings, verifies the fret and pitch, and restores each mark on its exact generated note child before assigning the shared source beat location.

Temporary worker schema 5 carries one typed mark per projected tone and one inventory of marked occurrences, bound to the checked format and exact optional version. The inventory includes the part, staff, voice, measure, beat, string, fret, written MIDI pitch and mark kind. Reconstruction checks the inventory and projected tones in both directions. It refuses incompatible older envelopes, missing or extra marks, conflicting fields and proof disagreements. This envelope exists during import. The project keeps the validated marks on its own fretted notes.

The editable review discloses the preview treatment for each retained mark. Dead uses a short muted stroke, Staccato shortens the hold, Accent and Heavy accent emphasize the attack, and Tenuto keeps the full hold with a gentle attack emphasis.

## Original exercise and Linux checks

[The original GP8 exercise](../../tests/fixtures/import/articulation/mixed.gp) starts with open low E marked Dead and open high E marked Heavy accent in the same chord. The remaining notes are ordinary. Regenerate it with `python3 tests/fixtures/import/articulation/generate_articulation.py`. The generator derives the score from the repository's [Let ring exercise](../../tests/fixtures/import/let-ring/ring.gp) and writes ZIP members with fixed timestamps.

[Worker and reconstruction tests](../../apps/desktop/session/tests/import_articulation.rs) cover both explicit modern versions, independent edits on imported chord tones, shared definitions, malformed fields, structural review, and independently required blank-span and mark proofs. [Legacy controls](../../apps/desktop/session/tests/import_legacy.rs) cover checked compressed and uncompressed GP6 with and without a version and the other GP6 mark refusals. [Reader projection tests](../../apps/desktop/session/src/import/gp/projection.rs) exercise mark disagreements in GP8 and GP6. These checks cover Linux worker interpretation and score reconstruction.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --test import_articulation --test import_legacy --test import_let_ring --test import_palm_mute
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --lib import::
```
