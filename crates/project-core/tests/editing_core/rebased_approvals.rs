//! A reviewed proposal lands on top of work that was published after its base.
//! The two never touch the same music here, so both must survive in full,
//! whichever of them was reviewed.

use super::*;

/// Four bars for piano and clarinet, by the parts that the tests vary.
///
/// The right hand repeats C5 in half notes and adds an E5 across the line
/// from bar 3 to bar 4. The left hand holds C3 and the clarinet C4.
#[derive(Clone)]
struct Duet {
    treble: Vec<Event>,
    graces: Vec<GraceEvent>,
    treble_markings: Markings,
    bass: Vec<Event>,
    bass_markings: Markings,
    reed: Vec<Event>,
    ties: Vec<Tie>,
}

fn c5() -> SpelledPitch {
    pitch(Step::C, 5)
}

fn d5() -> SpelledPitch {
    pitch(Step::D, 5)
}

fn e5() -> SpelledPitch {
    pitch(Step::E, 5)
}

fn b4() -> SpelledPitch {
    pitch(Step::B, 4)
}

impl Duet {
    fn base() -> Self {
        let half = NoteValue::Half;
        Self {
            treble: vec![
                tone(11, at(1, 0, 1), half, c5()),
                tone(12, at(1, 2, 1), half, c5()),
                tone(21, at(2, 0, 1), half, c5()),
                tone(22, at(2, 2, 1), half, c5()),
                tone(31, at(3, 0, 1), half, c5()),
                chord(32, at(3, 2, 1), half, &[(32, c5()), (132, e5())]),
                chord(41, at(4, 0, 1), half, &[(41, c5()), (141, e5())]),
                tone(42, at(4, 2, 1), half, c5()),
            ],
            graces: vec![
                grace(1, at(1, 0, 1), 0, &[(101, b4())]),
                grace(3, at(3, 0, 1), 0, &[(103, b4())]),
            ],
            treble_markings: Markings {
                clefs: vec![ClefChange::new(at(1, 0, 1), Clef::Treble)],
                keys: vec![KeyChange::new(bar(1), key(0))],
                dynamics: vec![
                    DynamicMark::staff(at(1, 0, 1), Dynamic::P),
                    DynamicMark::staff(at(4, 0, 1), Dynamic::F),
                ],
            },
            bass: (1..=4)
                .map(|measure| {
                    let c3 = pitch(Step::C, 3);
                    tone(50 + measure, at(measure, 0, 1), NoteValue::Whole, c3)
                })
                .collect(),
            bass_markings: Markings {
                clefs: vec![ClefChange::new(at(1, 0, 1), Clef::Bass)],
                keys: vec![],
                dynamics: vec![DynamicMark::staff(at(1, 0, 1), Dynamic::P)],
            },
            reed: vec![tone(61, at(1, 0, 1), NoteValue::Whole, pitch(Step::C, 4))],
            // Within bar 1, then across each later bar line of the right
            // hand, and across the first bar line of the left hand.
            ties: vec![tie(11, 12), tie(22, 31), tie(32, 41), tie(51, 52)],
        }
    }

    fn project(self) -> Project {
        let piano = Part::new(
            part_id(PIANO),
            InstrumentAssignment::piano(),
            [
                staff(
                    TREBLE,
                    vec![voice(1, self.treble, self.graces)],
                    self.treble_markings,
                ),
                staff(BASS, vec![voice(1, self.bass, vec![])], self.bass_markings),
            ],
        )
        .unwrap();
        let clarinet = Part::new(
            part_id(CLARINET),
            InstrumentAssignment::b_flat_clarinet(),
            [staff(
                REED,
                vec![voice(1, self.reed, vec![])],
                Markings::default(),
            )],
        )
        .unwrap();
        let timeline = Timeline::new(plain_bars(4)).unwrap();
        project(timeline, vec![piano, clarinet], self.ties)
    }
}

/// What an approval published and what the edit before it reported.
struct Rebased {
    after: Project,
    region: Vec<RegionSpan>,
    reviewed: Vec<CommandResult>,
    manual: Vec<CommandResult>,
}

