# Let ring in Guitar Pro import

Too Loud preserves Let ring on the individual fretted note that carries the mark in a qualifying GP7 or GP8 file. A chord can contain both marked and unmarked tones. When the same GPIF note is referenced at multiple places, each resolved occurrence has its own editable note identity. The mark leaves the written duration, string, fret, and attack unchanged.

Preview can sustain a marked note through adjacent other-string attacks inside the current performed measure. The extension stops at a same-string attack, written rest, gap, or the end of that measure. The import review discloses this bar limit.

## Qualification

The file needs an explicit `GPVersion` matching the identified GP7 or GP8 format and must pass the existing guitar import checks. An encoding description alone leaves a marked score review-only. GP5, GPX, unidentified GP-family files, MusicXML and MXL follow their existing import profiles. Unsupported techniques and score structure still block editing. A valid GPIF mark is a unique, empty, unadorned `LetRing` element on the note definition. Grace notes, ties and unresolved or contradictory markings remain outside this import profile.

The bounded GP worker resolves GPIF references and compares each tone's source mark with the pinned alphaTab reader. It matches tones by physical string in the resolved chord and verifies the fret and pitch. The existing generated MusicXML projection keeps the per-part and per-measure child mapping. The worker attaches a verified mark to its exact generated note child before restoring the shared source beat location for its chord.

The temporary schema 5 candidate carries the checked GP format, explicit GP version and a shared [inventory of per-tone marks](articulation-import.md#reader-agreement-and-reconstruction). Each entry records the kind of mark, written MIDI pitch and the part, staff, voice, measure, beat, string and fret of that occurrence. The session checks the candidate's marks against the inventory in both directions and requires the same qualified guitar profile. A missing, extra, moved or changed mark blocks reconstruction when the score and inventory disagree. The validated project contains the fretted note's Let ring value. The inventory exists only during import.

The session checks the upload identity and reconstructs the worker result. The bounded worker compares the original GPIF with the pinned reader. The session relies on the worker for that source comparison. Its candidate checks cover inconsistent fields within a worker result and trust the worker to report source facts accurately.

## Original exercise and checks

[The original GP8 exercise](../../tests/fixtures/import/let-ring/ring.gp) starts with open low E and open high E. Only the high E carries Let ring. The next beat holds open B, the third reattacks high E, and the fourth is a rest. Regenerate it with `python3 tests/fixtures/import/let-ring/generate_ring.py`. The generator derives the score from the repository's [original open-E exercise](../../tests/fixtures/import/s1-guitar-synthetic.gp) and writes ZIP members with fixed timestamps.

[Worker tests](../../apps/desktop/session/tests/import_let_ring.rs) cover explicit GP7 and GP8, chord subsets, reordered chords, reused definitions across tracks, invalid source marks, changed or absent candidate proof, and ordinary MusicXML and MXL. [Projection tests](../../apps/desktop/session/src/import/gp/projection.rs) independently vary the reader's flag and chord order. [Legacy](../../apps/desktop/session/tests/import_legacy.rs) and [existing GP import](../../apps/desktop/session/tests/import_gp.rs) controls cover the unchanged import paths. The scope is structural import and Rust project reconstruction on Linux. Native windows, devices, and broader Guitar Pro compatibility require separate evidence.
