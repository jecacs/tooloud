//! Acceptance tests for M0.1, the minimal project and score model.
//!
//! Each module follows one row of the M0.1 acceptance checklist in
//! `docs/plan/core.md`. The tests use only the public API. Expected musical
//! values are literals, so a faulty pitch or time conversion cannot also
//! produce the value it is compared with.

use librecompose_project_core::{
    Alteration, Capo, DescribedContent, Diagnostic, Event, EventId, Fingering, Fret,
    InstrumentAssignment, LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteDescription,
    NoteId, NoteValue, OrdinaryLength, Part, PartId, Project, ProjectId, Rational, Score,
    SpelledPitch, Staff, StaffId, Step, StringNumber, StructureError, Timeline, Tuning, ValueError,
    Voice, VoiceNumber, VoiceSlot, WrittenValue,
};

// Explicit fixture identities. Each kind of identity has its own namespace.
const PROJECT: u128 = 0x7001;
const PICKUP: u128 = 0x1000;
const BAR_1: u128 = 0x1001;
const BAR_2: u128 = 0x1002;
const GUITAR: u128 = 0x2001;
const SECOND_GUITAR: u128 = 0x2002;
const GUITAR_STAFF: u128 = 0x3001;
const SECOND_STAFF: u128 = 0x3002;
const G1_EVENT: u128 = 0x4001;
const SECOND_EVENT: u128 = 0x4002;
const THIRD_EVENT: u128 = 0x4003;
/// The note labelled `g1` in the shared musical example.
const G1: u128 = 0x5001;
const SECOND_NOTE: u128 = 0x5002;
const THIRD_NOTE: u128 = 0x5003;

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

fn part_id(value: u128) -> PartId {
    PartId::new(value).unwrap()
}

fn staff_id(value: u128) -> StaffId {
    StaffId::new(value).unwrap()
}

fn event_id(value: u128) -> EventId {
    EventId::new(value).unwrap()
}

fn note_id(value: u128) -> NoteId {
    NoteId::new(value).unwrap()
}

fn voice_number(number: u8) -> VoiceNumber {
    VoiceNumber::new(number).unwrap()
}

fn string(number: u8) -> StringNumber {
    StringNumber::new(number).unwrap()
}

fn quarter_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

/// A position `numerator / denominator` quarter notes into a measure.
fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(measure_id(measure), offset(numerator, denominator))
}

fn e4() -> SpelledPitch {
    pitch(Step::E, Alteration::Natural, 4)
}

/// `g1`: an ordinary note sounding E4, played on open string 1.
fn g1_note() -> Note {
    Note::fretted(note_id(G1), e4(), Fingering::new(string(1), Fret::OPEN))
}

/// The quarter-note event that holds `g1`.
fn g1_event_at(position: MeasurePosition) -> Event {
    Event::new(event_id(G1_EVENT), position, quarter_note(), g1_note()).unwrap()
}

/// A second quarter note, sounding B3 on open string 2.
fn second_event_at(position: MeasurePosition) -> Event {
    let note = Note::fretted(
        note_id(SECOND_NOTE),
        pitch(Step::B, Alteration::Natural, 3),
        Fingering::new(string(2), Fret::OPEN),
    );
    Event::new(event_id(SECOND_EVENT), position, quarter_note(), note).unwrap()
}

/// One guitar part in standard tuning with one staff and voice 1.
fn guitar_score_with(capo: Capo, events: impl IntoIterator<Item = Event>) -> Score {
    let voice = Voice::new(voice_number(1), events).unwrap();
    let staff = Staff::new(staff_id(GUITAR_STAFF), [voice]).unwrap();
    let part = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(capo).unwrap(),
        [staff],
    )
    .unwrap();
    Score::new([part]).unwrap()
}

fn guitar_score(events: impl IntoIterator<Item = Event>) -> Score {
    guitar_score_with(Capo::NONE, events)
}

/// A note with an explicit sounding pitch, string and fret.
fn fretted(id: u128, sounding: SpelledPitch, string_number: u8, fret: u8) -> Note {
    Note::fretted(
        note_id(id),
        sounding,
        Fingering::new(string(string_number), Fret::new(fret)),
    )
}

