use std::{path::Path, process::Command};

use librecompose_project_core::{
    FrettedArticulation, RepeatSection, RepeatSectionKind, Revision, TempoMap, TimeSignature,
};
use rusqlite::{Connection, OpenFlags};

use super::*;
use crate::{
    database::{
        fault::{self, Action as Fault, Point},
        reseal_head,
    },
    directory::DATABASE,
    fixture::{self, Fixture, TempProject},
};

fn first_two_endings() -> RepeatSection {
    RepeatSection {
        start: fixture::bar(1),
        kind: RepeatSectionKind::Alternate {
            first: fixture::bar(2),
            second: fixture::bar(3),
            last: fixture::bar(3),
        },
    }
}

fn repeat_basis(project: &Project) -> Project {
    Project::new(
        project.id(),
        project.timeline().clone().with_tempo(TempoMap::default()),
        project.score().cloned(),
    )
    .unwrap()
}

#[test]
#[ignore = "spawned by the controlled process tests"]
fn interrupted_writer_child() {
    let path = std::env::var_os("TOOLOUD_PROJECT_FIXTURE").unwrap();
    let endpoint = std::env::var("TOOLOUD_FAULT_ENDPOINT").unwrap();
    let phase = std::env::var("TOOLOUD_FAULT_PHASE").unwrap();
    let mut writer = Writer::open(Path::new(&path)).unwrap();
    if let Some(offer) = writer.recovery_offer() {
        writer.accept_recovery(&offer).unwrap();
    }
    if endpoint == "accept" {
        assert!(writer.recovery_offer().is_none());
        assert_eq!(writer.history(), (0, 0));
        assert!(writer.is_dirty());
        std::process::exit(73);
    }
    let request = match endpoint.as_str() {
        "edit" => writer.request(fixture::op(100), fixture::fret(3)),
        "articulation" => writer.request(
            fixture::op(100),
            Intent::Edit(vec![crate::Edit::SetArticulation {
                note: fixture::g1(),
                articulation: FrettedArticulation::Dead,
                enabled: true,
            }]),
        ),
        "measure" => writer.request(
            fixture::op(100),
            Intent::Edit(vec![crate::Edit::InsertMeasure {
                before: None,
                meter: TimeSignature::COMMON_TIME,
            }]),
        ),
        "repeat" => writer.request(
            fixture::op(100),
            Intent::Edit(vec![crate::Edit::SetRepeatSection {
                replace: None,
                section: Some(first_two_endings()),
            }]),
        ),
        "save" => writer.save_request(fixture::op(100)).unwrap(),
        "discard" => writer.discard_request(fixture::op(100)).unwrap(),
        _ => panic!("unknown test endpoint"),
    };
    // Hand the caller its original session and exact snapshot basis before
    // the child asks the writer to act.
    println!(
        "child-envelope {}",
        fixture::hex(&request.to_bytes().unwrap())
    );
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    let (point, exit) = if phase == "before" {
        (Point::BeforeCommit, 71)
    } else {
        (Point::AfterDurableCommit, 72)
    };
    fault::at(point, Fault::Exit(exit));
    match endpoint.as_str() {
        "edit" | "articulation" => {
            writer.submit(&request).unwrap();
        }
        "measure" | "repeat" => {
            writer.submit_editor(request.to_core().unwrap()).unwrap();
        }
        "save" => {
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("ticket")
            };
            writer.finish_save(&ticket).unwrap();
        }
        "discard" => {
            writer.discard_and_close(&request).unwrap();
        }
        _ => unreachable!(),
    }
    panic!("expected process interruption");
}

