#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, op, save, voice};
use librecompose_project_core::{
    Action, Command, CommandError, CommandResult, Dynamic, Outcome, Playability, Rejection,
    Request as EditorRequest, StaffId, VoiceSlot,
};
use librecompose_project_io::{Edit, Effect, Error, Intent, Request, Writer};

fn editor_edit(writer: &Writer, operation: u128, command: Command) -> EditorRequest {
    let project = writer.current().unwrap();
    EditorRequest {
        project: project.id(),
        session: writer.session(),
        operation: op(operation),
        expected: project.revision(),
        action: Action::Edit {
            commands: vec![command],
            playability: Playability::Report,
        },
    }
}

#[test]
fn editor_removes_a_written_dynamic_from_a_saved_project() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let staff = voice().staff();
    let position = at(1, 2);
    let set = writer.request(
        op(1),
        Intent::Edit(vec![
            Edit::SetDynamic {
                staff,
                position: at(1, 0),
                voice: None,
                dynamic: Dynamic::P,
            },
            Edit::SetDynamic {
                staff,
                position,
                voice: None,
                dynamic: Dynamic::F,
            },
        ]),
    );
    writer.submit(&set).unwrap();
    let marked = save(&mut writer, 2);
    let watermark = writer.current().unwrap().identity_watermark();
    assert_eq!(
        writer.current().unwrap().dynamic_at(voice(), position),
        Some(Dynamic::F)
    );

    let remove = editor_edit(
        &writer,
        3,
        Command::RemoveDynamic {
            staff,
            position,
            voice: None,
        },
    );
    let durable = writer.request(
        op(3),
        Intent::Edit(vec![Edit::RemoveDynamic {
            staff,
            position,
            voice: None,
        }]),
    );
    let core_receipt = writer.submit_editor(remove.clone()).unwrap().unwrap();
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = core_receipt.outcome
    else {
        panic!("removal changes the score");
    };
    assert_eq!(
        results,
        [CommandResult::DynamicRemoved {
            staff,
            position,
            voice: None,
        }]
    );
    let receipt = writer.lookup(&durable).unwrap().unwrap();
    assert!(matches!(&receipt.effect, Effect::Edited(edit, ids)
        if edit.id == transaction && ids.is_empty()));
    assert_eq!(
        writer.current().unwrap().dynamic_at(voice(), position),
        Some(Dynamic::P)
    );

    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert_eq!(
        writer.current().unwrap().dynamic_at(voice(), position),
        Some(Dynamic::F)
    );
    assert!(writer.submit_editor(remove).unwrap().is_none());
    let exact = Request::from_bytes(&durable.to_bytes().unwrap()).unwrap();
    let conflict = Request {
        intent: Intent::Edit(vec![Edit::RemoveDynamic {
            staff,
            position,
            voice: Some(voice().voice()),
        }]),
        ..exact.clone()
    };
    let generation = writer.generation();
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));
    writer.submit(&writer.request(op(5), Intent::Redo)).unwrap();
    let cleared = save(&mut writer, 6);
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current_version(), Some(cleared));
    assert_eq!(reopened.history(), (0, 0));
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current().unwrap().identity_watermark(), watermark);
    assert_eq!(
        reopened.current().unwrap().dynamic_at(voice(), position),
        Some(Dynamic::P)
    );
    assert_eq!(
        reopened
            .version(marked)
            .unwrap()
            .project
            .dynamic_at(voice(), position),
        Some(Dynamic::F)
    );
    let diff = reopened.diff(marked, cleared).unwrap();
    assert!(diff.score_changed);
    assert!(diff.notes.is_empty());
    assert!(diff.events.is_empty());
    assert!(!diff.timeline_changed);
    assert!(!diff.media_changed);
    assert!(!diff.song_metadata_changed);
    assert_eq!(reopened.submit(&exact).unwrap(), receipt);
    assert!(matches!(
        reopened.submit(&conflict),
        Err(Error::OperationConflict)
    ));
}

