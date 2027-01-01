use librecompose_project_core::{
    Alteration, CommandService, EventId, Fingering, Fret, FrettedInstrument, GraceEvent,
    GraceEventId, GraceKind, Note, NoteId, NoteValue, OperationId, PerformancePosition, ProjectId,
    Rational, Request, Score, SessionId, SpelledPitch, StaffId, Step, StringNumber, TempoChange,
    TempoMap, TempoMark, Voice, VoiceNumber, WrittenTempo,
};
use serde_json::{Value as Json, json};

use super::*;
use crate::{Host, import_session::import_page};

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

fn regular_grid(bars: usize) -> Timeline {
    Timeline::new(
        (1..=bars).map(|number| {
            Measure::with_time_signature(measure(number), TimeSignature::COMMON_TIME)
        }),
    )
    .unwrap()
}

fn open_pitched(timeline: Timeline, voice: Voice) -> (Host, Json) {
    let staff = Staff::new(staff_id(1), [voice]).unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::piano(),
        [staff],
    )
    .unwrap();
    let project = Project::new(
        ProjectId::new(1).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    let mut host = Host::default();
    let page = host.open_project(project, &import_page()).unwrap();
    (host, serde_json::to_value(page).unwrap())
}

fn bar_action(page: &Json, command: &str, number: usize) -> Json {
    let endpoint = &page["score"]["measures"][number - 1];
    assert_eq!(endpoint["number"], number);
    let bar = json!({"measure": endpoint["measure"], "number": number});
    json!({"do": "bars", "command": command, "from": bar, "to": bar})
}

fn bar_reply(host: &mut Host, page: &Json, op: u128, command: &str, number: usize) -> Json {
    submit_reply(host, page, op, bar_action(page, command, number))
}

fn submit_reply(host: &mut Host, page: &Json, op: u128, action: Json) -> Json {
    let caret = &page["stops"][page["caret"].as_u64().unwrap() as usize];
    let call = json!({
        "call": "submit",
        "page": {
            "first": 1, "count": 16, "voice": 1, "step": {"base": "quarter", "dots": 0},
            "caret": {"measure": caret["measure"], "onset": caret["onset"]},
        },
        "intent": {
            "session": page["score"]["session"], "expected": page["score"]["revision"],
            "operation": format!("{op:032x}"),
            "action": action,
        },
    });
    let answer: Json = serde_json::from_str(&host.answer(&call.to_string())).unwrap();
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn refused_bar(reply: &Json, before: &Json, reason: &str, message: &str) {
    assert_eq!(reply["reply"]["result"], "refused", "{reply}");
    assert_eq!(
        reply["reply"]["refusal"],
        json!({"reason": reason, "message": message, "choices": []})
    );
    assert_eq!(&reply["page"], before);
}

#[test]
fn bar_changes_protect_independent_written_and_resolved_tempos() {
    let opening_tempo = WrittenTempo::new(
        MeasurePosition::new(measure(1), LocalOffset::ZERO),
        TempoMark::DEFAULT,
    );
    let timeline = regular_grid(3)
        .with_written_tempos([opening_tempo])
        .unwrap();
    let voice = || Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
    let later_tempo = TempoMark::new(
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        Rational::new(90, 1).unwrap(),
    )
    .unwrap();
    let changing = timeline.clone().with_tempo(
        TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
            TempoChange::new(
                PerformancePosition::new(Rational::new(4, 1).unwrap()),
                later_tempo,
            ),
        ])
        .unwrap(),
    );
    let delete_message = "This deletion would change authored tempo context. Choose bars without affecting the tempo.";

    let (mut host, page) = open_pitched(timeline.clone(), voice());
    let copied = bar_reply(&mut host, &page, 1, "copy", 2);
    assert_eq!(copied["reply"]["result"], "done");
    let before = &copied["page"];
    assert_eq!(before["clipboard"]["count"], 1);
    refused_bar(
        &bar_reply(&mut host, before, 2, "delete", 1),
        before,
        "barTempoUnsupported",
        delete_message,
    );
    let deleted = bar_reply(&mut host, before, 2, "delete", 3);
    assert_eq!(deleted["reply"]["result"], "done");
    assert_eq!(deleted["page"]["score"]["measureCount"], 2);
    assert_eq!(deleted["page"]["clipboard"], before["clipboard"]);

    let (mut host, page) = open_pitched(timeline, voice());
    let inserted = bar_reply(&mut host, &page, 1, "insertAfter", 2);
    assert_eq!(inserted["reply"]["result"], "done");
    assert_eq!(inserted["page"]["score"]["measureCount"], 4);

    let (mut host, page) = open_pitched(changing, voice());
    let copied = bar_reply(&mut host, &page, 1, "copy", 2);
    assert_eq!(copied["reply"]["result"], "done");
    let before = &copied["page"];
    assert_eq!(before["clipboard"]["count"], 1);
    refused_bar(
        &bar_reply(&mut host, before, 2, "delete", 3),
        before,
        "barTempoUnsupported",
        delete_message,
    );
    refused_bar(
        &bar_reply(&mut host, before, 2, "insertAfter", 2),
        before,
        "barTempoUnsupported",
        "Adding bars here would change authored tempo context. Choose a position after the opening tempo.",
    );
}

