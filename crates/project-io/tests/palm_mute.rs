#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandResult, CommandService, MeasureRef, Note, NoteContent, NoteId, Outcome,
    Playability, Project, Request as EditorRequest, SessionId,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn source_chord(project: &Project) -> &[Note] {
    let guitar = &project.score().unwrap().parts()[0];
    guitar.staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == at(1, 2))
        .unwrap()
        .notes()
}

fn place(quarter_offset: i64, notes: Vec<NoteContent>) -> Edit {
    Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(bar(3)),
        offset: at(3, quarter_offset).offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }
}

fn assert_marks(project: &Project, note: NoteId, palm_mute: bool, let_ring: bool) {
    let description = project.describe_note(note).unwrap();
    assert_eq!(description.palm_mute(), palm_mute);
    assert_eq!(description.let_ring(), let_ring);
}

#[test]
fn placed_palm_mute_stays_on_its_tone_in_a_mixed_chord() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let [muted, ringing] = source_chord(&fixture.project) else {
        panic!("two source tones");
    };
    let (NoteContent::Fretted(muted), NoteContent::Fretted(ringing)) =
        (muted.content(), ringing.content())
    else {
        panic!("two fretted tones");
    };
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let v1 = save(&mut writer, 1);
    let palm = NoteContent::Fretted(muted.with_palm_mute(true));
    let ring = NoteContent::Fretted(ringing.with_let_ring(true));
    let placement = writer.request(
        op(2),
        Intent::Edit(vec![place(0, vec![palm, ring]), place(1, vec![palm])]),
    );
    let wire = placement.to_bytes().unwrap();
    let placed = writer.submit(&Request::from_bytes(&wire).unwrap()).unwrap();
    let Effect::Edited(_, ids) = &placed.effect else {
        panic!("placed chord receipt");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(owner, muted_id),
        Assigned::PlacedTone(mate_owner, ringing_id),
        Assigned::PlacedEvent(single),
        Assigned::PlacedTone(single_owner, single_id),
    ] = ids.as_slice()
    else {
        panic!("one chord and one single-note event");
    };
    assert_eq!(owner, event);
    assert_eq!(mate_owner, event);
    assert_eq!(single_owner, single);
    let project = writer.current().unwrap();
    assert_marks(project, *muted_id, true, false);
    assert_marks(project, *ringing_id, false, true);
    assert_marks(project, *single_id, true, false);
    assert_eq!(project.describe_note(*muted_id).unwrap().event, *event);
    assert_eq!(
        project.describe_note(*single_id).unwrap().position,
        at(3, 1)
    );

    let before_rejection = project.clone();
    let generation = writer.generation();
    let contradictory = NoteContent::Fretted(muted.with_palm_mute(true).with_let_ring(true));
    let invalid = writer.request(op(3), Intent::Edit(vec![place(2, vec![contradictory])]));
    assert!(matches!(
        writer.submit(&invalid),
        Err(Error::Invalid("conflicting note marks"))
    ));
    assert_eq!(writer.current(), Some(&before_rejection));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.versions(None, 8).unwrap(), [v1]);
    assert!(writer.lookup(&invalid).unwrap().is_none());
    assert_eq!(writer.lookup(&placement).unwrap().as_ref(), Some(&placed));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(v1));
    assert!(writer.current().unwrap().describe_note(*muted_id).is_none());
    let offer = writer.recovery_offer().unwrap();
    let recovered = writer.recovery_snapshot(&offer).unwrap();
    assert_eq!(recovered, &before_rejection);
    assert_marks(recovered, *muted_id, true, false);
    assert_marks(recovered, *ringing_id, false, true);
    assert_marks(recovered, *single_id, true, false);
    assert_eq!(writer.submit(&placement).unwrap(), placed);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    let v2 = save(&mut writer, 4);
    writer.close_clean().unwrap();

    let reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.versions(None, 8).unwrap(), [v1, v2]);
    assert_eq!(reopened.current(), Some(&before_rejection));
    assert!(
        reopened
            .version(v1)
            .unwrap()
            .project
            .describe_note(*single_id)
            .is_none()
    );
    assert_eq!(reopened.lookup(&placement).unwrap(), Some(placed));
}

