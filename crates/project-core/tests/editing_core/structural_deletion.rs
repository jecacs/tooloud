//! Deleting a bar, a staff or a part takes everything attached to it along
//! and leaves the rest of the song as it was.

use super::*;

/// A repeated bar 1 with a first ending in bar 2 and a second in bar 3,
/// for piano and clarinet. The fields say how much of it is left.
struct Song {
    grid: Vec<u128>,
    form: Vec<u128>,
    right_hand: bool,
    left_hand: bool,
    ties: Vec<Tie>,
}

fn c5() -> SpelledPitch {
    pitch(Step::C, 5)
}

impl Song {
    fn whole() -> Self {
        Self {
            grid: vec![1, 2, 3],
            form: vec![1, 2, 1, 3],
            right_hand: true,
            left_hand: true,
            ties: vec![
                // The right hand holds its C5 into both endings, through
                // bar 2 and back into the repeat.
                tie(11, 21),
                tie(21, 22),
                tie(22, 11),
                tie(11, 31),
                // The left hand and the clarinet hold into their endings.
                tie(51, 52),
                tie(51, 53),
                tie(61, 63),
            ],
        }
    }

    /// The music, markings and timeline entries of the bars in the grid.
    fn project(&self) -> Project {
        let kept = |measure: MeasureId| self.grid.iter().any(|&id| bar(id) == measure);
        let events = |all: Vec<Event>| -> Vec<Event> {
            all.into_iter()
                .filter(|event| kept(event.position().measure()))
                .collect()
        };
        let graces = |all: Vec<GraceEvent>| -> Vec<GraceEvent> {
            all.into_iter()
                .filter(|grace| kept(grace.position().measure()))
                .collect()
        };
        let markings = |all: Markings| Markings {
            clefs: all
                .clefs
                .into_iter()
                .filter(|change| kept(change.position().measure()))
                .collect(),
            keys: all
                .keys
                .into_iter()
                .filter(|change| kept(change.measure()))
                .collect(),
            dynamics: all
                .dynamics
                .into_iter()
                .filter(|mark| kept(mark.position().measure()))
                .collect(),
        };
        let (whole, half, quarter) = (NoteValue::Whole, NoteValue::Half, NoteValue::Quarter);
        let (c3, c4) = (pitch(Step::C, 3), pitch(Step::C, 4));

        let melody = voice(
            1,
            events(vec![
                tone(11, at(1, 0, 1), whole, c5()),
                chord(
                    21,
                    at(2, 0, 1),
                    half,
                    &[(21, c5()), (121, pitch(Step::E, 5))],
                ),
                tone(22, at(2, 2, 1), half, c5()),
                tone(31, at(3, 0, 1), whole, c5()),
            ]),
            graces(vec![
                grace(
                    2,
                    at(2, 2, 1),
                    0,
                    &[(102, pitch(Step::B, 4)), (103, pitch(Step::D, 5))],
                ),
                grace(3, at(3, 0, 1), 0, &[(104, pitch(Step::B, 4))]),
            ]),
        );
        // The inner voice has one note in bar 1 and only an ornament in
        // bar 2.
        let inner = voice(
            2,
            events(vec![tone(71, at(1, 0, 1), quarter, pitch(Step::G, 4))]),
            graces(vec![grace(7, at(2, 1, 1), 0, &[(172, pitch(Step::F, 4))])]),
        );
        let right = staff(
            TREBLE,
            vec![melody, inner],
            markings(Markings {
                clefs: vec![
                    ClefChange::new(at(1, 0, 1), Clef::Treble),
                    ClefChange::new(at(2, 2, 1), Clef::Bass),
                    ClefChange::new(at(3, 0, 1), Clef::Treble),
                ],
                keys: vec![
                    KeyChange::new(bar(1), key(0)),
                    KeyChange::new(bar(2), key(1)),
                    KeyChange::new(bar(3), key(-1)),
                ],
                dynamics: vec![
                    DynamicMark::staff(at(1, 0, 1), Dynamic::P),
                    DynamicMark::voice(at(2, 1, 1), voice_number(2), Dynamic::F),
                    DynamicMark::staff(at(3, 0, 1), Dynamic::Mf),
                ],
            }),
        );
        let left = staff(
            BASS,
            vec![voice(
                1,
                events(vec![
                    tone(51, at(1, 0, 1), whole, c3),
                    tone(52, at(2, 0, 1), whole, c3),
                    tone(53, at(3, 0, 1), whole, c3),
                ]),
                vec![],
            )],
            markings(Markings {
                clefs: vec![ClefChange::new(at(1, 0, 1), Clef::Bass)],
                keys: vec![],
                dynamics: vec![DynamicMark::staff(at(2, 0, 1), Dynamic::Pp)],
            }),
        );
        // The clarinet rests in bar 2, but its key changes there.
        let reed = staff(
            REED,
            vec![voice(
                1,
                events(vec![
                    tone(61, at(1, 0, 1), whole, c4),
                    tone(63, at(3, 0, 1), whole, c4),
                ]),
                vec![],
            )],
            markings(Markings {
                clefs: vec![],
                keys: vec![KeyChange::new(bar(2), key(2))],
                dynamics: vec![],
            }),
        );

        let mut hands = Vec::new();
        hands.extend(self.right_hand.then_some(right));
        hands.extend(self.left_hand.then_some(left));
        let mut parts = Vec::new();
        if !hands.is_empty() {
            let piano = InstrumentAssignment::piano();
            parts.push(Part::new(part_id(PIANO), piano, hands).unwrap());
        }
        let clarinet = InstrumentAssignment::b_flat_clarinet();
        parts.push(Part::new(part_id(CLARINET), clarinet, [reed]).unwrap());

        let markers = [
            RepeatMarker::new(bar(1), BarlineStart::RepeatStart, BarlineEnd::Normal, None),
            RepeatMarker::new(
                bar(2),
                BarlineStart::Normal,
                BarlineEnd::RepeatEnd {
                    times: RepeatCount::TWICE,
                },
                Some(Ending::new([1]).unwrap()),
            ),
            RepeatMarker::new(
                bar(3),
                BarlineStart::Normal,
                BarlineEnd::Normal,
                Some(Ending::new([2]).unwrap()),
            ),
        ];
        let tempo = |position, per_minute| {
            WrittenTempo::new(position, TempoMark::quarter(r(per_minute, 1)).unwrap())
        };
        let tempos = [
            tempo(at(1, 0, 1), 120),
            tempo(at(2, 2, 1), 90),
            tempo(at(3, 0, 1), 100),
        ];
        let measures = self
            .grid
            .iter()
            .map(|&id| Measure::new(bar(id), quarters(4)));
        let timeline = Timeline::new(measures)
            .unwrap()
            .with_form(self.form.iter().copied().map(bar))
            .unwrap()
            .with_repeat_markers(markers.into_iter().filter(|m| kept(m.measure())))
            .unwrap()
            .with_written_tempos(
                tempos
                    .into_iter()
                    .filter(|tempo| kept(tempo.position().measure())),
            )
            .unwrap();
        project(timeline, parts, self.ties.clone())
    }
}

