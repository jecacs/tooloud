#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, g1_event, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandError, CommandResult, Event, EventId, FrettedArticulation,
    FrettedVibrato::{self, Slight, Wide},
    MeasurePosition, MeasureRef, Note, NoteContent, NoteRef, Outcome, Playability, Project,
    Rejection, Request as EditorRequest, StructureError,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn event_at(project: &Project, position: MeasurePosition) -> &Event {
    project.score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == position)
        .unwrap()
}

fn set(event: EventId, vibrato: Option<FrettedVibrato>) -> Intent {
    Intent::Edit(vec![Edit::SetTremoloBarVibrato { event, vibrato }])
}

fn place(notes: Vec<NoteContent>, tremolo_bar_vibrato: Option<FrettedVibrato>) -> Intent {
    Intent::Edit(vec![Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(bar(3)),
        offset: at(3, 0).offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato,
        pick_stroke: None,
        beat_text: None,
    }])
}

#[test]
fn event_width_survives_save_restore_recovery_and_durable_retries() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let source = at(1, 2);
    let source_event = event_at(&fixture.project, source);
    let event = source_event.id();
    let [first, second] = source_event.notes() else {
        panic!("source event has two tones");
    };
    let source_notes = [first.id(), second.id()];
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let initial = writer.request(
        op(1),
        Intent::Edit(vec![
            Edit::SetVibrato {
                note: first.id(),
                vibrato: Some(Slight),
            },
            Edit::SetTremoloBarVibrato {
                event,
                vibrato: Some(Slight),
            },
        ]),
    );
    let edited = writer
        .submit_editor(EditorRequest {
            project: initial.scope.project,
            session: initial.session,
            operation: initial.operation,
            expected: initial.expected,
            action: Action::Edit {
                commands: vec![
                    Command::SetVibrato {
                        note: first.id(),
                        vibrato: Some(Slight),
                    },
                    Command::SetTremoloBarVibrato {
                        event,
                        vibrato: Some(Slight),
                    },
                ],
                playability: Playability::Report,
            },
        })
        .unwrap()
        .unwrap();
    assert!(matches!(edited.outcome, Outcome::Edited { results, .. }
        if matches!(&results[..], [_, CommandResult::TremoloBarVibratoChanged { event: changed }]
            if *changed == event)));
    let initial_receipt = writer.lookup(&initial).unwrap().unwrap();
    let v1 = save(&mut writer, 2);
    let saved_first = writer.version(v1).unwrap().project;
    assert_eq!(
        event_at(&saved_first, source).tremolo_bar_vibrato(),
        Some(Slight)
    );

    let wide = writer.request(op(3), set(event, Some(Wide)));
    let stale = writer.request(op(4), set(event, None));
    let wide_receipt = writer.submit(&wide).unwrap();
    assert!(matches!(&wide_receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    let v2 = save(&mut writer, 5);
    let saved_wide = writer.version(v2).unwrap().project;
    let diff = writer.diff(v1, v2).unwrap();
    let [change] = diff.events.as_slice() else {
        panic!("exactly one event changed");
    };
    assert_eq!(change.id, event);
    for (facts, width) in [(&change.before, Slight), (&change.after, Wide)] {
        let facts = facts.as_ref().unwrap();
        assert_eq!(facts.tremolo_bar_vibrato, Some(width));
        assert_eq!(facts.notes, source_notes);
        assert_eq!(facts.at, source);
    }
    assert!(diff.notes.is_empty());
    assert!(diff.score_changed);
    assert!(!diff.timeline_changed && !diff.media_changed && !diff.song_metadata_changed);
    assert_eq!(event_at(&saved_wide, at(1, 0)).id(), g1_event());
    assert_eq!(event_at(&saved_wide, at(1, 0)).tremolo_bar_vibrato(), None);

    let original = event_at(&saved_wide, source);
    let notes: Vec<_> = original.notes().iter().map(Note::content).collect();
    let placement = writer.request(op(6), place(notes.clone(), original.tremolo_bar_vibrato()));
    let placement = Request::from_bytes(&placement.to_bytes().unwrap()).unwrap();
    let placement_receipt = writer.submit(&placement).unwrap();
    let Effect::Edited(_, assigned) = &placement_receipt.effect else {
        panic!("placement receipt");
    };
    let [
        Assigned::PlacedEvent(copy),
        Assigned::PlacedTone(first_owner, copied_first),
        Assigned::PlacedTone(second_owner, copied_second),
    ] = assigned.as_slice()
    else {
        panic!("one new event and two tones");
    };
    assert_eq!((*first_owner, *second_owner), (*copy, *copy));
    assert_ne!(*copy, event);
    assert!(!source_notes.contains(copied_first));
    assert!(!source_notes.contains(copied_second));
    assert_ne!(copied_first, copied_second);
    let destination = at(3, 0);
    let placed = event_at(writer.current().unwrap(), destination);
    assert_eq!(placed.id(), *copy);
    assert_eq!(placed.tremolo_bar_vibrato(), Some(Wide));
    assert_eq!(
        placed.notes().iter().map(Note::content).collect::<Vec<_>>(),
        notes
    );
    assert_eq!(
        writer
            .current()
            .unwrap()
            .describe_note(*copied_first)
            .unwrap()
            .vibrato(),
        Some(Slight)
    );
    assert_eq!(
        writer
            .current()
            .unwrap()
            .describe_note(*copied_second)
            .unwrap()
            .vibrato(),
        None
    );

    let clear = writer.request(op(7), set(*copy, None));
    let clear_receipt = writer.submit(&clear).unwrap();
    assert_eq!(
        event_at(writer.current().unwrap(), destination).tremolo_bar_vibrato(),
        None
    );
    writer.submit(&writer.request(op(8), Intent::Undo)).unwrap();
    assert_eq!(
        event_at(writer.current().unwrap(), destination).tremolo_bar_vibrato(),
        Some(Wide)
    );
    let noop = writer.request(op(9), set(*copy, Some(Wide)));
    let history = writer.history();
    assert_eq!(writer.submit(&noop).unwrap().effect, Effect::Unchanged);
    assert_eq!(writer.current().unwrap().revision(), noop.expected);
    assert_eq!(writer.history(), history);
    writer
        .submit(&writer.request(op(10), Intent::Redo))
        .unwrap();
    assert_eq!(
        event_at(writer.current().unwrap(), destination).tremolo_bar_vibrato(),
        None
    );
    writer
        .submit(&writer.request(op(11), Intent::Undo))
        .unwrap();
    let interrupted = writer.current().unwrap().clone();
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&saved_wide));
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.history(), (0, 0));
    for (request, receipt) in [
        (&initial, initial_receipt),
        (&wide, wide_receipt),
        (&placement, placement_receipt),
        (&clear, clear_receipt),
    ] {
        assert_eq!(writer.submit(request).unwrap(), receipt);
    }
    for intent in [set(event, Some(Slight)), set(g1_event(), Some(Wide))] {
        assert!(matches!(
            writer.submit(&Request {
                intent,
                ..wide.clone()
            }),
            Err(Error::OperationConflict)
        ));
    }
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &interrupted);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&interrupted));
    assert_eq!(writer.history(), (0, 0));
    let restore = writer.request(op(12), Intent::Restore(v1));
    let restored = writer.submit(&restore).unwrap();
    assert_eq!(writer.current().unwrap().score(), saved_first.score());
    assert_eq!(writer.current_version(), Some(v2));
    writer
        .submit(&writer.request(op(13), Intent::Undo))
        .unwrap();
    assert_eq!(writer.current().unwrap().score(), interrupted.score());
    assert_eq!(writer.submit(&restore).unwrap(), restored);
    assert_eq!(writer.history(), (0, 1));
    writer
        .submit(&writer.request(op(14), Intent::Redo))
        .unwrap();
    assert_eq!(writer.current().unwrap().score(), saved_first.score());
    assert_eq!(writer.versions(None, 8).unwrap(), [v1, v2]);
}

