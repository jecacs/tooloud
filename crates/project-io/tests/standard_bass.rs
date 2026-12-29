#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{TempProject, at, bar, op, quarter, save, voice};
use librecompose_project_core::*;
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request as Durable, Writer};

fn bass() -> FrettedInstrument {
    FrettedInstrument::standard_bass(Capo::NONE).unwrap()
}

fn guitar() -> Project {
    let low_e = Note::fretted(
        fixture::g1(),
        SpelledPitch::new(Step::E, Alteration::Natural, 2).unwrap(),
        Fingering::new(StringNumber::new(6).unwrap(), Fret::new(0)),
    );
    let event = Event::new(fixture::g1_event(), at(1, 0), quarter(), low_e).unwrap();
    let staff = Staff::new(
        voice().staff(),
        [Voice::new(voice().voice(), [event]).unwrap()],
    )
    .unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(2).unwrap(),
        Timeline::new([Measure::with_time_signature(
            bar(1),
            TimeSignature::COMMON_TIME,
        )])
        .unwrap(),
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn add_bass(writer: &Writer, operation: u128) -> Durable {
    writer.request(
        op(operation),
        Intent::Edit(vec![Edit::AddPart { instrument: bass() }]),
    )
}

fn editor_add(writer: &Writer, operation: u128, staves: u8, voices_per_staff: u8) -> Request {
    Request {
        project: writer.scope().project,
        session: writer.session(),
        operation: op(operation),
        expected: writer.current().unwrap().revision(),
        action: Action::Edit {
            commands: vec![Command::AddPart {
                instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
                staves,
                voices_per_staff,
            }],
            playability: Playability::Report,
        },
    }
}

fn add_ids(effect: &Effect) -> (PartId, StaffId) {
    let Effect::Edited(_, ids) = effect else {
        panic!("one new-part transaction");
    };
    let [Assigned::Part(part), Assigned::Staff(staff)] = ids.as_slice() else {
        panic!("one part and one staff assignment");
    };
    assert_eq!(
        u128::from_be_bytes(part.to_bytes()) + 1,
        u128::from_be_bytes(staff.to_bytes())
    );
    (*part, *staff)
}

#[test]
fn managed_add_survives_recovery_save_and_restore_with_one_permanent_receipt() {
    let directory = TempProject::new().unwrap();
    let original = guitar();
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let before = save(&mut writer, 1);
    let add = add_bass(&writer, 2);
    let request = editor_add(&writer, 2, 1, 1);
    let encoded = add.to_bytes().unwrap();
    let wire = std::str::from_utf8(&encoded).unwrap();
    assert!(wire.contains(concat!(
        r#""add_part":{"fretted":{"tuning":[["g","natural",2],["d","natural",2],"#,
        r#"["a","natural",1],["e","natural",1]],"highest":20,"capo":0,"transpose":[-7,-12]}}"#,
    )));
    assert_eq!(Durable::from_bytes(&encoded).unwrap(), add);
    let generation = writer.generation();

    let result = writer.submit_editor(request.clone()).unwrap().unwrap();
    let add_receipt = writer.lookup(&add).unwrap().unwrap();
    let (part, staff) = add_ids(&add_receipt.effect);
    let Outcome::Edited { results, .. } = result.outcome else {
        panic!("the managed Add must advance history");
    };
    assert_eq!(
        results,
        [CommandResult::PartAdded {
            part,
            staves: vec![staff]
        }]
    );
    assert_eq!(add_receipt.generation, generation + 1);
    assert_eq!(add_receipt.revision, Revision::new(1));
    let mixed = writer.current().unwrap().clone();
    let parts = mixed.score().unwrap().parts();
    assert_eq!(&parts[0], &original.score().unwrap().parts()[0]);
    assert_eq!(parts[1].id(), part);
    assert_eq!(parts[1].instrument().fretted(), Some(&bass()));
    let [bass_staff] = parts[1].staves() else {
        panic!("one bass staff");
    };
    assert_eq!(bass_staff.id(), staff);
    assert!(bass_staff.clefs().is_empty());
    assert!(matches!(bass_staff.voices(), [first] if first.number().get() == 1));
    assert_eq!(mixed.timeline(), original.timeline());
    assert_eq!(mixed.identity_watermark(), staff.to_bytes());

    let conflict = Durable {
        intent: Intent::Edit(vec![Edit::AddPart {
            instrument: FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
        }]),
        ..add.clone()
    };
    assert!(writer.submit_editor(request.clone()).unwrap().is_none());
    assert_eq!(writer.submit(&add).unwrap(), add_receipt);
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation + 1);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.versions(None, 8).unwrap(), [before]);
    drop(writer);

    let mut recovered = Writer::open(directory.path()).unwrap();
    let offer = recovered.recovery_offer().unwrap();
    let offered = recovered.recovery_snapshot(&offer).unwrap();
    assert_eq!(offered, &mixed);
    assert_eq!(offered.revision(), add_receipt.revision);
    assert_eq!(offered.identity_watermark(), staff.to_bytes());
    recovered.accept_recovery(&offer).unwrap();
    assert_eq!(recovered.history(), (0, 0));
    assert_eq!(recovered.current(), Some(&mixed));
    assert_eq!(recovered.current_version(), Some(before));
    let recovered_generation = recovered.generation();
    assert_eq!(recovered.submit(&add).unwrap(), add_receipt);
    assert_eq!(recovered.generation(), recovered_generation);

    let voice = VoiceSlot::new(staff, VoiceNumber::new(1).unwrap());
    let insert = recovered.request(
        op(3),
        Intent::Edit(vec![Edit::InsertNote {
            voice,
            at: at(1, 0),
            value: quarter(),
            input: NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(4).unwrap(), Fret::new(0)),
                key: KeySignature::new(0).unwrap(),
            },
        }]),
    );
    let Effect::Edited(_, note_ids) = recovered.submit(&insert).unwrap().effect else {
        panic!("a durable note transaction");
    };
    let [Assigned::Note(event, note)] = note_ids.as_slice() else {
        panic!("one event and one note");
    };
    let later = save(&mut recovered, 4);
    let saved_mixed = recovered.current().unwrap().clone();
    recovered.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current(), Some(&saved_mixed));
    assert_eq!(
        reopened.current().unwrap().identity_watermark(),
        note.to_bytes()
    );
    assert_eq!(reopened.history(), (0, 0));
    assert_eq!(reopened.versions(None, 8).unwrap(), [before, later]);
    let diff = reopened.diff(before, later).unwrap();
    assert!(diff.score_changed && !diff.timeline_changed);
    let [change] = diff.notes.as_slice() else {
        panic!("only the bass note changed");
    };
    assert_eq!(change.id, *note);
    assert!(change.before.is_none());
    let added = change.after.as_ref().unwrap();
    assert_eq!(added.event, *event);
    assert_eq!(added.midi(), Some(28));
    assert_eq!(
        added.written(),
        Some(SpelledPitch::new(Step::E, Alteration::Natural, 2).unwrap())
    );
    assert_eq!(reopened.lookup(&add).unwrap(), Some(add_receipt.clone()));

    reopened
        .submit(&reopened.request(op(5), Intent::Restore(before)))
        .unwrap();
    assert_eq!(reopened.current().unwrap().score(), original.score());
    assert!(reopened.submit_editor(request).unwrap().is_none());
    assert_eq!(reopened.submit(&add).unwrap(), add_receipt);
    reopened
        .submit(&reopened.request(op(6), Intent::Undo))
        .unwrap();
    assert_eq!(reopened.current().unwrap().score(), saved_mixed.score());
    assert_eq!(
        reopened.current().unwrap().identity_watermark(),
        note.to_bytes()
    );
}

