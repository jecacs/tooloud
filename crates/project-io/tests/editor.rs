#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use librecompose_project_core::{
    Action, Alteration, Command, CommandError, CommandResult, CommandService, EventRef, Fingering,
    Fret, KeySignature, NoteId, NoteInput, NoteValue, Outcome, Playability, Project, ProjectId,
    Rejection, Request, Revision, SessionId, SpelledPitch, Step, StringNumber, TupletRatio,
    WrittenTempo, WrittenValue,
};
use librecompose_project_io::{
    Assigned, Edit, Effect, Error, Intent, Request as Durable, SaveStart, Writer,
};

use fixture::{Fixture, TempProject, at, g1, g1_event, op, quarter, save, voice};

fn score_only() -> Project {
    let project = Fixture::shared(120).project;
    Project::new(
        project.id(),
        project.timeline().clone(),
        project.score().cloned(),
    )
    .unwrap()
}

fn editor(project: Project) -> CommandService {
    CommandService::open(project, SessionId::new(47).unwrap())
}

fn fret(number: u8) -> Action {
    edits(vec![Command::ChangeFret {
        note: g1(),
        fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(number)),
        key: KeySignature::new(1).unwrap(),
    }])
}

fn edits(commands: Vec<Command>) -> Action {
    Action::Edit {
        commands,
        playability: Playability::Report,
    }
}

fn request(project: &Project, session: SessionId, number: u128, action: Action) -> Request {
    Request {
        project: project.id(),
        session,
        operation: op(number),
        expected: project.revision(),
        action,
    }
}

fn next(writer: &Writer, number: u128, action: Action) -> Request {
    request(writer.current().unwrap(), writer.session(), number, action)
}

fn pitch(step: Step, chromatic: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, chromatic, octave).unwrap()
}

fn string(number: u8) -> StringNumber {
    StringNumber::new(number).unwrap()
}

#[test]
fn adoption_and_save_keep_both_stacks_until_reopen() {
    let directory = TempProject::new().unwrap();
    let mut service = editor(score_only());
    let id = service.session();
    let original_watermark = service.snapshot().identity_watermark();
    for (number, action) in [(1, fret(1)), (2, fret(2)), (3, Action::Undo)] {
        service
            .submit(request(service.snapshot(), id, number, action))
            .unwrap();
    }
    let before = service.snapshot().revision();
    let refused = request(
        service.snapshot(),
        id,
        10,
        edits(vec![
            Command::InsertRest {
                voice: voice(),
                position: at(3, 0),
                value: quarter(),
            },
            Command::DeleteNote {
                note: NoteId::new(1).unwrap(),
            },
        ]),
    );
    assert!(matches!(
        service.submit(refused),
        Err(CommandError::Rejected { command: 1, .. })
    ));
    let retired = service.snapshot().identity_watermark();
    assert!(retired > original_watermark);
    assert_eq!(service.undo_stack().len(), 1);
    assert_eq!(service.redo_stack().len(), 1);

    let mut service = Some(service);
    let mut writer = Writer::adopt(directory.path(), &mut service).unwrap();
    assert!(service.is_none());
    assert_eq!(writer.session(), id);
    assert_eq!(writer.history(), (1, 1));
    assert!(writer.current_version().is_none());
    assert!(writer.is_dirty());
    assert_eq!(writer.current().unwrap().revision(), before);
    assert_eq!(writer.current().unwrap().identity_watermark(), retired);

    let v1 = save(&mut writer, 4);
    assert_eq!(writer.history(), (1, 1));
    let redo = request(writer.current().unwrap(), id, 5, Action::Redo);
    let redone = writer.submit_editor(redo.clone()).unwrap().unwrap();
    assert!(matches!(redone.outcome, Outcome::Redone { ref region, .. } if !region.is_empty()));
    assert!(writer.submit_editor(redo).unwrap().is_none());
    assert_eq!(redone.revision.get(), before.get() + 1);
    assert_eq!(writer.history(), (2, 0));
    let v2 = save(&mut writer, 6);
    assert_eq!(writer.history(), (2, 0));
    assert_ne!(v1, v2);
    writer.close_clean().unwrap();

    let reopened = Writer::open(directory.path()).unwrap();
    assert_ne!(reopened.session(), id);
    assert_eq!(reopened.history(), (0, 0));
    assert_eq!(reopened.current_version(), Some(v2));
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current().unwrap().identity_watermark(), retired);
    let note = reopened.current().unwrap().describe_note(g1()).unwrap();
    assert_eq!(note.event, g1_event());
    assert_eq!(note.fingering().unwrap().fret().get(), 2);
    assert_eq!(note.sounding().unwrap().midi(), 66);
    assert_eq!(
        note.written().unwrap(),
        pitch(Step::F, Alteration::Sharp, 5)
    );
}