#[test]
fn process_exit_around_edit_save_and_discard_commits() {
    for endpoint in [
        "edit",
        "articulation",
        "measure",
        "repeat",
        "save",
        "discard",
    ] {
        for phase in ["before", "after"] {
            let project = TempProject::new().unwrap();
            let fixture = Fixture::shared(120);
            let mut writer = if endpoint == "repeat" {
                Writer::create(project.path(), repeat_basis(&fixture.project), &[]).unwrap()
            } else {
                Writer::create(
                    project.path(),
                    fixture.project.clone(),
                    &fixture.originals(),
                )
                .unwrap()
            };
            let scope = writer.scope();
            let version = fixture::save(&mut writer, 1);
            let saved = writer.version(version).unwrap();
            let unsaved = writer.request(fixture::op(2), fixture::fret(2));
            let edit = matches!(endpoint, "edit" | "articulation" | "measure" | "repeat");
            if !edit {
                writer.submit(&unsaved).unwrap();
            }
            drop(writer);

            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "writer::tests::interrupted_writer_child",
                    "--exact",
                    "--ignored",
                    "--nocapture",
                ])
                .env("TOOLOUD_PROJECT_FIXTURE", project.path())
                .env("TOOLOUD_FAULT_ENDPOINT", endpoint)
                .env("TOOLOUD_FAULT_PHASE", phase)
                .output()
                .unwrap();
            let committed = phase == "after";
            assert_eq!(
                child.status.code(),
                Some(if committed { 72 } else { 71 }),
                "{endpoint}/{phase}: {} {}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            let out = String::from_utf8(child.stdout).unwrap();
            let encoded = out
                .lines()
                .find_map(|line| line.strip_prefix("child-envelope "))
                .unwrap();
            let bytes = encoded
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect::<Vec<_>>();
            let request = Request::from_bytes(&bytes).unwrap();
            assert_eq!(request.scope, scope);
            let expected = request.expected;
            let mut writer = Writer::open(project.path()).unwrap();
            let result = writer.lookup(&request).unwrap();
            assert_eq!(result.is_some(), committed);
            let clips = writer.versions(None, 8).unwrap();
            assert_eq!(
                clips.len(),
                1 + usize::from(committed && endpoint == "save")
            );
            assert_eq!(writer.version(version).unwrap().digest, saved.digest);
            if let Some(receipt) = result {
                let mut changed = request.clone();
                changed.intent = Intent::Undo;
                assert!(matches!(
                    writer.lookup(&changed),
                    Err(Error::OperationConflict)
                ));
                let mut changed = request.clone();
                changed.expected = Revision::new(expected.get() + 1);
                assert!(matches!(
                    writer.lookup(&changed),
                    Err(Error::OperationConflict)
                ));
                match endpoint {
                    "edit" => {
                        assert_eq!(writer.submit(&request).unwrap(), receipt);
                        let offer = writer.recovery_offer().unwrap();
                        let work = writer.recovery_snapshot(&offer).unwrap();
                        assert_eq!(work.revision(), Revision::new(1));
                        assert_eq!(work.describe_note(fixture::g1()).unwrap().midi(), Some(67));
                    }
                    "articulation" => {
                        assert_eq!(writer.submit(&request).unwrap(), receipt);
                        assert!(matches!(receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
                        let offer = writer.recovery_offer().unwrap();
                        let work = writer.recovery_snapshot(&offer).unwrap();
                        let note = work.describe_note(fixture::g1()).unwrap();
                        let original = saved.project.describe_note(fixture::g1()).unwrap();
                        assert_eq!(work.revision(), Revision::new(1));
                        assert_eq!(note.articulation(), Some(FrettedArticulation::Dead));
                        assert_eq!(original.articulation(), None);
                        assert_eq!(note.event, original.event);
                        assert_eq!(note.fingering(), original.fingering());
                        assert_eq!(note.sounding(), original.sounding());
                    }
                    "measure" => {
                        assert_eq!(writer.submit(&request).unwrap(), receipt);
                        assert!(
                            writer
                                .submit_editor(request.to_core().unwrap())
                                .unwrap()
                                .is_none()
                        );
                        let offer = writer.recovery_offer().unwrap();
                        let work = writer.recovery_snapshot(&offer).unwrap();
                        let Effect::Edited(_, assigned) = receipt.effect else {
                            panic!("committed insertion")
                        };
                        let [crate::Assigned::Measure(new)] = assigned.as_slice() else {
                            panic!("one new measure ID")
                        };
                        assert_eq!(work.revision(), Revision::new(1));
                        assert_eq!(work.timeline().measures().len(), 9);
                        assert_eq!(work.timeline().form().last(), Some(*new));
                        assert_eq!(work.timeline().measures()[8].id(), *new);
                        assert_eq!(
                            &work.timeline().measures()[..8],
                            saved.project.timeline().measures()
                        );
                        assert_eq!(
                            work.describe_note(fixture::g1()),
                            saved.project.describe_note(fixture::g1())
                        );
                    }
                    "repeat" => {
                        assert_eq!(writer.submit(&request).unwrap(), receipt);
                        assert!(matches!(receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
                        assert!(
                            writer
                                .submit_editor(request.to_core().unwrap())
                                .unwrap()
                                .is_none()
                        );
                        assert_eq!(writer.current(), Some(&saved.project));
                        let offer = writer.recovery_offer().unwrap();
                        let work = writer.recovery_snapshot(&offer).unwrap();
                        assert_eq!(work.revision(), Revision::new(1));
                        assert_eq!(work.score(), saved.project.score());
                        assert_eq!(
                            work.identity_watermark(),
                            saved.project.identity_watermark()
                        );
                        assert!(
                            work.timeline()
                                .form()
                                .eq([1, 2, 1, 3, 4, 5, 6, 7, 8].map(fixture::bar))
                        );
                        assert_eq!(
                            work.timeline().repeat_sections(),
                            Some(vec![first_two_endings()])
                        );
                        let confirmed = work.clone();
                        writer.accept_recovery(&offer).unwrap();
                        assert_eq!(writer.current(), Some(&confirmed));
                        assert_eq!(writer.history(), (0, 0));
                    }
                    "save" => {
                        let SaveStart::AlreadySaved(old) = writer.begin_save(&request).unwrap()
                        else {
                            panic!("Save retry")
                        };
                        assert_eq!(old, receipt);
                        assert_eq!(receipt.effect, Effect::Saved(clips[1]));
                        assert!(writer.recovery_offer().is_none());
                        assert_eq!(writer.current_version(), Some(clips[1]));
                        assert_eq!(
                            writer
                                .current()
                                .unwrap()
                                .describe_note(fixture::g1())
                                .unwrap()
                                .midi(),
                            Some(66)
                        );
                    }
                    "discard" => {
                        assert_eq!(writer.discard_and_close(&request).unwrap(), receipt);
                        assert_eq!(receipt.effect, Effect::Discarded);
                        assert!(writer.recovery_offer().is_none());
                        assert_eq!(writer.current_version(), Some(version));
                        assert_eq!(
                            writer
                                .current()
                                .unwrap()
                                .describe_note(fixture::g1())
                                .unwrap()
                                .midi(),
                            Some(64)
                        );
                        assert!(writer.lookup(&unsaved).unwrap().is_some());
                    }
                    _ => unreachable!(),
                }
            } else {
                let expected_generation = if edit { 4 } else { 6 };
                assert_eq!(writer.generation(), expected_generation);
                match endpoint {
                    "save" => assert!(matches!(
                        writer.begin_save(&request),
                        Err(Error::UnknownOutcome)
                    )),
                    "discard" => assert!(matches!(
                        writer.discard_and_close(&request),
                        Err(Error::UnknownOutcome)
                    )),
                    _ => assert!(matches!(
                        writer.submit(&request),
                        Err(Error::UnknownOutcome)
                    )),
                }
                assert_eq!(writer.recovery_offer().is_some(), !edit);
                if endpoint == "repeat" {
                    assert_eq!(writer.current(), Some(&saved.project));
                    assert!(writer.current().unwrap().timeline().is_linear());
                }
                if endpoint == "measure" {
                    assert!(matches!(
                        writer.submit_editor(request.to_core().unwrap()),
                        Err(Error::UnknownOutcome)
                    ));
                }
                if matches!(endpoint, "measure" | "articulation") {
                    assert_eq!(writer.current(), Some(&saved.project));
                }
            }
            assert_eq!(writer.history(), (0, 0));
        }
    }
}

#[test]
fn corrupt_pending_repeat_boundaries_refuse_open_without_reconciliation() {
    let path = TempProject::new().unwrap();
    let original = repeat_basis(&Fixture::shared(120).project);
    let mut writer = Writer::create(path.path(), original.clone(), &[]).unwrap();
    let saved = fixture::save(&mut writer, 1);
    let section = first_two_endings();
    let request = writer.request(
        fixture::op(2),
        Intent::Edit(vec![crate::Edit::SetRepeatSection {
            replace: None,
            section: Some(section),
        }]),
    );
    let receipt = writer.submit(&request).unwrap();
    let confirmed = writer.work.as_ref().unwrap().clone();
    let generation = writer.generation();
    drop(writer);

    let database = Connection::open(path.path().join(DATABASE)).unwrap();
    let set_work = |payload: &[u8]| {
        database
            .execute(
                "UPDATE project SET work=?1, work_digest=?2",
                rusqlite::params![payload, crate::codec::digest(payload)],
            )
            .unwrap();
        reseal_head(&database);
    };
    let wire = std::str::from_utf8(&confirmed.payload).unwrap();
    let last = fixture::hex(&fixture::bar(3).to_bytes());
    let first = fixture::hex(&fixture::bar(2).to_bytes());
    let damaged = wire.replace(
        &format!(r#""last":"{last}""#),
        &format!(r#""last":"{first}""#),
    );
    assert_ne!(damaged, wire);
    set_work(damaged.as_bytes());
    assert!(matches!(
        Writer::open(path.path()),
        Err(Error::Structure(
            librecompose_project_core::StructureError::InvalidRepeatSection
        ))
    ));
    let (observed, work, operations): (i64, Vec<u8>, i64) = database
        .query_row(
            "SELECT generation, work, (SELECT count(*) FROM operations) FROM project",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(observed.unsigned_abs(), generation);
    assert_eq!(work, damaged.as_bytes());
    assert_eq!(operations, 2);

    set_work(&confirmed.payload);
    drop(database);
    let mut writer = Writer::open(path.path()).unwrap();
    assert_eq!(writer.current(), Some(&original));
    assert_eq!(writer.current_version(), Some(saved));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(
        writer.recovery_snapshot(&offer).unwrap(),
        &confirmed.project
    );
    assert_eq!(writer.submit(&request).unwrap(), receipt);
}

#[test]
fn uncertain_write_requires_a_fresh_successful_barrier() {
    for point in [Point::BeforeCommit, Point::BeforeDirectorySync] {
        let project = TempProject::new().unwrap();
        let fixture = Fixture::shared(120);
        let mut writer = Writer::create(
            project.path(),
            fixture.project.clone(),
            &fixture.originals(),
        )
        .unwrap();
        fixture::save(&mut writer, 1);
        let request = writer.request(fixture::op(2), fixture::fret(2));
        fault::at(point, Fault::Fail);
        assert!(matches!(writer.submit(&request), Err(Error::Uncertain(_))));
        assert!(writer.is_fenced());
        assert_eq!(writer.current(), Some(&fixture.project));
        assert!(matches!(writer.lookup(&request), Err(Error::Fenced)));
        assert!(matches!(writer.submit(&request), Err(Error::Fenced)));
        drop(writer);

        fault::at(Point::BeforeCommit, Fault::Fail);
        let error = Writer::open(project.path())
            .err()
            .expect("failed reconciliation");
        assert!(matches!(error, Error::Uncertain(_)), "{error:?}");

        let mut writer = Writer::open(project.path()).unwrap();
        assert!(!writer.is_fenced());
        if point == Point::BeforeCommit {
            assert!(writer.lookup(&request).unwrap().is_none());
            assert!(matches!(
                writer.submit(&request),
                Err(Error::UnknownOutcome)
            ));
            assert_eq!(writer.current(), Some(&fixture.project));
        } else {
            let receipt = writer.submit(&request).unwrap();
            assert_eq!(receipt.revision, Revision::new(1));
            let offer = writer.recovery_offer().unwrap();
            let work = writer.recovery_snapshot(&offer).unwrap();
            assert_eq!(work.revision(), Revision::new(1));
            assert_eq!(work.describe_note(fixture::g1()).unwrap().midi(), Some(66));
            assert_eq!(writer.submit(&request).unwrap(), receipt);
        }
    }
}

#[test]
fn second_read_handle_holds_wal_until_released() {
    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    fixture::save(&mut writer, 1);
    let reader = Connection::open_with_flags(
        project.path().join(DATABASE),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let pinned: Vec<u8> = reader
        .query_row("SELECT work_digest FROM project", [], |row| row.get(0))
        .unwrap();
    for index in 0..64 {
        let request = writer.request(
            fixture::op(index + 100),
            fixture::fret(if index % 2 == 0 { 2 } else { 0 }),
        );
        writer.submit(&request).unwrap();
    }
    let still_pinned: Vec<u8> = reader
        .query_row("SELECT work_digest FROM project", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pinned, still_pinned);
    let (busy, pages, checkpointed) = writer.database().unwrap().checkpoint().unwrap();
    let wal = project.path().join(format!("{DATABASE}-wal"));
    let retained = std::fs::metadata(&wal).unwrap().len();
    assert_eq!(busy, 1);
    assert!(pages > checkpointed);
    assert!(retained > 0);
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    assert_eq!(writer.database().unwrap().checkpoint().unwrap(), (0, 0, 0));
    assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0);
    println!(
        "pinned read retained {retained} WAL bytes across 64 edits ({pages} pages, {checkpointed} checkpointed)"
    );
    writer.close_clean().unwrap();
    let reopened = Writer::open(project.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current().unwrap().revision(), Revision::new(64));
}

#[test]
fn competing_process_with_directory_alias_cannot_acquire_writer() {
    use std::os::unix::fs::symlink;
    let project = TempProject::new().unwrap();
    let alias_dir = TempProject::new().unwrap();
    let alias = alias_dir.path().join("project-alias");
    symlink(project.path(), &alias).unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "writer::tests::competing_writer_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_ALIAS", &alias)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("matching project writer refused"));
    fixture::save(&mut writer, 1);
    writer.close_clean().unwrap();
    assert_eq!(Writer::open(&alias).unwrap().scope(), writer.scope());
}

#[test]
#[ignore = "spawned by the directory alias test"]
fn competing_writer_child() {
    let path = std::env::var_os("TOOLOUD_ALIAS").unwrap();
    assert!(matches!(Writer::open(path), Err(Error::Busy)));
    println!("matching project writer refused");
}

#[test]
fn generation_drift_and_replaced_lock_and_database_fail_closed() {
    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    fixture::save(&mut writer, 1);
    let request = writer.request(fixture::op(2), fixture::fret(2));
    let lock = project.path().join(".project.lock");
    let held = project.path().join("held-lock");
    std::fs::rename(&lock, &held).unwrap();
    std::fs::write(&lock, []).unwrap();
    assert!(matches!(writer.submit(&request), Err(Error::Drift)));
    std::fs::remove_file(&lock).unwrap();
    std::fs::rename(&held, &lock).unwrap();

    let database = project.path().join(DATABASE);
    let held = project.path().join("held-db");
    std::fs::rename(&database, &held).unwrap();
    std::fs::write(&database, []).unwrap();
    assert!(matches!(writer.submit(&request), Err(Error::Drift)));
    std::fs::remove_file(&database).unwrap();
    std::fs::rename(&held, &database).unwrap();

    let outside = Connection::open(&database).unwrap();
    outside
        .execute("UPDATE project SET generation = generation + 1", [])
        .unwrap();
    reseal_head(&outside);
    assert!(matches!(writer.submit(&request), Err(Error::Drift)));
    assert_eq!(writer.current(), Some(&fixture.project));
    drop(writer);

    // Noncooperating SQLite writer, held through the checked reopen barrier.
    outside.execute_batch("BEGIN IMMEDIATE").unwrap();
    let error = Writer::open(project.path()).err().expect("busy barrier");
    assert!(matches!(error, Error::Uncertain(_)), "{error:?}");
    outside.execute_batch("ROLLBACK").unwrap();
    drop(outside);
    let writer = Writer::open(project.path()).unwrap();
    assert_eq!(writer.current(), Some(&fixture.project));
    assert!(writer.lookup(&request).unwrap().is_none());
    assert_eq!(writer.generation(), 4);
}

#[test]
fn restore_checks_the_source_snapshot_independently_of_the_current_head() {
    let directory = TempProject::new().unwrap();
    let music = repeat_basis(&Fixture::shared(120).project);
    let mut writer = Writer::create(directory.path(), music.clone(), &[]).unwrap();
    let source = fixture::save(&mut writer, 1);
    let head = fixture::save(&mut writer, 2);
    let generation = writer.generation();
    assert_eq!(writer.restore_source(head, source).unwrap().project, music);

    let outside = Connection::open(directory.path().join(DATABASE)).unwrap();
    outside
        .execute(
            "UPDATE versions SET payload=zeroblob(?1) WHERE generation=?2",
            rusqlite::params![8_388_609, source.generation],
        )
        .unwrap();
    assert!(matches!(
        writer.restore_source(head, source),
        Err(Error::Limit("saved snapshot bytes"))
    ));
    assert_eq!(writer.restore_source(head, head).unwrap().project, music);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current_version(), Some(head));
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn an_empty_database_with_sidecars_is_not_an_initialization_footprint() {
    use crate::directory::Directory;

    let project = TempProject::new().unwrap();
    let path = project.path();
    std::fs::write(path.join(".project.lock"), []).unwrap();
    std::fs::write(path.join(DATABASE), []).unwrap();
    let directory = Directory::acquire(path, false).unwrap();
    assert!(matches!(
        directory.check_database(None),
        Err(Error::IncompleteProject)
    ));
    for name in [
        "project.sqlite3-wal",
        "project.sqlite3-shm",
        "project.sqlite3-journal",
    ] {
        let sidecar = path.join(name);
        std::fs::write(&sidecar, b"preserve for checked open").unwrap();
        assert!(directory.check_database(None).is_ok(), "{name}");
        assert_eq!(
            std::fs::read(&sidecar).unwrap(),
            b"preserve for checked open"
        );
        std::fs::remove_file(sidecar).unwrap();
    }
}

#[test]
fn attached_writer_cannot_confirm_a_damaged_clean_head() {
    for statement in [
        "DELETE FROM project",
        "UPDATE project SET seal=zeroblob(32)",
    ] {
        let project = TempProject::new().unwrap();
        let music = repeat_basis(&Fixture::shared(120).project);
        let mut writer = Writer::create(project.path(), music.clone(), &[]).unwrap();
        let version = fixture::save(&mut writer, 1);
        let generation = writer.generation();

        let outside = Connection::open(project.path().join(DATABASE)).unwrap();
        outside.execute(statement, []).unwrap();
        assert!(matches!(
            writer.close_clean(),
            Err(Error::UnconfirmedState(_))
        ));
        assert_eq!(writer.current(), Some(&music));
        assert_eq!(writer.current_version(), Some(version));
        assert_eq!(writer.generation(), generation);
        assert!(matches!(Writer::open(project.path()), Err(Error::Busy)));
    }
}

#[test]
fn editor_replay_requires_the_original_record_even_if_a_replacement_decodes() {
    let directory = TempProject::new().unwrap();
    let music = repeat_basis(&Fixture::shared(120).project);
    let mut writer = Writer::create(directory.path(), music, &[]).unwrap();
    let durable = writer.request(fixture::op(1), fixture::fret(5));
    let (_, proof) = writer
        .submit_editor_with_replay(durable.to_core().unwrap())
        .unwrap()
        .unwrap();
    let latest = fixture::save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let history = writer.history();
    writer.confirm_editor_replay(proof).unwrap();

    let mut replacement = writer.lookup(&durable).unwrap().unwrap();
    let Effect::Edited(ref mut transaction, _) = replacement.effect else {
        panic!("live edit receipt");
    };
    transaction.id = librecompose_project_core::TransactionId::new(700).unwrap();
    let replacement_record = Recorded::new(durable.to_bytes().unwrap(), &replacement).unwrap();
    let outside = Connection::open(directory.path().join(DATABASE)).unwrap();
    outside
        .execute(
            "UPDATE operations SET result=?1, digest=?2 WHERE id=?3",
            rusqlite::params![
                replacement_record.result,
                replacement_record.checksum,
                durable.operation.to_bytes()
            ],
        )
        .unwrap();

    assert_eq!(writer.lookup(&durable).unwrap(), Some(replacement));
    assert!(matches!(
        writer.confirm_editor_replay(proof),
        Err(Error::UnconfirmedState(cause)) if matches!(*cause, Error::Invalid("editor receipt differs from the accepted result"))
    ));
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.current_version(), Some(latest));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), history);
}

#[test]
fn attached_receipt_confirmation_distinguishes_damage_from_an_unused_identity() {
    for deletion in [false, true] {
        let project = TempProject::new().unwrap();
        let music = repeat_basis(&Fixture::shared(120).project);
        let mut writer = Writer::create(project.path(), music.clone(), &[]).unwrap();
        let exact = writer.save_request(fixture::op(1)).unwrap();
        let SaveStart::Captured(ticket) = writer.begin_save(&exact).unwrap() else {
            panic!("new Save");
        };
        let saved = writer.finish_save(&ticket).unwrap();
        let Effect::Saved(version) = saved.effect else {
            panic!("saved receipt")
        };
        assert_eq!(writer.lookup(&exact).unwrap(), Some(saved));
        let unused = writer.request(fixture::op(2), Intent::Restore(version));
        assert_eq!(writer.lookup(&unused).unwrap(), None);

        let outside = Connection::open(project.path().join(DATABASE)).unwrap();
        outside.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        let statement = if deletion {
            "DELETE FROM operations WHERE id=?1"
        } else {
            "UPDATE operations SET digest=zeroblob(32) WHERE id=?1"
        };
        outside
            .execute(statement, [exact.operation.to_bytes()])
            .unwrap();
        let expected = if deletion {
            "missing latest operation receipt"
        } else {
            "receipt checksum"
        };
        assert!(matches!(
            writer.lookup(&exact),
            Err(Error::UnconfirmedState(cause)) if matches!(*cause, Error::Invalid(reason) if reason == expected)
        ));
        if deletion {
            assert!(matches!(
                writer.submit(&unused),
                Err(Error::UnconfirmedState(cause)) if matches!(*cause, Error::Invalid("missing latest operation receipt"))
            ));
        }
        let (generation, last): (i64, Vec<u8>) = outside
            .query_row(
                "SELECT generation, last_operation FROM project",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(generation as u64, writer.generation());
        assert_eq!(last, exact.operation.to_bytes());
        assert_eq!(writer.current(), Some(&music));
        assert_eq!(writer.current_version(), Some(version));
    }
}

#[test]
fn corrupt_head_pointers_are_refused_before_reconciliation() {
    let mutations = [
        "UPDATE project SET saved=(SELECT min(generation) FROM versions)",
        "UPDATE project SET saved=NULL",
        "UPDATE project SET last_operation=(SELECT id FROM operations ORDER BY generation LIMIT 1)",
        "UPDATE project SET last_operation=NULL",
        "UPDATE project SET saved=(SELECT min(generation) FROM versions);
            DELETE FROM versions WHERE generation > (SELECT saved FROM project)",
    ];
    for mutation in mutations {
        let project = TempProject::new().unwrap();
        let (_, _, _) = fixture::create_versions(project.path());
        let database = Connection::open(project.path().join(DATABASE)).unwrap();
        let generation = |db: &Connection| {
            db.query_row("SELECT generation FROM project", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        let before = generation(&database);
        database.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        database.execute_batch(mutation).unwrap();
        reseal_head(&database);
        let error = Writer::open(project.path())
            .err()
            .expect("damaged lineage head");
        assert!(
            matches!(error, Error::Invalid("latest operation or version pointer")),
            "{error:?}"
        );
        assert_eq!(generation(&database), before);
    }
}

#[test]
fn interrupted_never_saved_work_survives_acceptance_until_explicit_discard() {
    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let first = writer.request(fixture::op(1), fixture::fret(2));
    let committed = writer.submit(&first).unwrap();
    let originals = writer.sources().unwrap();
    drop(writer);
    let writer = Writer::open(project.path()).unwrap();
    assert!(writer.current().is_none());
    let old = writer.recovery_offer().unwrap();
    assert_eq!(
        writer.recovery_snapshot(&old).unwrap().revision(),
        Revision::new(1)
    );
    writer.cancel_close().unwrap();
    drop(writer);

    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "writer::tests::interrupted_writer_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_PROJECT_FIXTURE", project.path())
        .env("TOOLOUD_FAULT_ENDPOINT", "accept")
        .env("TOOLOUD_FAULT_PHASE", "after")
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(73),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );

    let mut writer = Writer::open(project.path()).unwrap();
    let current = writer.recovery_offer().unwrap();
    assert_ne!(old, current);
    assert_eq!(old.digest(), current.digest());
    assert!(writer.versions(None, 8).unwrap().is_empty());
    assert_eq!(writer.history(), (0, 0));
    let discard = writer.discard_request(fixture::op(2)).unwrap();
    assert!(matches!(
        writer.discard_recovery(&old, &discard),
        Err(Error::StaleToken)
    ));
    assert!(writer.lookup(&discard).unwrap().is_none());
    let discarded = writer.discard_recovery(&current, &discard).unwrap();
    assert_eq!(discarded.effect, Effect::Discarded);
    let mut writer = Writer::open(project.path()).unwrap();
    assert_eq!(writer.lookup(&discard).unwrap(), Some(discarded));
    assert_eq!(writer.lookup(&first).unwrap(), Some(committed));
    assert!(writer.current().is_none());
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.sources().unwrap(), originals);
    assert_eq!(
        std::fs::read(project.path().join(&originals[0].name)).unwrap(),
        fixture.originals()[0].bytes
    );
    assert!(matches!(
        writer.submit(&writer.request(fixture::op(7), fixture::fret(3))),
        Err(Error::NoDocument)
    ));
}

#[test]
fn damaged_snapshot_records_never_publish() {
    #[derive(Clone, Copy)]
    enum Damage {
        Checksum,
        Json,
        Format,
        Link,
        Limit,
        NilIdentity,
    }
    for damage in [
        Damage::Checksum,
        Damage::Json,
        Damage::Format,
        Damage::Link,
        Damage::Limit,
        Damage::NilIdentity,
    ] {
        let project = TempProject::new().unwrap();
        let (_, _, _) = fixture::create_versions(project.path());
        let database = Connection::open(project.path().join(DATABASE)).unwrap();
        let generation = |db: &Connection| {
            db.query_row("SELECT generation FROM project", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        let before = generation(&database);
        match damage {
            Damage::Checksum => {
                database
                    .execute("UPDATE project SET work_digest=zeroblob(32)", [])
                    .unwrap();
            }
            Damage::Limit => {
                database
                    .execute("UPDATE project SET work=zeroblob(8388609)", [])
                    .unwrap();
            }
            damage => {
                let payload: Vec<u8> = database
                    .query_row("SELECT work FROM project", [], |row| row.get(0))
                    .unwrap();
                let mut snapshot: serde_json::Value = serde_json::from_slice(&payload).unwrap();
                let payload = match damage {
                    Damage::Json => b"{".to_vec(),
                    Damage::Format => {
                        snapshot["version"] = serde_json::json!(9);
                        serde_json::to_vec(&snapshot).unwrap()
                    }
                    Damage::Link => {
                        snapshot["tracks"][0]["clips"][1]["link"][1] = serde_json::json!(7);
                        serde_json::to_vec(&snapshot).unwrap()
                    }
                    Damage::NilIdentity => {
                        snapshot["id"] = serde_json::json!("00000000000000000000000000000000");
                        serde_json::to_vec(&snapshot).unwrap()
                    }
                    _ => unreachable!(),
                };
                database
                    .execute(
                        "UPDATE project SET work=?1, work_digest=?2",
                        rusqlite::params![payload, crate::codec::digest(&payload)],
                    )
                    .unwrap();
            }
        }
        reseal_head(&database);
        let error = Writer::open(project.path()).err().expect("bad record");
        let matches = match damage {
            Damage::Checksum => matches!(error, Error::Invalid("snapshot checksum")),
            Damage::Json => matches!(error, Error::Json(_)),
            Damage::Format => matches!(error, Error::Format),
            Damage::Link => matches!(error, Error::Structure(_)),
            Damage::Limit => matches!(error, Error::Limit("working snapshot bytes")),
            Damage::NilIdentity => matches!(
                error,
                Error::Value(librecompose_project_core::ValueError::NilIdentity)
            ),
        };
        assert!(matches, "{error:?}");
        assert_eq!(generation(&database), before);
    }
}

#[test]
fn missing_and_changed_originals_and_sidecar_links_fail_without_repair() {
    use std::{fs, os::unix::fs::symlink};
    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    fixture::save(&mut writer, 1);
    writer.close_clean().unwrap();

    let original = project.path().join("media-take.wav");
    let held = project.path().join("held-take");
    fs::rename(&original, &held).unwrap();
    assert!(
        matches!(Writer::open(project.path()), Err(Error::MissingOriginal(name)) if name == "media-take.wav")
    );
    fs::write(&original, vec![7; fixture.originals()[0].bytes.len()]).unwrap();
    assert!(
        matches!(Writer::open(project.path()), Err(Error::ChangedOriginal(name)) if name == "media-take.wav")
    );
    assert_eq!(fs::read(&held).unwrap(), fixture.originals()[0].bytes);
    assert_eq!(fs::read(&original).unwrap()[0], 7);
    fs::remove_file(&original).unwrap();
    symlink(&held, &original).unwrap();
    assert!(matches!(
        Writer::open(project.path()),
        Err(Error::Invalid(_))
    ));
    assert!(fs::symlink_metadata(&original).unwrap().is_symlink());
    fs::remove_file(&original).unwrap();
    fs::rename(&held, &original).unwrap();

    let outside = TempProject::new().unwrap();
    let outside_file = outside.path().join("original");
    fs::write(&outside_file, b"immutable original").unwrap();
    let wal = project.path().join(format!("{DATABASE}-wal"));
    symlink(&outside_file, &wal).unwrap();
    assert!(matches!(
        Writer::open(project.path()),
        Err(Error::Invalid(_))
    ));
    assert_eq!(fs::read(&outside_file).unwrap(), b"immutable original");
    assert!(fs::symlink_metadata(&wal).unwrap().is_symlink());
    fs::remove_file(&wal).unwrap();
    let writer = Writer::open(project.path()).unwrap();
    assert_eq!(writer.current(), Some(&fixture.project));
}

#[test]
fn unsupported_semantics_and_unsafe_catalog_names_refuse_create() {
    use librecompose_project_core::{
        LocalOffset, MeasureId, MeasurePosition, Project, WrittenTempo,
    };
    let temp = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let at = MeasurePosition::new(
        MeasureId::from_bytes(fixture::bar(1).to_bytes()).unwrap(),
        LocalOffset::ZERO,
    );
    let timeline = fixture
        .project
        .timeline()
        .clone()
        .with_written_tempos([WrittenTempo::new(
            at,
            fixture.project.timeline().tempo().changes()[0].mark(),
        )])
        .unwrap();
    let authored = Project::with_media(
        fixture.project.id(),
        timeline,
        fixture.project.score().cloned(),
        fixture.project.media().clone(),
    )
    .unwrap();
    assert!(matches!(
        Writer::create(temp.path(), authored, &fixture.originals()),
        Err(Error::Unsupported(_))
    ));
    for name in [
        "/media-take.wav",
        "../media-take.wav",
        "media-a/../take.wav",
    ] {
        let mut originals = fixture.originals();
        originals[0].name = name;
        assert!(matches!(
            Writer::create(temp.path(), fixture.project.clone(), &originals),
            Err(Error::Invalid(_))
        ));
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    let marker = temp.path().join("unrecognized");
    std::fs::write(&marker, b"preserve").unwrap();
    assert!(matches!(
        Writer::create(temp.path(), fixture.project.clone(), &fixture.originals()),
        Err(Error::Invalid(_))
    ));
    assert_eq!(std::fs::read(&marker).unwrap(), b"preserve");
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn a_failed_save_never_confirms_close() {
    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        project.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let previous = fixture::save(&mut writer, 1);
    writer
        .submit(&writer.request(fixture::op(2), fixture::fret(2)))
        .unwrap();
    let close = writer.save_request(fixture::op(3)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&close).unwrap() else {
        panic!("save ticket")
    };
    fault::at(Point::BeforeCommit, Fault::Fail);
    assert!(matches!(
        writer.finish_save_and_close(&ticket),
        Err(Error::Uncertain(_))
    ));
    assert!(matches!(Writer::open(project.path()), Err(Error::Busy)));
    assert_eq!(writer.current_version(), Some(previous));
    assert_eq!(
        writer
            .current()
            .unwrap()
            .describe_note(fixture::g1())
            .unwrap()
            .midi(),
        Some(66)
    );
    drop(writer);
    let writer = Writer::open(project.path()).unwrap();
    assert_eq!(writer.current_version(), Some(previous));
    assert!(writer.lookup(&close).unwrap().is_none());
    assert!(writer.recovery_offer().is_some());
}

#[test]
fn uncertain_publication_at_the_undo_boundary_keeps_the_confirmed_predecessor() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let version = fixture::save(&mut writer, 1);
    for sequence in 0..64 {
        let request = writer.request(
            fixture::op(2 + sequence),
            fixture::fret(2 + (sequence % 2) as u8),
        );
        writer.submit(&request).unwrap();
    }
    assert_eq!(writer.history(), (64, 0));
    assert!(!writer.undo_history_truncated());
    let predecessor = writer.current().unwrap().clone();
    let generation = writer.generation();
    let pending = writer.request(fixture::op(66), fixture::fret(2));
    fault::at(Point::BeforeCommit, Fault::Fail);
    assert!(matches!(writer.submit(&pending), Err(Error::Uncertain(_))));
    assert!(writer.is_fenced());
    assert_eq!(writer.current(), Some(&predecessor));
    assert_eq!(writer.current_version(), Some(version));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(!writer.undo_history_truncated());
    assert!(matches!(writer.lookup(&pending), Err(Error::Fenced)));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.lookup(&pending).unwrap().is_none());
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &predecessor);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current_version(), Some(version));
    assert_eq!(writer.history(), (0, 0));
    assert!(!writer.undo_history_truncated());
}

fn scratch_with_edit() -> CommandService {
    let fixture = Fixture::shared(120);
    let project = Project::new(
        fixture.project.id(),
        fixture.project.timeline().clone(),
        fixture.project.score().cloned(),
    )
    .unwrap();
    let mut service = CommandService::open(project, SessionId::new(47).unwrap());
    let Intent::Edit(edits) = fixture::fret(2) else {
        unreachable!();
    };
    service
        .submit(CoreRequest {
            project: service.snapshot().id(),
            session: service.session(),
            operation: fixture::op(1),
            expected: service.revision(),
            action: librecompose_project_core::Action::Edit {
                commands: edits.into_iter().map(Into::into).collect(),
                playability: librecompose_project_core::Playability::Report,
            },
        })
        .unwrap();
    service
}

#[test]
fn uncertain_initialization_leaves_editor_with_caller() {
    let directory = TempProject::new().unwrap();
    let mut editor = Some(scratch_with_edit());
    let before = editor.as_ref().unwrap().snapshot().clone();
    fault::at(Point::BeforeDirectorySync, Fault::Fail);
    assert!(matches!(
        Writer::adopt(directory.path(), &mut editor),
        Err(Error::Uncertain(_))
    ));
    let editor = editor.as_ref().unwrap();
    assert_eq!(editor.session(), SessionId::new(47).unwrap());
    assert_eq!(editor.revision(), before.revision());
    assert_eq!(editor.snapshot(), &before);
    assert_eq!(editor.undo_stack().len(), 1);
    let writer = Writer::open(directory.path()).unwrap();
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &before);
    assert!(writer.current_version().is_none());
}