#[test]
fn scoped_removals_at_a_rest_survive_working_recovery() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let parts = fixture.project.score().unwrap().parts();
    let guitar = voice();
    let piano = VoiceSlot::new(parts[1].staves()[0].id(), guitar.voice());
    let position = at(1, 1);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let marks = [
        (guitar.staff(), at(1, 0), None, Dynamic::P),
        (guitar.staff(), position, None, Dynamic::F),
        (guitar.staff(), position, Some(guitar.voice()), Dynamic::Ff),
        (piano.staff(), position, None, Dynamic::Mp),
    ];
    let set = writer.request(
        op(1),
        Intent::Edit(
            marks
                .into_iter()
                .map(|(staff, position, voice, dynamic)| Edit::SetDynamic {
                    staff,
                    position,
                    voice,
                    dynamic,
                })
                .collect(),
        ),
    );
    writer.submit(&set).unwrap();
    let saved = save(&mut writer, 2);

    let staff_mark = Edit::RemoveDynamic {
        staff: guitar.staff(),
        position,
        voice: None,
    };
    let staff_removal = writer.request(op(3), Intent::Edit(vec![staff_mark.clone()]));
    writer.submit(&staff_removal).unwrap();
    let voice_mark = Edit::RemoveDynamic {
        staff: guitar.staff(),
        position,
        voice: Some(guitar.voice()),
    };
    let before_rejection = writer.current().unwrap().clone();
    assert_eq!(
        before_rejection.dynamic_at(guitar, position),
        Some(Dynamic::Ff)
    );
    assert_eq!(
        before_rejection.dynamic_at(piano, position),
        Some(Dynamic::Mp)
    );

    let generation = writer.generation();
    let absent = writer.request(op(4), Intent::Edit(vec![staff_mark.clone()]));
    let invalid_batch = writer.request(op(4), Intent::Edit(vec![voice_mark.clone(), staff_mark]));
    for (request, index) in [(&absent, 0), (&invalid_batch, 1)] {
        assert!(matches!(writer.submit(request), Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { command, reason: Rejection::MissingMarking }
                if command == index)));
        assert!(writer.lookup(request).unwrap().is_none());
    }
    assert_eq!(writer.current(), Some(&before_rejection));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (2, 0));

    let removal = writer.request(op(4), Intent::Edit(vec![voice_mark]));
    let exact = Request::from_bytes(&removal.to_bytes().unwrap()).unwrap();
    let receipt = writer.submit(&exact).unwrap();
    assert!(matches!(&receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let unsaved = writer.current().unwrap().clone();
    assert_eq!(unsaved.dynamic_at(guitar, position), Some(Dynamic::P));
    assert_eq!(unsaved.dynamic_at(piano, position), Some(Dynamic::Mp));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(
        writer.current().unwrap().dynamic_at(guitar, position),
        Some(Dynamic::Ff)
    );
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &unsaved);
    assert_eq!(writer.submit(&exact).unwrap(), receipt);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current(), Some(&unsaved));
}

#[test]
fn dynamic_operation_records_require_canonical_fields() {
    let prefix = concat!(
        r#"{"project":"00000000000000000000000000000001""#,
        r#","lineage":"00000000000000000000000000000002""#,
        r#","session":"00000000000000000000000000000003""#,
        r#","operation":"00000000000000000000000000000004""#,
        r#","expected":5,"endpoint":{"edit":[{"#,
    );
    let staff = "00000000000000000000000000000006";
    let measure = fixture::hex(&bar(1).to_bytes());
    let position = format!(r#"["{measure}",[1,1]]"#);
    let suffix = "}]}}";
    let envelope = |record: String| format!("{prefix}{record}{suffix}");
    let staff_id = StaffId::new(6).unwrap();
    for (record, expected) in [
        (
            format!(r#""set_dynamic":["{staff}",{position},null,"p"]"#),
            Edit::SetDynamic {
                staff: staff_id,
                position: at(1, 1),
                voice: None,
                dynamic: Dynamic::P,
            },
        ),
        (
            format!(r#""remove_dynamic":["{staff}",{position},null]"#),
            Edit::RemoveDynamic {
                staff: staff_id,
                position: at(1, 1),
                voice: None,
            },
        ),
        (
            format!(r#""remove_dynamic":["{staff}",{position},1]"#),
            Edit::RemoveDynamic {
                staff: staff_id,
                position: at(1, 1),
                voice: Some(voice().voice()),
            },
        ),
    ] {
        let bytes = envelope(record);
        let request = Request::from_bytes(bytes.as_bytes()).unwrap();
        assert_eq!(request.intent, Intent::Edit(vec![expected]));
        assert_eq!(request.to_bytes().unwrap(), bytes.as_bytes());
    }

    for record in [
        format!(r#""remove_dynamic":["{staff}",{position}]"#),
        format!(r#""remove_dynamic":["{staff}",{position},null,"p"]"#),
        format!(r#""remove_dynamic":["{staff}",{position},0]"#),
        format!(r#""remove_dynamic":["{staff}",["{measure}",[-1,1]],null]"#),
        format!(r#""unknown_dynamic":["{staff}",{position},null]"#),
    ] {
        assert!(Request::from_bytes(envelope(record).as_bytes()).is_err());
    }
    let unreduced = envelope(format!(
        r#""remove_dynamic":["{staff}",["{measure}",[2,2]],null]"#
    ));
    assert!(matches!(
        Request::from_bytes(unreduced.as_bytes()),
        Err(Error::Invalid("noncanonical operation envelope"))
    ));
}