fn whole_bar(voice: VoiceSlot, measure: u128) -> RegionSpan {
    span(voice, measure, r(0, 1), r(4, 1))
}

fn delete_bar(measure: u128) -> Command {
    Command::DeleteMeasure {
        measure: bar(measure),
    }
}

fn delete_right_hand() -> Command {
    Command::DeleteStaff {
        staff: staff_id(TREBLE),
    }
}

fn delete_piano() -> Command {
    Command::DeletePart {
        part: part_id(PIANO),
    }
}

/// Confirms the length of the clarinet's first note, which changes
/// nothing but has to find the note.
fn touch_clarinet() -> Command {
    Command::ChangeDuration {
        event: EventRef::Existing(event_id(61)),
        value: written(NoteValue::Whole),
    }
}

#[test]
fn a_deleted_bar_takes_its_music_markings_repeat_signs_and_tempo_along() {
    let song = Song::whole().project();
    let committed = commit(&song, vec![delete_bar(2)]);

    // Without its first ending the form plays bar 1 twice and goes on to
    // bar 3. The ties into bar 3 stay, and no tie of bar 2 is left.
    let expected = Song {
        grid: vec![1, 3],
        form: vec![1, 1, 3],
        ties: vec![tie(11, 31), tie(51, 53), tie(61, 63)],
        ..Song::whole()
    };
    assert_same_music(&committed.after, &expected.project());
    assert_eq!(
        committed.results,
        [CommandResult::MeasureDeleted { measure: bar(2) }]
    );
    // The clarinet had no music in bar 2. The inner voice had only its
    // ornament on beat two.
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 2),
            span(slot(TREBLE, 2), 2, r(1, 1), r(1, 1)),
            whole_bar(slot(BASS, 1), 2),
        ]
    );
    assert_eq!(committed.placement, [PlacementChange::Form]);
    assert_eq!(committed.diagnostics, []);

    let (reads, writes) = facts(&song, vec![delete_bar(2)]);
    assert!(reads.contains(&Dependency::Document));
    assert_eq!(
        writes,
        HashSet::from([
            cell(slot(TREBLE, 1), 2),
            cell(slot(TREBLE, 2), 2),
            cell(slot(BASS, 1), 2),
            tie_between(slot(TREBLE, 1), 1, 2),
            tie_between(slot(TREBLE, 1), 2, 2),
            tie_between(slot(TREBLE, 1), 2, 1),
            tie_between(slot(BASS, 1), 1, 2),
            Dependency::StaffMarkings(staff_id(TREBLE)),
            Dependency::StaffMarkings(staff_id(BASS)),
            Dependency::StaffMarkings(staff_id(REED)),
            Dependency::Grid,
            Dependency::Form,
        ])
    );
}

