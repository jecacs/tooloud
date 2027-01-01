//! Acceptance tests for S1 Increment 2: written rhythm, tuplets, grace events,
//! metered measures, pickups, staff markings, ties, repeat markers, and
//! bar-relative written tempo marks.
//!
//! Expected musical values (offsets, pitches, key signatures, frames, attack
//! lists) are independent literals.

use librecompose_project_core::{
    Alteration, Anchor, BarlineEnd, BarlineStart, Clef, ClefChange, Clip, ClipId, Diagnostic,
    Dynamic, DynamicMark, Ending, Event, EventId, Fingering, Fret, GraceEvent, GraceEventId,
    GraceKind, InstrumentAssignment, KeyChange, KeySignature, LocalOffset, Measure, MeasureGap,
    MeasureId, MeasureKind, MeasurePosition, Media, Note, NoteId, NoteValue, Occurrence,
    OrdinaryLength, OutputFrame, Part, PartId, PerformancePosition, Playback, PlaybackError,
    PlaybackEvent, Project, ProjectId, Rational, RepeatCount, RepeatMarker, SampleRate, Score,
    Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber,
    StructureError, TempoChange, TempoError, TempoMap, TempoMark, Tie, TieContinuation,
    TimeSignature, Timeline, Track, TrackId, Transposition, TupletRatio, ValueError, Voice,
    VoiceNumber, VoiceSlot, WrittenTempo, WrittenValue,
};

const PROJECT: u128 = 0x7102;

fn project_id() -> ProjectId {
    ProjectId::new(PROJECT).unwrap()
}

fn measure_id(n: u128) -> MeasureId {
    MeasureId::new(0x1200 + n).unwrap()
}

fn part_id(n: u128) -> PartId {
    PartId::new(0x2200 + n).unwrap()
}

fn staff_id(n: u128) -> StaffId {
    StaffId::new(0x3200 + n).unwrap()
}

fn event_id(n: u128) -> EventId {
    EventId::new(0x4200 + n).unwrap()
}

fn grace_id(n: u128) -> GraceEventId {
    GraceEventId::new(0x4a00 + n).unwrap()
}

fn note_id(n: u128) -> NoteId {
    NoteId::new(0x5200 + n).unwrap()
}

fn slot(staff: u128, voice: u8) -> VoiceSlot {
    VoiceSlot::new(staff_id(staff), VoiceNumber::new(voice).unwrap())
}

fn offset(n: i64, d: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(n, d).unwrap()).unwrap()
}

fn at(measure: u128, n: i64, d: u64) -> MeasurePosition {
    MeasurePosition::new(measure_id(measure), offset(n, d))
}

fn int(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn quarters(n: i64, d: u64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(n, d).unwrap()).unwrap()
}

fn pitch(step: Step, alt: Alteration, oct: i8) -> SpelledPitch {
    SpelledPitch::new(step, alt, oct).unwrap()
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn half() -> WrittenValue {
    WrittenValue::new(NoteValue::Half, 0).unwrap()
}

fn sixteenth() -> WrittenValue {
    WrittenValue::new(NoteValue::Sixteenth, 0).unwrap()
}

fn whole() -> WrittenValue {
    WrittenValue::new(NoteValue::Whole, 0).unwrap()
}

fn occ(measure: u128, pass: u32) -> Occurrence {
    Occurrence::new(measure_id(measure), pass).unwrap()
}

fn piano_note(id: u128, step: Step, alt: Alteration, oct: i8) -> Note {
    Note::pitched(note_id(id), pitch(step, alt, oct))
}

fn fretted_note(id: u128, step: Step, alt: Alteration, oct: i8, string: u8, fret: u8) -> Note {
    Note::fretted(
        note_id(id),
        pitch(step, alt, oct),
        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
    )
}

mod meters_pickups_and_gaps {
    use super::*;

    #[test]
    fn pickup_measure_holds_one_quarter_without_padding_and_emits_no_diagnostics() {
        let four_four = TimeSignature::new(4, 4).unwrap();
        assert_eq!(four_four.numerator(), 4);
        assert_eq!(four_four.denominator(), 4);
        assert_eq!(four_four.nominal_length(), quarters(4, 1));

        let six_eight = TimeSignature::new(6, 8).unwrap();
        assert_eq!(six_eight.nominal_length(), quarters(3, 1));

        // Invalid time signatures are rejected.
        assert_eq!(
            TimeSignature::new(0, 4),
            Err(ValueError::InvalidTimeSignature {
                numerator: 0,
                denominator: 4,
            })
        );
        assert_eq!(
            TimeSignature::new(4, 3),
            Err(ValueError::InvalidTimeSignature {
                numerator: 4,
                denominator: 3,
            })
        );
        assert_eq!(
            TimeSignature::new(4, 128),
            Err(ValueError::InvalidTimeSignature {
                numerator: 4,
                denominator: 128,
            })
        );

        // A pickup must be strictly shorter than its nominal time signature.
        assert_eq!(
            Measure::pickup(measure_id(1), quarters(4, 1), four_four),
            Err(ValueError::PickupNotShorterThanMeter {
                actual: quarters(4, 1),
                nominal: quarters(4, 1),
            })
        );

        let pickup = Measure::pickup(measure_id(1), quarters(1, 1), four_four).unwrap();
        assert!(pickup.is_pickup());
        assert_eq!(pickup.kind(), MeasureKind::Pickup);
        assert_eq!(pickup.time_signature(), Some(four_four));
        assert_eq!(pickup.actual_length(), quarters(1, 1));

        let bar2 = Measure::with_time_signature(measure_id(2), four_four);
        assert!(!bar2.is_pickup());
        assert_eq!(bar2.actual_length(), quarters(4, 1));

        // One quarter note fills the pickup; bar 2 has a whole note.
        let e1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            piano_note(1, Step::G, Alteration::Natural, 4),
        )
        .unwrap();
        let e2 = Event::new(
            event_id(2),
            at(2, 0, 1),
            whole(),
            piano_note(2, Step::C, Alteration::Natural, 5),
        )
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [e1, e2]).unwrap();
        let staff = Staff::new(staff_id(1), [voice]).unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();

        let timeline = Timeline::new([pickup, bar2]).unwrap();
        // Bar 2 starts at performance position 1 (after the 1-quarter pickup, no fake padding).
        assert_eq!(
            timeline.start_of(occ(2, 1)),
            Some(PerformancePosition::new(int(1)))
        );
        assert_eq!(timeline.end(), PerformancePosition::new(int(5)));

        let project =
            Project::new(project_id(), timeline, Some(Score::new([part]).unwrap())).unwrap();
        assert!(project.diagnostics().is_empty());
        assert_eq!(
            project.measure_gaps(slot(1, 1), measure_id(1)),
            Some(vec![])
        );
        assert_eq!(
            project.measure_gaps(slot(1, 1), measure_id(2)),
            Some(vec![])
        );
    }

    #[test]
    fn incomplete_measures_and_voices_emit_diagnostics_and_gaps_distinguish_rests() {
        let four_four = TimeSignature::new(4, 4).unwrap();
        // Regular bar 1 with actual_length 3 in 4/4 -> IncompleteMeasure diagnostic.
        let short_bar = Measure::with_meter(
            measure_id(1),
            quarters(3, 1),
            four_four,
            MeasureKind::Regular,
        )
        .unwrap();
        let full_bar = Measure::with_time_signature(measure_id(2), four_four);

        // Bar 1: quarter note at [0,1), written quarter rest at [1,2), gap at [2,3).
        // Bar 2: completely empty in voice 1 (no events -> no IncompleteVoice diagnostic,
        //        but measure_gaps reports the full [0,4) empty interval).
        let e1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            piano_note(1, Step::E, Alteration::Natural, 4),
        )
        .unwrap();
        let rest = Event::rest(event_id(2), at(1, 1, 1), quarter()).unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [e1, rest]).unwrap();
        let staff = Staff::new(staff_id(1), [voice]).unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();

        let project = Project::new(
            project_id(),
            Timeline::new([short_bar, full_bar]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();

        // Both IncompleteMeasure (3 != 4) and IncompleteVoice (2 < 3) are reported cleanly.
        assert_eq!(
            project.diagnostics(),
            [
                Diagnostic::IncompleteMeasure {
                    measure: measure_id(1),
                    actual: quarters(3, 1),
                    nominal: quarters(4, 1),
                },
                Diagnostic::IncompleteVoice {
                    voice: slot(1, 1),
                    measure: measure_id(1),
                    filled: Some(int(2)),
                    expected: quarters(3, 1),
                },
            ]
        );

        // Beat 2 is a written rest (NOT a gap); beat 3 is an empty gap [2, 3).
        assert_eq!(
            project.measure_gaps(slot(1, 1), measure_id(1)),
            Some(vec![MeasureGap {
                start: offset(2, 1),
                end: offset(3, 1),
            }])
        );
        // Bar 2 has no events at all, so the entire [0, 4) interval is empty (no written rest).
        assert_eq!(
            project.measure_gaps(slot(1, 1), measure_id(2)),
            Some(vec![MeasureGap {
                start: offset(0, 1),
                end: offset(4, 1),
            }])
        );
    }
}

