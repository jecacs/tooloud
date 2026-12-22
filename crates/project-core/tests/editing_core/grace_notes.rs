//! Grace notes keep their own place beside the notes that take time.

use super::*;

/// A piano part whose right hand holds C5 in bars 1 and 2 with the given
/// grace notes. Its second voice and the left hand are empty.
fn ornamented(graces: Vec<GraceEvent>) -> Project {
    let c5 = pitch(Step::C, 5);
    let held = vec![
        tone(11, at(1, 0, 1), NoteValue::Whole, c5),
        tone(21, at(2, 0, 1), NoteValue::Whole, c5),
    ];
    let right = vec![voice(1, held, graces), voice(2, vec![], vec![])];
    let left = vec![voice(1, vec![], vec![])];
    let piano = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [
            staff(TREBLE, right, Markings::default()),
            staff(BASS, left, Markings::default()),
        ],
    )
    .unwrap();
    project(Timeline::new(plain_bars(3)).unwrap(), vec![piano], vec![])
}

/// D5 and F5 together on the third beat of bar 1.
fn grace_chord() -> GraceEvent {
    let tones = [(101, pitch(Step::D, 5)), (102, pitch(Step::F, 5))];
    grace(1, at(1, 2, 1), 0, &tones)
}

/// B4 before the downbeat of bar 2.
fn single_grace() -> GraceEvent {
    grace(2, at(2, 0, 1), 0, &[(103, pitch(Step::B, 4))])
}

fn insert(voice: VoiceSlot, position: MeasurePosition, sequence: u16) -> Command {
    Command::InsertGraceNote {
        voice,
        position,
        sequence,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input: NoteInput::Pitched {
            written: pitch(Step::A, 4),
        },
    }
}

fn delete(note: u128) -> Command {
    Command::DeleteNote {
        note: note_id(note),
    }
}

#[test]
fn one_tone_leaves_a_grace_chord_and_the_rest_keeps_its_place() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let committed = commit(&start, vec![delete(101)]);

    let left = grace(1, at(1, 2, 1), 0, &[(102, pitch(Step::F, 5))]);
    assert_eq!(committed.after, ornamented(vec![left, single_grace()]));
    assert_eq!(
        committed.results,
        [CommandResult::NoteDeleted {
            note: note_id(101),
            event_deleted: false,
        }]
    );
    assert_eq!(
        committed.region,
        [span(slot(TREBLE, 1), 1, r(2, 1), r(2, 1))]
    );
}

#[test]
fn the_only_note_of_a_grace_event_takes_the_event_with_it() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let committed = commit(&start, vec![delete(103)]);

    // The held C5 of bar 2 stays: only its ornament is gone.
    assert_eq!(committed.after, ornamented(vec![grace_chord()]));
    assert_eq!(
        committed.results,
        [CommandResult::NoteDeleted {
            note: note_id(103),
            event_deleted: true,
        }]
    );
    assert_eq!(
        committed.region,
        [span(slot(TREBLE, 1), 2, r(0, 1), r(0, 1))]
    );
}

#[test]
fn a_grace_chord_deleted_note_by_note_ends_with_its_last_note() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let committed = commit(&start, vec![delete(102), delete(101)]);

    assert_eq!(committed.after, ornamented(vec![single_grace()]));
    assert_eq!(
        committed.results,
        [
            CommandResult::NoteDeleted {
                note: note_id(102),
                event_deleted: false,
            },
            CommandResult::NoteDeleted {
                note: note_id(101),
                event_deleted: true,
            },
        ]
    );
    assert_eq!(
        committed.region,
        [span(slot(TREBLE, 1), 1, r(2, 1), r(2, 1))]
    );
}