#[test]
fn adoption_refusals_leave_the_editor_and_destination_usable() {
    let directory = TempProject::new().unwrap();
    assert!(matches!(
        Writer::adopt(directory.path(), &mut None),
        Err(Error::NoDocument)
    ));
    let mut media = Some(editor(Fixture::shared(120).project));
    assert!(matches!(
        Writer::adopt(directory.path(), &mut media),
        Err(Error::Unsupported(_))
    ));
    assert!(media.is_some());
    let score = score_only();
    let mark = score.timeline().tempo().changes()[0].mark();
    let timeline = score
        .timeline()
        .clone()
        .with_written_tempos([WrittenTempo::new(at(1, 0), mark)])
        .unwrap();
    let unsupported = Project::new(score.id(), timeline, score.score().cloned()).unwrap();
    let mut unsupported = Some(editor(unsupported));
    assert!(matches!(
        Writer::adopt(directory.path(), &mut unsupported),
        Err(Error::Unsupported(
            "authored repeat markers or written tempos"
        ))
    ));
    assert!(unsupported.is_some());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);

    let mut live = editor(score_only());
    let id = live.session();
    let edit = request(live.snapshot(), id, 1, fret(2));
    let edited = live.submit(edit.clone()).unwrap();
    live.submit(request(live.snapshot(), id, 2, Action::Undo))
        .unwrap();
    let snapshot = live.snapshot().clone();
    let mut live = Some(live);
    let artifact = directory.path().join("keep");
    std::fs::write(&artifact, b"existing data").unwrap();
    assert!(matches!(
        Writer::adopt(directory.path(), &mut live),
        Err(Error::Invalid(_))
    ));
    assert_eq!(std::fs::read(&artifact).unwrap(), b"existing data");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    let live = live.as_mut().unwrap();
    assert_eq!(live.session(), id);
    assert_eq!(live.snapshot(), &snapshot);
    assert_eq!(live.revision(), snapshot.revision());
    assert_eq!(live.undo_stack().len(), 0);
    assert_eq!(live.redo_stack().len(), 1);
    assert_eq!(live.submit(edit).unwrap(), edited);
    assert_eq!(live.revision(), snapshot.revision());
    assert!(matches!(
        live.submit(request(live.snapshot(), id, 3, Action::Redo))
            .unwrap()
            .outcome,
        Outcome::Redone { .. }
    ));
}

#[test]
fn prepared_adoption_can_be_abandoned_or_retried_with_live_history() {
    let destination = TempProject::new().unwrap();
    let occupied = TempProject::new().unwrap();
    let artifact = occupied.path().join("keep");
    std::fs::write(&artifact, b"existing data").unwrap();

    let mut live = editor(score_only());
    let session = live.session();
    for (number, action) in [(1, fret(1)), (2, fret(2)), (3, Action::Undo)] {
        live.submit(request(live.snapshot(), session, number, action))
            .unwrap();
    }
    let before = live.snapshot().clone();
    let mut editor = Some(live);
    let assert_editor_retained = |editor: &Option<CommandService>| {
        let live = editor.as_ref().unwrap();
        assert_eq!(live.session(), session);
        assert_eq!(live.snapshot(), &before);
        assert_eq!(live.undo_stack().len(), 1);
        assert_eq!(live.redo_stack().len(), 1);
    };

    drop(Writer::prepare_adoption(&mut editor).unwrap());
    assert_editor_retained(&editor);
    assert_eq!(std::fs::read_dir(destination.path()).unwrap().count(), 0);

    let prepared = Writer::prepare_adoption(&mut editor).unwrap();
    assert!(matches!(
        prepared.finish(occupied.path()),
        Err(Error::Invalid(_))
    ));
    assert_editor_retained(&editor);
    assert_eq!(std::fs::read(&artifact).unwrap(), b"existing data");
    assert_eq!(std::fs::read_dir(occupied.path()).unwrap().count(), 1);

    let prepared = Writer::prepare_adoption(&mut editor).unwrap();
    assert_eq!(std::fs::read_dir(destination.path()).unwrap().count(), 0);
    let writer = prepared.finish(destination.path()).unwrap();
    assert!(editor.is_none());
    assert_eq!(writer.session(), session);
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.history(), (1, 1));
    assert!(writer.current_version().is_none());
    assert!(writer.is_dirty());
}

