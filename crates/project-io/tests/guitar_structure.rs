#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{TempProject, bar, op, save, voice};
use librecompose_project_core::*;
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Request as Durable, Writer};

fn standard() -> FrettedInstrument {
    FrettedInstrument::standard_guitar(Capo::NONE).unwrap()
}

fn guitar() -> Project {
    let staff = Staff::new(voice().staff(), [Voice::new(voice().voice(), []).unwrap()]).unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::Fretted(standard()),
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

fn editor(writer: &Writer, operation: u128, action: Action) -> Request {
    Request {
        project: writer.scope().project,
        session: writer.session(),
        operation: op(operation),
        expected: writer.current().unwrap().revision(),
        action,
    }
}

fn add(instrument: FrettedInstrument) -> Command {
    Command::AddPart {
        instrument: InstrumentAssignment::Fretted(instrument),
        staves: 1,
        voices_per_staff: 1,
    }
}

fn report(commands: impl Into<Vec<Command>>) -> Action {
    Action::Edit {
        commands: commands.into(),
        playability: Playability::Report,
    }
}

#[test]
fn saved_guitar_add_retries_once_and_undo_restores_the_original_grid() {
    let directory = TempProject::new().unwrap();
    let original = guitar();
    let scratch = CommandService::open(original.clone(), SessionId::new(1).unwrap());
    let mut writer = Writer::adopt(directory.path(), &mut Some(scratch)).unwrap();
    save(&mut writer, 1);
    let durable = guitar_add(&writer, 2, standard());
    let request = editor(&writer, 2, report([add(standard())]));
    let receipt = writer.submit_editor(request.clone()).unwrap().unwrap();
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("a new guitar advances history");
    };
    let [CommandResult::PartAdded { part, staves }] = results.as_slice() else {
        panic!("a new part and its staff are issued together");
    };
    assert_eq!(staves.len(), 1);
    let current = writer.current().unwrap();
    assert_eq!(current.score().unwrap().parts()[1].id(), *part);
    assert_eq!(
        current.score().unwrap().parts()[1].staves()[0].id(),
        staves[0]
    );
    assert_eq!(current.timeline(), original.timeline());
    let recorded = writer.lookup(&durable).unwrap().unwrap();
    assert!(matches!(&recorded.effect, Effect::Edited(_, ids)
        if ids == &[Assigned::Part(*part), Assigned::Staff(staves[0])]));
    assert_eq!(recorded.revision, Revision::new(1));
    let generation = writer.generation();
    assert!(writer.submit_editor(request.clone()).unwrap().is_none());
    assert_eq!(writer.submit(&durable).unwrap(), recorded);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 0));
    writer
        .submit_editor(editor(&writer, 3, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&original));
    assert!(writer.submit_editor(request.clone()).unwrap().is_none());
    assert_eq!(writer.submit(&durable).unwrap(), recorded);
    let conflict = Durable {
        intent: Intent::Edit(vec![Edit::AddPart {
            instrument: electric_nine(),
        }]),
        ..durable.clone()
    };
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.history(), (0, 1));
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current(), Some(&original));
    assert_eq!(reopened.history(), (0, 0));
    let generation = reopened.generation();
    assert!(reopened.submit_editor(request).unwrap().is_none());
    assert_eq!(reopened.lookup(&durable).unwrap(), Some(recorded.clone()));
    assert_eq!(reopened.submit(&durable).unwrap(), recorded);
    assert!(matches!(
        reopened.lookup(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(reopened.generation(), generation);
    assert_eq!(reopened.history(), (0, 0));

    let fresh = guitar_add(&reopened, 4, electric_nine());
    let (fresh_part, fresh_staff) = assigned_guitar(&reopened.submit(&fresh).unwrap());
    assert!(fresh_part.to_bytes() > part.to_bytes());
    assert!(fresh_staff.to_bytes() > staves[0].to_bytes());
}

fn roundtrip(request: Durable) -> Durable {
    let bytes = request.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&bytes).unwrap(), request);
    request
}

fn guitar_add(writer: &Writer, operation: u128, instrument: FrettedInstrument) -> Durable {
    roundtrip(writer.request(
        op(operation),
        Intent::Edit(vec![Edit::AddPart { instrument }]),
    ))
}

fn submit(writer: &mut Writer, operation: u128, edit: Edit) -> Effect {
    let durable = roundtrip(writer.request(op(operation), Intent::Edit(vec![edit])));
    writer.submit(&durable).unwrap().effect
}

