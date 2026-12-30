#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, g1, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandResult, CommandService,
    FrettedArticulation::{self, Accent, Dead, HeavyAccent, Staccato, Tenuto},
    MeasurePosition, MeasureRef, Note, NoteContent, NoteId, Outcome, Playability, Project,
    Request as EditorRequest, SessionId,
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

fn marked(note: &Note, kind: FrettedArticulation) -> NoteContent {
    let NoteContent::Fretted(tone) = note.content() else {
        panic!("source chord has fretted tones");
    };
    NoteContent::Fretted(tone.with_articulation(Some(kind)))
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

fn assert_articulation(project: &Project, note: NoteId, expected: Option<FrettedArticulation>) {
    let tone = project.describe_note(note).unwrap();
    assert_eq!(tone.articulation(), expected);
    assert!(!tone.let_ring());
    assert!(!tone.palm_mute());
}

#[test]
fn placed_articulations_keep_each_tone_through_interruption_and_save() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let [first, second] = chord(&fixture.project, at(1, 2)) else {
        panic!("two source tones");
    };
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let v1 = save(&mut writer, 1);
    let placement = writer.request(
        op(2),
        Intent::Edit(vec![
            place(0, vec![marked(first, Dead), marked(second, Staccato)]),
            place(1, vec![marked(first, Accent), marked(second, HeavyAccent)]),
            place(2, vec![marked(first, Tenuto)]),
        ]),
    );
    let encoded = placement.to_bytes().unwrap();
    let decoded = Request::from_bytes(&encoded).unwrap();
    let placed = writer.submit(&decoded).unwrap();
    let Effect::Edited(_, ids) = &placed.effect else {
        panic!("placed chord receipt");
    };
    let [
        Assigned::PlacedEvent(first_event),
        Assigned::PlacedTone(dead_owner, dead),
        Assigned::PlacedTone(staccato_owner, staccato),
        Assigned::PlacedEvent(second_event),
        Assigned::PlacedTone(accent_owner, accent),
        Assigned::PlacedTone(heavy_owner, heavy),
        Assigned::PlacedEvent(third_event),
        Assigned::PlacedTone(tenuto_owner, tenuto),
    ] = ids.as_slice()
    else {
        panic!("two chords and one single-note event");
    };
    assert_eq!(dead_owner, first_event);
    assert_eq!(staccato_owner, first_event);
    assert_eq!(accent_owner, second_event);
    assert_eq!(heavy_owner, second_event);
    assert_eq!(tenuto_owner, third_event);
    let expected = [
        (*dead, Dead, *first_event, first, 0),
        (*staccato, Staccato, *first_event, second, 0),
        (*accent, Accent, *second_event, first, 1),
        (*heavy, HeavyAccent, *second_event, second, 1),
        (*tenuto, Tenuto, *third_event, first, 2),
    ];
    let current = writer.current().unwrap();
    for (note, kind, event, source, offset) in expected {
        assert_articulation(current, note, Some(kind));
        let tone = current.describe_note(note).unwrap();
        let original = current.describe_note(source.id()).unwrap();
        assert_eq!(tone.event, event);
        assert_eq!(tone.position, at(3, offset));
        assert_eq!(tone.fingering(), original.fingering());
        assert_eq!(tone.sounding(), original.sounding());
        assert_eq!(tone.written(), original.written());
        assert_articulation(current, source.id(), None);
    }
    assert_eq!(decoded, placement);
    let copied_notes = chord(current, at(3, 0)).iter().map(Note::content).collect();
    let copy = writer.request(op(3), Intent::Edit(vec![place(3, copied_notes)]));
    let copied = writer.submit(&copy).unwrap();
    let Effect::Edited(_, ids) = &copied.effect else {
        panic!("copy receipt");
    };
    let [
        Assigned::PlacedEvent(copy_event),
        Assigned::PlacedTone(copied_dead_owner, copied_dead),
        Assigned::PlacedTone(copied_staccato_owner, copied_staccato),
    ] = ids.as_slice()
    else {
        panic!("copied chord");
    };
    assert_eq!(copied_dead_owner, copy_event);
    assert_eq!(copied_staccato_owner, copy_event);
    assert_ne!(copy_event, first_event);
    assert_ne!(copied_dead, dead);
    assert_ne!(copied_staccato, staccato);
    assert_articulation(writer.current().unwrap(), *copied_dead, Some(Dead));
    assert_articulation(writer.current().unwrap(), *copied_staccato, Some(Staccato));
    let clear_copy = writer.request(op(4), Intent::Edit(vec![set(*copied_dead, Dead, false)]));
    writer.submit(&clear_copy).unwrap();

    let interrupted = writer.current().unwrap().clone();
    assert_articulation(&interrupted, *dead, Some(Dead));
    assert_articulation(&interrupted, *copied_dead, None);
    assert_articulation(&interrupted, *copied_staccato, Some(Staccato));
    assert_eq!(writer.history(), (3, 0));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(v1));
    let offer = writer.recovery_offer().unwrap();
    let recovered = writer.recovery_snapshot(&offer).unwrap();
    assert_eq!(recovered, &interrupted);
    for (note, kind, _, _, _) in expected {
        assert!(writer.current().unwrap().describe_note(note).is_none());
        assert_articulation(recovered, note, Some(kind));
    }
    assert_eq!(writer.submit(&placement).unwrap(), placed);
    assert_eq!(writer.submit(&copy).unwrap(), copied);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    let v2 = save(&mut writer, 5);
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.versions(None, 8).unwrap(), [v1, v2]);
    assert_eq!(reopened.current(), Some(&interrupted));
    for (note, _, _, _, _) in expected {
        assert!(
            reopened
                .version(v1)
                .unwrap()
                .project
                .describe_note(note)
                .is_none()
        );
    }
    assert_eq!(reopened.submit(&placement).unwrap(), placed);
}