#[test]
fn edited_batch_and_exact_envelopes_survive_recovery() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::adopt(directory.path(), &mut Some(editor(score_only()))).unwrap();
    let original = writer.current().unwrap().clone();
    let v1 = save(&mut writer, 1);
    let event = g1_event();
    let note = g1();
    let inserted_at = at(3, 1);
    let written = pitch(Step::G, Alteration::Flat, 5);
    let shorter = WrittenValue::with_tuplet(NoteValue::Eighth, 1, TupletRatio::TRIPLET).unwrap();
    let revoice = Edit::ChangeWrittenPitch {
        note,
        written,
        string: None,
    };
    let durable = writer.request(
        op(2),
        Intent::Edit(vec![
            Edit::InsertNote {
                voice: voice(),
                at: inserted_at,
                value: quarter(),
                input: NoteInput::Written {
                    pitch: pitch(Step::E, Alteration::Natural, 5),
                    string: string(2),
                },
            },
            Edit::InsertRest {
                voice: voice(),
                at: at(3, 2),
                value: quarter(),
            },
            Edit::AddChordTone {
                event,
                input: NoteInput::Written {
                    pitch: pitch(Step::G, Alteration::Natural, 4),
                    string: string(3),
                },
            },
            Edit::ChangeFret {
                note,
                fingering: Fingering::new(string(1), Fret::new(2)),
                key: KeySignature::new(1).unwrap(),
            },
            revoice,
            Edit::ChangeDuration {
                event,
                value: shorter,
            },
        ]),
    );
    let edit = editor_request(&durable);
    let accepted = writer.submit_editor(edit.clone()).unwrap().unwrap();
    assert_eq!(accepted.operation, edit.operation);
    let Outcome::Edited {
        transaction,
        results,
        region,
        ..
    } = accepted.outcome
    else {
        panic!("edit receipt");
    };
    let [
        CommandResult::NoteInserted {
            event: inserted_event,
            note: inserted,
        },
        CommandResult::RestInserted { event: rest },
        CommandResult::ChordToneAdded {
            event: chord,
            note: added,
        },
        CommandResult::FretChanged { note: moved },
        CommandResult::WrittenPitchChanged { note: spelled },
        CommandResult::DurationChanged { event: shortened },
    ] = results.as_slice()
    else {
        panic!("ordered results: {results:?}");
    };
    assert_eq!(
        (*chord, *moved, *spelled, *shortened),
        (event, note, note, event)
    );
    assert_ne!(*added, note);
    let persisted = writer.lookup(&durable).unwrap().unwrap();
    assert!(matches!(
        &persisted.effect,
        Effect::Edited(t, assigned)
            if t.id == transaction && t.session == writer.session()
                && assigned == &[
                    Assigned::Note(*inserted_event, *inserted),
                    Assigned::Rest(*rest),
                    Assigned::ChordTone(event, *added)
                ]
    ));
    assert_eq!(writer.history(), (1, 0));
    let edited = writer.current().unwrap().clone();
    let principal = edited.describe_note(note).unwrap();
    assert_eq!(principal.event, event);
    assert_eq!(principal.fingering().unwrap().fret().get(), 2);
    assert_eq!(principal.written(), Some(written));
    assert_eq!(principal.written_value, shorter);
    assert_eq!(principal.midi(), Some(66));
    assert_eq!(edited.describe_note(*added).unwrap().event, event);
    assert_eq!(
        edited.describe_note(*inserted).unwrap().position,
        inserted_at
    );

    let undo = next(&writer, 3, Action::Undo);
    let undone = writer.submit_editor(undo.clone()).unwrap().unwrap();
    assert!(
        matches!(undone.outcome, Outcome::Undone { region: restored, undone, .. }
        if restored == region && !region.is_empty() && undone == transaction)
    );
    assert_eq!(writer.current(), Some(&original));
    assert_eq!(writer.history(), (0, 1));
    let generation = writer.generation();
    assert!(writer.submit_editor(undo).unwrap().is_none());
    assert!(writer.submit_editor(edit.clone()).unwrap().is_none());
    assert_eq!(writer.generation(), generation);
    let redone = writer
        .submit_editor(next(&writer, 4, Action::Redo))
        .unwrap()
        .unwrap();
    assert!(
        matches!(redone.outcome, Outcome::Redone { region: restored, redone, .. }
        if restored == region && redone == transaction)
    );
    assert_eq!(writer.current(), Some(&edited));

    let written = pitch(Step::B, Alteration::Natural, 4);
    let remove = writer.request(
        op(5),
        Intent::Edit(vec![
            Edit::DeleteNote { note: *added },
            Edit::DeleteEvent {
                event: *inserted_event,
            },
            Edit::ChangeWrittenPitch {
                note,
                written,
                string: Some(string(2)),
            },
        ]),
    );
    let accepted = writer
        .submit_editor(editor_request(&remove))
        .unwrap()
        .unwrap();
    assert!(matches!(
        accepted.outcome,
        Outcome::Edited { results, .. }
            if results == [
                CommandResult::NoteDeleted { note: *added, event_deleted: false },
                CommandResult::EventDeleted { event: *inserted_event, notes: vec![*inserted] },
                CommandResult::WrittenPitchChanged { note }
            ]
    ));
    let removed = writer.lookup(&remove).unwrap().unwrap();
    let dirty = writer.current().unwrap().clone();
    assert!(dirty.describe_note(*added).is_none());
    assert!(dirty.describe_note(*inserted).is_none());
    let principal = dirty.describe_note(note).unwrap();
    assert_eq!(principal.event, event);
    assert_eq!(principal.fingering().unwrap().string(), string(2));
    assert_eq!(principal.written(), Some(written));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(v1));
    assert_eq!(writer.current(), Some(&original));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &dirty);
    for (envelope, original) in [(&durable, persisted), (&remove, removed)] {
        let exact = Durable::from_bytes(&envelope.to_bytes().unwrap()).unwrap();
        assert_eq!(envelope, &exact);
        assert_eq!(writer.lookup(&exact).unwrap(), Some(original));
    }
    assert!(writer.submit_editor(edit).unwrap().is_none());
    assert!(
        writer
            .submit_editor(editor_request(&remove))
            .unwrap()
            .is_none()
    );
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&dirty));
    assert_eq!(writer.current().unwrap().revision(), dirty.revision());
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.is_dirty());
}

