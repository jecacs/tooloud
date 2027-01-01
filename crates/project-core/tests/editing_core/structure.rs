//! Parts, staves, voices and bars, and the edits that would leave a score
//! without a sensible shape.

use super::*;

fn invalid(error: StructureError) -> Rejection {
    Rejection::InvalidStructure(Box::new(error))
}

fn add_part(staves: u8, voices_per_staff: u8) -> Command {
    Command::AddPart {
        instrument: InstrumentAssignment::piano(),
        staves,
        voices_per_staff,
    }
}

fn add_staff(part: u128, voices: u8) -> Command {
    Command::AddStaff {
        part: part_id(part),
        voices,
    }
}

/// A staff of empty voices numbered from 1.
fn empty_staff(id: StaffId, voices: u8) -> Staff {
    let voices = (1..=voices).map(|number| voice(number, vec![], vec![]));
    Staff::new(id, voices).unwrap()
}

#[test]
fn a_new_part_or_staff_needs_staves_and_voices() {
    let start = ensemble();
    let no_voice = || Rejection::Value(ValueError::ZeroVoiceNumber);
    refused(&start, vec![add_part(0, 1)], 0, Rejection::ZeroStaves);
    refused(
        &start,
        vec![add_part(33, 1)],
        0,
        Rejection::TooManyNewStaves,
    );
    refused(&start, vec![add_part(1, 0)], 0, no_voice());
    refused(&start, vec![add_staff(PIANO, 0)], 0, no_voice());
}

#[test]
fn new_parts_staves_and_voices_come_last_and_empty() {
    let start = ensemble();
    let committed = commit(
        &start,
        vec![
            add_part(2, 3),
            add_staff(CLARINET, 2),
            Command::AddVoice {
                staff: staff_id(TREBLE),
                voice: voice_number(2),
            },
        ],
    );
    let [
        CommandResult::PartAdded { part, staves },
        CommandResult::StaffAdded {
            part: owner,
            staff: second,
        },
        CommandResult::VoiceAdded { voice: added },
    ] = &committed.results[..]
    else {
        panic!("unexpected results: {:?}", committed.results);
    };
    assert_eq!(*owner, part_id(CLARINET));
    assert_eq!(*added, slot(TREBLE, 2));
    assert_eq!(staves.len(), 2);

    let parts = committed.after.score().unwrap().parts();
    let ids: Vec<PartId> = parts.iter().map(Part::id).collect();
    let before = [PIANO, CLARINET, GUITAR, DRUMS].map(part_id);
    assert_eq!(ids[..4], before);
    assert_eq!(ids[4..], [*part]);
    assert_eq!(
        parts[4].staves(),
        [empty_staff(staves[0], 3), empty_staff(staves[1], 3)]
    );
    let clarinet = parts[1].staves();
    let old = start.score().unwrap().parts();
    assert_eq!(
        clarinet,
        [old[1].staves()[0].clone(), empty_staff(*second, 2)]
    );
    // The right hand keeps its first voice beside the new one.
    let right = parts[0].staves()[0].voices();
    assert_eq!(
        right,
        [
            old[0].staves()[0].voices()[0].clone(),
            voice(2, vec![], vec![]),
        ]
    );
    // Empty staves and voices are no change of the music.
    assert_eq!(committed.region, []);
    assert_eq!(committed.placement, []);
}

