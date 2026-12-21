# Original S1 score fixtures

All score fixtures in this directory and in the Rust S1 acceptance suites (`crates/project-core/tests/s1_*.rs`) are **original musical examples authored specifically for Too Loud** under the repository's [Too Loud Source License 1.0](../../../LICENSE). No external score files, copyrighted songs, or third-party assets are included.

## Provenance and ownership

| Fixture / suite | Origin | License | Exercised in |
|---|---|---|---|
| Shared 8-bar multi-instrument arrangement (`g1` + 2-staff piano + 4-string bass + B♭ clarinet + named drums + pickup + triplets + ties + written tempo marks + audio clip) | Original Too Loud S1 specification (`docs/development.md#shared-musical-example`, `docs/plan/editor.md#s1`) | Too Loud Source License 1.0 | `crates/project-core/tests/s1_commands_and_history.rs` |
| Release benchmark: a 5-part arrangement (2-staff piano, guitar with triplets, 4-string bass, B♭ clarinet with cross-bar ties, named drums, pickup) repeated over 8, 64 or 256 bars, **without media** | Original Too Loud S1 measurement workload | Too Loud Source License 1.0 | `crates/project-core/examples/s1_arrangement.rs` |
| Review regressions: copies at the voice limits, large empty copies, copied ties across repeats and endings, instrument changes by net effect, grace-note edits, tie order | Original Too Loud S1 correction examples | Too Loud Source License 1.0 | `crates/project-core/tests/s1_review_corrections.rs` |
| Multi-instrument projection & R13 retuning cases (2-staff piano, guitar `g1`, 4-string bass, B♭ clarinet C♯/D♭ spelling, named drums, Drop D & capo retunes) | Original Too Loud S1 acceptance examples | Too Loud Source License 1.0 | `crates/project-core/tests/s1_instruments.rs` |
| Rhythm, pickup, triplet, grace event, staff markings, branching cross-repeat ties, and written vs linear tempo cases | Original Too Loud S1 acceptance examples | Too Loud Source License 1.0 | `crates/project-core/tests/s1_rhythm_and_grid.rs` |

## Independent expected musical values

Expected musical facts asserted by the S1 tests are independent literals derived from music theory rather than computed by the code under test.

### 1. Instrument assignments and pitch/MIDI projections

| Part | Instrument | Input | Written pitch | Sounding pitch | MIDI | Tablature view |
|---|---|---|---|---|---|---|
| Piano (2 staves) | Concert `Transposition::CONCERT` | RH C4 + E4, LH C3 | C4, E4, C3 | C4, E4, C3 | 60, 64, 48 | `None` |
| Guitar (`g1`) | Standard 6-string E4–B3–G3–D3–A2–E2, capo 0, `OCTAVE_DOWN` | String 1 fret 0 | E5 | E4 | 64 | `Some((1, 0), capo 0)` |
| Guitar retuned Drop D (`PreserveFrets`) | Low string E2 → D2 | String 6 fret 0 | D3 | D2 | 38 | `Some((6, 0), capo 0)` |
| Guitar retuned Drop D (`PreservePitches`) | Low string E2 → D2 | Sounding E2 | E3 | E2 | 40 | `Some((6, 2), capo 0)` |
| 4-string bass | Standard 4-string G2–D2–A1–E1, capo 0, `OCTAVE_DOWN` | String 4 fret 0 | E2 | E1 | 28 | `Some((4, 0), capo 0)` |
| B♭ Clarinet | `Transposition::B_FLAT` (`-1` diatonic, `-2` chromatic) | Written C4 | C4 | B♭3 | 58 | `None` |
| B♭ Clarinet (concert G major) | `Transposition::B_FLAT` | Written key A major (+3) | Written A4 | Sounding G4 | 67 | `None` |
| B♭ Clarinet (enharmonic spelling) | `Transposition::B_FLAT` | Written D♯4 vs E♭4 | D♯4 vs E♭4 | C♯4 vs D♭4 | 61 (both) | `None` |
| Drum kit | Named `PercussionKit`: Kick=36, Snare=38, Hi-Hat=42, Cowbell=unmapped | `PercussionSoundId` | Unpitched (`None`) | Unpitched (`None`) | 36, 38, 42, `None` (diagnostic) | `None` |
| Drum kit (remapped Kick → 35) | Same `PercussionSoundId` for Kick | Remap 36 → 35 | Unpitched (`None`) | Unpitched (`None`) | 35 | `None` |