fn editor_request(request: &Durable) -> Request {
    let Intent::Edit(batch) = &request.intent else {
        panic!("durable edit");
    };
    Request {
        project: request.scope.project,
        session: request.session,
        expected: request.expected,
        operation: request.operation,
        action: edits(batch.iter().cloned().map(Command::from).collect()),
    }
}

#[test]
fn rejected_batch_reports_string_choices_and_retires_allocated_ids() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::adopt(directory.path(), &mut Some(editor(score_only()))).unwrap();
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let rest = Edit::InsertRest {
        voice: voice(),
        at: at(3, 0),
        value: quarter(),
    };
    let envelope = writer.request(
        op(1),
        Intent::Edit(vec![
            rest.clone(),
            Edit::ChangeWrittenPitch {
                note: g1(),
                written: pitch(Step::B, Alteration::Natural, 4),
                string: None,
            },
        ]),
    );
    let refused = editor_request(&envelope);
    let error = writer.submit_editor(refused.clone()).unwrap_err();
    assert!(matches!(
        error,
        Error::Command(error) if matches!(
            *error, CommandError::Rejected { command: 1, reason: Rejection::ChooseString(ref choices) }
                if choices.iter().any(|stop| stop.string() == string(2) && stop.fret().get() == 0)
        )
    ));
    let after = writer.current().unwrap();
    let retired = after.identity_watermark();
    assert!(retired > before.identity_watermark());
    assert_eq!(after, &before);
    assert_eq!(after.revision(), before.revision());
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.generation(), generation + 1);
    assert!(writer.lookup(&envelope).unwrap().is_none());
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(
        writer
            .recovery_snapshot(&offer)
            .unwrap()
            .identity_watermark(),
        retired
    );
    writer.accept_recovery(&offer).unwrap();
    assert!(matches!(
        writer.submit_editor(refused),
        Err(Error::UnknownOutcome)
    ));
    let accepted = writer
        .submit_editor(next(&writer, 2, edits(vec![rest.into()])))
        .unwrap()
        .unwrap();
    assert!(matches!(
        accepted.outcome,
        Outcome::Edited { results, .. }
            if matches!(results.as_slice(), [CommandResult::RestInserted { event }]
                if event.to_bytes() > retired)
    ));
}