#[test]
fn uncertain_first_save_retains_the_adopted_confirmed_work() {
    for (point, persisted) in [
        (Point::BeforeCommit, false),
        (Point::BeforeDirectorySync, true),
    ] {
        let directory = TempProject::new().unwrap();
        let mut editor = Some(scratch_with_edit());
        let mut writer = Writer::adopt(directory.path(), &mut editor).unwrap();
        assert!(editor.is_none());
        assert_eq!(writer.history(), (1, 0));
        let confirmed = writer.current().unwrap().clone();
        let first = writer.save_request(fixture::op(2)).unwrap();
        let SaveStart::Captured(ticket) = writer.begin_save(&first).unwrap() else {
            panic!("first Save ticket");
        };
        fault::at(point, Fault::Fail);
        assert!(matches!(
            writer.finish_save_and_close(&ticket),
            Err(Error::Uncertain(_))
        ));
        assert!(writer.is_fenced());
        assert!(writer.current_version().is_none());
        assert_eq!(writer.current(), Some(&confirmed));
        assert_eq!(writer.current().unwrap().revision(), confirmed.revision());
        assert!(matches!(writer.lookup(&first), Err(Error::Fenced)));
        drop(writer);

        let writer = Writer::open(directory.path()).unwrap();
        assert!(!writer.is_fenced());
        assert_eq!(writer.lookup(&first).unwrap().is_some(), persisted);
        assert_eq!(writer.current_version().is_some(), persisted);
        if persisted {
            assert_eq!(writer.current(), Some(&confirmed));
        } else {
            let offer = writer.recovery_offer().unwrap();
            assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &confirmed);
        }
        assert_eq!(writer.history(), (0, 0));
    }
}

