//! Score order changes preserve the written parts and participate in history and scope.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService, Dependency,
    Dynamic, DynamicMark, Event, EventId, EventRef, Evidence, Fingering, Fret,
    InstrumentAssignment, LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId,
    NoteValue, OperationId, Outcome, Part, PartId, Playability, Project, ProjectId, ProposalId,
    Rational, Receipt, Rejection, Request, Revision, Score, SessionId, SpelledPitch, Staff,
    StaffId, Step, StringNumber, Target, Tie, TimeSignature, Timeline, TransactionId, Voice,
    VoiceNumber, VoiceSlot, WorkError, WorkScope, WrittenValue,
};

fn at(quarter: i64) -> MeasurePosition {
    MeasurePosition::new(
        MeasureId::new(1).unwrap(),
        LocalOffset::new(Rational::new(quarter, 1).unwrap()).unwrap(),
    )
}

fn part(id: u128) -> PartId {
    PartId::new(id).unwrap()
}

fn staff(id: u128) -> StaffId {
    StaffId::new(id).unwrap()
}

fn note(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}

fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
    Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
}

fn event(id: u128, quarter: i64, note: Note) -> Event {
    Event::new(
        EventId::new(id).unwrap(),
        at(quarter),
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        note,
    )
    .unwrap()
}

fn project() -> Project {
    let piano = Part::new(
        part(1),
        InstrumentAssignment::piano(),
        [
            Staff::new(
                staff(1),
                [voice(
                    1,
                    [event(
                        1,
                        0,
                        Note::pitched(
                            note(1),
                            SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
                        ),
                    )],
                )],
            )
            .unwrap(),
            Staff::new(staff(2), [voice(1, [])]).unwrap(),
        ],
    )
    .unwrap();
    let clarinet = Part::new(
        part(2),
        InstrumentAssignment::b_flat_clarinet(),
        [Staff::new(staff(3), [voice(1, [])]).unwrap()],
    )
    .unwrap();
    let open_e = |id| {
        Note::fretted(
            note(id),
            SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
            Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
        )
    };
    let guitar = Part::new(
        part(3),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [Staff::new(
            staff(4),
            [
                voice(1, [event(2, 0, open_e(2)), event(3, 1, open_e(3))]),
                voice(2, []),
            ],
        )
        .unwrap()
        .with_dynamics([DynamicMark::staff(at(0), Dynamic::Mf)])
        .unwrap()],
    )
    .unwrap();
    let score = Score::new([piano, clarinet, guitar])
        .unwrap()
        .with_ties([Tie::new(note(2), note(3))])
        .unwrap();
    Project::new(
        ProjectId::new(100).unwrap(),
        Timeline::new([Measure::with_time_signature(
            at(0).measure(),
            TimeSignature::new(4, 4).unwrap(),
        )])
        .unwrap(),
        Some(score),
    )
    .unwrap()
}

fn session() -> CommandService {
    CommandService::open(project(), SessionId::new(200).unwrap())
}

fn request(service: &CommandService, id: u128, action: Action) -> Request {
    Request {
        operation: OperationId::new(id).unwrap(),
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        action,
    }
}

fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn submit(service: &mut CommandService, id: u128, action: Action) -> Receipt {
    service.submit(request(service, id, action)).unwrap()
}

fn move_part(id: u128, before: Option<u128>) -> Command {
    Command::MovePart {
        part: part(id),
        before: before.map(part),
    }
}

fn moved(id: u128, before: Option<u128>) -> CommandResult {
    CommandResult::PartMoved {
        part: part(id),
        before: before.map(part),
    }
}

fn assert_order(project: &Project, expected: &[u128]) {
    let ids: Vec<_> = project
        .score()
        .unwrap()
        .parts()
        .iter()
        .map(Part::id)
        .collect();
    assert_eq!(ids, expected.iter().copied().map(part).collect::<Vec<_>>());
}

