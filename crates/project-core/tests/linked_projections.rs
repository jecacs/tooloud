//! Acceptance tests for M0.2, linked notation and tablature projections.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, capo or fret calculation cannot also produce the value
//! it is compared with. Case letters refer to the M0.2 assignment.

use librecompose_project_core::{
    Alteration, AttackSound, Capo, Diagnostic, EditError, Event, EventId, Fingering, Fret,
    FrettedInstrument, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId,
    MeasurePosition, NotationNote, NotationPitch, Note, NoteId, NoteReplacement, NoteSource,
    NoteValue, OrdinaryLength, Part, PartId, PotentialAttack, Project, ProjectId, Rational, Score,
    SpelledPitch, Staff, StaffId, Step, StringCount, StringNumber, TabNote, Timeline, Tuning,
    ValueError, Voice, VoiceNumber, VoiceSlot, WrittenPitchEdit, WrittenValue,
};
use std::cell::Cell;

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
    let note = Note::fretted(note_id(0x5000 + id), sounding, stop);
    Event::new(event_id(0x4000 + id), position, quarter_note(), note).unwrap()
}

/// A one-bar project whose guitar holds one quarter note at local zero.
fn one_note_project(
    instrument: InstrumentAssignment,
    sounding: SpelledPitch,
    stop: Fingering,
) -> Project {
    project_with_note(
        instrument,
        Note::fretted(NoteId::new(G1).unwrap(), sounding, stop),
    )
}

/// A one-bar project whose guitar holds `note` as a quarter at local zero.
fn project_with_note(instrument: InstrumentAssignment, note: Note) -> Project {
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let event = Event::new(
        EventId::new(G1_EVENT).unwrap(),
        at(BAR_1, 0, 1),
        quarter,
        note,
    )
    .unwrap();
    project_with_event(instrument, event)
}

/// A one-bar 4/4 project whose guitar holds `event` in voice 1.
fn project_with_event(instrument: InstrumentAssignment, event: Event) -> Project {
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let staff = Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), [voice]).unwrap();
    let part = Part::new(PartId::new(GUITAR).unwrap(), instrument, [staff]).unwrap();
    let timeline =
        Timeline::new([Measure::new(MeasureId::new(BAR_1).unwrap(), quarters(4, 1))]).unwrap();
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

mod instrument {
    use super::*;

    /// `count` open low E strings that declare their length and add each
    /// string read to `reads`.
    fn counted(reads: &Cell<usize>, count: usize) -> impl Iterator<Item = SpelledPitch> {
        std::iter::repeat_n(natural(Step::E, 2), count).inspect(move |_| reads.set(reads.get() + 1))
    }