#[test]
fn a_voice_whose_only_note_was_in_the_deleted_bar_keeps_its_ornament() {
    let song = Song::whole().project();
    let committed = commit(&song, vec![delete_bar(1)]);

    // Every tie but the one inside bar 2 had an end in bar 1.
    let expected = Song {
        grid: vec![2, 3],
        form: vec![2, 3],
        ties: vec![tie(21, 22)],
        ..Song::whole()
    };
    assert_same_music(&committed.after, &expected.project());
    let score = committed.after.score().unwrap();
    let inner = score.voice(slot(TREBLE, 2)).unwrap();
    assert_eq!(inner.events(), []);
    assert_eq!(inner.grace_events().len(), 1);
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 1),
            span(slot(TREBLE, 2), 1, r(0, 1), r(1, 1)),
            whole_bar(slot(BASS, 1), 1),
            whole_bar(slot(REED, 1), 1),
        ]
    );
}

#[test]
fn a_deleted_part_writes_the_markings_of_each_staff_that_had_some() {
    const ORGAN: [u128; 4] = [0x3_0011, 0x3_0012, 0x3_0013, 0x3_0014];
    let marked = [
        Markings {
            clefs: vec![ClefChange::new(at(1, 0, 1), Clef::Alto)],
            ..Markings::default()
        },
        Markings {
            keys: vec![KeyChange::new(bar(1), key(1))],
            ..Markings::default()
        },
        Markings {
            dynamics: vec![DynamicMark::staff(at(1, 0, 1), Dynamic::P)],
            ..Markings::default()
        },
        // Nothing is written on the last staff.
        Markings::default(),
    ];
    let staves = ORGAN
        .into_iter()
        .zip(marked)
        .map(|(id, markings)| staff(id, vec![voice(1, vec![], vec![])], markings));
    let organ = Part::new(part_id(PIANO), InstrumentAssignment::piano(), staves).unwrap();
    let start = project(Timeline::new(plain_bars(1)).unwrap(), vec![organ], vec![]);

    let (_, writes) = facts(&start, vec![delete_piano()]);
    assert_eq!(
        writes,
        HashSet::from([
            Dependency::StaffMarkings(staff_id(ORGAN[0])),
            Dependency::StaffMarkings(staff_id(ORGAN[1])),
            Dependency::StaffMarkings(staff_id(ORGAN[2])),
            Dependency::Instrument(part_id(PIANO)),
            Dependency::ScoreStructure,
        ])
    );
}

