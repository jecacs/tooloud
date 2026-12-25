#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::{path::Path, process::Command};

use librecompose_project_core::SessionId;
use librecompose_project_io::VersionId;

#[test]
fn two_saves_reopen() {
    let project = fixture::TempProject::new().unwrap();
    let (before, after, session) = fixture::create_versions(project.path());
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "reopen_saved_score_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_FIXTURE", project.path())
        .env("TOOLOUD_BEFORE", fixture::hex(&before.to_bytes()))
        .env("TOOLOUD_AFTER", fixture::hex(&after.to_bytes()))
        .env("TOOLOUD_SESSION", fixture::hex(&session.to_bytes()))
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let stdout = String::from_utf8(child.stdout).unwrap();
    assert!(
        stdout.contains("V2 current, new session, Undo 0 and Redo 0"),
        "{stdout}"
    );
    print!("{stdout}");
}

#[test]
#[ignore = "spawned by two_saves_reopen"]
fn reopen_saved_score_child() {
    let path = std::env::var_os("TOOLOUD_FIXTURE").unwrap();
    let read = |key| std::env::var(key).unwrap();
    fixture::inspect_versions(
        Path::new(&path),
        VersionId::from_bytes(fixture::unhex(&read("TOOLOUD_BEFORE"))).unwrap(),
        VersionId::from_bytes(fixture::unhex(&read("TOOLOUD_AFTER"))).unwrap(),
        SessionId::from_bytes(fixture::unhex(&read("TOOLOUD_SESSION"))).unwrap(),
    );
}

use librecompose_project_core::{
    Alteration, Anchor, CommandError, EventId, NoteId, Occurrence, PlaybackEvent, Rejection,
    Revision, SourceFrame, Step,
};
use librecompose_project_io::{
    Assigned, Edit, Effect, Error, Intent, SaveClose, SaveStart, Writer,
};

