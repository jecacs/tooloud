//! Acceptance tests for M0.1, the minimal project and score model.
//!
//! Each module follows one row of the M0.1 acceptance checklist in
//! `docs/plan/core.md`. The tests use only the public API. Expected musical
//! values are literals, so a faulty pitch or time conversion cannot also
//! produce the value it is compared with.

use librecompose_project_core::{
    Measure, MeasureId, OrdinaryLength, Project, ProjectId, Rational, StructureError, Timeline,
    ValueError,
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
    fn a_timeline_needs_at_least_one_measure() {
        assert_eq!(
            Timeline::new(Vec::<Measure>::new()),
            Err(StructureError::EmptyTimeline)
        );
    }
}