fn quarter_event(id: u128, position: MeasurePosition, note: Note) -> Event {
    Event::new(event_id(id), position, quarter_note(), note).unwrap()
}

fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
    Voice::new(voice_number(number), events).unwrap()
}

fn staff(id: u128, voices: impl IntoIterator<Item = Voice>) -> Staff {
    Staff::new(staff_id(id), voices).unwrap()
}

fn guitar_part(id: u128, staves: impl IntoIterator<Item = Staff>) -> Part {
    Part::new(
        part_id(id),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        staves,
    )
    .unwrap()
}

/// Validates a candidate with the fixture project identity.
fn build(timeline: Timeline, score: Score) -> Result<Project, StructureError> {
    Project::new(project_id(), timeline, Some(score))
}

fn one_bar() -> Timeline {
    Timeline::new([four_four(BAR_1)]).unwrap()
}

/// The M0.1 fixture: one 4/4 bar holding `g1` as a quarter note at local zero.
fn g1_project() -> Project {
    let score = guitar_score([g1_event_at(at(BAR_1, 0, 1))]);
    Project::new(project_id(), one_bar(), Some(score)).unwrap()
}

fn guitar_voice() -> VoiceSlot {
    VoiceSlot::new(staff_id(GUITAR_STAFF), voice_number(1))
}

/// The expected facts about `g1`, written as literals rather than derived.
fn expected_g1() -> NoteDescription {
    NoteDescription {
        note: note_id(G1),
        event: event_id(G1_EVENT),
        part: part_id(GUITAR),
        voice: guitar_voice(),
        position: at(BAR_1, 0, 1),
        written_value: quarter_note(),
        length: quarters(1, 1),
        end: offset(1, 1),
        content: DescribedContent::Fretted {
            sounding: e4(),
            written: pitch(Step::E, Alteration::Natural, 5),
            midi: 64,
            fingering: Fingering::new(string(1), Fret::OPEN),
            capo: Capo::NONE,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            harmonic: None,
            vibrato: None,
            bend: None,
        },
        diagnostics: Vec::new(),
    }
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

    #[test]
    fn removing_the_score_keeps_measure_ids_and_lengths() {
        let with_score = g1_project();

        let audio_only =
            Project::new(with_score.id(), with_score.timeline().clone(), None).unwrap();

        assert!(audio_only.score().is_none());
        assert_eq!(audio_only.timeline(), with_score.timeline());
        let measure = audio_only.timeline().measure(measure_id(BAR_1)).unwrap();
        assert_eq!(measure.actual_length(), quarters(4, 1));
        assert!(audio_only.describe_note(note_id(G1)).is_none());
    }
}

mod voices {
    use super::*;

