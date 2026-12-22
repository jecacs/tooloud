//! Edits of single notes, chords and rests: what each one depends on, what it
//! reports, and what the rest of its batch can still name.

use super::*;

fn e4() -> SpelledPitch {
    pitch(Step::E, 4)
}

fn b3() -> SpelledPitch {
    pitch(Step::B, 3)
}

/// A guitar in two voices beside drums. The upper voice plays the open
/// first two strings, then the open third, and leaves beats 3 and 4 free.
fn duet() -> Project {
    let quarter = NoteValue::Quarter;
    let upper = vec![
        stopped(1, at(1, 0, 1), quarter, &[(1, e4(), 1, 0), (2, b3(), 2, 0)]),
        stopped(3, at(1, 1, 1), quarter, &[(3, pitch(Step::G, 3), 3, 0)]),
    ];
    let lower = vec![stopped(
        5,
        at(1, 0, 1),
        NoteValue::Half,
        &[(5, pitch(Step::E, 2), 6, 0)],
    )];
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let neck = staff(
        NECK,
        vec![voice(1, upper, vec![]), voice(2, lower, vec![])],
        Markings::default(),
    );
    let hits = vec![hit(81, at(1, 0, 1), sound_id(SNARE))];
    let kit = staff(KIT, vec![voice(1, hits, vec![])], Markings::default());
    let parts = vec![
        Part::new(part_id(GUITAR), guitar, [neck]).unwrap(),
        Part::new(part_id(DRUMS), drum_kit(), [kit]).unwrap(),
    ];
    project(Timeline::new(plain_bars(2)).unwrap(), parts, vec![])
}

fn open_string(string: u8) -> NoteInput {
    NoteInput::Fret {
        fingering: fingering(string, 0),
        key: key(0),
    }
}

/// Enters an open string of the upper voice as a quarter note.
fn insert(position: MeasurePosition, string: u8) -> Command {
    Command::InsertNote {
        voice: slot(NECK, 1),
        position,
        value: written(NoteValue::Quarter),
        input: open_string(string),
    }
}

fn resize_event(event: EventRef, value: NoteValue) -> Command {
    Command::ChangeDuration {
        event,
        value: written(value),
    }
}

fn existing(event: u128) -> EventRef {
    EventRef::Existing(event_id(event))
}

fn delete(note: u128) -> Command {
    Command::DeleteNote {
        note: note_id(note),
    }
}

fn delete_event(event: u128) -> Command {
    Command::DeleteEvent {
        event: existing(event),
    }
}

#[test]
fn each_edit_depends_on_its_bar_in_every_voice_of_the_part() {
    let start = duet();
    let guitar_edits = [
        insert(at(1, 2, 1), 1),
        Command::InsertRest {
            voice: slot(NECK, 1),
            position: at(1, 2, 1),
            value: written(NoteValue::Quarter),
        },
        Command::AddChordTone {
            event: existing(3),
            input: open_string(1),
        },
        Command::ChangeFret {
            note: note_id(3),
            fingering: fingering(3, 2),
            key: key(0),
        },
        // A guitar sounds an octave below what is written.
        Command::ChangeWrittenPitch {
            note: note_id(3),
            written: pitch(Step::A, 4),
            string: None,
        },
        Command::ChangeAccidental {
            note: note_id(3),
            alteration: Alteration::Sharp,
            string: None,
        },
        resize_event(existing(3), NoteValue::Eighth),
        delete_event(3),
        delete(1),
        delete(3),
    ];
    for guitar_edit in guitar_edits {
        let (reads, writes) = facts(&start, vec![guitar_edit.clone()]);
        assert_eq!(
            reads,
            HashSet::from([
                cell(slot(NECK, 1), 1),
                cell(slot(NECK, 2), 1),
                Dependency::StaffMarkings(staff_id(NECK)),
                Dependency::Instrument(part_id(GUITAR)),
                Dependency::Grid,
                Dependency::Form,
            ]),
            "{guitar_edit:?}"
        );
        assert_eq!(writes, HashSet::from([cell(slot(NECK, 1), 1)]));

        // Work in the lower voice outdates the proposal.
        let mut service = open(&start);
        let proposal = proposed(&accept(&mut service, 1, propose(vec![guitar_edit])));
        let lower_voice = resize_event(existing(5), NoteValue::Quarter);
        accept(&mut service, 2, edit(vec![lower_voice]));
        assert_eq!(
            approve(&mut service, 3, proposal),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![cell(slot(NECK, 2), 1)],
            })
        );
    }

    let other_drum = Command::ChangePercussionSound {
        note: note_id(81),
        sound: sound_id(KICK),
    };
    let (reads, writes) = facts(&start, vec![other_drum]);
    assert_eq!(
        reads,
        HashSet::from([
            cell(slot(KIT, 1), 1),
            Dependency::StaffMarkings(staff_id(KIT)),
            Dependency::Instrument(part_id(DRUMS)),
            Dependency::Grid,
            Dependency::Form,
        ])
    );
    assert_eq!(writes, HashSet::from([cell(slot(KIT, 1), 1)]));
}