    #[test]
    fn a_standard_guitar_has_twenty_two_frets() {
        let guitar = standard_guitar(0);
        let fretted = guitar.fretted().unwrap();

        assert_eq!(fretted.highest_fret(), Fret::new(22));
        assert_eq!(fretted.capo(), Capo::NONE);
        assert_eq!(fretted.tuning(), &Tuning::standard_guitar());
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
        let standard = Tuning::standard_guitar();
        assert_eq!(drop_d.open_strings()[..5], standard.open_strings()[..5]);
        assert_eq!(standard.open_strings()[5], natural(Step::E, 2));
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
            Err(ValueError::TooManyStrings(StringCount::Exactly(256)))
        );
        assert!(Tuning::new(std::iter::repeat_n(low_e, 255)).is_ok());
    }

    #[test]
    fn a_declared_excess_is_rejected_before_any_string_is_read() {
        // Collecting usize::MAX strings would ask for more memory than exists,
        // and 256 is the first count past the limit.
        let reads = Cell::new(0);
        let endless =
            std::iter::repeat(natural(Step::E, 2)).inspect(|_| reads.set(reads.get() + 1));

        for count in [256, 1_000, usize::MAX] {
            assert_eq!(
                Tuning::new(counted(&reads, count)),
                Err(ValueError::TooManyStrings(StringCount::Exactly(count)))
            );
        }
        assert_eq!(
            Tuning::new(endless),
            Err(ValueError::TooManyStrings(StringCount::AtLeast(usize::MAX)))
        );
        assert_eq!(reads.get(), 0);
    }

    #[test]
    fn an_unknown_length_is_read_only_up_to_the_first_excess_string() {
        // A filter hides the length, so the tuning must read to find it.
        let reads = Cell::new(0);
        let unknown = counted(&reads, 300).filter(|_| true);

        assert_eq!(
            Tuning::new(unknown),
            Err(ValueError::TooManyStrings(StringCount::AtLeast(256)))
        );
        assert_eq!(reads.get(), 256);
    }

    #[test]
    fn a_length_that_becomes_known_while_reading_is_reported_exactly() {
        // A filter hides the length, but after 256 strings nothing is left.
        let hidden = std::iter::repeat_n(natural(Step::E, 2), 256).filter(|_| true);
        // 100 hidden strings, then 200 declared ones: 300 in all.
        let mixed = std::iter::repeat_n(natural(Step::E, 2), 100)
            .filter(|_| true)
            .chain(std::iter::repeat_n(natural(Step::E, 2), 200));

        assert_eq!(
            Tuning::new(hidden),
            Err(ValueError::TooManyStrings(StringCount::Exactly(256)))
        );
        assert_eq!(
            Tuning::new(mixed),
            Err(ValueError::TooManyStrings(StringCount::Exactly(300)))
        );
    }

    #[test]
    fn a_count_past_usize_max_is_only_a_lower_bound() {
        // 255 strings, then usize::MAX more: more than a usize can count.
        let parts = [
            std::iter::repeat_n(natural(Step::E, 2), 255),
            std::iter::repeat_n(natural(Step::E, 2), usize::MAX),
        ];

        assert_eq!(
            Tuning::new(parts.into_iter().flatten()),
            Err(ValueError::TooManyStrings(StringCount::AtLeast(usize::MAX)))
        );
    }

    #[test]
    fn an_unknown_length_within_the_limit_is_read_completely() {
        let unknown = std::iter::repeat_n(natural(Step::E, 2), 255).filter(|_| true);
        let nothing = std::iter::repeat_n(natural(Step::E, 2), 0).filter(|_| true);

        assert_eq!(Tuning::new(unknown).unwrap().open_strings().len(), 255);
        assert_eq!(Tuning::new(nothing), Err(ValueError::EmptyTuning));
    }

    #[test]
    fn a_tuning_error_says_whether_its_count_is_exact() {
        assert_eq!(
            ValueError::TooManyStrings(StringCount::Exactly(256)).to_string(),
            "a tuning holds at most 255 strings, got exactly 256"
        );
        assert_eq!(
            ValueError::TooManyStrings(StringCount::AtLeast(256)).to_string(),
            "a tuning holds at most 255 strings, got at least 256"
        );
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
        assert_eq!(
            at_the_last_fret.unwrap().fretted().unwrap().capo(),
            Capo::at_fret(22)
        );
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
        assert_eq!(g1.fingering(), Some(fingering(1, 21)));
        assert_eq!(g1.midi(), Some(87));
    }

    #[test]
    fn capo_two_and_relative_fret_twenty_reach_the_highest_fret() {
        // Physical fret 22 on string 1 stops E4 + 22 semitones, D6 (MIDI 86).
        let project = one_note_project(standard_guitar(2), natural(Step::D, 6), fingering(1, 20));

        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn a_neck_lists_every_stop_of_a_pitch_from_string_one() {
        let stops = |highest_fret, capo, midi| {
            FrettedInstrument::guitar(
                Tuning::standard_guitar(),
                Fret::new(highest_fret),
                Capo::at_fret(capo),
            )
            .unwrap()
            .fingerings_for(midi)
            .iter()
            .map(|stop| (stop.string().get(), stop.fret().get()))
            .collect::<Vec<_>>()
        };

        // Sounding D4.
        assert_eq!(
            stops(22, 0, 62),
            [(2, 3), (3, 7), (4, 12), (5, 17), (6, 22)]
        );
        assert_eq!(stops(21, 0, 62), [(2, 3), (3, 7), (4, 12), (5, 17)]);
        // Frets count from the capo, and the neck ends where it did.
        assert_eq!(
            stops(22, 2, 62),
            [(2, 1), (3, 5), (4, 10), (5, 15), (6, 20)]
        );
        // The highest pitch of the neck, and the first ones past both ends.
        assert_eq!(stops(22, 0, 86), [(1, 22)]);
        assert_eq!(stops(22, 0, 87), []);
        assert_eq!(stops(22, 0, 39), []);
    }

    #[test]
    fn a_stop_past_the_fretboard_reports_its_range_before_its_pitch() {
        // E4 stored at string 1 fret 23 on a 22-fret guitar: the stop lies past
        // the fretboard and would sound E♭6 rather than E4.
        let project = one_note_project(standard_guitar(0), natural(Step::E, 4), fingering(1, 23));

        assert_eq!(
            project.diagnostics(),
            [
                Diagnostic::FretOutOfRange { note: note_id(G1) },
                Diagnostic::FingeringConflict { note: note_id(G1) },
            ]
        );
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
                pitch: NotationPitch::Pitched(natural(Step::E, 5)),
                diagnostics: Vec::new(),
            }
        );
        assert_eq!(
            g1.tablature(),
            Some(TabNote {
                source: g1_source(),
                fingering: fingering(1, 0),
                capo: Capo::NONE,
                diagnostics: Vec::new(),
            })
        );
        assert_eq!(
            g1.attack(),
            PotentialAttack {
                source: g1_source(),
                sound: AttackSound::Pitched { midi: 64 },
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
        let tab = g1.tablature().unwrap();
        assert_eq!(notation.source, g1_source());
        assert_eq!(tab.source, g1_source());
        assert_eq!(notation.written(), Some(natural(Step::E, 5)));
        assert_eq!(notation.diagnostics, [conflict]);
        assert_eq!(tab.fingering, fingering(2, 0));
        assert_eq!(tab.diagnostics, [conflict]);
        assert_eq!(g1.attack().midi(), Some(64));
        assert_eq!(g1.sounding(), Some(natural(Step::E, 4)));
        assert_eq!(project.diagnostics(), [conflict]);
    }

    #[test]
    fn fretboard_diagnostics_reach_both_views() {
        // String 1 fret 23 lies past a 22-fret neck and does not stop E4.
        let project = one_note_project(standard_guitar(0), natural(Step::E, 4), fingering(1, 23));

        let note = project.describe_notes().next().unwrap();

        let expected = [
            Diagnostic::FretOutOfRange { note: note_id(G1) },
            Diagnostic::FingeringConflict { note: note_id(G1) },
        ];
        assert_eq!(note.notation().diagnostics, expected);
        assert_eq!(note.tablature().unwrap().diagnostics, expected);
    }

    #[test]
    fn projections_and_proposals_keep_a_dotted_eighth_off_the_beat() {
        // A dotted eighth at local 1/2 lasts 3/4 and ends at 5/4.
        let dotted_eighth = WrittenValue::new(NoteValue::Eighth, 1).unwrap();
        let g1 = Note::fretted(note_id(G1), natural(Step::E, 4), fingering(1, 0));
        let event = Event::new(event_id(G1_EVENT), at(BAR_1, 1, 2), dotted_eighth, g1).unwrap();
        let project = project_with_event(standard_guitar(0), event);
        let expected = NoteSource {
            position: at(BAR_1, 1, 2),
            written_value: dotted_eighth,
            length: quarters(3, 4),
            end: offset(5, 4),
            ..g1_source()
        };

        let described = project.describe_note(note_id(G1)).unwrap();
        let by_fret = project
            .propose_fret_edit(note_id(G1), fingering(1, 2), g_major())
            .unwrap();
        let by_pitch = replacement(
            project
                .propose_written_pitch(note_id(G1), sharp(Step::F, 5))
                .unwrap(),
        );

        assert_eq!(described.notation().source, expected);
        assert_eq!(described.tablature().unwrap().source, expected);
        assert_eq!(described.attack().source, expected);
        assert_eq!(by_fret.preview().source(), expected);
        assert_eq!(by_pitch.preview().source(), expected);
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
            )
            .unwrap(),
            Voice::new(
                VoiceNumber::new(2).unwrap(),
                [quarter_event(
                    3,
                    at(BAR_1, 0, 1),
                    natural(Step::E, 2),
                    fingering(6, 0),
                )],
            )
            .unwrap(),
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
        )
        .unwrap();
        let drop_d_capo_2 =
            InstrumentAssignment::guitar(drop_d_tuning(), Fret::new(22), Capo::at_fret(2)).unwrap();
        let score = Score::new([
            Part::new(
                PartId::new(GUITAR).unwrap(),
                standard_guitar(0),
                [Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), standard_voices).unwrap()],
            )
            .unwrap(),
            Part::new(
                PartId::new(DROP_D_GUITAR).unwrap(),
                drop_d_capo_2,
                [Staff::new(StaffId::new(DROP_D_STAFF).unwrap(), [drop_d_voice]).unwrap()],
            )
            .unwrap(),
        ])
        .unwrap();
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
                let tab = note.tablature().unwrap();
                (tab.source.part, tab.fingering, tab.capo)
            })
            .collect();
        let written: Vec<_> = project
            .describe_notes()
            .map(|note| note.notation().written().unwrap())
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

        let midi: Vec<_> = attacks
            .iter()
            .map(|attack| attack.midi().unwrap())
            .collect();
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
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();

        let empty_score = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            timeline.clone(),
            Some(Score::new([empty_part]).unwrap()),
        )
        .unwrap();
        let audio_only = Project::new(ProjectId::new(PROJECT).unwrap(), timeline, None).unwrap();

        assert_eq!(empty_score.describe_notes().count(), 0);
        assert_eq!(audio_only.describe_notes().count(), 0);
    }
}