    #[test]
    fn a_new_voice_contains_no_events() {
        let project = Project::new(project_id(), one_bar(), Some(guitar_score([]))).unwrap();

        let voice = project.score().unwrap().voice(guitar_voice()).unwrap();

        assert_eq!(voice.number(), voice_number(1));
        assert!(voice.events().is_empty());
        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn adding_g1_creates_one_event_and_one_note_in_the_voice_slot() {
        let project = g1_project();

        let score = project.score().unwrap();
        let voice = score.voice(guitar_voice()).unwrap();

        assert_eq!(voice.events().len(), 1);
        let event = &voice.events()[0];
        assert_eq!(event.id(), event_id(G1_EVENT));
        assert_eq!(event.notes().len(), 1);
        assert_eq!(event.notes()[0].id(), note_id(G1));
        assert!(
            score
                .voice(VoiceSlot::new(staff_id(GUITAR_STAFF), voice_number(2)))
                .is_none()
        );
    }

    #[test]
    fn the_first_event_of_an_empty_voice_can_start_at_local_zero() {
        let empty = Project::new(project_id(), one_bar(), Some(guitar_score([]))).unwrap();

        let filled = Project::new(
            empty.id(),
            empty.timeline().clone(),
            Some(guitar_score([g1_event_at(at(BAR_1, 0, 1))])),
        )
        .unwrap();

        let g1 = filled.describe_note(note_id(G1)).unwrap();
        assert_eq!(g1.position.offset(), LocalOffset::ZERO);
        assert!(
            empty
                .score()
                .unwrap()
                .voice(guitar_voice())
                .unwrap()
                .events()
                .is_empty()
        );
    }

    #[test]
    fn the_next_event_in_the_voice_can_start_where_g1_ends() {
        let score = guitar_score([
            g1_event_at(at(BAR_1, 0, 1)),
            second_event_at(at(BAR_1, 1, 1)),
        ]);

        let project = build(one_bar(), score).unwrap();

        let second = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(second.position, at(BAR_1, 1, 1));
        assert_eq!(second.voice, guitar_voice());
    }

    #[test]
    fn a_rest_may_separate_two_events_of_a_voice() {
        let score = guitar_score([
            g1_event_at(at(BAR_1, 0, 1)),
            second_event_at(at(BAR_1, 2, 1)),
        ]);

        let project = build(one_bar(), score).unwrap();

        let second = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(second.position, at(BAR_1, 2, 1));
    }

    #[test]
    fn each_staff_has_its_own_voice_one() {
        let first_staff = staff(GUITAR_STAFF, [voice(1, [g1_event_at(at(BAR_1, 0, 1))])]);
        let second_staff = staff(SECOND_STAFF, [voice(1, [second_event_at(at(BAR_1, 0, 1))])]);
        let score = Score::new([
            guitar_part(GUITAR, [first_staff]),
            guitar_part(SECOND_GUITAR, [second_staff]),
        ])
        .unwrap();

        let project = build(one_bar(), score).unwrap();

        let score = project.score().unwrap();
        let first = score.voice(guitar_voice()).unwrap();
        let second = score
            .voice(VoiceSlot::new(staff_id(SECOND_STAFF), voice_number(1)))
            .unwrap();
        assert_eq!(first.events()[0].id(), event_id(G1_EVENT));
        assert_eq!(second.events()[0].id(), event_id(SECOND_EVENT));
        let second_note = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(second_note.part, part_id(SECOND_GUITAR));
        assert_eq!(
            second_note.voice,
            VoiceSlot::new(staff_id(SECOND_STAFF), voice_number(1))
        );
    }

    #[test]
    fn different_voices_may_start_events_together() {
        let voices = [
            voice(1, [g1_event_at(at(BAR_1, 0, 1))]),
            voice(2, [second_event_at(at(BAR_1, 0, 1))]),
        ];
        let score = Score::new([guitar_part(GUITAR, [staff(GUITAR_STAFF, voices)])]).unwrap();

        let project = build(one_bar(), score).unwrap();

        let second = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(
            second.voice,
            VoiceSlot::new(staff_id(GUITAR_STAFF), voice_number(2))
        );
        assert_eq!(second.position, at(BAR_1, 0, 1));
    }
}

mod one_note {
    use super::*;

    #[test]
    fn g1_sounds_e4_is_written_e5_and_plays_midi_64() {
        let project = g1_project();

        assert_eq!(project.describe_note(note_id(G1)), Some(expected_g1()));
        assert!(project.diagnostics().is_empty());
        let part = &project.score().unwrap().parts()[0];
        assert_eq!(part.id(), part_id(GUITAR));
        let fretted = part.instrument().fretted().unwrap();
        assert_eq!(fretted.tuning(), &Tuning::standard_guitar());
        assert_eq!(fretted.capo(), Capo::NONE);
    }

