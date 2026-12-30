#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, fret, g1, g1_event, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Alteration, CommandService, Fingering, Fret,
    FrettedArticulation::{
        self, Accent, ArtificialHarmonic, Ghost, NaturalHarmonic, TremoloEighth, TremoloSixteenth,
        TremoloThirtySecond,
    },
    FrettedNote, FrettedVibrato, MeasureRef, NoteContent, NoteDescription, NoteId, NoteValue,
    Playability, Project, Request as CoreRequest, SessionId, SpelledPitch, Step, StringNumber,
    WrittenValue,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Receipt, Request, Writer};
use rusqlite::{Connection, OpenFlags, params};
use std::{path::Path, process::Command};

fn original_score() -> Project {
    let source = Fixture::shared(120).project;
    Project::new(
        source.id(),
        source.timeline().clone(),
        source.score().cloned(),
    )
    .unwrap()
}

fn database(path: &Path) -> Connection {
    Connection::open_with_flags(
        path.join("project.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

fn saved_payload(database: &Connection, generation: i64) -> (Vec<u8>, Vec<u8>) {
    database
        .query_row(
            "SELECT payload, digest FROM versions WHERE generation=?1",
            params![generation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

fn operation_wire(args: &str) -> String {
    format!(
        concat!(
            r#"{{"project":"00000000000000000000000000000001","#,
            r#""lineage":"00000000000000000000000000000002","#,
            r#""session":"00000000000000000000000000000003","#,
            r#""operation":"00000000000000000000000000000004","#,
            r#""expected":0,"endpoint":{{"edit":[{{"set_articulation":{args}}}]}}}}"#,
        ),
        args = args,
    )
}

#[test]
fn fretted_command_requires_a_known_string_and_an_explicit_boolean() {
    let note = "00000000000000000000000000000009";
    for (name, articulation) in MARKS {
        for enabled in [true, false] {
            let args = format!(r#"["{note}","{name}",{enabled}]"#);
            let wire = operation_wire(&args);
            let command = Request::from_bytes(wire.as_bytes()).unwrap();
            assert_eq!(command.to_bytes().unwrap(), wire.as_bytes());
            assert_eq!(
                command.intent,
                Intent::Edit(vec![set(NoteId::new(9).unwrap(), articulation, enabled)])
            );
        }
    }
    for args in [
        format!(r#"["{note}","ghost"]"#),
        format!(r#"["{note}","ghost",null]"#),
        format!(r#"["{note}","ghost",1]"#),
        format!(r#"["{note}","ghost","true"]"#),
        format!(r#"["{note}","ghost",true,false]"#),
        format!(r#"["{note}",null,true]"#),
        format!(r#"["{note}",{{"ghost":null}},true]"#),
        format!(r#"["{note}",["ghost"],true]"#),
        format!(r#"["{note}","Ghost",true]"#),
        format!(r#"["{note}","pull_off",true]"#),
        format!(r#"["{note}","naturalHarmonic",true]"#),
        format!(r#"{{"note":"{note}","articulation":"ghost","enabled":true}}"#),
    ] {
        assert!(
            Request::from_bytes(operation_wire(&args).as_bytes()).is_err(),
            "{args}"
        );
    }
}

const MARKS: [(&str, FrettedArticulation); 6] = [
    ("ghost", Ghost),
    ("natural_harmonic", NaturalHarmonic),
    ("artificial_harmonic", ArtificialHarmonic),
    ("tremolo_eighth", TremoloEighth),
    ("tremolo_sixteenth", TremoloSixteenth),
    ("tremolo_thirty_second", TremoloThirtySecond),
];

fn set(note: NoteId, articulation: FrettedArticulation, enabled: bool) -> Edit {
    Edit::SetArticulation {
        note,
        articulation,
        enabled,
    }
}

fn action(writer: &mut Writer, id: u128, intent: Intent) -> Receipt {
    writer.submit(&writer.request(op(id), intent)).unwrap()
}

fn tone(project: &Project, id: NoteId) -> NoteDescription {
    project.describe_note(id).unwrap()
}

fn marked(
    string: u8,
    fret: u8,
    step: Step,
    alteration: Alteration,
    octave: i8,
    mark: FrettedArticulation,
) -> NoteContent {
    let fingering = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    NoteContent::Fretted(
        FrettedNote::new(
            SpelledPitch::new(step, alteration, octave).unwrap(),
            fingering,
        )
        .with_articulation(Some(mark)),
    )
}

fn place(
    measure: MeasureRef,
    offset: i64,
    value: WrittenValue,
    notes: Vec<NoteContent>,
    tremolo_bar_vibrato: Option<FrettedVibrato>,
) -> Edit {
    Edit::PlaceEvent {
        voice: voice(),
        measure,
        offset: at(3, offset).offset(),
        value,
        notes,
        tremolo_bar_vibrato,
        pick_stroke: None,
        beat_text: None,
    }
}

fn places() -> Vec<Edit> {
    use Alteration::Natural;
    let chord = |i, notes| place(MeasureRef::Existing(bar(3)), i, quarter(), notes, None);
    vec![
        chord(
            0,
            vec![
                marked(1, 7, Step::B, Natural, 4, NaturalHarmonic),
                marked(2, 12, Step::B, Natural, 4, Ghost),
            ],
        ),
        chord(
            1,
            vec![
                marked(1, 3, Step::G, Natural, 4, ArtificialHarmonic),
                marked(2, 0, Step::B, Natural, 3, TremoloEighth),
            ],
        ),
        chord(
            2,
            vec![
                marked(1, 0, Step::E, Natural, 4, TremoloSixteenth),
                marked(2, 0, Step::B, Natural, 3, TremoloThirtySecond),
            ],
        ),
    ]
}

fn events_at(project: &Project, measure: u128) -> Vec<&librecompose_project_core::Event> {
    project.score().unwrap().parts()[0].staves()[0].voices()[0]
        .events()
        .iter()
        .filter(|event| event.position().measure() == bar(measure))
        .collect()
}

fn verify_placements(project: &Project, measure: u128, receipt: &Receipt) {
    let events = events_at(project, measure);
    assert_eq!(events.len(), 3);
    let Effect::Edited(_, ids) = &receipt.effect else {
        panic!("one checked batch receipt");
    };
    let (groups, remainder) = ids.as_chunks::<3>();
    assert!(remainder.is_empty());
    assert_eq!(groups.len(), events.len());
    for ((event, assigned), technique) in events.into_iter().zip(groups).zip([
        [NaturalHarmonic, Ghost],
        [ArtificialHarmonic, TremoloEighth],
        [TremoloSixteenth, TremoloThirtySecond],
    ]) {
        let [
            Assigned::PlacedEvent(owner),
            Assigned::PlacedTone(first, a),
            Assigned::PlacedTone(second, b),
        ] = assigned
        else {
            panic!("exactly one event with two note identities");
        };
        assert_eq!(
            (*owner, *first, *second),
            (event.id(), event.id(), event.id())
        );
        assert_ne!(a, b);
        assert_eq!(event.notes().len(), 2);
        for (id, mark) in [*a, *b].into_iter().zip(technique) {
            let note = tone(project, id);
            assert_eq!(note.articulation(), Some(mark));
            assert_eq!(note.position.measure(), bar(measure));
            assert_eq!(note.event, event.id());
        }
    }
}

#[test]
fn chords_keep_owners_and_marked_copies_through_recovery_and_process_exit() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), original_score(), &[]).unwrap();
    let v1 = save(&mut writer, 1);
    let request = writer.request(op(2), Intent::Edit(places()));
    let wire = String::from_utf8(request.to_bytes().unwrap()).unwrap();
    assert!(wire.contains(r#"["b","natural",4],[1,7],null,"natural_harmonic"]"#));
    for (name, _) in MARKS {
        assert!(wire.contains(&format!(r#""{name}""#)));
    }
    let decoded = Request::from_bytes(wire.as_bytes()).unwrap();
    assert_eq!(decoded, request);
    let receipt = writer.submit(&decoded).unwrap();
    let after_place = writer.current().unwrap();
    verify_placements(after_place, 3, &receipt);
    let first = &events_at(after_place, 3)[0].notes();
    assert_eq!(tone(after_place, first[0].id()).midi(), Some(71));
    assert_eq!(tone(after_place, first[1].id()).midi(), Some(71));

    let copy_bar: Vec<_> = events_at(after_place, 3)
        .into_iter()
        .enumerate()
        .map(|(offset, event)| {
            place(
                MeasureRef::Existing(bar(4)),
                offset as i64,
                quarter(),
                event.notes().iter().map(|note| note.content()).collect(),
                None,
            )
        })
        .collect();
    let single = place(
        MeasureRef::Existing(bar(5)),
        0,
        quarter(),
        first.iter().map(|note| note.content()).collect(),
        None,
    );
    let copy_receipt = action(&mut writer, 3, Intent::Edit(copy_bar));
    let single_receipt = action(&mut writer, 4, Intent::Edit(vec![single]));
    let interrupted = writer.current().unwrap().clone();
    verify_placements(&interrupted, 4, &copy_receipt);
    for (source, copy) in events_at(&interrupted, 3)
        .into_iter()
        .zip(events_at(&interrupted, 4))
        .chain([(events_at(&interrupted, 3)[0], events_at(&interrupted, 5)[0])])
    {
        assert_ne!(source.id(), copy.id());
        for (original, copied) in source.notes().iter().zip(copy.notes()) {
            assert_ne!(original.id(), copied.id());
            assert_eq!(original.content(), copied.content());
        }
    }
    assert!(matches!(single_receipt.effect, Effect::Edited(_, _)));
    assert_eq!(writer.submit(&decoded).unwrap(), receipt);
    assert_eq!(writer.history(), (3, 0));
    drop(writer);

    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recover_in_fresh_process",
            "--ignored",
            "--nocapture",
        ])
        .env("TOOLOUD_FRETTED_PROJECT", directory.path())
        .env("TOOLOUD_FRETTED_COMMAND", wire)
        .output()
        .unwrap();
    let stdout = String::from_utf8(child.stdout).unwrap();
    assert!(
        child.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(stdout.contains("fresh process recovered and saved marked chords"));

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.history(), (0, 0));
    let versions = reopened.versions(None, 8).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0], v1);
    assert_eq!(reopened.version(v1).unwrap().project, original_score());
    assert_eq!(reopened.current(), Some(&interrupted));
    assert_eq!(reopened.submit(&decoded).unwrap(), receipt);
}

#[test]
#[ignore = "spawned by chords_keep_owners_and_marked_copies_through_recovery_and_process_exit"]
fn recover_in_fresh_process() {
    let path = std::env::var_os("TOOLOUD_FRETTED_PROJECT").unwrap();
    let wire = std::env::var("TOOLOUD_FRETTED_COMMAND").unwrap();
    let request = Request::from_bytes(wire.as_bytes()).unwrap();
    let mut writer = Writer::open(path).unwrap();
    assert_ne!(writer.session(), request.session);
    let offer = writer.recovery_offer().unwrap();
    let pending = writer.recovery_snapshot(&offer).unwrap();
    let receipt = writer.lookup(&request).unwrap().unwrap();
    verify_placements(pending, 3, &receipt);
    assert!(events_at(writer.current().unwrap(), 3).is_empty());
    let generation = writer.generation();
    assert_eq!(writer.submit(&request).unwrap(), receipt);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.recovery_offer(), Some(offer.clone()));
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.history(), (0, 0));
    save(&mut writer, 5);
    writer.close_clean().unwrap();
    println!("fresh process recovered and saved marked chords");
}

#[test]
fn adopted_edit_replays_across_undo_restore_and_fresh_open() {
    let directory = TempProject::new().unwrap();
    let project = original_score();
    let session = SessionId::new(66).unwrap();
    let mut editor = CommandService::open(project, session);
    let Intent::Edit(mut change_fret) = fret(7) else {
        panic!("change one stop");
    };
    let core = CoreRequest {
        project: editor.snapshot().id(),
        session,
        expected: editor.snapshot().revision(),
        operation: op(1),
        action: Action::Edit {
            playability: Playability::Report,
            commands: vec![
                change_fret.remove(0).into(),
                set(g1(), NaturalHarmonic, true).into(),
            ],
        },
    };
    let receipt = editor.submit(core.clone()).unwrap();
    assert_eq!(editor.submit(core).unwrap(), receipt);
    let mut scratch = Some(editor);
    let mut writer = Writer::adopt(directory.path(), &mut scratch).unwrap();
    assert!(scratch.is_none());
    let v1 = save(&mut writer, 2);
    let initial = writer.current().unwrap().clone();
    let initial_tone = tone(&initial, g1());
    assert_eq!(initial_tone.articulation(), Some(NaturalHarmonic));
    assert_eq!(initial_tone.midi(), Some(71));
    let clear = writer.request(op(3), Intent::Edit(vec![set(g1(), NaturalHarmonic, false)]));
    let cleared = writer.submit(&clear).unwrap();
    let stale = writer.request(op(9), Intent::Edit(vec![set(g1(), Ghost, true)]));
    action(&mut writer, 4, Intent::Undo);
    let undone = writer.current().unwrap().clone();
    let generation = writer.generation();
    assert_eq!(tone(&undone, g1()), initial_tone);
    assert_eq!(writer.submit(&clear).unwrap(), cleared);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));
    let conflict = Request {
        intent: Intent::Edit(vec![set(g1(), Ghost, false)]),
        ..clear.clone()
    };
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert!(writer.lookup(&stale).unwrap().is_none());

    action(&mut writer, 5, Intent::Redo);
    let v2 = save(&mut writer, 6);
    action(&mut writer, 7, Intent::Edit(vec![set(g1(), Ghost, true)]));
    let latest = writer.current().unwrap().clone();
    action(&mut writer, 8, Intent::Restore(v1));
    assert_eq!(writer.current(), Some(&initial));
    action(&mut writer, 10, Intent::Undo);
    assert_eq!(writer.current(), Some(&latest));
    assert_eq!(writer.versions(None, 8).unwrap(), [v1, v2]);
    let diff = writer.diff(v1, v2).unwrap();
    let [change] = diff.notes.as_slice() else {
        panic!("only the edited tone changed");
    };
    assert_eq!(change.before.as_ref(), Some(&initial_tone));
    assert_eq!(change.after.as_ref().unwrap().articulation(), None);

    let v3 = save(&mut writer, 11);
    writer.close_clean().unwrap();
    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current_version(), Some(v3));
    assert_eq!(reopened.versions(None, 8).unwrap(), [v1, v2, v3]);
    assert_eq!(reopened.current(), Some(&latest));
    assert_eq!(reopened.submit(&clear).unwrap(), cleared);
    assert_eq!(reopened.current(), Some(&latest));
}

#[test]
fn malformed_placements_and_marks_keep_existing_operation_limits() {
    let directory = TempProject::new().unwrap();
    let writer = Writer::create(directory.path(), original_score(), &[]).unwrap();
    let request = writer.request(op(1), Intent::Edit(places()));
    let wire = String::from_utf8(request.to_bytes().unwrap()).unwrap();
    let field = r#",null,"natural_harmonic"]"#;
    assert!(wire.contains(field));
    for invalid in [
        r#",null,null]"#,
        r#",null,false]"#,
        r#",null,"naturalHarmonic"]"#,
        r#",null,{"natural_harmonic":null}]"#,
        r#",null,"natural_harmonic","ghost"]"#,
        r#",null,["natural_harmonic"]]"#,
    ] {
        let damaged = wire.replacen(field, invalid, 1);
        assert!(
            Request::from_bytes(damaged.as_bytes()).is_err(),
            "{invalid}"
        );
    }
    let mut batch = writer.request(
        op(2),
        Intent::Edit(vec![set(g1(), TremoloThirtySecond, true); 256]),
    );
    let mut bytes = batch.to_bytes().unwrap();
    assert_eq!(Request::from_bytes(&bytes).unwrap(), batch);
    let Intent::Edit(edits) = &mut batch.intent else {
        panic!("articulation edits");
    };
    edits.push(set(g1(), Ghost, false));
    assert!(matches!(batch.to_bytes(), Err(Error::Limit("edit batch"))));
    bytes.resize(128 * 1024 + 1, b' ');
    assert!(matches!(
        Request::from_bytes(&bytes),
        Err(Error::Limit("operation envelope bytes"))
    ));
    let Intent::Edit(mut edits) = request.intent else {
        panic!("chord placement");
    };
    let Edit::PlaceEvent { notes, .. } = &mut edits[0] else {
        panic!("placed event");
    };
    notes.resize(17, notes[0]);
    let oversize = writer.request(op(3), Intent::Edit(edits));
    assert!(matches!(
        oversize.to_bytes(),
        Err(Error::Limit("placed chord tones"))
    ));
}

#[test]
fn failed_durable_batches_leave_the_confirmed_work_and_receipts_intact() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), original_score(), &[]).unwrap();
    action(&mut writer, 1, Intent::Edit(vec![set(g1(), Accent, true)]));
    let good = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let history = writer.history();
    let db = database(directory.path());
    let stored_saved = saved_payload(&db, i64::try_from(generation).unwrap());
    let work_and_operations = || {
        db.query_row(
            "SELECT work, (SELECT count(*) FROM operations) FROM project",
            [],
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap()
    };
    let confirmed = work_and_operations();
    let natural = Alteration::Natural;
    let unplayable = marked(1, 11, Step::D, Alteration::Sharp, 5, ArtificialHarmonic);
    let too_short = place(
        MeasureRef::Existing(bar(3)),
        0,
        WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
        vec![marked(1, 0, Step::E, natural, 4, TremoloEighth)],
        None,
    );
    let shared = place(
        MeasureRef::Existing(bar(3)),
        0,
        quarter(),
        vec![marked(1, 7, Step::B, natural, 4, NaturalHarmonic)],
        Some(FrettedVibrato::Slight),
    );
    for malformed in [&too_short, &shared] {
        let encoded = writer
            .request(op(3), Intent::Edit(vec![malformed.clone()]))
            .to_bytes()
            .unwrap();
        assert!(matches!(
            Request::from_bytes(&encoded),
            Err(Error::Invalid(_))
        ));
    }
    for invalid in [
        set(g1(), NaturalHarmonic, true),
        place(
            MeasureRef::Existing(bar(3)),
            0,
            quarter(),
            vec![unplayable],
            None,
        ),
        too_short,
        shared,
    ] {
        let rejected = writer.request(op(3), Intent::Edit(vec![set(g1(), Accent, false), invalid]));
        assert!(matches!(writer.submit(&rejected), Err(Error::Command(_))));
        assert!(writer.lookup(&rejected).unwrap().is_none());
        assert_eq!(writer.current(), Some(&before));
        assert_eq!(
            writer.current().unwrap().identity_watermark(),
            before.identity_watermark()
        );
        assert_eq!(writer.current().unwrap().revision(), before.revision());
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.history(), history);
        assert_eq!(writer.versions(None, 8).unwrap(), [good]);
        assert_eq!(work_and_operations(), confirmed);
    }
    let corrected = writer.request(
        op(3),
        Intent::Edit(vec![
            set(g1(), Accent, false),
            set(g1(), TremoloEighth, true),
        ]),
    );
    let receipt = writer.submit(&corrected).unwrap();
    let too_short = writer.request(
        op(4),
        Intent::Edit(vec![Edit::ChangeDuration {
            event: g1_event(),
            value: WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
        }]),
    );
    assert!(matches!(writer.submit(&too_short), Err(Error::Command(_))));
    assert!(writer.lookup(&too_short).unwrap().is_none());
    assert_eq!(
        tone(writer.current().unwrap(), g1()).articulation(),
        Some(TremoloEighth)
    );
    assert_eq!(writer.submit(&corrected).unwrap(), receipt);
    assert_eq!(
        saved_payload(&db, i64::try_from(generation).unwrap()),
        stored_saved
    );
}

#[test]
fn saved_harmonic_retune_accepts_a_needed_alternate_with_the_same_performed_key() {
    use librecompose_project_core::{
        Capo, FrettedInstrument, InstrumentAssignment, Part, RetuneChoice, RetunePolicy, Score,
        Transposition, Tuning,
    };
    let directory = TempProject::new().unwrap();
    let project = original_score();
    let guitar = &project.score().unwrap().parts()[0];
    let instrument = |tuning| {
        FrettedInstrument::electric_guitar(
            tuning,
            Fret::new(24),
            Capo::NONE,
            Transposition::OCTAVE_DOWN,
        )
        .unwrap()
    };
    let electric = Part::new(
        guitar.id(),
        InstrumentAssignment::Fretted(instrument(Tuning::standard_guitar())),
        guitar.staves().to_vec(),
    )
    .unwrap();
    let project = Project::new(
        project.id(),
        project.timeline().clone(),
        Some(Score::new([electric]).unwrap()),
    )
    .unwrap();
    let mut writer = Writer::create(directory.path(), project, &[]).unwrap();
    action(&mut writer, 1, fret(5));
    action(
        &mut writer,
        2,
        Intent::Edit(vec![set(g1(), NaturalHarmonic, true)]),
    );
    let part = tone(writer.current().unwrap(), g1()).part;
    let tune = |high, next, choices| {
        let mut opens = Tuning::standard_guitar().open_strings().to_vec();
        opens[..2].copy_from_slice(&[high, next]);
        Intent::RetuneElectric {
            part,
            instrument: instrument(Tuning::new(opens).unwrap()),
            policy: RetunePolicy::PreservePitches { choices },
        }
    };
    let pitch = |step, alteration, octave| SpelledPitch::new(step, alteration, octave).unwrap();
    let wrong_key = writer.request(
        op(3),
        tune(
            pitch(Step::D, Alteration::Natural, 4),
            pitch(Step::B, Alteration::Natural, 3),
            vec![],
        ),
    );
    let initial = writer.current().unwrap().clone();
    assert_eq!(tone(&initial, g1()).midi(), Some(69));
    assert_eq!(tone(&initial, g1()).harmonic().unwrap().key(), 88);
    assert!(matches!(writer.submit(&wrong_key), Err(Error::Command(_))));
    assert!(writer.lookup(&wrong_key).unwrap().is_none());
    assert_eq!(writer.current(), Some(&initial));

    action(&mut writer, 4, fret(12));
    let before = save(&mut writer, 5);
    let alternative = |string| {
        tune(
            pitch(Step::E, Alteration::Flat, 4),
            pitch(Step::A, Alteration::Natural, 3),
            vec![RetuneChoice {
                note: g1(),
                string: StringNumber::new(string).unwrap(),
            }],
        )
    };
    let wrong = writer.request(op(6), alternative(1));
    assert!(matches!(
        writer.submit(&wrong),
        Err(Error::Invalid("electric retune choice"))
    ));
    assert!(writer.lookup(&wrong).unwrap().is_none());
    let right = writer.request(op(6), alternative(2));
    let right = Request::from_bytes(&right.to_bytes().unwrap()).unwrap();
    let receipt = writer.submit(&right).unwrap();
    let after = save(&mut writer, 7);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    let original = writer.version(before).unwrap();
    let retuned = writer.version(after).unwrap();
    let old = tone(&original.project, g1());
    let new = tone(&retuned.project, g1());
    assert_eq!(old.fingering().unwrap().fret().get(), 12);
    assert_eq!(new.fingering().unwrap().fret().get(), 19);
    assert_eq!(new.fingering().unwrap().string().get(), 2);
    assert_eq!((old.midi(), new.midi()), (Some(76), Some(76)));
    assert_eq!(old.harmonic().unwrap().key(), 76);
    assert_eq!(new.harmonic().unwrap().key(), 76);
    assert_eq!(writer.submit(&right).unwrap(), receipt);
}

#[test]
fn copied_artificial_harmonic_cannot_touch_past_a_capoed_neck() {
    use librecompose_project_core::{Capo, FrettedInstrument, KeySignature, RetunePolicy};

    let source_directory = TempProject::new().unwrap();
    let mut source = Writer::create(source_directory.path(), original_score(), &[]).unwrap();
    action(&mut source, 1, fret(10));
    action(
        &mut source,
        2,
        Intent::Edit(vec![set(g1(), ArtificialHarmonic, true)]),
    );
    let current = source.current().unwrap();
    let original = tone(current, g1());
    assert_eq!(original.harmonic().unwrap().touch().get(), 22);
    let note = events_at(current, 1)[0].notes()[0].content();

    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), original_score(), &[]).unwrap();
    action(
        &mut writer,
        1,
        Intent::RetuneSetup {
            part: original.part,
            instrument: FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        },
    );
    let version = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();

    for value in [
        note,
        // Even a pitch-adjusted copy with a valid stopped E cannot touch
        // physical fret 24 on the 22-fret neck.
        marked(1, 10, Step::E, Alteration::Natural, 5, ArtificialHarmonic),
    ] {
        let request = writer.request(
            op(3),
            Intent::Edit(vec![place(
                MeasureRef::Existing(bar(3)),
                0,
                quarter(),
                vec![value],
                None,
            )]),
        );
        let request = Request::from_bytes(&request.to_bytes().unwrap()).unwrap();
        assert!(matches!(writer.submit(&request), Err(Error::Command(_))));
        assert!(writer.lookup(&request).unwrap().is_none());
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.current(), Some(&before));
        assert_eq!(
            writer.current().unwrap().identity_watermark(),
            before.identity_watermark()
        );
    }
    assert!(events_at(writer.current().unwrap(), 3).is_empty());
    assert_eq!(writer.version(version).unwrap().project, before);
}