#[test]
fn a_score_and_a_part_take_only_so_many_parts_and_staves() {
    let bars = || Timeline::new(plain_bars(1)).unwrap();
    let crowded = |count: u128| {
        let parts = (1..=count).map(|number| {
            let staff = empty_staff(staff_id(0x3_1000 + number), 1);
            let piano = InstrumentAssignment::piano();
            Part::new(part_id(0x2_1000 + number), piano, [staff]).unwrap()
        });
        project(bars(), parts.collect(), vec![])
    };
    let committed = commit(&crowded(255), vec![add_part(1, 1)]);
    assert_eq!(committed.after.score().unwrap().parts().len(), 256);
    refused(
        &crowded(256),
        vec![add_part(1, 1)],
        0,
        invalid(StructureError::TooManyParts),
    );

    // A part can also start out with as many staves as it can hold.
    let committed = commit(&crowded(1), vec![add_part(32, 1)]);
    let parts = committed.after.score().unwrap().parts();
    assert_eq!(parts[1].staves().len(), 32);

    let organ = |count: u128| {
        let staves = (1..=count).map(|number| empty_staff(staff_id(0x3_1000 + number), 1));
        let piano = InstrumentAssignment::piano();
        let part = Part::new(part_id(PIANO), piano, staves).unwrap();
        project(bars(), vec![part], vec![])
    };
    let committed = commit(&organ(31), vec![add_staff(PIANO, 1)]);
    let staves = committed.after.score().unwrap().parts()[0].staves();
    assert_eq!(staves.len(), 32);
    refused(
        &organ(32),
        vec![add_staff(PIANO, 1)],
        0,
        invalid(StructureError::TooManyStaves(part_id(PIANO))),
    );
}

#[test]
fn a_structural_edit_names_a_part_a_staff_and_a_bar_of_the_project() {
    let start = ensemble();
    let add_voice = |staff, number| Command::AddVoice {
        staff: staff_id(staff),
        voice: voice_number(number),
    };
    refused(
        &start,
        vec![add_voice(TREBLE, 1)],
        0,
        Rejection::DuplicateVoice(slot(TREBLE, 1)),
    );
    // A voice added earlier in the batch takes its number too.
    refused(
        &start,
        vec![add_voice(TREBLE, 2), add_voice(TREBLE, 2)],
        1,
        Rejection::DuplicateVoice(slot(TREBLE, 2)),
    );

    let (part, staff) = (part_id(0x2_0099), staff_id(0x3_0099));
    for command in [
        Command::DeletePart { part },
        Command::AddStaff { part, voices: 1 },
    ] {
        refused(&start, vec![command], 0, Rejection::UnknownPart(part));
    }
    for command in [Command::DeleteStaff { staff }, add_voice(0x3_0099, 1)] {
        refused(&start, vec![command], 0, Rejection::UnknownStaff(staff));
    }
    for command in [
        Command::DeleteMeasure { measure: bar(9) },
        resize(bar(9), 3),
        insert_bar(Some(bar(9)), MeasureFormPlacement::GridOnly),
    ] {
        refused(&start, vec![command], 0, Rejection::UnknownMeasure(bar(9)));
    }
}

#[test]
fn a_timeline_keeps_a_bar_and_something_to_play() {
    let empty = |count, form: &[u128]| {
        let timeline = Timeline::new(plain_bars(count))
            .unwrap()
            .with_form(form.iter().copied().map(bar))
            .unwrap();
        Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, None).unwrap()
    };
    let delete = |measure| Command::DeleteMeasure {
        measure: bar(measure),
    };
    refused(
        &empty(1, &[1]),
        vec![delete(1)],
        0,
        Rejection::LastMeasure(bar(1)),
    );
    refused(
        &empty(2, &[1, 2]),
        vec![delete(2), delete(1)],
        1,
        Rejection::LastMeasure(bar(1)),
    );
    // The form plays only bar 1, so without it nothing would play.
    refused(
        &empty(2, &[1, 1]),
        vec![delete(1)],
        0,
        Rejection::Form(StructureError::EmptyForm),
    );
    let committed = commit(&empty(2, &[1, 1]), vec![delete(2)]);
    assert_eq!(committed.after, empty(1, &[1, 1]));
}