    #[test]
    fn an_enharmonic_written_spelling_override_is_kept() {
        // Open string 2 is B3, so fret 2 stops C♯4 (MIDI 61).
        let c_sharp = pitch(Step::C, Alteration::Sharp, 4);
        let plain = fretted(G1, c_sharp, 2, 2);
        let respelled = plain
            .clone()
            .with_written_override(pitch(Step::D, Alteration::Flat, 5))
            .unwrap();

        let derived = build(
            one_bar(),
            guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), plain)]),
        )
        .unwrap();
        let overridden = build(
            one_bar(),
            guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), respelled)]),
        )
        .unwrap();

        let derived = derived.describe_note(note_id(G1)).unwrap();
        let overridden = overridden.describe_note(note_id(G1)).unwrap();
        assert_eq!(
            derived.written(),
            Some(pitch(Step::C, Alteration::Sharp, 5))
        );
        assert_eq!(
            overridden.written(),
            Some(pitch(Step::D, Alteration::Flat, 5))
        );
        assert_eq!(
            (overridden.sounding(), overridden.midi()),
            (Some(c_sharp), Some(61))
        );
        assert!(overridden.diagnostics.is_empty());
    }

    #[test]
    fn an_unknown_note_has_no_description() {
        assert!(g1_project().describe_note(note_id(0x5999)).is_none());
    }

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
    fn two_measures_hold_distinct_events_at_local_zero() {
        let timeline = Timeline::new([four_four(BAR_1), four_four(BAR_2)]).unwrap();
        let score = guitar_score([
            g1_event_at(at(BAR_1, 0, 1)),
            second_event_at(at(BAR_2, 0, 1)),
        ]);

        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        let first = project.describe_note(note_id(G1)).unwrap();
        let second = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(first.position, at(BAR_1, 0, 1));
        assert_eq!(second.position, at(BAR_2, 0, 1));
        assert_ne!(first.position, second.position);
        assert_eq!(first.position.offset(), second.position.offset());
        assert_eq!(first.voice, second.voice);
    }

    #[test]
    fn a_preceding_measure_keeps_note_event_voice_slot_and_offset() {
        let without_pickup = g1_project();
        let pickup = Measure::new(measure_id(PICKUP), quarters(1, 1));
        let timeline = Timeline::new([pickup, four_four(BAR_1)]).unwrap();
        let score = guitar_score([g1_event_at(at(BAR_1, 0, 1))]);

        let with_pickup = Project::new(project_id(), timeline, Some(score)).unwrap();

        assert_eq!(with_pickup.timeline().measures()[1].id(), measure_id(BAR_1));
        assert_eq!(
            with_pickup.describe_note(note_id(G1)),
            without_pickup.describe_note(note_id(G1))
        );
        assert_eq!(with_pickup.describe_note(note_id(G1)), Some(expected_g1()));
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
    fn an_event_whose_end_is_unrepresentable_is_rejected() {
        let onset = MeasurePosition::new(
            measure_id(BAR_1),
            LocalOffset::new(rational(i64::MAX, 1)).unwrap(),
        );

        let result = Event::new(event_id(G1_EVENT), onset, quarter_note(), g1_note());

        assert_eq!(result, Err(ValueError::ArithmeticOverflow));
    }

    #[test]
    fn more_than_four_dots_are_rejected() {
        assert_eq!(
            WrittenValue::new(NoteValue::Quarter, 5),
            Err(ValueError::TooManyDots(5))
        );
        assert_eq!(
            ValueError::TooManyDots(5).to_string(),
            "a written value supports at most 4 dots, got 5"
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
    fn an_event_in_a_missing_measure_is_rejected() {
        let score = guitar_score([g1_event_at(at(BAR_2, 0, 1))]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::MissingMeasure {
                event: event_id(G1_EVENT),
                measure: measure_id(BAR_2),
            })
        );
    }

    #[test]
    fn duplicate_part_ids_are_rejected() {
        let score = Score::new([
            guitar_part(GUITAR, [staff(GUITAR_STAFF, [])]),
            guitar_part(GUITAR, [staff(SECOND_STAFF, [])]),
        ])
        .unwrap();

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::DuplicatePart(part_id(GUITAR)))
        );
    }

    #[test]
    fn duplicate_staff_ids_are_rejected_across_parts() {
        let score = Score::new([
            guitar_part(GUITAR, [staff(GUITAR_STAFF, [])]),
            guitar_part(SECOND_GUITAR, [staff(GUITAR_STAFF, [])]),
        ])
        .unwrap();

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::DuplicateStaff(staff_id(GUITAR_STAFF)))
        );
    }

    #[test]
    fn duplicate_voice_numbers_in_one_staff_are_rejected() {
        let staves = [staff(GUITAR_STAFF, [voice(1, []), voice(1, [])])];
        let score = Score::new([guitar_part(GUITAR, staves)]).unwrap();

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::DuplicateVoice(guitar_voice()))
        );
    }

    #[test]
    fn duplicate_event_ids_are_rejected_across_voices() {
        let reused = quarter_event(
            G1_EVENT,
            at(BAR_1, 0, 1),
            fretted(SECOND_NOTE, pitch(Step::B, Alteration::Natural, 3), 2, 0),
        );
        let voices = [voice(1, [g1_event_at(at(BAR_1, 0, 1))]), voice(2, [reused])];
        let score = Score::new([guitar_part(GUITAR, [staff(GUITAR_STAFF, voices)])]).unwrap();

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::DuplicateEvent(event_id(G1_EVENT)))
        );
    }

    #[test]
    fn duplicate_note_ids_are_rejected_across_events() {
        let reused = quarter_event(SECOND_EVENT, at(BAR_1, 1, 1), fretted(G1, e4(), 1, 0));
        let score = guitar_score([g1_event_at(at(BAR_1, 0, 1)), reused]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::DuplicateNote(note_id(G1)))
        );
    }

    #[test]
    fn identities_of_different_kinds_may_share_a_value() {
        const SHARED: u128 = 7;
        let event = quarter_event(SHARED, at(SHARED, 0, 1), fretted(SHARED, e4(), 1, 0));
        let score =
            Score::new([guitar_part(SHARED, [staff(SHARED, [voice(1, [event])])])]).unwrap();
        let timeline = Timeline::new([four_four(SHARED)]).unwrap();

        let project = Project::new(ProjectId::new(SHARED).unwrap(), timeline, Some(score));

        assert!(project.unwrap().describe_note(note_id(SHARED)).is_some());
    }

    #[test]
    fn a_string_beyond_the_instrument_is_rejected() {
        let note = fretted(G1, e4(), 7, 0);
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::StringNotOnInstrument {
                note: note_id(G1),
                string: string(7),
                string_count: 6,
            })
        );
    }

    #[test]
    fn overlapping_events_in_one_voice_are_rejected() {
        let score = guitar_score([
            g1_event_at(at(BAR_1, 0, 1)),
            second_event_at(at(BAR_1, 1, 2)),
        ]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::EventOutOfSequence {
                voice: guitar_voice(),
                previous: event_id(G1_EVENT),
                event: event_id(SECOND_EVENT),
            })
        );
    }

    #[test]
    fn a_third_event_listed_out_of_order_is_rejected() {
        let third = quarter_event(
            THIRD_EVENT,
            at(BAR_1, 1, 1),
            fretted(THIRD_NOTE, pitch(Step::G, Alteration::Natural, 3), 3, 0),
        );
        let score = guitar_score([
            g1_event_at(at(BAR_1, 0, 1)),
            second_event_at(at(BAR_1, 2, 1)),
            third,
        ]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::EventOutOfSequence {
                voice: guitar_voice(),
                previous: event_id(SECOND_EVENT),
                event: event_id(THIRD_EVENT),
            })
        );
    }

    #[test]
    fn events_listed_against_the_measure_order_are_rejected() {
        let timeline = Timeline::new([four_four(BAR_1), four_four(BAR_2)]).unwrap();
        let score = guitar_score([
            second_event_at(at(BAR_2, 0, 1)),
            g1_event_at(at(BAR_1, 3, 1)),
        ]);

        assert_eq!(
            build(timeline, score),
            Err(StructureError::EventOutOfSequence {
                voice: guitar_voice(),
                previous: event_id(SECOND_EVENT),
                event: event_id(G1_EVENT),
            })
        );
    }

    #[test]
    fn a_written_pitch_beyond_the_midi_range_is_rejected() {
        // G9 is MIDI 127, the highest representable pitch, and fret 63 on
        // string 1 stops it. Guitar notation would need G10.
        let note = fretted(G1, pitch(Step::G, Alteration::Natural, 9), 1, 63);
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::UnrepresentableWrittenPitch { note: note_id(G1) })
        );
    }

    #[test]
    fn a_written_override_must_name_the_derived_pitch() {
        // Sounding C♯4 is written C♯5 (MIDI 73). D5 is MIDI 74.
        let note = fretted(G1, pitch(Step::C, Alteration::Sharp, 4), 2, 2)
            .with_written_override(pitch(Step::D, Alteration::Natural, 5))
            .unwrap();
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::WrittenOverrideMismatch {
                note: note_id(G1),
                written: pitch(Step::D, Alteration::Natural, 5),
            })
        );
    }

    #[test]
    fn voice_number_zero_cannot_be_constructed() {
        assert_eq!(VoiceNumber::new(0), Err(ValueError::ZeroVoiceNumber));
        assert_eq!(VoiceNumber::new(1).map(VoiceNumber::get), Ok(1));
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

mod boundaries {
    use super::*;

    #[test]
    fn a_quarter_at_three_ends_exactly_at_the_end_of_four_four() {
        let score = guitar_score([g1_event_at(at(BAR_1, 3, 1))]);

        let project = Project::new(project_id(), one_bar(), Some(score)).unwrap();

        let g1 = project.describe_note(note_id(G1)).unwrap();
        assert_eq!(g1.position.offset(), offset(3, 1));
        assert_eq!(g1.end, offset(4, 1));
    }

    #[test]
    fn a_dotted_eighth_at_thirteen_quarters_ends_on_the_bar_line() {
        let dotted_eighth = WrittenValue::new(NoteValue::Eighth, 1).unwrap();

        let event = Event::new(
            event_id(G1_EVENT),
            at(BAR_1, 13, 4),
            dotted_eighth,
            g1_note(),
        )
        .unwrap();

        assert_eq!(event.written_value().base(), NoteValue::Eighth);
        assert_eq!(event.written_value().dots(), 1);
        assert_eq!(event.written_value().length(), quarters(3, 4));
        assert_eq!(event.length(), quarters(3, 4));
        assert_eq!(event.end(), offset(4, 1));
        let project = build(one_bar(), guitar_score([event])).unwrap();
        let g1 = project.describe_note(note_id(G1)).unwrap();
        assert_eq!(g1.position, at(BAR_1, 13, 4));
        assert_eq!(g1.written_value.base(), NoteValue::Eighth);
        assert_eq!(g1.written_value.dots(), 1);
        assert_eq!(g1.length, quarters(3, 4));
        assert_eq!(g1.end, offset(4, 1));
    }

    #[test]
    fn a_quarter_fills_a_one_beat_pickup() {
        let pickup = Measure::new(measure_id(PICKUP), quarters(1, 1));
        let timeline = Timeline::new([pickup, four_four(BAR_1)]).unwrap();
        let score = guitar_score([g1_event_at(at(PICKUP, 0, 1))]);

        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        assert_eq!(
            project.describe_note(note_id(G1)).unwrap().end,
            offset(1, 1)
        );
    }

    #[test]
    fn a_quarter_at_seven_halves_overflows_four_four() {
        let score = guitar_score([g1_event_at(at(BAR_1, 7, 2))]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::MeasureOverflow {
                event: event_id(G1_EVENT),
                position: at(BAR_1, 7, 2),
                end: offset(9, 2),
                measure_length: quarters(4, 1),
            })
        );
    }

    #[test]
    fn a_quarter_starting_on_the_bar_line_overflows() {
        let score = guitar_score([g1_event_at(at(BAR_1, 4, 1))]);

        assert_eq!(
            build(one_bar(), score),
            Err(StructureError::MeasureOverflow {
                event: event_id(G1_EVENT),
                position: at(BAR_1, 4, 1),
                end: offset(5, 1),
                measure_length: quarters(4, 1),
            })
        );
    }

    #[test]
    fn an_overflow_error_names_the_onset_end_and_measure_length() {
        let error = build(one_bar(), guitar_score([g1_event_at(at(BAR_1, 7, 2))])).unwrap_err();

        let message = error.to_string();

        assert!(message.contains("starts at 7/2"), "{message}");
        assert!(message.contains("ends at 9/2"), "{message}");
        assert!(message.contains("4 quarter notes"), "{message}");
    }

    #[test]
    fn a_half_note_overflows_a_one_beat_pickup() {
        let pickup = Measure::new(measure_id(PICKUP), quarters(1, 1));
        let timeline = Timeline::new([pickup, four_four(BAR_1)]).unwrap();
        let half = WrittenValue::new(NoteValue::Half, 0).unwrap();
        let event = Event::new(event_id(G1_EVENT), at(PICKUP, 0, 1), half, g1_note()).unwrap();

        assert_eq!(
            build(timeline, guitar_score([event])),
            Err(StructureError::MeasureOverflow {
                event: event_id(G1_EVENT),
                position: at(PICKUP, 0, 1),
                end: offset(2, 1),
                measure_length: quarters(1, 1),
            })
        );
    }
}

