use librecompose_project_core::{
    Alteration, CommandService, EventId, Fingering, Fret, FrettedInstrument, Note, NoteId,
    NoteValue, OperationId, ProjectId, Rational, Request, Score, SessionId, SpelledPitch, StaffId,
    Step, StringNumber, Voice, VoiceNumber,
};

use super::*;

fn measure(number: usize) -> MeasureId {
    MeasureId::new(number as u128).unwrap()
}

fn staff_id(number: u128) -> StaffId {
    StaffId::new(number).unwrap()
}

fn standard(neck: u8, capo: u8) -> InstrumentAssignment {
    InstrumentAssignment::guitar(
        Tuning::standard_guitar(),
        Fret::new(neck),
        Capo::at_fret(capo),
    )
    .unwrap()
}

fn part(id: u128, staff: u128, voices: &[u8], instrument: InstrumentAssignment) -> Part {
    let voices = voices.iter().map(|&number| {
        let events = (1..=2).filter(|_| number == 1).map(|bar| {
            Event::rest(
                EventId::new(staff * 10 + bar as u128).unwrap(),
                MeasurePosition::new(measure(bar), LocalOffset::ZERO),
                WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            )
            .unwrap()
        });
        Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
    });
    Part::new(
        PartId::new(id).unwrap(),
        instrument,
        [Staff::new(staff_id(staff), voices).unwrap()],
    )
    .unwrap()
}

fn project(parts: [Part; 2]) -> Project {
    Project::new(
        ProjectId::new(1).unwrap(),
        Timeline::new((1..=3).map(|number| {
            Measure::with_time_signature(measure(number), TimeSignature::new(4, 4).unwrap())
        }))
        .unwrap(),
        Some(Score::new(parts).unwrap()),
    )
    .unwrap()
}

fn action(
    names: &mut Names,
    command: BarCommand,
    from: usize,
    to: usize,
    clipboard: Option<&str>,
    replace: bool,
) -> BarAction {
    let mut endpoint = |number| BarEndpoint {
        measure: names.measures.name(measure(number)),
        number,
    };
    BarAction {
        command,
        from: endpoint(from),
        to: endpoint(to),
        clipboard: clipboard.map(str::to_owned),
        replace,
        insert: None,
    }
}

fn copy(project: &Project, names: &mut Names, count: usize, token: &str) -> Clipboard {
    let selection = action(names, BarCommand::Copy, 1, count, None, false);
    let Plan::Copy(clipboard) = plan(project, names, &selection, token, None).unwrap() else {
        panic!("Copy must return a clipboard");
    };
    clipboard
}

fn refused(
    target: &Project,
    names: &Names,
    action: &BarAction,
    clipboard: &Clipboard,
    reason: &str,
) {
    let Err(refusal) = plan(target, names, action, "test-paste", Some(clipboard)) else {
        panic!("Paste must be refused as {reason}");
    };
    assert_eq!(refusal.reason, reason);
    assert_eq!(
        clipboard.status().token,
        action.clipboard.as_deref().unwrap()
    );
}

fn submit(service: &mut CommandService, operation: u128, action: Action) {
    service
        .submit(Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(operation).unwrap(),
            action,
        })
        .unwrap();
}

#[test]
fn explicit_insertion_keeps_source_meter_and_opening_tempo_fences() {
    use librecompose_project_core::{OrdinaryLength, TempoMark, WrittenTempo};

    let mut names = Names::new("s1".into());
    let mut before = action(&mut names, BarCommand::InsertBefore, 1, 1, None, false);
    before.insert = Some(BarInsert {
        count: 2,
        meter: crate::BarInsertMeter { beats: 9, unit: 8 },
    });
    let meter = TimeSignature::COMMON_TIME;
    let short = OrdinaryLength::new(Rational::new(1, 1).unwrap()).unwrap();
    let pickup = Measure::pickup(measure(1), short, meter).unwrap();
    let unmetered = Measure::new(measure(1), short);
    let first = Measure::with_time_signature(measure(1), meter);
    let second = Measure::with_time_signature(measure(2), meter);
    let tempo = WrittenTempo::new(
        MeasurePosition::new(measure(1), LocalOffset::ZERO),
        TempoMark::new(
            WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            Rational::new(120, 1).unwrap(),
        )
        .unwrap(),
    );
    for (timeline, reason) in [
        (
            Timeline::new([pickup, second]).unwrap(),
            "unsupportedBarMeter",
        ),
        (
            Timeline::new([unmetered, second]).unwrap(),
            "unsupportedBarMeter",
        ),
        (
            Timeline::new([first, second])
                .unwrap()
                .with_written_tempos([tempo])
                .unwrap(),
            "barTempoUnsupported",
        ),
    ] {
        let score = Score::new([part(1, 1, &[1], standard(24, 0))]).unwrap();
        let project = Project::new(ProjectId::new(1).unwrap(), timeline, Some(score)).unwrap();
        let Err(refusal) = plan(&project, &names, &before, "test-explicit-insert", None) else {
            panic!("Explicit insertion must be refused as {reason}");
        };
        assert_eq!(refusal.reason, reason);
    }
}

