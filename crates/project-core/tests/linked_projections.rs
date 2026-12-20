//! Acceptance tests for M0.2, linked notation and tablature projections.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, capo or fret calculation cannot also produce the value
//! it is compared with. Case letters refer to the M0.2 assignment.

use librecompose_project_core::{
    Alteration, Capo, Diagnostic, Event, EventId, Fingering, Fret, InstrumentAssignment,
    LocalOffset, Measure, MeasureId, MeasurePosition, NotationNote, Note, NoteId, NoteSource,
    NoteValue, OrdinaryLength, Part, PartId, PotentialAttack, Project, ProjectId, Rational, Score,
    SpelledPitch, Staff, StaffId, Step, StringNumber, TabNote, Timeline, Tuning, ValueError, Voice,
    VoiceNumber, VoiceSlot, WrittenValue,
};

const PROJECT: u128 = 0x7002;
const BAR_1: u128 = 0x1101;
const BAR_2: u128 = 0x1102;
const GUITAR: u128 = 0x2101;
const DROP_D_GUITAR: u128 = 0x2102;
const GUITAR_STAFF: u128 = 0x3101;
const DROP_D_STAFF: u128 = 0x3102;
const G1_EVENT: u128 = 0x4101;
/// The note labelled `g1` in the shared musical example.
const G1: u128 = 0x5101;

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn natural(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Natural, octave)
}

fn string(number: u8) -> StringNumber {
    StringNumber::new(number).unwrap()
}

fn fingering(string_number: u8, fret: u8) -> Fingering {
    Fingering::new(string(string_number), Fret::new(fret))
}

fn quarters(numerator: i64, denominator: u64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn offset(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        MeasureId::new(measure).unwrap(),
        offset(numerator, denominator),
    )
}

fn standard_guitar(capo: u8) -> InstrumentAssignment {
    InstrumentAssignment::standard_guitar(Capo::at_fret(capo)).unwrap()
}

fn drop_d_tuning() -> Tuning {
    Tuning::new([
        natural(Step::E, 4),
        natural(Step::B, 3),
        natural(Step::G, 3),
        natural(Step::D, 3),
        natural(Step::A, 2),
        natural(Step::D, 2),
    ])
    .unwrap()
}

fn quarter_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn note_id(value: u128) -> NoteId {
    NoteId::new(value).unwrap()
}

fn event_id(value: u128) -> EventId {
    EventId::new(value).unwrap()
}

fn slot(staff: u128, voice: u8) -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(staff).unwrap(),
        VoiceNumber::new(voice).unwrap(),
    )
}

/// The shared identities and rhythm of `g1`, written as literals.
fn g1_source() -> NoteSource {
    NoteSource {
        note: note_id(G1),
        event: event_id(G1_EVENT),
        part: PartId::new(GUITAR).unwrap(),
        voice: slot(GUITAR_STAFF, 1),
        position: at(BAR_1, 0, 1),
        written_value: quarter_note(),
        length: quarters(1, 1),
        end: offset(1, 1),
    }
}

/// A quarter-note event holding one note, identified by `id` for both.
fn quarter_event(
    id: u128,
    position: MeasurePosition,
    sounding: SpelledPitch,
    stop: Fingering,
) -> Event {
    let note = Note::new(note_id(0x5000 + id), sounding, stop);
    Event::new(event_id(0x4000 + id), position, quarter_note(), note).unwrap()
}

/// A one-bar project whose guitar holds one quarter note at local zero.
fn one_note_project(
    instrument: InstrumentAssignment,
    sounding: SpelledPitch,
    stop: Fingering,
) -> Project {
    let note = Note::new(NoteId::new(G1).unwrap(), sounding, stop);
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let event = Event::new(
        EventId::new(G1_EVENT).unwrap(),
        at(BAR_1, 0, 1),
        quarter,
        note,
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]);
    let staff = Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), [voice]);
    let part = Part::new(PartId::new(GUITAR).unwrap(), instrument, [staff]);
    let timeline =
        Timeline::new([Measure::new(MeasureId::new(BAR_1).unwrap(), quarters(4, 1))]).unwrap();
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(Score::new([part])),
    )
    .unwrap()
}