#[test]
fn shared_and_repeated_timeline_survive_the_codec() {
    let source_dir = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut writer = Writer::create(
        source_dir.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let saved = fixture::save(&mut writer, 1);
    let originals = writer.sources().unwrap();
    writer.close_clean().unwrap();
    let mut writer = Writer::open(source_dir.path()).unwrap();
    let stored = writer.version(saved).unwrap();
    assert_eq!(stored.project, fixture.project);
    assert_eq!(stored.project.revision(), fixture.project.revision());
    assert_eq!(
        stored.project.identity_watermark(),
        fixture.project.identity_watermark()
    );
    assert_eq!(writer.sources().unwrap(), originals);
    assert_eq!(originals[0].channels, [7]);
    assert_eq!(originals[1].channels, [3, 1]);
    let take = std::fs::read(source_dir.path().join(&originals[0].name)).unwrap();
    assert_eq!(take, fixture.originals()[0].bytes);
    assert_ne!(originals[0].digest, originals[1].digest);
    let timeline = stored.project.timeline();
    assert_eq!(timeline.measures().len(), 8);
    assert!(timeline.measures().iter().all(|m| {
        m.time_signature()
            .is_some_and(|meter| (meter.numerator(), meter.denominator()) == (4, 4))
    }));
    let tempo = timeline.tempo();
    let rate = fixture::rate(48_000);
    assert_eq!(
        tempo.changes()[0].mark().quarters_per_minute().numerator(),
        120
    );
    assert_eq!(tempo.changes()[1].at().quarters().numerator(), 16);
    assert_eq!(
        tempo.changes()[1].mark().quarters_per_minute().numerator(),
        96
    );
    let start = |bar| {
        timeline
            .start_of(Occurrence::new(fixture::bar(bar), 1).unwrap())
            .unwrap()
    };
    let output_frame = |at| tempo.frame(at, rate).unwrap().get();
    assert_eq!(
        [
            output_frame(start(5)),
            output_frame(start(6)),
            output_frame(timeline.end())
        ],
        [384_000, 504_000, 864_000]
    );
    let clips = stored.project.media().tracks()[0].clips();
    assert_eq!(clips[0].range().end(), SourceFrame::new(96_000));
    let Anchor::Elapsed(time) = clips[0].anchor() else {
        panic!("elapsed take")
    };
    assert_eq!(time.exact_seconds().unwrap().numerator(), 8);
    let link = clips[1].link().unwrap();
    assert_eq!(
        link.occurrence(),
        Occurrence::new(fixture::bar(5), 1).unwrap()
    );
    assert_eq!(link.start().quarters().numerator(), 16);
    let explicitly_spelled = stored
        .project
        .describe_notes()
        .find(|note| {
            note.sounding()
                .is_some_and(|p| p.step() == Step::C && p.alteration() == Alteration::Sharp)
        })
        .unwrap();
    assert_eq!(explicitly_spelled.written().unwrap().step(), Step::D);
    assert_eq!(
        explicitly_spelled.written().unwrap().alteration(),
        Alteration::Flat
    );
    assert_eq!(clip_starts(&stored.project), [384_000, 384_000]);
    writer.close_clean().unwrap();

    let slower = fixture::Fixture::shared(96);
    let directory = fixture::TempProject::new().unwrap();
    let mut writer = Writer::create(
        directory.path(),
        slower.project.clone(),
        &slower.originals(),
    )
    .unwrap();
    let version = fixture::save(&mut writer, 1);
    writer.close_clean().unwrap();
    let reopened = Writer::open(directory.path()).unwrap();
    let slower = reopened.version(version).unwrap();
    assert_eq!(clip_starts(&slower.project), [384_000, 480_000]);
    assert_eq!(reopened.sources().unwrap(), originals);

    let repeated = fixture::Fixture::repeated();
    let directory = fixture::TempProject::new().unwrap();
    let mut writer = Writer::create(
        directory.path(),
        repeated.project.clone(),
        &repeated.originals(),
    )
    .unwrap();
    let version = fixture::save(&mut writer, 1);
    writer.close_clean().unwrap();
    let reopened = Writer::open(directory.path()).unwrap();
    let repeated = reopened.version(version).unwrap();
    assert_eq!(repeated.project.timeline().form().count(), 8);
    assert_eq!(
        repeated
            .project
            .timeline()
            .occurrences_of(fixture::bar(1))
            .count(),
        2
    );
    assert_eq!(clip_starts(&repeated.project), [0, 504_000]);
    assert_eq!(
        repeated.project.media().tracks()[0].clips()[1]
            .link()
            .unwrap()
            .occurrence(),
        Occurrence::new(fixture::bar(2), 2).unwrap()
    );
}

fn clip_starts(project: &librecompose_project_core::Project) -> Vec<i64> {
    let playback = project.playback(fixture::rate(48_000)).unwrap();
    assert!(playback.unplaced().is_empty());
    playback
        .events()
        .iter()
        .filter_map(|event| match event {
            PlaybackEvent::Clip { start, .. } => Some(start.get()),
            _ => None,
        })
        .collect()
}

#[test]
fn restore_undo_retry_and_save_preserve_session_history() {
    let project = fixture::TempProject::new().unwrap();
    let (before, after, _) = fixture::create_versions(project.path());
    let mut writer = Writer::open(project.path()).unwrap();
    let old = writer.version(before).unwrap();
    let new = writer.version(after).unwrap();
    let difference = writer.diff(before, after).unwrap();
    assert_eq!(difference.notes.len(), 1);
    assert_eq!(difference.notes[0].id, fixture::g1());
    assert!(!difference.timeline_changed);
    assert!(!difference.media_changed);
    assert!(difference.score_changed);
    assert_eq!(
        difference.notes[0].before.as_ref().unwrap().midi(),
        Some(64)
    );
    assert_eq!(difference.notes[0].after.as_ref().unwrap().midi(), Some(66));
    assert!(matches!(
        writer
            .submit(&writer.request(fixture::op(4), Intent::Restore(after)))
            .unwrap()
            .effect,
        Effect::Unchanged
    ));
    let restore = writer.request(fixture::op(5), Intent::Restore(before));
    let restored = writer.submit(&restore).unwrap();
    assert!(matches!(restored.effect, Effect::Edited(..)));
    assert_eq!(restored.revision, Revision::new(2));
    assert_eq!(writer.current(), Some(&old.project));
    writer
        .submit(&writer.request(fixture::op(6), Intent::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&new.project));
    assert_eq!(writer.submit(&restore).unwrap(), restored);
    assert_eq!(writer.history(), (0, 1));
    assert!(!writer.is_dirty());
    writer
        .submit(&writer.request(fixture::op(7), Intent::Redo))
        .unwrap();
    writer
        .submit(&writer.request(fixture::op(8), fixture::fret(3)))
        .unwrap();
    writer
        .submit(&writer.request(fixture::op(9), Intent::Undo))
        .unwrap();
    assert_eq!(writer.history(), (1, 1));
    writer.cancel_close().unwrap();
    let third = fixture::save(&mut writer, 10);
    assert_eq!(writer.history(), (1, 1));
    assert_eq!(writer.versions(None, 8).unwrap(), [before, after, third]);
    assert_eq!(writer.version(before).unwrap().digest, old.digest);
    assert_eq!(writer.version(after).unwrap().digest, new.digest);
    writer.close_clean().unwrap();
    let mut writer = Writer::open(project.path()).unwrap();
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.submit(&restore).unwrap(), restored);
    assert_eq!(writer.current_version(), Some(third));
}