#[test]
fn a_deleted_staff_leaves_the_other_hand_and_the_other_part_alone() {
    let song = Song::whole().project();
    let committed = commit(&song, vec![delete_right_hand()]);

    let expected = Song {
        right_hand: false,
        ties: vec![tie(51, 52), tie(51, 53), tie(61, 63)],
        ..Song::whole()
    };
    assert_same_music(&committed.after, &expected.project());
    assert_eq!(
        committed.results,
        [CommandResult::StaffDeleted {
            part: part_id(PIANO),
            staff: staff_id(TREBLE),
        }]
    );
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 1),
            whole_bar(slot(TREBLE, 1), 2),
            whole_bar(slot(TREBLE, 1), 3),
            span(slot(TREBLE, 2), 1, r(0, 1), r(1, 1)),
            span(slot(TREBLE, 2), 2, r(1, 1), r(1, 1)),
        ]
    );
    assert_eq!(committed.placement, []);

    let (reads, writes) = facts(&song, vec![delete_right_hand()]);
    assert!(reads.contains(&Dependency::Document));
    assert_eq!(
        writes,
        HashSet::from([
            cell(slot(TREBLE, 1), 1),
            cell(slot(TREBLE, 1), 2),
            cell(slot(TREBLE, 1), 3),
            cell(slot(TREBLE, 2), 1),
            cell(slot(TREBLE, 2), 2),
            tie_between(slot(TREBLE, 1), 1, 2),
            tie_between(slot(TREBLE, 1), 2, 2),
            tie_between(slot(TREBLE, 1), 2, 1),
            tie_between(slot(TREBLE, 1), 1, 3),
            Dependency::StaffMarkings(staff_id(TREBLE)),
            Dependency::PartStructure(part_id(PIANO)),
            Dependency::ScoreStructure,
        ])
    );
}

#[test]
fn a_deleted_part_takes_both_hands_and_all_their_ties_along() {
    let song = Song::whole().project();
    let committed = commit(&song, vec![delete_piano()]);

    let expected = Song {
        right_hand: false,
        left_hand: false,
        ties: vec![tie(61, 63)],
        ..Song::whole()
    };
    assert_same_music(&committed.after, &expected.project());
    assert_eq!(
        committed.results,
        [CommandResult::PartDeleted {
            part: part_id(PIANO),
        }]
    );
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 1),
            whole_bar(slot(TREBLE, 1), 2),
            whole_bar(slot(TREBLE, 1), 3),
            span(slot(TREBLE, 2), 1, r(0, 1), r(1, 1)),
            span(slot(TREBLE, 2), 2, r(1, 1), r(1, 1)),
            whole_bar(slot(BASS, 1), 1),
            whole_bar(slot(BASS, 1), 2),
            whole_bar(slot(BASS, 1), 3),
        ]
    );
    assert_eq!(committed.placement, []);

    let (reads, writes) = facts(&song, vec![delete_piano()]);
    assert!(reads.contains(&Dependency::Document));
    assert_eq!(
        writes,
        HashSet::from([
            cell(slot(TREBLE, 1), 1),
            cell(slot(TREBLE, 1), 2),
            cell(slot(TREBLE, 1), 3),
            cell(slot(TREBLE, 2), 1),
            cell(slot(TREBLE, 2), 2),
            cell(slot(BASS, 1), 1),
            cell(slot(BASS, 1), 2),
            cell(slot(BASS, 1), 3),
            tie_between(slot(TREBLE, 1), 1, 2),
            tie_between(slot(TREBLE, 1), 2, 2),
            tie_between(slot(TREBLE, 1), 2, 1),
            tie_between(slot(TREBLE, 1), 1, 3),
            tie_between(slot(BASS, 1), 1, 2),
            tie_between(slot(BASS, 1), 1, 3),
            Dependency::StaffMarkings(staff_id(TREBLE)),
            Dependency::StaffMarkings(staff_id(BASS)),
            Dependency::Instrument(part_id(PIANO)),
            Dependency::ScoreStructure,
        ])
    );
}