#[test]
fn moving_the_guitar_before_the_first_part_preserves_the_score_and_undo_restores_order() {
    let mut service = session();
    let original = service.snapshot().clone();
    let request = request(&service, 1, edit([move_part(3, Some(1))]));
    let receipt = service.submit(request.clone()).unwrap();
    let Outcome::Edited {
        ref results,
        ref region,
        ref diagnostics,
        ref placement,
        ..
    } = receipt.outcome
    else {
        panic!("expected a single score edit: {receipt:?}");
    };
    assert_eq!(results, &[moved(3, Some(1))]);
    assert!(region.is_empty());
    assert!(diagnostics.is_empty());
    assert!(placement.is_empty());
    assert_eq!(receipt.revision.get(), original.revision().get() + 1);
    assert_eq!(
        service.snapshot().identity_watermark(),
        original.identity_watermark()
    );
    assert_eq!(
        service.undo_stack().collect::<Vec<_>>(),
        [receipt.transaction().unwrap()]
    );
    assert_order(service.snapshot(), &[3, 1, 2]);

    let score = service.snapshot().score().unwrap();
    let original_score = original.score().unwrap();
    for original_part in original_score.parts() {
        assert_eq!(score.part(original_part.id()), Some(original_part));
    }
    assert_eq!(score.ties(), original_score.ties());
    assert_eq!(service.snapshot().timeline(), original.timeline());
    assert_eq!(service.snapshot().media(), original.media());

    let undo = submit(&mut service, 2, Action::Undo);
    assert_eq!(undo.revision.get(), receipt.revision.get() + 1);
    assert_eq!(service.snapshot().score(), Some(original_score));
    let redo_stack = service.redo_stack().collect::<Vec<_>>();
    assert_eq!(service.submit(request.clone()).unwrap(), receipt);
    let mut conflicting = request;
    conflicting.action = edit([move_part(3, Some(2))]);
    let operation = conflicting.operation;
    assert_eq!(
        service.submit(conflicting),
        Err(CommandError::OperationConflict(operation))
    );
    assert_eq!(service.revision(), undo.revision);
    assert_eq!(service.redo_stack().collect::<Vec<_>>(), redo_stack);
    assert_eq!(service.snapshot().score(), Some(original_score));
    submit(&mut service, 3, Action::Redo);
    assert_order(service.snapshot(), &[3, 1, 2]);
}

#[test]
fn moving_forward_uses_the_surviving_anchor_and_a_later_command_finds_the_moved_note() {
    let mut service = session();
    let pitch = |step| SpelledPitch::new(step, Alteration::Natural, 4).unwrap();
    let change_pitch = |step| Command::ChangeWrittenPitch {
        note: note(1),
        written: pitch(step),
        string: None,
    };
    let receipt = submit(
        &mut service,
        1,
        edit([
            change_pitch(Step::C),
            move_part(1, Some(3)),
            change_pitch(Step::D),
            move_part(3, None),
        ]),
    );
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("expected a mixed edit");
    };
    let pitch_changed = CommandResult::WrittenPitchChanged { note: note(1) };
    assert_eq!(
        results,
        [
            pitch_changed.clone(),
            moved(1, Some(3)),
            pitch_changed,
            moved(3, None)
        ]
    );
    assert_order(service.snapshot(), &[2, 1, 3]);
    let score = service.snapshot().score().unwrap();
    let piano = score.part(part(1)).unwrap();
    assert_eq!(piano.staves()[0].id(), staff(1));
    let written = &piano.staves()[0].voices()[0].events()[0].notes()[0];
    assert_eq!(written, &Note::pitched(note(1), pitch(Step::D)));

    submit(&mut service, 2, edit([move_part(2, None)]));
    assert_order(service.snapshot(), &[1, 3, 2]);
}

fn history(service: &CommandService) -> (Revision, Vec<TransactionId>, Vec<TransactionId>) {
    (
        service.revision(),
        service.undo_stack().collect(),
        service.redo_stack().collect(),
    )
}