#[test]
fn delayed_save_never_overwrites_or_closes_newer_work() {
    let temp = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut writer =
        Writer::create(temp.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let captured = writer.save_request(fixture::op(1)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&captured).unwrap() else {
        panic!("ticket")
    };
    let reused = writer.request(fixture::op(1), fixture::fret(3));
    assert!(matches!(
        writer.submit(&reused),
        Err(Error::OperationConflict)
    ));
    let other = writer.save_request(fixture::op(2)).unwrap();
    assert!(matches!(
        writer.begin_save(&other),
        Err(Error::SaveInProgress)
    ));
    writer
        .submit(&writer.request(fixture::op(3), fixture::fret(2)))
        .unwrap();
    let (receipt, disposition) = writer.finish_save_and_close(&ticket).unwrap();
    assert_eq!(disposition, SaveClose::KeptOpen);
    let Effect::Saved(version) = receipt.effect else {
        panic!("saved")
    };
    assert_eq!(writer.version(version).unwrap().project, fixture.project);
    assert!(writer.is_dirty());
    assert_eq!(writer.history(), (1, 0));
    assert!(matches!(
        writer.finish_save(&ticket),
        Err(Error::StaleToken)
    ));
    let SaveStart::AlreadySaved(old) = writer.begin_save(&captured).unwrap() else {
        panic!("old save")
    };
    assert_eq!(old, receipt);
    let cancel = writer.save_request(fixture::op(4)).unwrap();
    let SaveStart::Captured(cancelled) = writer.begin_save(&cancel).unwrap() else {
        panic!("ticket")
    };
    writer.cancel_save(&cancelled).unwrap();
    assert!(matches!(
        writer.finish_save(&cancelled),
        Err(Error::StaleToken)
    ));
    assert!(writer.lookup(&cancel).unwrap().is_none());
    assert_eq!(writer.versions(None, 16).unwrap(), [version]);
    drop(writer);

    let mut writer = Writer::open(temp.path()).unwrap();
    assert_eq!(writer.current(), Some(&fixture.project));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(
        writer
            .recovery_snapshot(&offer)
            .unwrap()
            .describe_note(fixture::g1())
            .unwrap()
            .midi(),
        Some(66)
    );
    let new_save = writer.request(fixture::op(5), Intent::Save(offer.digest()));
    assert!(matches!(
        writer.begin_save(&new_save),
        Err(Error::NeedsRecovery)
    ));
    let new_edit = writer.request(fixture::op(5), fixture::fret(3));
    assert!(matches!(
        writer.submit(&new_edit),
        Err(Error::NeedsRecovery)
    ));
    assert!(matches!(
        writer.finish_save(&ticket),
        Err(Error::NeedsRecovery)
    ));
    let old_session = writer.session();
    writer.accept_recovery(&offer).unwrap();
    assert_ne!(writer.session(), old_session);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.is_dirty());
    assert!(matches!(
        writer.accept_recovery(&offer),
        Err(Error::StaleToken)
    ));
    drop(writer);
    let writer = Writer::open(temp.path()).unwrap();
    assert!(writer.recovery_offer().is_some());
    assert_eq!(writer.current_version(), Some(version));
    assert_eq!(writer.lookup(&captured).unwrap(), Some(receipt));
}