mod instrument {
    use super::*;

    #[test]
    fn a_standard_guitar_has_twenty_two_frets() {
        let guitar = standard_guitar(0);

        assert_eq!(guitar.highest_fret(), Fret::new(22));
        assert_eq!(guitar.capo(), Capo::NONE);
        assert_eq!(guitar.tuning(), &Tuning::standard_guitar());
    }

    #[test]
    fn drop_d_lowers_only_the_sixth_string() {
        let drop_d = Tuning::new([
            natural(Step::E, 4),
            natural(Step::B, 3),
            natural(Step::G, 3),
            natural(Step::D, 3),
            natural(Step::A, 2),
            natural(Step::D, 2),
        ])
        .unwrap();

        let midi: Vec<_> = drop_d
            .open_strings()
            .iter()
            .map(|open| open.midi())
            .collect();

        assert_eq!(midi, [64, 59, 55, 50, 45, 38]);
        assert_eq!(drop_d.open_strings()[5], natural(Step::D, 2));
    }

    #[test]
    fn a_tuning_needs_at_least_one_string() {
        assert_eq!(Tuning::new([]), Err(ValueError::EmptyTuning));
    }

    #[test]
    fn a_tuning_has_at_most_two_hundred_fifty_five_strings() {
        let low_e = natural(Step::E, 2);

        assert_eq!(
            Tuning::new(std::iter::repeat_n(low_e, 256)),
            Err(ValueError::TooManyStrings(256))
        );
        assert!(Tuning::new(std::iter::repeat_n(low_e, 255)).is_ok());
    }

    #[test]
    fn a_capo_must_lie_on_the_fretboard() {
        let rejected = InstrumentAssignment::guitar(
            Tuning::standard_guitar(),
            Fret::new(22),
            Capo::at_fret(23),
        );

        assert_eq!(
            rejected,
            Err(ValueError::CapoBeyondFretboard {
                capo: Capo::at_fret(23),
                highest_fret: Fret::new(22),
            })
        );
        let at_the_last_fret = InstrumentAssignment::guitar(
            Tuning::standard_guitar(),
            Fret::new(22),
            Capo::at_fret(22),
        );
        assert_eq!(at_the_last_fret.unwrap().capo(), Capo::at_fret(22));
        assert_eq!(
            InstrumentAssignment::standard_guitar(Capo::at_fret(23)),
            Err(ValueError::CapoBeyondFretboard {
                capo: Capo::at_fret(23),
                highest_fret: Fret::new(22),
            })
        );
    }

    #[test]
    fn a_stored_fret_past_the_highest_fret_is_kept_with_a_diagnostic() {
        // Capo 2 plus relative fret 21 reaches physical fret 23 on a 22-fret
        // guitar. String 1 then stops E4 + 23 semitones, E♭6 (MIDI 87).
        let project = one_note_project(
            standard_guitar(2),
            pitch(Step::E, Alteration::Flat, 6),
            fingering(1, 21),
        );

        assert_eq!(
            project.diagnostics(),
            [Diagnostic::FretOutOfRange {
                note: NoteId::new(G1).unwrap()
            }]
        );
        let g1 = project.describe_note(NoteId::new(G1).unwrap()).unwrap();
        assert_eq!(g1.fingering, fingering(1, 21));
        assert_eq!(g1.midi, 87);
    }

    #[test]
    fn capo_two_and_relative_fret_twenty_reach_the_highest_fret() {
        // Physical fret 22 on string 1 stops E4 + 22 semitones, D6 (MIDI 86).
        let project = one_note_project(standard_guitar(2), natural(Step::D, 6), fingering(1, 20));

        assert!(project.diagnostics().is_empty());
    }
}

mod reference {
    use super::*;