#[test]
fn a_deleted_grace_event_lists_its_notes_and_is_gone_for_later_commands() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let delete_chord = Command::DeleteGraceEvent { grace: grace_id(1) };
    let committed = commit(&start, vec![delete_chord.clone()]);
    assert_eq!(committed.after, ornamented(vec![single_grace()]));
    assert_eq!(
        committed.results,
        [CommandResult::GraceEventDeleted {
            grace: grace_id(1),
            notes: vec![note_id(101), note_id(102)],
        }]
    );

    refused(
        &start,
        vec![delete_chord.clone(), delete(102)],
        1,
        Rejection::UnknownNote(note_id(102)),
    );
    refused(
        &start,
        vec![delete_chord.clone(), delete_chord],
        1,
        Rejection::UnknownGraceEvent(grace_id(1)),
    );
    refused(
        &start,
        vec![delete(101), delete(101)],
        1,
        Rejection::UnknownNote(note_id(101)),
    );
    // The event went with its only note.
    refused(
        &start,
        vec![
            delete(103),
            Command::DeleteGraceEvent { grace: grace_id(2) },
        ],
        1,
        Rejection::UnknownGraceEvent(grace_id(2)),
    );
}

#[test]
fn grace_notes_line_up_by_place_and_then_by_sequence() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    // Entered back to front, around the ornaments already there. The last
    // one sits exactly at the end of bar 2, after everything in it.
    let committed = commit(
        &start,
        vec![
            insert(slot(TREBLE, 1), at(2, 4, 1), 0),
            insert(slot(TREBLE, 1), at(1, 2, 1), 7),
            insert(slot(TREBLE, 1), at(1, 2, 1), 3),
            insert(slot(TREBLE, 1), at(1, 0, 1), 0),
        ],
    );
    let score = committed.after.score().unwrap();
    let places: Vec<(MeasurePosition, u16)> = score
        .voice(slot(TREBLE, 1))
        .unwrap()
        .grace_events()
        .iter()
        .map(|grace| (grace.position(), grace.sequence()))
        .collect();
    assert_eq!(
        places,
        [
            (at(1, 0, 1), 0),
            (at(1, 2, 1), 0),
            (at(1, 2, 1), 3),
            (at(1, 2, 1), 7),
            (at(2, 0, 1), 0),
            (at(2, 4, 1), 0),
        ]
    );
    // One span for each bar, from its first new ornament to its last.
    assert_eq!(
        committed.region,
        [
            span(slot(TREBLE, 1), 2, r(4, 1), r(4, 1)),
            span(slot(TREBLE, 1), 1, r(0, 1), r(2, 1)),
        ]
    );
}

#[test]
fn a_grace_place_holds_one_event_until_that_event_is_deleted() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let here = insert(slot(TREBLE, 1), at(2, 0, 1), 0);
    let taken = Rejection::DuplicateGracePosition {
        voice: slot(TREBLE, 1),
        position: at(2, 0, 1),
        sequence: 0,
    };
    refused(&start, vec![here.clone()], 0, taken);

    let committed = commit(&start, vec![delete(103), here.clone()]);
    let (new_grace, new_note) = inserted_grace(&committed.results[1]);
    let replacement = GraceEvent::new(
        new_grace,
        at(2, 0, 1),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        Note::pitched(new_note, pitch(Step::A, 4)),
    )
    .unwrap();
    assert_eq!(
        committed.after,
        ornamented(vec![grace_chord(), replacement])
    );
    // The event that was here before is gone. Its name does not pass on.
    let old_event = Command::DeleteGraceEvent { grace: grace_id(2) };
    for deletion in [delete(103), old_event.clone()] {
        refused(
            &start,
            vec![deletion, here.clone(), old_event.clone()],
            2,
            Rejection::UnknownGraceEvent(grace_id(2)),
        );
    }

    // Another voice has places of its own.
    let committed = commit(&start, vec![insert(slot(TREBLE, 2), at(2, 0, 1), 0)]);
    let second = committed.after.score().unwrap();
    let graces = |voice| second.voice(slot(TREBLE, voice)).unwrap().grace_events();
    assert_eq!(graces(1), [grace_chord(), single_grace()]);
    assert_eq!(graces(2).len(), 1);
}

#[test]
fn a_grace_note_cannot_hang_past_the_end_of_its_bar() {
    let start = ornamented(vec![]);
    refused(
        &start,
        vec![insert(slot(TREBLE, 1), at(1, 17, 4), 0)],
        0,
        Rejection::GraceOutOfMeasure {
            position: at(1, 17, 4),
            measure_length: quarters(4),
        },
    );
}

