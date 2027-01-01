#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::process::Command as Process;

use fixture::{Fixture, TempProject, at, bar, op, save, voice};
use librecompose_project_core::{
    Action, Clef, Command, CommandError, CommandService, KeySignature, MeasureKind, Occurrence,
    OrdinaryLength, Outcome, Playability, Project, Rational, Rejection, Request, SessionId,
    TempoMap, TimeSignature,
};
use librecompose_project_io::{Edit, Effect, Error, Intent, Request as Durable, Writer};

fn score_only() -> Project {
    let project = Fixture::shared(120).project;
    Project::new(
        project.id(),
        project.timeline().clone().with_tempo(TempoMap::default()),
        project.score().cloned(),
    )
    .unwrap()
}

fn set_meter(beats: u8, unit: u8) -> Command {
    let meter = TimeSignature::new(beats, unit).unwrap();
    Command::SetMeasureLength {
        measure: bar(1),
        length: meter.nominal_length(),
        time_signature: Some(meter),
        kind: MeasureKind::Regular,
    }
}

fn edit(writer: &Writer, operation: u128, command: Command) -> Request {
    Request {
        project: writer.scope().project,
        session: writer.session(),
        operation: op(operation),
        expected: writer.current().unwrap().revision(),
        action: action(command),
    }
}

fn action(command: Command) -> Action {
    Action::Edit {
        commands: vec![command],
        playability: Playability::Report,
    }
}

fn durable(writer: &Writer, operation: u128, command: Command) -> Durable {
    let intent = Intent::Edit(vec![Edit::try_from(&command).unwrap()]);
    let request = writer.request(op(operation), intent);
    let decoded = Durable::from_bytes(&request.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded, request);
    decoded
}

#[test]
fn adopted_and_managed_meter_changes_preserve_notes_and_operation_identity() {
    let directory = TempProject::new().unwrap();
    let before = score_only();
    let session = SessionId::new(1).unwrap();
    let mut scratch = CommandService::open(before.clone(), session);
    scratch
        .submit(Request {
            project: before.id(),
            session,
            operation: op(1),
            expected: before.revision(),
            action: action(set_meter(3, 4)),
        })
        .unwrap();
    let simple = scratch.snapshot().clone();
    let mut writer = Writer::adopt(directory.path(), &mut Some(scratch)).unwrap();
    assert!(writer.current_version().is_none());
    assert!(writer.is_dirty());
    let first = save(&mut writer, 2);
    assert_eq!(writer.version(first).unwrap().project, simple);
    assert!(!writer.is_dirty());

    let stale = durable(&writer, 3, set_meter(12, 8));
    let request = edit(&writer, 4, set_meter(6, 8));
    let compound_request = durable(&writer, 4, set_meter(6, 8));
    let conflict = durable(&writer, 4, set_meter(3, 4));
    let core_receipt = writer.submit_editor(request.clone()).unwrap().unwrap();
    assert!(matches!(core_receipt.outcome, Outcome::Edited { .. }));
    let receipt = writer.lookup(&compound_request).unwrap().unwrap();
    assert!(matches!(&receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(receipt.revision.get(), simple.revision().get() + 1);
    let compound = writer.current().unwrap().clone();
    let bars = compound.timeline().measures();
    assert_eq!(bars[0].id(), bar(1));
    assert_eq!(
        bars[0].time_signature(),
        Some(TimeSignature::new(6, 8).unwrap())
    );
    let three_quarters = Rational::new(3, 1).unwrap();
    assert_eq!(bars[0].actual_length().value(), three_quarters);
    let next = Occurrence::new(bar(2), 1).unwrap();
    assert_eq!(
        compound.timeline().start_of(next).unwrap().quarters(),
        three_quarters
    );
    assert_eq!(
        simple.timeline().start_of(next),
        compound.timeline().start_of(next)
    );
    assert_eq!(&bars[1..], &before.timeline().measures()[1..]);
    assert_eq!(compound.score(), before.score());
    assert_eq!(compound.identity_watermark(), before.identity_watermark());
    assert_eq!(writer.current_version(), Some(first));
    assert!(writer.is_dirty());

    let generation = writer.generation();
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert!(writer.lookup(&stale).unwrap().is_none());
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (2, 0));
    writer.submit(&writer.request(op(5), Intent::Undo)).unwrap();
    assert_eq!(writer.current(), Some(&simple));
    let generation = writer.generation();
    assert!(writer.submit_editor(request).unwrap().is_none());
    assert_eq!(writer.submit(&compound_request).unwrap(), receipt);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));
    assert_eq!(writer.current(), Some(&simple));
    writer.submit(&writer.request(op(6), Intent::Redo)).unwrap();
    assert_eq!(writer.current(), Some(&compound));
    let second = save(&mut writer, 7);
    assert_eq!(writer.history(), (2, 0));
    assert!(!writer.is_dirty());
    let diff = writer.diff(first, second).unwrap();
    assert!(diff.timeline_changed);
    assert!(!diff.score_changed && !diff.media_changed && !diff.song_metadata_changed);
    assert!(diff.notes.is_empty() && diff.events.is_empty() && diff.transitions.is_empty());
    writer.close_clean().unwrap();

    let child = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reopen_meter_in_fresh_process",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_BAR_CONTEXT_PROJECT", directory.path())
        .env(
            "TOOLOUD_BAR_CONTEXT_EDIT",
            String::from_utf8(compound_request.to_bytes().unwrap()).unwrap(),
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
            .any(|line| line == "fresh-meter-receipt-verified"),
        "fresh-process verification did not run: {}",
        String::from_utf8_lossy(&child.stdout)
    );

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&compound));
    let unsaved = durable(&writer, 8, set_meter(9, 8));
    let unsaved_receipt = writer.submit(&unsaved).unwrap();
    let recovered = writer.current().unwrap().clone();
    assert_eq!(
        recovered.timeline().start_of(next).unwrap().quarters(),
        Rational::new(9, 2).unwrap()
    );
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&compound));
    assert_eq!(writer.current_version(), Some(second));
    assert!(writer.is_dirty());
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &recovered);
    assert_eq!(writer.submit(&unsaved).unwrap(), unsaved_receipt);
    assert_eq!(writer.recovery_offer(), Some(offer.clone()));
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&recovered));
    assert_eq!(writer.history(), (0, 0));
}

