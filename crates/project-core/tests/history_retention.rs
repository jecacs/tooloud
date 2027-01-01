use std::collections::{HashSet, VecDeque};

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandService, Event, EventId, Fingering,
    Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition,
    Note, NoteId, NoteValue, Part, PartId, Playability, Project, ProjectId, Rational, Request,
    Score, SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber, TimeSignature, Voice,
    VoiceNumber, WrittenValue,
};

fn project(count: usize) -> Project {
    let meter = TimeSignature::new(4, 4).unwrap();
    let measures = (0..count.div_ceil(4))
        .map(|i| Measure::with_time_signature(MeasureId::new(i as u128 + 1).unwrap(), meter));
    let events = (0..count).map(|i| {
        Event::new(
            EventId::new(i as u128 + 1).unwrap(),
            MeasurePosition::new(
                MeasureId::new((i / 4) as u128 + 1).unwrap(),
                LocalOffset::new(Rational::new((i % 4) as i64, 1).unwrap()).unwrap(),
            ),
            WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            Note::fretted(
                NoteId::new(i as u128 + 1).unwrap(),
                SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
                stop(0),
            ),
        )
        .unwrap()
    });
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
    let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(1).unwrap(),
        librecompose_project_core::Timeline::new(measures).unwrap(),
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn stop(fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret))
}

fn request(service: &CommandService, id: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: librecompose_project_core::OperationId::new(id).unwrap(),
        action,
    }
}

fn edit(step: u128) -> Action {
    Action::Edit {
        commands: vec![Command::ChangeFret {
            note: NoteId::new(1).unwrap(),
            fingering: stop(1 + (step % 2) as u8),
            key: KeySignature::new(0).unwrap(),
        }],
        playability: Playability::Report,
    }
}