#[test]
fn a_grace_note_of_the_same_batch_has_no_identity_to_name_yet() {
    let start = ornamented(vec![]);
    let first = insert(slot(TREBLE, 1), at(1, 0, 1), 0);
    // The same batch on the same project receives the same identities.
    let control = commit(&start, vec![first.clone()]);
    let (grace, note) = inserted_grace(&control.results[0]);

    refused(
        &start,
        vec![first.clone(), Command::DeleteNote { note }],
        1,
        Rejection::UnknownNote(note),
    );
    refused(
        &start,
        vec![first, Command::DeleteGraceEvent { grace }],
        1,
        Rejection::UnknownGraceEvent(grace),
    );
}

#[test]
fn a_grace_edit_depends_on_its_bar_in_every_voice_of_the_part() {
    let start = ornamented(vec![grace_chord(), single_grace()]);
    let edits = [
        insert(slot(TREBLE, 1), at(1, 0, 1), 0),
        delete(101),
        Command::DeleteGraceEvent { grace: grace_id(1) },
    ];
    for grace_edit in edits {
        let (reads, writes) = facts(&start, vec![grace_edit.clone()]);
        assert_eq!(
            reads,
            HashSet::from([
                cell(slot(TREBLE, 1), 1),
                cell(slot(TREBLE, 2), 1),
                cell(slot(BASS, 1), 1),
                Dependency::StaffMarkings(staff_id(TREBLE)),
                Dependency::Instrument(part_id(PIANO)),
                Dependency::Grid,
                Dependency::Form,
            ]),
            "{grace_edit:?}"
        );
        assert_eq!(writes, HashSet::from([cell(slot(TREBLE, 1), 1)]));

        // A left-hand note in the same bar outdates the proposal.
        let mut service = open(&start);
        let proposal = proposed(&accept(&mut service, 1, propose(vec![grace_edit])));
        let left_hand = Command::InsertNote {
            voice: slot(BASS, 1),
            position: at(1, 0, 1),
            value: written(NoteValue::Whole),
            input: NoteInput::Pitched {
                written: pitch(Step::C, 3),
            },
        };
        accept(&mut service, 2, edit(vec![left_hand]));
        assert_eq!(
            approve(&mut service, 3, proposal),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![cell(slot(BASS, 1), 1)],
            })
        );
    }
}

#[test]
fn a_voice_takes_only_so_many_grace_notes() {
    let crowded = |count: u16| {
        let b4 = pitch(Step::B, 4);
        let ornaments = (0..count).map(|sequence| {
            let number = 1_000 + u128::from(sequence);
            grace(number, at(1, 2, 1), sequence, &[(number, b4)])
        });
        ornamented(ornaments.collect())
    };
    let graces = |project: &Project| {
        let voice = project.score().unwrap().voice(slot(TREBLE, 1)).unwrap();
        voice.grace_events().len()
    };
    let last = |sequence| insert(slot(TREBLE, 1), at(1, 2, 1), sequence);
    let almost = crowded(16_383);
    let committed = commit(&almost, vec![last(16_383)]);
    assert_eq!(graces(&committed.after), 16_384);
    // The last two places take a reviewed grace note and one by hand, and the
    // last one only the note by hand.
    let manual = insert(slot(TREBLE, 1), at(2, 2, 1), 0);
    let both = beside(&crowded(16_382), last(16_383), manual.clone());
    assert_eq!(both.as_ref().map(graces), Some(16_384));
    assert!(beside(&almost, last(16_383), manual).is_none());

    let full = crowded(16_384);
    let reason = Rejection::TooManyGraceEvents(slot(TREBLE, 1));
    refused(&full, vec![last(16_384)], 0, reason);
    // A grace note that leaves makes room for another one, and each voice
    // counts its own.
    let committed = commit(&full, vec![delete(1_000), last(16_384)]);
    assert_eq!(graces(&committed.after), 16_384);
    let second = insert(slot(TREBLE, 2), at(1, 2, 1), 0);
    let committed = commit(&full, vec![second]);
    assert_eq!(graces(&committed.after), 16_384);
}