#[test]
#[ignore = "spawned by adopted_and_managed_meter_changes_preserve_notes_and_operation_identity"]
fn reopen_meter_in_fresh_process() {
    let path = std::env::var_os("TOOLOUD_BAR_CONTEXT_PROJECT").unwrap();
    let wire = std::env::var("TOOLOUD_BAR_CONTEXT_EDIT").unwrap();
    let exact = Durable::from_bytes(wire.as_bytes()).unwrap();
    let mut writer = Writer::open(path).unwrap();
    assert_ne!(writer.session(), exact.session);
    assert!(writer.recovery_offer().is_none());
    let generation = writer.generation();
    let receipt = writer.lookup(&exact).unwrap().unwrap();
    assert_eq!(receipt.revision.get(), exact.expected.get() + 1);
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    assert!(matches!(
        writer.submit_editor(edit(&writer, 4, set_meter(9, 8))),
        Err(Error::OperationConflict)
    ));
    let project = writer.current().unwrap();
    let measure = project.timeline().measure(bar(1)).unwrap();
    assert_eq!(
        measure.time_signature(),
        Some(TimeSignature::new(6, 8).unwrap())
    );
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    writer.close_clean().unwrap();
    println!("fresh-meter-receipt-verified");
}

#[test]
fn managed_editor_removes_only_the_addressed_staff_marks() {
    let directory = TempProject::new().unwrap();
    let original = score_only();
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let staff = voice().staff();
    let position = at(2, 0);
    let measure = position.measure();
    let key = KeySignature::new(-2).unwrap();
    writer
        .submit_editor(edit(
            &writer,
            1,
            Command::SetClef {
                staff,
                position,
                clef: Clef::BassOctaveDown,
            },
        ))
        .unwrap();
    writer
        .submit_editor(edit(
            &writer,
            2,
            Command::SetWrittenKey {
                staff,
                measure,
                key,
            },
        ))
        .unwrap();
    let marked = writer.current().unwrap().clone();
    assert_eq!(marked.clef_at(staff, at(3, 0)), Some(Clef::BassOctaveDown));
    assert_eq!(marked.written_key_at(staff, bar(3)), Some(key));
    let first = save(&mut writer, 3);

    let remove_clef = Command::RemoveClef { staff, position };
    let remove_key = Command::RemoveWrittenKey { staff, measure };
    let clef_edit = durable(&writer, 4, remove_clef.clone());
    writer.submit_editor(edit(&writer, 4, remove_clef)).unwrap();
    let clef_receipt = writer.lookup(&clef_edit).unwrap().unwrap();
    let key_edit = durable(&writer, 5, remove_key);
    let key_receipt = writer.submit(&key_edit).unwrap();
    let after = writer.current().unwrap().clone();
    assert_eq!(after.clef_at(staff, at(3, 0)), Some(Clef::TrebleOctaveDown));
    assert_eq!(
        after.written_key_at(staff, bar(3)),
        Some(KeySignature::new(1).unwrap())
    );
    assert_eq!(after.timeline(), marked.timeline());
    assert_eq!(after.score(), original.score());
    assert_eq!(after.identity_watermark(), original.identity_watermark());
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&marked));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &after);
    assert_eq!(writer.submit(&clef_edit).unwrap(), clef_receipt);
    assert_eq!(writer.submit(&key_edit).unwrap(), key_receipt);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&after));
    let second = save(&mut writer, 6);
    let diff = writer.diff(first, second).unwrap();
    assert!(diff.score_changed);
    assert!(!diff.timeline_changed && !diff.media_changed && !diff.song_metadata_changed);
    assert!(diff.notes.is_empty() && diff.events.is_empty() && diff.transitions.is_empty());
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&after));
    assert_eq!(writer.history(), (0, 0));
    let restore = writer.request(op(7), Intent::Restore(first));
    let restored = writer.submit(&restore).unwrap();
    assert!(matches!(restored.effect, Effect::Edited(_, ref ids) if ids.is_empty()));
    assert_eq!(writer.current(), Some(&marked));
    assert_eq!(writer.current_version(), Some(second));
    assert!(writer.is_dirty());
    assert_eq!(writer.history(), (1, 0));
    writer.submit(&writer.request(op(8), Intent::Undo)).unwrap();
    assert_eq!(writer.current(), Some(&after));
    assert!(!writer.is_dirty());
    assert_eq!(writer.history(), (0, 1));
    assert_eq!(writer.version(first).unwrap().project, marked);
    assert_eq!(writer.version(second).unwrap().project, after);
}

