# S1 evidence · Multi-instrument score and structural commands

21 December 2026 · [Specification](../plan/editor.md#s1) · [Checkpoint](../development.md#current-checkpoint) · [M0.5 evidence](m0.5-time-and-placement.md) · [M0 review corrections](m0-review-corrections.md) · [Domain diagram](../architecture/03-project-domain.md) · [Score fixtures](../../tests/fixtures/score/README.md)

S1 extends `librecompose-project-core` from a single guitar instrument to a multi-instrument arrangement model, written rhythmic structures, staff and timeline markings, explicit ties (including branching ties across repeats), and transactional structural commands routed through the one `CommandService`, proposal review, dependency tracker, and session history.

## Revision and environment

| Field | Value |
|---|---|
| Base | `3b4f6b864ab37620a5426c287e028feb9a8aabb2` (accepted M0 baseline, 473 tests in debug and release) |
| Platform | Linux x86_64 |
| Tools | Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. CLion MCP verified connected on `tooloud/`; file edits and verification executed with local tools. |
| Dependencies | Zero external Cargo dependencies added. Workspace builds offline with an empty Cargo cache and `#![forbid(unsafe_code)]`. |

## Architecture and domain design

### 1. Instrument assignments and note representation (R1–R2, R13)

- `InstrumentAssignment` is a closed three-family enum preventing invalid cross-family states by construction:
  - `Fretted(FrettedInstrument)` — tuning (1..=255 strings), highest fret, capo, and diatonic/chromatic `Transposition` (guitar `OCTAVE_DOWN`, playable 4-string bass `Tuning::standard_bass()` + `OCTAVE_DOWN`, custom fretted instruments).
  - `Pitched(PitchedInstrument)` — non-fretted pitched instruments carrying explicit `Transposition` (`Transposition::CONCERT` for 2-staff piano, `Transposition::B_FLAT` for B♭ clarinet, `F_HORN`, `E_FLAT_ALTO`, or custom diatonic + chromatic offsets). No string, fret, or capo fields exist on this family.
  - `Percussion(PercussionKit)` — bounded kit (`1..=PercussionKit::MAX_SOUNDS` = 256) of named `PercussionSound` entries identified by stable `PercussionSoundId` with optional `midi: Option<u8>` (`0..=127`). Remapping MIDI preserves every note's sound identity; unmapped sounds remain valid and emit `Diagnostic::UnmappedPercussionSound`.
- `Note` stores `(NoteId, NoteContent)` where `NoteContent` is `Fretted(FrettedNote)` | `Pitched(PitchedNote)` | `Percussion(PercussionNote)`. Whole-candidate validation rejects mismatched note/instrument pairs with `StructureError::NoteInstrumentMismatch` and missing kit sounds with `StructureError::UnknownPercussionSound`.
- Linked projections generalize cleanly without duplicating editable state:
  - `NoteDescription` holds `content: DescribedContent` (`Fretted`, `Pitched`, `Percussion`) with convenience accessors `.sounding()`, `.written()`, `.midi()`, `.fingering()`, `.capo()`, `.percussion()`.
  - `NoteDescription::tablature()` returns `Option<TabNote>` — `Some` for fretted parts (guitar, bass) and `None` for non-fretted pitched (piano, clarinet) and percussion parts.
  - `NotationNote` carries `NotationPitch::{Pitched(SpelledPitch), Percussion { sound, name }}`; `PotentialAttack` carries `AttackSound::{Pitched { midi }, Percussion { sound, midi }}`.
- Retuning (`Command::RetunePart`) requires an explicit `RetunePolicy`:
  - `PreserveFrets { fallback_key }`: keeps `(string, fret)`, recomputes changed sounding pitches using the staff's active key signature (converted through the new transposition) before falling back to `fallback_key` (preserving any imported `FingeringConflict` on untouched/conflicting stops), and keeps out-of-range stops representable for `Playability::Report` (`FretOutOfRange`) or atomic rollback under `Playability::Require`.
  - `PreservePitches { choices }`: preserves spelled sounding pitches, refingers on the current string when possible, returns `Rejection::RetuneChoices(Vec<RetuneAmbiguity>)` when a string change is needed without an explicit choice, and preserves unplayable/conflicting stops under `Report` or rolls back under `Require`. Also adapts fretted grace events consistently.

### 2. Rhythm, pickups, tuplets, grace events, markings, ties, and repeats (R3–R7, R9)

- **Meters, pickups, and gaps**: `TimeSignature` (nonzero numerator, power-of-two denominator in `{1..=64}`), `MeasureKind::{Regular, Pickup}`, `Measure::with_time_signature`, `Measure::pickup` (enforcing `actual_length < nominal_length` with no fake leading silence padding; unmetered pickup commands return `ValueError::PickupRequiresTimeSignature`), and `Measure::with_meter`. Existing M0 `Measure::new` stays unmetered so all M0 fixtures emit zero new diagnostics. Metered regular bars with `actual_length != nominal_length` emit `Diagnostic::IncompleteMeasure`; underfilled active voices in metered bars emit `Diagnostic::IncompleteVoice` (detecting gaps without arithmetic overflow and reporting `filled: Option<Rational>` via exact `Fraction` fallback so extreme prime-tuplet sums never silently truncate). `Project::measure_gaps(slot, measure)` returns unoccupied `MeasureGap` intervals while treating written rests as occupied time.
- **Written vs effective duration and tuplets**: `TupletRatio` (`actual:normal`, nonzero distinct `u16`, `TRIPLET` = 3:2, `QUINTUPLET` = 5:4) scales `WrittenValue::notated_length()` by exact `Rational` `normal / actual` to produce `WrittenValue::length()` (e.g., 3 triplet eighths have `notated_length = 1/2` and `length = 1/3`, filling 1 quarter beat at `0`, `1/3`, `2/3` without rounding).
- **Grace events**: `GraceEvent` (`GraceEventId`, `position`, `sequence: u16`, `GraceKind::{Acciaccatura, Appoggiatura}`, notated `WrittenValue`, 1..=`Event::MAX_NOTES` notes) lives in `Voice::grace_events`, separate from ordinary positive-duration events, so grace notes never violate ordinary overlap or pickup length invariants and do not create string conflicts with ordinary notes. Projected via `Project::describe_grace_notes()` / `describe_grace_note()` (`GraceNoteSource`), and located on `CommandError::Unplayable.grace_notes: Vec<UnplayableGraceNote>` whenever `Playability::Require` refuses a grace-note diagnostic.
- **Staff markings**: `Clef`, `ClefChange`, `KeyChange` (written key per staff/measure + `KeyChange::from_concert` using exact `fifths_written_to_sounding = 7*chromatic - 12*diatonic`), `Dynamic`, `DynamicMark` (staff-wide or voice-scoped). Percussion parts reject key signatures and non-percussion clefs; transposing staves reject written keys whose concert transposition lies outside `[-7, +7]` fifths. Resolved via `Project::clef_at`, `written_key_at`, `concert_key_at`, and `dynamic_at` (with out-of-measure offsets returning `None`).
- **Ties and branching repeats**: `Tie { from, to }` stored on `Score::with_ties` (bounded by `Score::MAX_TIES = 65_536`). Validated for ordinary note existence, non-self, same voice, non-percussion, MIDI pitch equivalence (allowing enharmonic ties like C♯4→D♭4), intra-measure contiguity or cross-bar adjacency in the active `Timeline` form, non-duplication, and per-measure uniqueness. A single source `NoteId` may branch into multiple ending measures (`[M1, M2, M1, M3]`) or repeat back (`[M1, M2, M1, M2]`) without duplicating source note identities. Resolved deterministically via bounded `Project::tie_continuations() -> Result<Vec<TieContinuation>, PlaybackError>` (`Playback::MAX_ENTRIES` preflight) and O(notes + ties) single-note queries `tie_destination()` and `is_tie_continuation()` backed by O(1) form-index lookup on `Timeline`.
- **Playback and preflight consistency**: `Project::playback` suppresses tie-continuation attacks using O(form + notes + ties + emitted_entries) predecessor bucketing without materializing `ties × occurrences`, preserving attack order and `Unplaced` reporting; `Project::playback_entries()` subtracts exact suppressed continuations in O(form + notes + ties) (zero overhead when `ties` is empty) so preflight always matches `events.len() + unplaced.len()`.
- **Repeat markers and bar-relative written tempos**: `RepeatMarker` (`BarlineStart`, `BarlineEnd`, `RepeatCount >= 2`, `Ending`) and `WrittenTempo { position: MeasurePosition, mark: TempoMark }` live on `Timeline` alongside the explicit `form` and linear `TempoMap`. `Timeline::written_tempo_occurrences() -> Result<..., TempoError>` and `compile_written_tempos()` project bar-relative tempos onto the active form (moving bar 5 from quarter 16 to 24 when bars 1–2 repeat, and explicitly returning `TempoError::ArithmeticOverflow` or `TempoError::TooManyChanges` instead of silently dropping marks), while leaving existing M0.5 linear `TempoMap` and beat-anchored clip semantics intact.

### 3. Structural commands, dependencies, permissions, and rebase safety (R8, R10–R12)

- **Commands**: Added `ChangeAccidental`, `DeleteNote`, `InsertGraceNote`, `DeleteGraceEvent`, `AddTie`, `RemoveTie` (with `NoteRef::{Existing, Inserted}`), `SetClef`, `RemoveClef`, `SetWrittenKey`, `RemoveWrittenKey`, `SetDynamic`, `RemoveDynamic`, `SetWrittenTempo`, `RemoveWrittenTempo`, `SetRepeatMarkers`, `AddPart`, `DeletePart`, `AddStaff`, `DeleteStaff`, `AddVoice`, `InsertMeasure` (`MeasureFormPlacement::{InForm, GridOnly}`), `SetMeasureLength`, `DeleteMeasure`, `CopyMeasures` (`CopyScope::{AllParts, Parts}`), `ChangePercussionSound`, `RetunePart`, and `RemapPercussion`.
- **Copy/delete invariants**: `CopyMeasures` mints fresh `EventId`, `GraceEventId`, and `NoteId`s from `IdentitySequence`, reconnects internal intra-bar and valid adjacent cross-bar ties, drops boundary-crossing ties cleanly, handles overlapping source/target ranges deterministically, and rejects measure overflow atomically. Deleting a note, event, staff, part, or measure removes attached ties and markings cleanly with zero dangling references; deleting/inserting/resizing measures checks every clip's `OccurrenceLink` (`Rejection::LinkedOccurrence`) and never mutates original media sources or source offsets.
- **Dependencies, grants, and rebase safety**:
  - Extended `Dependency` with `StaffMarkings(StaffId)`, `Tie { voice, from_measure, to_measure }`, `PartStructure(PartId)`, and `ScoreStructure`; extended `Target` with `Instrument(PartId)`, `StaffMarkings(StaffId)`, `Grid`, and `ScoreStructure`.
  - Writing a `Tie` also advances `Versions` for both endpoint `Cell`s so open note proposals at either end go stale and remain stale after Undo. Writing `PartStructure(part)` (`AddStaff`, `DeleteStaff`, `AddVoice`) advances `Instrument(part)` so open cell, tie, and staff-marking proposals on that part go stale (and stay stale after Undo) while disjoint parts stay fresh.
  - Resizing a played measure (`SetMeasureLength`) detects shifted occurrence positions or performance end and emits `PlacementChange::Form` / `Dependency::Form`, invalidating open `AddClip`/`SetTempo`/`SplitClip` proposals and requiring `Target::Form`.
  - Every cell edit reads `StaffMarkings(staff)` in addition to sibling cells, `Instrument(part)`, `Grid`, and `Form`, so key/clef/dynamic/retune/grid changes stale dependent proposals even after Undo while disjoint parts stay fresh.
  - Delegate grants enforce strict scope boundaries with zero silent permission inheritance (`Target::Measures` covers intra/cross-measure ties only when both endpoints are granted; `Target::Occurrences` requires all sounding occurrences of both endpoints before and after; `StaffMarkings`, `Instrument`, `Grid`, `ScoreStructure` each require explicit targets; `Draft::finish` traverses parts/staves/voices in deterministic score order so `region`, `writes`, and first-uncovered `OutOfScope` errors are deterministic).
  - `Draft` keys voices by stable `VoiceSlot` (immune to part/staff index shifts) and enforces C6 raw-ID rejection across all newly created entity kinds (`PartId`, `StaffId`, `MeasureId`, `EventId`, `GraceEventId`, `NoteId`, `ClipId`), including `AddClip` occurrence links to newly inserted measures.
  - `CommandService::rebased` matches `Dependency` exhaustively: disjoint `Cell` (ordinary + grace events), `StaffMarkings`, `Tie`, `Tempo`, and `Track` proposals rebase safely without dropping deltas; structural writes (`Form`, `Grid`, `Instrument`, `PartStructure`, `ScoreStructure`, `Document`) read `Document` and refuse rebase (`None`) so structural deltas are never silently dropped.
  - `Proposal::diff` builds separate measure index maps for `base` and `candidate` and exposes `Proposal::grace_events()`.
- **Bounded collections**: All score/rhythm/marking constructors (`Score::new`, `Score::with_ties`, `Part::new`, `Staff::new`, `Staff::with_clefs`, `Staff::with_key_changes`, `Staff::with_dynamics`, `Voice::new`, `Voice::with_grace_events`, `PercussionKit::new`, `Ending::new`, `Timeline::with_repeat_markers`, `Timeline::with_written_tempos`) bound input with `bounded()` before draining infinite iterators. `Rejection` boxes its three new `StructureError` wrappers (`InvalidTie`, `InvalidMarking`, `InvalidStructure`) so `size_of::<CommandError>()` remains 112 bytes (< 128 bytes).

## Consumer compatibility (A1, AI2, AI11)

- **A1 (Plan compiler)**: Explicit `Timeline` form + `RepeatMarker` + `WrittenTempo::compile_written_tempos()` + deterministic `tie_continuations()` and `playback()` / `playback_entries()`.
- **AI2 (Editable accompaniment)**: Typed `AddPart` / `InsertNote` / `AddTie` / `SetClef` / `SetWrittenKey` / `SetDynamic` across 2-staff piano, guitar, playable 4-string bass, B♭ clarinet, and named drums through the exact same proposal/grant/review/approval pipeline as manual edits.
- **AI11 (TAB lessons)**: Fretted `TabNote` projection (`Option<TabNote>`) with stable `NoteId`s, string/fret/capo, `Occurrence`-addressed repeat positions, and `RetunePart` diagnostics without mutating recorded takes.

## Unresolved limitations and decisions for architecture confirmation

| ID | Topic | S1 choice | Confirmation / future boundary |
|---|---|---|---|
| S1-D1 | Bar-relative `WrittenTempo` vs linear `TempoMap` precedence | Kept linear `TempoMap` authoritative for `Project::playback` and beat-anchored clips (preserving M0.5), storing `WrittenTempo` alongside it with explicit `written_tempo_occurrences()` and `compile_written_tempos()`. | Confirm whether A1 should compile `written_tempos` into linear `TempoMap` automatically on repeat expansion or keep recompilation an explicit transactional command. |
| S1-D2 | Grace-note playback realization | Grace events are validated, projected (`describe_grace_notes`), edited, retuned, copied, and proposed separately from ordinary events, and are not emitted as heuristic pre-beat steals in `Project::playback`. | Confirm that grace-note onset/duration realization belongs to A1 performance rendering rather than S1 score timing. |
| S1-D3 | `IncompleteVoice` on empty voices in metered bars | Only voices with `>= 1` ordinary event in a metered bar emit `Diagnostic::IncompleteVoice`; completely empty voices report `[0, actual_length)` through `Project::measure_gaps()` without spamming tacet bars. | Confirm whether S2/S4 want tacet voices silent in `diagnostics()` as designed. |
| S1-D4 | Instrument changes mid-part, techniques (harmonics/bends), and polymeter | Deferred beyond S1 (`InstrumentAssignment` covers one part; retuning uses `RetunePart`). | Planned for later score/import packages (S3/S4/M2). |
| S1-D5 | `Proposal::reads()` now includes `Dependency::StaffMarkings(staff)` | Updated one M0 literal assertion in `tests/proposals.rs` to include `StaffMarkings(GUITAR_STAFF)` so key/clef/dynamic edits stale dependent proposals. | Confirm this semantic extension of M0.4 read dependencies. |

## Costs

Measured in release mode on Linux x86_64 (`cargo run --release --locked --offline --example s1_arrangement` and `--example command_history`).

Entity sizes: `Note = 48 B`, `Event = 128 B`, `Measure = 64 B`, `Command = 144 B`, `CommandError = 112 B`.

### S1 multi-instrument arrangement (`examples/s1_arrangement.rs`)

Five parts (2-staff piano, guitar with triplets, 4-string bass, B♭ clarinet with cross-bar ties, 3-piece named drum kit) plus a 1-quarter pickup:

| Bars | Notes | Ties | Validate (ms) | Describe all (ms) | Retune guitar (ms) | Copy 4 bars (ms) | Tie resolve (µs) | Preflight (µs) | Playback 48 kHz (ms) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 | 153 | 8 | 0.044 | 0.007 | 0.072 | 0.194 | 28.6 | 22.3 | 0.286 |
| 64 | 1,217 | 64 | 0.501 | 0.053 | 0.634 | 1.090 | 245.4 | 180.5 | 2.335 |
| 256 | 4,865 | 256 | 1.380 | 0.210 | 2.531 | 4.272 | 1,002.0 | 724.2 | 9.495 |

### Session history (`examples/command_history.rs`)

| Notes | Voices | Events/voice | Validation (µs) | One edit (µs) | 64-cmd batch (µs) | Undo (µs) | Redo (µs) | Voice copy (KiB) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,024 | 1 | 1,024 | 470.5 | 486.6 | 731.2 | 1.0 | 0.4 | 128.0 |
| 4,096 | 16 | 256 | 1,261.6 | 1,631.5 | 1,671.5 | 0.7 | 0.3 | 32.0 |
| 16,384 | 16 | 1,024 | 5,833.8 | 8,098.1 | 7,781.7 | 0.9 | 0.3 | 128.0 |

## Verification and independent review

- **Checks run on final S1 tree**: `./scripts/doctor.sh`, `./scripts/check.sh` (`cargo fmt --check`, `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`, debug tests), `cargo test --workspace --locked --offline --release`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items`, `git diff --check`, and release examples `s1_arrangement` and `command_history`.
- **Test baseline**: **521 tests** passing in each profile (59 unit, 447 acceptance = 399 M0 + 48 S1 [`13` `s1_instruments`, `16` `s1_rhythm_and_grid`, `19` `s1_commands_and_history`], 10 doctests, 5 compile-fail), 0 failures, 0 warnings.
- **Independent review (Gemini 4 Neon, XHigh reasoning, read-only audit + 12 adversarial probes in isolated `/tmp` copy)**: Returned **Accept with fixes**, surfacing 8 blocking findings (B1 tie expansion OOM bypass on 500 tied notes × 65,536 repeats; B2 `AddVoice`/`AddStaff`/`DeleteStaff` stale-proposal soundness; B3 `SetMeasureLength` missing `PlacementChange::Form` / `Dependency::Form`; B4 C6 raw-ID bypass in `AddClip` after `InsertMeasure`; B5 `RetunePolicy::PreserveFrets` ignoring active staff key; B6 `CopyMeasures` checking source instead of target bar length for cross-bar ties; B7 non-deterministic `HashMap` order in `Draft::finish`; B8 `CommandError::Unplayable` dropping grace notes) and 5 non-blocking findings (N1 out-of-measure `clef_at`/`dynamic_at`; N2 silent drop on `WrittenTempo` overflow; N3 `IncompleteVoice.filled` silent truncation on 64-bit `Rational` overflow; N4 synthetic `0/0` error on unmetered pickup; N5 doc accuracy).
- **Resolution & Independent Recheck (Gemini 4 Neon, XHigh reasoning, read-only audit + 15 adversarial probes in isolated `/tmp` copy)**: All B1–B8 and N1–N5 findings resolved with regression tests (including B1 completing in `0.03s` under a 256 MiB `ulimit -v 262144` address-space cap, plus a 32,767-predecessor / 65,534-tie worst-case probe completing in `0.48s` under 256 MiB). Independent recheck returned **Accept** with zero blocking findings. All three minor non-blocking recheck remarks (NB-1 doc counts, NB-2 `PartStructure` doc list, and NB-3 `[RemoveTie, AddTie]` `Edit`/`Propose` parity) were also resolved and verified before commit.