#[test]
fn invalid_marked_placements_keep_typed_command_refusals() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let NoteContent::Fretted(tone) = event_at(&fixture.project, at(1, 0)).notes()[0].content()
    else {
        panic!("source tone is fretted");
    };
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let generation = writer.generation();
    let before = writer.current().unwrap().clone();
    for notes in [
        vec![],
        vec![NoteContent::Fretted(
            tone.with_articulation(Some(FrettedArticulation::Dead)),
        )],
    ] {
        let bad = writer.request(op(1), place(notes, Some(Wide)));
        let Err(Error::Command(problem)) = writer.submit(&bad) else {
            panic!("the core must own the typed placement refusal");
        };
        assert_eq!(
            *problem,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::TremoloBarVibratoTarget,
            }
        );
        assert_eq!(writer.lookup(&bad).unwrap(), None);
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.history(), (0, 0));
        assert_eq!(writer.current(), Some(&before));
    }
    let corrected = writer.request(op(1), place(vec![], None));
    assert!(matches!(
        writer.submit(&corrected).unwrap().effect,
        Effect::Edited(..)
    ));
}

#[test]
fn tie_to_marked_placement_refuses_as_a_core_edit_without_binding_the_operation() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let content = event_at(&fixture.project, at(1, 0)).notes()[0].content();
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let before = writer.current().unwrap().clone();
    let batch = |tremolo_bar_vibrato| {
        Intent::Edit(vec![
            Edit::PlaceEvent {
                voice: voice(),
                measure: MeasureRef::Existing(bar(3)),
                offset: at(3, 0).offset(),
                value: quarter(),
                notes: vec![content],
                tremolo_bar_vibrato,
                pick_stroke: None,
                beat_text: None,
            },
            Edit::PlaceEvent {
                voice: voice(),
                measure: MeasureRef::Existing(bar(3)),
                offset: at(3, 1).offset(),
                value: quarter(),
                notes: vec![content],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            },
            Edit::AddTie {
                from: NoteRef::Placed {
                    command: 0,
                    tone: 0,
                },
                to: NoteRef::Placed {
                    command: 1,
                    tone: 0,
                },
            },
        ])
    };
    let marked = writer.request(op(1), batch(Some(Wide)));
    let marked = Request::from_bytes(&marked.to_bytes().unwrap()).unwrap();
    let Err(Error::Command(problem)) = writer.submit(&marked) else {
        panic!("the core must own the typed tie refusal");
    };
    assert!(matches!(*problem, CommandError::Rejected {
        command: 2,
        reason: Rejection::InvalidTie(error),
    } if matches!(*error, StructureError::TremoloBarVibratoTie(_))));
    assert_eq!(writer.lookup(&marked).unwrap(), None);
    assert_eq!(writer.history(), (0, 0));
    let after = writer.current().unwrap();
    assert_eq!(after.revision(), before.revision());
    assert_eq!(after.score(), before.score());
    let corrected = writer.request(op(1), batch(None));
    assert!(matches!(
        writer.submit(&corrected).unwrap().effect,
        Effect::Edited(..)
    ));
}