#[test]
fn a_tone_leaves_its_chord_and_a_lone_note_takes_its_event_along() {
    let committed = commit(&duet(), vec![delete(1), delete(3)]);
    let deleted = |note, event_deleted| CommandResult::NoteDeleted {
        note: note_id(note),
        event_deleted,
    };
    assert_eq!(committed.results, [deleted(1, false), deleted(3, true)]);
    let score = committed.after.score().unwrap();
    assert_eq!(
        score.voice(slot(NECK, 1)).unwrap().events(),
        [stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(2, b3(), 2, 0)]
        )]
    );
    assert_eq!(committed.region, [span(slot(NECK, 1), 1, r(0, 1), r(2, 1))]);

    // Tone by tone, the chord ends with its last one.
    let committed = commit(&duet(), vec![delete(1), delete(2)]);
    assert_eq!(committed.results, [deleted(1, false), deleted(2, true)]);
}

#[test]
fn a_deleted_note_cannot_be_named_even_when_another_takes_its_place() {
    let start = duet();
    let no_note = |note| Rejection::UnknownNote(note_id(note));
    let no_event = |event| Rejection::UnknownEvent(event_id(event));
    // The same open string at the same place, but a new note.
    let again = || insert(at(1, 1, 1), 3);
    let shorten = || resize_event(existing(3), NoteValue::Eighth);
    for (batch, reason) in [
        // The chord is still there. Its first tone is not.
        (vec![delete(1), delete(1)], no_note(1)),
        (vec![delete(3), delete(3)], no_note(3)),
        (vec![delete(3), shorten()], no_event(3)),
        (vec![delete_event(1), delete(2)], no_note(2)),
        (vec![delete_event(1), delete_event(1)], no_event(1)),
        (vec![delete(3), again(), delete(3)], no_note(3)),
        (vec![delete(3), again(), shorten()], no_event(3)),
        (vec![delete_event(3), again(), delete(3)], no_note(3)),
        (vec![delete_event(3), again(), delete_event(3)], no_event(3)),
    ] {
        let last = batch.len() - 1;
        refused(&start, batch, last, reason);
    }
}

#[test]
fn each_command_reports_what_it_did_in_its_place() {
    let start = duet();
    let bar_2 = PerformancePosition::new(r(4, 1));
    let committed = commit(
        &start,
        vec![
            Command::SetTempo {
                at: bar_2,
                mark: TempoMark::quarter(r(90, 1)).unwrap(),
            },
            insert(at(1, 2, 1), 1),
            Command::ChangeForm {
                order: vec![bar(1), bar(2), bar(1)],
            },
            Command::RemoveTempo { at: bar_2 },
            Command::AddChordTone {
                event: EventRef::Inserted(1),
                input: open_string(2),
            },
        ],
    );
    let score = committed.after.score().unwrap();
    let entered = &score.voice(slot(NECK, 1)).unwrap().events()[2];
    let [note, tone] = entered.notes() else {
        panic!("expected a chord of two tones, got {entered:?}");
    };
    assert_eq!(
        committed.results,
        [
            CommandResult::TempoSet { at: bar_2 },
            CommandResult::NoteInserted {
                event: entered.id(),
                note: note.id(),
            },
            CommandResult::FormChanged,
            CommandResult::TempoRemoved { at: bar_2 },
            CommandResult::ChordToneAdded {
                event: entered.id(),
                note: tone.id(),
            },
        ]
    );
    // The new tempo came and went, so only the form has changed.
    assert_eq!(committed.placement, [PlacementChange::Form]);
}

