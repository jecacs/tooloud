//! Plain text belongs to a written fretted event and survives ordinary edits.

use super::vibrato::{assemble, guitar, reject_edit};
use super::*;

const INSTRUCTION: &str = "Play  \"gently\" & Cafe\u{301}";

fn attack() -> Event {
    stopped(
        1,
        at(1, 0, 1),
        NoteValue::Quarter,
        &[(1, pitch(Step::E, 4), 1, 0)],
    )
}

fn events(project: &Project) -> &[Event] {
    project
        .score()
        .unwrap()
        .voice(slot(NECK, 1))
        .unwrap()
        .events()
}

fn piano(events: Vec<Event>) -> Part {
    Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [staff(
            TREBLE,
            vec![voice(1, events, vec![])],
            Markings::default(),
        )],
    )
    .unwrap()
}

#[test]
fn validates_scalars_and_preserves_verbatim_text_with_redacted_debug() {
    let limit = "🎸".repeat(32);
    assert_eq!(BeatText::MAX_SCALARS, 32);
    assert_eq!(BeatText::new(&limit).unwrap().as_str(), limit);
    let text = BeatText::new(INSTRUCTION).unwrap();
    assert_eq!(text.as_str(), INSTRUCTION);
    assert_eq!(text, text.clone());
    assert_ne!(BeatText::new("Café"), BeatText::new("Cafe\u{301}"));
    assert!(!format!("{text:?}").contains("gently"));
    assert!(!format!("{:?}", attack().with_beat_text(Some(text))).contains("gently"));

    for invalid in [
        "",
        " Quiet",
        "Quiet\u{a0}",
        "\u{2003}Quiet",
        "A\0B",
        "A\tB",
        "A\nB",
        "A\u{85}B",
        "A\u{2028}B",
        "A\u{2029}B",
        "A\u{202a}B",
        "A\u{202e}B",
        "A\u{2066}B",
        "A\u{2069}B",
        "A<B",
        "A>B",
        &"🎸".repeat(33),
    ] {
        assert_eq!(BeatText::new(invalid), Err(ValueError::InvalidBeatText));
    }
}

#[test]
fn text_requires_an_ordinary_fretted_event_and_leaves_playback_equal() {
    let raw = attack();
    assert_eq!(raw.beat_text(), None);
    let text = BeatText::new(INSTRUCTION).unwrap();
    let marked = raw.clone().with_beat_text(Some(text.clone()));
    let unmarked = assemble(vec![raw], vec![]).unwrap();
    let project = assemble(vec![marked.clone()], vec![]).unwrap();
    assert_eq!(events(&project)[0].beat_text(), Some(&text));
    let rate = SampleRate::new(48_000).unwrap();
    let played = project.playback(rate).unwrap();
    assert_eq!(played.events().len(), 1);
    assert_eq!(played, unmarked.playback(rate).unwrap());

    let position = at(1, 0, 1);
    let value = written(NoteValue::Quarter);
    let rest = Event::rest(event_id(1), position, value).unwrap();
    let pitched = tone(1, position, NoteValue::Quarter, pitch(Step::C, 4));
    let mixed = Event::chord(
        event_id(1),
        position,
        value,
        [
            marked.notes()[0].clone(),
            Note::pitched(note_id(2), pitch(Step::C, 4)),
        ],
    )
    .unwrap();
    for event in [rest.clone(), pitched, mixed] {
        assert_eq!(
            assemble(vec![event.with_beat_text(Some(text.clone()))], vec![]),
            Err(StructureError::InvalidBeatText(event_id(1)))
        );
    }
    assert_eq!(
        Project::new(
            project.id(),
            Timeline::new(plain_bars(2)).unwrap(),
            Some(Score::new([piano(vec![marked])]).unwrap()),
        ),
        Err(StructureError::InvalidBeatText(event_id(1)))
    );
    let rest = rest
        .with_beat_text(Some(text))
        .with_pick_stroke(Some(PickStroke::Up));
    assert_eq!(
        assemble(vec![rest.clone()], vec![]),
        Err(StructureError::InvalidPickStroke(event_id(1)))
    );
    let rest = rest.with_tremolo_bar_vibrato(Some(FrettedVibrato::Slight));
    assert_eq!(
        assemble(vec![rest], vec![]),
        Err(StructureError::InvalidTremoloBarVibrato(event_id(1)))
    );
}

