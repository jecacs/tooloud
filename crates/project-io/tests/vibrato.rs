#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, g1, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandResult,
    FrettedVibrato::{self, Slight, Wide},
    MeasurePosition, MeasureRef, Note, NoteContent, NoteId, Outcome, Playability, Project,
    Request as EditorRequest,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn chord(project: &Project, position: MeasurePosition) -> &[Note] {
    project.score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .find(|event| event.position() == position)
        .unwrap()
        .notes()
}

fn assert_chord(
    project: &Project,
    vibrato_note: NoteId,
    palm_mute_note: NoteId,
    expected: Option<FrettedVibrato>,
) {
    let vibrato = project.describe_note(vibrato_note).unwrap();
    let muted = project.describe_note(palm_mute_note).unwrap();
    assert_eq!(vibrato.position, muted.position);
    assert_eq!(vibrato.event, muted.event);
    assert_eq!(vibrato.vibrato(), expected);
    assert_eq!(muted.vibrato(), None);
    assert!(!vibrato.palm_mute());
    assert!(muted.palm_mute());
    assert_eq!(project.describe_note(g1()).unwrap().vibrato(), None);
}

fn set(note: NoteId, vibrato: Option<FrettedVibrato>) -> Edit {
    Edit::SetVibrato { note, vibrato }
}

