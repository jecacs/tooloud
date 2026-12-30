//! Pick direction belongs to the written fretted event.

use super::vibrato::{assemble, reject_edit, tie_events};
use super::*;
use PickStroke::{Down, Up};

fn events(project: &Project) -> &[Event] {
    project
        .score()
        .unwrap()
        .voice(slot(NECK, 1))
        .unwrap()
        .events()
}

#[test]
fn pick_directions_preserve_playback_and_require_a_fretted_event() {
    let plain = tie_events(None);
    let ties = vec![tie(1, 2), tie(3, 4)];
    let unmarked = assemble(plain.clone(), ties.clone()).unwrap();
    assert_eq!(plain[0].pick_stroke(), None);

    let mut marked = plain;
    marked[0] = marked[0].clone().with_pick_stroke(Some(Up));
    marked[1] = marked[1].clone().with_pick_stroke(Some(Down));
    let project = assemble(marked, ties).unwrap();
    assert_eq!(events(&project)[0].pick_stroke(), Some(Up));
    assert_eq!(events(&project)[1].pick_stroke(), Some(Down));
    let rate = SampleRate::new(48_000).unwrap();
    let played = project.playback(rate).unwrap();
    assert_eq!(played.events().len(), 2);
    assert_eq!(played.events(), unmarked.playback(rate).unwrap().events());

    let rest = Event::rest(event_id(1), at(1, 0, 1), written(NoteValue::Quarter)).unwrap();
    let pitched = tone(1, at(1, 0, 1), NoteValue::Quarter, pitch(Step::C, 4));
    for event in [rest, pitched] {
        assert_eq!(
            assemble(vec![event.with_pick_stroke(Some(Up))], vec![]),
            Err(StructureError::InvalidPickStroke(event_id(1)))
        );
    }

    let marked_piano = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [staff(
            TREBLE,
            vec![voice(1, vec![events(&project)[0].clone()], vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    assert_eq!(
        Project::new(
            project.id(),
            Timeline::new(plain_bars(2)).unwrap(),
            Some(Score::new([marked_piano]).unwrap()),
        ),
        Err(StructureError::InvalidPickStroke(event_id(1)))
    );
}

#[test]
fn pick_strokes_survive_reconstruction_and_follow_copied_events() {
    let raw = tie_events(None)[0]
        .clone()
        .with_pick_stroke(Some(Up))
        .with_tremolo_bar_vibrato(Some(FrettedVibrato::Slight));
    let original = assemble(vec![raw], vec![]).unwrap();
    let event_ref = EventRef::Existing(event_id(1));
    let fret = |string, fret| NoteInput::Fret {
        fingering: fingering(string, fret),
        key: key(0),
    };
    let mut service = open(&original);
    let edits = [
        Command::ChangeFret {
            note: note_id(1),
            fingering: fingering(1, 2),
            key: key(0),
        },
        Command::ChangeDuration {
            event: event_ref,
            value: written(NoteValue::Eighth),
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
        Command::DeleteNote { note: note_id(1) },
        Command::DeleteNote { note: note_id(3) },
    ];
    for (index, command) in edits.into_iter().enumerate() {
        accept(&mut service, (index + 1) as u128, edit(vec![command]));
        let kept = &events(service.snapshot())[0];
        assert_eq!(kept.id(), event_id(1));
        assert_eq!(kept.pick_stroke(), Some(Up));
        assert_eq!(kept.tremolo_bar_vibrato(), Some(FrettedVibrato::Slight));
    }

    accept(
        &mut service,
        7,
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
    assert_eq!(copy.written_value(), written(NoteValue::Eighth));
    assert_eq!(copy.pick_stroke(), Some(Up));
    assert_eq!(copy.tremolo_bar_vibrato(), Some(FrettedVibrato::Slight));

    accept(
        &mut service,
        8,
        edit(vec![
            Command::DeleteNote {
                note: source.notes()[0].id(),
            },
            Command::InsertNote {
                voice: slot(NECK, 1),
                position: at(1, 0, 1),
                value: written(NoteValue::Eighth),
                input: fret(3, 0),
            },
        ]),
    );
    let replaced = service.snapshot().clone();
    assert_ne!(events(&replaced)[0].id(), source.id());
    assert_eq!(events(&replaced)[0].pick_stroke(), None);
    assert_eq!(&events(&replaced)[1], copy);
    accept(&mut service, 9, Action::Undo);
    assert_eq!(service.snapshot(), &copied);
    accept(&mut service, 10, Action::Redo);
    assert_eq!(service.snapshot(), &replaced);
}

#[test]
fn marked_placement_checks_the_target_and_rolls_back_the_batch() {
    let empty_piano = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [staff(
            TREBLE,
            vec![voice(1, vec![], vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![
            super::vibrato::guitar(tie_events(None), vec![]),
            empty_piano,
        ],
        vec![],
    );
    let guitar_slot = slot(NECK, 1);
    let fretted = events(&start)[0].notes()[0].content();
    let pitched = Note::pitched(note_id(5), pitch(Step::C, 4)).content();
    let place = |voice, notes, tremolo_bar_vibrato| Command::PlaceEvent {
        voice,
        measure: MeasureRef::Existing(bar(2)),
        offset: local(0, 1),
        value: written(NoteValue::Quarter),
        notes,
        tremolo_bar_vibrato,
        pick_stroke: Some(Down),
        beat_text: None,
    };
    let mut service = open(&start);
    for (voice, notes) in [
        (guitar_slot, vec![]),
        (guitar_slot, vec![fretted, pitched]),
        (slot(TREBLE, 1), vec![fretted]),
    ] {
        reject_edit(
            &mut service,
            vec![
                Command::ChangeFret {
                    note: note_id(1),
                    fingering: fingering(1, 2),
                    key: key(0),
                },
                place(voice, notes, None),
            ],
            1,
            Rejection::PickStrokeTarget,
        );
        assert_eq!(
            service.snapshot().identity_watermark(),
            start.identity_watermark()
        );
    }

    let placement = place(guitar_slot, vec![fretted], Some(FrettedVibrato::Wide));
    assert_eq!(
        submit(&mut service, 1, propose(vec![placement.clone()])),
        Err(CommandError::Denied)
    );
    let committed = accept(&mut service, 2, edit(vec![placement]));
    let Outcome::Edited { results, .. } = committed.outcome else {
        panic!("placement creates an event");
    };
    let [CommandResult::EventPlaced { event, notes }] = results.as_slice() else {
        panic!("one placement result");
    };
    let placed = &events(service.snapshot())[2];
    assert_eq!(placed.id(), *event);
    assert_eq!(notes, &[placed.notes()[0].id()]);
    assert_eq!(placed.pick_stroke(), Some(Down));
    assert_eq!(placed.tremolo_bar_vibrato(), Some(FrettedVibrato::Wide));
    accept(&mut service, 3, Action::Undo);
    assert_eq!(service.snapshot(), &start);
}