/// The reference project: `g1` sounds E4 on open string 1.
fn g1_project_with(instrument: InstrumentAssignment) -> Project {
    one_note_project(instrument, natural(Step::E, 4), fingering(1, 0))
}

fn g1_project() -> Project {
    g1_project_with(standard_guitar(0))
}

fn key(fifths: i8) -> KeySignature {
    KeySignature::new(fifths).unwrap()
}

/// The key of the shared musical example: G major, one sharp.
fn g_major() -> KeySignature {
    key(1)
}

fn sharp(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Sharp, octave)
}

fn flat(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Flat, octave)
}

/// Unwraps a written-pitch edit that keeps the selected string.
fn replacement(edit: WrittenPitchEdit) -> NoteReplacement {
    match edit {
        WrittenPitchEdit::Replacement(replacement) => replacement,
        other => panic!("expected a replacement, got {other:?}"),
    }
}

#[test]
fn a_key_alters_the_steps_that_it_names() {
    use Step::{A, B, C, D, E, F, G};
    let altered = |fifths, alteration| {
        [C, D, E, F, G, A, B]
            .into_iter()
            .filter(|step| key(fifths).alteration_of(*step) == alteration)
            .collect::<Vec<_>>()
    };

    assert_eq!(altered(1, Alteration::Sharp), [F]);
    assert_eq!(altered(1, Alteration::Natural), [C, D, E, G, A, B]);
    assert_eq!(altered(0, Alteration::Natural), [C, D, E, F, G, A, B]);
    assert_eq!(altered(-2, Alteration::Flat), [E, B]);
    assert_eq!(altered(-2, Alteration::Natural), [C, D, F, G, A]);
    assert_eq!(altered(7, Alteration::Sharp), [C, D, E, F, G, A, B]);
    assert_eq!(altered(-7, Alteration::Flat), [C, D, E, F, G, A, B]);
}

mod fret_edits {
    use super::*;

    #[test]
    fn case_b_fret_two_gives_f_sharp_and_keeps_note_and_event() {
        let project = g1_project();
        let before = project.describe_note(note_id(G1)).unwrap();

        let proposal = project
            .propose_fret_edit(note_id(G1), fingering(1, 2), g_major())
            .unwrap();

        let note = proposal.note();
        assert_eq!(note.id(), note_id(G1));
        assert_eq!(note.sounding(), Some(sharp(Step::F, 4)));
        assert_eq!(note.fingering(), Some(fingering(1, 2)));
        let preview = proposal.preview();
        assert_eq!(preview.source(), g1_source());
        assert_eq!(preview.written(), Some(sharp(Step::F, 5)));
        assert_eq!(preview.midi(), Some(66));
        assert!(preview.diagnostics.is_empty());
        assert_eq!(project.describe_note(note_id(G1)), Some(before));
    }