#[test]
fn an_elapsed_anchor_outside_the_wire_range_does_not_initialize_storage() {
    use librecompose_project_core::{Anchor, Clip, ElapsedTime, Media, Project, Rational, Track};

    let project = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let elapsed = ElapsedTime::from_seconds(Rational::new(i64::MAX, 1).unwrap());
    let beyond = elapsed.checked_add(&elapsed).unwrap();
    assert!(beyond.exact_seconds().is_none());
    let track = &fixture.project.media().tracks()[0];
    let take = &track.clips()[0];
    let take = Clip::new(
        take.id(),
        take.source(),
        take.range(),
        Anchor::Elapsed(beyond),
    );
    let track = Track::new(track.id(), [take, track.clips()[1].clone()]).unwrap();
    let media = Media::new(fixture.project.media().sources().iter().copied(), [track]).unwrap();
    let source = Project::with_media(
        fixture.project.id(),
        fixture.project.timeline().clone(),
        fixture.project.score().cloned(),
        media,
    )
    .unwrap();
    assert!(matches!(
        Writer::create(project.path(), source, &fixture.originals()),
        Err(Error::Unsupported(
            "elapsed anchor exceeds exact rational range"
        ))
    ));
    assert_eq!(std::fs::read_dir(project.path()).unwrap().count(), 0);
}