mod tuplets_and_grace_events {
    use super::*;

    #[test]
    fn triplet_eighths_fill_one_quarter_beat_with_exact_rationals_and_separate_notated_length() {
        assert_eq!(
            TupletRatio::new(0, 2),
            Err(ValueError::InvalidTupletRatio {
                actual: 0,
                normal: 2,
            })
        );
        assert_eq!(
            TupletRatio::new(3, 0),
            Err(ValueError::InvalidTupletRatio {
                actual: 3,
                normal: 0,
            })
        );
        assert_eq!(
            TupletRatio::new(2, 2),
            Err(ValueError::InvalidTupletRatio {
                actual: 2,
                normal: 2,
            })
        );

        let triplet_eighth =
            WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
        assert_eq!(triplet_eighth.base(), NoteValue::Eighth);
        assert_eq!(triplet_eighth.dots(), 0);
        assert_eq!(triplet_eighth.tuplet(), Some(TupletRatio::TRIPLET));
        assert_eq!(triplet_eighth.notated_length(), quarters(1, 2));
        assert_eq!(triplet_eighth.length(), quarters(1, 3));

        // 3 triplet eighths at 0, 1/3, 2/3 fill beat 1 exactly; beat 2 starts at 1.
        let t1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            triplet_eighth,
            piano_note(1, Step::C, Alteration::Natural, 4),
        )
        .unwrap();
        let t2 = Event::new(
            event_id(2),
            at(1, 1, 3),
            triplet_eighth,
            piano_note(2, Step::D, Alteration::Natural, 4),
        )
        .unwrap();
        let t3 = Event::new(
            event_id(3),
            at(1, 2, 3),
            triplet_eighth,
            piano_note(3, Step::E, Alteration::Natural, 4),
        )
        .unwrap();
        let beat2 = Event::new(
            event_id(4),
            at(1, 1, 1),
            quarter(),
            piano_note(4, Step::F, Alteration::Natural, 4),
        )
        .unwrap();
        assert_eq!(t1.end(), offset(1, 3));
        assert_eq!(t2.end(), offset(2, 3));
        assert_eq!(t3.end(), offset(1, 1));