    #[test]
    fn fret_three_gives_g_in_the_reference_key() {
        let proposal = g1_project()
            .propose_fret_edit(note_id(G1), fingering(1, 3), g_major())
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(natural(Step::G, 4)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::G, 5)));
        assert_eq!(proposal.preview().midi(), Some(67));
    }

    #[test]
    fn case_c_string_two_fret_seven_keeps_its_alternative_fingering() {
        let proposal = g1_project()
            .propose_fret_edit(note_id(G1), fingering(2, 7), g_major())
            .unwrap();

        assert_eq!(proposal.note().fingering(), Some(fingering(2, 7)));
        assert_eq!(proposal.note().sounding(), Some(sharp(Step::F, 4)));
        assert_eq!(proposal.preview().written(), Some(sharp(Step::F, 5)));
        assert_eq!(proposal.preview().midi(), Some(66));
        assert_eq!(
            proposal.preview().tablature().unwrap().fingering,
            fingering(2, 7)
        );
    }

    #[test]
    fn case_d_the_capo_is_applied_once() {
        // With capo 2, open string 1 sounds F♯4 and relative fret 1 sounds G4.
        let project = one_note_project(standard_guitar(2), sharp(Step::F, 4), fingering(1, 0));
        let open = project.describe_note(note_id(G1)).unwrap();

        let proposal = project
            .propose_fret_edit(note_id(G1), fingering(1, 1), g_major())
            .unwrap();

        assert!(open.diagnostics.is_empty());
        assert_eq!(
            (open.written(), open.midi()),
            (Some(sharp(Step::F, 5)), Some(66))
        );
        assert_eq!(proposal.note().sounding(), Some(natural(Step::G, 4)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::G, 5)));
        assert_eq!(proposal.preview().midi(), Some(67));
        assert_eq!(proposal.preview().capo(), Some(Capo::at_fret(2)));
    }

    #[test]
    fn case_d_open_string_one_under_capo_two_sounds_f_sharp() {
        let project = one_note_project(standard_guitar(2), natural(Step::G, 4), fingering(1, 1));

        let proposal = project
            .propose_fret_edit(note_id(G1), fingering(1, 0), g_major())
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(sharp(Step::F, 4)));
        assert_eq!(proposal.preview().written(), Some(sharp(Step::F, 5)));
        assert_eq!(proposal.preview().midi(), Some(66));
    }

    #[test]
    fn case_e_the_open_lowest_string_sounds_e2() {
        let proposal = g1_project()
            .propose_fret_edit(note_id(G1), fingering(6, 0), g_major())
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(natural(Step::E, 2)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::E, 3)));
        assert_eq!(proposal.preview().midi(), Some(40));
    }

    #[test]
    fn a_flat_key_spells_a_new_black_key_with_a_flat() {
        let proposal = g1_project()
            .propose_fret_edit(note_id(G1), fingering(1, 2), key(-1))
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(flat(Step::G, 4)));
        assert_eq!(proposal.preview().written(), Some(flat(Step::G, 5)));
        assert_eq!(proposal.preview().midi(), Some(66));
    }

    #[test]
    fn a_new_stop_for_the_same_pitch_keeps_its_spelling() {
        // F♭4 is E4 spelled differently. String 2 fret 5 stops it too.
        let project = one_note_project(standard_guitar(0), flat(Step::F, 4), fingering(1, 0));

        let proposal = project
            .propose_fret_edit(note_id(G1), fingering(2, 5), g_major())
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(flat(Step::F, 4)));
        assert_eq!(proposal.preview().written(), Some(flat(Step::F, 5)));
        assert_eq!(proposal.note().fingering(), Some(fingering(2, 5)));
    }
}

mod overrides {
    use super::*;

    /// C♯4 on string 2 fret 2, which notation shows as D♭5.
    fn respelled_note() -> Note {
        Note::fretted(note_id(G1), sharp(Step::C, 4), fingering(2, 2))
            .with_written_override(flat(Step::D, 5))
            .unwrap()
    }

    /// Open string 2 is B3, so fret 2 stops C♯4. Notation respells it D♭5.
    fn respelled_project() -> Project {
        project_with_note(standard_guitar(0), respelled_note())
    }