#[test]
fn later_commands_reach_a_new_event_through_the_command_that_inserted_it() {
    let start = duet();
    // Confirming a length changes nothing but has to find the event.
    let found = || resize_event(existing(3), NoteValue::Quarter);
    let new = EventRef::Inserted(1);
    let committed = commit(
        &start,
        vec![
            found(),
            insert(at(1, 2, 1), 1),
            Command::AddChordTone {
                event: new,
                input: open_string(2),
            },
            resize_event(new, NoteValue::Half),
        ],
    );
    let (event, note) = inserted_note(&committed.results[1]);
    let CommandResult::ChordToneAdded {
        event: chord_event,
        note: tone,
    } = committed.results[2]
    else {
        panic!("expected a chord tone, got {:?}", committed.results[2]);
    };
    assert_eq!(chord_event, event);
    let expected = Event::chord(
        event,
        at(1, 2, 1),
        written(NoteValue::Half),
        [
            Note::fretted(note, e4(), fingering(1, 0)),
            Note::fretted(tone, b3(), fingering(2, 0)),
        ],
    );
    let score = committed.after.score().unwrap();
    let upper = score.voice(slot(NECK, 1)).unwrap();
    assert_eq!(upper.events()[2..], [expected.unwrap()]);

    // What the batch enters and deletes again leaves no trace.
    let mut service = open(&start);
    let in_and_out = vec![
        found(),
        insert(at(1, 2, 1), 1),
        Command::DeleteEvent { event: new },
    ];
    let receipt = accept(&mut service, 1, edit(in_and_out));
    assert_eq!(receipt.outcome, Outcome::Unchanged);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);
}

#[test]
fn a_voice_takes_only_so_many_notes_and_rests() {
    // Sixteen rests to a bar, and two empty bars at the end.
    let resting = |count: u128| {
        let rests = (0..count).map(|index| {
            let position = at(index / 16 + 1, i64::try_from(index % 16).unwrap(), 4);
            Event::rest(event_id(index + 1), position, written(NoteValue::Sixteenth)).unwrap()
        });
        let neck = staff(
            NECK,
            vec![voice(1, rests.collect(), vec![])],
            Markings::default(),
        );
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(part_id(GUITAR), guitar, [neck]).unwrap();
        project(
            Timeline::new(plain_bars(4_098)).unwrap(),
            vec![part],
            vec![],
        )
    };
    let note = insert(at(4_097, 0, 1), 1);
    let rest = Command::InsertRest {
        voice: slot(NECK, 1),
        position: at(4_097, 0, 1),
        value: written(NoteValue::Quarter),
    };
    let events = |project: &Project| {
        let voice = project.score().unwrap().voice(slot(NECK, 1)).unwrap();
        voice.events().len()
    };
    let almost = resting(65_535);
    let full = resting(65_536);
    let delete = Command::DeleteEvent {
        event: EventRef::Existing(event_id(1)),
    };
    for command in [note, rest] {
        let committed = commit(&almost, vec![command.clone()]);
        assert_eq!(events(&committed.after), 65_536);
        let reason = Rejection::TooManyEvents(slot(NECK, 1));
        refused(&full, vec![command.clone()], 0, reason);
        // An event that leaves makes room for another one.
        let committed = commit(&full, vec![delete.clone(), command.clone()]);
        assert_eq!(events(&committed.after), 65_536);
        // The last two places take a reviewed event and one by hand, and the
        // last one only the event by hand.
        let manual = insert(at(4_098, 0, 1), 1);
        let both = beside(&resting(65_534), command.clone(), manual.clone());
        assert_eq!(both.as_ref().map(events), Some(65_536));
        assert!(beside(&almost, command, manual).is_none());
    }
}