        let bar1 = Measure::with_time_signature(measure_id(1), TimeSignature::new(2, 4).unwrap());
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [t1, t2, t3, beat2]).unwrap();
        let staff = Staff::new(staff_id(1), [voice]).unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();
        let project = Project::new(
            project_id(),
            Timeline::new([bar1]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();
        assert!(project.diagnostics().is_empty());
        assert_eq!(
            project.measure_gaps(slot(1, 1), measure_id(1)),
            Some(vec![])
        );

        // Overlapping a triplet event is rejected.
        let overlapping = Event::new(
            event_id(5),
            at(1, 1, 4),
            triplet_eighth,
            piano_note(5, Step::G, Alteration::Natural, 4),
        )
        .unwrap();
        let bad_voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [
                Event::new(
                    event_id(1),
                    at(1, 0, 1),
                    triplet_eighth,
                    piano_note(1, Step::C, Alteration::Natural, 4),
                )
                .unwrap(),
                overlapping,
            ],
        )
        .unwrap();
        let bad_part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [bad_voice]).unwrap()],
        )
        .unwrap();
        let err = Project::new(
            project_id(),
            Timeline::new([bar1]).unwrap(),
            Some(Score::new([bad_part]).unwrap()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            StructureError::EventOutOfSequence {
                voice: slot(1, 1),
                previous: event_id(1),
                event: event_id(5),
            }
        );
    }

    #[test]
    fn grace_events_do_not_violate_ordinary_overlap_or_pickup_length_invariants() {
        let four_four = TimeSignature::new(4, 4).unwrap();
        let pickup = Measure::pickup(measure_id(1), quarters(1, 1), four_four).unwrap();

        // Two sequential grace notes at offset 0 (including a notated half-note grace
        // inside a 1-quarter pickup!) plus an ordinary quarter note at offset 0.
        let g1 = GraceEvent::new(
            grace_id(1),
            at(1, 0, 1),
            0,
            GraceKind::Acciaccatura,
            sixteenth(),
            piano_note(10, Step::F, Alteration::Sharp, 4),
        )
        .unwrap();
        let g2 = GraceEvent::new(
            grace_id(2),
            at(1, 0, 1),
            1,
            GraceKind::Appoggiatura,
            half(),
            piano_note(11, Step::G, Alteration::Natural, 4),
        )
        .unwrap();
        let main = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            piano_note(1, Step::A, Alteration::Natural, 4),
        )
        .unwrap();

        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [main])
            .unwrap()
            .with_grace_events([g1, g2])
            .unwrap();
        let staff = Staff::new(staff_id(1), [voice]).unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();

        let project = Project::new(
            project_id(),
            Timeline::new([pickup]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();
        assert!(project.diagnostics().is_empty());

        let graces: Vec<_> = project.describe_grace_notes().collect();
        assert_eq!(graces.len(), 2);
        assert_eq!(graces[0].grace_event, grace_id(1));
        assert_eq!(graces[0].kind, GraceKind::Acciaccatura);
        assert_eq!(graces[0].sequence, 0);
        assert_eq!(
            graces[0].written(),
            Some(pitch(Step::F, Alteration::Sharp, 4))
        );
        assert_eq!(graces[1].grace_event, grace_id(2));
        assert_eq!(graces[1].kind, GraceKind::Appoggiatura);
        assert_eq!(graces[1].sequence, 1);
        assert_eq!(graces[1].written_value, half());
        assert_eq!(
            project.describe_grace_note(note_id(10)),
            Some(graces[0].clone())
        );

        // Ordinary describe_notes still returns only the ordinary note.
        let ordinary: Vec<_> = project.describe_notes().collect();
        assert_eq!(ordinary.len(), 1);
        assert_eq!(ordinary[0].note, note_id(1));

        // Duplicate (position, sequence) is rejected.
        let dup_seq = GraceEvent::new(
            grace_id(3),
            at(1, 0, 1),
            0,
            GraceKind::Acciaccatura,
            sixteenth(),
            piano_note(12, Step::B, Alteration::Natural, 4),
        )
        .unwrap();
        let bad_voice = Voice::new(VoiceNumber::new(1).unwrap(), [])
            .unwrap()
            .with_grace_events([
                GraceEvent::new(
                    grace_id(1),
                    at(1, 0, 1),
                    0,
                    GraceKind::Acciaccatura,
                    sixteenth(),
                    piano_note(10, Step::F, Alteration::Sharp, 4),
                )
                .unwrap(),
                dup_seq,
            ])
            .unwrap();
        let bad_part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [bad_voice]).unwrap()],
        )
        .unwrap();
        let err = Project::new(
            project_id(),
            Timeline::new([pickup]).unwrap(),
            Some(Score::new([bad_part]).unwrap()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            StructureError::DuplicateGracePosition {
                voice: slot(1, 1),
                position: at(1, 0, 1),
                sequence: 0,
            }
        );

        // Out-of-measure grace position is rejected.
        let past_end = GraceEvent::new(
            grace_id(4),
            at(1, 3, 2),
            0,
            GraceKind::Acciaccatura,
            sixteenth(),
            piano_note(13, Step::B, Alteration::Natural, 4),
        )
        .unwrap();
        let oob_voice = Voice::new(VoiceNumber::new(1).unwrap(), [])
            .unwrap()
            .with_grace_events([past_end])
            .unwrap();
        let oob_part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [oob_voice]).unwrap()],
        )
        .unwrap();
        let err = Project::new(
            project_id(),
            Timeline::new([pickup]).unwrap(),
            Some(Score::new([oob_part]).unwrap()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            StructureError::GraceOutOfMeasure {
                grace: grace_id(4),
                position: at(1, 3, 2),
                measure_length: quarters(1, 1),
            }
        );
    }
}

mod staff_markings {
    use super::*;

