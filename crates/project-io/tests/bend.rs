#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, fret, g1, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Alteration, Command, CommandResult, CommandService, Fingering, Fret, FrettedBend,
    FrettedNote, MeasureRef, NoteContent, NoteDescription, NoteId, Outcome, Playability, Project,
    Request as EditorRequest, SessionId, SpelledPitch, Step, StringNumber,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

const EARLY_RISE: [[u8; 2]; 3] = [[0, 0], [35, 4], [100, 4]];
const LATE_RISE: [[u8; 2]; 3] = [[0, 0], [80, 4], [100, 4]];
const RELEASE: [[u8; 2]; 2] = [[0, 4], [100, 0]];

fn set(note: NoteId, bend: Option<FrettedBend>) -> Intent {
    Intent::Edit(vec![Edit::SetBend { note, bend }])
}

fn tone(project: &Project, note: NoteId) -> NoteDescription {
    project.describe_note(note).unwrap()
}

fn place(measure: u128, notes: Vec<NoteContent>) -> Intent {
    Intent::Edit(vec![Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(bar(measure)),
        offset: at(measure, 0).offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }])
}

#[test]
fn first_save_adopts_an_already_bent_scratch_score() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120).project;
    let project = Project::new(
        fixture.id(),
        fixture.timeline().clone(),
        fixture.score().cloned(),
    )
    .unwrap();
    let session = SessionId::new(1).unwrap();
    let mut editor = CommandService::open(project, session);
    let Intent::Edit(mut stop) = fret(3) else {
        panic!("fret edit")
    };
    editor
        .submit(EditorRequest {
            project: editor.snapshot().id(),
            session,
            operation: op(1),
            expected: editor.snapshot().revision(),
            action: Action::Edit {
                commands: vec![
                    stop.remove(0).into(),
                    Command::SetBend {
                        note: g1(),
                        bend: Some(FrettedBend::new(&RELEASE).unwrap()),
                    },
                ],
                playability: Playability::Report,
            },
        })
        .unwrap();
    let mut editor = Some(editor);
    let mut writer = Writer::adopt(directory.path(), &mut editor).unwrap();
    assert!(editor.is_none());
    assert_eq!(writer.history(), (1, 0));
    assert!(writer.current_version().is_none());
    let first = save(&mut writer, 2);
    writer.close_clean().unwrap();

    let writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.versions(None, 8).unwrap(), [first]);
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.history(), (0, 0));
    let saved = tone(writer.current().unwrap(), g1());
    assert_eq!(saved.bend().unwrap().points(), &RELEASE);
    assert_eq!(saved.midi(), Some(67));
    assert_eq!(saved.fingering().unwrap().fret().get(), 3);
}