#[test]
fn a_mixed_work_head_cannot_rewind_past_a_later_durable_edit() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let save = writer.save_request(fixture::op(1)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save).unwrap() else {
        panic!("ticket")
    };
    let request = writer.request(
        fixture::op(2),
        Intent::Edit(vec![crate::Edit::InsertRest {
            voice: fixture::voice(),
            at: fixture::at(1, 3),
            value: fixture::quarter(),
        }]),
    );
    writer.submit(&request).unwrap();
    let version = writer.finish_save(&ticket).unwrap();
    assert_eq!(version.revision, Revision::INITIAL);
    let generation = writer.generation();
    drop(writer);

    let database = Connection::open(directory.path().join(DATABASE)).unwrap();
    database
        .execute(
            "UPDATE project SET work=(SELECT payload FROM versions WHERE generation=project.saved),
            work_digest=(SELECT digest FROM versions WHERE generation=project.saved),
            revision=?1, watermark=?2",
            rusqlite::params![
                Revision::INITIAL.get().to_be_bytes(),
                fixture.project.identity_watermark()
            ],
        )
        .unwrap();
    let error = Writer::open(directory.path())
        .err()
        .expect("mixed generation");
    assert!(
        matches!(error, Error::Invalid("project head checksum")),
        "{error:?}"
    );
    let observed: i64 = database
        .query_row("SELECT generation FROM project", [], |row| row.get(0))
        .unwrap();
    assert_eq!(observed.unsigned_abs(), generation);
}