#[test]
fn a_new_bar_is_written_and_played_where_it_was_asked_for() {
    // Bar 1 plays twice, with bar 2 between.
    let timeline = Timeline::new(plain_bars(3))
        .unwrap()
        .with_form([1, 2, 1, 3].map(bar))
        .unwrap();
    let start = Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, None).unwrap();
    let (in_form, grid_only) = (MeasureFormPlacement::InForm, MeasureFormPlacement::GridOnly);
    // The new bar is number 0 here.
    for (before, form, written, played) in [
        (None, in_form, [1, 2, 3, 0], vec![1, 2, 1, 3, 0]),
        (None, grid_only, [1, 2, 3, 0], vec![1, 2, 1, 3]),
        (Some(3), in_form, [1, 2, 0, 3], vec![1, 2, 1, 0, 3]),
        (Some(1), grid_only, [0, 1, 2, 3], vec![1, 2, 1, 3]),
    ] {
        let committed = commit(&start, vec![insert_bar(before.map(bar), form)]);
        let [CommandResult::MeasureInserted { measure: new }] = committed.results[..] else {
            panic!("unexpected results: {:?}", committed.results);
        };
        let named = |number| if number == 0 { new } else { bar(number) };
        let timeline = committed.after.timeline();
        let grid: Vec<MeasureId> = timeline.measures().iter().map(Measure::id).collect();
        assert_eq!(grid, written.map(named), "{before:?} {form:?}");
        let order: Vec<MeasureId> = timeline.form().collect();
        let played: Vec<MeasureId> = played.into_iter().map(named).collect();
        assert_eq!(order, played, "{before:?} {form:?}");
    }
    // Before a bar that plays twice, the new one has no single place.
    let twice = insert_bar(Some(bar(1)), in_form);
    refused(
        &start,
        vec![twice],
        0,
        Rejection::AmbiguousFormPlacement(bar(1)),
    );
}

#[test]
fn a_timeline_takes_only_so_many_bars() {
    // Only bar 1 plays, so the length of the form is not in question.
    let long = |count| {
        let timeline = Timeline::new(plain_bars(count))
            .unwrap()
            .with_form([bar(1)])
            .unwrap();
        Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, None).unwrap()
    };
    let unplayed = insert_bar(None, MeasureFormPlacement::GridOnly);
    let committed = commit(&long(65_535), vec![unplayed.clone()]);
    assert_eq!(committed.after.timeline().measures().len(), 65_536);
    refused(
        &long(65_536),
        vec![unplayed],
        0,
        Rejection::Form(StructureError::FormTooLong),
    );
}

#[test]
fn a_form_plays_bars_of_the_timeline_and_ends_somewhere() {
    let start = ensemble();
    let play = |order| Command::ChangeForm { order };
    for (order, error) in [
        (vec![], StructureError::EmptyForm),
        (
            vec![bar(1), bar(9)],
            StructureError::UnknownFormMeasure(bar(9)),
        ),
        // The longest form plays 65,536 bars.
        (vec![bar(1); 65_537], StructureError::FormTooLong),
    ] {
        refused(&start, vec![play(order)], 0, Rejection::Form(error));
    }

    // A form of that length takes no other bar, though the timeline does.
    let timeline = Timeline::new(plain_bars(1))
        .unwrap()
        .with_form(vec![bar(1); 65_536])
        .unwrap();
    let id = ProjectId::new(0x7_0001).unwrap();
    let round = Project::new(id, timeline, None).unwrap();
    refused(
        &round,
        vec![insert_bar(None, MeasureFormPlacement::InForm)],
        0,
        Rejection::Form(StructureError::FormTooLong),
    );
    let unplayed = insert_bar(None, MeasureFormPlacement::GridOnly);
    let committed = commit(&round, vec![unplayed]);
    assert_eq!(committed.after.timeline().measures().len(), 2);
    assert_eq!(committed.after.timeline().form().len(), 65_536);

    // The end of this performance lies three quarters below the largest
    // whole number that a position holds.
    let measures = [
        Measure::new(bar(1), quarters(4)),
        Measure::new(bar(2), quarters(i64::MAX - 7)),
    ];
    let timeline = Timeline::new(measures).unwrap();
    let endless = Project::new(id, timeline, None).unwrap();
    for command in [
        play(vec![bar(1), bar(2), bar(1)]),
        insert_bar(None, MeasureFormPlacement::InForm),
        resize(bar(1), 8),
    ] {
        let reason = Rejection::Form(StructureError::PerformanceTooLong);
        refused(&endless, vec![command], 0, reason);
    }
    // With seven quarters in bar 1 the end is exactly that number.
    let committed = commit(&endless, vec![resize(bar(1), 7)]);
    let end = committed.after.timeline().end();
    assert_eq!(end, PerformancePosition::new(r(i64::MAX, 1)));
}