fn set(note: NoteId, articulation: FrettedArticulation, enabled: bool) -> Edit {
    Edit::SetArticulation {
        note,
        articulation,
        enabled,
    }
}

#[test]
fn adopted_articulation_clears_and_retries_with_stable_identity() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let project = Project::new(
        fixture.project.id(),
        fixture.project.timeline().clone(),
        fixture.project.score().cloned(),
    )
    .unwrap();
    let [first, second] = chord(&project, at(1, 2)) else {
        panic!("two source tones");
    };
    let (accented, muted, ringing) = (g1(), first.id(), second.id());
    let marked_tone = marked(first, Accent);
    let session = SessionId::new(47).unwrap();
    let mut service = CommandService::open(project, session);
    let editor = |project: &Project, number, commands| EditorRequest {
        project: project.id(),
        session,
        operation: op(number),
        expected: project.revision(),
        action: Action::Edit {
            commands,
            playability: Playability::Report,
        },
    };
    service
        .submit(editor(
            service.snapshot(),
            1,
            vec![
                set(accented, Accent, true).into(),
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
    assert_eq!(writer.history(), (1, 0));
    let v1 = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let original = before.describe_note(accented).unwrap();
    assert_articulation(&before, accented, Some(Accent));
    assert!(before.describe_note(muted).unwrap().palm_mute());
    assert!(before.describe_note(ringing).unwrap().let_ring());

    let NoteContent::Fretted(tone) = marked_tone else {
        unreachable!();
    };
    let generation = writer.generation();
    for conflicting in [tone.with_palm_mute(true), tone.with_let_ring(true)] {
        let fabricated = writer.request(
            op(3),
            Intent::Edit(vec![place(0, vec![NoteContent::Fretted(conflicting)])]),
        );
        assert!(matches!(
            writer.submit(&fabricated),
            Err(Error::Invalid("conflicting note marks"))
        ));
        assert!(writer.lookup(&fabricated).unwrap().is_none());
    }
    let invalid = writer.request(
        op(3),
        Intent::Edit(vec![set(accented, Accent, false), set(muted, Dead, true)]),
    );
    assert!(matches!(writer.submit(&invalid), Err(Error::Command(_))));
    assert!(writer.lookup(&invalid).unwrap().is_none());
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.versions(None, 8).unwrap(), [v1]);

    let clear = set(accented, Accent, false);
    let request = writer.request(op(3), Intent::Edit(vec![clear.clone()]));
    let editor_clear = editor(&before, 3, vec![clear.into()]);
    let core = writer.submit_editor(editor_clear.clone()).unwrap().unwrap();
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = core.outcome
    else {
        panic!("clear articulation receipt");
    };
    assert_eq!(
        results,
        [CommandResult::ArticulationChanged { note: accented }]
    );
    let receipt = writer.lookup(&request).unwrap().unwrap();
    assert!(
        matches!(&receipt.effect, Effect::Edited(edit, ids) if edit.id == transaction && ids.is_empty())
    );
    assert_articulation(writer.current().unwrap(), accented, None);
    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert_eq!(
        writer.current().unwrap().describe_note(accented),
        Some(original.clone())
    );
    let undone = writer.current().unwrap().clone();
    let generation = writer.generation();
    let exact = Request::from_bytes(&request.to_bytes().unwrap()).unwrap();
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    assert!(writer.submit_editor(editor_clear).unwrap().is_none());
    let conflicts = [
        set(accented, Accent, true),
        set(accented, HeavyAccent, false),
    ]
    .map(|edit| Request {
        intent: Intent::Edit(vec![edit]),
        ..exact.clone()
    });
    for conflict in &conflicts {
        assert!(matches!(
            writer.submit(conflict),
            Err(Error::OperationConflict)
        ));
    }
    assert_eq!(writer.current(), Some(&undone));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));

    let no_change = writer.request(
        op(5),
        Intent::Edit(vec![
            set(accented, Accent, true),
            set(accented, HeavyAccent, false),
            set(muted, Accent, false),
            set(ringing, Accent, false),
        ]),
    );
    let noop = writer.submit(&no_change).unwrap();
    assert_eq!(noop.revision, no_change.expected);
    assert_eq!(noop.effect, Effect::Unchanged);
    assert_eq!(writer.current(), Some(&undone));
    assert_eq!(writer.history(), (1, 1));
    writer.submit(&writer.request(op(6), Intent::Redo)).unwrap();
    assert_articulation(writer.current().unwrap(), accented, None);
    let v2 = save(&mut writer, 7);
    let diff = writer.diff(v1, v2).unwrap();
    assert!(diff.events.is_empty());
    let [change] = diff.notes.as_slice() else {
        panic!("only the accented note changed");
    };
    assert_eq!(change.id, accented);
    assert_eq!(change.before.as_ref(), Some(&original));
    assert_eq!(
        change.after,
        writer.current().unwrap().describe_note(accented)
    );
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_ne!(reopened.session(), session);
    assert_eq!(reopened.history(), (0, 0));
    assert_eq!(reopened.versions(None, 8).unwrap(), [v1, v2]);
    assert_eq!(reopened.current_version(), Some(v2));
    assert_eq!(reopened.version(v1).unwrap().project, before);
    let current = reopened.current().unwrap();
    assert_articulation(current, accented, None);
    assert!(current.describe_note(muted).unwrap().palm_mute());
    assert!(current.describe_note(ringing).unwrap().let_ring());
    assert_eq!(reopened.submit(&exact).unwrap(), receipt);
    for conflict in &conflicts {
        assert!(matches!(
            reopened.submit(conflict),
            Err(Error::OperationConflict)
        ));
    }
}