    #[test]
    fn confirming_the_displayed_written_pitch_keeps_the_whole_note() {
        let project = respelled_project();

        let proposal = replacement(
            project
                .propose_written_pitch(note_id(G1), flat(Step::D, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note(), &respelled_note());
        assert_eq!(
            proposal.preview(),
            &project.describe_note(note_id(G1)).unwrap()
        );
    }

    #[test]
    fn a_string_only_move_agrees_between_notation_and_tablature() {
        let project = respelled_project();

        let from_notation = project
            .propose_written_pitch_on(note_id(G1), flat(Step::D, 5), string(3))
            .unwrap();
        let from_tablature = project
            .propose_fret_edit(note_id(G1), fingering(3, 6), g_major())
            .unwrap();

        assert_eq!(from_tablature.note().sounding(), Some(sharp(Step::C, 4)));
        assert_eq!(
            from_tablature.note().written_override(),
            Some(flat(Step::D, 5))
        );
        assert_eq!(from_tablature.note().fingering(), Some(fingering(3, 6)));
        assert_eq!(from_notation.note(), from_tablature.note());
        assert_eq!(from_notation.preview(), from_tablature.preview());
    }

    #[test]
    fn confirming_the_displayed_pitch_still_checks_an_explicit_string() {
        // Open string 1 is E4, so it cannot sound C♯4 without a capo.
        assert_eq!(
            respelled_project().propose_written_pitch_on(note_id(G1), flat(Step::D, 5), string(1)),
            Err(EditError::StringCannotPlay { string: string(1) })
        );
    }

    #[test]
    fn confirming_the_displayed_pitch_moves_a_conflicting_stop_onto_it() {
        // String 2 fret 3 stops D4, not the stored C♯4.
        let conflicting = Note::fretted(note_id(G1), sharp(Step::C, 4), fingering(2, 3))
            .with_written_override(flat(Step::D, 5))
            .unwrap();
        let project = project_with_note(standard_guitar(0), conflicting);

        let proposal = replacement(
            project
                .propose_written_pitch(note_id(G1), flat(Step::D, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note(), &respelled_note());
        assert!(proposal.preview().diagnostics.is_empty());
    }

    #[test]
    fn confirming_the_displayed_pitch_still_checks_the_fretboard() {
        // E6 needs fret 24 on string 1, past a 22-fret neck, and no other
        // string reaches it.
        let project = one_note_project(standard_guitar(0), natural(Step::E, 6), fingering(1, 24));

        assert_eq!(
            project.propose_written_pitch(note_id(G1), natural(Step::E, 7)),
            Ok(WrittenPitchEdit::Unplayable)
        );
    }

    #[test]
    fn a_new_spelling_of_the_same_pitch_is_an_intentional_respelling() {
        // C♯4 without an override is written C♯5. Asking for D♭5 respells it.
        let project = one_note_project(standard_guitar(0), sharp(Step::C, 4), fingering(2, 2));

        let proposal = replacement(
            project
                .propose_written_pitch(note_id(G1), flat(Step::D, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note().sounding(), Some(flat(Step::D, 4)));
        assert_eq!(proposal.note().written_override(), None);
        assert_eq!(proposal.preview().written(), Some(flat(Step::D, 5)));
        assert_eq!(proposal.note().fingering(), Some(fingering(2, 2)));
    }

    #[test]
    fn a_stop_that_keeps_the_pitch_keeps_the_override() {
        // String 3 fret 6 stops C♯4 as well.
        let proposal = respelled_project()
            .propose_fret_edit(note_id(G1), fingering(3, 6), g_major())
            .unwrap();

        assert_eq!(proposal.note().written_override(), Some(flat(Step::D, 5)));
        assert_eq!(proposal.note().sounding(), Some(sharp(Step::C, 4)));
        assert_eq!(proposal.preview().written(), Some(flat(Step::D, 5)));
    }

    #[test]
    fn a_pitch_change_drops_the_stale_override() {
        // Fret 3 on string 2 stops D4, which D♭5 would misname.
        let proposal = respelled_project()
            .propose_fret_edit(note_id(G1), fingering(2, 3), g_major())
            .unwrap();

        assert_eq!(proposal.note().written_override(), None);
        assert_eq!(proposal.note().sounding(), Some(natural(Step::D, 4)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::D, 5)));
    }

    #[test]
    fn notation_shows_the_override_while_tablature_keeps_the_stop() {
        let projected = respelled_project().describe_notes().next().unwrap();

        assert_eq!(projected.notation().written(), Some(flat(Step::D, 5)));
        assert_eq!(projected.tablature().unwrap().fingering, fingering(2, 2));
        assert_eq!(projected.attack().midi(), Some(61));
    }

    #[test]
    fn a_written_pitch_edit_replaces_the_override_with_the_request() {
        let proposal = replacement(
            respelled_project()
                .propose_written_pitch(note_id(G1), sharp(Step::C, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note().written_override(), None);
        assert_eq!(proposal.note().fingering(), Some(fingering(2, 2)));
        assert_eq!(proposal.preview().written(), Some(sharp(Step::C, 5)));
    }
}

mod tunings {
    use super::*;

    fn drop_d_guitar() -> InstrumentAssignment {
        InstrumentAssignment::guitar(drop_d_tuning(), Fret::new(22), Capo::NONE).unwrap()
    }

    #[test]
    fn case_f_drop_d_sounds_d2_on_the_open_sixth_string() {
        let project = g1_project_with(drop_d_guitar());

        let sixth = project
            .propose_fret_edit(note_id(G1), fingering(6, 0), g_major())
            .unwrap();
        let other_open_strings: Vec<_> = (1..=5)
            .map(|number| {
                project
                    .propose_fret_edit(note_id(G1), fingering(number, 0), g_major())
                    .unwrap()
                    .preview()
                    .midi()
                    .unwrap()
            })
            .collect();

        assert_eq!(sixth.note().sounding(), Some(natural(Step::D, 2)));
        assert_eq!(sixth.preview().written(), Some(natural(Step::D, 3)));
        assert_eq!(sixth.preview().midi(), Some(38));
        assert_eq!(other_open_strings, [64, 59, 55, 50, 45]);
    }

    #[test]
    fn a_stored_open_sixth_string_follows_the_declared_tuning() {
        let drop_d = one_note_project(drop_d_guitar(), natural(Step::D, 2), fingering(6, 0));
        let standard = one_note_project(standard_guitar(0), natural(Step::D, 2), fingering(6, 0));

        assert!(drop_d.diagnostics().is_empty());
        assert_eq!(
            standard.diagnostics(),
            [Diagnostic::FingeringConflict { note: note_id(G1) }]
        );
        let tab = drop_d.describe_notes().next().unwrap().tablature().unwrap();
        assert_eq!(tab.fingering, fingering(6, 0));
    }
}

mod written_edits {
    use super::*;

    #[test]
    fn case_g_written_f_sharp_five_keeps_string_one_at_fret_two() {
        let project = g1_project();

        let proposal = replacement(
            project
                .propose_written_pitch(note_id(G1), sharp(Step::F, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note().id(), note_id(G1));
        assert_eq!(proposal.note().sounding(), Some(sharp(Step::F, 4)));
        assert_eq!(proposal.note().fingering(), Some(fingering(1, 2)));
        assert_eq!(proposal.preview().written(), Some(sharp(Step::F, 5)));
        assert_eq!(proposal.preview().midi(), Some(66));
        assert_eq!(proposal.preview().source(), g1_source());
    }

    #[test]
    fn case_h_written_d5_asks_for_another_string() {
        let project = g1_project();
        let before = project.describe_note(note_id(G1));

        let edit = project
            .propose_written_pitch(note_id(G1), natural(Step::D, 5))
            .unwrap();

        assert_eq!(
            edit,
            WrittenPitchEdit::ChooseString(vec![
                fingering(2, 3),
                fingering(3, 7),
                fingering(4, 12),
                fingering(5, 17),
                fingering(6, 22),
            ])
        );
        assert_eq!(project.describe_note(note_id(G1)), before);
    }

    #[test]
    fn an_explicit_string_choice_applies_the_requested_pitch() {
        let proposal = g1_project()
            .propose_written_pitch_on(note_id(G1), natural(Step::D, 5), string(3))
            .unwrap();

        assert_eq!(proposal.note().sounding(), Some(natural(Step::D, 4)));
        assert_eq!(proposal.note().fingering(), Some(fingering(3, 7)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::D, 5)));
        assert_eq!(proposal.preview().midi(), Some(62));
    }

    #[test]
    fn case_i_a_pitch_below_the_lowest_open_string_is_unplayable() {
        let project = g1_project();
        let before = project.describe_note(note_id(G1));

        // Written D3 sounds D2, MIDI 38, below the open E2 at MIDI 40.
        let edit = project
            .propose_written_pitch(note_id(G1), natural(Step::D, 3))
            .unwrap();

        assert_eq!(edit, WrittenPitchEdit::Unplayable);
        assert_eq!(project.describe_note(note_id(G1)), before);
    }

    #[test]
    fn case_j_written_f_sharp_and_g_flat_keep_their_spellings() {
        let project = g1_project();

        let f_sharp = replacement(
            project
                .propose_written_pitch(note_id(G1), sharp(Step::F, 5))
                .unwrap(),
        );
        let g_flat = replacement(
            project
                .propose_written_pitch(note_id(G1), flat(Step::G, 5))
                .unwrap(),
        );

        assert_eq!(f_sharp.preview().written(), Some(sharp(Step::F, 5)));
        assert_eq!(g_flat.preview().written(), Some(flat(Step::G, 5)));
        assert_eq!(f_sharp.note().sounding(), Some(sharp(Step::F, 4)));
        assert_eq!(g_flat.note().sounding(), Some(flat(Step::G, 4)));
        assert_eq!(
            (f_sharp.preview().midi(), g_flat.preview().midi()),
            (Some(66), Some(66))
        );
        assert_eq!(f_sharp.note().fingering(), g_flat.note().fingering());
    }

    #[test]
    fn a_selected_alternative_string_stays_selected() {
        // F♯4 on string 2 fret 7. Written G5 stays on string 2, at fret 8.
        let project = one_note_project(standard_guitar(0), sharp(Step::F, 4), fingering(2, 7));

        let proposal = replacement(
            project
                .propose_written_pitch(note_id(G1), natural(Step::G, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note().fingering(), Some(fingering(2, 8)));
        assert_eq!(proposal.preview().midi(), Some(67));
    }

    #[test]
    fn written_pitch_follows_the_highest_fret_of_the_actual_neck() {
        // Written F♯6 sounds F♯5, MIDI 78: fret 14 on string 1. Written E7
        // sounds E6, MIDI 88: fret 24 on string 1.
        let twelve_frets =
            InstrumentAssignment::guitar(Tuning::standard_guitar(), Fret::new(12), Capo::NONE)
                .unwrap();
        let twenty_four_frets =
            InstrumentAssignment::guitar(Tuning::standard_guitar(), Fret::new(24), Capo::NONE)
                .unwrap();
        let short = g1_project_with(twelve_frets);
        let long = g1_project_with(twenty_four_frets);

        assert_eq!(
            short.propose_written_pitch(note_id(G1), sharp(Step::F, 6)),
            Ok(WrittenPitchEdit::Unplayable)
        );
        assert_eq!(
            short.propose_written_pitch_on(note_id(G1), sharp(Step::F, 6), string(1)),
            Err(EditError::StringCannotPlay { string: string(1) })
        );
        let highest = replacement(
            long.propose_written_pitch(note_id(G1), natural(Step::E, 7))
                .unwrap(),
        );
        assert_eq!(highest.note().fingering(), Some(fingering(1, 24)));
    }

    #[test]
    fn the_last_addressable_string_is_a_choice() {
        // String 1 is E4 and strings 2 to 255 are D4. Written D5 sounds D4,
        // which only the 254 open D strings can play within 22 frets.
        let tuning = Tuning::new(
            std::iter::once(natural(Step::E, 4))
                .chain(std::iter::repeat_n(natural(Step::D, 4), 254)),
        )
        .unwrap();
        let instrument = InstrumentAssignment::guitar(tuning, Fret::new(22), Capo::NONE).unwrap();
        let project = g1_project_with(instrument);

        let WrittenPitchEdit::ChooseString(choices) = project
            .propose_written_pitch(note_id(G1), natural(Step::D, 5))
            .unwrap()
        else {
            panic!("expected string choices")
        };

        assert_eq!(choices.len(), 254);
        assert_eq!(choices.first(), Some(&fingering(2, 0)));
        assert_eq!(choices.last(), Some(&fingering(255, 0)));
    }

    #[test]
    fn a_pitch_past_the_highest_fret_of_every_string_is_unplayable() {
        // Written E7 sounds E6, MIDI 88, which string 1 reaches only at fret 24.
        let edit = g1_project()
            .propose_written_pitch(note_id(G1), natural(Step::E, 7))
            .unwrap();

        assert_eq!(edit, WrittenPitchEdit::Unplayable);
    }

    #[test]
    fn a_string_that_would_need_a_fret_past_the_fretboard_offers_others() {
        // A note on open string 6. Written C♯6 sounds C♯5, MIDI 73, which
        // string 6 would reach only at fret 33 and string 4 at fret 23.
        let project = one_note_project(standard_guitar(0), natural(Step::E, 2), fingering(6, 0));

        let edit = project
            .propose_written_pitch(note_id(G1), sharp(Step::C, 6))
            .unwrap();

        assert_eq!(
            edit,
            WrittenPitchEdit::ChooseString(vec![
                fingering(1, 9),
                fingering(2, 14),
                fingering(3, 18)
            ])
        );
        assert_eq!(
            project.propose_written_pitch_on(note_id(G1), sharp(Step::C, 6), string(4)),
            Err(EditError::StringCannotPlay { string: string(4) })
        );
    }

    #[test]
    fn with_capo_two_the_highest_relative_fret_is_twenty() {
        let project = one_note_project(standard_guitar(2), sharp(Step::F, 4), fingering(1, 0));

        // Written D7 sounds D6, MIDI 86: relative fret 20 is physical fret 22.
        let highest = replacement(
            project
                .propose_written_pitch(note_id(G1), natural(Step::D, 7))
                .unwrap(),
        );

        assert_eq!(highest.note().fingering(), Some(fingering(1, 20)));
        // D♯7 and E7 would need relative frets 21 and 22, past physical fret 22.
        assert_eq!(
            project.propose_written_pitch(note_id(G1), sharp(Step::D, 7)),
            Ok(WrittenPitchEdit::Unplayable)
        );
        assert_eq!(
            project.propose_written_pitch(note_id(G1), natural(Step::E, 7)),
            Ok(WrittenPitchEdit::Unplayable)
        );
    }
}

mod failures {
    use super::*;

    #[test]
    fn an_unknown_note_is_reported() {
        let project = g1_project();
        let unknown = note_id(0x5999);

        assert_eq!(
            project.propose_fret_edit(unknown, fingering(1, 2), g_major()),
            Err(EditError::UnknownNote(unknown))
        );
        assert_eq!(
            project.propose_written_pitch(unknown, sharp(Step::F, 5)),
            Err(EditError::UnknownNote(unknown))
        );
        assert_eq!(
            project.propose_written_pitch_on(unknown, sharp(Step::F, 5), string(1)),
            Err(EditError::UnknownNote(unknown))
        );
    }

    #[test]
    fn a_request_cannot_name_string_zero() {
        // A fingering holds a StringNumber, which cannot be zero, so no edit
        // request can reach the project with string 0.
        assert_eq!(StringNumber::new(0), Err(ValueError::ZeroStringNumber));
    }

    #[test]
    fn a_missing_string_is_rejected() {
        let project = g1_project();
        let missing = Err(EditError::StringNotOnInstrument {
            string: string(7),
            string_count: 6,
        });

        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(7, 0), g_major()),
            missing
        );
        assert_eq!(
            project.propose_written_pitch_on(note_id(G1), natural(Step::D, 5), string(7)),
            missing
        );
    }

    #[test]
    fn a_fret_above_the_highest_fret_is_rejected() {
        let project = g1_project();

        let highest = project
            .propose_fret_edit(note_id(G1), fingering(1, 22), g_major())
            .unwrap();

        assert_eq!(highest.note().sounding(), Some(natural(Step::D, 6)));
        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(1, 23), g_major()),
            Err(EditError::FretOutOfRange {
                fingering: fingering(1, 23),
                capo: Capo::NONE,
                highest_fret: Fret::new(22),
            })
        );
    }

    #[test]
    fn capo_and_relative_fret_together_must_stay_on_the_fretboard() {
        // With capo 2 on a 22-fret guitar, relative fret 20 is physical fret 22.
        let project = one_note_project(standard_guitar(2), sharp(Step::F, 4), fingering(1, 0));

        let highest = project
            .propose_fret_edit(note_id(G1), fingering(1, 20), g_major())
            .unwrap();

        assert_eq!(highest.note().sounding(), Some(natural(Step::D, 6)));
        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(1, 21), g_major()),
            Err(EditError::FretOutOfRange {
                fingering: fingering(1, 21),
                capo: Capo::at_fret(2),
                highest_fret: Fret::new(22),
            })
        );
    }

    #[test]
    fn extreme_frets_are_checked_without_overflow() {
        let project = g1_project();
        // A 255-fret neck with capo 200 reaches physical fret 255, but string 1
        // would then sound 255 semitones above E4, far beyond MIDI 127.
        let long_neck = InstrumentAssignment::guitar(
            Tuning::standard_guitar(),
            Fret::new(255),
            Capo::at_fret(200),
        )
        .unwrap();
        let long_project = g1_project_with(long_neck);

        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(1, 255), g_major()),
            Err(EditError::FretOutOfRange {
                fingering: fingering(1, 255),
                capo: Capo::NONE,
                highest_fret: Fret::new(22),
            })
        );
        assert_eq!(
            long_project.propose_fret_edit(note_id(G1), fingering(1, 55), g_major()),
            Err(EditError::UnrepresentableSoundingPitch)
        );
    }

    #[test]
    fn a_written_pitch_above_the_midi_range_is_rejected() {
        // One string tuned to G8, MIDI 115, written an octave higher. Fret 1
        // stops G♯8, which would be written G♯9, MIDI 128.
        let high_string = Tuning::new([natural(Step::G, 8)]).unwrap();
        let instrument =
            InstrumentAssignment::guitar(high_string, Fret::new(22), Capo::NONE).unwrap();
        let project = one_note_project(instrument, natural(Step::G, 8), fingering(1, 0));

        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(1, 1), g_major()),
            Err(EditError::UnrepresentableWrittenPitch)
        );
    }