#[test]
fn editor_refuses_conflicts_unsupported_intents_and_wrong_scope() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::adopt(directory.path(), &mut Some(editor(score_only()))).unwrap();
    let edit = next(&writer, 1, fret(2));
    writer.submit_editor(edit.clone()).unwrap().unwrap();
    let pending = writer.save_request(op(2)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&pending).unwrap() else {
        panic!("Save ticket");
    };
    assert!(matches!(
        writer.submit_editor(next(&writer, 2, Action::Undo)),
        Err(Error::OperationConflict)
    ));
    writer.finish_save(&ticket).unwrap();

    let generation = writer.generation();
    for changed in [
        Request {
            action: fret(3),
            ..edit.clone()
        },
        Request {
            action: Action::Undo,
            ..edit.clone()
        },
        Request {
            expected: Revision::new(77),
            ..edit.clone()
        },
        Request {
            session: SessionId::new(78).unwrap(),
            ..edit.clone()
        },
        next(&writer, 2, Action::Undo),
    ] {
        assert!(matches!(
            writer.submit_editor(changed),
            Err(Error::OperationConflict)
        ));
    }
    assert!(matches!(
        writer.begin_save(&writer.save_request(edit.operation).unwrap()),
        Err(Error::OperationConflict)
    ));
    assert!(matches!(
        writer.submit_editor(Request {
            project: ProjectId::new(99).unwrap(),
            ..next(&writer, 3, Action::Undo)
        }),
        Err(Error::Scope)
    ));
    assert!(matches!(
        writer.submit_editor(Request {
            session: SessionId::new(99).unwrap(),
            ..next(&writer, 3, Action::Undo)
        }),
        Err(Error::UnknownOutcome)
    ));
    assert!(matches!(
        writer.submit_editor(Request {
            expected: Revision::new(0),
            ..next(&writer, 3, Action::Undo)
        }),
        Err(Error::StaleRequest)
    ));
    for action in [
        Action::Propose {
            commands: vec![],
            playability: Playability::Report,
        },
        Action::Edit {
            commands: vec![],
            playability: Playability::Require,
        },
        edits(vec![Command::DeleteEvent {
            event: EventRef::Inserted(0),
        }]),
    ] {
        assert!(matches!(
            writer.submit_editor(next(&writer, 3, action)),
            Err(Error::Unsupported(_))
        ));
    }
    assert!(matches!(
        writer.submit_editor(next(
            &writer,
            3,
            edits(vec![Command::DeleteNote { note: g1() }; 257])
        )),
        Err(Error::Limit("edit batch"))
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(
        writer
            .current()
            .unwrap()
            .describe_note(g1())
            .unwrap()
            .midi(),
        Some(66)
    );
    assert!(writer.submit_editor(edit).unwrap().is_none());
    let discard = writer.discard_request(op(4)).unwrap();
    let changed = next(&writer, 4, Action::Undo);
    writer.discard_and_close(&discard).unwrap();
    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(matches!(
        writer.submit_editor(changed),
        Err(Error::OperationConflict)
    ));
}
