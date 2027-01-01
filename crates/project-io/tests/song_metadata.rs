#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::{path::Path, process::Command as Process};

use fixture::{Fixture, TempProject, at, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Command, CommandResult, Outcome, Playability, Request as EditorRequest, Revision,
    SongMetadata,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request, SaveStart, Writer};
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};

const CREDITS: &str = r#"{"title":"Lanterns < & ✨","artist":"Harbor's Group","author":"Amé 山"}"#;
const CLEAR: &str = r#"{"title":"","artist":"","author":""}"#;
const LEGACY_FINGERPRINT: &str = "0456586cc6e38676c919a8988ca822bb7f09f7b629814212ffeea651ebd4235d";

fn credits() -> SongMetadata {
    SongMetadata::new("Lanterns < & ✨", "Harbor's Group", "Ame\u{301} 山").unwrap()
}

fn set(metadata: SongMetadata) -> Intent {
    Intent::Edit(vec![Edit::SetSongMetadata { metadata }])
}

fn snapshot(path: &Path, operation: u128) -> (String, [u8; 32]) {
    Connection::open_with_flags(
        path.join("project.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT payload, digest FROM versions WHERE operation=?1",
        [op(operation).to_bytes()],
        |row| {
            let payload = String::from_utf8(row.get(0)?).expect("snapshot is UTF-8");
            Ok((payload, row.get(1)?))
        },
    )
    .unwrap()
}

#[test]
fn legacy_save_keeps_exact_bytes_and_compares_only_song_metadata_after_reopen() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let v1 = save(&mut writer, 1);
    writer.close_clean().unwrap();

    let original = snapshot(directory.path(), 1);
    assert!(!original.0.contains("song_metadata"));
    assert_eq!(
        format!("{:x}", Sha256::digest(original.0.as_bytes())),
        LEGACY_FINGERPRINT
    );

    let mut writer = Writer::open(directory.path()).unwrap();
    let legacy = writer.current().unwrap();
    assert!(legacy.song_metadata().is_empty());
    assert_eq!(legacy.revision(), Revision::INITIAL);
    let durable = writer.request(op(2), set(credits()));
    let edit = EditorRequest {
        project: legacy.id(),
        session: writer.session(),
        operation: op(2),
        expected: legacy.revision(),
        action: Action::Edit {
            commands: vec![Command::SetSongMetadata {
                metadata: credits(),
            }],
            playability: Playability::Report,
        },
    };
    let receipt = writer.submit_editor(edit.clone()).unwrap().unwrap();
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = receipt.outcome
    else {
        panic!("one new edit");
    };
    assert_eq!(results, [CommandResult::SongMetadataSet]);
    let stored = writer.lookup(&durable).unwrap().unwrap();
    assert!(
        matches!(&stored.effect, Effect::Edited(edit, ids) if edit.id == transaction && ids.is_empty())
    );
    assert!(writer.submit_editor(edit).unwrap().is_none());
    assert!(writer.is_dirty());
    assert_eq!(writer.history(), (1, 0));
    let v2 = save(&mut writer, 3);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.versions(None, 8).unwrap(), [v1, v2]);
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.history(), (0, 0));
    let before = writer.version(v1).unwrap();
    let after = writer.version(v2).unwrap();
    assert_eq!(before.digest, original.1);
    assert_ne!(before.digest, after.digest);
    assert_eq!(after.project.revision(), Revision::new(1));
    assert_eq!(
        before.project.identity_watermark(),
        after.project.identity_watermark()
    );
    assert_eq!(after.project.song_metadata(), &credits());
    let diff = writer.diff(v1, v2).unwrap();
    assert!(diff.song_metadata_changed);
    assert!(diff.notes.is_empty());
    assert!(diff.events.is_empty());
    assert!(!diff.timeline_changed);
    assert!(!diff.score_changed);
    assert!(!diff.media_changed);
    assert!(!writer.diff(v2, v2).unwrap().song_metadata_changed);
    assert_eq!(writer.submit(&durable).unwrap(), stored);
    writer.close_clean().unwrap();

    assert_eq!(snapshot(directory.path(), 1), original);
    let (marked, digest) = snapshot(directory.path(), 3);
    assert_eq!(digest, after.digest);
    assert!(marked.ends_with(&format!(r#","song_metadata":{CREDITS}}}"#)));
}

#[test]
fn clear_undo_and_recovery_keep_assignments_and_exact_receipts() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let project = fixture.project.clone().with_song_metadata(credits());
    let mut writer = Writer::create(directory.path(), project, &fixture.originals()).unwrap();
    let v1 = save(&mut writer, 1);
    let replacement = SongMetadata::new("", "Morning Shore", "").unwrap();
    let stale = writer.request(op(3), set(SongMetadata::default()));
    let batch = writer.request(
        op(2),
        Intent::Edit(vec![
            Edit::SetSongMetadata {
                metadata: replacement.clone(),
            },
            Edit::InsertRest {
                voice: voice(),
                at: at(3, 0),
                value: quarter(),
            },
        ]),
    );
    let batch = Request::from_bytes(&batch.to_bytes().unwrap()).unwrap();
    let edited = writer.submit(&batch).unwrap();
    let Effect::Edited(_, ids) = &edited.effect else {
        panic!("mixed batch receipt");
    };
    let [Assigned::Rest(rest)] = ids.as_slice() else {
        panic!("only the new rest receives an identity");
    };
    let with_rest = writer.current().unwrap().clone();
    assert_eq!(with_rest.song_metadata(), &replacement);
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert_eq!(writer.lookup(&stale).unwrap(), None);
    let mut conflict = batch.clone();
    conflict.intent = set(replacement);
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));

    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert!(!writer.is_dirty());
    assert_eq!(writer.current().unwrap().song_metadata(), &credits());
    assert_eq!(writer.history(), (0, 1));
    let noop = writer.request(op(5), set(credits()));
    let unchanged = writer.submit(&noop).unwrap();
    assert_eq!(unchanged.effect, Effect::Unchanged);
    assert_eq!(unchanged.revision, noop.expected);
    assert_eq!(writer.history(), (0, 1));
    writer.submit(&writer.request(op(6), Intent::Redo)).unwrap();
    assert_eq!(writer.current(), Some(&with_rest));

    let clear = writer.request(op(7), set(SongMetadata::default()));
    let wire = clear.to_bytes().unwrap();
    assert!(
        std::str::from_utf8(&wire)
            .unwrap()
            .contains(&format!(r#""set_song_metadata":{CLEAR}"#))
    );
    let clear = Request::from_bytes(&wire).unwrap();
    let cleared = writer.submit(&clear).unwrap();
    assert!(matches!(&cleared.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let unsaved = writer.current().unwrap().clone();
    assert!(unsaved.song_metadata().is_empty());
    assert_eq!(unsaved.score(), with_rest.score());
    assert_eq!(writer.history(), (2, 0));
    drop(writer);

    let child = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reopen_pending_recovery",
            "--ignored",
            "--nocapture",
        ])
        .env("TOO_LOUD_CREDITS_PROJECT", directory.path())
        .env("TOO_LOUD_CREDITS_CLEAR", String::from_utf8(wire).unwrap())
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
            .any(|line| line == "fresh-song-metadata-receipt-verified"),
        "fresh-process verification did not run: {}",
        String::from_utf8_lossy(&child.stdout)
    );

    let mut writer = Writer::open(directory.path()).unwrap();
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.current_version(), Some(v1));
    assert_eq!(writer.current().unwrap().song_metadata(), &credits());
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &unsaved);
    let generation = writer.generation();
    assert_eq!(writer.submit(&batch).unwrap(), edited);
    assert_eq!(writer.submit(&noop).unwrap(), unchanged);
    assert_eq!(writer.submit(&clear).unwrap(), cleared);
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert!(matches!(writer.submit(&stale), Err(Error::UnknownOutcome)));
    assert!(matches!(
        writer.submit(&writer.request(op(8), set(credits()))),
        Err(Error::NeedsRecovery)
    ));
    assert_eq!(writer.generation(), generation);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current(), Some(&unsaved));
    let v2 = save(&mut writer, 8);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.current_version(), Some(v2));
    let diff = writer.diff(v1, v2).unwrap();
    assert!(diff.song_metadata_changed);
    assert!(diff.score_changed);
    assert!(!diff.timeline_changed);
    assert!(!diff.media_changed);
    assert!(diff.notes.is_empty());
    assert_eq!(diff.events.len(), 1);
    assert_eq!(diff.events[0].id, *rest);
    assert!(diff.events[0].before.is_none());
    assert_eq!(diff.events[0].after.as_ref().unwrap().at, at(3, 0));
    writer.close_clean().unwrap();
    assert!(!snapshot(directory.path(), 8).0.contains("song_metadata"));
}

