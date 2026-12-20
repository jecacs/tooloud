//! Acceptance tests for M0.2, linked notation and tablature projections.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, capo or fret calculation cannot also produce the value
//! it is compared with. Case letters refer to the M0.2 assignment.

use librecompose_project_core::{
    Alteration, Capo, Diagnostic, Event, EventId, Fingering, Fret, InstrumentAssignment,
    LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OrdinaryLength,
    Part, PartId, Project, ProjectId, Rational, Score, SpelledPitch, Staff, StaffId, Step,
    StringNumber, Timeline, Tuning, ValueError, Voice, VoiceNumber, WrittenValue,
};

const PROJECT: u128 = 0x7002;
const BAR_1: u128 = 0x1101;
const GUITAR: u128 = 0x2101;
const GUITAR_STAFF: u128 = 0x3101;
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
