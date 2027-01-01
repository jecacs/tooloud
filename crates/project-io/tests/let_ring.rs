#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::process::Command as Process;

use fixture::{Fixture, TempProject, at, bar, g1, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Alteration, Command, CommandResult, Fingering, Fret, KeySignature, MeasureRef,
    NoteContent, NoteDescription, NoteId, Outcome, Playability, Project, Request as EditorRequest,
    SpelledPitch, Step, StringNumber,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, Writer};

fn set_ring(note: NoteId, enabled: bool) -> Intent {
    Intent::Edit(vec![Edit::SetLetRing { note, enabled }])
}

fn description(project: &Project, note: NoteId) -> NoteDescription {
    project.describe_note(note).unwrap()
}

fn chord_tones(project: &Project) -> (NoteId, NoteId) {
    let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    let chord = events
        .iter()
        .find(|event| event.position() == at(1, 2))
        .unwrap();
    (chord.notes()[0].id(), chord.notes()[1].id())
}

#[test]
fn let_ring_edit_preserves_note_identity_history_and_saved_versions() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let before = save(&mut writer, 1);
    let original = writer.current().unwrap().clone();
    let (note, mate) = chord_tones(&original);
    let prior = description(&original, note);

    let mark = writer.request(op(2), set_ring(note, true));
    let stale = writer.request(op(3), set_ring(note, false));
    let editor = EditorRequest {
        project: mark.scope.project,
        session: mark.session,
        expected: mark.expected,
        operation: mark.operation,
        action: Action::Edit {
            commands: vec![Command::SetLetRing {
                note,
                enabled: true,
            }],
            playability: Playability::Report,
        },
    };
    let core = writer.submit_editor(editor.clone()).unwrap().unwrap();
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = core.outcome
    else {
        panic!("one new transaction");
    };
    assert_eq!(results, [CommandResult::LetRingChanged { note }]);
    let accepted = writer.lookup(&mark).unwrap().unwrap();
    assert!(matches!(
        &accepted.effect,
        Effect::Edited(edit, ids) if edit.id == transaction && ids.is_empty()
    ));
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert!(writer.lookup(&stale).unwrap().is_none());
    let conflict = writer.request(op(2), set_ring(note, false));
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));

    let marked = description(writer.current().unwrap(), note);
    assert!(marked.let_ring());
    assert_eq!(marked.note, prior.note);
    assert_eq!(marked.event, prior.event);
    assert_eq!(marked.voice, prior.voice);
    assert_eq!(marked.position, at(1, 2));
    assert_eq!(marked.written_value, prior.written_value);
    assert_eq!(marked.length, prior.length);
    assert_eq!(marked.end, prior.end);
    assert_eq!(marked.fingering(), prior.fingering());
    assert_eq!(marked.sounding(), prior.sounding());
    assert_eq!(marked.written(), prior.written());
    assert_eq!(
        description(writer.current().unwrap(), mate),
        description(&original, mate)
    );

    let repeat = writer.request(op(4), set_ring(note, true));
    let repeated = writer.submit(&repeat).unwrap();
    assert_eq!(repeated.revision, accepted.revision);
    assert_eq!(repeated.effect, Effect::Unchanged);
    assert_eq!(writer.history(), (1, 0));

    let piano =
        original.score().unwrap().parts()[1].staves()[0].voices()[0].events()[0].notes()[0].id();
    let working = writer.current().unwrap().clone();
    let generation = writer.generation();
    let rejected = writer.request(op(5), set_ring(piano, true));
    assert!(matches!(writer.submit(&rejected), Err(Error::Command(_))));
    assert_eq!(writer.current(), Some(&working));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    assert!(writer.lookup(&rejected).unwrap().is_none());

    // Reuse the rejected operation identity for the next legitimate request.
    writer.submit(&writer.request(op(5), Intent::Undo)).unwrap();
    assert_eq!(description(writer.current().unwrap(), note), prior);
    assert_eq!(writer.history(), (0, 1));
    let bytes = mark.to_bytes().unwrap();
    let exact = Request::from_bytes(&bytes).unwrap();
    assert_eq!(writer.submit(&exact).unwrap(), accepted);
    assert_eq!(writer.submit_editor(editor).unwrap(), None);
    assert_eq!(description(writer.current().unwrap(), note), prior);
    assert_eq!(writer.history(), (0, 1));

    writer.submit(&writer.request(op(6), Intent::Redo)).unwrap();
    assert_eq!(description(writer.current().unwrap(), note), marked);
    let after = save(&mut writer, 7);
    let diff = writer.diff(before, after).unwrap();
    assert!(diff.events.is_empty());
    assert_eq!(diff.notes.len(), 1);
    assert_eq!(diff.notes[0].id, note);
    assert_eq!(diff.notes[0].before.as_ref(), Some(&prior));
    assert_eq!(diff.notes[0].after.as_ref(), Some(&marked));
    assert_eq!(writer.version(before).unwrap().project, original);
    assert_eq!(writer.history(), (1, 0));
    writer.close_clean().unwrap();

    let child = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reopen_let_ring_child",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_LET_RING_PROJECT", directory.path())
        .env("TOOLOUD_LET_RING_EDIT", String::from_utf8(bytes).unwrap())
        .env(
            "TOOLOUD_LET_RING_GENERATION",
            accepted.generation.to_string(),
        )
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(
        String::from_utf8_lossy(&child.stdout)
            .lines()
            .any(|line| line == "fresh-let-ring-receipt-verified"),
        "fresh-process verification did not run: {}",
        String::from_utf8_lossy(&child.stdout)
    );
}