#[test]
fn work_can_be_absent_only_after_a_durable_discard() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    writer
        .submit(&writer.request(fixture::op(1), fixture::fret(2)))
        .unwrap();
    let generation = writer.generation();
    drop(writer);

    let database = Connection::open(directory.path().join(DATABASE)).unwrap();
    database
        .execute("UPDATE project SET work=NULL, work_digest=NULL", [])
        .unwrap();
    reseal_head(&database);
    let error = Writer::open(directory.path()).err().expect("absent work");
    assert!(
        matches!(
            error,
            Error::Invalid("missing work without confirmed Discard")
        ),
        "{error:?}"
    );
    let observed: i64 = database
        .query_row("SELECT generation FROM project", [], |row| row.get(0))
        .unwrap();
    assert_eq!(observed.unsigned_abs(), generation);
}

#[test]
fn an_older_save_receipt_requires_its_retained_version() {
    let directory = TempProject::new().unwrap();
    fixture::create_versions(directory.path());
    let database = Connection::open(directory.path().join(DATABASE)).unwrap();
    database.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    let generation: i64 = database
        .query_row("SELECT generation FROM project", [], |row| row.get(0))
        .unwrap();
    database
        .execute(
            "DELETE FROM versions WHERE generation=(SELECT min(generation) FROM versions)",
            [],
        )
        .unwrap();
    let error = Writer::open(directory.path())
        .err()
        .expect("dangling older Save");
    assert!(
        matches!(error, Error::Invalid("dangling project record reference")),
        "{error:?}"
    );
    let observed: i64 = database
        .query_row("SELECT generation FROM project", [], |row| row.get(0))
        .unwrap();
    assert_eq!(observed, generation);
}

