//! Public structural validation when rebuilding a project from stored facts.
use librecompose_project_core::*;

fn bar(n: u128) -> MeasureId {
    MeasureId::new(n).unwrap()
}
fn at(b: u128, q: i64) -> MeasurePosition {
    MeasurePosition::new(
        bar(b),
        LocalOffset::new(Rational::new(q, 1).unwrap()).unwrap(),
    )
}
fn v(n: u8) -> VoiceNumber {
    VoiceNumber::new(n).unwrap()
}
fn sid() -> StaffId {
    StaffId::new(1).unwrap()
}
fn e4(id: u128, string: u8, fret: u8) -> Note {
    Note::fretted(
        NoteId::new(id).unwrap(),
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
    )
}
fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}
fn build(instrument: InstrumentAssignment, staff: Staff) -> Result<Project, StructureError> {
    let part = Part::new(PartId::new(1).unwrap(), instrument, [staff]).unwrap();
    let grid = Timeline::new(
        [1, 2].map(|n| Measure::with_time_signature(bar(n), TimeSignature::COMMON_TIME)),
    )
    .unwrap();
    Project::new(
        ProjectId::new(1).unwrap(),
        grid,
        Some(Score::new([part]).unwrap()),
    )
}
fn piano(staff: Staff) -> Result<Project, StructureError> {
    build(InstrumentAssignment::piano(), staff)
}
fn blank() -> Staff {
    Staff::new(sid(), [Voice::new(v(1), []).unwrap()]).unwrap()
}

#[test]
fn markings_out_of_order_duplicated_or_out_of_place_are_refused() {
    let clefs = |list: &[(u128, i64)]| {
        piano(
            blank()
                .with_clefs(
                    list.iter()
                        .map(|&(b, q)| ClefChange::new(at(b, q), Clef::Treble)),
                )
                .unwrap(),
        )
    };
    let valid = clefs(&[(1, 0), (1, 2), (2, 0)]).unwrap();
    assert_eq!(valid.clef_at(sid(), at(2, 0)), Some(Clef::Treble));
    assert_eq!(
        clefs(&[(1, 2), (1, 2)]).unwrap_err(),
        StructureError::DuplicateClefChange {
            staff: sid(),
            position: at(1, 2)
        }
    );
    assert_eq!(
        clefs(&[(2, 0), (1, 3)]).unwrap_err(),
        StructureError::ClefOutOfOrder {
            staff: sid(),
            position: at(1, 3)
        }
    );
    assert!(matches!(
        clefs(&[(1, 4)]).unwrap_err(),
        StructureError::MarkingOutOfMeasure { .. }
    ));
    assert_eq!(
        clefs(&[(9, 0)]).unwrap_err(),
        StructureError::UnknownMarkingMeasure(bar(9))
    );
    let g = KeySignature::new(1).unwrap();
    let keys = |list: &[u128]| {
        piano(
            blank()
                .with_key_changes(list.iter().map(|&b| KeyChange::new(bar(b), g)))
                .unwrap(),
        )
    };
    assert_eq!(
        keys(&[1, 2]).unwrap().written_key_at(sid(), bar(2)),
        Some(g)
    );
    assert_eq!(
        keys(&[2, 2]).unwrap_err(),
        StructureError::DuplicateKeyChange {
            staff: sid(),
            measure: bar(2)
        }
    );
    assert_eq!(
        keys(&[2, 1]).unwrap_err(),
        StructureError::KeyChangeOutOfOrder {
            staff: sid(),
            measure: bar(1)
        }
    );
    let dynamics = |list: &[(i64, Option<u8>)]| {
        piano(
            blank()
                .with_dynamics(
                    list.iter()
                        .map(|&(q, voice)| DynamicMark::new(at(1, q), voice.map(v), Dynamic::F)),
                )
                .unwrap(),
        )
    };
    let valid = dynamics(&[(0, None), (0, Some(1)), (1, None)]).unwrap();
    assert_eq!(
        valid.dynamic_at(VoiceSlot::new(sid(), v(1)), at(1, 1)),
        Some(Dynamic::F)
    );
    assert_eq!(
        dynamics(&[(0, Some(1)), (0, Some(1))]).unwrap_err(),
        StructureError::DuplicateDynamic {
            staff: sid(),
            position: at(1, 0),
            voice: Some(v(1))
        }
    );
    assert_eq!(
        dynamics(&[(0, Some(1)), (0, None)]).unwrap_err(),
        StructureError::DynamicOutOfOrder {
            staff: sid(),
            position: at(1, 0)
        }
    );
    assert_eq!(
        dynamics(&[(0, Some(2))]).unwrap_err(),
        StructureError::UnknownDynamicVoice {
            staff: sid(),
            voice: v(2)
        }
    );
}