#[test]
fn text_follows_the_event_through_edits_copy_and_history() {
    let value = written(NoteValue::Eighth);
    let text = BeatText::new(INSTRUCTION).unwrap();
    let marked = attack()
        .with_beat_text(Some(text.clone()))
        .with_pick_stroke(Some(PickStroke::Up));
    let start = assemble(vec![marked], vec![]).unwrap();
    let mut service = open(&start);
    let event_ref = EventRef::Existing(event_id(1));
    let fret = |string, fret| NoteInput::Fret {
        fingering: fingering(string, fret),
        key: key(0),
    };
    let edits = [
        Command::ChangeFret {
            note: note_id(1),
            fingering: fingering(1, 2),
            key: key(0),
        },
        Command::ChangeWrittenPitch {
            note: note_id(1),
            written: pitch(Step::G, 5),
            string: Some(StringNumber::new(2).unwrap()),
        },
        Command::ChangeDuration {
            event: event_ref,
            value,
        },
        Command::AddChordTone {
            event: event_ref,
            input: fret(3, 0),
        },
        Command::RetunePart {
            part: part_id(GUITAR),
            instrument: FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: key(0),
            },
        },
        Command::SetTremoloBarVibrato {
            event: event_id(1),
            vibrato: Some(FrettedVibrato::Slight),
        },
        Command::DeleteNote { note: note_id(1) },
    ];
    for (index, command) in edits.into_iter().enumerate() {
        accept(&mut service, (index + 1) as u128, edit(vec![command]));
        let kept = &events(service.snapshot())[0];
        assert_eq!(kept.id(), event_id(1));
        assert_eq!(kept.beat_text(), Some(&text));
        assert_eq!(kept.pick_stroke(), Some(PickStroke::Up));
    }

    accept(
        &mut service,
        8,
        edit(vec![Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(vec![part_id(GUITAR)]),
        }]),
    );
    let copied = service.snapshot().clone();
    let [source, copy] = events(&copied) else {
        panic!("one new copied event");
    };
    assert_eq!(source.notes().len(), 1);
    assert_eq!(copy.notes().len(), 1);
    assert_ne!(copy.id(), source.id());
    assert_ne!(copy.notes()[0].id(), source.notes()[0].id());
    assert_eq!(copy.notes()[0].content(), source.notes()[0].content());
    assert_eq!(copy.written_value(), value);
    assert_eq!(copy.beat_text(), Some(&text));
    assert_eq!(copy.pick_stroke(), Some(PickStroke::Up));
    assert_eq!(copy.tremolo_bar_vibrato(), Some(FrettedVibrato::Slight));

    let voice = slot(NECK, 1);
    accept(
        &mut service,
        9,
        edit(vec![
            Command::DeleteNote {
                note: source.notes()[0].id(),
            },
            Command::InsertNote {
                voice,
                position: at(1, 0, 1),
                value,
                input: fret(3, 0),
            },
            Command::InsertRest {
                voice,
                position: at(1, 1, 1),
                value,
            },
        ]),
    );
    let replaced = service.snapshot().clone();
    let [note, rest, kept_copy] = events(&replaced) else {
        panic!("two unmarked events and the marked copy");
    };
    assert_ne!(note.id(), source.id());
    assert_eq!(note.beat_text(), None);
    assert!(rest.is_rest());
    assert_eq!(rest.beat_text(), None);
    assert_eq!(kept_copy, copy);
    accept(&mut service, 10, Action::Undo);
    assert_eq!(service.snapshot(), &copied);
    accept(&mut service, 11, Action::Redo);
    assert_eq!(service.snapshot(), &replaced);
    assert_eq!(events(&start)[0].beat_text(), Some(&text));
}