#[test]
fn discarded_bass_add_cannot_replay_or_reuse_retired_part_and_staff() {
    let directory = TempProject::new().unwrap();
    let original = guitar();
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    save(&mut writer, 1);
    let add = add_bass(&writer, 2);
    let receipt = writer.submit(&add).unwrap();
    let (part, staff) = add_ids(&receipt.effect);
    drop(writer);

    let mut interrupted = Writer::open(directory.path()).unwrap();
    let offer = interrupted.recovery_offer().unwrap();
    let discard = interrupted.discard_request(op(3)).unwrap();
    let discarded = interrupted.discard_recovery(&offer, &discard).unwrap();
    drop(interrupted);

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current().unwrap().score(), original.score());
    assert_eq!(reopened.lookup(&discard).unwrap(), Some(discarded));
    let generation = reopened.generation();
    assert_eq!(reopened.submit(&add).unwrap(), receipt);
    assert_eq!(reopened.generation(), generation);
    assert_eq!(reopened.history(), (0, 0));
    let fresh = add_bass(&reopened, 4);
    let (fresh_part, fresh_staff) = add_ids(&reopened.submit(&fresh).unwrap().effect);
    assert!(fresh_part.to_bytes() > staff.to_bytes());
    assert!(fresh_staff.to_bytes() > part.to_bytes());
}

