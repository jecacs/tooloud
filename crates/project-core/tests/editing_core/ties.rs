//! A tie joins two ordinary notes of one voice and one pitch that touch, and
//! each occurrence of a note continues into at most one other.

use super::*;

/// E4 on the open first string, or at the fifth fret of the second.
fn e4() -> SpelledPitch {
    pitch(Step::E, 4)
}

/// A guitar that repeats E4 over a repeated bar 1 with endings in bars 2
/// and 3, and a snare beside it.
///
/// Bar 1 holds two quarters and an E4 on two strings at once. Bar 2 opens
/// with the same pair of stops. In bar 3 two quarters stand apart.
fn song(ties: Vec<Tie>) -> Project {
    let (quarter, half) = (NoteValue::Quarter, NoteValue::Half);
    let melody = vec![
        stopped(11, at(1, 0, 1), quarter, &[(11, e4(), 1, 0)]),
        stopped(12, at(1, 1, 1), quarter, &[(12, e4(), 1, 0)]),
        stopped(
            13,
            at(1, 2, 1),
            half,
            &[(13, e4(), 1, 0), (113, e4(), 2, 5)],
        ),
        stopped(
            21,
            at(2, 0, 1),
            quarter,
            &[(21, e4(), 1, 0), (121, e4(), 2, 5)],
        ),
        stopped(22, at(2, 1, 1), quarter, &[(22, e4(), 1, 0)]),
        stopped(23, at(2, 2, 1), half, &[(23, pitch(Step::F, 4), 1, 1)]),
        stopped(31, at(3, 0, 1), quarter, &[(31, e4(), 1, 0)]),
        stopped(32, at(3, 3, 1), quarter, &[(32, e4(), 1, 0)]),
    ];
    let ornament = GraceEvent::new(
        grace_id(1),
        at(1, 1, 1),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        Note::fretted(note_id(101), e4(), fingering(1, 0)),
    )
    .unwrap();
    let second = vec![stopped(71, at(1, 1, 1), quarter, &[(71, e4(), 2, 5)])];
    let guitar = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![voice(1, melody, vec![ornament]), voice(2, second, vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let hits = vec![
        hit(81, at(1, 0, 1), sound_id(SNARE)),
        hit(82, at(1, 1, 1), sound_id(SNARE)),
    ];
    let drums = Part::new(
        part_id(DRUMS),
        drum_kit(),
        [staff(
            KIT,
            vec![voice(1, hits, vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let timeline = Timeline::new(plain_bars(3))
        .unwrap()
        .with_form([1, 2, 1, 3].map(bar))
        .unwrap();
    project(timeline, vec![guitar, drums], ties)
}

/// Bar 1 is one sound that holds over the bar line into bar 2.
fn held() -> Vec<Tie> {
    vec![tie(11, 12), tie(12, 13), tie(13, 21), tie(21, 22)]
}

fn add(from: u128, to: u128) -> Command {
    Command::AddTie {
        from: NoteRef::Existing(note_id(from)),
        to: NoteRef::Existing(note_id(to)),
    }
}

fn remove(from: u128, to: u128) -> Command {
    Command::RemoveTie {
        from: note_id(from),
        to: note_id(to),
    }
}

#[track_caller]
fn refused_tie(project: &Project, from: u128, to: u128, error: StructureError) {
    let reason = Rejection::InvalidTie(Box::new(error));
    refused(project, vec![add(from, to)], 0, reason);
}

fn e4_half(position: MeasurePosition) -> Command {
    Command::InsertNote {
        voice: slot(NECK, 1),
        position,
        value: written(NoteValue::Half),
        input: NoteInput::Fret {
            fingering: fingering(1, 0),
            key: key(0),
        },
    }
}

#[test]
fn a_tie_joins_two_notes_of_one_voice_and_one_pitch() {
    let song = song(held());
    let note = note_id;
    refused_tie(&song, 11, 11, StructureError::SelfTie(note(11)));
    refused_tie(
        &song,
        11,
        71,
        StructureError::CrossVoiceTie {
            from: note(11),
            to: note(71),
        },
    );
    refused_tie(
        &song,
        22,
        23,
        StructureError::TiePitchMismatch {
            from: note(22),
            to: note(23),
        },
    );
    // Two snare hits follow each other but hold no pitch.
    refused_tie(
        &song,
        81,
        82,
        StructureError::PercussionTie {
            from: note(81),
            to: note(82),
        },
    );
}

#[test]
fn a_tie_needs_notes_that_touch_in_playing_order() {
    let song = song(held());
    let apart = |from, to| StructureError::InvalidTieAdjacency {
        from: note_id(from),
        to: note_id(to),
    };
    // Two beats of silence lie between the quarters of bar 3.
    refused_tie(&song, 31, 32, apart(31, 32));
    // Backwards.
    refused_tie(&song, 12, 11, apart(12, 11));
    // The form never goes from bar 3 to bar 2.
    refused_tie(&song, 32, 21, apart(32, 21));
}

#[test]
fn the_same_tie_is_entered_only_once() {
    refused_tie(
        &song(held()),
        11,
        12,
        StructureError::DuplicateTie {
            from: note_id(11),
            to: note_id(12),
        },
    );
}

#[test]
fn a_note_continues_into_one_note_of_a_bar_and_from_one_note_of_a_bar() {
    let song = song(held());
    let ambiguous = |from, to| StructureError::AmbiguousTie {
        from: note_id(from),
        to: note_id(to),
    };
    // Inside bar 1, the second quarter already holds into the first
    // string of the double stop.
    refused_tie(&song, 12, 113, ambiguous(12, 113));
    // Inside bar 2, the second quarter already continues the first
    // string.
    refused_tie(&song, 121, 22, ambiguous(121, 22));
    // The same two cases across the bar line from bar 1 to bar 2.
    refused_tie(&song, 13, 121, ambiguous(13, 121));
    refused_tie(&song, 113, 21, ambiguous(113, 21));
    // Each string of the double stop may hold on its own.
    let mut expected = held();
    expected.push(tie(113, 121));
    let committed = commit(&song, vec![add(113, 121)]);
    assert_same_music(&committed.after, &self::song(expected));
}

#[test]
fn one_note_holds_into_the_first_and_the_second_ending() {
    let committed = commit(&song(held()), vec![add(13, 31)]);
    let mut expected = held();
    expected.push(tie(13, 31));
    assert_same_music(&committed.after, &song(expected));
    assert_eq!(
        committed.results,
        [CommandResult::TieAdded {
            from: note_id(13),
            to: note_id(31),
        }]
    );
    assert_eq!(committed.region, []);

    let pass = |measure, pass| Occurrence::new(bar(measure), pass).unwrap();
    let after = &committed.after;
    assert_eq!(
        after.tie_destination(note_id(13), pass(1, 1)),
        Some((note_id(21), pass(2, 1)))
    );
    assert_eq!(
        after.tie_destination(note_id(13), pass(1, 2)),
        Some((note_id(31), pass(3, 1)))
    );
}

#[test]
fn one_note_continues_the_last_note_of_two_different_bars() {
    // Bar 3 follows bar 1 on its first pass and bar 2 on its second.
    let whole = |id, measure| {
        let stop = [(id, e4(), 1, 0)];
        stopped(id, at(measure, 0, 1), NoteValue::Whole, &stop)
    };
    let refrain = |ties| {
        let held = vec![whole(11, 1), whole(21, 2), whole(31, 3)];
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let staff = staff(NECK, vec![voice(1, held, vec![])], Markings::default());
        let part = Part::new(part_id(GUITAR), guitar, [staff]).unwrap();
        let timeline = Timeline::new(plain_bars(3))
            .unwrap()
            .with_form([1, 3, 2, 3].map(bar))
            .unwrap();
        project(timeline, vec![part], ties)
    };
    let committed = commit(&refrain(vec![tie(11, 31)]), vec![add(21, 31)]);
    let expected = refrain(vec![tie(11, 31), tie(21, 31)]);
    assert_same_music(&committed.after, &expected);
}

#[test]
fn a_grace_note_or_an_unknown_note_cannot_be_tied() {
    let song = song(held());
    let unknown = |note| StructureError::UnknownTieNote(note_id(note));
    refused_tie(&song, 101, 12, unknown(101));
    refused_tie(&song, 11, 101, unknown(101));
    refused_tie(&song, 999, 12, unknown(999));
    refused_tie(&song, 11, 999, unknown(999));
    // A note that an earlier command of the batch deleted is unknown too.
    refused(
        &song,
        vec![Command::DeleteNote { note: note_id(31) }, add(13, 31)],
        1,
        Rejection::InvalidTie(Box::new(unknown(31))),
    );
}

#[test]
fn a_tie_can_name_notes_by_the_commands_that_inserted_them() {
    // A half note fills the gap of bar 3 on two strings. The first
    // quarter holds into the second string, and the first string holds
    // into the last quarter.
    let committed = commit(
        &song(vec![]),
        vec![
            e4_half(at(3, 1, 1)),
            Command::AddChordTone {
                event: EventRef::Inserted(0),
                input: NoteInput::Fret {
                    fingering: fingering(2, 5),
                    key: key(0),
                },
            },
            Command::AddTie {
                from: NoteRef::Existing(note_id(31)),
                to: NoteRef::Inserted(1),
            },
            Command::AddTie {
                from: NoteRef::Inserted(0),
                to: NoteRef::Existing(note_id(32)),
            },
        ],
    );
    let (event, first) = inserted_note(&committed.results[0]);
    let CommandResult::ChordToneAdded {
        event: same,
        note: second,
    } = committed.results[1]
    else {
        panic!("expected a chord tone, got {:?}", committed.results[1]);
    };
    assert_eq!(same, event);
    assert_eq!(
        committed.results[2..],
        [
            CommandResult::TieAdded {
                from: note_id(31),
                to: second,
            },
            CommandResult::TieAdded {
                from: first,
                to: note_id(32),
            },
        ]
    );
    let ties: HashSet<Tie> = committed
        .after
        .score()
        .unwrap()
        .ties()
        .iter()
        .copied()
        .collect();
    assert_eq!(
        ties,
        HashSet::from([Tie::new(note_id(31), second), Tie::new(first, note_id(32)),])
    );
}

#[test]
fn a_tie_cannot_name_a_command_that_inserted_no_note_before_it() {
    let song = song(vec![]);
    let into_last = |command| Command::AddTie {
        from: NoteRef::Inserted(command),
        to: NoteRef::Existing(note_id(32)),
    };
    let rest = Command::InsertRest {
        voice: slot(NECK, 1),
        position: at(3, 1, 1),
        value: written(NoteValue::Half),
    };
    let ornament = Command::InsertGraceNote {
        voice: slot(NECK, 1),
        position: at(3, 3, 1),
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input: NoteInput::Fret {
            fingering: fingering(1, 0),
            key: key(0),
        },
    };
    refused(
        &song,
        vec![rest, into_last(0)],
        1,
        Rejection::NotInsertedNote(0),
    );
    refused(
        &song,
        vec![ornament, into_last(0)],
        1,
        Rejection::NotInsertedNote(0),
    );
    // The tie names itself, then a command after it.
    refused(&song, vec![into_last(0)], 0, Rejection::NotInsertedNote(0));
    refused(
        &song,
        vec![into_last(1), e4_half(at(3, 1, 1))],
        0,
        Rejection::NotInsertedNote(1),
    );
}

#[test]
fn a_note_of_the_same_batch_has_no_identity_to_tie_yet() {
    let song = song(vec![]);
    let insert = e4_half(at(3, 1, 1));
    // The same batch on the same project receives the same identities.
    let control = commit(&song, vec![insert.clone()]);
    let (_, new) = inserted_note(&control.results[0]);

    let named = |from, to| Command::AddTie {
        from: NoteRef::Existing(from),
        to: NoteRef::Existing(to),
    };
    for attempt in [named(new, note_id(32)), named(note_id(31), new)] {
        refused(
            &song,
            vec![insert.clone(), attempt],
            1,
            Rejection::UnknownNote(new),
        );
    }
    refused(
        &song,
        vec![
            insert.clone(),
            Command::AddTie {
                from: NoteRef::Existing(note_id(31)),
                to: NoteRef::Inserted(0),
            },
            Command::RemoveTie {
                from: note_id(31),
                to: new,
            },
        ],
        2,
        Rejection::UnknownTie {
            from: note_id(31),
            to: new,
        },
    );
}

#[test]
fn only_a_tie_of_the_score_can_be_removed() {
    let song = song(held());
    let unknown = |from, to| Rejection::UnknownTie {
        from: note_id(from),
        to: note_id(to),
    };
    // These two notes are tied the other way round.
    refused(&song, vec![remove(12, 11)], 0, unknown(12, 11));
    // These two could be tied but are not.
    refused(&song, vec![remove(13, 31)], 0, unknown(13, 31));
    refused(
        &song,
        vec![remove(11, 12), remove(11, 12)],
        1,
        unknown(11, 12),
    );
}

#[test]
fn a_removed_tie_makes_room_for_another() {
    // The hold over the bar line moves from the first to the second
    // string of bar 2.
    let committed = commit(&song(held()), vec![remove(13, 21), add(13, 121)]);
    let expected = song(vec![tie(11, 12), tie(12, 13), tie(13, 121), tie(21, 22)]);
    assert_same_music(&committed.after, &expected);
    assert_eq!(
        committed.results,
        [
            CommandResult::TieRemoved {
                from: note_id(13),
                to: note_id(21),
            },
            CommandResult::TieAdded {
                from: note_id(13),
                to: note_id(121),
            },
        ]
    );
    assert_eq!(committed.region, []);
}

#[test]
fn a_tie_edit_depends_on_both_bars_that_it_joins() {
    let song = song(held());
    for (tie_edit, to) in [(add(13, 31), 3), (remove(13, 21), 2)] {
        let (reads, writes) = facts(&song, vec![tie_edit]);
        assert_eq!(
            reads,
            HashSet::from([
                cell(slot(NECK, 1), 1),
                cell(slot(NECK, 2), 1),
                cell(slot(NECK, 1), to),
                cell(slot(NECK, 2), to),
                tie_between(slot(NECK, 1), 1, to),
                Dependency::StaffMarkings(staff_id(NECK)),
                Dependency::Instrument(part_id(GUITAR)),
                Dependency::Grid,
                Dependency::Form,
            ])
        );
        // The notes stay as they are. Only the tie is written.
        assert_eq!(writes, HashSet::from([tie_between(slot(NECK, 1), 1, to)]));
    }
}

#[test]
fn both_ends_of_a_tie_change_in_one_batch_or_not_at_all() {
    let song = song(vec![tie(11, 12)]);
    let raise = |note| Command::ChangeFret {
        note: note_id(note),
        fingering: fingering(1, 1),
        key: key(0),
    };
    let shorten = Command::ChangeDuration {
        event: EventRef::Existing(event_id(11)),
        value: written(NoteValue::Eighth),
    };
    let (from, to) = (note_id(11), note_id(12));
    // A later command could still move the other end, so only the finished
    // batch shows a broken tie. The refusal names the tie and no command.
    for (command, broken) in [
        (raise(11), StructureError::TiePitchMismatch { from, to }),
        (raise(12), StructureError::TiePitchMismatch { from, to }),
        (shorten, StructureError::InvalidTieAdjacency { from, to }),
    ] {
        for action in [edit(vec![command.clone()]), propose(vec![command])] {
            let mut service = open(&song);
            let refusal = submit(&mut service, 1, action);
            assert_eq!(refusal, Err(CommandError::Invalid(broken)));
            assert_eq!(service.snapshot(), &song);
            assert_eq!(service.revision(), Revision::INITIAL);
            assert_eq!(service.undo_stack().len(), 0);
        }
    }

    // Both ends move from E4 to F4, and the tie stays.
    let committed = commit(&song, vec![raise(11), raise(12)]);
    let after = &committed.after;
    for note in [from, to] {
        assert_eq!(after.describe_note(note).unwrap().midi(), Some(65));
    }
    assert_eq!(after.score().unwrap().ties(), [tie(11, 12)]);
}

#[test]
fn a_score_takes_only_so_many_ties() {
    // The 64 natural notes from C0 to C9 as a chord on each of 1,026 beats.
    // Tied all the way they would have 1,025 times 64 ties, which is 64 more
    // than fit. A second voice repeats C4 in bar 1.
    let steps = [
        Step::C,
        Step::D,
        Step::E,
        Step::F,
        Step::G,
        Step::A,
        Step::B,
    ];
    let naturals: Vec<SpelledPitch> = (0..=8)
        .flat_map(|octave| steps.map(|step| pitch(step, octave)))
        .chain([pitch(Step::C, 9)])
        .collect();
    let number = |beat: u128, tone: u128| beat * 64 + tone + 1;
    let events = (0..1_026_u128).map(|beat| {
        let position = at(beat / 4 + 1, i64::try_from(beat % 4).unwrap(), 1);
        let tones: Vec<_> = (0..)
            .zip(&naturals)
            .map(|(tone, &sounding)| (number(beat, tone), sounding))
            .collect();
        chord(beat + 1, position, NoteValue::Quarter, &tones)
    });
    let events: Vec<Event> = events.collect();
    let continues = |tie: u128| (number(tie / 64, tie % 64), number(tie / 64 + 1, tie % 64));
    let held = |count: u128| {
        let ties = (0..count).map(|number| {
            let (from, to) = continues(number);
            tie(from, to)
        });
        let c4 = pitch(Step::C, 4);
        let second = [(2_001, 70_001, 0), (2_002, 70_002, 2)].map(|(event, note, onset)| {
            chord(event, at(1, onset, 1), NoteValue::Half, &[(note, c4)])
        });
        let right = staff(
            TREBLE,
            vec![
                voice(1, events.clone(), vec![]),
                voice(2, second.into(), vec![]),
            ],
            Markings::default(),
        );
        let piano = Part::new(part_id(PIANO), InstrumentAssignment::piano(), [right]).unwrap();
        let timeline = Timeline::new(plain_bars(257)).unwrap();
        project(timeline, vec![piano], ties.collect())
    };

    let count = |project: &Project| project.score().unwrap().ties().len();

    let almost = held(65_535);
    let (from, to) = continues(65_535);
    let committed = commit(&almost, vec![add(from, to)]);
    assert_eq!(count(&committed.after), 65_536);
    // The last two places take a reviewed tie and one by hand, and the last
    // one only the tie by hand.
    let manual = add(70_001, 70_002);
    let both = beside(&held(65_534), add(from, to), manual.clone());
    assert_eq!(both.as_ref().map(count), Some(65_536));
    assert!(beside(&almost, add(from, to), manual).is_none());

    let full = held(65_536);
    let (from, to) = continues(65_536);
    refused_tie(&full, from, to, StructureError::TooManyTies);
    // A tie that leaves makes room for another one.
    let (first, second) = continues(0);
    let committed = commit(&full, vec![remove(first, second), add(from, to)]);
    assert_eq!(count(&committed.after), 65_536);
}