/// Proposes `reviewed`, publishes `manual` on the same base and approves
/// the proposal after it.
///
/// The approval reports what was reviewed. It is one undo step of its own:
/// one Undo gives back exactly the manual edit, and Redo the result.
#[track_caller]
fn approve_after(reviewed: &[Command], manual: &[Command]) -> Rebased {
    let base = Duet::base().project();
    let mut service = open(&base);
    let proposal = proposed(&accept(&mut service, 1, propose(reviewed.to_vec())));
    assert_eq!(service.snapshot(), &base);

    let between = accept(&mut service, 2, edit(manual.to_vec()));
    let edited = service.snapshot().clone();
    assert_eq!(service.changed(proposal), Ok(vec![]));
    let shown = service.proposal(proposal).unwrap();
    let (region, results) = (shown.region().to_vec(), shown.results().to_vec());

    let receipt = approve(&mut service, 3, proposal).unwrap();
    let after = service.snapshot().clone();
    let transaction = receipt.transaction().unwrap();
    assert_eq!(
        receipt.outcome,
        Outcome::Edited {
            transaction,
            region: region.clone(),
            results: results.clone(),
            diagnostics: vec![],
            placement: vec![],
        }
    );
    assert_eq!(service.undo_stack().len(), 2);
    assert_eq!(service.redo_stack().len(), 0);

    accept(&mut service, 4, Action::UndoTransaction(transaction));
    assert_eq!(service.snapshot(), &edited);
    accept(&mut service, 5, Action::Redo);
    assert_eq!(service.snapshot(), &after);
    accept(&mut service, 6, Action::Undo);
    accept(&mut service, 7, Action::Undo);
    assert_eq!(service.snapshot(), &base);

    let Outcome::Edited {
        results: manual, ..
    } = between.outcome
    else {
        panic!("the manual edit must commit");
    };
    Rebased {
        after,
        region,
        reviewed: results,
        manual,
    }
}

fn respell(note: u128, to: SpelledPitch) -> Command {
    Command::ChangeWrittenPitch {
        note: note_id(note),
        written: to,
        string: None,
    }
}

/// The right hand with its third half note raised to D5.
fn treble_with_d5_in_bar_2() -> Vec<Event> {
    let mut treble = Duet::base().treble;
    treble[2] = tone(21, at(2, 0, 1), NoteValue::Half, d5());
    treble
}

#[test]
fn reviewed_markings_land_over_notes_of_their_staff_and_markings_of_another() {
    let reviewed = [
        Command::SetClef {
            staff: staff_id(TREBLE),
            position: at(3, 2, 1),
            clef: Clef::Bass,
        },
        Command::SetWrittenKey {
            staff: staff_id(TREBLE),
            measure: bar(2),
            key: key(2),
        },
        Command::SetDynamic {
            staff: staff_id(TREBLE),
            position: at(2, 1, 1),
            voice: Some(voice_number(1)),
            dynamic: Dynamic::Ff,
        },
        Command::RemoveDynamic {
            staff: staff_id(TREBLE),
            position: at(4, 0, 1),
            voice: None,
        },
    ];
    let manual = [
        respell(21, d5()),
        Command::SetDynamic {
            staff: staff_id(BASS),
            position: at(3, 0, 1),
            voice: None,
            dynamic: Dynamic::Mp,
        },
    ];
    let rebased = approve_after(&reviewed, &manual);

    let base = Duet::base();
    let expected = Duet {
        treble: treble_with_d5_in_bar_2(),
        treble_markings: Markings {
            clefs: vec![
                ClefChange::new(at(1, 0, 1), Clef::Treble),
                ClefChange::new(at(3, 2, 1), Clef::Bass),
            ],
            keys: vec![
                KeyChange::new(bar(1), key(0)),
                KeyChange::new(bar(2), key(2)),
            ],
            dynamics: vec![
                DynamicMark::staff(at(1, 0, 1), Dynamic::P),
                DynamicMark::voice(at(2, 1, 1), voice_number(1), Dynamic::Ff),
            ],
        },
        bass_markings: Markings {
            dynamics: vec![
                DynamicMark::staff(at(1, 0, 1), Dynamic::P),
                DynamicMark::staff(at(3, 0, 1), Dynamic::Mp),
            ],
            ..base.bass_markings.clone()
        },
        ..base
    };
    assert_eq!(rebased.after, expected.project());
    // Markings change no event, so they list no span.
    assert_eq!(rebased.region, []);
    assert_eq!(
        rebased.reviewed,
        [
            CommandResult::ClefSet {
                staff: staff_id(TREBLE),
                position: at(3, 2, 1),
            },
            CommandResult::WrittenKeySet {
                staff: staff_id(TREBLE),
                measure: bar(2),
            },
            CommandResult::DynamicSet {
                staff: staff_id(TREBLE),
                position: at(2, 1, 1),
                voice: Some(voice_number(1)),
            },
            CommandResult::DynamicRemoved {
                staff: staff_id(TREBLE),
                position: at(4, 0, 1),
                voice: None,
            },
        ]
    );
}