#[test]
fn paste_fences_membership_and_setup_before_replacement_or_insertion() {
    let left = part(1, 1, &[1], standard(22, 0));
    let right = part(2, 2, &[4, 1], standard(22, 0));
    let source = project([left.clone(), right.clone()]);
    let mut names = Names::new("bars".into());
    let one = copy(&source, &mut names, 1, "one");
    let two = copy(&source, &mut names, 2, "two");
    let replace = action(&mut names, BarCommand::Paste, 2, 2, Some("one"), true);
    let prompt = action(&mut names, BarCommand::Paste, 2, 2, Some("one"), false);
    let insert = action(
        &mut names,
        BarCommand::PasteInsert,
        2,
        2,
        Some("one"),
        false,
    );
    let shortcut = action(&mut names, BarCommand::Paste, 2, 2, Some("two"), false);
    let tagged_same_setup = InstrumentAssignment::Fretted(
        FrettedInstrument::electric_guitar(
            Tuning::standard_guitar(),
            Fret::new(22),
            Capo::NONE,
            Transposition::OCTAVE_DOWN,
        )
        .unwrap(),
    );
    let cases = [
        (
            project([left.clone(), part(2, 2, &[1, 2, 4], standard(22, 0))]),
            "clipboardStructureChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1], standard(22, 0))]),
            "clipboardStructureChanged",
        ),
        (
            project([left.clone(), part(3, 3, &[4, 1], standard(22, 0))]),
            "clipboardStructureChanged",
        ),
        (
            project([left.clone(), part(2, 3, &[4, 1], standard(22, 0))]),
            "clipboardStructureChanged",
        ),
        (
            project([
                part(1, 2, &[4, 1], standard(22, 0)),
                part(2, 1, &[1], standard(22, 0)),
            ]),
            "clipboardStructureChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1, 2, 4], standard(22, 2))]),
            "clipboardStructureChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1, 4], standard(22, 2))]),
            "clipboardTuningChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1, 4], standard(24, 0))]),
            "clipboardTuningChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1, 4], tagged_same_setup)]),
            "clipboardTuningChanged",
        ),
        (
            project([left.clone(), part(2, 2, &[1, 5], standard(22, 0))]),
            "unsupportedBarScore",
        ),
    ];
    for (target, reason) in cases {
        for (request, clipboard) in [
            (&replace, &one),
            (&prompt, &one),
            (&insert, &one),
            (&shortcut, &two),
        ] {
            refused(&target, &names, request, clipboard, reason);
        }
    }

    let reordered = project([part(2, 2, &[1, 4], standard(22, 0)), left]);
    refused(&reordered, &names, &prompt, &one, "replaceRequired");
    let Plan::Change(paste, None) =
        plan(&reordered, &names, &replace, "test-paste", Some(&one)).unwrap()
    else {
        panic!("matching identities must allow Paste after reorder");
    };
    let mut service = CommandService::open(reordered.clone(), SessionId::new(1).unwrap());
    submit(&mut service, 1, paste);
    let pasted = service.snapshot().score().unwrap().clone();
    for id in [1, 2] {
        let slot = VoiceSlot::new(staff_id(id), VoiceNumber::new(1).unwrap());
        let original = source.score().unwrap().voice(slot).unwrap().events();
        let transferred = pasted.voice(slot).unwrap().events();
        assert_eq!(transferred[0], original[0]);
        assert_eq!(transferred[1].position(), original[1].position());
        assert_ne!(transferred[1].id(), original[1].id());
    }
    submit(&mut service, 2, Action::Undo);
    assert_eq!(service.snapshot().score(), reordered.score());
    submit(&mut service, 3, Action::Redo);
    assert_eq!(service.snapshot().score(), Some(&pasted));
}