#[test]
fn rejected_allocations_stay_retired_and_retries_keep_the_original_result() {
    let temp = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut writer =
        Writer::create(temp.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    fixture::save(&mut writer, 1);
    let before = writer.current().unwrap().identity_watermark();
    let rest = |position| Edit::InsertRest {
        voice: fixture::voice(),
        at: position,
        value: fixture::quarter(),
    };
    let rejected = writer.request(
        fixture::op(2),
        Intent::Edit(vec![rest(fixture::at(1, 3)), rest(fixture::at(1, 4))]),
    );
    let Err(Error::Command(error)) = writer.submit(&rejected) else {
        panic!("rejected batch")
    };
    assert!(matches!(*error, CommandError::Rejected { command: 1, .. }));
    let issued = writer.current().unwrap().identity_watermark();
    assert_eq!(u128::from_be_bytes(issued), u128::from_be_bytes(before) + 1);
    assert_eq!(writer.current(), Some(&fixture.project));
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&rejected).unwrap().is_none());
    writer.close_clean().unwrap();

    let mut writer = Writer::open(temp.path()).unwrap();
    assert_eq!(writer.current().unwrap().identity_watermark(), issued);
    assert!(writer.recovery_offer().is_none());
    assert!(matches!(
        writer.submit(&rejected),
        Err(Error::UnknownOutcome)
    ));
    let good = writer.request(fixture::op(2), Intent::Edit(vec![rest(fixture::at(1, 3))]));
    let accepted = writer.submit(&good).unwrap();
    let Effect::Edited(transaction, assigned) = &accepted.effect else {
        panic!("edited")
    };
    assert_eq!(transaction.session, good.session);
    let [Assigned::Rest(event)] = assigned.as_slice() else {
        panic!("one new rest")
    };
    assert_eq!(
        u128::from_be_bytes(event.to_bytes()),
        u128::from_be_bytes(issued) + 1
    );
    assert_eq!(EventId::from_bytes(event.to_bytes()).unwrap(), *event);
    assert_eq!(
        NoteId::from_bytes(fixture::g1().to_bytes()).unwrap(),
        fixture::g1()
    );
    writer
        .submit(&writer.request(fixture::op(3), Intent::Undo))
        .unwrap();
    assert_eq!(writer.submit(&good).unwrap(), accepted);
    assert_eq!(writer.current().unwrap().revision(), Revision::new(2));
    let unchanged = writer.request(fixture::op(4), fixture::fret(0));
    assert_eq!(writer.submit(&unchanged).unwrap().effect, Effect::Unchanged);
    let mut changed = unchanged.clone();
    changed.intent = fixture::fret(2);
    assert!(matches!(
        writer.submit(&changed),
        Err(Error::OperationConflict)
    ));
    writer.close_clean().unwrap();
    let mut writer = Writer::open(temp.path()).unwrap();
    assert_eq!(writer.current().unwrap().revision(), Revision::new(2));
    assert_eq!(writer.submit(&good).unwrap(), accepted);
    assert_eq!(writer.submit(&unchanged).unwrap().effect, Effect::Unchanged);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.recovery_offer().is_none());
}

#[test]
fn exhausted_watermark_survives_open_and_refuses_allocation() {
    let temp = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let exhausted = fixture
        .project
        .clone()
        .resume(Revision::new(8), [0xff; 16])
        .unwrap();
    let mut writer = Writer::create(temp.path(), exhausted, &fixture.originals()).unwrap();
    fixture::save(&mut writer, 1);
    writer.close_clean().unwrap();
    let mut writer = Writer::open(temp.path()).unwrap();
    let add = writer.request(
        fixture::op(2),
        Intent::Edit(vec![Edit::InsertRest {
            voice: fixture::voice(),
            at: fixture::at(1, 3),
            value: fixture::quarter(),
        }]),
    );
    let Err(Error::Command(error)) = writer.submit(&add) else {
        panic!("exhausted")
    };
    assert_eq!(
        *error,
        CommandError::Rejected {
            command: 0,
            reason: Rejection::IdentitiesExhausted
        }
    );
    assert!(writer.lookup(&add).unwrap().is_none());
    assert_eq!(writer.current().unwrap().identity_watermark(), [0xff; 16]);
}