    #[test]
    fn case_a_g1_feeds_notation_tablature_and_one_attack() {
        let project = one_note_project(standard_guitar(0), natural(Step::E, 4), fingering(1, 0));

        let notes: Vec<_> = project.describe_notes().collect();

        assert_eq!(notes.len(), 1);
        let g1 = &notes[0];
        assert_eq!(g1.source(), g1_source());
        assert_eq!(
            g1.notation(),
            NotationNote {
                source: g1_source(),
                written: natural(Step::E, 5),
                diagnostics: Vec::new(),
            }
        );
        assert_eq!(
            g1.tablature(),
            TabNote {
                source: g1_source(),
                fingering: fingering(1, 0),
                capo: Capo::NONE,
                diagnostics: Vec::new(),
            }
        );
        assert_eq!(
            g1.attack(),
            PotentialAttack {
                source: g1_source(),
                midi: 64,
            }
        );
        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn case_k_a_conflicting_imported_fingering_stays_visible_in_both_views() {
        // Open string 2 stops B3, not the stored E4.
        let project = one_note_project(standard_guitar(0), natural(Step::E, 4), fingering(2, 0));

        let g1 = project.describe_notes().next().unwrap();

        let conflict = Diagnostic::FingeringConflict { note: note_id(G1) };
        let notation = g1.notation();
        let tab = g1.tablature();
        assert_eq!(notation.source, g1_source());
        assert_eq!(tab.source, g1_source());
        assert_eq!(notation.written, natural(Step::E, 5));
        assert_eq!(notation.diagnostics, [conflict]);
        assert_eq!(tab.fingering, fingering(2, 0));
        assert_eq!(tab.diagnostics, [conflict]);
        assert_eq!(g1.attack().midi, 64);
        assert_eq!(g1.sounding, natural(Step::E, 4));
        assert_eq!(project.diagnostics(), [conflict]);
    }
}

mod bulk {
    use super::*;

    /// Two bars, a standard guitar with two voices and a drop-D guitar with
    /// capo 2. Notes are listed in score order: parts, staves, voices, events.
    fn ensemble() -> Project {
        let standard_voices = [
            Voice::new(
                VoiceNumber::new(1).unwrap(),
                [
                    quarter_event(1, at(BAR_1, 0, 1), natural(Step::E, 4), fingering(1, 0)),
                    quarter_event(2, at(BAR_2, 3, 1), natural(Step::B, 3), fingering(2, 0)),
                ],
            ),
            Voice::new(
                VoiceNumber::new(2).unwrap(),
                [quarter_event(
                    3,
                    at(BAR_1, 0, 1),
                    natural(Step::E, 2),
                    fingering(6, 0),
                )],
            ),
        ];
        let drop_d_voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [
                // Capo 2 raises open D2 to E2 and open E4 to F♯4.
                quarter_event(4, at(BAR_1, 1, 1), natural(Step::E, 2), fingering(6, 0)),
                quarter_event(
                    5,
                    at(BAR_2, 0, 1),
                    pitch(Step::F, Alteration::Sharp, 4),
                    fingering(1, 0),
                ),
            ],
        );
        let drop_d_capo_2 =
            InstrumentAssignment::guitar(drop_d_tuning(), Fret::new(22), Capo::at_fret(2)).unwrap();
        let score = Score::new([
            Part::new(
                PartId::new(GUITAR).unwrap(),
                standard_guitar(0),
                [Staff::new(
                    StaffId::new(GUITAR_STAFF).unwrap(),
                    standard_voices,
                )],
            ),
            Part::new(
                PartId::new(DROP_D_GUITAR).unwrap(),
                drop_d_capo_2,
                [Staff::new(
                    StaffId::new(DROP_D_STAFF).unwrap(),
                    [drop_d_voice],
                )],
            ),
        ]);
        let timeline = Timeline::new([
            Measure::new(MeasureId::new(BAR_1).unwrap(), quarters(4, 1)),
            Measure::new(MeasureId::new(BAR_2).unwrap(), quarters(4, 1)),
        ])
        .unwrap();
        Project::new(ProjectId::new(PROJECT).unwrap(), timeline, Some(score)).unwrap()
    }

