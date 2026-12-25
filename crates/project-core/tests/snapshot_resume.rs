use librecompose_project_core::{
    Action, Command, CommandResult, CommandService, EventId, InstrumentAssignment, LocalOffset,
    Measure, MeasureId, MeasurePosition, NoteValue, OperationId, OrdinaryLength, Outcome, Part,
    PartId, Playability, Project, ProjectId, Rational, Request, Revision, Score, SessionId, Staff,
    StaffId, Timeline, Voice, VoiceNumber, VoiceSlot, WrittenValue,
};

fn blank() -> Project {
    let four = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
    let timeline =
        Timeline::new([1, 4].map(|id| Measure::new(MeasureId::new(id).unwrap(), four))).unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
    let staff = Staff::new(StaffId::new(2).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(3).unwrap(),
        InstrumentAssignment::piano(),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(10).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn submit(service: &mut CommandService, operation: u128, action: Action) -> Outcome {
    service
        .submit(Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(operation).unwrap(),
            action,
        })
        .unwrap()
        .outcome
}

fn insert_rest(service: &mut CommandService, operation: u128) -> EventId {
    let outcome = submit(
        service,
        operation,
        Action::Edit {
            commands: vec![Command::InsertRest {
                voice: VoiceSlot::new(StaffId::new(2).unwrap(), VoiceNumber::new(1).unwrap()),
                position: MeasurePosition::new(MeasureId::new(1).unwrap(), LocalOffset::ZERO),
                value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            }],
            playability: Playability::Report,
        },
    );
    let Outcome::Edited { results, .. } = outcome else {
        panic!("{outcome:?}")
    };
    let [CommandResult::RestInserted { event }] = *results else {
        panic!("{results:?}")
    };
    event
}

#[test]
fn content_only_reconstruction_reuses_a_retired_identity() {
    let mut service = CommandService::open(blank(), SessionId::new(1).unwrap());
    let retired = insert_rest(&mut service, 1);
    submit(&mut service, 2, Action::Undo);
    let held = service.snapshot();
    let reconstructed = Project::with_media(
        held.id(),
        held.timeline().clone(),
        held.score().cloned(),
        held.media().clone(),
    )
    .unwrap();
    assert_eq!(&reconstructed, held);
    assert_eq!(held.revision(), Revision::new(2));
    assert_eq!(reconstructed.revision(), Revision::INITIAL);
    let mut wrong = CommandService::open(reconstructed, SessionId::new(2).unwrap());
    let mut resumed = CommandService::open(held.clone(), SessionId::new(3).unwrap());
    assert_eq!(insert_rest(&mut wrong, 1), retired);
    assert_ne!(insert_rest(&mut resumed, 1), retired);
    assert_eq!(resumed.revision(), Revision::new(3));
}

#[test]
fn historical_metadata_is_checked_and_keeps_exhaustion() {
    use librecompose_project_core::StructureError;
    let project = blank();
    assert_eq!(
        project.clone().resume(Revision::INITIAL, [0; 16]),
        Err(StructureError::HistoricalMetadataRegressed),
    );
    let exhausted = project.resume(Revision::new(8), [0xff; 16]).unwrap();
    assert_eq!(exhausted.revision(), Revision::new(8));
    assert_eq!(exhausted.identity_watermark(), [0xff; 16]);
    assert_eq!(
        exhausted.resume(Revision::new(7), [0xff; 16]),
        Err(StructureError::HistoricalMetadataRegressed),
    );
}

#[test]
fn trusted_restore_and_its_undo_invalidate_a_disjoint_cell_proposal() {
    use librecompose_project_core::{CommandError, Dependency, Evidence};

    let original = blank();
    let mut service = CommandService::open(original.clone(), SessionId::new(1).unwrap());
    insert_rest(&mut service, 1);
    let voice = VoiceSlot::new(StaffId::new(2).unwrap(), VoiceNumber::new(1).unwrap());
    let measure = MeasureId::new(4).unwrap();
    let pending = submit(
        &mut service,
        2,
        Action::Propose {
            commands: vec![Command::InsertRest {
                voice,
                position: MeasurePosition::new(measure, LocalOffset::ZERO),
                value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            }],
            playability: Playability::Report,
        },
    );
    let Outcome::Proposed { proposal } = pending else {
        panic!("{pending:?}")
    };
    assert!(
        service
            .proposal(proposal)
            .unwrap()
            .reads()
            .contains(&Dependency::Cell { voice, measure })
    );
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let session = service.session();
    let expected = service.revision();
    let restored_op = OperationId::new(3).unwrap();
    let restored = service
        .restore_trusted(original.clone(), session, expected, restored_op)
        .unwrap();
    assert_eq!(service.snapshot(), &original);
    assert_eq!(restored.revision, Revision::new(2));
    assert_eq!(
        service.restore_trusted(original.clone(), session, expected, restored_op),
        Ok(restored)
    );
    assert_eq!(
        service.submit(Request {
            project: original.id(),
            session,
            expected,
            operation: restored_op,
            action: Action::Undo,
        }),
        Err(CommandError::OperationConflict(restored_op))
    );

    let approve = |service: &mut CommandService| {
        let request = Request {
            project: original.id(),
            session,
            expected: service.revision(),
            operation: OperationId::new(5).unwrap(),
            action: Action::Approve { proposal, review },
        };
        let Err(CommandError::StaleProposal { changed, .. }) = service.submit(request) else {
            panic!("restore must invalidate even an unrelated cell read");
        };
        assert!(changed.contains(&Dependency::Cell { voice, measure }));
    };

    approve(&mut service);
    submit(&mut service, 4, Action::Undo);
    assert_ne!(service.snapshot(), &original);
    approve(&mut service);
    submit(&mut service, 6, Action::Redo);
    assert_eq!(service.snapshot(), &original);
    approve(&mut service);
}