#[test]
fn malformed_bass_add_and_guitar_setup_requests_have_no_effect() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), guitar(), &[]).unwrap();
    let add = add_bass(&writer, 1);
    let wire = String::from_utf8(add.to_bytes().unwrap()).unwrap();
    let original = writer.current().unwrap().clone();
    let generation = writer.generation();
    for (field, wrong) in [
        (r#""transpose":[-7,-12]"#, r#""transpose":[-6,-12]"#),
        (r#""g","natural",2"#, r#""f","double_sharp",2"#),
        (r#""g","natural",2"#, r#""g","flat",2"#),
        (r#""capo":0"#, r#""capo":1"#),
        (r#""highest":20"#, r#""highest":21"#),
        (r#""fretted""#, r#""electric_guitar""#),
    ] {
        let changed = wire.replace(field, wrong);
        assert_ne!(changed, wire);
        assert!(matches!(
            Durable::from_bytes(changed.as_bytes()),
            Err(Error::Invalid("new guitar instrument"))
        ));
    }
    for (staves, voices) in [(2, 1), (1, 2)] {
        assert!(
            writer
                .submit_editor(editor_add(&writer, 1, staves, voices))
                .is_err()
        );
    }
    let retune = writer.request(
        op(1),
        Intent::RetuneSetup {
            part: PartId::new(1).unwrap(),
            instrument: bass(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        },
    );
    assert!(matches!(
        writer.submit(&retune),
        Err(Error::Invalid("guitar setup target"))
    ));

    assert_eq!(writer.current(), Some(&original));
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        original.identity_watermark()
    );
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&add).unwrap().is_none());
    let accepted = writer.submit(&add).unwrap();
    assert_eq!(accepted.generation, generation + 1);
    let (bass_part, _) = add_ids(&accepted.effect);
    let mixed = writer.current().unwrap().clone();
    let guitar_capo = FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap();
    let setup = |part| Intent::RetuneSetup {
        part,
        instrument: guitar_capo.clone(),
        policy: RetunePolicy::PreserveFrets {
            fallback_key: KeySignature::new(0).unwrap(),
        },
    };
    let wrong_source = writer.request(op(2), setup(bass_part));
    assert!(matches!(
        writer.submit(&wrong_source),
        Err(Error::Invalid("guitar setup source"))
    ));
    assert_eq!(writer.current(), Some(&mixed));
    assert_eq!(writer.generation(), accepted.generation);

    let guitar_part = mixed.score().unwrap().parts()[0].id();
    let valid = writer.request(op(2), setup(guitar_part));
    let capo = writer.submit(&valid).unwrap();
    assert!(matches!(capo.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(capo.generation, accepted.generation + 1);
    let updated = writer.current().unwrap();
    assert_eq!(
        updated.describe_note(fixture::g1()).unwrap().midi(),
        Some(42)
    );
    assert_eq!(
        updated.score().unwrap().part(bass_part),
        mixed.score().unwrap().part(bass_part)
    );
}