mod playability {
    use super::*;

    #[test]
    fn a_conflicting_fingering_is_kept_with_a_diagnostic() {
        // Open string 2 stops B3 (MIDI 59), not the stored E4.
        let note = fretted(G1, e4(), 2, 0);
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        let project = build(one_bar(), score).unwrap();

        let conflict = Diagnostic::FingeringConflict { note: note_id(G1) };
        assert_eq!(project.diagnostics(), [conflict]);
        let g1 = project.describe_note(note_id(G1)).unwrap();
        assert_eq!(g1.sounding(), Some(e4()));
        assert_eq!(g1.written(), Some(pitch(Step::E, Alteration::Natural, 5)));
        assert_eq!(g1.midi(), Some(64));
        assert_eq!(g1.fingering(), Some(Fingering::new(string(2), Fret::OPEN)));
        assert_eq!(g1.diagnostics, [conflict]);
    }

    #[test]
    fn another_stop_of_the_same_pitch_is_playable() {
        // String 2 fret 5 also stops E4.
        let note = fretted(G1, e4(), 2, 5);
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        let project = build(one_bar(), score).unwrap();

        assert!(project.diagnostics().is_empty());
        let g1 = project.describe_note(note_id(G1)).unwrap();
        assert_eq!(
            g1.fingering(),
            Some(Fingering::new(string(2), Fret::new(5)))
        );
    }