#[test]
fn self_adjacent_append_and_cancelling_moves_preserve_both_history_stacks() {
    let mut service = session();
    submit(&mut service, 1, edit([move_part(2, Some(1))]));
    submit(&mut service, 2, edit([move_part(3, Some(2))]));
    submit(&mut service, 3, Action::Undo);
    assert_order(service.snapshot(), &[2, 1, 3]);
    let original = service.snapshot().clone();
    let stacks = history(&service);
    assert_eq!((stacks.1.len(), stacks.2.len()), (1, 1));

    for (id, commands) in [
        (4, vec![move_part(1, Some(1))]),
        (5, vec![move_part(2, Some(1))]),
        (6, vec![move_part(3, None)]),
        (7, vec![move_part(3, Some(2)), move_part(3, None)]),
    ] {
        let request = request(&service, id, edit(commands));
        let receipt = service.submit(request.clone()).unwrap();
        assert_eq!(receipt.outcome, Outcome::Unchanged);
        assert_eq!(receipt.revision, stacks.0);
        assert_eq!(service.submit(request).unwrap(), receipt);
        assert_eq!(history(&service), stacks);
        assert_eq!(service.snapshot(), &original);
        assert_eq!(
            service.snapshot().identity_watermark(),
            original.identity_watermark()
        );
    }
}

#[test]
fn invalid_parts_and_later_failures_roll_back_music_without_binding_the_operation() {
    let mut service = session();
    submit(&mut service, 1, edit([move_part(1, None)]));
    submit(&mut service, 2, edit([move_part(3, Some(2))]));
    submit(&mut service, 3, Action::Undo);
    let original = service.snapshot().clone();
    let stacks = history(&service);
    let missing = 999;
    for (commands, index, unknown) in [
        (vec![move_part(missing, Some(3))], 0, missing),
        (vec![move_part(missing, Some(missing))], 0, missing),
        (vec![move_part(3, Some(missing))], 0, missing),
        (
            vec![Command::DeletePart { part: part(1) }, move_part(3, Some(1))],
            1,
            1,
        ),
        (
            vec![Command::DeletePart { part: part(1) }, move_part(1, None)],
            1,
            1,
        ),
        (
            vec![move_part(3, Some(2)), move_part(1, Some(missing))],
            1,
            missing,
        ),
    ] {
        assert_eq!(
            service.submit(request(&service, 4, edit(commands))),
            Err(CommandError::Rejected {
                command: index,
                reason: Rejection::UnknownPart(part(unknown))
            })
        );
        assert_eq!(history(&service), stacks);
        assert_eq!(service.snapshot(), &original);
        assert_eq!(
            service.snapshot().identity_watermark(),
            original.identity_watermark()
        );
    }
    let corrected = submit(&mut service, 4, edit([move_part(3, Some(2))]));
    assert!(matches!(corrected.outcome, Outcome::Edited { .. }));
    assert_order(service.snapshot(), &[3, 2, 1]);
}

#[test]
fn provisional_parts_cannot_be_named_and_their_identities_remain_retired() {
    let add = Command::AddPart {
        instrument: InstrumentAssignment::piano(),
        staves: 1,
        voices_per_staff: 1,
    };
    let mut control = session();
    let Outcome::Edited { results, .. } = submit(&mut control, 1, edit([add.clone()])).outcome
    else {
        panic!("expected a part to be added");
    };
    let CommandResult::PartAdded {
        part: provisional, ..
    } = results[0]
    else {
        panic!("expected a part identity");
    };

    for (moving, before) in [
        (provisional, None),
        (part(3), Some(provisional)),
        (provisional, Some(provisional)),
    ] {
        let mut service = session();
        let original = service.snapshot().clone();
        let stacks = history(&service);
        assert_eq!(
            service.submit(request(
                &service,
                1,
                edit([
                    add.clone(),
                    Command::MovePart {
                        part: moving,
                        before
                    }
                ])
            )),
            Err(CommandError::Rejected {
                command: 1,
                reason: Rejection::UnknownPart(provisional)
            })
        );
        assert_eq!(service.snapshot(), &original);
        assert_eq!(history(&service), stacks);
        assert_eq!(
            service.snapshot().identity_watermark(),
            control.snapshot().identity_watermark()
        );
        let Outcome::Edited { results, .. } = submit(&mut service, 1, edit([add.clone()])).outcome
        else {
            panic!("expected a part to be added after rejection");
        };
        let CommandResult::PartAdded { part: added, .. } = results[0] else {
            panic!("expected a fresh part identity");
        };
        assert_ne!(added, provisional);
        let receipt = submit(
            &mut service,
            2,
            edit([Command::MovePart {
                part: added,
                before: Some(part(1)),
            }]),
        );
        assert!(matches!(receipt.outcome, Outcome::Edited { .. }));
        assert_eq!(service.snapshot().score().unwrap().parts()[0].id(), added);
    }
}