#[test]
fn bends_survive_edit_retry_copy_save_compare_and_restore_on_one_unison() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let unison = [(1, 3), (2, 8)]
        .map(|(string, fret)| {
            NoteContent::Fretted(FrettedNote::new(
                SpelledPitch::new(Step::G, Alteration::Natural, 4).unwrap(),
                Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
            ))
        })
        .to_vec();
    let placed = writer
        .submit(&writer.request(op(1), place(3, unison)))
        .unwrap();
    let Effect::Edited(_, ids) = placed.effect else {
        panic!("placed chord receipt")
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(_, target),
        Assigned::PlacedTone(_, sibling),
    ] = ids.as_slice()
    else {
        panic!("one event and its two notes");
    };
    let (target, sibling) = (*target, *sibling);
    let unmarked = save(&mut writer, 2);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    let current = writer.current().unwrap();
    let plain = tone(current, target);
    let sibling_before = tone(current, sibling);
    for note in [&plain, &sibling_before] {
        assert_eq!(note.midi(), Some(67));
        assert_eq!(note.bend(), None);
        assert_eq!(note.event, *event);
        assert_eq!(note.position, at(3, 0));
    }

    let early = Some(FrettedBend::new(&EARLY_RISE).unwrap());
    let late = Some(FrettedBend::new(&LATE_RISE).unwrap());
    let request = writer.request(op(3), set(target, early));
    let editor = EditorRequest {
        project: request.scope.project,
        session: request.session,
        operation: request.operation,
        expected: request.expected,
        action: Action::Edit {
            commands: vec![Command::SetBend {
                note: target,
                bend: early,
            }],
            playability: Playability::Report,
        },
    };
    let accepted = writer.submit_editor(editor.clone()).unwrap().unwrap();
    assert!(matches!(accepted.outcome, Outcome::Edited { results, .. }
        if results == [CommandResult::BendChanged { note: target }]));
    let receipt = writer.lookup(&request).unwrap().unwrap();
    assert!(writer.submit_editor(editor).unwrap().is_none());
    assert_eq!(writer.history(), (1, 0));
    let early_saved = save(&mut writer, 4);

    let moved = writer.request(op(5), set(target, late));
    assert!(matches!(
        writer.submit(&moved).unwrap().effect,
        Effect::Edited(..)
    ));
    let late_saved = save(&mut writer, 6);
    assert_eq!(
        writer.versions(None, 8).unwrap(),
        [unmarked, early_saved, late_saved]
    );
    let diff = writer.diff(early_saved, late_saved).unwrap();
    assert!(diff.score_changed);
    assert!(!diff.timeline_changed);
    assert!(diff.events.is_empty());
    assert!(diff.transitions.is_empty());
    let [changed] = diff.notes.as_slice() else {
        panic!("one changed source note")
    };
    assert_eq!(changed.id, target);
    let before = changed.before.as_ref().unwrap();
    let after = changed.after.as_ref().unwrap();
    assert_eq!(before.bend().unwrap().points(), &EARLY_RISE);
    assert_eq!(after.bend().unwrap().points(), &LATE_RISE);
    for note in [before, after] {
        assert_eq!(note.midi(), Some(67));
        assert_eq!(note.fingering(), plain.fingering());
        assert_eq!(note.written(), plain.written());
        assert_eq!(note.position, plain.position);
        assert_eq!(note.length, plain.length);
        assert_eq!(note.event, plain.event);
    }
    assert_eq!(tone(writer.current().unwrap(), sibling), sibling_before);

    let notes = writer.current().unwrap().score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == at(3, 0))
        .unwrap()
        .notes()
        .iter()
        .map(|note| note.content())
        .collect();
    let copy = writer.request(op(7), place(4, notes));
    let copy = Request::from_bytes(&copy.to_bytes().unwrap()).unwrap();
    let Effect::Edited(_, ids) = writer.submit(&copy).unwrap().effect else {
        panic!("copy receipt")
    };
    let [
        Assigned::PlacedEvent(_),
        Assigned::PlacedTone(_, copied_target),
        Assigned::PlacedTone(_, copied_sibling),
    ] = ids.as_slice()
    else {
        panic!("copied event and its two notes");
    };
    assert_ne!(*copied_target, target);
    assert_ne!(*copied_sibling, sibling);
    let current = writer.current().unwrap();
    assert_eq!(
        tone(current, *copied_target).bend().unwrap().points(),
        &LATE_RISE
    );
    assert_eq!(tone(current, *copied_sibling).bend(), None);

    let clear = writer.request(op(8), set(target, None));
    let cleared = writer.submit(&clear).unwrap();
    assert_eq!(tone(writer.current().unwrap(), target).bend(), None);
    writer.submit(&writer.request(op(9), Intent::Undo)).unwrap();
    assert_eq!(writer.submit(&clear).unwrap(), cleared);
    assert_eq!(writer.submit(&request).unwrap(), receipt);
    let changed_clear = Request {
        intent: set(target, early),
        ..clear
    };
    assert!(matches!(
        writer.submit(&changed_clear),
        Err(Error::OperationConflict)
    ));
    assert_eq!(tone(writer.current().unwrap(), target).bend(), late);
    assert_eq!(writer.history(), (3, 1));
    writer
        .submit(&writer.request(op(10), Intent::Redo))
        .unwrap();
    assert_eq!(tone(writer.current().unwrap(), target).bend(), None);
    writer
        .submit(&writer.request(op(11), Intent::Undo))
        .unwrap();
    writer
        .submit(&writer.request(op(12), Intent::Undo))
        .unwrap();

    let restored = writer.request(op(13), Intent::Restore(early_saved));
    assert!(matches!(
        writer.submit(&restored).unwrap().effect,
        Effect::Edited(..)
    ));
    assert_eq!(tone(writer.current().unwrap(), target).bend(), early);
    assert_eq!(writer.current_version(), Some(late_saved));
    writer
        .submit(&writer.request(op(14), Intent::Undo))
        .unwrap();
    assert_eq!(tone(writer.current().unwrap(), target).bend(), late);
    writer.close_clean().unwrap();

    let writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.history(), (0, 0));
    assert!(matches!(
        writer.lookup(&changed_clear),
        Err(Error::OperationConflict)
    ));
    assert_eq!(
        tone(writer.current().unwrap(), target)
            .bend()
            .unwrap()
            .points(),
        &LATE_RISE
    );
    assert_eq!(tone(writer.current().unwrap(), sibling), sibling_before);
}

