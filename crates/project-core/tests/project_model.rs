//! Acceptance tests for M0.1, the minimal project and score model.
//!
//! Each module follows one row of the M0.1 acceptance checklist in
//! `docs/plan/core.md`. The tests use only the public API. Expected musical
//! values are literals, so a faulty pitch or time conversion cannot also
//! produce the value it is compared with.

use librecompose_project_core::{
    Alteration, Capo, Fingering, Fret, LocalOffset, Measure, MeasureId, MeasurePosition, NoteValue,
    OrdinaryLength, Project, ProjectId, Rational, SpelledPitch, Step, StringNumber, StructureError,
    Timeline, Tuning, ValueError, WrittenValue,
};

const PROJECT: u128 = 0x7001;
const BAR_1: u128 = 0x1001;
const BAR_2: u128 = 0x1002;

fn project_id() -> ProjectId {
    ProjectId::new(PROJECT).unwrap()
}

fn measure_id(value: u128) -> MeasureId {
    MeasureId::new(value).unwrap()
}

fn rational(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

/// An exact positive length in quarter notes.
fn quarters(numerator: i64, denominator: u64) -> OrdinaryLength {
    OrdinaryLength::new(rational(numerator, denominator)).unwrap()
}

/// An exact nonnegative measure-relative offset in quarter notes.
fn offset(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(rational(numerator, denominator)).unwrap()
}

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn four_four(id: u128) -> Measure {
    Measure::new(measure_id(id), quarters(4, 1))
}

mod no_score {
    use super::*;

    #[test]
    fn a_project_owns_an_ordered_four_four_grid_without_a_score() {
        let timeline = Timeline::new([Measure::new(measure_id(BAR_1), quarters(4, 1))]).unwrap();

        let project = Project::new(project_id(), timeline, None).unwrap();

        assert_eq!(project.id(), project_id());
        assert!(project.score().is_none());
        let grid: Vec<_> = project
            .timeline()
            .measures()
            .iter()
            .map(|measure| (measure.id(), measure.actual_length()))
            .collect();
        assert_eq!(grid, [(measure_id(BAR_1), quarters(4, 1))]);
        assert!(project.diagnostics().is_empty());
    }
}

mod one_note {
    use super::*;

    #[test]
    fn spelled_pitches_derive_midi_numbers() {
        use Alteration::{DoubleFlat, DoubleSharp, Flat, Natural, Sharp};
        let cases = [
            (Step::C, Natural, -1, 0),
            (Step::C, Natural, 4, 60),
            (Step::E, Natural, 4, 64),
            (Step::E, Natural, 5, 76),
            (Step::F, Sharp, 4, 66),
            (Step::B, Flat, 3, 58),
            (Step::C, Sharp, 4, 61),
            (Step::D, Flat, 4, 61),
            (Step::B, Sharp, 3, 60),
            (Step::C, Flat, 4, 59),
            (Step::D, DoubleFlat, 4, 60),
            (Step::E, DoubleSharp, 2, 42),
            (Step::G, Natural, 9, 127),
        ];
        for (step, alteration, octave, midi) in cases {
            let value = pitch(step, alteration, octave);

            assert_eq!(value.midi(), midi, "{step:?} {alteration:?} {octave}");
        }
    }

    #[test]
    fn standard_guitar_tuning_numbers_strings_from_the_highest() {
        let tuning = Tuning::standard_guitar();

        let expected = [
            pitch(Step::E, Alteration::Natural, 4),
            pitch(Step::B, Alteration::Natural, 3),
            pitch(Step::G, Alteration::Natural, 3),
            pitch(Step::D, Alteration::Natural, 3),
            pitch(Step::A, Alteration::Natural, 2),
            pitch(Step::E, Alteration::Natural, 2),
        ];
        assert_eq!(tuning.open_strings(), expected);
        let midi: Vec<_> = tuning
            .open_strings()
            .iter()
            .map(|open| open.midi())
            .collect();
        assert_eq!(midi, [64, 59, 55, 50, 45, 40]);
    }

    #[test]
    fn a_fingering_keeps_string_and_fret_separate() {
        let fingering = Fingering::new(StringNumber::new(2).unwrap(), Fret::new(5));

        assert_eq!(fingering.string().get(), 2);
        assert_eq!(fingering.fret().get(), 5);
        assert_eq!(Fret::OPEN, Fret::new(0));
        assert_eq!(Capo::NONE.fret(), 0);
        assert_eq!(Capo::at_fret(2).fret(), 2);
    }

    #[test]
    fn enharmonic_spellings_remain_distinct_pitches() {
        let c_sharp = pitch(Step::C, Alteration::Sharp, 4);
        let d_flat = pitch(Step::D, Alteration::Flat, 4);

        assert_ne!(c_sharp, d_flat);
        assert_eq!(c_sharp.midi(), d_flat.midi());
        assert_eq!(
            (d_flat.step(), d_flat.alteration(), d_flat.octave()),
            (Step::D, Alteration::Flat, 4)
        );
    }
}

mod coordinates_and_identity {
    use super::*;

    #[test]
    fn the_nil_identity_is_rejected() {
        assert_eq!(ProjectId::new(0), Err(ValueError::NilIdentity));
        assert_eq!(MeasureId::new(0), Err(ValueError::NilIdentity));
    }

    #[test]
    fn measures_are_found_by_identity_not_by_grid_index() {
        let timeline = Timeline::new([four_four(BAR_2), four_four(BAR_1)]).unwrap();

        let found = timeline.measure(measure_id(BAR_1)).unwrap();

        assert_eq!(found.id(), measure_id(BAR_1));
        assert_eq!(timeline.measures()[1].id(), measure_id(BAR_1));
        assert!(timeline.measure(measure_id(0x1999)).is_none());
    }

    #[test]
    fn equal_local_offsets_in_two_measures_are_distinct_positions() {
        let first = MeasurePosition::new(measure_id(BAR_1), LocalOffset::ZERO);
        let second = MeasurePosition::new(measure_id(BAR_2), LocalOffset::ZERO);

        assert_ne!(first, second);
        assert_eq!(first.offset(), second.offset());
        assert_eq!(first.measure(), measure_id(BAR_1));
        assert_eq!(second.measure(), measure_id(BAR_2));
    }
}

mod checked_values {
    use super::*;

    #[test]
    fn equivalent_fractions_normalize_to_one_value() {
        assert_eq!(rational(2, 4), rational(1, 2));
        assert_eq!(rational(-6, 8), rational(-3, 4));
        assert_eq!(rational(0, 9), rational(0, 1));
        assert_eq!(rational(0, 9), Rational::ZERO);
        let half = rational(4, 8);
        assert_eq!((half.numerator(), half.denominator()), (1, 2));
        let negative = rational(-6, 8);
        assert_eq!((negative.numerator(), negative.denominator()), (-3, 4));
    }

    #[test]
    fn a_zero_denominator_is_rejected() {
        assert_eq!(Rational::new(1, 0), Err(ValueError::ZeroDenominator));
        assert_eq!(Rational::new(0, 0), Err(ValueError::ZeroDenominator));
    }

    #[test]
    fn ordinary_lengths_must_be_positive() {
        assert_eq!(
            OrdinaryLength::new(Rational::ZERO),
            Err(ValueError::NonPositiveLength(Rational::ZERO))
        );
        assert_eq!(
            OrdinaryLength::new(rational(-1, 4)),
            Err(ValueError::NonPositiveLength(rational(-1, 4)))
        );
        assert_eq!(quarters(3, 2).value(), rational(3, 2));
    }

    #[test]
    fn local_offsets_cannot_be_negative() {
        assert_eq!(
            LocalOffset::new(rational(-1, 2)),
            Err(ValueError::NegativeOffset(rational(-1, 2)))
        );
        assert_eq!(LocalOffset::new(Rational::ZERO), Ok(LocalOffset::ZERO));
        assert_eq!(offset(6, 4).value(), rational(3, 2));
        assert!(offset(1, 3) < offset(1, 2));
    }

    #[test]
    fn unrepresentable_arithmetic_is_reported_instead_of_wrapping() {
        assert_eq!(
            rational(7, 2).checked_add(rational(1, 1)),
            Some(rational(9, 2))
        );
        assert_eq!(rational(i64::MAX, 1).checked_add(rational(1, 1)), None);
        assert_eq!(rational(i64::MIN, 1).checked_add(rational(-1, 1)), None);
    }

    #[test]
    fn written_values_have_exact_lengths() {
        let cases = [
            (NoteValue::Whole, 0, rational(4, 1)),
            (NoteValue::Half, 1, rational(3, 1)),
            (NoteValue::Quarter, 0, rational(1, 1)),
            (NoteValue::Quarter, 1, rational(3, 2)),
            (NoteValue::Quarter, 2, rational(7, 4)),
            (NoteValue::Eighth, 0, rational(1, 2)),
            (NoteValue::Sixteenth, 0, rational(1, 4)),
            (NoteValue::ThirtySecond, 0, rational(1, 8)),
            (NoteValue::SixtyFourth, 0, rational(1, 16)),
            (NoteValue::HundredTwentyEighth, 4, rational(31, 512)),
        ];
        for (base, dots, expected) in cases {
            let value = WrittenValue::new(base, dots).unwrap();

            assert_eq!(value.base(), base);
            assert_eq!(value.dots(), dots);
            assert_eq!(
                value.length().value(),
                expected,
                "{base:?} with {dots} dots"
            );
        }
    }

    #[test]
    fn pitches_outside_the_midi_range_are_rejected() {
        let cases = [
            (Step::C, Alteration::Flat, -1),
            (Step::G, Alteration::Sharp, 9),
            (Step::C, Alteration::Natural, i8::MIN),
            (Step::B, Alteration::DoubleSharp, i8::MAX),
        ];
        for (step, alteration, octave) in cases {
            assert_eq!(
                SpelledPitch::new(step, alteration, octave),
                Err(ValueError::PitchOutOfRange {
                    step,
                    alteration,
                    octave
                })
            );
        }
    }

    #[test]
    fn more_than_four_dots_are_rejected() {
        assert_eq!(
            WrittenValue::new(NoteValue::Quarter, 5),
            Err(ValueError::TooManyDots(5))
        );
    }
}

mod invalid_structure {
    use super::*;

    #[test]
    fn duplicate_measure_ids_are_rejected() {
        let result = Timeline::new([four_four(BAR_1), four_four(BAR_2), four_four(BAR_1)]);

        assert_eq!(
            result,
            Err(StructureError::DuplicateMeasure(measure_id(BAR_1)))
        );
    }

    #[test]
    fn string_zero_cannot_be_constructed() {
        assert_eq!(StringNumber::new(0), Err(ValueError::ZeroStringNumber));
        assert_eq!(StringNumber::new(1).map(StringNumber::get), Ok(1));
    }

    #[test]
    fn a_timeline_needs_at_least_one_measure() {
        assert_eq!(
            Timeline::new(Vec::<Measure>::new()),
            Err(StructureError::EmptyTimeline)
        );
    }
}