#[test]
fn unsupported_meter_forms_and_overflow_leave_no_durable_effect() {
    let directory = TempProject::new().unwrap();
    let before = score_only();
    let mut writer = Writer::create(directory.path(), before.clone(), &[]).unwrap();
    let version = save(&mut writer, 1);
    let digest = writer.version(version).unwrap().digest;
    let short = OrdinaryLength::new(Rational::new(2, 1).unwrap()).unwrap();
    let meter = TimeSignature::new(3, 4).unwrap();
    let generation = writer.generation();
    for (length, time_signature, kind) in [
        (short, Some(meter), MeasureKind::Regular),
        (short, Some(meter), MeasureKind::Pickup),
        (meter.nominal_length(), Some(meter), MeasureKind::Pickup),
        (meter.nominal_length(), None, MeasureKind::Regular),
    ] {
        let command = Command::SetMeasureLength {
            measure: bar(1),
            length,
            time_signature,
            kind,
        };
        assert!(matches!(
            writer.submit_editor(edit(&writer, 2, command)),
            Err(Error::Unsupported("editor command"))
        ));
    }
    assert!(matches!(
        writer.submit_editor(edit(&writer, 2, set_meter(5, 4))),
        Err(Error::Unsupported("editor command"))
    ));
    let overflow = durable(&writer, 2, set_meter(2, 4));
    assert!(matches!(
        writer.submit(&overflow),
        Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { reason: Rejection::MeasureOverflow { .. }, .. })
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&overflow).unwrap().is_none());
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.current().unwrap().revision(), before.revision());
    assert_eq!(writer.current_version(), Some(version));
    assert_eq!(writer.version(version).unwrap().digest, digest);
    assert!(!writer.is_dirty());

    // The failed edit left operation 2 available for a valid resize.
    writer
        .submit_editor(edit(&writer, 2, set_meter(3, 4)))
        .unwrap()
        .unwrap();
    assert_eq!(writer.history(), (1, 0));
}