    #[test]
    fn diagnostics_follow_the_order_of_the_score() {
        // Each part holds one note whose string and fret stop another pitch.
        // The part with the higher note identity comes first, so score order
        // differs from identity order.
        let first = quarter_event(
            SECOND_EVENT,
            at(BAR_1, 0, 1),
            fretted(SECOND_NOTE, pitch(Step::B, Alteration::Natural, 3), 1, 0),
        );
        let second = quarter_event(G1_EVENT, at(BAR_1, 0, 1), fretted(G1, e4(), 2, 0));
        let score = Score::new([
            guitar_part(SECOND_GUITAR, [staff(SECOND_STAFF, [voice(1, [first])])]),
            guitar_part(GUITAR, [staff(GUITAR_STAFF, [voice(1, [second])])]),
        ])
        .unwrap();

        let project = build(one_bar(), score).unwrap();

        assert_eq!(
            project.diagnostics(),
            [
                Diagnostic::FingeringConflict {
                    note: note_id(SECOND_NOTE)
                },
                Diagnostic::FingeringConflict { note: note_id(G1) },
            ]
        );
    }

    #[test]
    fn capo_and_relative_fret_add_up() {
        // Capo 2 plus relative fret 1 on string 1 stops G4, three semitones
        // above the open E4. Taking the larger of capo and fret would stop F♯4.
        let g4 = pitch(Step::G, Alteration::Natural, 4);
        let capo = Capo::at_fret(2);
        let note = fretted(G1, g4, 1, 1);
        let score = guitar_score_with(capo, [quarter_event(G1_EVENT, at(BAR_1, 0, 1), note)]);

        let project = build(one_bar(), score).unwrap();

        let g1 = project.describe_note(note_id(G1)).unwrap();
        assert_eq!(g1.sounding(), Some(g4));
        assert_eq!(g1.written(), Some(pitch(Step::G, Alteration::Natural, 5)));
        assert_eq!(g1.midi(), Some(67));
        assert_eq!(g1.capo(), Some(capo));
        assert_eq!(
            g1.fingering(),
            Some(Fingering::new(string(1), Fret::new(1)))
        );
        assert!(g1.diagnostics.is_empty());
        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn the_capo_raises_the_stopped_pitch() {
        // With a capo at fret 2, open string 1 stops F♯4 rather than E4.
        let capo = Capo::at_fret(2);
        let f_sharp = fretted(G1, pitch(Step::F, Alteration::Sharp, 4), 1, 0);
        let playable = guitar_score_with(capo, [quarter_event(G1_EVENT, at(BAR_1, 0, 1), f_sharp)]);
        let conflicting = guitar_score_with(capo, [g1_event_at(at(BAR_1, 0, 1))]);

        let playable = build(one_bar(), playable).unwrap();
        let conflicting = build(one_bar(), conflicting).unwrap();

        assert!(playable.diagnostics().is_empty());
        assert_eq!(
            playable.describe_note(note_id(G1)).unwrap().capo(),
            Some(capo)
        );
        assert_eq!(
            conflicting.diagnostics(),
            [Diagnostic::FingeringConflict { note: note_id(G1) }]
        );
    }
}

mod snapshot_isolation {
    use super::*;