#[test]
fn cancelled_move_batch_still_retires_another_commands_new_event() {
    let mut service = session();
    let original = service.snapshot().clone();
    let stacks = history(&service);
    let rest = Command::InsertRest {
        voice: VoiceSlot::new(staff(4), VoiceNumber::new(2).unwrap()),
        position: at(0),
        value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
    };
    let request = request(
        &service,
        1,
        edit([
            move_part(3, Some(1)),
            rest,
            Command::DeleteEvent {
                event: EventRef::Inserted(1),
            },
            move_part(3, None),
        ]),
    );
    let receipt = service.submit(request.clone()).unwrap();
    assert_eq!(receipt.outcome, Outcome::Unchanged);
    assert_eq!(service.snapshot(), &original);
    assert_eq!(history(&service), stacks);
    let watermark = u128::from_be_bytes(original.identity_watermark());
    assert_eq!(
        service.snapshot().identity_watermark(),
        (watermark + 1).to_be_bytes()
    );
    assert_eq!(service.submit(request).unwrap(), receipt);
    assert_eq!(
        service.snapshot().identity_watermark(),
        (watermark + 1).to_be_bytes()
    );
}

fn propose(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Propose {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn proposed(receipt: &Receipt) -> ProposalId {
    let Outcome::Proposed { proposal } = receipt.outcome else {
        panic!("expected a proposal: {receipt:?}");
    };
    proposal
}

fn cell_scope() -> Target {
    Target::Measures {
        part: part(3),
        measures: vec![at(0).measure()],
    }
}

#[test]
fn a_cell_only_proposal_grant_cannot_probe_or_reorder_parts() {
    let mut service = session();
    let grant = service.grant(vec![cell_scope()]).unwrap();
    let original = service.snapshot().clone();
    let stacks = history(&service);
    for commands in [
        vec![move_part(3, Some(1))],
        vec![move_part(1, Some(2))],
        vec![move_part(2, Some(2))],
        vec![move_part(3, None)],
        vec![move_part(3, Some(1)), move_part(3, None)],
        vec![move_part(999, Some(999))],
        vec![move_part(3, Some(999))],
    ] {
        let request = request(&service, 1, propose(commands));
        assert_eq!(
            service.delegate(grant).submit(request),
            Err(CommandError::OutOfScope {
                grant,
                dependency: Dependency::ScoreStructure
            })
        );
    }
    let denied = request(
        &service,
        1,
        propose([
            move_part(999, None),
            Command::SetLetRing {
                note: note(2),
                enabled: true,
            },
        ]),
    );
    assert_eq!(
        service.delegate(grant).submit(denied),
        Err(CommandError::Denied)
    );
    assert_eq!(service.snapshot(), &original);
    assert_eq!(history(&service), stacks);
    assert_eq!(
        service.snapshot().identity_watermark(),
        original.identity_watermark()
    );

    let stale = request(&service, 1, propose([move_part(999, None)]));
    submit(&mut service, 2, edit([move_part(2, None)]));
    assert_eq!(
        service.delegate(grant).submit(stale),
        Err(CommandError::StaleRevision {
            expected: stacks.0,
            current: service.revision()
        })
    );
}

#[test]
fn a_score_structure_grant_can_propose_and_approve_only_the_order_change() {
    let mut service = session();
    let grant = service.grant(vec![Target::ScoreStructure]).unwrap();
    let original = service.snapshot().clone();
    let stacks = history(&service);
    let mixed = request(
        &service,
        1,
        propose([
            move_part(3, Some(1)),
            Command::SetDynamic {
                staff: staff(4),
                position: at(0),
                voice: None,
                dynamic: Dynamic::F,
            },
        ]),
    );
    assert_eq!(
        service.delegate(grant).submit(mixed),
        Err(CommandError::OutOfScope {
            grant,
            dependency: Dependency::StaffMarkings(staff(4))
        })
    );
    let request = request(
        &service,
        1,
        propose([move_part(3, None), move_part(3, Some(1))]),
    );
    let receipt = service.delegate(grant).submit(request.clone()).unwrap();
    assert_eq!(service.snapshot(), &original);
    assert_eq!(history(&service), stacks);
    let id = proposed(&receipt);
    let proposal = service.proposal(id).unwrap();
    assert_order(proposal.candidate().unwrap(), &[3, 1, 2]);
    assert_eq!(proposal.results(), &[moved(3, None), moved(3, Some(1))]);
    assert_eq!(
        proposal.reads(),
        &[Dependency::Document, Dependency::ScoreStructure]
    );
    assert_eq!(proposal.writes(), &[Dependency::ScoreStructure]);
    assert!(proposal.events().is_empty());
    assert!(proposal.notes().is_empty());
    assert!(proposal.grace_events().is_empty());
    assert!(proposal.occurrences().is_empty());

    let review = service.review(id, Evidence::ScoreOnly).unwrap();
    let approval = submit(
        &mut service,
        2,
        Action::Approve {
            proposal: id,
            review,
        },
    );
    let Outcome::Edited { results, .. } = approval.outcome else {
        panic!("expected an approved order change");
    };
    assert_eq!(results, [moved(3, None), moved(3, Some(1))]);
    assert_order(service.snapshot(), &[3, 1, 2]);
    assert!(service.proposal(id).unwrap().candidate().is_none());
    assert_eq!(
        service.delegate(grant).submit(request.clone()).unwrap(),
        receipt
    );
    let mut conflict = request.clone();
    conflict.action = propose([move_part(3, Some(2))]);
    assert_eq!(
        service.delegate(grant).submit(conflict),
        Err(CommandError::OperationConflict(request.operation))
    );
    service.revoke_grant(grant).unwrap();
    assert_eq!(
        service.delegate(grant).submit(request),
        Err(CommandError::GrantRevoked(grant))
    );
    submit(&mut service, 3, Action::Undo);
    assert_eq!(service.snapshot().score(), original.score());
}

#[test]
fn a_proposal_remains_stale_after_an_intervening_move_is_undone() {
    let mut service = session();
    let grant = service.grant(vec![Target::ScoreStructure]).unwrap();
    let intent = request(&service, 1, propose([move_part(3, Some(1))]));
    let proposal = proposed(&service.delegate(grant).submit(intent).unwrap());
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let changed = vec![Dependency::Document, Dependency::ScoreStructure];
    submit(&mut service, 2, edit([move_part(2, Some(1))]));
    assert_eq!(service.changed(proposal).unwrap(), changed);
    submit(&mut service, 3, Action::Undo);
    assert_order(service.snapshot(), &[1, 2, 3]);
    assert_eq!(service.changed(proposal).unwrap(), changed);
    let approval = request(&service, 4, Action::Approve { proposal, review });
    assert_eq!(
        service.submit(approval),
        Err(CommandError::StaleProposal { proposal, changed })
    );
}

#[test]
fn an_authorized_cancelling_proposal_settles_without_a_transaction() {
    let mut service = session();
    let grant = service.grant(vec![Target::ScoreStructure]).unwrap();
    let stacks = history(&service);
    let intent = request(
        &service,
        1,
        propose([move_part(3, Some(1)), move_part(3, None)]),
    );
    let proposal = proposed(&service.delegate(grant).submit(intent).unwrap());
    let pending = service.proposal(proposal).unwrap();
    assert_eq!(pending.results(), &[moved(3, Some(1)), moved(3, None)]);
    assert!(pending.writes().is_empty());
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let action = Action::Approve { proposal, review };
    let approval = submit(&mut service, 2, action.clone());
    assert_eq!(approval.outcome, Outcome::Unchanged);
    assert_eq!(submit(&mut service, 2, action.clone()), approval);
    assert_eq!(history(&service), stacks);
    assert_eq!(
        service.submit(request(&service, 3, action)),
        Err(CommandError::ProposalConsumed {
            proposal,
            transaction: None
        })
    );
    assert_order(service.snapshot(), &[1, 2, 3]);
}

#[test]
fn a_work_version_requires_structure_read_and_edit_before_resolving_either_identity() {
    let mut service = session();
    for scope in [
        WorkScope {
            read: vec![cell_scope()],
            edit: vec![cell_scope()],
        },
        WorkScope {
            read: vec![],
            edit: vec![Target::ScoreStructure],
        },
        WorkScope {
            read: vec![Target::ScoreStructure],
            edit: vec![],
        },
    ] {
        let grant = service.grant_work(&scope).unwrap();
        let work = service
            .work_delegate(grant)
            .open(Playability::Report)
            .unwrap();
        let expected = service.work(work).unwrap().revision();
        for command in [
            move_part(3, Some(1)),
            move_part(2, Some(2)),
            move_part(999, Some(999)),
        ] {
            assert_eq!(
                service
                    .work_delegate(grant)
                    .stage(work, expected, &[command]),
                Err(WorkError::OutOfScope { command: 0 })
            );
        }
        let version = service.work(work).unwrap();
        assert_eq!(version.revision(), expected);
        assert!(version.changes().is_empty());
        assert_order(version.candidate(), &[1, 2, 3]);
        let bypass = request(&service, 1, propose([move_part(3, Some(1))]));
        assert_eq!(
            service.delegate(grant).submit(bypass),
            Err(CommandError::Denied)
        );
    }
}

#[test]
fn a_work_version_with_structure_read_and_edit_can_stage_select_and_approve() {
    let mut service = session();
    let grant = service
        .grant_work(&WorkScope {
            read: vec![Target::ScoreStructure],
            edit: vec![Target::ScoreStructure],
        })
        .unwrap();
    let work = service
        .work_delegate(grant)
        .open(Playability::Report)
        .unwrap();
    let expected = service.work(work).unwrap().revision();
    let mut delegate = service.work_delegate(grant);
    assert_eq!(
        delegate.stage(work, expected, &[move_part(3, Some(999))]),
        Err(WorkError::from(CommandError::Rejected {
            command: 0,
            reason: Rejection::UnknownPart(part(999))
        }))
    );
    assert_eq!(
        delegate.stage(work, expected, &[move_part(3, None)]),
        Ok(expected)
    );
    let staged = delegate
        .stage(work, expected, &[move_part(3, None), move_part(3, Some(1))])
        .unwrap();
    let version = service.work(work).unwrap();
    assert_eq!(version.revision(), staged);
    assert_order(version.candidate(), &[3, 1, 2]);
    assert_order(service.snapshot(), &[1, 2, 3]);
    let [same, shifted] = version.changes() else {
        panic!("expected one recorded result per command of the stage");
    };
    assert_eq!(same.results(), &[moved(3, None)]);
    assert_eq!(shifted.results(), &[moved(3, Some(1))]);
    assert_eq!(shifted.effect().writes, [Dependency::ScoreStructure]);
    let chosen = [same.id(), shifted.id()];
    let proposal = service.select(work, staged, &chosen).unwrap();
    assert_eq!(
        service.proposal(proposal).unwrap().results(),
        &[moved(3, None), moved(3, Some(1))]
    );
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let receipt = submit(&mut service, 1, Action::Approve { proposal, review });
    assert!(matches!(receipt.outcome, Outcome::Edited { .. }));
    assert_order(service.snapshot(), &[3, 1, 2]);
    for undone in [false, true] {
        if undone {
            submit(&mut service, 2, Action::Undo);
            assert_order(service.snapshot(), &[1, 2, 3]);
        }
        let current = service.snapshot().clone();
        let stacks = history(&service);
        assert_eq!(
            service.select(work, staged, &chosen),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::Document, Dependency::ScoreStructure]
            })
        );
        assert_eq!(
            service.work_delegate(grant).select(work, staged, &chosen),
            Err(WorkError::Withheld)
        );
        assert_eq!(service.snapshot(), &current);
        assert_eq!(history(&service), stacks);
    }
}
