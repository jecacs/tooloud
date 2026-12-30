#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, op, quarter, save, voice};
use librecompose_project_core::{
    Action, BeatText, CommandError, Event, FrettedVibrato, MeasurePosition, MeasureRef, Note,
    NoteContent, NoteValue, PickStroke, Playability, Project, Rejection, Request as EditorRequest,
    WrittenValue,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn event_at(project: &Project, position: MeasurePosition) -> Option<&Event> {
    project.score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == position)
}

fn placement(at: MeasurePosition, notes: Vec<NoteContent>, text: &str) -> Edit {
    Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(at.measure()),
        offset: at.offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: Some(BeatText::new(text).unwrap()),
    }
}

#[test]
fn marked_placement_survives_undo_save_recovery_restore_and_retained_receipt() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let plain = save(&mut writer, 1);
    let notes = event_at(&fixture.project, at(1, 2))
        .unwrap()
        .notes()
        .iter()
        .map(Note::content)
        .collect();
    let target = at(3, 0);
    let label = "Léger & \"clair\"";
    let mut marked = placement(target, notes, label);
    let Edit::PlaceEvent {
        tremolo_bar_vibrato,
        pick_stroke,
        ..
    } = &mut marked
    else {
        panic!("one placed event");
    };
    *tremolo_bar_vibrato = Some(FrettedVibrato::Wide);
    *pick_stroke = Some(PickStroke::Up);
    let request = writer.request(op(2), Intent::Edit(vec![marked.clone()]));
    let retained = Request::from_bytes(&request.to_bytes().unwrap()).unwrap();
    assert_eq!(retained, request);
    let editor = EditorRequest {
        project: request.scope.project,
        session: request.session,
        operation: request.operation,
        expected: request.expected,
        action: Action::Edit {
            commands: vec![marked.clone().into()],
            playability: Playability::Report,
        },
    };
    assert!(writer.submit_editor(editor.clone()).unwrap().is_some());
    assert!(writer.submit_editor(editor).unwrap().is_none());
    let receipt = writer.lookup(&retained).unwrap().unwrap();
    let Effect::Edited(_, assigned) = &receipt.effect else {
        panic!("one new chord");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(_, first),
        Assigned::PlacedTone(_, second),
    ] = assigned.as_slice()
    else {
        panic!("one event with two tones");
    };

    writer.submit(&writer.request(op(3), Intent::Undo)).unwrap();
    let undone = writer.current().unwrap().clone();
    assert!(event_at(&undone, target).is_none());
    assert_eq!(writer.submit(&retained).unwrap(), receipt);
    assert_eq!(writer.current(), Some(&undone));
    assert_eq!(writer.history(), (0, 1));
    let Edit::PlaceEvent { beat_text, .. } = &mut marked else {
        panic!("one placed event");
    };
    *beat_text = Some(BeatText::new("Gently").unwrap());
    let conflicting = Request {
        intent: Intent::Edit(vec![marked]),
        ..retained.clone()
    };
    assert!(matches!(
        writer.submit(&conflicting),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.current(), Some(&undone));
    writer.submit(&writer.request(op(4), Intent::Redo)).unwrap();

    let marked_version = save(&mut writer, 5);
    let saved = writer.version(marked_version).unwrap().project;
    let diff = writer.diff(plain, marked_version).unwrap();
    let [change] = diff.events.as_slice() else {
        panic!("one new written event");
    };
    assert_eq!(change.id, *event);
    assert!(change.before.is_none());
    let after = change.after.as_ref().unwrap();
    assert_eq!(after.notes, [*first, *second]);
    assert_eq!(after.beat_text.as_ref().unwrap().as_str(), label);

    let half = WrittenValue::new(NoteValue::Half, 0).unwrap();
    writer
        .submit(&writer.request(
            op(6),
            Intent::Edit(vec![Edit::ChangeDuration {
                event: *event,
                value: half,
            }]),
        ))
        .unwrap();
    let interrupted = writer.current().unwrap().clone();
    assert_eq!(
        event_at(&interrupted, target)
            .unwrap()
            .beat_text()
            .unwrap()
            .as_str(),
        label
    );
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&saved));
    assert_eq!(writer.current_version(), Some(marked_version));
    let opened = event_at(writer.current().unwrap(), target).unwrap();
    assert_eq!(opened.id(), *event);
    assert_eq!(
        opened.notes().iter().map(Note::id).collect::<Vec<_>>(),
        [*first, *second]
    );
    assert_eq!(opened.beat_text().unwrap().as_str(), label);
    assert_eq!(opened.tremolo_bar_vibrato(), Some(FrettedVibrato::Wide));
    assert_eq!(opened.pick_stroke(), Some(PickStroke::Up));
    assert_eq!(writer.submit(&retained).unwrap(), receipt);

    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &interrupted);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&interrupted));
    assert_eq!(writer.history(), (0, 0));
    writer
        .submit(&writer.request(op(7), Intent::Restore(plain)))
        .unwrap();
    assert!(event_at(writer.current().unwrap(), target).is_none());
    writer.submit(&writer.request(op(8), Intent::Undo)).unwrap();
    assert_eq!(writer.current().unwrap().score(), interrupted.score());
    writer.submit(&writer.request(op(9), Intent::Redo)).unwrap();
    let cleared_version = save(&mut writer, 10);
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(event_at(writer.current().unwrap(), target).is_none());
    assert_eq!(writer.current_version(), Some(cleared_version));
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.submit(&retained).unwrap(), receipt);
    assert!(event_at(writer.current().unwrap(), target).is_none());
}

#[test]
fn marked_rest_rejects_the_entire_batch_and_preserves_history() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let note = event_at(&fixture.project, at(1, 0)).unwrap().notes()[0].content();
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let saved = save(&mut writer, 1);
    writer
        .submit(&writer.request(op(2), fixture::fret(2)))
        .unwrap();
    writer.submit(&writer.request(op(3), Intent::Undo)).unwrap();
    let before = writer.current().unwrap().clone();
    assert_eq!(writer.history(), (0, 1));
    let bad = writer.request(
        op(4),
        Intent::Edit(vec![
            placement(at(3, 0), vec![note], "Lightly"),
            placement(at(3, 1), vec![], "Gently"),
        ]),
    );
    assert!(matches!(
        writer.submit(&bad),
        Err(Error::Command(problem)) if *problem == CommandError::Rejected {
            command: 1,
            reason: Rejection::BeatTextTarget,
        }
    ));
    assert_eq!(writer.lookup(&bad).unwrap(), None);
    assert_eq!(writer.history(), (0, 1));
    assert_eq!(writer.current_version(), Some(saved));
    let after = writer.current().unwrap();
    assert_eq!(after.revision(), before.revision());
    assert_eq!(after.score(), before.score());
}