#[test]
fn undoing_the_actual_lane_addition_makes_the_same_clipboard_usable() {
    let source = project([
        part(1, 1, &[1], standard(22, 0)),
        part(2, 2, &[1], standard(22, 0)),
    ]);
    let mut service = CommandService::open(source, SessionId::new(1).unwrap());
    let mut names = Names::new("bars".into());
    let clipboard = copy(service.snapshot(), &mut names, 1, "clipboard");
    let paste = action(&mut names, BarCommand::Paste, 2, 2, Some("clipboard"), true);
    submit(
        &mut service,
        1,
        Action::Edit {
            commands: vec![Command::AddVoice {
                staff: staff_id(2),
                voice: VoiceNumber::new(4).unwrap(),
            }],
            playability: Playability::Report,
        },
    );
    let changed = service.snapshot().clone();
    for _ in 0..2 {
        refused(
            service.snapshot(),
            &names,
            &paste,
            &clipboard,
            "clipboardStructureChanged",
        );
        assert_eq!(service.snapshot(), &changed);
        assert_eq!(service.undo_stack().len(), 1);
        assert_eq!(service.redo_stack().len(), 0);
    }
    submit(&mut service, 2, Action::Undo);
    let Plan::Change(edit, None) = plan(
        service.snapshot(),
        &names,
        &paste,
        "test-paste",
        Some(&clipboard),
    )
    .unwrap() else {
        panic!("undoing the lane change must allow Paste using the same clipboard");
    };
    assert_eq!(service.redo_stack().len(), 1);
    submit(&mut service, 3, edit);
    assert_eq!(service.undo_stack().len(), 1);
    assert_eq!(service.redo_stack().len(), 0);
}

#[test]
fn reordered_tracks_receive_distinct_music_in_the_original_staff_and_voice() {
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let source_position = |beat| {
        MeasurePosition::new(
            measure(1),
            LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
        )
    };
    let tone = |id, step, alteration, string, fret| {
        Note::fretted(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(step, alteration, 4).unwrap(),
            Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
        )
    };
    let left_note = tone(301, Step::F, Alteration::Sharp, 1, 2);
    let right_note = tone(302, Step::D, Alteration::Natural, 2, 3);
    let source_notes = [left_note.id(), right_note.id()];
    let left_event = Event::new(
        EventId::new(101).unwrap(),
        source_position(1),
        quarter,
        left_note,
    )
    .unwrap();
    let rest = Event::rest(EventId::new(201).unwrap(), source_position(2), quarter).unwrap();
    let right_event = Event::new(
        EventId::new(202).unwrap(),
        source_position(3),
        quarter,
        right_note,
    )
    .unwrap();
    let source_events = [left_event.id(), rest.id(), right_event.id()];
    let lane = |number, event| Voice::new(VoiceNumber::new(number).unwrap(), [event]).unwrap();
    let guitar = |id, staff, voices| {
        Part::new(
            PartId::new(id).unwrap(),
            standard(22, 0),
            [Staff::new(staff_id(staff), voices).unwrap()],
        )
        .unwrap()
    };
    let left = guitar(1, 11, vec![lane(1, left_event)]);
    let right = guitar(2, 22, vec![lane(4, right_event), lane(1, rest)]);
    let source = project([left.clone(), right.clone()]);
    let reordered = project([right, left]);
    let mut names = Names::new("bars".into());
    let clipboard = copy(&source, &mut names, 1, "original-lanes");
    let paste = action(
        &mut names,
        BarCommand::Paste,
        2,
        2,
        Some("original-lanes"),
        false,
    );
    let Plan::Change(edit, None) =
        plan(&reordered, &names, &paste, "paste", Some(&clipboard)).unwrap()
    else {
        panic!("same identities must accept Paste after reordering");
    };
    let mut service = CommandService::open(reordered.clone(), SessionId::new(1).unwrap());
    submit(&mut service, 1, edit);
    let pasted = service.snapshot().score().unwrap().clone();
    for (staff, voice, offset, expected_note) in [
        (11, 1, "1", Some((66, 1, 2))),
        (22, 1, "2", None),
        (22, 4, "3", Some((62, 2, 3))),
    ] {
        let slot = VoiceSlot::new(staff_id(staff), VoiceNumber::new(voice).unwrap());
        let [original, destination] = pasted.voice(slot).unwrap().events() else {
            panic!("expected source and destination events on staff {staff}, voice {voice}");
        };
        assert_eq!(
            original,
            &source.score().unwrap().voice(slot).unwrap().events()[0]
        );
        assert_eq!(destination.position().measure(), measure(2));
        assert_eq!(destination.position().offset().value().to_string(), offset);
        assert_eq!(destination.written_value(), quarter);
        assert!(!source_events.contains(&destination.id()));
        if let Some(expected_note) = expected_note {
            let [note] = destination.notes() else {
                panic!("expected a note on staff {staff}, voice {voice}");
            };
            let stop = note.fingering().unwrap();
            assert_eq!(
                (
                    note.sounding().unwrap().midi(),
                    stop.string().get(),
                    stop.fret().get()
                ),
                expected_note,
                "pasted note on staff {staff}, voice {voice}",
            );
            assert!(!source_notes.contains(&note.id()));
        } else {
            assert!(
                destination.notes().is_empty(),
                "expected a rest on staff {staff}, voice {voice}"
            );
        }
    }
    submit(&mut service, 2, Action::Undo);
    assert_eq!(service.snapshot().score(), reordered.score());
    submit(&mut service, 3, Action::Redo);
    assert_eq!(service.snapshot().score(), Some(&pasted));
}
