use librecompose_project_core::*;

fn bar(id: u128) -> MeasureId {
    MeasureId::new(id).unwrap()
}
fn part(id: u128) -> PartId {
    PartId::new(id).unwrap()
}
fn note(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}
fn length(value: i64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(value, 1).unwrap()).unwrap()
}
fn position(id: u128, beat: i64) -> MeasurePosition {
    MeasurePosition::new(
        bar(id),
        LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
    )
}
fn make_part(id: u128, measure: u128, start: u128, count: usize) -> Part {
    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let duration = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let events = (0..count).map(|beat| {
        let identity = start + beat as u128;
        Event::new(
            EventId::new(identity).unwrap(),
            position(measure, beat as i64),
            duration,
            Note::pitched(note(identity), pitch),
        )
        .unwrap()
    });
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
    let staff = Staff::new(StaffId::new(id).unwrap(), [voice]).unwrap();
    Part::new(part(id), InstrumentAssignment::piano(), [staff]).unwrap()
}

fn base(full: bool) -> Project {
    const START: u128 = 100;
    let count = Score::MAX_TIES;
    let hidden = make_part(1, 3, START, count);
    let shown = make_part(2, 1, 10, 4);
    let tie_count = count - 1 - usize::from(!full);
    let ties = (0..tie_count)
        .map(|from| Tie::new(note(START + from as u128), note(START + from as u128 + 1)))
        .chain([Tie::new(note(10), note(11))]);
    let score = Score::new([hidden, shown])
        .unwrap()
        .with_ties(ties)
        .unwrap();
    assert_eq!(score.ties().len(), count - usize::from(!full));
    let grid = Timeline::new([
        Measure::new(bar(1), length(4)),
        Measure::new(bar(2), length(4)),
        Measure::new(bar(3), length(count as i64)),
    ])
    .unwrap()
    .with_form([bar(1), bar(2), bar(3), bar(3)])
    .unwrap();
    Project::new(ProjectId::new(1).unwrap(), grid, Some(score)).unwrap()
}

fn add_tie(from: u128, to: u128) -> Command {
    Command::AddTie {
        from: NoteRef::Existing(note(from)),
        to: NoteRef::Existing(note(to)),
    }
}

fn measures(part_id: u128, ids: &[u128]) -> Target {
    Target::Measures {
        part: part(part_id),
        measures: ids.iter().copied().map(bar).collect(),
    }
}

fn visible() -> Vec<Target> {
    vec![
        measures(2, &[1, 2, 3]),
        Target::Grid,
        Target::ScoreStructure,
        Target::Instrument(part(2)),
    ]
}

fn complete() -> Vec<Target> {
    visible()
        .into_iter()
        .chain([measures(1, &[1, 2, 3])])
        .collect()
}

fn capacity_error() -> Rejection {
    Rejection::InvalidTie(Box::new(StructureError::TooManyTies))
}

#[test]
fn a_full_score_tie_reason_requires_complete_score_read_access() {
    let commands = [
        add_tie(11, 12),
        Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(vec![part(2)]),
        },
    ];
    let partial = visible();
    let missing_cell = visible()
        .into_iter()
        .chain([measures(1, &[1, 3])])
        .collect();
    let read_occurrences = |passes| {
        let occurrences = (1..=passes)
            .map(|pass| Occurrence::new(bar(3), pass).unwrap())
            .collect();
        visible()
            .into_iter()
            .chain([
                measures(1, &[1, 2]),
                Target::Occurrences {
                    part: part(1),
                    occurrences,
                },
            ])
            .collect::<Vec<_>>()
    };
    let reads = [
        (partial, false),
        (missing_cell, false),
        (read_occurrences(1), false),
        (read_occurrences(2), true),
        (complete(), true),
    ];
    for full in [false, true] {
        let initial = base(full);
        let mut service = CommandService::open(initial.clone(), SessionId::new(1).unwrap());
        for command in &commands {
            for (read, whole) in &reads {
                // Both read scopes have Grid and ScoreStructure. Narrowing drops
                // only the missing read cells, while full edit scope is retained.
                let edit = complete();
                let grant = service
                    .grant_work(&WorkScope {
                        read: edit.clone(),
                        edit: edit.clone(),
                    })
                    .unwrap();
                let work = service
                    .work_delegate(grant)
                    .open(Playability::Report)
                    .unwrap();
                service
                    .narrow_grant(
                        grant,
                        &WorkScope {
                            read: read.clone(),
                            edit,
                        },
                    )
                    .unwrap();
                let result = service.work_delegate(grant).stage(
                    work,
                    WorkRevision::INITIAL,
                    std::slice::from_ref(command),
                );
                if full {
                    let expected = if *whole {
                        WorkError::from(CommandError::Rejected {
                            command: 0,
                            reason: capacity_error(),
                        })
                    } else {
                        WorkError::Withheld
                    };
                    assert_eq!(result, Err(expected), "{command:?} with {read:?}");
                    let version = service.work(work).unwrap();
                    assert_eq!(version.revision(), WorkRevision::INITIAL);
                    assert!(version.changes().is_empty());
                    assert_eq!(version.candidate(), &initial);
                } else {
                    assert_eq!(
                        result,
                        Ok(WorkRevision::new(1)),
                        "{command:?} with {read:?}"
                    );
                    let version = service.work(work).unwrap();
                    assert_eq!(version.changes().len(), 1);
                    assert_eq!(
                        version.candidate().score().unwrap().ties().len(),
                        Score::MAX_TIES
                    );
                }
                assert_eq!(service.snapshot(), &initial);
                assert_eq!(service.revision(), Revision::INITIAL);
                assert_eq!(service.undo_stack().count(), 0);
                assert_eq!(service.redo_stack().count(), 0);
            }
        }
        if full {
            assert_eq!(
                submit_tie(&mut service, add_tie(11, 12)),
                Err(CommandError::Rejected {
                    command: 0,
                    reason: capacity_error(),
                })
            );
        }
    }
}

fn submit_tie(service: &mut CommandService, command: Command) -> Result<Receipt, CommandError> {
    service.submit(Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(1).unwrap(),
        action: Action::Edit {
            commands: vec![command],
            playability: Playability::Report,
        },
    })
}

#[test]
fn selection_withholds_capacity_reached_by_an_unseen_main_edit() {
    let initial = base(false);
    let mut service = CommandService::open(initial, SessionId::new(1).unwrap());
    // The delegate may read the entire frozen score. It cannot read later
    // work in main, even when it happens in the same written measures.
    let grant = service
        .grant_work(&WorkScope {
            read: complete(),
            edit: visible(),
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let staged = delegate
        .stage(work, WorkRevision::INITIAL, &[add_tie(11, 12)])
        .unwrap();
    let id = service.work(work).unwrap().changes()[0].id();
    let last = 100 + Score::MAX_TIES as u128 - 1;
    submit_tie(&mut service, add_tie(last - 1, last)).unwrap();
    assert_eq!(
        service.snapshot().score().unwrap().ties().len(),
        Score::MAX_TIES
    );
    assert_eq!(
        service.select(work, staged, &[id]),
        Err(WorkError::NotRepeatable {
            change: id,
            reason: Some(capacity_error())
        })
    );
    assert_eq!(
        service.work_delegate(grant).select(work, staged, &[id]),
        Err(WorkError::Withheld)
    );
    assert_eq!(service.work(work).unwrap().revision(), staged);
    assert_eq!(service.undo_stack().count(), 1);
}
