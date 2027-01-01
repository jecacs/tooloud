#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::path::Path;

use fixture::{Fixture, TempProject, bar, op, save};
use librecompose_project_core::SectionLabel;
use librecompose_project_io::{Edit, Effect, Error, Intent, Request, SaveStart, Writer};
use rusqlite::{Connection, OpenFlags, params};
use sha2::{Digest, Sha256};

const LEGACY_FINGERPRINT: &str = "0456586cc6e38676c919a8988ca822bb7f09f7b629814212ffeea651ebd4235d";
const VERSE: &str = "Verse & 山";

fn set(label: Option<&str>) -> Intent {
    Intent::Edit(vec![Edit::SetSection {
        measure: bar(2),
        label: label.map(|text| SectionLabel::new(text).unwrap()),
    }])
}

fn snapshot(path: &Path, operation: u128) -> String {
    Connection::open_with_flags(
        path.join("project.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT payload FROM versions WHERE operation=?1",
        [op(operation).to_bytes()],
        |row| Ok(String::from_utf8(row.get(0)?).unwrap()),
    )
    .unwrap()
}

fn label(writer: &Writer) -> Option<&str> {
    writer
        .current()
        .unwrap()
        .timeline()
        .section_label(bar(2))
        .map(SectionLabel::as_str)
}

#[test]
fn section_operations_replay_across_undo_save_and_recovery() {
    let dir = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer =
        Writer::create(dir.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let before = save(&mut writer, 1);
    let original = snapshot(dir.path(), 1);
    assert_eq!(
        format!("{:x}", Sha256::digest(original.as_bytes())),
        LEGACY_FINGERPRINT
    );

    let verse = writer.request(op(2), set(Some(VERSE)));
    let wire = String::from_utf8(verse.to_bytes().unwrap()).unwrap();
    assert!(
        wire.contains(&format!(
            r#""set_section":["00800000000000000000000000000002","{VERSE}"]"#
        )),
        "{wire}"
    );
    assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), verse);
    let written = writer.submit(&verse).unwrap();
    assert!(matches!(&written.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(label(&writer), Some(VERSE));
    let marked = save(&mut writer, 3);

    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert_eq!(label(&writer), None);
    assert_eq!(writer.submit(&verse).unwrap(), written);
    assert_eq!(label(&writer), None);
    writer.submit(&writer.request(op(5), Intent::Redo)).unwrap();
    assert_eq!(label(&writer), Some(VERSE));

    let repeat = writer.request(op(6), set(Some(VERSE)));
    assert_eq!(writer.submit(&repeat).unwrap().effect, Effect::Unchanged);
    let replacement = writer.request(op(7), set(Some("Bridge")));
    let replaced = writer.submit(&replacement).unwrap();
    assert!(matches!(&replaced.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let mut conflict = replacement.clone();
    conflict.intent = set(None);
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    let clear = writer.request(op(8), set(None));
    let wire = String::from_utf8(clear.to_bytes().unwrap()).unwrap();
    assert!(wire.contains(r#""clear_section":"00800000000000000000000000000002""#));
    assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), clear);
    let cleared = writer.submit(&clear).unwrap();
    assert_eq!(label(&writer), None);
    assert!(matches!(&cleared.effect, Effect::Edited(_, ids) if ids.is_empty()));
    writer.submit(&writer.request(op(9), Intent::Undo)).unwrap();
    assert_eq!(label(&writer), Some("Bridge"));
    let pending = writer.current().unwrap().clone();
    assert_eq!(
        pending.timeline().tempo(),
        fixture.project.timeline().tempo()
    );
    assert_eq!(pending.score(), fixture.project.score());
    assert_eq!(
        pending.identity_watermark(),
        fixture.project.identity_watermark()
    );
    drop(writer);

    let mut writer = Writer::open(dir.path()).unwrap();
    assert_eq!(writer.current_version(), Some(marked));
    assert_eq!(label(&writer), Some(VERSE));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &pending);
    assert_eq!(writer.submit(&replacement).unwrap(), replaced);
    assert_eq!(writer.submit(&clear).unwrap(), cleared);
    assert_eq!(label(&writer), Some(VERSE));
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(label(&writer), Some("Bridge"));
    let recovered = save(&mut writer, 10);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(dir.path()).unwrap();
    assert_eq!(writer.current_version(), Some(recovered));
    assert!(writer.recovery_offer().is_none());
    assert_eq!(label(&writer), Some("Bridge"));
    let diff = writer.diff(before, recovered).unwrap();
    assert!(diff.timeline_changed);
    assert!(!diff.score_changed && !diff.song_metadata_changed && !diff.media_changed);
    assert!(diff.notes.is_empty() && diff.events.is_empty());
    assert_eq!(writer.version(before).unwrap().project, fixture.project);
    writer.close_clean().unwrap();

    assert_eq!(snapshot(dir.path(), 1), original);
    let marked_snapshot = snapshot(dir.path(), 3);
    assert_eq!(marked_snapshot.matches(r#""section":"#).count(), 1);
    assert!(marked_snapshot.contains(&format!(r#""section":"{VERSE}""#)));
    assert!(marked_snapshot.contains(r#""version":1"#));
}

#[test]
fn malformed_section_records_fail_closed_with_valid_checksums() {
    let dir = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer =
        Writer::create(dir.path(), fixture.project.clone(), &fixture.originals()).unwrap();
    let mut save_request = writer.save_request(op(1)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save_request).unwrap() else {
        panic!("initial save ticket");
    };
    writer.finish_save(&ticket).unwrap();
    let operation = writer.request(op(2), set(Some("Verse")));
    let wire = String::from_utf8(operation.to_bytes().unwrap()).unwrap();
    writer.close_clean().unwrap();
    let original = snapshot(dir.path(), 1);
    assert!(original.contains(r#""pickup":false}"#));
    let database = Connection::open(dir.path().join("project.sqlite3")).unwrap();
    let result: Vec<u8> = database
        .query_row(
            "SELECT result FROM operations WHERE id=?1",
            [op(1).to_bytes()],
            |row| row.get(0),
        )
        .unwrap();

    #[derive(Clone, Copy)]
    enum Expected {
        Label,
        Shape,
        Noncanonical,
        Valid,
    }
    let long = format!("\"{}\"", "🎸".repeat(33));
    for (value, expected) in [
        ("null", Expected::Label),
        (r#""""#, Expected::Label),
        ("17", Expected::Label),
        (r#"["Secret payload"]"#, Expected::Label),
        (r#"" Secret payload""#, Expected::Label),
        (r#""Secret payload\u202e""#, Expected::Label),
        (r#""Verse","section":"Verse""#, Expected::Shape),
        (r#""Verse","extra":false"#, Expected::Shape),
        (r#""\u0056erse""#, Expected::Noncanonical),
        (long.as_str(), Expected::Label),
        (r#""Verse""#, Expected::Valid),
    ] {
        let bytes = wire.replace(r#""Verse""#, value);
        if matches!(expected, Expected::Valid) {
            assert_eq!(Request::from_bytes(bytes.as_bytes()).unwrap(), operation);
        } else {
            let error = Request::from_bytes(bytes.as_bytes()).unwrap_err();
            assert!(!error.to_string().contains("Secret payload"));
            assert!(
                match expected {
                    Expected::Label =>
                        matches!(&error, Error::Json(json) if json.to_string().contains("invalid section label")),
                    Expected::Shape => matches!(&error, Error::Json(json) if json.is_syntax()),
                    Expected::Noncanonical =>
                        matches!(&error, Error::Invalid("noncanonical operation envelope")),
                    Expected::Valid => unreachable!(),
                },
                "{error}"
            );
        }
        let payload = original.replacen(
            r#""pickup":false}"#,
            &format!(r#""pickup":false,"section":{value}}}"#),
            1,
        );
        let digest: [u8; 32] = Sha256::digest(payload.as_bytes()).into();
        save_request.intent = Intent::Save(digest);
        let envelope = save_request.to_bytes().unwrap();
        let mut checksum = Sha256::new();
        checksum.update((envelope.len() as u64).to_be_bytes());
        checksum.update(&envelope);
        checksum.update(&result);
        let checksum: [u8; 32] = checksum.finalize().into();
        database
            .execute(
                "UPDATE versions SET payload=?1, digest=?2 WHERE operation=?3",
                params![payload.as_bytes(), digest, op(1).to_bytes()],
            )
            .unwrap();
        database
            .execute(
                "UPDATE operations SET envelope=?1, digest=?2 WHERE id=?3",
                params![envelope, checksum, op(1).to_bytes()],
            )
            .unwrap();
        let opened = Writer::open(dir.path());
        if matches!(expected, Expected::Valid) {
            let writer = opened.unwrap();
            let saved = writer.version(writer.current_version().unwrap()).unwrap();
            assert_eq!(
                saved
                    .project
                    .timeline()
                    .section_label(bar(1))
                    .unwrap()
                    .as_str(),
                "Verse"
            );
        } else {
            let error = opened.err().expect("invalid section snapshot");
            assert!(!error.to_string().contains("Secret payload"));
            assert!(
                match expected {
                    Expected::Label =>
                        matches!(&error, Error::Json(json) if json.to_string().contains("invalid section label")),
                    Expected::Shape => matches!(&error, Error::Json(json) if json.is_data()),
                    Expected::Noncanonical =>
                        matches!(&error, Error::Invalid("noncanonical snapshot")),
                    Expected::Valid => unreachable!(),
                },
                "{error}"
            );
        }
    }
}