#[test]
fn music_entered_earlier_in_the_batch_leaves_with_its_staff_or_part() {
    let song = Song::whole().project();
    let g4_half = |position| Command::InsertNote {
        voice: slot(TREBLE, 2),
        position,
        value: written(NoteValue::Half),
        input: NoteInput::Pitched {
            written: pitch(Step::G, 4),
        },
    };
    let ornament = Command::InsertGraceNote {
        voice: slot(TREBLE, 2),
        position: at(3, 0, 1),
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input: NoteInput::Pitched {
            written: pitch(Step::A, 4),
        },
    };
    let changed = Command::ChangeDuration {
        event: EventRef::Existing(event_id(71)),
        value: written(NoteValue::Half),
    };
    // The inner voice holds a G4 through bar 3, with an ornament.
    let entered = [
        g4_half(at(3, 0, 1)),
        g4_half(at(3, 2, 1)),
        Command::AddTie {
            from: NoteRef::Inserted(0),
            to: NoteRef::Inserted(1),
        },
        ornament,
        changed,
    ];
    let without_right_hand = Song {
        right_hand: false,
        ties: vec![tie(51, 52), tie(51, 53), tie(61, 63)],
        ..Song::whole()
    };
    let without_piano = Song {
        right_hand: false,
        left_hand: false,
        ties: vec![tie(61, 63)],
        ..Song::whole()
    };
    let left_hand = [1, 2, 3].map(|measure| whole_bar(slot(BASS, 1), measure));
    for (deletion, expected, also_changed) in [
        (delete_right_hand(), without_right_hand, vec![]),
        (delete_piano(), without_piano, left_hand.to_vec()),
    ] {
        let mut batch = entered.to_vec();
        batch.push(deletion);
        let committed = commit(&song, batch);

        // The same song as after the deletion alone.
        assert_same_music(&committed.after, &expected.project());
        assert_eq!(committed.results.len(), 6);
        // The batch touched bar 1 of the inner voice first. What it
        // entered in bar 3 was never part of the song.
        let mut region = vec![
            span(slot(TREBLE, 2), 1, r(0, 1), r(1, 1)),
            whole_bar(slot(TREBLE, 1), 1),
            whole_bar(slot(TREBLE, 1), 2),
            whole_bar(slot(TREBLE, 1), 3),
            span(slot(TREBLE, 2), 2, r(1, 1), r(1, 1)),
        ];
        region.extend(also_changed);
        assert_eq!(committed.region, region);
    }
}

#[test]
fn later_commands_of_the_batch_reach_the_music_that_stays() {
    let song = Song::whole().project();
    // The left hand moves up to the place of the deleted right hand.
    let committed = commit(
        &song,
        vec![
            touch_clarinet(),
            delete_right_hand(),
            Command::DeleteNote { note: note_id(52) },
            Command::SetDynamic {
                staff: staff_id(BASS),
                position: at(3, 0, 1),
                voice: Some(voice_number(1)),
                dynamic: Dynamic::Ff,
            },
        ],
    );
    let score = committed.after.score().unwrap();
    let piano = score.part(part_id(PIANO)).unwrap();
    assert_eq!(piano.staves().len(), 1);
    assert_eq!(
        piano.staves()[0].dynamics(),
        [
            DynamicMark::staff(at(2, 0, 1), Dynamic::Pp),
            DynamicMark::voice(at(3, 0, 1), voice_number(1), Dynamic::Ff),
        ]
    );
    let c3 = pitch(Step::C, 3);
    assert_eq!(
        piano.staves()[0].voices()[0].events(),
        [
            tone(51, at(1, 0, 1), NoteValue::Whole, c3),
            tone(53, at(3, 0, 1), NoteValue::Whole, c3),
        ]
    );
    let left = [tie(51, 53), tie(61, 63)];
    assert_eq!(ties_of(&committed.after), left.into());

    // The clarinet moves up to the place of the deleted piano.
    let committed = commit(
        &song,
        vec![
            touch_clarinet(),
            delete_piano(),
            Command::DeleteNote { note: note_id(63) },
            Command::RemoveWrittenKey {
                staff: staff_id(REED),
                measure: bar(2),
            },
        ],
    );
    let score = committed.after.score().unwrap();
    assert_eq!(score.parts().len(), 1);
    assert_eq!(score.parts()[0].id(), part_id(CLARINET));
    let reed = &score.parts()[0].staves()[0];
    assert_eq!(reed.key_changes(), []);
    assert_eq!(
        reed.voices()[0].events(),
        [tone(61, at(1, 0, 1), NoteValue::Whole, pitch(Step::C, 4))]
    );
    assert_eq!(score.ties(), []);

    // Bar 3 becomes the second bar of the grid.
    let committed = commit(
        &song,
        vec![
            touch_clarinet(),
            delete_bar(2),
            Command::DeleteNote { note: note_id(31) },
            Command::DeleteNote { note: note_id(104) },
        ],
    );
    let score = committed.after.score().unwrap();
    let melody = score.voice(slot(TREBLE, 1)).unwrap();
    assert_eq!(
        melody.events(),
        [tone(11, at(1, 0, 1), NoteValue::Whole, c5())]
    );
    assert_eq!(melody.grace_events(), []);
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 2),
            span(slot(TREBLE, 2), 2, r(1, 1), r(1, 1)),
            whole_bar(slot(BASS, 1), 2),
            whole_bar(slot(TREBLE, 1), 3),
        ]
    );
}