#[test]
fn grace_events_out_of_order_or_duplicated_are_refused() {
    let grace_in = |measure, id: u128, q, sequence| {
        GraceEvent::new(
            GraceEventId::new(id).unwrap(),
            at(measure, q),
            sequence,
            GraceKind::Acciaccatura,
            quarter(),
            e4(100 + id, 1, 0),
        )
        .unwrap()
    };
    let grace = |id, q, sequence| grace_in(1, id, q, sequence);
    let run = |list: Vec<GraceEvent>| {
        build(
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            Staff::new(
                sid(),
                [Voice::new(v(1), [])
                    .unwrap()
                    .with_grace_events(list)
                    .unwrap()],
            )
            .unwrap(),
        )
    };
    assert!(run(vec![grace(1, 0, 0), grace(2, 0, 1), grace(3, 4, 0)]).is_ok());
    assert_eq!(
        run(vec![grace(1, 0, 1), grace(2, 0, 0)]).unwrap_err(),
        StructureError::GraceOutOfSequence {
            voice: VoiceSlot::new(sid(), v(1)),
            previous: GraceEventId::new(1).unwrap(),
            grace: GraceEventId::new(2).unwrap()
        }
    );
    assert_eq!(
        run(vec![grace(1, 0, 0), grace(1, 1, 0)]).unwrap_err(),
        StructureError::DuplicateGraceEvent(GraceEventId::new(1).unwrap())
    );
    assert_eq!(
        run(vec![grace_in(9, 1, 0, 0)]).unwrap_err(),
        StructureError::MissingGraceMeasure {
            grace: GraceEventId::new(1).unwrap(),
            measure: bar(9)
        }
    );
    assert!(run(vec![grace_in(2, 1, 0, 0)]).is_ok());
}

#[test]
fn track_identities_are_unique() {
    let a = TrackId::new(1).unwrap();
    let b = TrackId::new(2).unwrap();
    let track = |id| Track::new(id, []).unwrap();
    let project = |second| {
        let grid = Timeline::new([Measure::with_time_signature(
            bar(1),
            TimeSignature::COMMON_TIME,
        )])
        .unwrap();
        let media = Media::new([], [track(a), track(second)]).unwrap();
        Project::with_media(ProjectId::new(1).unwrap(), grid, None, media)
    };
    assert!(project(b).is_ok());
    assert_eq!(project(a).unwrap_err(), StructureError::DuplicateTrack(a));
}

#[test]
fn two_written_tempos_cannot_use_the_same_position() {
    let grid = || {
        Timeline::new([Measure::with_time_signature(
            bar(1),
            TimeSignature::COMMON_TIME,
        )])
        .unwrap()
    };
    let tempo = |beat, qpm| {
        WrittenTempo::new(
            at(1, beat),
            TempoMark::quarter(Rational::new(qpm, 1).unwrap()).unwrap(),
        )
    };
    assert!(
        grid()
            .with_written_tempos([tempo(0, 120), tempo(2, 96)])
            .is_ok()
    );
    assert_eq!(
        grid()
            .with_written_tempos([tempo(0, 120), tempo(0, 96)])
            .unwrap_err(),
        StructureError::DuplicateWrittenTempo(at(1, 0))
    );
}