    #[test]
    fn a_written_pitch_sounding_below_the_midi_range_is_rejected() {
        // Written C-1 is MIDI 0, and guitar sounds an octave lower.
        assert_eq!(
            g1_project().propose_written_pitch(note_id(G1), natural(Step::C, -1)),
            Err(EditError::UnrepresentableSoundingPitch)
        );
    }

    #[test]
    fn a_string_that_cannot_play_the_pitch_is_an_invalid_choice() {
        // Open string 1 is E4, so it cannot sound D4 without a capo.
        assert_eq!(
            g1_project().propose_written_pitch_on(note_id(G1), natural(Step::D, 5), string(1)),
            Err(EditError::StringCannotPlay { string: string(1) })
        );
    }

    #[test]
    fn a_capo_at_the_highest_fret_leaves_only_relative_fret_zero() {
        let capo_22 = InstrumentAssignment::guitar(
            Tuning::standard_guitar(),
            Fret::new(22),
            Capo::at_fret(22),
        )
        .unwrap();
        // Capo 22 raises open string 1 from E4 to D6.
        let project = one_note_project(capo_22, natural(Step::D, 6), fingering(1, 0));

        let open = project
            .propose_fret_edit(note_id(G1), fingering(1, 0), g_major())
            .unwrap();

        assert_eq!(open.preview().midi(), Some(86));
        assert_eq!(
            project.propose_fret_edit(note_id(G1), fingering(1, 1), g_major()),
            Err(EditError::FretOutOfRange {
                fingering: fingering(1, 1),
                capo: Capo::at_fret(22),
                highest_fret: Fret::new(22),
            })
        );
    }