#[test]
fn insertion_fills_the_last_grid_slot_then_refuses_the_next_bar() {
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
    let (mut host, original) = open_pitched(regular_grid(65_535), voice);
    let copied = bar_reply(&mut host, &original, 1, "copy", 1);
    assert_eq!(copied["reply"]["result"], "done");
    let page = &copied["page"];
    let inserted = bar_reply(&mut host, page, 2, "insertAfter", 1);
    assert_eq!(inserted["reply"]["result"], "done");
    let full = &inserted["page"];
    assert_eq!(full["score"]["measureCount"], 65_536);
    assert_eq!(full["canUndo"], true);
    assert_eq!(full["clipboard"], page["clipboard"]);
    refused_bar(
        &bar_reply(&mut host, full, 3, "insertAfter", 1),
        full,
        "barGridLimit",
        "The written score cannot hold that many bars. Delete some bars or insert fewer.",
    );

    let undone = submit_reply(&mut host, full, 3, json!({"do": "undo"}));
    assert_eq!(undone["reply"]["result"], "done");
    assert_eq!(undone["reply"]["change"]["kind"], "undone");
    let undone = &undone["page"];
    assert_eq!(undone["score"]["measureCount"], 65_535);
    assert_eq!(undone["score"]["measures"], page["score"]["measures"]);
    assert_eq!(undone["score"]["parts"], page["score"]["parts"]);
    assert_eq!(undone["clipboard"], page["clipboard"]);
    assert_eq!(undone["canUndo"], false);
    assert_eq!(undone["canRedo"], true);

    let redone = submit_reply(&mut host, undone, 4, json!({"do": "redo"}));
    assert_eq!(redone["reply"]["result"], "done");
    assert_eq!(redone["reply"]["change"]["kind"], "redone");
    let redone = &redone["page"];
    assert_eq!(redone["score"]["measureCount"], 65_536);
    assert_eq!(redone["score"]["measures"], full["score"]["measures"]);
    assert_eq!(redone["score"]["parts"], full["score"]["parts"]);
    assert_eq!(redone["clipboard"], page["clipboard"]);
}