    #[test]
    fn a_valid_replacement_leaves_the_held_snapshot_unchanged() {
        let held = g1_project();
        // Move g1 to fret 2: sounding F♯4, written F♯5, MIDI 66.
        let f_sharp = fretted(G1, pitch(Step::F, Alteration::Sharp, 4), 1, 2);
        let score = guitar_score([quarter_event(G1_EVENT, at(BAR_1, 0, 1), f_sharp)]);

        let replacement = Project::new(held.id(), held.timeline().clone(), Some(score)).unwrap();

        assert_eq!(held.describe_note(note_id(G1)), Some(expected_g1()));
        let changed = replacement.describe_note(note_id(G1)).unwrap();
        assert_eq!(
            changed.sounding(),
            Some(pitch(Step::F, Alteration::Sharp, 4))
        );
        assert_eq!(
            changed.written(),
            Some(pitch(Step::F, Alteration::Sharp, 5))
        );
        assert_eq!(changed.midi(), Some(66));
        assert_eq!(
            changed.fingering(),
            Some(Fingering::new(string(1), Fret::new(2)))
        );
        // The unchanged timeline is shared, not copied.
        assert!(std::ptr::eq(
            held.timeline().measures(),
            replacement.timeline().measures()
        ));
    }

    #[test]
    fn a_failing_candidate_leaves_the_held_snapshot_unchanged() {
        let held = g1_project();
        let score = guitar_score([g1_event_at(at(BAR_1, 7, 2))]);

        let candidate = Project::new(held.id(), held.timeline().clone(), Some(score));

        assert!(matches!(
            candidate,
            Err(StructureError::MeasureOverflow { .. })
        ));
        assert_eq!(held.describe_note(note_id(G1)), Some(expected_g1()));
        assert!(held.diagnostics().is_empty());
    }

    #[test]
    fn a_held_snapshot_can_be_read_on_another_thread() {
        fn assert_shareable<T: Send + Sync>() {}
        assert_shareable::<Project>();
        let held = g1_project();

        std::thread::scope(|scope| {
            let reader = scope.spawn(|| held.describe_note(note_id(G1)));
            let candidate =
                Project::new(held.id(), held.timeline().clone(), Some(guitar_score([])));

            assert!(candidate.is_ok());
            assert_eq!(reader.join().unwrap(), Some(expected_g1()));
        });
    }
}