    #[test]
    fn rejected_edits_leave_the_project_unchanged() {
        let project = g1_project();
        let before: Vec<_> = project.describe_notes().collect();

        let rejected = [
            project.propose_fret_edit(note_id(G1), fingering(1, 23), g_major()),
            project.propose_written_pitch_on(note_id(G1), natural(Step::D, 5), string(1)),
        ];

        assert!(rejected.iter().all(Result::is_err));
        let after: Vec<_> = project.describe_notes().collect();
        assert_eq!(after, before);
        assert!(project.diagnostics().is_empty());
    }
}

mod round_trips {
    use super::*;

    #[test]
    fn every_fret_on_string_one_returns_through_notation_to_its_stop() {
        let project = g1_project();
        for fret in 0..=22 {
            let by_fret = project
                .propose_fret_edit(note_id(G1), fingering(1, fret), g_major())
                .unwrap();

            let by_pitch = replacement(
                project
                    .propose_written_pitch(note_id(G1), by_fret.preview().written().unwrap())
                    .unwrap(),
            );

            // One fret is one semitone above the open E4, MIDI 64.
            assert_eq!(by_fret.preview().midi(), Some(64 + fret));
            assert_eq!(by_pitch.note().fingering(), Some(fingering(1, fret)));
            assert_eq!(by_pitch.note().sounding(), by_fret.note().sounding());
            assert_eq!(by_pitch.preview().written(), by_fret.preview().written());
        }
    }