#[test]
fn an_overlimit_edit_preserves_history_and_the_save_ticket_and_retires_its_id() {
    use crate::{Assigned, Edit, codec::MAX_SNAPSHOT};
    use librecompose_project_core::{
        Action, Command, Event, EventId, InstrumentAssignment, LocalOffset, Measure, MeasureId,
        MeasurePosition, OrdinaryLength, Part, PartId, Playability, ProjectId, Rational, Score,
        SongMetadata, Staff, StaffId, Timeline, Voice, VoiceNumber,
    };

    let measure = MeasureId::new(1).unwrap();
    let at = |quarter| {
        MeasurePosition::new(
            measure,
            LocalOffset::new(Rational::new(quarter, 1).unwrap()).unwrap(),
        )
    };
    let staff = StaffId::new(2).unwrap();
    let number = VoiceNumber::new(1).unwrap();
    let voice_slot = VoiceSlot::new(staff, number);
    let timeline = Timeline::new([Measure::new(
        measure,
        OrdinaryLength::new(Rational::new(70_000, 1).unwrap()).unwrap(),
    )])
    .unwrap();
    let make = |count: i64| {
        let events = (0..count).map(|quarter| {
            Event::rest(
                EventId::new(u128::try_from(quarter).unwrap() + 100).unwrap(),
                at(quarter),
                fixture::quarter(),
            )
            .unwrap()
        });
        let voice = Voice::new(number, events).unwrap();
        let staff = Staff::new(staff, [voice]).unwrap();
        let part = Part::new(
            PartId::new(3).unwrap(),
            InstrumentAssignment::piano(),
            [staff],
        )
        .unwrap();
        Project::new(
            ProjectId::new(1).unwrap(),
            timeline.clone(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
        .with_song_metadata(SongMetadata::new("A", "", "").unwrap())
    };
    // These records all have equally wide textual onsets and fixed-width IDs.
    let first = Snapshot::new(make(10_000)).unwrap().payload.len();
    let second = Snapshot::new(make(10_001)).unwrap().payload.len();
    let room = (MAX_SNAPSHOT - first) / (second - first);
    let fits = 10_000 + i64::try_from(room).unwrap();
    assert!(fits < 65_000);
    let path = TempProject::new().unwrap();
    // Distinct same-length titles exercise retention while sharing the oversized score branches.
    let mut scratch = CommandService::open(make(fits - 1), SessionId::new(47).unwrap());
    for step in 0..63 {
        let title = if step % 2 == 0 { "B" } else { "A" };
        let request = CoreRequest {
            project: scratch.snapshot().id(),
            session: scratch.session(),
            operation: fixture::op(1000 + step),
            expected: scratch.revision(),
            action: Action::Edit {
                commands: vec![Command::SetSongMetadata {
                    metadata: SongMetadata::new(title, "", "").unwrap(),
                }],
                playability: Playability::Report,
            },
        };
        assert!(scratch.submit(request).unwrap().transaction().is_some());
    }
    assert_eq!(scratch.undo_stack().len(), 63);
    let mut writer = Writer::adopt(path.path(), &mut Some(scratch)).unwrap();
    let rest = |position| {
        Intent::Edit(vec![Edit::InsertRest {
            voice: voice_slot,
            at: at(position),
            value: fixture::quarter(),
        }])
    };
    let first = writer
        .submit(&writer.request(fixture::op(1), rest(fits + 1)))
        .unwrap();
    let Effect::Edited(_, assigned) = first.effect else {
        panic!("first insert")
    };
    let [Assigned::Rest(first_id)] = assigned.as_slice() else {
        panic!("first rest ID")
    };
    assert_eq!(writer.history(), (64, 0));
    assert!(!writer.undo_history_truncated());
    let capture = writer.save_request(fixture::op(2)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&capture).unwrap() else {
        panic!("save capture")
    };
    let before = writer.current().unwrap().clone();
    let over = writer.request(fixture::op(3), rest(fits + 2));
    assert!(matches!(
        writer.submit(&over),
        Err(Error::Limit("record bytes"))
    ));
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.history(), (64, 0));
    assert!(!writer.undo_history_truncated());
    assert_eq!(writer.current().unwrap().revision(), Revision::new(64));
    let retired = writer.current().unwrap().identity_watermark();
    assert_eq!(
        u128::from_be_bytes(retired),
        u128::from_be_bytes(first_id.to_bytes()) + 1
    );
    assert!(writer.lookup(&over).unwrap().is_none());
    let corrected = writer.request(over.operation, Intent::Edit(vec![]));
    assert_eq!(writer.submit(&corrected).unwrap().effect, Effect::Unchanged);
    assert!(matches!(
        writer.finish_save(&ticket).unwrap().effect,
        Effect::Saved(_)
    ));
    writer.close_clean().unwrap();
    let writer = Writer::open(path.path()).unwrap();
    assert_eq!(writer.current().unwrap().identity_watermark(), retired);
    assert!(writer.recovery_offer().is_none());
}

#[test]
fn unknown_fretted_mark_in_work_or_journal_refuses_open_without_reconciliation() {
    let path = TempProject::new().unwrap();
    let original = Fixture::shared(120).project;
    let original = Project::new(
        original.id(),
        original.timeline().clone(),
        original.score().cloned(),
    )
    .unwrap();
    let mut writer = Writer::create(path.path(), original.clone(), &[]).unwrap();
    let saved = fixture::save(&mut writer, 1);
    let request = writer.request(
        fixture::op(2),
        Intent::Edit(vec![crate::Edit::SetArticulation {
            note: fixture::g1(),
            articulation: FrettedArticulation::Ghost,
            enabled: true,
        }]),
    );
    let receipt = writer.submit(&request).unwrap();
    let work = writer.work.as_ref().unwrap().clone();
    let genuine = Recorded::new(request.to_bytes().unwrap(), &receipt).unwrap();
    let generation = writer.generation();
    drop(writer);

    let database = Connection::open(path.path().join(DATABASE)).unwrap();
    let stored_rows = || {
        database
            .query_row(
                "SELECT version.payload, version.digest, head.generation,
                        head.work, head.work_digest, entry.envelope, entry.result, entry.digest
                 FROM project head
                 JOIN versions version ON version.generation = head.saved
                 JOIN operations entry ON entry.id = head.last_operation",
                [],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                        row.get::<_, Vec<u8>>(4)?,
                        row.get::<_, Vec<u8>>(5)?,
                        row.get::<_, Vec<u8>>(6)?,
                        row.get::<_, Vec<u8>>(7)?,
                    ))
                },
            )
            .unwrap()
    };
    let known_good = stored_rows();
    let set_work = |payload: &[u8]| {
        database
            .execute(
                "UPDATE project SET work=?1, work_digest=?2",
                rusqlite::params![payload, crate::codec::digest(payload)],
            )
            .unwrap();
        reseal_head(&database);
    };
    let set_journal = |record: &Recorded| {
        database
            .execute(
                "UPDATE operations SET envelope=?1, digest=?2 WHERE id=?3",
                rusqlite::params![
                    record.envelope,
                    record.checksum,
                    request.operation.to_bytes()
                ],
            )
            .unwrap();
    };
    let unknown = |wire: &[u8]| {
        let wire = std::str::from_utf8(wire).unwrap();
        let altered = wire.replace(r#""ghost""#, r#""unknown_articulation""#);
        assert_ne!(altered, wire);
        altered.into_bytes()
    };

    set_work(&unknown(&work.payload));
    let before_refusal = stored_rows();
    assert!(matches!(Writer::open(path.path()), Err(Error::Json(_))));
    assert_eq!(stored_rows(), before_refusal);
    set_work(&work.payload);
    assert_eq!(stored_rows(), known_good);

    let malformed = Recorded::new(unknown(&genuine.envelope), &receipt).unwrap();
    set_journal(&malformed);
    let before_refusal = stored_rows();
    assert!(matches!(Writer::open(path.path()), Err(Error::Json(_))));
    assert_eq!(stored_rows(), before_refusal);
    set_journal(&genuine);
    assert_eq!(stored_rows(), known_good);

    let mut reopened = Writer::open(path.path()).unwrap();
    assert_eq!(reopened.generation(), generation + 1);
    assert_eq!(reopened.current_version(), Some(saved));
    assert_eq!(reopened.current(), Some(&original));
    let offer = reopened.recovery_offer().unwrap();
    assert_eq!(reopened.recovery_snapshot(&offer).unwrap(), &work.project);
    assert_eq!(reopened.submit(&request).unwrap(), receipt);
}