#[test]
fn adopted_palm_mute_keeps_history_and_saved_versions() {
    let directory = TempProject::new().unwrap();
    let project = Fixture::shared(120).project;
    let project = Project::new(
        project.id(),
        project.timeline().clone(),
        project.score().cloned(),
    )
    .unwrap();
    let [muted, ringing] = source_chord(&project) else {
        panic!("two source tones");
    };
    let (muted, ringing) = (muted.id(), ringing.id());
    let session = SessionId::new(47).unwrap();
    let mut service = CommandService::open(project, session);
    let edit = |project: &Project, operation, commands| EditorRequest {
        project: project.id(),
        session,
        operation: op(operation),
        expected: project.revision(),
        action: Action::Edit {
            commands,
            playability: Playability::Report,
        },
    };
    service
        .submit(edit(
            service.snapshot(),
            1,
            vec![
                Command::SetPalmMute {
                    note: muted,
                    enabled: true,
                },
                Command::SetLetRing {
                    note: ringing,
                    enabled: true,
                },
            ],
        ))
        .unwrap();

    let mut scratch = Some(service);
    let mut writer = Writer::adopt(directory.path(), &mut scratch).unwrap();
    assert!(scratch.is_none());
    assert!(writer.current_version().is_none());
    assert_eq!(writer.history(), (1, 0));
    assert_marks(writer.current().unwrap(), muted, true, false);
    assert_marks(writer.current().unwrap(), ringing, false, true);
    let v1 = save(&mut writer, 2);
    let original_muted = writer.current().unwrap().describe_note(muted).unwrap();
    let original_ringing = writer.current().unwrap().describe_note(ringing).unwrap();

    let clear = writer.request(
        op(3),
        Intent::Edit(vec![Edit::SetPalmMute {
            note: muted,
            enabled: false,
        }]),
    );
    let editor = edit(
        writer.current().unwrap(),
        3,
        vec![Command::SetPalmMute {
            note: muted,
            enabled: false,
        }],
    );
    let core = writer.submit_editor(editor.clone()).unwrap().unwrap();
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = core.outcome
    else {
        panic!("clearing Palm mute changes the score");
    };
    assert_eq!(results, [CommandResult::PalmMuteChanged { note: muted }]);
    let receipt = writer.lookup(&clear).unwrap().unwrap();
    assert!(
        matches!(&receipt.effect, Effect::Edited(edit, ids) if edit.id == transaction && ids.is_empty())
    );
    assert_marks(writer.current().unwrap(), muted, false, false);
    assert_eq!(writer.history(), (2, 0));
    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert_eq!(
        writer.current().unwrap().describe_note(muted),
        Some(original_muted.clone())
    );
    assert_eq!(writer.history(), (1, 1));

    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let exact = Request::from_bytes(&clear.to_bytes().unwrap()).unwrap();
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    assert!(writer.submit_editor(editor).unwrap().is_none());
    let conflict = Request {
        intent: Intent::Edit(vec![Edit::SetPalmMute {
            note: muted,
            enabled: true,
        }]),
        ..exact.clone()
    };
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    let invalid = writer.request(
        op(5),
        Intent::Edit(vec![
            Edit::SetPalmMute {
                note: muted,
                enabled: false,
            },
            Edit::SetPalmMute {
                note: ringing,
                enabled: true,
            },
        ]),
    );
    assert!(matches!(writer.submit(&invalid), Err(Error::Command(_))));
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));
    assert_eq!(writer.versions(None, 8).unwrap(), [v1]);
    assert!(writer.lookup(&invalid).unwrap().is_none());
    assert_eq!(writer.lookup(&exact).unwrap().as_ref(), Some(&receipt));

    let unchanged = writer.request(
        op(5),
        Intent::Edit(vec![Edit::SetPalmMute {
            note: muted,
            enabled: true,
        }]),
    );
    let noop = writer.submit(&unchanged).unwrap();
    assert_eq!(noop.revision, unchanged.expected);
    assert_eq!(noop.effect, Effect::Unchanged);
    assert_eq!(writer.history(), (1, 1));
    writer.submit(&writer.request(op(6), Intent::Redo)).unwrap();
    assert_marks(writer.current().unwrap(), muted, false, false);
    assert_eq!(
        writer.current().unwrap().describe_note(ringing),
        Some(original_ringing)
    );
    let v2 = save(&mut writer, 7);
    let diff = writer.diff(v1, v2).unwrap();
    assert!(diff.events.is_empty());
    assert_eq!(diff.notes.len(), 1);
    assert_eq!(diff.notes[0].id, muted);
    assert_eq!(diff.notes[0].before.as_ref(), Some(&original_muted));
    assert_eq!(
        diff.notes[0].after,
        writer.current().unwrap().describe_note(muted)
    );
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_ne!(reopened.session(), session);
    assert_eq!(reopened.history(), (0, 0));
    assert_eq!(reopened.current_version(), Some(v2));
    assert_marks(&reopened.version(v1).unwrap().project, muted, true, false);
    assert_marks(reopened.current().unwrap(), muted, false, false);
    assert_marks(reopened.current().unwrap(), ringing, false, true);
    assert_eq!(reopened.submit(&exact).unwrap(), receipt);
    assert!(matches!(
        reopened.submit(&conflict),
        Err(Error::OperationConflict)
    ));
}