#[test]
#[ignore = "spawned by let_ring_edit_preserves_note_identity_history_and_saved_versions"]
fn reopen_let_ring_child() {
    let path = std::env::var_os("TOOLOUD_LET_RING_PROJECT").unwrap();
    let wire = std::env::var("TOOLOUD_LET_RING_EDIT").unwrap();
    let expected_generation = std::env::var("TOOLOUD_LET_RING_GENERATION").unwrap();
    let exact = Request::from_bytes(wire.as_bytes()).unwrap();
    let mut writer = Writer::open(path).unwrap();
    assert_ne!(writer.session(), exact.session);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.recovery_offer().is_none());
    let versions = writer.versions(None, 8).unwrap();
    let (note, mate) = chord_tones(writer.current().unwrap());
    assert_eq!(writer.current_version(), Some(versions[1]));
    assert_eq!(versions.len(), 2);
    assert!(!description(&writer.version(versions[0]).unwrap().project, note).let_ring());
    assert!(description(writer.current().unwrap(), note).let_ring());
    assert!(!description(writer.current().unwrap(), mate).let_ring());
    let receipt = writer.lookup(&exact).unwrap().unwrap();
    assert_eq!(receipt.generation.to_string(), expected_generation);
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    let conflict = Request {
        intent: set_ring(note, false),
        ..exact.clone()
    };
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    let unknown = Request {
        operation: op(8),
        ..exact
    };
    assert!(matches!(
        writer.submit(&unknown),
        Err(Error::UnknownOutcome)
    ));
    assert_eq!(writer.history(), (0, 0));
    println!("fresh-let-ring-receipt-verified");
}

#[test]
fn placed_let_ring_recovers_and_survives_an_independent_fret_change() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let content = fixture.project.score().unwrap().parts()[0].staves()[0].voices()[0].events()[0]
        .notes()[0]
        .content();
    let NoteContent::Fretted(source) = content else {
        panic!("original fretted note");
    };
    let written = SpelledPitch::new(Step::F, Alteration::Flat, 5).unwrap();
    let copy = NoteContent::Fretted(source.with_written_override(written).with_let_ring(true));
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let before = save(&mut writer, 1);
    let placement = writer.request(
        op(2),
        Intent::Edit(vec![Edit::PlaceEvent {
            voice: voice(),
            measure: MeasureRef::Existing(bar(3)),
            offset: at(3, 0).offset(),
            value: quarter(),
            notes: vec![copy],
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }]),
    );
    let wire = placement.to_bytes().unwrap();
    let placed = writer.submit(&Request::from_bytes(&wire).unwrap()).unwrap();
    let Effect::Edited(_, assigned) = &placed.effect else {
        panic!("placed event");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(owner, note),
    ] = assigned.as_slice()
    else {
        panic!("one new event and tone");
    };
    assert_eq!(event, owner);
    assert_ne!(*note, g1());
    let marked = description(writer.current().unwrap(), *note);
    assert!(marked.let_ring());
    assert_eq!(marked.event, *event);
    assert_eq!(marked.written(), Some(written));
    assert_eq!(marked.position, at(3, 0));
    assert_eq!(marked.written_value, quarter());
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(before));
    assert!(writer.current().unwrap().describe_note(*note).is_none());
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(
        description(writer.recovery_snapshot(&offer).unwrap(), *note),
        marked
    );
    assert_eq!(writer.submit(&placement).unwrap(), placed);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    let fingering = Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2));
    let refret = writer.request(
        op(3),
        Intent::Edit(vec![Edit::ChangeFret {
            note: *note,
            fingering,
            key: KeySignature::new(1).unwrap(),
        }]),
    );
    writer.submit(&refret).unwrap();
    let changed = description(writer.current().unwrap(), *note);
    assert!(changed.let_ring());
    assert_eq!(changed.event, marked.event);
    assert_eq!(changed.position, marked.position);
    assert_eq!(changed.written_value, marked.written_value);
    assert_eq!(changed.fingering(), Some(fingering));
    assert_eq!(changed.midi(), Some(66));
    assert_eq!(
        description(writer.current().unwrap(), g1()),
        description(&fixture.project, g1())
    );

    let after = save(&mut writer, 4);
    let clear = writer.request(op(5), set_ring(*note, false));
    writer.submit(&clear).unwrap();
    assert!(!description(writer.current().unwrap(), *note).let_ring());
    assert!(description(&writer.version(after).unwrap().project, *note).let_ring());
    writer.submit(&writer.request(op(6), Intent::Undo)).unwrap();
    assert_eq!(description(writer.current().unwrap(), *note), changed);
}