    #[test]
    fn case_l_projects_every_note_once_in_score_order() {
        let project = ensemble();

        let notes: Vec<_> = project.describe_notes().collect();

        let identities: Vec<_> = notes.iter().map(|note| (note.note, note.event)).collect();
        assert_eq!(
            identities,
            [
                (note_id(0x5001), event_id(0x4001)),
                (note_id(0x5002), event_id(0x4002)),
                (note_id(0x5003), event_id(0x4003)),
                (note_id(0x5004), event_id(0x4004)),
                (note_id(0x5005), event_id(0x4005)),
            ]
        );
        let placed: Vec<_> = notes
            .iter()
            .map(|note| (note.voice, note.position))
            .collect();
        assert_eq!(
            placed,
            [
                (slot(GUITAR_STAFF, 1), at(BAR_1, 0, 1)),
                (slot(GUITAR_STAFF, 1), at(BAR_2, 3, 1)),
                (slot(GUITAR_STAFF, 2), at(BAR_1, 0, 1)),
                (slot(DROP_D_STAFF, 1), at(BAR_1, 1, 1)),
                (slot(DROP_D_STAFF, 1), at(BAR_2, 0, 1)),
            ]
        );
        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn case_l_views_keep_the_instrument_context_of_each_part() {
        let project = ensemble();

        let tab: Vec<_> = project
            .describe_notes()
            .map(|note| {
                let tab = note.tablature();
                (tab.source.part, tab.fingering, tab.capo)
            })
            .collect();
        let written: Vec<_> = project
            .describe_notes()
            .map(|note| note.notation().written)
            .collect();

        let standard = PartId::new(GUITAR).unwrap();
        let drop_d = PartId::new(DROP_D_GUITAR).unwrap();
        assert_eq!(
            tab,
            [
                (standard, fingering(1, 0), Capo::NONE),
                (standard, fingering(2, 0), Capo::NONE),
                (standard, fingering(6, 0), Capo::NONE),
                (drop_d, fingering(6, 0), Capo::at_fret(2)),
                (drop_d, fingering(1, 0), Capo::at_fret(2)),
            ]
        );
        assert_eq!(
            written,
            [
                natural(Step::E, 5),
                natural(Step::B, 4),
                natural(Step::E, 3),
                natural(Step::E, 3),
                pitch(Step::F, Alteration::Sharp, 5),
            ]
        );
    }

    #[test]
    fn case_l_each_note_yields_exactly_one_potential_attack() {
        let project = ensemble();

        let attacks: Vec<_> = project.describe_notes().map(|note| note.attack()).collect();

        let midi: Vec<_> = attacks.iter().map(|attack| attack.midi).collect();
        assert_eq!(midi, [64, 59, 40, 40, 66]);
        let distinct: std::collections::HashSet<_> =
            attacks.iter().map(|attack| attack.source.note).collect();
        assert_eq!(distinct.len(), attacks.len());
    }

    #[test]
    fn case_l_bulk_and_single_lookups_agree() {
        let project = ensemble();

        for note in project.describe_notes() {
            assert_eq!(project.describe_note(note.note), Some(note));
        }
    }

    #[test]
    fn case_l_empty_and_audio_only_projects_fabricate_no_notes() {
        let timeline =
            Timeline::new([Measure::new(MeasureId::new(BAR_1).unwrap(), quarters(4, 1))]).unwrap();
        let empty_part = Part::new(
            PartId::new(GUITAR).unwrap(),
            standard_guitar(0),
            [Staff::new(
                StaffId::new(GUITAR_STAFF).unwrap(),
                [Voice::new(VoiceNumber::new(1).unwrap(), [])],
            )],
        );

        let empty_score = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            timeline.clone(),
            Some(Score::new([empty_part])),
        )
        .unwrap();
        let audio_only = Project::new(ProjectId::new(PROJECT).unwrap(), timeline, None).unwrap();

        assert_eq!(empty_score.describe_notes().count(), 0);
        assert_eq!(audio_only.describe_notes().count(), 0);
    }
}