fn assigned_guitar(receipt: &librecompose_project_io::Receipt) -> (PartId, StaffId) {
    let Effect::Edited(_, ids) = &receipt.effect else {
        panic!("a guitar edit publishes a transaction");
    };
    let [Assigned::Part(part), Assigned::Staff(staff)] = ids.as_slice() else {
        panic!("only a part and staff were issued");
    };
    assert_eq!(
        u128::from_be_bytes(part.to_bytes()) + 1,
        u128::from_be_bytes(staff.to_bytes())
    );
    (*part, *staff)
}

fn part_order(writer: &Writer) -> Vec<PartId> {
    writer
        .current()
        .unwrap()
        .score()
        .unwrap()
        .parts()
        .iter()
        .map(Part::id)
        .collect()
}

fn electric_nine() -> FrettedInstrument {
    let opens = Tuning::standard_guitar().open_strings().to_vec();
    let extra = [
        SpelledPitch::new(Step::B, Alteration::Natural, 1).unwrap(),
        SpelledPitch::new(Step::G, Alteration::Flat, 1).unwrap(),
        SpelledPitch::new(Step::D, Alteration::Flat, 1).unwrap(),
    ];
    FrettedInstrument::electric_guitar(
        Tuning::new(opens.into_iter().chain(extra)).unwrap(),
        Fret::new(24),
        Capo::NONE,
        Transposition::OCTAVE_DOWN,
    )
    .unwrap()
}

#[test]
fn voice_four_music_follows_the_part_in_order_history_and_recovery() {
    let directory = TempProject::new().unwrap();
    let scratch = CommandService::open(guitar(), SessionId::new(1).unwrap());
    let mut writer = Writer::adopt(directory.path(), &mut Some(scratch)).unwrap();
    let initial_version = save(&mut writer, 1);
    let original = part_order(&writer)[0];
    let instrument = electric_nine();
    let add_request = guitar_add(&writer, 2, instrument.clone());
    let add_receipt = writer.submit(&add_request).unwrap();
    let (part, staff) = assigned_guitar(&add_receipt);
    let number = VoiceNumber::new(4).unwrap();
    let slot = VoiceSlot::new(staff, number);
    assert!(matches!(
        submit(&mut writer, 3, Edit::AddVoice { staff, voice: number }),
        Effect::Edited(_, ids) if ids.is_empty()
    ));
    let guitar = &writer.current().unwrap().score().unwrap().parts()[1];
    assert_eq!(guitar.instrument().fretted(), Some(&instrument));
    assert_eq!(
        guitar.staves()[0]
            .voices()
            .iter()
            .map(|voice| voice.number().get())
            .collect::<Vec<_>>(),
        [1, 4]
    );
    let Effect::Edited(_, ids) = submit(
        &mut writer,
        4,
        Edit::InsertNote {
            voice: slot,
            at: fixture::at(1, 0),
            value: fixture::quarter(),
            input: NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(9).unwrap(), Fret::new(0)),
                key: KeySignature::new(0).unwrap(),
            },
        },
    ) else {
        panic!("voice 4 received a note");
    };
    let [Assigned::Note(event, note)] = ids.as_slice() else {
        panic!("one note and event");
    };
    let before_order = writer.current().unwrap().clone();
    assert_eq!(before_order.describe_note(*note).unwrap().midi(), Some(25));
    assert_eq!(
        before_order.score().unwrap().voice(slot).unwrap().events()[0].id(),
        *event
    );

    let before_part = Edit::MovePart {
        part,
        before: Some(original),
    };
    assert!(
        matches!(submit(&mut writer, 5, before_part), Effect::Edited(_, ids) if ids.is_empty())
    );
    assert_eq!(part_order(&writer), [part, original]);
    let reordered = writer.current().unwrap().clone();
    assert_eq!(
        reordered.score().unwrap().parts()[0],
        before_order.score().unwrap().parts()[1]
    );
    let delete = roundtrip(writer.request(op(6), Intent::Edit(vec![Edit::DeletePart { part }])));
    let deleted = writer.submit(&delete).unwrap();
    assert!(matches!(&deleted.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert!(writer.current().unwrap().describe_note(*note).is_none());
    assert_eq!(part_order(&writer), [original]);
    writer.submit(&writer.request(op(7), Intent::Undo)).unwrap();
    assert_eq!(writer.current(), Some(&reordered));
    assert_eq!(writer.submit(&delete).unwrap(), deleted);
    assert_eq!(writer.history(), (4, 1));

    let revision = writer.current().unwrap().revision();
    for (number, edit) in [
        (
            8,
            Edit::MovePart {
                part,
                before: Some(part),
            },
        ),
        (
            9,
            Edit::MovePart {
                part: original,
                before: None,
            },
        ),
        (
            10,
            Edit::MovePart {
                part,
                before: Some(original),
            },
        ),
    ] {
        assert_eq!(submit(&mut writer, number, edit), Effect::Unchanged);
        assert_eq!(writer.current().unwrap().revision(), revision);
        assert_eq!(writer.history(), (4, 1));
    }
    writer
        .submit(&writer.request(op(11), Intent::Redo))
        .unwrap();
    assert_eq!(part_order(&writer), [original]);
    writer
        .submit(&writer.request(op(12), Intent::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&reordered));
    assert!(matches!(
        submit(&mut writer, 13, Edit::MovePart { part, before: None }),
        Effect::Edited(_, ids) if ids.is_empty()
    ));
    assert_eq!(part_order(&writer), [original, part]);
    let latest = writer.current().unwrap().clone();
    drop(writer);

    let mut recovered = Writer::open(directory.path()).unwrap();
    let offer = recovered.recovery_offer().unwrap();
    assert_eq!(recovered.recovery_snapshot(&offer).unwrap(), &latest);
    recovered.accept_recovery(&offer).unwrap();
    assert_eq!(recovered.history(), (0, 0));
    assert_eq!(recovered.current(), Some(&latest));
    assert_eq!(recovered.current_version(), Some(initial_version));
    assert_eq!(recovered.submit(&add_request).unwrap(), add_receipt);
    let restored = recovered.request(op(14), Intent::Restore(initial_version));
    recovered.submit(&restored).unwrap();
    assert_eq!(part_order(&recovered), [original]);
    recovered
        .submit(&recovered.request(op(15), Intent::Undo))
        .unwrap();
    assert_eq!(recovered.current(), Some(&latest));

    let discard = recovered.discard_request(op(16)).unwrap();
    let discarded = recovered.discard_and_close(&discard).unwrap();
    drop(recovered);
    let mut reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.history(), (0, 0));
    assert_eq!(reopened.lookup(&discard).unwrap(), Some(discarded));
    assert_eq!(reopened.lookup(&delete).unwrap(), Some(deleted));
    assert_eq!(part_order(&reopened), [original]);
    let fresh_add = guitar_add(&reopened, 17, standard());
    let (fresh_part, fresh_staff) = assigned_guitar(&reopened.submit(&fresh_add).unwrap());
    assert!(fresh_part.to_bytes() > part.to_bytes());
    assert!(fresh_staff.to_bytes() > staff.to_bytes());
}