#[test]
fn capture_refuses_an_authored_grace_event() {
    let position = MeasurePosition::new(measure(1), LocalOffset::ZERO);
    let tone = |id| {
        Note::pitched(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
        )
    };
    let event = Event::new(
        EventId::new(1).unwrap(),
        position,
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        tone(1),
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let (mut host, page) = open_pitched(regular_grid(2), voice.clone());
    let copied = bar_reply(&mut host, &page, 1, "copy", 1);
    assert_eq!(copied["reply"]["result"], "done");
    assert_eq!(copied["page"]["clipboard"]["count"], 1);
    let grace = GraceEvent::new(
        GraceEventId::new(1).unwrap(),
        position,
        0,
        GraceKind::Acciaccatura,
        WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
        tone(2),
    )
    .unwrap();
    let (mut host, page) = open_pitched(regular_grid(2), voice.with_grace_events([grace]).unwrap());
    refused_bar(
        &bar_reply(&mut host, &page, 1, "copy", 1),
        &page,
        "barGraceUnsupported",
        "Bar editing cannot preserve grace notes in this score.",
    );
}

#[test]
fn capture_preserves_a_clipboard_when_the_next_chord_has_seventeen_tones() {
    let events = [(1, 16), (2, 17)].map(|(bar, count)| {
        let tones = (0..count).map(|index| {
            let steps = [
                Step::C,
                Step::D,
                Step::E,
                Step::F,
                Step::G,
                Step::A,
                Step::B,
            ];
            Note::pitched(
                NoteId::new(bar as u128 * 100 + index as u128).unwrap(),
                SpelledPitch::new(
                    steps[index % steps.len()],
                    Alteration::Natural,
                    bar as i8 + 2 + (index / steps.len()) as i8,
                )
                .unwrap(),
            )
        });
        Event::chord(
            EventId::new(bar as u128).unwrap(),
            MeasurePosition::new(
                measure(bar),
                LocalOffset::new(Rational::new(1, 1).unwrap()).unwrap(),
            ),
            WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            tones,
        )
        .unwrap()
    });
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
    let (mut host, original) = open_pitched(regular_grid(3), voice);
    let copied = bar_reply(&mut host, &original, 1, "copy", 1);
    assert_eq!(copied["reply"]["result"], "done");
    let page = &copied["page"];
    assert_eq!(page["clipboard"]["count"], 1);
    refused_bar(
        &bar_reply(&mut host, page, 2, "copy", 2),
        page,
        "barChordLimit",
        "Copy at most 16 notes in each chord.",
    );

    let bars = &page["score"]["parts"][0]["staves"][0]["bars"];
    assert!(
        bars[2]["voices"][0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .all(|cell| cell["kind"] == "space")
    );
    let mut paste = bar_action(page, "paste", 3);
    paste["clipboard"] = page["clipboard"]["token"].clone();
    let pasted = submit_reply(&mut host, page, 2, paste);
    assert_eq!(pasted["reply"]["result"], "done", "{}", pasted["reply"]);
    let pasted = &pasted["page"];
    let pasted_bars = &pasted["score"]["parts"][0]["staves"][0]["bars"];
    assert_eq!(pasted["clipboard"], page["clipboard"]);
    assert_eq!(pasted["score"]["measures"], page["score"]["measures"]);
    assert_eq!(pasted_bars[0], bars[0]);
    assert_eq!(pasted_bars[1], bars[1]);
    assert_eq!(pasted_bars[2]["measure"], bars[2]["measure"]);
    let voice = &pasted_bars[2]["voices"][0];
    assert_eq!(voice["voice"], 1);
    let mut sounding = voice["cells"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|cell| cell["kind"] != "space");
    let chord = sounding.next().expect("pasted quarter-note chord in bar 3");
    assert!(sounding.next().is_none());
    assert_eq!(chord["onset"], "1");
    assert_eq!(chord["kind"], "notes");
    assert_eq!(
        chord["value"],
        json!({"base": "quarter", "dots": 0, "tuplet": null})
    );
    let mut pitches: Vec<_> = chord["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note["midi"].as_u64().unwrap())
        .collect();
    pitches.sort_unstable();
    assert_eq!(
        pitches,
        [
            48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71, 72, 74
        ]
    );
}