### 2. Rhythm, pickups, tuplets, grace notes, and ties

| Fixture case | Musical setup | Independent expected result |
|---|---|---|
| 1-quarter pickup in 4/4 | `Measure::pickup(m1, 1, 4/4)` followed by 4/4 `m2` | `m1.actual_length == 1`, `start_of(m2, pass 1) == 1` quarter (no fake leading silence), zero diagnostics when filled with 1 quarter note |
| Incomplete regular bar & empty gap vs rest | Regular 4/4 bar with `actual_length == 3`; quarter note `[0, 1)`, written rest `[1, 2)` | `IncompleteMeasure(actual=3, nominal=4)`, `IncompleteVoice(filled=2, expected=3)`, `measure_gaps == [[2, 3)]` (rest is not a gap) |
| Triplet eighths (`TupletRatio::TRIPLET` = 3:2) | 3 triplet eighths at offsets `0`, `1/3`, `2/3` | `notated_length == 1/2`, effective `length == 1/3`, ends at `1/3`, `2/3`, `1` exactly |
| Grace events in pickup | Two grace notes (sixteenth acciaccatura seq 0, half appoggiatura seq 1) at offset `0` + ordinary quarter at `0` | Valid without overlap or pickup overflow; `describe_grace_notes()` yields 2 grace notes; `describe_notes()` yields 1 ordinary note |
| Branching tie across 1st/2nd endings | Form `[M1, M2, M1, M3]`; `n1` at M1 beat 4 tied to `n2` (M2 beat 1) and `n3` (M3 beat 1) | Single source `NoteId` `n1`; pass 1 continues `n1 → n2`, pass 2 continues `n1 → n3`; playback emits 2 attacks for `n1` and suppresses `n2`, `n3` |
| Repeat-back tie | Form `[M1, M2, M1, M2]`; `n2` (M2 beat 4) tied to `n1` (M1 beat 1) | `(n1, pass 1)` attacks; `(n1, pass 2)` is suppressed; total attacks = 3 |
| Copied branching ties | Six 4/4 bars at 120 in the form `[M1, M2, M1, M3, M4, M5, M4, M6]`; C4 on M1 beat 4 tied into M2 and M3 beat 1; `CopyMeasures` of M1–M3 onto M4–M6 | 4 ties; the copied beat-4 note ties into both copied endings; attacks at frames `72,000`, `264,000`, `456,000` and `648,000` at 48 kHz, as when the same music is entered by hand |
| Bar-relative written tempo vs linear `TempoMap` | 8 bars, written tempo 120 at bar 1 and 96 at bar 5; linear tempo 96 at quarter 16 + beat clip at quarter 16; insert repeat `[1, 2, 1, 2, 3..8]` | Written tempo at bar 5 moves from quarter `16` to `24` (`Timeline::written_tempo_occurrences` / `Timeline::compile_written_tempos`); linear `TempoMap` and beat clip remain at quarter `16` (frame `384,000` at 48 kHz) |
| Written marks vs linear map with a pickup (shared arrangement) | 1-quarter pickup + 8 bars, written tempo 120 at the pickup and 96 at bar 5; the linear map stays at 120 | Bar 5 starts at quarter `17` (frame `408,000` at 48 kHz) and bar 6 at quarter `21`: frame `504,000` on the linear map that playback uses, frame `528,000` with the written marks compiled onto the form (`Timeline::compile_written_tempos`) |