#[test]
#[ignore = "spawned by clear_undo_and_recovery_keep_assignments_and_exact_receipts"]
fn reopen_pending_recovery() {
    let directory = std::env::var_os("TOO_LOUD_CREDITS_PROJECT").unwrap();
    let envelope = std::env::var("TOO_LOUD_CREDITS_CLEAR").unwrap();
    let clear = Request::from_bytes(envelope.as_bytes()).unwrap();
    let mut writer = Writer::open(directory).unwrap();
    assert_ne!(writer.session(), clear.session);
    let offer = writer.recovery_offer().unwrap();
    let generation = writer.generation();
    let receipt = writer.submit(&clear).unwrap();
    assert!(matches!(receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current().unwrap().song_metadata(), &credits());
    assert!(
        writer
            .recovery_snapshot(&offer)
            .unwrap()
            .song_metadata()
            .is_empty()
    );
    println!("fresh-song-metadata-receipt-verified");
}

#[test]
fn malformed_song_metadata_is_refused_even_with_a_matching_snapshot_digest() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let mut save_request = writer.save_request(op(1)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save_request).unwrap() else {
        panic!("fresh save");
    };
    writer.finish_save(&ticket).unwrap();
    let edit = writer.request(op(2), set(credits()));
    let wire = String::from_utf8(edit.to_bytes().unwrap()).unwrap();
    assert!(wire.contains(&format!(r#""set_song_metadata":{CREDITS}"#)));
    assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), edit);
    writer.close_clean().unwrap();

    let (original, _) = snapshot(directory.path(), 1);
    let db = Connection::open(directory.path().join("project.sqlite3")).unwrap();
    let result: Vec<u8> = db
        .query_row(
            "SELECT result FROM operations WHERE id=?1",
            [op(1).to_bytes()],
            |row| row.get(0),
        )
        .unwrap();

    enum Failure {
        Shape,
        Value,
        Canonical,
    }
    for (record, failure) in [
        ("null", Failure::Shape),
        (r#"{"title":"Lanterns","artist":""}"#, Failure::Shape),
        (r#"{"title":4,"artist":"","author":""}"#, Failure::Shape),
        (
            r#"{"title":"Lanterns","artist":"","author":"","Private fixture key":""}"#,
            Failure::Shape,
        ),
        (
            r#"{"title":"Lanterns","title":"Echo","artist":"","author":""}"#,
            Failure::Shape,
        ),
        (
            r#"{"title":" Lanterns","artist":"","author":""}"#,
            Failure::Value,
        ),
        (
            r#"{"title":"Lanterns\u2028Echo","artist":"","author":""}"#,
            Failure::Value,
        ),
        (
            r#"{"title":"Lanterns","author":"","artist":""}"#,
            Failure::Canonical,
        ),
        (
            r#"{"title":"\u004canterns","artist":"","author":""}"#,
            Failure::Canonical,
        ),
        (CLEAR, Failure::Canonical),
    ] {
        if record != CLEAR {
            let changed = wire.replace(CREDITS, record);
            let error = Request::from_bytes(changed.as_bytes()).unwrap_err();
            assert!(!error.to_string().contains("Private fixture key"));
            assert!(
                match failure {
                    Failure::Shape => matches!(error, Error::Json(_)),
                    Failure::Value => matches!(error, Error::Value(_)),
                    Failure::Canonical =>
                        matches!(error, Error::Invalid("noncanonical operation envelope")),
                },
                "{record}: {error}"
            );
        }

        // Supply a consistent Save envelope and checksums so loading reaches the snapshot codec.
        let payload = format!(
            r#"{},"song_metadata":{record}}}"#,
            original.strip_suffix('}').unwrap()
        );
        let digest: [u8; 32] = Sha256::digest(payload.as_bytes()).into();
        save_request.intent = Intent::Save(digest);
        let envelope = save_request.to_bytes().unwrap();
        let mut checksum = Sha256::new();
        checksum.update((envelope.len() as u64).to_be_bytes());
        checksum.update(&envelope);
        checksum.update(&result);
        let checksum: [u8; 32] = checksum.finalize().into();
        db.execute(
            "UPDATE versions SET payload=?1, digest=?2 WHERE operation=?3",
            params![payload.as_bytes(), digest, op(1).to_bytes()],
        )
        .unwrap();
        db.execute(
            "UPDATE operations SET envelope=?1, digest=?2 WHERE id=?3",
            params![envelope, checksum, op(1).to_bytes()],
        )
        .unwrap();

        let error = Writer::open(directory.path())
            .err()
            .expect("invalid snapshot");
        assert!(!error.to_string().contains("Private fixture key"));
        assert!(
            match failure {
                Failure::Shape => matches!(error, Error::Json(_)),
                Failure::Value => matches!(error, Error::Value(_)),
                Failure::Canonical => matches!(error, Error::Invalid("noncanonical snapshot")),
            },
            "{record}: {error}"
        );
    }
}