#[test]
fn deleted_music_cannot_be_named_later_in_the_batch() {
    let song = Song::whole().project();
    let delete_note = |note| Command::DeleteNote {
        note: note_id(note),
    };
    let delete_event = |event| Command::DeleteEvent {
        event: EventRef::Existing(event_id(event)),
    };
    let delete_grace = |grace| Command::DeleteGraceEvent {
        grace: grace_id(grace),
    };
    let rest = |voice, position| Command::InsertRest {
        voice,
        position,
        value: written(NoteValue::Quarter),
    };
    let clef = |staff| Command::SetClef {
        staff: staff_id(staff),
        position: at(1, 0, 1),
        clef: Clef::Alto,
    };
    let cases = [
        (
            delete_bar(2),
            vec![
                (delete_note(22), Rejection::UnknownNote(note_id(22))),
                (delete_event(21), Rejection::UnknownEvent(event_id(21))),
                (delete_grace(7), Rejection::UnknownGraceEvent(grace_id(7))),
                (
                    rest(slot(REED, 1), at(2, 0, 1)),
                    Rejection::UnknownMeasure(bar(2)),
                ),
                (delete_bar(2), Rejection::UnknownMeasure(bar(2))),
            ],
        ),
        (
            delete_right_hand(),
            vec![
                (delete_note(11), Rejection::UnknownNote(note_id(11))),
                (delete_event(71), Rejection::UnknownEvent(event_id(71))),
                (delete_grace(3), Rejection::UnknownGraceEvent(grace_id(3))),
                (
                    rest(slot(TREBLE, 2), at(3, 0, 1)),
                    Rejection::UnknownVoice(slot(TREBLE, 2)),
                ),
                (clef(TREBLE), Rejection::UnknownStaff(staff_id(TREBLE))),
                (
                    delete_right_hand(),
                    Rejection::UnknownStaff(staff_id(TREBLE)),
                ),
            ],
        ),
        (
            delete_piano(),
            vec![
                (delete_note(53), Rejection::UnknownNote(note_id(53))),
                (clef(BASS), Rejection::UnknownStaff(staff_id(BASS))),
                (delete_piano(), Rejection::UnknownPart(part_id(PIANO))),
            ],
        ),
    ];
    for (deletion, attempts) in cases {
        for (attempt, reason) in attempts {
            // The batch has already looked a note up before the deletion.
            let batch = vec![touch_clarinet(), deletion.clone(), attempt];
            refused(&song, batch, 2, reason);
        }
    }
}

#[test]
fn a_deleted_chord_unties_each_of_its_notes() {
    let song = Song::whole().project();
    let committed = commit(
        &song,
        vec![Command::DeleteEvent {
            event: EventRef::Existing(event_id(21)),
        }],
    );
    assert_eq!(
        committed.results,
        [CommandResult::EventDeleted {
            event: event_id(21),
            notes: vec![note_id(21), note_id(121)],
        }]
    );
    let left = [
        tie(22, 11),
        tie(11, 31),
        tie(51, 52),
        tie(51, 53),
        tie(61, 63),
    ];
    assert_eq!(ties_of(&committed.after), left.into());
    // The ornament on beat three stays, so only the chord's time changed.
    assert_eq!(
        committed.region,
        [span(slot(TREBLE, 1), 2, r(0, 1), r(2, 1))]
    );
}