#[test]
fn a_lost_bend_reply_recovers_or_discards_exact_work_with_its_receipt() {
    for accept in [true, false] {
        let directory = TempProject::new().unwrap();
        let fixture = Fixture::shared(120);
        let mut writer = Writer::create(
            directory.path(),
            fixture.project.clone(),
            &fixture.originals(),
        )
        .unwrap();
        let release = Some(FrettedBend::new(&RELEASE).unwrap());
        let invalid = writer.request(op(1), set(g1(), release));
        let generation = writer.generation();
        assert!(matches!(writer.submit(&invalid), Err(Error::Command(_))));
        assert!(writer.lookup(&invalid).unwrap().is_none());
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.history(), (0, 0));

        writer.submit(&writer.request(op(1), fret(3))).unwrap();
        let saved = save(&mut writer, 2);
        let originals = writer.sources().unwrap();
        let request = writer.request(op(3), set(g1(), release));
        let envelope = request.to_bytes().unwrap();
        let competing = writer.request(
            op(4),
            set(g1(), Some(FrettedBend::new(&LATE_RISE).unwrap())),
        );
        assert!(matches!(Writer::open(directory.path()), Err(Error::Busy)));
        assert!(matches!(
            writer.submit(&request).unwrap().effect,
            Effect::Edited(..)
        ));
        assert!(matches!(
            writer.submit(&competing),
            Err(Error::StaleRequest)
        ));
        drop(writer);

        let mut writer = Writer::open(directory.path()).unwrap();
        let request = Request::from_bytes(&envelope).unwrap();
        let receipt = writer.lookup(&request).unwrap().unwrap();
        assert_eq!(writer.submit(&request).unwrap(), receipt);
        assert_eq!(writer.current_version(), Some(saved));
        assert_eq!(tone(writer.current().unwrap(), g1()).bend(), None);
        let offer = writer.recovery_offer().unwrap();
        let work = writer.recovery_snapshot(&offer).unwrap();
        assert_eq!(tone(work, g1()).bend().unwrap().points(), &RELEASE);
        assert_eq!(tone(work, g1()).midi(), Some(67));
        if accept {
            writer.accept_recovery(&offer).unwrap();
            assert_eq!(writer.history(), (0, 0));
            assert_eq!(tone(writer.current().unwrap(), g1()).bend(), release);
            assert!(matches!(
                writer.submit(&competing),
                Err(Error::UnknownOutcome)
            ));
            let unchanged = writer
                .submit(&writer.request(op(5), set(g1(), release)))
                .unwrap();
            assert_eq!(unchanged.effect, Effect::Unchanged);
            save(&mut writer, 6);
            writer.close_clean().unwrap();
        } else {
            let discard = writer.discard_request(op(5)).unwrap();
            assert_eq!(
                writer.discard_recovery(&offer, &discard).unwrap().effect,
                Effect::Discarded
            );
        }

        let writer = Writer::open(directory.path()).unwrap();
        assert!(writer.recovery_offer().is_none());
        assert_eq!(writer.lookup(&request).unwrap(), Some(receipt));
        assert_eq!(
            tone(writer.current().unwrap(), g1()).bend(),
            if accept { release } else { None }
        );
        assert_eq!(writer.sources().unwrap(), originals);
    }
}