#[test]
fn invalid_structure_never_allocates_or_overwrites_history() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), guitar(), &[]).unwrap();
    let part = part_order(&writer)[0];
    let other = PartId::new(99).unwrap();
    let strange = StaffId::new(99).unwrap();
    let original = writer.current().unwrap().clone();
    let generation = writer.generation();
    let add_part = |instrument, staves, voices_per_staff| Command::AddPart {
        instrument,
        staves,
        voices_per_staff,
    };
    let stock = InstrumentAssignment::Fretted(standard());
    for action in [
        report([add_part(stock.clone(), 2, 1)]),
        report([add_part(stock.clone(), 1, 2)]),
        report([add_part(InstrumentAssignment::piano(), 1, 1)]),
        report([add(standard()), Command::DeletePart { part }]),
        report([Command::DeletePart { part }]),
        report([Command::DeletePart { part: other }]),
        report([Command::MovePart {
            part,
            before: Some(other),
        }]),
        report([Command::MovePart {
            part: other,
            before: Some(other),
        }]),
        report([Command::AddVoice {
            staff: strange,
            voice: VoiceNumber::new(4).unwrap(),
        }]),
        report([Command::AddVoice {
            staff: voice().staff(),
            voice: VoiceNumber::new(1).unwrap(),
        }]),
        report([Command::AddVoice {
            staff: voice().staff(),
            voice: VoiceNumber::new(5).unwrap(),
        }]),
        Action::Edit {
            commands: vec![add(standard())],
            playability: Playability::Require,
        },
    ] {
        assert!(writer.submit_editor(editor(&writer, 1, action)).is_err());
        assert_eq!(writer.current(), Some(&original));
        assert_eq!(writer.history(), (0, 0));
        assert_eq!(writer.generation(), generation);
        assert_eq!(
            writer.current().unwrap().identity_watermark(),
            original.identity_watermark()
        );
    }
    let stale = guitar_add(&writer, 2, standard());
    for operation in 3..=9 {
        let request = guitar_add(&writer, operation, standard());
        writer.submit(&request).unwrap();
    }
    let rejected = guitar_add(&writer, 10, standard());
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert!(matches!(
        writer.submit(&rejected),
        Err(Error::Limit("guitar parts"))
    ));
    assert!(writer.lookup(&rejected).unwrap().is_none());
    assert_eq!(part_order(&writer).len(), 8);
    assert_eq!(writer.history(), (7, 0));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        before.identity_watermark()
    );
}