#[test]
fn markings_written_by_hand_on_another_staff_stay_under_a_reviewed_note() {
    let reviewed = [respell(21, d5())];
    let manual = [
        Command::SetClef {
            staff: staff_id(BASS),
            position: at(3, 2, 1),
            clef: Clef::Tenor,
        },
        Command::SetWrittenKey {
            staff: staff_id(BASS),
            measure: bar(2),
            key: key(-3),
        },
        Command::RemoveDynamic {
            staff: staff_id(BASS),
            position: at(1, 0, 1),
            voice: None,
        },
    ];
    let rebased = approve_after(&reviewed, &manual);

    let expected = Duet {
        treble: treble_with_d5_in_bar_2(),
        bass_markings: Markings {
            clefs: vec![
                ClefChange::new(at(1, 0, 1), Clef::Bass),
                ClefChange::new(at(3, 2, 1), Clef::Tenor),
            ],
            keys: vec![KeyChange::new(bar(2), key(-3))],
            dynamics: vec![],
        },
        ..Duet::base()
    };
    assert_eq!(rebased.after, expected.project());
    assert_eq!(rebased.region, [span(slot(TREBLE, 1), 2, r(0, 1), r(2, 1))]);
}

#[test]
fn grace_notes_of_both_authors_stay_in_their_own_bars() {
    // One author adds a second ornament to the downbeat of bar 1. The
    // other replaces the ornament of bar 3 with one on its third beat.
    let first_bar = [Command::InsertGraceNote {
        voice: slot(TREBLE, 1),
        position: at(1, 0, 1),
        sequence: 1,
        kind: GraceKind::Appoggiatura,
        value: written(NoteValue::Sixteenth),
        input: NoteInput::Pitched { written: d5() },
    }];
    let third_bar = [
        Command::DeleteGraceEvent { grace: grace_id(3) },
        Command::InsertGraceNote {
            voice: slot(TREBLE, 1),
            position: at(3, 2, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: written(NoteValue::Eighth),
            input: NoteInput::Pitched { written: e5() },
        },
    ];
    let expected = |first: &[CommandResult], third: &[CommandResult]| {
        let (first_grace, first_note) = inserted_grace(&first[0]);
        let (third_grace, third_note) = inserted_grace(&third[1]);
        let added = |id, position, sequence, kind, value, note| {
            GraceEvent::new(id, position, sequence, kind, written(value), note).unwrap()
        };
        Duet {
            graces: vec![
                grace(1, at(1, 0, 1), 0, &[(101, b4())]),
                added(
                    first_grace,
                    at(1, 0, 1),
                    1,
                    GraceKind::Appoggiatura,
                    NoteValue::Sixteenth,
                    Note::pitched(first_note, d5()),
                ),
                added(
                    third_grace,
                    at(3, 2, 1),
                    0,
                    GraceKind::Acciaccatura,
                    NoteValue::Eighth,
                    Note::pitched(third_note, e5()),
                ),
            ],
            ..Duet::base()
        }
        .project()
    };

    let rebased = approve_after(&first_bar, &third_bar);
    assert_eq!(rebased.after, expected(&rebased.reviewed, &rebased.manual));
    // A grace note takes no time, so its span has no length.
    assert_eq!(rebased.region, [span(slot(TREBLE, 1), 1, r(0, 1), r(0, 1))]);

    let swapped = approve_after(&third_bar, &first_bar);
    assert_eq!(swapped.after, expected(&swapped.manual, &swapped.reviewed));
    // From the deleted ornament on beat one to the new one on beat three.
    assert_eq!(swapped.region, [span(slot(TREBLE, 1), 3, r(0, 1), r(2, 1))]);
}

/// Moves the tie of bar 1 from inside the bar to its bar line.
fn retie_first_bars() -> [Command; 2] {
    [
        Command::RemoveTie {
            from: note_id(11),
            to: note_id(12),
        },
        Command::AddTie {
            from: NoteRef::Existing(note_id(12)),
            to: NoteRef::Existing(note_id(21)),
        },
    ]
}

#[test]
fn a_tie_added_by_one_author_joins_the_ties_of_the_other() {
    // The E5 of the chord joins the C5 that is already tied across the
    // same bar line.
    let tie_e5 = [Command::AddTie {
        from: NoteRef::Existing(note_id(132)),
        to: NoteRef::Existing(note_id(141)),
    }];
    let expected = Duet {
        ties: vec![
            tie(12, 21),
            tie(22, 31),
            tie(32, 41),
            tie(132, 141),
            tie(51, 52),
        ],
        ..Duet::base()
    }
    .project();

    let rebased = approve_after(&tie_e5, &retie_first_bars());
    assert_same_music(&rebased.after, &expected);
    // A tie changes how notes sound together, not the notes themselves.
    assert_eq!(rebased.region, []);
    assert_eq!(
        rebased.reviewed,
        [CommandResult::TieAdded {
            from: note_id(132),
            to: note_id(141),
        }]
    );

    let swapped = approve_after(&retie_first_bars(), &tie_e5);
    assert_same_music(&swapped.after, &expected);
    assert_eq!(swapped.region, []);
    assert_eq!(
        swapped.reviewed,
        [
            CommandResult::TieRemoved {
                from: note_id(11),
                to: note_id(12),
            },
            CommandResult::TieAdded {
                from: note_id(12),
                to: note_id(21),
            },
        ]
    );
}

#[test]
fn a_tie_removed_by_one_author_does_not_come_back_with_the_other() {
    let untie = [Command::RemoveTie {
        from: note_id(32),
        to: note_id(41),
    }];
    let expected = Duet {
        ties: vec![tie(12, 21), tie(22, 31), tie(51, 52)],
        ..Duet::base()
    }
    .project();

    assert_same_music(&approve_after(&untie, &retie_first_bars()).after, &expected);
    assert_same_music(&approve_after(&retie_first_bars(), &untie).after, &expected);
}

#[test]
fn a_note_deleted_by_one_author_takes_only_its_own_tie_along() {
    // The C5 leaves the chord of bar 4, and with it the tie from bar 3.
    let delete = [Command::DeleteNote { note: note_id(41) }];
    let mut treble = Duet::base().treble;
    treble[6] = chord(41, at(4, 0, 1), NoteValue::Half, &[(141, e5())]);
    let expected = Duet {
        treble,
        ties: vec![tie(12, 21), tie(22, 31), tie(51, 52)],
        ..Duet::base()
    }
    .project();

    let rebased = approve_after(&delete, &retie_first_bars());
    assert_same_music(&rebased.after, &expected);
    assert_eq!(rebased.region, [span(slot(TREBLE, 1), 4, r(0, 1), r(2, 1))]);

    let swapped = approve_after(&retie_first_bars(), &delete);
    assert_same_music(&swapped.after, &expected);
    assert_eq!(swapped.region, []);
}

#[test]
fn a_proposal_with_a_marking_a_grace_note_a_tie_and_a_note_lands_whole() {
    let reviewed = [
        Command::SetClef {
            staff: staff_id(TREBLE),
            position: at(2, 0, 1),
            clef: Clef::Alto,
        },
        Command::InsertGraceNote {
            voice: slot(TREBLE, 1),
            position: at(2, 2, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: written(NoteValue::Eighth),
            input: NoteInput::Pitched { written: b4() },
        },
        Command::AddTie {
            from: NoteRef::Existing(note_id(12)),
            to: NoteRef::Existing(note_id(21)),
        },
        respell(42, d5()),
    ];
    // The other hand and the clarinet move at the same time.
    let manual = [
        respell(53, pitch(Step::D, 3)),
        Command::RemoveDynamic {
            staff: staff_id(BASS),
            position: at(1, 0, 1),
            voice: None,
        },
        Command::InsertNote {
            voice: slot(REED, 1),
            position: at(2, 0, 1),
            value: written(NoteValue::Whole),
            input: NoteInput::Pitched {
                written: pitch(Step::D, 4),
            },
        },
    ];
    let rebased = approve_after(&reviewed, &manual);

    let base = Duet::base();
    let (grace_event, grace_note) = inserted_grace(&rebased.reviewed[1]);
    let (event, note) = inserted_note(&rebased.manual[2]);
    let mut treble = base.treble.clone();
    treble[7] = tone(42, at(4, 2, 1), NoteValue::Half, d5());
    let mut bass = base.bass.clone();
    bass[2] = tone(53, at(3, 0, 1), NoteValue::Whole, pitch(Step::D, 3));
    // The clarinet reads D4 and sounds C4, a whole tone lower.
    let held = Event::new(
        event,
        at(2, 0, 1),
        written(NoteValue::Whole),
        Note::pitched(note, pitch(Step::C, 4)),
    )
    .unwrap();
    let expected = Duet {
        treble,
        graces: vec![
            grace(1, at(1, 0, 1), 0, &[(101, b4())]),
            GraceEvent::new(
                grace_event,
                at(2, 2, 1),
                0,
                GraceKind::Acciaccatura,
                written(NoteValue::Eighth),
                Note::pitched(grace_note, b4()),
            )
            .unwrap(),
            grace(3, at(3, 0, 1), 0, &[(103, b4())]),
        ],
        treble_markings: Markings {
            clefs: vec![
                ClefChange::new(at(1, 0, 1), Clef::Treble),
                ClefChange::new(at(2, 0, 1), Clef::Alto),
            ],
            ..base.treble_markings.clone()
        },
        bass,
        bass_markings: Markings {
            dynamics: vec![],
            ..base.bass_markings.clone()
        },
        reed: vec![base.reed[0].clone(), held],
        ties: vec![
            tie(11, 12),
            tie(12, 21),
            tie(22, 31),
            tie(32, 41),
            tie(51, 52),
        ],
    };
    assert_same_music(&rebased.after, &expected.project());
    assert_eq!(
        rebased.region,
        [
            span(slot(TREBLE, 1), 2, r(2, 1), r(2, 1)),
            span(slot(TREBLE, 1), 4, r(2, 1), r(4, 1)),
        ]
    );
}