    #[test]
    fn clefs_transposed_keys_and_dynamics_resolve_by_staff_voice_and_position() {
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let m2 = Measure::new(measure_id(2), quarters(4, 1));
        let m3 = Measure::new(measure_id(3), quarters(4, 1));

        // Concert G major (+1) in bar 1, concert D major (+2) in bar 3.
        let concert_g = KeySignature::new(1).unwrap();
        let concert_d = KeySignature::new(2).unwrap();

        // Piano RH: Treble in bar 1, Bass at beat 3 of bar 2; mf on bar 1 beat 1 (staff),
        // ff on bar 2 beat 1 (voice 2 only).
        let rh = Staff::new(
            staff_id(1),
            [
                Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap(),
                Voice::new(VoiceNumber::new(2).unwrap(), []).unwrap(),
            ],
        )
        .unwrap()
        .with_clefs([
            ClefChange::new(at(1, 0, 1), Clef::Treble),
            ClefChange::new(at(2, 2, 1), Clef::Bass),
        ])
        .unwrap()
        .with_key_changes([
            KeyChange::new(measure_id(1), concert_g),
            KeyChange::new(measure_id(3), concert_d),
        ])
        .unwrap()
        .with_dynamics([
            DynamicMark::staff(at(1, 0, 1), Dynamic::Mf),
            DynamicMark::voice(at(2, 0, 1), VoiceNumber::new(2).unwrap(), Dynamic::Ff),
        ])
        .unwrap();
        let piano = Part::new(part_id(1), InstrumentAssignment::piano(), [rh]).unwrap();

        // B-flat clarinet: written A major (+3) in bar 1 -> concert G major (+1);
        // written E major (+4) in bar 3 -> concert D major (+2).
        let cl_k1 =
            KeyChange::from_concert(measure_id(1), concert_g, Transposition::B_FLAT).unwrap();
        let cl_k3 =
            KeyChange::from_concert(measure_id(3), concert_d, Transposition::B_FLAT).unwrap();
        assert_eq!(cl_k1.written(), KeySignature::new(3).unwrap());
        assert_eq!(cl_k3.written(), KeySignature::new(4).unwrap());
        let cl_staff = Staff::new(
            staff_id(2),
            [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
        )
        .unwrap()
        .with_clefs([ClefChange::new(at(1, 0, 1), Clef::Treble)])
        .unwrap()
        .with_key_changes([cl_k1, cl_k3])
        .unwrap();
        let clarinet = Part::new(
            part_id(2),
            InstrumentAssignment::b_flat_clarinet(),
            [cl_staff],
        )
        .unwrap();

        let project = Project::new(
            project_id(),
            Timeline::new([m1, m2, m3]).unwrap(),
            Some(Score::new([piano, clarinet]).unwrap()),
        )
        .unwrap();

        // Clef queries across mid-bar change.
        assert_eq!(
            project.clef_at(staff_id(1), at(1, 0, 1)),
            Some(Clef::Treble)
        );
        assert_eq!(
            project.clef_at(staff_id(1), at(2, 1, 1)),
            Some(Clef::Treble)
        );
        assert_eq!(project.clef_at(staff_id(1), at(2, 2, 1)), Some(Clef::Bass));
        assert_eq!(project.clef_at(staff_id(1), at(3, 0, 1)), Some(Clef::Bass));

        // Written vs concert key queries.
        assert_eq!(
            project.written_key_at(staff_id(1), measure_id(2)),
            Some(concert_g)
        );
        assert_eq!(
            project.concert_key_at(staff_id(1), measure_id(2)),
            Some(concert_g)
        );
        assert_eq!(
            project.written_key_at(staff_id(2), measure_id(2)),
            Some(KeySignature::new(3).unwrap())
        );
        assert_eq!(
            project.concert_key_at(staff_id(2), measure_id(2)),
            Some(concert_g)
        );
        assert_eq!(
            project.written_key_at(staff_id(2), measure_id(3)),
            Some(KeySignature::new(4).unwrap())
        );
        assert_eq!(
            project.concert_key_at(staff_id(2), measure_id(3)),
            Some(concert_d)
        );

        // Dynamics: voice 1 stays mf, voice 2 becomes ff in bar 2.
        assert_eq!(
            project.dynamic_at(slot(1, 1), at(1, 2, 1)),
            Some(Dynamic::Mf)
        );
        assert_eq!(
            project.dynamic_at(slot(1, 1), at(2, 3, 1)),
            Some(Dynamic::Mf)
        );
        assert_eq!(
            project.dynamic_at(slot(1, 2), at(1, 2, 1)),
            Some(Dynamic::Mf)
        );
        assert_eq!(
            project.dynamic_at(slot(1, 2), at(2, 0, 1)),
            Some(Dynamic::Ff)
        );
    }

    #[test]
    fn percussion_parts_reject_key_signatures_and_pitched_clefs() {
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let kit = librecompose_project_core::PercussionKit::new([
            librecompose_project_core::PercussionSound::new(
                librecompose_project_core::PercussionSoundId::new(1).unwrap(),
                "Kick",
                Some(36),
            )
            .unwrap(),
        ])
        .unwrap();

        let bad_key_staff = Staff::new(staff_id(1), [])
            .unwrap()
            .with_key_changes([KeyChange::new(measure_id(1), KeySignature::new(0).unwrap())])
            .unwrap();
        let bad_key_part = Part::new(
            part_id(1),
            InstrumentAssignment::percussion_kit(kit.clone()),
            [bad_key_staff],
        )
        .unwrap();
        let err = Project::new(
            project_id(),
            Timeline::new([m1]).unwrap(),
            Some(Score::new([bad_key_part]).unwrap()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            StructureError::KeySignatureOnPercussion {
                part: part_id(1),
                staff: staff_id(1),
            }
        );

        let bad_clef_staff = Staff::new(staff_id(1), [])
            .unwrap()
            .with_clefs([ClefChange::new(at(1, 0, 1), Clef::Treble)])
            .unwrap();
        let bad_clef_part = Part::new(
            part_id(1),
            InstrumentAssignment::percussion_kit(kit),
            [bad_clef_staff],
        )
        .unwrap();
        let err = Project::new(
            project_id(),
            Timeline::new([m1]).unwrap(),
            Some(Score::new([bad_clef_part]).unwrap()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            StructureError::ClefOnWrongInstrument {
                part: part_id(1),
                staff: staff_id(1),
                clef: Clef::Treble,
            }
        );
    }
}

mod ties_and_repeats {
    use super::*;
    use librecompose_project_core::{RepeatSection, RepeatSectionKind};

    #[test]
    fn form_limit_description_does_not_assume_default_cap() {
        let grid = |bars| {
            let measures = (1..=bars)
                .map(|id| Measure::with_time_signature(measure_id(id), TimeSignature::COMMON_TIME));
            Timeline::new(measures).unwrap()
        };
        let repeat = RepeatSection {
            start: measure_id(1),
            kind: RepeatSectionKind::Counted {
                end: measure_id(16),
                times: RepeatCount::new(255).unwrap(),
            },
        };
        let stored_limit = Timeline::MAX_STORED_REPEAT_OCCURRENCES;
        // 16 bars played 255 times, followed by 16 bars played once.
        let exact = grid(32)
            .with_repeat_sections_limit(&[repeat], stored_limit)
            .unwrap();
        assert_eq!(exact.form().len(), 4_096);
        let stored_error = grid(33)
            .with_repeat_sections_limit(&[repeat], stored_limit)
            .unwrap_err();
        assert_eq!(stored_error, StructureError::FormTooLong);

        let exact = grid(1)
            .with_form(std::iter::repeat_n(measure_id(1), 65_536))
            .unwrap();
        assert_eq!(exact.form().len(), 65_536);
        let default_error = grid(1)
            .with_form(std::iter::repeat_n(measure_id(1), 65_537))
            .unwrap_err();
        assert_eq!(default_error, StructureError::FormTooLong);

        assert_eq!(stored_error.to_string(), "the form exceeds its entry limit");
        assert_eq!(
            default_error.to_string(),
            "the form exceeds its entry limit"
        );
    }

    #[test]
    fn branching_ties_across_endings_keep_one_source_note_and_suppress_continuation_attacks() {
        // Explicit form: [M1, M2 (ending 1), M1, M3 (ending 2)].
        // M1 beat 4 has ONE note n1 (E4), tied into M2 beat 1 (n2, E4) on pass 1
        // and into M3 beat 1 (n3, E4) on pass 2.
        // Also an intra-bar enharmonic tie in M3: C#4 (n4) at beat 2 -> Db4 (n5) at beat 3.
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let m2 = Measure::new(measure_id(2), quarters(4, 1));
        let m3 = Measure::new(measure_id(3), quarters(4, 1));

        let markers = [
            RepeatMarker::new(
                measure_id(1),
                BarlineStart::RepeatStart,
                BarlineEnd::Normal,
                None,
            ),
            RepeatMarker::new(
                measure_id(2),
                BarlineStart::Normal,
                BarlineEnd::RepeatEnd {
                    times: RepeatCount::TWICE,
                },
                Some(Ending::new([1]).unwrap()),
            ),
            RepeatMarker::new(
                measure_id(3),
                BarlineStart::Normal,
                BarlineEnd::Normal,
                Some(Ending::new([2]).unwrap()),
            ),
        ];

        let timeline = Timeline::new([m1, m2, m3])
            .unwrap()
            .with_form([measure_id(1), measure_id(2), measure_id(1), measure_id(3)])
            .unwrap()
            .with_repeat_markers(markers)
            .unwrap();
        assert_eq!(timeline.repeat_markers().len(), 3);
        assert_eq!(
            timeline
                .repeat_marker(measure_id(2))
                .and_then(|m| m.ending())
                .map(Ending::passes),
            Some(&[1u8][..])
        );

        let e_m1 = Event::new(
            event_id(1),
            at(1, 3, 1),
            quarter(),
            piano_note(1, Step::E, Alteration::Natural, 4),
        )
        .unwrap();
        let e_m2 = Event::new(
            event_id(2),
            at(2, 0, 1),
            quarter(),
            piano_note(2, Step::E, Alteration::Natural, 4),
        )
        .unwrap();
        let e_m3_a = Event::new(
            event_id(3),
            at(3, 0, 1),
            quarter(),
            piano_note(3, Step::E, Alteration::Natural, 4),
        )
        .unwrap();
        let e_m3_b = Event::new(
            event_id(4),
            at(3, 1, 1),
            quarter(),
            piano_note(4, Step::C, Alteration::Sharp, 4),
        )
        .unwrap();
        let e_m3_c = Event::new(
            event_id(5),
            at(3, 2, 1),
            quarter(),
            piano_note(5, Step::D, Alteration::Flat, 4),
        )
        .unwrap();

        let voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [e_m1, e_m2, e_m3_a, e_m3_b, e_m3_c],
        )
        .unwrap();
        let staff = Staff::new(staff_id(1), [voice]).unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();
        let score = Score::new([part])
            .unwrap()
            .with_ties([
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(1), note_id(3)),
                Tie::new(note_id(4), note_id(5)),
            ])
            .unwrap();

        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        // Check branching destinations from the single source NoteId n1.
        assert_eq!(
            project.tie_destination(note_id(1), occ(1, 1)),
            Some((note_id(2), occ(2, 1)))
        );
        assert_eq!(
            project.tie_destination(note_id(1), occ(1, 2)),
            Some((note_id(3), occ(3, 1)))
        );
        assert_eq!(
            project.tie_continuations().unwrap(),
            vec![
                TieContinuation {
                    from_note: note_id(1),
                    from_occurrence: occ(1, 1),
                    to_note: note_id(2),
                    to_occurrence: occ(2, 1),
                },
                TieContinuation {
                    from_note: note_id(1),
                    from_occurrence: occ(1, 2),
                    to_note: note_id(3),
                    to_occurrence: occ(3, 1),
                },
                TieContinuation {
                    from_note: note_id(4),
                    from_occurrence: occ(3, 1),
                    to_note: note_id(5),
                    to_occurrence: occ(3, 1),
                },
            ]
        );

        // Playback attacks:
        // - n1 attacks on (M1, pass 1) at quarter 3 and (M1, pass 2) at quarter 11
        // - n2 suppressed on (M2, pass 1)
        // - n3 suppressed on (M3, pass 1)
        // - n4 attacks on (M3, pass 1) at quarter 13
        // - n5 suppressed on (M3, pass 1)
        // Total = 3 attacks (not 6).
        assert_eq!(project.playback_entries(), Some(3));
        let playback = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
        assert!(playback.unplaced().is_empty());
        let attacks: Vec<(NoteId, Occurrence, PerformancePosition)> = playback
            .events()
            .iter()
            .map(|e| match e {
                PlaybackEvent::Attack {
                    note,
                    occurrence,
                    position,
                    ..
                } => (*note, *occurrence, *position),
                other => panic!("expected Attack, got {other:?}"),
            })
            .collect();
        assert_eq!(
            attacks,
            vec![
                (note_id(1), occ(1, 1), PerformancePosition::new(int(3))),
                (note_id(1), occ(1, 2), PerformancePosition::new(int(11))),
                (note_id(4), occ(3, 1), PerformancePosition::new(int(13))),
            ]
        );
    }

    #[test]
    fn repeat_back_tie_attacks_on_first_pass_and_continues_on_second_pass() {
        // Form [M1, M2, M1, M2]. M2 beat 4 (n2) ties back into M1 beat 1 (n1).
        // Pass 1 of M1: n1 ATTACKS (quarter 0).
        // Pass 1 of M2: n2 attacks (quarter 7) and ties into Pass 2 of M1.
        // Pass 2 of M1: n1 is SUPPRESSED (tie continuation from M2 pass 1).
        // Pass 2 of M2: n2 attacks (quarter 15).
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let m2 = Measure::new(measure_id(2), quarters(4, 1));
        let timeline = Timeline::new([m1, m2])
            .unwrap()
            .with_form([measure_id(1), measure_id(2), measure_id(1), measure_id(2)])
            .unwrap();

        let e1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            piano_note(1, Step::A, Alteration::Natural, 4),
        )
        .unwrap();
        let e2 = Event::new(
            event_id(2),
            at(2, 3, 1),
            quarter(),
            piano_note(2, Step::A, Alteration::Natural, 4),
        )
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [e1, e2]).unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [voice]).unwrap()],
        )
        .unwrap();
        let score = Score::new([part])
            .unwrap()
            .with_ties([Tie::new(note_id(2), note_id(1))])
            .unwrap();
        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        assert!(!project.is_tie_continuation(note_id(1), occ(1, 1)));
        assert!(project.is_tie_continuation(note_id(1), occ(1, 2)));
        assert_eq!(project.playback_entries(), Some(3));
        let playback = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
        assert_eq!(playback.events().len(), 3);
    }

    #[test]
    fn invalid_ties_are_rejected_explicitly() {
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let m2 = Measure::new(measure_id(2), quarters(4, 1));
        let timeline = Timeline::new([m1, m2]).unwrap();

        let e1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            fretted_note(1, Step::E, Alteration::Natural, 4, 1, 0),
        )
        .unwrap();
        let e2 = Event::new(
            event_id(2),
            at(1, 1, 1),
            quarter(),
            fretted_note(2, Step::F, Alteration::Natural, 4, 1, 1),
        )
        .unwrap();
        let e3 = Event::new(
            event_id(3),
            at(1, 2, 1),
            quarter(),
            fretted_note(3, Step::E, Alteration::Natural, 4, 1, 0),
        )
        .unwrap();
        let v1 = Voice::new(VoiceNumber::new(1).unwrap(), [e1, e2, e3]).unwrap();
        let v2 = Voice::new(
            VoiceNumber::new(2).unwrap(),
            [Event::new(
                event_id(4),
                at(1, 1, 1),
                quarter(),
                fretted_note(4, Step::E, Alteration::Natural, 4, 2, 5),
            )
            .unwrap()],
        )
        .unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::standard_guitar(librecompose_project_core::Capo::NONE).unwrap(),
            [Staff::new(staff_id(1), [v1, v2]).unwrap()],
        )
        .unwrap();

        let build = |tie: Tie| {
            Project::new(
                project_id(),
                timeline.clone(),
                Some(
                    Score::new([part.clone()])
                        .unwrap()
                        .with_ties([tie])
                        .unwrap(),
                ),
            )
        };

        // Self-tie.
        assert_eq!(
            build(Tie::new(note_id(1), note_id(1))).unwrap_err(),
            StructureError::SelfTie(note_id(1))
        );
        // Pitch mismatch (E4 -> F4).
        assert_eq!(
            build(Tie::new(note_id(1), note_id(2))).unwrap_err(),
            StructureError::TiePitchMismatch {
                from: note_id(1),
                to: note_id(2),
            }
        );
        // Cross-voice tie (voice 1 -> voice 2).
        assert_eq!(
            build(Tie::new(note_id(1), note_id(4))).unwrap_err(),
            StructureError::CrossVoiceTie {
                from: note_id(1),
                to: note_id(4),
            }
        );
        // Non-adjacent tie in same voice (beat 1 -> beat 3, skipping beat 2).
        assert_eq!(
            build(Tie::new(note_id(1), note_id(3))).unwrap_err(),
            StructureError::InvalidTieAdjacency {
                from: note_id(1),
                to: note_id(3),
            }
        );
        // Unknown note.
        assert_eq!(
            build(Tie::new(note_id(1), note_id(99))).unwrap_err(),
            StructureError::UnknownTieNote(note_id(99))
        );

        // Duplicate tie and percussion tie are also rejected.
        let e_a = Event::new(
            event_id(10),
            at(1, 0, 1),
            quarter(),
            piano_note(10, Step::C, Alteration::Natural, 4),
        )
        .unwrap();
        let e_b = Event::new(
            event_id(11),
            at(1, 1, 1),
            quarter(),
            piano_note(11, Step::C, Alteration::Natural, 4),
        )
        .unwrap();
        let p = Part::new(
            part_id(2),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(2),
                [Voice::new(VoiceNumber::new(1).unwrap(), [e_a, e_b]).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let dup_tie = Project::new(
            project_id(),
            timeline.clone(),
            Some(
                Score::new([p])
                    .unwrap()
                    .with_ties([
                        Tie::new(note_id(10), note_id(11)),
                        Tie::new(note_id(10), note_id(11)),
                    ])
                    .unwrap(),
            ),
        )
        .unwrap_err();
        assert_eq!(
            dup_tie,
            StructureError::DuplicateTie {
                from: note_id(10),
                to: note_id(11),
            }
        );

        let kick_id = librecompose_project_core::PercussionSoundId::new(1).unwrap();
        let kit = librecompose_project_core::PercussionKit::new([
            librecompose_project_core::PercussionSound::new(kick_id, "Kick", Some(36)).unwrap(),
        ])
        .unwrap();
        let d1 = Event::new(
            event_id(20),
            at(1, 0, 1),
            quarter(),
            Note::percussion(note_id(20), kick_id),
        )
        .unwrap();
        let d2 = Event::new(
            event_id(21),
            at(1, 1, 1),
            quarter(),
            Note::percussion(note_id(21), kick_id),
        )
        .unwrap();
        let drums = Part::new(
            part_id(3),
            InstrumentAssignment::percussion_kit(kit),
            [Staff::new(
                staff_id(3),
                [Voice::new(VoiceNumber::new(1).unwrap(), [d1, d2]).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let perc_tie = Project::new(
            project_id(),
            timeline,
            Some(
                Score::new([drums])
                    .unwrap()
                    .with_ties([Tie::new(note_id(20), note_id(21))])
                    .unwrap(),
            ),
        )
        .unwrap_err();
        assert_eq!(
            perc_tie,
            StructureError::PercussionTie {
                from: note_id(20),
                to: note_id(21),
            }
        );
    }

    #[test]
    fn bounded_s1_rhythm_and_marking_builders_reject_excess_unread() {
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let timeline = Timeline::new([m1]).unwrap();
        let bpm = TempoMark::quarter(int(120)).unwrap();

        let infinite_tempos = std::iter::repeat(WrittenTempo::new(at(1, 0, 1), bpm));
        assert_eq!(
            timeline.clone().with_written_tempos(infinite_tempos),
            Err(StructureError::TooManyWrittenTempos)
        );

        let infinite_markers = std::iter::repeat(RepeatMarker::new(
            measure_id(1),
            BarlineStart::RepeatStart,
            BarlineEnd::Normal,
            None,
        ));
        assert_eq!(
            timeline.with_repeat_markers(infinite_markers),
            Err(StructureError::TooManyRepeatMarkers)
        );

        let infinite_ties = std::iter::repeat(Tie::new(note_id(1), note_id(2)));
        assert_eq!(
            Score::new([]).unwrap().with_ties(infinite_ties),
            Err(StructureError::TooManyTies)
        );

        let infinite_clefs = std::iter::repeat(ClefChange::new(at(1, 0, 1), Clef::Treble));
        assert_eq!(
            Staff::new(staff_id(1), [])
                .unwrap()
                .with_clefs(infinite_clefs),
            Err(StructureError::TooManyClefs(staff_id(1)))
        );

        let infinite_graces = std::iter::repeat(
            GraceEvent::new(
                grace_id(1),
                at(1, 0, 1),
                0,
                GraceKind::Acciaccatura,
                sixteenth(),
                piano_note(1, Step::C, Alteration::Natural, 4),
            )
            .unwrap(),
        );
        assert_eq!(
            Voice::new(VoiceNumber::new(1).unwrap(), [])
                .unwrap()
                .with_grace_events(infinite_graces),
            Err(StructureError::TooManyGraceEvents(
                VoiceNumber::new(1).unwrap()
            ))
        );
    }
}

mod written_tempos_and_linear_tempo_map {
    use super::*;

    #[test]
    fn bar_relative_written_tempo_moves_with_repeats_while_linear_tempo_and_clip_stay_pinned() {
        // 8 four-quarter bars. Authored written tempo: 120 BPM at bar 1 beat 1,
        // 96 BPM at bar 5 beat 1.
        // Existing linear TempoMap: 120 BPM at origin, 96 BPM at quarter 16.
        // Beat-anchored clip at linear PerformancePosition 16.
        let bars: Vec<Measure> = (1..=8)
            .map(|n| Measure::new(measure_id(n), quarters(4, 1)))
            .collect();
        let bpm_120 = TempoMark::quarter(int(120)).unwrap();
        let bpm_96 = TempoMark::quarter(int(96)).unwrap();

        let linear_tempo = TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, bpm_120),
            TempoChange::new(PerformancePosition::new(int(16)), bpm_96),
        ])
        .unwrap();

        let written_tempos = [
            WrittenTempo::new(at(1, 0, 1), bpm_120),
            WrittenTempo::new(at(5, 0, 1), bpm_96),
        ];

        let straight = Timeline::new(bars.clone())
            .unwrap()
            .with_tempo(linear_tempo.clone())
            .with_written_tempos(written_tempos)
            .unwrap();

        // Straight form [1..8]: bar 5 beat 1 lands at quarter 16, matching linear_tempo.
        assert_eq!(
            straight.written_tempo_occurrences().unwrap(),
            vec![
                (occ(1, 1), PerformancePosition::ORIGIN, bpm_120),
                (occ(5, 1), PerformancePosition::new(int(16)), bpm_96),
            ]
        );
        assert_eq!(straight.compile_written_tempos().unwrap(), linear_tempo);

        // Now insert one repeat of bars 1–2: form = [1, 2, 1, 2, 3, 4, 5, 6, 7, 8].
        let repeated = straight
            .with_form([
                measure_id(1),
                measure_id(2),
                measure_id(1),
                measure_id(2),
                measure_id(3),
                measure_id(4),
                measure_id(5),
                measure_id(6),
                measure_id(7),
                measure_id(8),
            ])
            .unwrap();

        // Bar-relative written tempos move with the form:
        // bar 1 pass 1 at 0, bar 1 pass 2 at 8, bar 5 pass 1 at 24!
        assert_eq!(
            repeated.written_tempo_occurrences().unwrap(),
            vec![
                (occ(1, 1), PerformancePosition::ORIGIN, bpm_120),
                (occ(1, 2), PerformancePosition::new(int(8)), bpm_120),
                (occ(5, 1), PerformancePosition::new(int(24)), bpm_96),
            ]
        );
        // Compiled TempoMap from written tempos reflects quarter 24 (and 8).
        let compiled = repeated.compile_written_tempos().unwrap();
        assert_eq!(
            compiled.changes(),
            [
                TempoChange::new(PerformancePosition::ORIGIN, bpm_120),
                TempoChange::new(PerformancePosition::new(int(8)), bpm_120),
                TempoChange::new(PerformancePosition::new(int(24)), bpm_96),
            ]
        );

        // Meanwhile, the existing linear TempoMap and beat-anchored clip at quarter 16 stay
        // pinned at quarter 16 (8.0 seconds = frame 384_000 at 48 kHz) without silent mutation.
        let rate = SampleRate::new(48_000).unwrap();
        let source = Source::new(SourceId::new(1).unwrap(), rate, 48_000).unwrap();
        let clip = Clip::new(
            ClipId::new(1).unwrap(),
            source.id(),
            SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
            Anchor::Beat(PerformancePosition::new(int(16))),
        );
        let media = Media::new(
            [source],
            [Track::new(TrackId::new(1).unwrap(), [clip]).unwrap()],
        )
        .unwrap();
        let project = Project::with_media(project_id(), repeated, None, media).unwrap();
        let playback = project.playback(rate).unwrap();
        assert_eq!(
            playback.events(),
            [PlaybackEvent::Clip {
                track: TrackId::new(1).unwrap(),
                clip: ClipId::new(1).unwrap(),
                source: SourceId::new(1).unwrap(),
                range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
                start: OutputFrame::new(384_000),
                end: OutputFrame::new(432_000),
            }]
        );
    }

    #[test]
    fn written_tempo_expansion_reports_overflow_and_max_changes_instead_of_dropping() {
        // M1 has length 1 / (3*5*7*11*13*17*19*23*29*31*37*41*43*47) which fits u64,
        // so adding offset 1/61 in M2 overflows u64 denominator.
        let prod: u64 = 3 * 5 * 7 * 11 * 13 * 17 * 19 * 23 * 29 * 31 * 37 * 41 * 43 * 47;
        let m1 = Measure::new(
            measure_id(1),
            OrdinaryLength::new(Rational::new(1, prod).unwrap()).unwrap(),
        );
        let m2 = Measure::new(measure_id(2), quarters(1, 1));
        let mark = TempoMark::quarter(int(96)).unwrap();
        let timeline = Timeline::new([m1, m2])
            .unwrap()
            .with_written_tempos([WrittenTempo::new(
                MeasurePosition::new(
                    measure_id(2),
                    LocalOffset::new(Rational::new(1, 61).unwrap()).unwrap(),
                ),
                mark,
            )])
            .unwrap();

        assert_eq!(
            timeline.written_tempo_occurrences(),
            Err(TempoError::ArithmeticOverflow)
        );
        assert_eq!(
            timeline.compile_written_tempos(),
            Err(TempoError::ArithmeticOverflow)
        );

        // Repeating 100 written tempos across 700 passes exceeds TempoMap::MAX_CHANGES
        // and fails cleanly before allocating 70_000 items.
        let wide = Measure::new(measure_id(10), quarters(100, 1));
        let marks = (0..100i64).map(|i| {
            WrittenTempo::new(
                MeasurePosition::new(
                    measure_id(10),
                    LocalOffset::new(Rational::new(i, 1).unwrap()).unwrap(),
                ),
                mark,
            )
        });
        let repeated = Timeline::new([wide])
            .unwrap()
            .with_form(std::iter::repeat_n(measure_id(10), 700))
            .unwrap()
            .with_written_tempos(marks)
            .unwrap();
        assert_eq!(
            repeated.written_tempo_occurrences(),
            Err(TempoError::TooManyChanges)
        );
        assert_eq!(
            repeated.compile_written_tempos(),
            Err(TempoError::TooManyChanges)
        );
    }
}

mod review_regression_probes {
    use super::*;

    #[test]
    fn high_repeat_tied_chain_stays_bounded_in_playback_and_single_note_queries() {
        // 500 tied quarter notes in one 500-quarter measure plus a repeat-back tie
        // from n499 -> n0, repeated Timeline::MAX_OCCURRENCES (65_536) times.
        // Only n0 on pass 1 attacks; all other 32,767,999 attacks are tie continuations.
        const COUNT: usize = 500;
        let m1 = Measure::new(measure_id(1), quarters(COUNT as i64, 1));
        let timeline = Timeline::new([m1])
            .unwrap()
            .with_form(std::iter::repeat_n(
                measure_id(1),
                Timeline::MAX_OCCURRENCES,
            ))
            .unwrap();
        let events: Vec<Event> = (0..COUNT)
            .map(|i| {
                Event::new(
                    event_id((i + 1) as u128),
                    at(1, i as i64, 1),
                    quarter(),
                    piano_note((i + 1) as u128, Step::C, Alteration::Natural, 4),
                )
                .unwrap()
            })
            .collect();
        let mut ties: Vec<Tie> = (0..COUNT - 1)
            .map(|i| Tie::new(note_id((i + 1) as u128), note_id((i + 2) as u128)))
            .collect();
        ties.push(Tie::new(note_id(COUNT as u128), note_id(1)));

        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [voice]).unwrap()],
        )
        .unwrap();
        let score = Score::new([part]).unwrap().with_ties(ties).unwrap();
        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        assert_eq!(project.playback_entries(), Some(1));
        // Full tie_continuations() exceeds Playback::MAX_ENTRIES and refuses cleanly without OOM.
        let expected_continuations = (COUNT as u64) * (Timeline::MAX_OCCURRENCES as u64) - 1;
        assert!(expected_continuations > Playback::MAX_ENTRIES);
        assert_eq!(
            project.tie_continuations(),
            Err(PlaybackError::TooManyEntries {
                entries: Some(expected_continuations),
            })
        );
        // Single-note queries resolve directly without full expansion.
        assert_eq!(
            project.tie_destination(note_id(1), occ(1, 1)),
            Some((note_id(2), occ(1, 1)))
        );
        assert_eq!(
            project.tie_destination(note_id(COUNT as u128), occ(1, 1)),
            Some((note_id(1), occ(1, 2)))
        );
        assert_eq!(
            project.tie_destination(
                note_id(COUNT as u128),
                occ(1, Timeline::MAX_OCCURRENCES as u32)
            ),
            None
        );
        assert!(!project.is_tie_continuation(note_id(1), occ(1, 1)));
        assert!(project.is_tie_continuation(note_id(1), occ(1, 2)));
        assert!(project.is_tie_continuation(note_id(2), occ(1, 1)));

        // Playback emits exactly the 1 initial attack cleanly without OOM.
        let playback = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
        assert!(playback.unplaced().is_empty());
        assert_eq!(
            playback.events(),
            [PlaybackEvent::Attack {
                note: note_id(1),
                event: event_id(1),
                occurrence: occ(1, 1),
                position: PerformancePosition::ORIGIN,
                frame: OutputFrame::new(0),
            }]
        );
    }

    #[test]
    fn cross_bar_tie_playback_preserves_pass_order_across_multiple_unsuppressed_predecessors() {
        // Form: [M1, M2, M3, M2, M4, M2].
        // M1 beat 4 ties into M2 beat 1 -> pass 1 of M2 is suppressed, passes 2 (after M3)
        // and 3 (after M4) both attack in pass order [2, 3], even at 1 Hz where both
        // can share the same rounded frame at high tempo.
        let m1 = Measure::new(measure_id(1), quarters(1, 1));
        let m2 = Measure::new(measure_id(2), quarters(1, 1));
        let m3 = Measure::new(measure_id(3), quarters(1, 1));
        let m4 = Measure::new(measure_id(4), quarters(1, 1));
        let fast = TempoMap::new([TempoChange::new(
            PerformancePosition::ORIGIN,
            TempoMark::quarter(int(10_000)).unwrap(),
        )])
        .unwrap();
        let timeline = Timeline::new([m1, m2, m3, m4])
            .unwrap()
            .with_form([
                measure_id(1),
                measure_id(2),
                measure_id(3),
                measure_id(2),
                measure_id(4),
                measure_id(2),
            ])
            .unwrap()
            .with_tempo(fast);
        let e1 = Event::new(
            event_id(1),
            at(1, 0, 1),
            quarter(),
            piano_note(1, Step::A, Alteration::Natural, 4),
        )
        .unwrap();
        let e2 = Event::new(
            event_id(2),
            at(2, 0, 1),
            quarter(),
            piano_note(2, Step::A, Alteration::Natural, 4),
        )
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), [e1, e2]).unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [voice]).unwrap()],
        )
        .unwrap();
        let score = Score::new([part])
            .unwrap()
            .with_ties([Tie::new(note_id(1), note_id(2))])
            .unwrap();
        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        assert_eq!(project.playback_entries(), Some(3));
        let playback = project.playback(SampleRate::new(1).unwrap()).unwrap();
        let n2_passes: Vec<u32> = playback
            .events()
            .iter()
            .filter_map(|e| match e {
                PlaybackEvent::Attack {
                    note, occurrence, ..
                } if *note == note_id(2) => Some(occurrence.pass()),
                _ => None,
            })
            .collect();
        assert_eq!(n2_passes, vec![2, 3]);
    }

    #[test]
    fn clef_at_and_dynamic_at_reject_out_of_measure_offsets() {
        let m1 = Measure::new(measure_id(1), quarters(4, 1));
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
        let staff = Staff::new(staff_id(1), [voice])
            .unwrap()
            .with_clefs([ClefChange::new(at(1, 0, 1), Clef::Treble)])
            .unwrap()
            .with_dynamics([DynamicMark::new(at(1, 0, 1), None, Dynamic::Mf)])
            .unwrap();
        let part = Part::new(part_id(1), InstrumentAssignment::piano(), [staff]).unwrap();
        let project = Project::new(
            project_id(),
            Timeline::new([m1]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();

        // In-measure and end-of-bar positions resolve cleanly.
        assert_eq!(
            project.clef_at(staff_id(1), at(1, 4, 1)),
            Some(Clef::Treble)
        );
        assert_eq!(
            project.dynamic_at(slot(1, 1), at(1, 4, 1)),
            Some(Dynamic::Mf)
        );
        // Past-end positions return None.
        assert_eq!(project.clef_at(staff_id(1), at(1, 100, 1)), None);
        assert_eq!(project.dynamic_at(slot(1, 1), at(1, 100, 1)), None);
    }

    #[test]
    fn incomplete_voice_reports_none_filled_on_rational_overflow_without_silent_truncation() {
        // 16 non-contiguous prime-tuplet rests (1/3, 1/5, ..., 1/59) at integer beats 0..16
        // in a 16/4 metered bar. Their exact rational sum has denominator > u64::MAX.
        let primes: [u16; 16] = [3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59];
        let meter = TimeSignature::new(16, 4).unwrap();
        let m1 = Measure::with_time_signature(measure_id(1), meter);
        let events: Vec<Event> = primes
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let value = WrittenValue::with_tuplet(
                    NoteValue::Quarter,
                    0,
                    TupletRatio::new(p, 1).unwrap(),
                )
                .unwrap();
                Event::rest(event_id((i + 1) as u128), at(1, i as i64, 1), value).unwrap()
            })
            .collect();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [voice]).unwrap()],
        )
        .unwrap();
        let project = Project::new(
            project_id(),
            Timeline::new([m1]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();

        assert_eq!(
            project.diagnostics(),
            [Diagnostic::IncompleteVoice {
                voice: slot(1, 1),
                measure: measure_id(1),
                filled: None,
                expected: quarters(16, 1),
            }]
        );
    }
}