#[test]
fn marked_placement_is_local_and_an_invalid_target_preserves_the_batch_state() {
    let raw = attack();
    let fretted = raw.notes()[0].content();
    let pitched = Note::pitched(note_id(2), pitch(Step::C, 4)).content();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar(vec![raw], vec![]), piano(vec![])],
        vec![],
    );
    let text = BeatText::new(INSTRUCTION).unwrap();
    let guitar_slot = slot(NECK, 1);
    let place = |voice, notes, beat_text, pick_stroke, tremolo_bar_vibrato| Command::PlaceEvent {
        voice,
        measure: MeasureRef::Existing(bar(2)),
        offset: local(0, 1),
        value: written(NoteValue::Quarter),
        notes,
        tremolo_bar_vibrato,
        pick_stroke,
        beat_text,
    };
    let mut service = open(&start);
    let change_fret = || Command::ChangeFret {
        note: note_id(1),
        fingering: fingering(1, 2),
        key: key(0),
    };
    accept(&mut service, 1, edit(vec![change_fret()]));
    accept(&mut service, 2, Action::Undo);
    assert_eq!(service.redo_stack().count(), 1);
    for (voice, notes, pick, vibrato, reason) in [
        (guitar_slot, vec![], None, None, Rejection::BeatTextTarget),
        (
            guitar_slot,
            vec![fretted, pitched],
            None,
            None,
            Rejection::BeatTextTarget,
        ),
        (
            slot(TREBLE, 1),
            vec![fretted],
            None,
            None,
            Rejection::BeatTextTarget,
        ),
        (
            guitar_slot,
            vec![],
            Some(PickStroke::Down),
            None,
            Rejection::PickStrokeTarget,
        ),
        (
            guitar_slot,
            vec![],
            Some(PickStroke::Down),
            Some(FrettedVibrato::Wide),
            Rejection::TremoloBarVibratoTarget,
        ),
    ] {
        reject_edit(
            &mut service,
            vec![
                change_fret(),
                place(voice, notes, Some(text.clone()), pick, vibrato),
            ],
            1,
            reason,
        );
        assert_eq!(
            service.snapshot().identity_watermark(),
            start.identity_watermark()
        );
    }

    let placement = |text| {
        place(
            guitar_slot,
            vec![fretted],
            Some(text),
            Some(PickStroke::Down),
            Some(FrettedVibrato::Wide),
        )
    };
    let marked = placement(text.clone());
    assert_eq!(
        submit(&mut service, 3, propose(vec![marked.clone()])),
        Err(CommandError::Denied)
    );
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(4).unwrap(),
        expected: service.revision(),
        action: edit(vec![marked]),
    };
    let receipt = service.submit(request.clone()).unwrap();
    let Outcome::Edited { results, .. } = &receipt.outcome else {
        panic!("placement creates an event");
    };
    let [CommandResult::EventPlaced { event, notes }] = results.as_slice() else {
        panic!("one placement result");
    };
    let placed = &events(service.snapshot())[1];
    assert_eq!(placed.beat_text(), Some(&text));
    assert_eq!(placed.pick_stroke(), Some(PickStroke::Down));
    assert_eq!(placed.tremolo_bar_vibrato(), Some(FrettedVibrato::Wide));
    assert_eq!(placed.id(), *event);
    assert_eq!(notes, &[placed.notes()[0].id()]);

    accept(&mut service, 5, Action::Undo);
    let revision = service.revision();
    assert_eq!(service.submit(request.clone()), Ok(receipt));
    let altered = Request {
        action: edit(vec![placement(BeatText::new("Pause").unwrap())]),
        ..request
    };
    let operation = altered.operation;
    assert_eq!(
        service.submit(altered),
        Err(CommandError::OperationConflict(operation))
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), revision);
    assert_eq!(service.redo_stack().count(), 1);
}