#[test]
fn the_oldest_step_expires_without_expiring_its_receipt() {
    let mut service = CommandService::open(project(1), SessionId::new(1).unwrap());
    let first = request(&service, 1, edit(1));
    let receipt = service.submit(first.clone()).unwrap();
    let mut transactions = vec![receipt.transaction().unwrap()];
    for step in 2..=64 {
        transactions.push(
            service
                .submit(request(&service, step, edit(step)))
                .unwrap()
                .transaction()
                .unwrap(),
        );
    }
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), transactions);
    assert!(!service.undo_history_truncated());
    let advance = request(&service, 65, edit(65));
    assert_eq!(
        service.submit_checked(advance.clone(), |_| Err("write refused")),
        Ok(Err("write refused"))
    );
    assert_eq!(service.undo_stack().len(), 64);
    assert!(!service.undo_history_truncated());
    transactions.push(service.submit(advance).unwrap().transaction().unwrap());
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), transactions[1..]);
    assert!(service.undo_history_truncated());
    assert_eq!(service.submit(first), Ok(receipt));
    assert!(matches!(
        service.submit(request(
            &service,
            66,
            Action::UndoTransaction(transactions[0])
        )),
        Err(CommandError::NotHistoryHead { .. })
    ));
    for (i, &expected) in transactions[1..].iter().rev().enumerate() {
        let undone = service
            .submit(request(&service, 100 + i as u128, Action::Undo))
            .unwrap();
        assert!(
            matches!(undone.outcome, librecompose_project_core::Outcome::Undone { undone, .. } if undone == expected)
        );
    }
    assert!(matches!(
        service.submit(request(&service, 200, Action::Undo)),
        Err(CommandError::NothingToUndo)
    ));
    for (i, &expected) in transactions[1..].iter().enumerate() {
        let redone = service
            .submit(request(&service, 300 + i as u128, Action::Redo))
            .unwrap();
        assert!(
            matches!(redone.outcome, librecompose_project_core::Outcome::Redone { redone, .. } if redone == expected)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "retained event-array and process RSS observations"]
fn history_memory() {
    fn rss_kib() -> i64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
    for count in [1, 1600, 3200] {
        let mut service = CommandService::open(project(count), SessionId::new(1).unwrap());
        let start = rss_kib();
        let mut arrays = VecDeque::new();
        for step in 0..=2000 {
            if step > 0 {
                service.submit(request(&service, step, edit(step))).unwrap();
            }
            let events =
                service.snapshot().score().unwrap().parts()[0].staves()[0].voices()[0].events();
            arrays.push_back(events.as_ptr());
            let steps = service.undo_stack().len();
            while arrays.len() > steps + 1 {
                arrays.pop_front();
            }
            if [0, 64, 500, 1000, 2000].contains(&step) {
                let unique = arrays.iter().copied().collect::<HashSet<_>>().len();
                assert_eq!(unique, steps + 1);
                println!(
                    "voice={count} edits={step} retained_steps={steps} arrays_including_boundary={unique} event_array_bytes={} rss_delta_kib={}",
                    unique * count * size_of::<Event>(),
                    rss_kib() - start
                );
            }
        }
        let before_close = rss_kib();
        let snapshot = service.close();
        println!(
            "voice={count} close_rss_delta_kib={} active_revision={:?}",
            rss_kib() - before_close,
            snapshot.revision()
        );
    }
}

#[test]
fn approval_clears_a_populated_redo_branch() {
    use librecompose_project_core::{Evidence, Outcome};

    let mut service = CommandService::open(project(1), SessionId::new(1).unwrap());
    let previous = service.submit(request(&service, 1, edit(1))).unwrap();
    service.submit(request(&service, 2, Action::Undo)).unwrap();
    assert_eq!(
        service.redo_stack().collect::<Vec<_>>(),
        [previous.transaction().unwrap()]
    );

    let Action::Edit {
        commands,
        playability,
    } = edit(2)
    else {
        unreachable!()
    };
    let proposed = service
        .submit(request(
            &service,
            3,
            Action::Propose {
                commands,
                playability,
            },
        ))
        .unwrap();
    let Outcome::Proposed { proposal } = proposed.outcome else {
        panic!("{proposed:?}")
    };
    assert_eq!(service.redo_stack().len(), 1);
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    service
        .submit(request(&service, 4, Action::Approve { proposal, review }))
        .unwrap();
    assert_eq!(service.redo_stack().len(), 0);
    assert_eq!(
        service.submit(request(&service, 5, Action::Redo)),
        Err(CommandError::NothingToRedo)
    );
    assert_eq!(
        service
            .snapshot()
            .describe_notes()
            .next()
            .unwrap()
            .fingering(),
        Some(stop(1))
    );
}

#[test]
fn only_trusted_direct_edits_can_copy_opening_context() {
    use librecompose_project_core::{
        Clef, CommandResult, MeasureFormPlacement, MeasureKind, Outcome, Target, WorkError,
        WorkRevision, WorkScope,
    };

    let mut service = CommandService::open(project(4), SessionId::new(1).unwrap());
    let first = MeasureId::new(1).unwrap();
    let staff = StaffId::new(1).unwrap();
    let onset = |measure| MeasurePosition::new(measure, LocalOffset::ZERO);
    let authored = request(
        &service,
        1,
        Action::Edit {
            commands: vec![Command::SetClef {
                staff,
                position: onset(first),
                clef: Clef::Bass,
            }],
            playability: Playability::Report,
        },
    );
    let original_receipt = service.submit(authored.clone()).unwrap();
    let targets = vec![Target::Grid, Target::Form, Target::StaffMarkings(staff)];
    let legacy_grant = service.grant(targets.clone()).unwrap();
    let work_grant = service
        .grant_work(&WorkScope {
            read: targets.clone(),
            edit: targets,
        })
        .unwrap();
    let work = service
        .work_delegate(work_grant)
        .open(Playability::Report)
        .unwrap();
    let revision = WorkRevision::INITIAL;
    let initial = service.revision();
    let watermark = service.snapshot().identity_watermark();
    let basis = service.snapshot().clone();
    let history = |service: &CommandService| {
        (
            service.undo_stack().collect::<Vec<_>>(),
            service.redo_stack().collect::<Vec<_>>(),
        )
    };
    let original_history = history(&service);
    assert_eq!(
        original_history.0,
        [original_receipt.transaction().unwrap()]
    );
    let meter = TimeSignature::new(4, 4).unwrap();
    let insert = |id, form| Command::InsertMeasure {
        before: Some(MeasureId::new(id).unwrap()),
        time_signature: Some(meter),
        length: meter.nominal_length(),
        kind: MeasureKind::Regular,
        form,
    };
    let opening = |id| insert(id, MeasureFormPlacement::InFormWithOpeningContext);
    let unavailable = Command::ChangeFret {
        note: NoteId::new(99).unwrap(),
        fingering: stop(2),
        key: KeySignature::new(0).unwrap(),
    };

    let mut results = Vec::new();
    for commands in [
        vec![opening(1)],
        vec![opening(99)],
        vec![unavailable.clone(), opening(1)],
    ] {
        let proposed = request(
            &service,
            2,
            Action::Propose {
                commands: commands.clone(),
                playability: Playability::Report,
            },
        );
        assert_eq!(service.submit(proposed.clone()), Err(CommandError::Denied));
        assert_eq!(
            service.delegate(legacy_grant).submit(proposed),
            Err(CommandError::Denied)
        );
        results.push(
            service
                .work_delegate(work_grant)
                .stage(work, revision, &commands),
        );

        let version = service.work(work).unwrap();
        assert_eq!(version.revision(), revision);
        assert!(version.changes().is_empty());
        assert_eq!(version.candidate(), &basis);
        assert_eq!(service.snapshot(), &basis);
        assert_eq!(service.revision(), initial);
        assert_eq!(service.snapshot().identity_watermark(), watermark);
        assert_eq!(history(&service), original_history);
    }
    assert_eq!(
        service
            .work_delegate(work_grant)
            .stage(work, revision, &[unavailable]),
        Err(WorkError::OutOfScope { command: 0 })
    );
    assert_eq!(
        results,
        [
            Err(WorkError::UnsupportedCommand { command: 0 }),
            Err(WorkError::UnsupportedCommand { command: 0 }),
            Err(WorkError::UnsupportedCommand { command: 1 }),
        ]
    );
    assert_eq!(service.submit(authored), Ok(original_receipt));

    let ordinary = [insert(1, MeasureFormPlacement::InForm)];
    assert_eq!(
        service
            .work_delegate(work_grant)
            .stage(work, revision, &ordinary),
        Ok(WorkRevision::new(1))
    );
    let version = service.work(work).unwrap();
    let [CommandResult::MeasureInserted { measure }] = version.changes()[0].results() else {
        panic!("expected an ordinary inserted measure");
    };
    assert_eq!(
        version.candidate().timeline().form().collect::<Vec<_>>(),
        [*measure, first]
    );
    assert_eq!(version.candidate().clef_at(staff, onset(*measure)), None);
    assert_eq!(service.snapshot(), &basis);
    assert_eq!(history(&service), original_history);

    let direct = request(
        &service,
        2,
        Action::Edit {
            commands: vec![opening(1)],
            playability: Playability::Report,
        },
    );
    let receipt = service.submit(direct).unwrap();
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("expected a direct opening-context insertion");
    };
    let [CommandResult::MeasureInserted { measure }] = results.as_slice() else {
        panic!("expected the inserted first measure");
    };
    assert_eq!(
        service.snapshot().timeline().form().collect::<Vec<_>>(),
        [*measure, first]
    );
    assert_eq!(
        service.snapshot().clef_at(staff, onset(*measure)),
        Some(Clef::Bass)
    );
    assert_eq!(
        service.snapshot().clef_at(staff, onset(first)),
        Some(Clef::Bass)
    );
}
