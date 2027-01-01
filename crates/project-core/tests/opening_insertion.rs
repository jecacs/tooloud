use librecompose_project_core::{
    Action, Clef, ClefChange, Command, CommandError, CommandResult, CommandService,
    InstrumentAssignment, KeyChange, KeySignature, LocalOffset, Measure, MeasureFormPlacement,
    MeasureId, MeasureKind, MeasurePosition, OperationId, OrdinaryLength, Outcome, Part, PartId,
    PerformancePosition, Playability, Project, ProjectId, Rational, Rejection, Request, Score,
    SessionId, Staff, StaffId, StructureError, TempoChange, TempoMap, TempoMark, TimeSignature,
    Timeline, Voice, VoiceNumber, WrittenTempo,
};

fn bar(number: u128) -> MeasureId {
    MeasureId::new(number).unwrap()
}

fn timeline(first: Measure) -> Timeline {
    Timeline::new([
        first,
        Measure::with_time_signature(bar(2), TimeSignature::COMMON_TIME),
        Measure::with_time_signature(bar(3), TimeSignature::COMMON_TIME),
    ])
    .unwrap()
}

fn ordinary_timeline() -> Timeline {
    timeline(Measure::with_time_signature(
        bar(1),
        TimeSignature::COMMON_TIME,
    ))
}

fn at_start(measure: MeasureId) -> MeasurePosition {
    MeasurePosition::new(measure, LocalOffset::ZERO)
}

fn staff(number: u128) -> Staff {
    Staff::new(
        StaffId::new(number).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap()
    .with_clefs([ClefChange::new(at_start(bar(1)), Clef::Bass)])
    .unwrap()
}

fn project(timeline: Timeline, staves: impl IntoIterator<Item = Staff>) -> Project {
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::piano(),
        staves,
    )
    .unwrap();
    Project::new(
        ProjectId::new(1).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn action(form: MeasureFormPlacement, meter: TimeSignature) -> Action {
    Action::Edit {
        commands: vec![Command::InsertMeasure {
            before: Some(bar(1)),
            length: meter.nominal_length(),
            time_signature: Some(meter),
            kind: MeasureKind::Regular,
            form,
        }],
        playability: Playability::Report,
    }
}

fn inserted(outcome: Outcome) -> MeasureId {
    let Outcome::Edited { results, .. } = outcome else {
        panic!("{outcome:?}")
    };
    let [CommandResult::MeasureInserted { measure }] = results.as_slice() else {
        panic!("{results:?}")
    };
    *measure
}

fn reject_then_insert(project: Project, reason: Rejection) -> Project {
    let mut service = CommandService::open(project.clone(), SessionId::new(1).unwrap());
    let request = Request {
        project: project.id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(1).unwrap(),
        action: action(
            MeasureFormPlacement::InFormWithOpeningContext,
            TimeSignature::COMMON_TIME,
        ),
    };
    assert_eq!(
        service.submit(request.clone()),
        Err(CommandError::Rejected { command: 0, reason }),
    );
    assert_eq!(service.snapshot(), &project);
    assert_eq!(service.revision(), project.revision());
    assert_eq!(
        service.snapshot().identity_watermark(),
        project.identity_watermark()
    );
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 0);

    let corrected = Request {
        action: action(MeasureFormPlacement::InForm, TimeSignature::COMMON_TIME),
        ..request
    };
    let accepted = service.submit(corrected.clone()).unwrap();
    assert_eq!(service.submit(corrected).unwrap(), accepted);
    assert_eq!(service.undo_stack().len(), 1);
    service.close()
}

#[test]
fn reordered_performance_refuses_opening_context_and_allows_ordinary_in_form() {
    let reordered = ordinary_timeline()
        .with_form([bar(2), bar(1), bar(3)])
        .unwrap();
    let result = reject_then_insert(
        project(reordered, [staff(1)]),
        Rejection::InvalidOpeningInsertion,
    );
    let new = result.timeline().measures()[0].id();
    assert_eq!(
        result.timeline().form().collect::<Vec<_>>(),
        [bar(2), new, bar(1), bar(3)]
    );
}

#[test]
fn a_pickup_cannot_supply_opening_context() {
    let pickup = Measure::pickup(
        bar(1),
        OrdinaryLength::new(Rational::new(1, 1).unwrap()).unwrap(),
        TimeSignature::COMMON_TIME,
    )
    .unwrap();
    reject_then_insert(
        project(timeline(pickup), [staff(1)]),
        Rejection::InvalidOpeningInsertion,
    );
}

#[test]
fn authored_written_tempo_refuses_opening_insertion() {
    let authored = ordinary_timeline()
        .with_written_tempos([WrittenTempo::new(
            at_start(bar(1)),
            TempoMark::quarter(Rational::new(96, 1).unwrap()).unwrap(),
        )])
        .unwrap();
    reject_then_insert(
        project(authored, [staff(1)]),
        Rejection::InvalidOpeningInsertion,
    );
}

#[test]
fn multiple_performed_tempos_refuse_opening_insertion() {
    let map = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
        TempoChange::new(
            PerformancePosition::new(Rational::new(4, 1).unwrap()),
            TempoMark::quarter(Rational::new(96, 1).unwrap()).unwrap(),
        ),
    ])
    .unwrap();
    reject_then_insert(
        project(ordinary_timeline().with_tempo(map), [staff(1)]),
        Rejection::InvalidOpeningInsertion,
    );
}

#[test]
fn a_complete_meter_outside_the_preset_picker_still_inherits_opening_context() {
    let meter = TimeSignature::new(5, 4).unwrap();
    let project = project(
        timeline(Measure::with_time_signature(bar(1), meter)),
        [staff(1)],
    );
    let mut service = CommandService::open(project, SessionId::new(1).unwrap());
    let receipt = service
        .submit(Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(1).unwrap(),
            action: action(MeasureFormPlacement::InFormWithOpeningContext, meter),
        })
        .unwrap();
    let new = inserted(receipt.outcome);
    assert_eq!(service.snapshot().timeline().form().next(), Some(new));
    assert_eq!(
        service
            .snapshot()
            .timeline()
            .measure(new)
            .unwrap()
            .time_signature(),
        Some(meter)
    );
    for id in [new, bar(1)] {
        assert_eq!(
            service
                .snapshot()
                .clef_at(StaffId::new(1).unwrap(), at_start(id)),
            Some(Clef::Bass)
        );
    }
}

#[test]
fn full_key_mark_list_refuses_the_whole_opening_insertion() {
    let count = Staff::MAX_KEY_CHANGES as u128;
    let grid = Timeline::new(
        (1..=count).map(|id| Measure::with_time_signature(bar(id), TimeSignature::COMMON_TIME)),
    )
    .unwrap();
    let key = KeySignature::new(2).unwrap();
    let full = staff(2)
        .with_key_changes((1..=count).map(|id| KeyChange::new(bar(id), key)))
        .unwrap();
    let project = project(grid, [staff(1), full]);
    let result = reject_then_insert(
        project,
        Rejection::InvalidMarking(Box::new(StructureError::TooManyKeyChanges(
            StaffId::new(2).unwrap(),
        ))),
    );
    let new = result.timeline().measures()[0].id();
    let staves = result.score().unwrap().parts()[0].staves();
    assert_eq!(
        staves[0].clefs(),
        [ClefChange::new(at_start(bar(1)), Clef::Bass)]
    );
    assert_eq!(staves[1].key_changes().len(), Staff::MAX_KEY_CHANGES);
    assert!(
        staves[1]
            .key_changes()
            .iter()
            .all(|change| change.measure() != new)
    );
}