#[test]
fn inserted_note_receipt_is_stable_and_discard_preserves_retirement() {
    use librecompose_project_core::{Fingering, Fret, KeySignature, NoteInput, StringNumber};

    let temp = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut writer =
        Writer::create(temp.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let first = fixture::save(&mut writer, 1);
    let unchanged = fixture::save(&mut writer, 2);
    assert_ne!(unchanged, first);
    assert_eq!(
        writer.version(first).unwrap().digest,
        writer.version(unchanged).unwrap().digest
    );

    let rest = Edit::InsertRest {
        voice: fixture::voice(),
        at: fixture::at(3, 0),
        value: fixture::quarter(),
    };
    let note = Edit::InsertNote {
        voice: fixture::voice(),
        at: fixture::at(4, 0),
        value: fixture::quarter(),
        input: NoteInput::Fret {
            fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
            key: KeySignature::new(1).unwrap(),
        },
    };
    let bad = writer.request(
        fixture::op(4),
        Intent::Edit(vec![rest.clone(), rest.clone()]),
    );
    assert!(matches!(writer.submit(&bad), Err(Error::Command(_))));
    assert!(writer.lookup(&bad).unwrap().is_none());
    let corrected = writer.request(
        fixture::op(4),
        Intent::Edit(vec![rest.clone(), note.clone()]),
    );
    let receipt = writer.submit(&corrected).unwrap();
    let Effect::Edited(_, assigned) = &receipt.effect else {
        panic!("batch assignment")
    };
    let [Assigned::Rest(_), Assigned::Note(event_id, note_id)] = assigned.as_slice() else {
        panic!("rest then note")
    };
    assert_eq!(
        writer
            .current()
            .unwrap()
            .describe_note(*note_id)
            .unwrap()
            .event,
        *event_id
    );
    let changed = writer.request(fixture::op(4), Intent::Edit(vec![note, rest.clone()]));
    assert!(matches!(
        writer.submit(&changed),
        Err(Error::OperationConflict)
    ));
    let retired = writer.current().unwrap().identity_watermark();

    let discard = writer.discard_request(fixture::op(5)).unwrap();
    let discarded = writer.discard_and_close(&discard).unwrap();
    let mut writer = Writer::open(temp.path()).unwrap();
    assert_eq!(writer.submit(&corrected).unwrap(), receipt);
    assert_eq!(writer.lookup(&discard).unwrap(), Some(discarded));
    assert_eq!(writer.current_version(), Some(unchanged));
    assert_eq!(writer.current().unwrap().revision(), Revision::new(1));
    assert_eq!(writer.current().unwrap().identity_watermark(), retired);
    assert!(writer.current().unwrap().describe_note(*note_id).is_none());
    let next = writer.request(fixture::op(6), Intent::Edit(vec![rest]));
    let Effect::Edited(_, assigned) = writer.submit(&next).unwrap().effect else {
        panic!("one rest")
    };
    let [Assigned::Rest(rest_id)] = assigned.as_slice() else {
        panic!("one rest id")
    };
    assert_eq!(
        u128::from_be_bytes(rest_id.to_bytes()),
        u128::from_be_bytes(retired) + 1
    );
    assert!(writer.is_dirty());
    assert_eq!(writer.current().unwrap().revision(), Revision::new(2));
    let changed = fixture::save(&mut writer, 7);
    let diff = writer.diff(unchanged, changed).unwrap();
    assert_eq!(diff.events.len(), 1);
    assert_eq!(diff.events[0].id, *rest_id);
    assert!(diff.events[0].before.is_none());
    assert!(diff.events[0].after.as_ref().unwrap().notes.is_empty());
}

#[test]
fn foreign_tickets_and_version_ids_cannot_cross_lineages() {
    let a = fixture::TempProject::new().unwrap();
    let b = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut first =
        Writer::create(a.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let mut second =
        Writer::create(b.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let one = first.save_request(fixture::op(1)).unwrap();
    let two = second.save_request(fixture::op(1)).unwrap();
    let SaveStart::Captured(ticket_a) = first.begin_save(&one).unwrap() else {
        panic!("first ticket")
    };
    let SaveStart::Captured(ticket_b) = second.begin_save(&two).unwrap() else {
        panic!("second ticket")
    };
    assert!(matches!(
        second.finish_save(&ticket_a),
        Err(Error::StaleToken)
    ));
    assert!(matches!(second.lookup(&one), Err(Error::Scope)));
    assert!(second.versions(None, 8).unwrap().is_empty());
    let (a, disposition) = first.finish_save_and_close(&ticket_a).unwrap();
    assert_eq!(disposition, SaveClose::Closed);
    let Effect::Saved(version) = a.effect else {
        panic!("first version")
    };
    assert!(matches!(second.version(version), Err(Error::Scope)));
    assert!(matches!(
        second.submit(&second.request(fixture::op(2), Intent::Restore(version))),
        Err(Error::Scope)
    ));
    second.finish_save(&ticket_b).unwrap();
}
