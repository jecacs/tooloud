#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandError, Event,
    FrettedVibrato::Wide,
    MeasurePosition, MeasureRef, Note, NoteContent,
    PickStroke::{Down, Up},
    Playability, Project, Rejection, Request as EditorRequest,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn event_at(project: &Project, position: MeasurePosition) -> &Event {
    project.score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == position)
        .unwrap()
}

#[test]
fn placed_pick_strokes_survive_save_fresh_open_recovery_and_operation_replay() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let notes: Vec<_> = event_at(&fixture.project, at(1, 2))
        .notes()
        .iter()
        .map(Note::content)
        .collect();
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let plain = save(&mut writer, 1);
    let place = |quarter_in_bar, notes: Vec<NoteContent>, stroke, vibrato| Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(bar(3)),
        offset: at(3, quarter_in_bar).offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato: vibrato,
        pick_stroke: Some(stroke),
        beat_text: None,
    };

    let up = writer.request(
        op(2),
        Intent::Edit(vec![place(0, notes.clone(), Up, Some(Wide))]),
    );
    let edit = EditorRequest {
        project: up.scope.project,
        session: up.session,
        operation: up.operation,
        expected: up.expected,
        action: Action::Edit {
            commands: vec![Command::PlaceEvent {
                voice: voice(),
                measure: MeasureRef::Existing(bar(3)),
                offset: at(3, 0).offset(),
                value: quarter(),
                notes: notes.clone(),
                tremolo_bar_vibrato: Some(Wide),
                pick_stroke: Some(Up),
                beat_text: None,
            }],
            playability: Playability::Report,
        },
    };
    assert!(writer.submit_editor(edit.clone()).unwrap().is_some());
    assert!(writer.submit_editor(edit).unwrap().is_none());
    let up_receipt = writer.lookup(&up).unwrap().unwrap();
    let Effect::Edited(_, assigned) = &up_receipt.effect else {
        panic!("one new chord");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(_, first),
        Assigned::PlacedTone(_, second),
    ] = assigned.as_slice()
    else {
        panic!("one event and two tones");
    };
    let marked = save(&mut writer, 3);
    let saved = writer.version(marked).unwrap().project;
    let delta = writer.diff(plain, marked).unwrap();
    let [change] = delta.events.as_slice() else {
        panic!("one new written event");
    };
    assert_eq!(change.id, *event);
    assert_eq!(change.before, None);
    let after = change.after.as_ref().unwrap();
    assert_eq!(after.at, at(3, 0));
    assert_eq!(after.notes, [*first, *second]);
    assert_eq!(after.pick_stroke, Some(Up));
    assert_eq!(after.tremolo_bar_vibrato, Some(Wide));

    let down = place(1, vec![notes[1]], Down, None);
    let bad = writer.request(
        op(4),
        Intent::Edit(vec![down.clone(), place(2, vec![], Up, None)]),
    );
    let history = writer.history();
    let before = writer.current().unwrap().clone();
    let Err(Error::Command(problem)) = writer.submit(&bad) else {
        panic!("the core must own the typed placement refusal");
    };
    assert_eq!(
        *problem,
        CommandError::Rejected {
            command: 1,
            reason: Rejection::PickStrokeTarget
        }
    );
    assert_eq!(writer.lookup(&bad).unwrap(), None);
    assert_eq!(writer.history(), history);
    assert_eq!(writer.current_version(), Some(marked));
    let after = writer.current().unwrap();
    assert_eq!(after.revision(), before.revision());
    assert_eq!(after.score(), before.score());

    let down = writer.request(op(4), Intent::Edit(vec![down]));
    let down = Request::from_bytes(&down.to_bytes().unwrap()).unwrap();
    let down_receipt = writer.submit(&down).unwrap();
    let interrupted = writer.current().unwrap().clone();
    assert_eq!(event_at(&interrupted, at(3, 1)).pick_stroke(), Some(Down));
    assert_eq!(event_at(&interrupted, at(3, 1)).tremolo_bar_vibrato(), None);
    assert_eq!(event_at(&interrupted, at(3, 0)).id(), *event);
    assert_eq!(event_at(&interrupted, at(3, 0)).pick_stroke(), Some(Up));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&saved));
    assert_eq!(writer.current_version(), Some(marked));
    let restored = event_at(writer.current().unwrap(), at(3, 0));
    assert_eq!(restored.id(), *event);
    assert_eq!(restored.pick_stroke(), Some(Up));
    assert_eq!(restored.tremolo_bar_vibrato(), Some(Wide));
    for (request, receipt) in [(&up, up_receipt.clone()), (&down, down_receipt)] {
        assert_eq!(writer.submit(request).unwrap(), receipt);
    }
    let inverted = Request {
        intent: Intent::Edit(vec![place(0, notes, Down, Some(Wide))]),
        ..up.clone()
    };
    assert!(matches!(
        writer.submit(&inverted),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.current(), Some(&saved));
    assert_eq!(writer.history(), (0, 0));

    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &interrupted);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&interrupted));
    assert_eq!(writer.history(), (0, 0));
    let restore = writer.request(op(5), Intent::Restore(plain));
    writer.submit(&restore).unwrap();
    assert!(writer.current().unwrap().describe_note(*first).is_none());
    assert_eq!(writer.submit(&up).unwrap(), up_receipt);
    writer.submit(&writer.request(op(6), Intent::Undo)).unwrap();
    assert_eq!(writer.current().unwrap().score(), interrupted.score());
}