/// Two bars of clarinet with something on or after beat three of one bar.
#[derive(Clone, Default)]
struct Phrase {
    events: Vec<Event>,
    graces: Vec<GraceEvent>,
    markings: Markings,
    tempos: Vec<WrittenTempo>,
}

impl Phrase {
    fn project(self, first_bar: i64) -> Project {
        let clarinet = Part::new(
            part_id(CLARINET),
            InstrumentAssignment::b_flat_clarinet(),
            [staff(
                REED,
                vec![voice(1, self.events, self.graces)],
                self.markings,
            )],
        )
        .unwrap();
        let measures = [
            Measure::new(bar(1), quarters(first_bar)),
            Measure::new(bar(2), quarters(4)),
        ];
        let timeline = Timeline::new(measures)
            .unwrap()
            .with_written_tempos(self.tempos)
            .unwrap();
        project(timeline, vec![clarinet], vec![])
    }
}

#[test]
fn a_bar_is_not_cut_short_over_what_it_holds() {
    let c4 = pitch(Step::C, 4);
    let mark = TempoMark::quarter(r(96, 1)).unwrap();
    for (measure, other) in [(1, 2), (2, 1)] {
        let outside = |position| {
            Rejection::InvalidMarking(Box::new(StructureError::MarkingOutOfMeasure {
                position,
                measure_length: quarters(3),
            }))
        };
        let fourth_beat = at(measure, 3, 1);
        let cases = [
            (
                // The first quarter would still fit. The last would not.
                Phrase {
                    events: vec![
                        tone(1, at(measure, 0, 1), NoteValue::Quarter, c4),
                        tone(2, fourth_beat, NoteValue::Quarter, c4),
                    ],
                    ..Phrase::default()
                },
                Rejection::MeasureOverflow {
                    position: fourth_beat,
                    end: local(4, 1),
                    measure_length: quarters(3),
                },
            ),
            (
                Phrase {
                    graces: vec![grace(1, at(measure, 7, 2), 0, &[(101, c4)])],
                    ..Phrase::default()
                },
                Rejection::GraceOutOfMeasure {
                    position: at(measure, 7, 2),
                    measure_length: quarters(3),
                },
            ),
            (
                Phrase {
                    markings: Markings {
                        clefs: vec![ClefChange::new(fourth_beat, Clef::Alto)],
                        ..Markings::default()
                    },
                    ..Phrase::default()
                },
                outside(fourth_beat),
            ),
            (
                Phrase {
                    markings: Markings {
                        dynamics: vec![DynamicMark::staff(fourth_beat, Dynamic::F)],
                        ..Markings::default()
                    },
                    ..Phrase::default()
                },
                outside(fourth_beat),
            ),
            (
                Phrase {
                    tempos: vec![WrittenTempo::new(fourth_beat, mark)],
                    ..Phrase::default()
                },
                outside(fourth_beat),
            ),
        ];
        for (phrase, reason) in cases {
            let start = phrase.project(4);
            refused(&start, vec![resize(bar(measure), 3)], 0, reason);
            // The other bar holds nothing and can be cut.
            let committed = commit(&start, vec![resize(bar(other), 3)]);
            let cut = committed.after.timeline().measure(bar(other)).unwrap();
            assert_eq!(cut.actual_length(), quarters(3));
        }
    }
}

#[test]
fn a_bar_can_end_where_its_last_note_ends() {
    let c4 = pitch(Step::C, 4);
    let phrase = Phrase {
        events: vec![
            tone(1, at(1, 0, 1), NoteValue::Half, c4),
            tone(2, at(1, 2, 1), NoteValue::Quarter, c4),
            tone(3, at(2, 0, 1), NoteValue::Whole, c4),
        ],
        // An ornament may hang exactly on the bar line.
        graces: vec![grace(1, at(1, 3, 1), 0, &[(101, c4)])],
        markings: Markings {
            clefs: vec![ClefChange::new(at(1, 2, 1), Clef::Alto)],
            keys: vec![KeyChange::new(bar(1), key(2))],
            dynamics: vec![DynamicMark::staff(at(1, 2, 1), Dynamic::F)],
        },
        tempos: vec![WrittenTempo::new(
            at(1, 2, 1),
            TempoMark::quarter(r(96, 1)).unwrap(),
        )],
    };
    let committed = commit(&phrase.clone().project(4), vec![resize(bar(1), 3)]);
    assert_eq!(committed.after, phrase.project(3));
    assert_eq!(
        committed.results,
        [CommandResult::MeasureLengthChanged { measure: bar(1) }]
    );
    // No note changes, but bar 2 now plays a beat earlier.
    assert_eq!(committed.region, []);
    assert_eq!(committed.placement, [PlacementChange::Form]);
}