#[test]
fn copied_vibrato_recovers_with_its_own_notes_receipts_and_saved_versions() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let [first, second] = chord(&fixture.project, at(1, 2)) else {
        panic!("source chord has two tones");
    };
    let (original_vibrato, muted) = (first.id(), second.id());
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let initial = writer.request(
        op(1),
        Intent::Edit(vec![
            set(original_vibrato, Some(Slight)),
            Edit::SetPalmMute {
                note: muted,
                enabled: true,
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
                        note: original_vibrato,
                        vibrato: Some(Slight),
                    },
                    Command::SetPalmMute {
                        note: muted,
                        enabled: true,
                    },
                ],
                playability: Playability::Report,
            },
        })
        .unwrap()
        .unwrap();
    assert!(matches!(edited.outcome, Outcome::Edited { results, .. }
            if results.first() == Some(&CommandResult::VibratoChanged { note: original_vibrato })));
    let initial_receipt = writer.lookup(&initial).unwrap().unwrap();
    let v1 = save(&mut writer, 2);
    let saved = writer.version(v1).unwrap();
    assert_chord(&saved.project, original_vibrato, muted, Some(Slight));

    let invalid = writer.request(
        op(3),
        Intent::Edit(vec![
            set(original_vibrato, Some(Wide)),
            set(muted, Some(Slight)),
            Edit::SetPalmMute {
                note: muted,
                enabled: false,
            },
        ]),
    );
    let generation = writer.generation();
    assert!(matches!(writer.submit(&invalid), Err(Error::Command(_))));
    assert_eq!(writer.lookup(&invalid).unwrap(), None);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.current(), Some(&saved.project));
    assert_eq!(writer.current_version(), Some(v1));

    let wide = writer.request(op(3), Intent::Edit(vec![set(original_vibrato, Some(Wide))]));
    let wide_receipt = writer.submit(&wide).unwrap();
    assert!(matches!(&wide_receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_chord(
        writer.current().unwrap(),
        original_vibrato,
        muted,
        Some(Wide),
    );
    let notes = chord(writer.current().unwrap(), at(1, 2))
        .iter()
        .map(Note::content)
        .collect();
    let copy = writer.request(
        op(4),
        Intent::Edit(vec![Edit::PlaceEvent {
            voice: voice(),
            measure: MeasureRef::Existing(bar(3)),
            offset: at(3, 0).offset(),
            value: quarter(),
            notes,
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }]),
    );
    let copy = Request::from_bytes(&copy.to_bytes().unwrap()).unwrap();
    let copied = writer.submit(&copy).unwrap();
    let Effect::Edited(_, ids) = &copied.effect else {
        panic!("copy receipt");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(first_owner, copied_vibrato),
        Assigned::PlacedTone(second_owner, copied_muted),
    ] = ids.as_slice()
    else {
        panic!("copied chord");
    };
    assert_eq!(first_owner, event);
    assert_eq!(second_owner, event);
    let (copied_vibrato, copied_muted) = (*copied_vibrato, *copied_muted);
    assert_ne!(copied_vibrato, original_vibrato);
    assert_ne!(copied_muted, muted);
    let current = writer.current().unwrap();
    assert_chord(current, copied_vibrato, copied_muted, Some(Wide));
    for (fresh, source) in [(copied_vibrato, original_vibrato), (copied_muted, muted)] {
        let fresh = current.describe_note(fresh).unwrap();
        let source = current.describe_note(source).unwrap();
        assert_eq!(fresh.position, at(3, 0));
        assert_eq!(fresh.event, *event);
        assert_eq!(fresh.fingering(), source.fingering());
        assert_eq!(fresh.sounding(), source.sounding());
        assert_eq!(fresh.written(), source.written());
    }

    let clear = writer.request(op(5), Intent::Edit(vec![set(copied_vibrato, None)]));
    let clear_receipt = writer.submit(&clear).unwrap();
    assert_chord(
        writer.current().unwrap(),
        copied_vibrato,
        copied_muted,
        None,
    );
    writer.submit(&writer.request(op(6), Intent::Undo)).unwrap();
    let undone = writer.current().unwrap().clone();
    assert_chord(&undone, copied_vibrato, copied_muted, Some(Wide));
    let changed_clear = Request {
        intent: Intent::Edit(vec![set(copied_vibrato, Some(Slight))]),
        ..clear.clone()
    };
    assert_eq!(writer.submit(&clear).unwrap(), clear_receipt);
    assert!(matches!(
        writer.submit(&changed_clear),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.current(), Some(&undone));
    assert_eq!(writer.history(), (3, 1));
    let noop = writer.request(op(7), Intent::Edit(vec![set(copied_vibrato, Some(Wide))]));
    assert_eq!(writer.submit(&noop).unwrap().effect, Effect::Unchanged);
    assert_eq!(writer.history(), (3, 1));
    writer.submit(&writer.request(op(8), Intent::Redo)).unwrap();
    assert_chord(
        writer.current().unwrap(),
        copied_vibrato,
        copied_muted,
        None,
    );
    writer.submit(&writer.request(op(9), Intent::Undo)).unwrap();
    let interrupted = writer.current().unwrap().clone();
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&saved.project));
    assert_eq!(writer.current_version(), Some(v1));
    assert_eq!(writer.history(), (0, 0));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &interrupted);
    assert_eq!(writer.submit(&initial).unwrap(), initial_receipt);
    assert_eq!(writer.submit(&wide).unwrap(), wide_receipt);
    assert_eq!(writer.submit(&copy).unwrap(), copied);
    assert_eq!(writer.submit(&clear).unwrap(), clear_receipt);
    assert!(matches!(
        writer.submit(&changed_clear),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.current(), Some(&saved.project));
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current(), Some(&interrupted));
    let v2 = save(&mut writer, 10);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.versions(None, 8).unwrap(), [v1, v2]);
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.current(), Some(&interrupted));
    assert_chord(
        writer.current().unwrap(),
        original_vibrato,
        muted,
        Some(Wide),
    );
    assert_chord(
        writer.current().unwrap(),
        copied_vibrato,
        copied_muted,
        Some(Wide),
    );
    let restore = writer.request(op(11), Intent::Restore(v1));
    let restored = writer.submit(&restore).unwrap();
    assert_eq!(writer.current(), Some(&saved.project));
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.history(), (1, 0));
    writer
        .submit(&writer.request(op(12), Intent::Undo))
        .unwrap();
    assert_eq!(writer.submit(&restore).unwrap(), restored);
    assert_eq!(writer.current(), Some(&interrupted));
    assert_eq!(writer.history(), (0, 1));
    writer
        .submit(&writer.request(op(13), Intent::Redo))
        .unwrap();
    assert_eq!(writer.current(), Some(&saved.project));
}

#[test]
fn fabricated_placed_tones_cannot_combine_vibrato_with_other_marks() {
    let fixture = Fixture::shared(120);
    let NoteContent::Fretted(tone) = chord(&fixture.project, at(1, 0))[0].content() else {
        panic!("source tone is fretted");
    };
    let tone = tone.with_vibrato(Some(Slight));
    let directory = TempProject::new().unwrap();
    let writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    for conflicting in [
        tone.with_let_ring(true),
        tone.with_palm_mute(true),
        tone.with_articulation(Some(librecompose_project_core::FrettedArticulation::Dead)),
    ] {
        let request = writer.request(
            op(1),
            Intent::Edit(vec![Edit::PlaceEvent {
                voice: voice(),
                measure: MeasureRef::Existing(bar(3)),
                offset: at(3, 0).offset(),
                value: quarter(),
                notes: vec![NoteContent::Fretted(conflicting)],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            }]),
        );
        assert!(matches!(
            request.to_bytes(),
            Err(Error::Invalid("conflicting note marks"))
        ));
    }
}