    #[test]
    fn capo_relative_frets_return_through_notation() {
        let project = one_note_project(standard_guitar(2), sharp(Step::F, 4), fingering(1, 0));
        let by_fret = project
            .propose_fret_edit(note_id(G1), fingering(1, 1), g_major())
            .unwrap();

        let by_pitch = replacement(
            project
                .propose_written_pitch(note_id(G1), by_fret.preview().written().unwrap())
                .unwrap(),
        );

        assert_eq!(by_pitch.note().fingering(), Some(fingering(1, 1)));
        assert_eq!(by_pitch.preview().written(), Some(natural(Step::G, 5)));
    }

    #[test]
    fn every_view_of_a_proposal_resolves_to_the_source() {
        let proposal = g1_project()
            .propose_fret_edit(note_id(G1), fingering(1, 2), g_major())
            .unwrap();
        let preview = proposal.preview();

        assert_eq!(preview.notation().source, g1_source());
        assert_eq!(preview.tablature().unwrap().source, g1_source());
        assert_eq!(preview.attack().source, g1_source());
        assert_eq!(preview.notation().written(), Some(sharp(Step::F, 5)));
        assert_eq!(preview.tablature().unwrap().fingering, fingering(1, 2));
        assert_eq!(preview.attack().midi(), Some(66));
    }
}

mod multiple_parts {
    use super::*;

    /// A standard guitar holding open E4 and a drop-D guitar with capo 2
    /// holding F♯4 on string 1 at relative fret 0.
    fn two_guitars() -> Project {
        let standard_note = quarter_event(1, at(BAR_1, 0, 1), natural(Step::E, 4), fingering(1, 0));
        let capo_note = quarter_event(2, at(BAR_1, 0, 1), sharp(Step::F, 4), fingering(1, 0));
        let drop_d_capo_2 =
            InstrumentAssignment::guitar(drop_d_tuning(), Fret::new(22), Capo::at_fret(2)).unwrap();
        let score = Score::new([
            Part::new(
                PartId::new(GUITAR).unwrap(),
                standard_guitar(0),
                [Staff::new(
                    StaffId::new(GUITAR_STAFF).unwrap(),
                    [Voice::new(VoiceNumber::new(1).unwrap(), [standard_note]).unwrap()],
                )
                .unwrap()],
            )
            .unwrap(),
            Part::new(
                PartId::new(DROP_D_GUITAR).unwrap(),
                drop_d_capo_2,
                [Staff::new(
                    StaffId::new(DROP_D_STAFF).unwrap(),
                    [Voice::new(VoiceNumber::new(1).unwrap(), [capo_note]).unwrap()],
                )
                .unwrap()],
            )
            .unwrap(),
        ])
        .unwrap();
        let timeline =
            Timeline::new([Measure::new(MeasureId::new(BAR_1).unwrap(), quarters(4, 1))]).unwrap();
        Project::new(ProjectId::new(PROJECT).unwrap(), timeline, Some(score)).unwrap()
    }

    #[test]
    fn a_fret_edit_uses_the_instrument_of_the_notes_own_part() {
        let proposal = two_guitars()
            .propose_fret_edit(note_id(0x5002), fingering(1, 1), g_major())
            .unwrap();

        // Capo 2 plus relative fret 1 on string 1 sounds G4.
        assert_eq!(proposal.note().sounding(), Some(natural(Step::G, 4)));
        assert_eq!(proposal.preview().written(), Some(natural(Step::G, 5)));
        assert_eq!(proposal.preview().midi(), Some(67));
        assert_eq!(proposal.preview().part, PartId::new(DROP_D_GUITAR).unwrap());
    }

    #[test]
    fn a_written_pitch_edit_uses_the_instrument_of_the_notes_own_part() {
        let proposal = replacement(
            two_guitars()
                .propose_written_pitch(note_id(0x5002), natural(Step::G, 5))
                .unwrap(),
        );

        assert_eq!(proposal.note().fingering(), Some(fingering(1, 1)));
        assert_eq!(proposal.preview().capo(), Some(Capo::at_fret(2)));
    }

    #[test]
    fn a_tablature_view_leads_to_the_instrument_of_its_part() {
        let project = two_guitars();
        let tab = project
            .describe_notes()
            .nth(1)
            .unwrap()
            .tablature()
            .unwrap();

        let part = project.score().unwrap().part(tab.source.part).unwrap();
        let fretted = part.instrument().fretted().unwrap();

        assert_eq!(fretted.tuning(), &drop_d_tuning());
        assert_eq!(fretted.capo(), tab.capo);
        assert_eq!(fretted.highest_fret(), Fret::new(22));
        assert!(
            project
                .score()
                .unwrap()
                .part(PartId::new(0x2999).unwrap())
                .is_none()
        );
    }

    #[test]
    fn an_explicit_string_choice_uses_the_capo_of_the_notes_own_part() {
        // The drop-D guitar has capo 2, so written G5 lands at relative fret 1.
        let proposal = two_guitars()
            .propose_written_pitch_on(note_id(0x5002), natural(Step::G, 5), string(1))
            .unwrap();

        assert_eq!(proposal.note().fingering(), Some(fingering(1, 1)));
        assert_eq!(proposal.preview().midi(), Some(67));
        assert!(proposal.preview().diagnostics.is_empty());
    }
}