#[test]
fn later_commands_of_the_batch_keep_to_the_new_length_of_a_bar() {
    // Bar 2 is empty in every voice.
    let start = ensemble();
    let e5_quarter = |position| Command::InsertNote {
        voice: slot(TREBLE, 1),
        position,
        value: written(NoteValue::Quarter),
        input: NoteInput::Pitched {
            written: pitch(Step::E, 5),
        },
    };
    let fifth_beat = at(2, 4, 1);
    let committed = commit(&start, vec![resize(bar(2), 5), e5_quarter(fifth_beat)]);
    let (event, note) = inserted_note(&committed.results[1]);
    let right = committed.after.score().unwrap().voice(slot(TREBLE, 1));
    let new = Note::pitched(note, pitch(Step::E, 5));
    assert_eq!(
        right.unwrap().events()[1..],
        [Event::new(event, fifth_beat, written(NoteValue::Quarter), new).unwrap()]
    );

    let fourth_beat = at(2, 3, 1);
    refused(
        &start,
        vec![resize(bar(2), 3), e5_quarter(fourth_beat)],
        1,
        Rejection::MeasureOverflow {
            position: fourth_beat,
            end: local(4, 1),
            measure_length: quarters(3),
        },
    );
}

#[test]
fn later_commands_of_the_batch_find_the_notes_behind_a_new_bar() {
    let start = ensemble();
    let shorten = |value| Command::ChangeDuration {
        event: EventRef::Existing(event_id(61)),
        value: written(value),
    };
    // The clarinet's note is found once before the new first bar moves
    // all the music back, and once after.
    let committed = commit(
        &start,
        vec![
            shorten(NoteValue::Half),
            insert_bar(Some(bar(1)), MeasureFormPlacement::InForm),
            shorten(NoteValue::Quarter),
            Command::DeleteNote { note: note_id(41) },
        ],
    );
    let CommandResult::MeasureInserted { measure: new } = committed.results[1] else {
        panic!("expected a new bar, got {:?}", committed.results[1]);
    };
    let order = [new, bar(1), bar(2), bar(3), bar(4)];
    let timeline = committed.after.timeline();
    let grid: Vec<MeasureId> = timeline.measures().iter().map(Measure::id).collect();
    assert_eq!(grid, order);
    assert_eq!(timeline.form().collect::<Vec<_>>(), order);

    assert_eq!(
        timeline.repeat_markers(),
        [RepeatMarker::new(
            bar(1),
            BarlineStart::RepeatStart,
            BarlineEnd::Normal,
            None
        )]
    );
    assert_eq!(
        timeline.written_tempos(),
        [WrittenTempo::new(
            at(1, 0, 1),
            TempoMark::quarter(r(120, 1)).unwrap()
        )]
    );

    let parts = committed.after.score().unwrap().parts();
    let before = start.score().unwrap().parts();
    assert_eq!(parts[0], before[0]);
    assert_eq!(
        parts[1].staves()[0].voices()[0].events(),
        [tone(61, at(1, 0, 1), NoteValue::Quarter, pitch(Step::C, 4))]
    );
    assert_eq!(parts[2].staves()[0].voices()[0].events(), []);
    assert_eq!(parts[3], before[3]);
    assert_eq!(
        committed.region,
        [
            span(slot(REED, 1), 1, r(0, 1), r(4, 1)),
            span(slot(NECK, 1), 1, r(0, 1), r(4, 1)),
        ]
    );
}
