//! Acceptance tests for the ties of a whole candidate, from a score without
//! any tie to its first one and back.
//!
//! Most scores hold few ties or none, so validation keeps what it knows about
//! a note only when a tie names it. These tests hold it to the same answers
//! as a check of every note. Expected values are independent literals.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandService, Event, EventId, Fingering,
    Fret, GraceEvent, GraceEventId, GraceKind, InstrumentAssignment, KeySignature, LocalOffset,
    Measure, MeasureId, MeasurePosition, Note, NoteId, NoteRef, NoteValue, OperationId,
    OrdinaryLength, Part, PartId, Playability, Project, ProjectId, Rational, Receipt, Rejection,
    Request, Revision, Score, SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber,
    StructureError, Tie, Timeline, Voice, VoiceNumber, WrittenValue,
};

fn note_id(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}

fn tie(from: u128, to: u128) -> Tie {
    Tie::new(note_id(from), note_id(to))
}

fn beat(beat: i64) -> MeasurePosition {
    MeasurePosition::new(
        MeasureId::new(1).unwrap(),
        LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
    )
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn e4() -> SpelledPitch {
    SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap()
}

/// A quarter note E4 whose event and note share one identity value.
fn quarter_note(id: u128, position: MeasurePosition) -> Event {
    Event::new(
        EventId::new(id).unwrap(),
        position,
        quarter(),
        Note::fretted(
            note_id(id),
            e4(),
            Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
        ),
    )
    .unwrap()
}

/// One guitar part whose only voice holds the events and grace events.
fn guitar(id: u128, events: Vec<Event>, graces: Vec<GraceEvent>) -> Part {
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events)
        .unwrap()
        .with_grace_events(graces)
        .unwrap();
    Part::new(
        PartId::new(id).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [Staff::new(StaffId::new(id).unwrap(), [voice]).unwrap()],
    )
    .unwrap()
}

/// One 4/4 bar with the parts and the ties.
fn song(parts: Vec<Part>, ties: Vec<Tie>) -> Result<Project, StructureError> {
    let bar = Measure::new(
        MeasureId::new(1).unwrap(),
        OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
    );
    Project::new(
        ProjectId::new(1).unwrap(),
        Timeline::new([bar]).unwrap(),
        Some(Score::new(parts)?.with_ties(ties)?),
    )
}

/// Notes 1 and 2 on beats 1 and 2, both on the open first string.
fn two_quarters() -> Vec<Event> {
    vec![quarter_note(1, beat(0)), quarter_note(2, beat(1))]
}

/// A session that submits each action as a fresh operation.
struct Session {
    service: CommandService,
    operation: u128,
}

impl Session {
    fn open(project: Project) -> Self {
        Self {
            service: CommandService::open(project, SessionId::new(1).unwrap()),
            operation: 0,
        }
    }

    fn act(&mut self, action: Action) -> Result<Receipt, CommandError> {
        self.operation += 1;
        self.service.submit(Request {
            project: ProjectId::new(1).unwrap(),
            session: SessionId::new(1).unwrap(),
            expected: self.service.revision(),
            operation: OperationId::new(self.operation).unwrap(),
            action,
        })
    }

    fn edit(&mut self, command: Command) -> Result<Receipt, CommandError> {
        self.act(Action::Edit {
            commands: vec![command],
            playability: Playability::Report,
        })
    }

    /// Moves note 2 from E4 to F4, one fret up.
    fn raise_second_note(&mut self) -> Result<Receipt, CommandError> {
        self.edit(Command::ChangeFret {
            note: note_id(2),
            fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(1)),
            key: KeySignature::new(0).unwrap(),
        })
    }

    fn ties(&self) -> &[Tie] {
        self.service.snapshot().score().unwrap().ties()
    }

    /// The notes that playback would attack.
    fn attacks(&self) -> Option<u64> {
        self.service.snapshot().playback_entries()
    }
}

/// The refusal of a pitch change under the tie from note 1 to note 2.
fn mismatch() -> CommandError {
    CommandError::Invalid(StructureError::TiePitchMismatch {
        from: note_id(1),
        to: note_id(2),
    })
}

#[test]
fn a_first_tie_is_checked_until_it_is_removed_and_again_when_history_brings_it_back() {
    let mut session = Session::open(song(vec![guitar(1, two_quarters(), vec![])], vec![]).unwrap());
    assert_eq!((session.ties(), session.attacks()), (&[][..], Some(2)));

    // From no tie to one. The tied notes must now keep one pitch.
    session
        .edit(Command::AddTie {
            from: NoteRef::Existing(note_id(1)),
            to: NoteRef::Existing(note_id(2)),
        })
        .unwrap();
    assert_eq!(
        (session.ties(), session.attacks()),
        (&[tie(1, 2)][..], Some(1))
    );
    assert_eq!(session.raise_second_note(), Err(mismatch()));
    assert_eq!(session.service.revision(), Revision::new(1));

    // Undo leaves no tie, and Redo brings back the tie and its check.
    session.act(Action::Undo).unwrap();
    assert_eq!((session.ties(), session.attacks()), (&[][..], Some(2)));
    session.act(Action::Redo).unwrap();
    assert_eq!(
        (session.ties(), session.attacks()),
        (&[tie(1, 2)][..], Some(1))
    );
    assert_eq!(session.raise_second_note(), Err(mismatch()));

    // Without the tie the same change is free, and the pitches now differ.
    session
        .edit(Command::RemoveTie {
            from: note_id(1),
            to: note_id(2),
        })
        .unwrap();
    assert_eq!((session.ties(), session.attacks()), (&[][..], Some(2)));
    session.raise_second_note().unwrap();
    let raised = session
        .service
        .snapshot()
        .describe_note(note_id(2))
        .unwrap();
    assert_eq!(raised.midi(), Some(65));
    assert_eq!(
        session.edit(Command::AddTie {
            from: NoteRef::Existing(note_id(1)),
            to: NoteRef::Existing(note_id(2)),
        }),
        Err(CommandError::Rejected {
            command: 0,
            reason: Rejection::InvalidTie(Box::new(StructureError::TiePitchMismatch {
                from: note_id(1),
                to: note_id(2),
            })),
        })
    );

    // Two steps back the tie holds and is checked once more.
    session.act(Action::Undo).unwrap();
    session.act(Action::Undo).unwrap();
    assert_eq!(
        (session.ties(), session.attacks()),
        (&[tie(1, 2)][..], Some(1))
    );
    assert_eq!(session.raise_second_note(), Err(mismatch()));
}

#[test]
fn both_ends_of_a_lone_tie_must_be_ordinary_notes_of_the_score() {
    let ornament = GraceEvent::new(
        GraceEventId::new(9).unwrap(),
        beat(2),
        0,
        GraceKind::Acciaccatura,
        WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
        Note::fretted(
            note_id(9),
            e4(),
            Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
        ),
    )
    .unwrap();
    let with = |ends: Tie| {
        song(
            vec![guitar(1, two_quarters(), vec![ornament.clone()])],
            vec![ends],
        )
        .map(|project| project.score().unwrap().ties().to_vec())
    };

    assert_eq!(with(tie(1, 2)), Ok(vec![tie(1, 2)]));
    // No note has identity 7, and note 9 is an ornament.
    for (ends, unknown) in [
        (tie(7, 2), 7),
        (tie(1, 7), 7),
        (tie(9, 2), 9),
        (tie(2, 9), 9),
        (tie(7, 9), 7),
    ] {
        assert_eq!(
            with(ends),
            Err(StructureError::UnknownTieNote(note_id(unknown)))
        );
    }
}

#[test]
fn a_tie_finds_its_notes_in_any_part_among_notes_that_no_tie_names() {
    let first = guitar(1, two_quarters(), vec![]);
    let second = |last: Event| {
        guitar(
            2,
            vec![quarter_note(11, beat(0)), quarter_note(12, beat(1)), last],
            vec![],
        )
    };

    // Five notes, and each tie saves one attack.
    let project = song(
        vec![first.clone(), second(quarter_note(13, beat(2)))],
        vec![tie(12, 13), tie(1, 2)],
    )
    .unwrap();
    assert_eq!(project.playback_entries(), Some(3));

    // Across parts, and past a gap of one beat.
    let refused = |last: Event, ends: Tie| song(vec![first.clone(), second(last)], vec![ends]);
    assert_eq!(
        refused(quarter_note(13, beat(2)), tie(1, 12)).unwrap_err(),
        StructureError::CrossVoiceTie {
            from: note_id(1),
            to: note_id(12),
        }
    );
    assert_eq!(
        refused(quarter_note(13, beat(3)), tie(12, 13)).unwrap_err(),
        StructureError::InvalidTieAdjacency {
            from: note_id(12),
            to: note_id(13),
        }
    );
}

#[test]
fn a_problem_in_the_music_is_reported_before_a_bad_tie() {
    // Note 2 occurs in both parts, and the tie names a note that is missing.
    let parts = vec![
        guitar(1, two_quarters(), vec![]),
        guitar(
            2,
            vec![
                quarter_note(11, beat(0)),
                Event::new(
                    EventId::new(12).unwrap(),
                    beat(1),
                    quarter(),
                    Note::fretted(
                        note_id(2),
                        e4(),
                        Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
                    ),
                )
                .unwrap(),
            ],
            vec![],
        ),
    ];
    assert_eq!(
        song(parts, vec![tie(1, 7)]).unwrap_err(),
        StructureError::DuplicateNote(note_id(2))
    );
}

/// Two 4/4 bars of one guitar with one tie.
fn two_bars(events: Vec<Event>, ends: Tie) -> Result<Project, StructureError> {
    let four = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
    let bars = [1, 2].map(|id| Measure::new(MeasureId::new(id).unwrap(), four));
    Project::new(
        ProjectId::new(1).unwrap(),
        Timeline::new(bars).unwrap(),
        Some(Score::new([guitar(1, events, vec![])])?.with_ties([ends])?),
    )
}

#[test]
fn a_tie_crosses_a_bar_line_only_from_a_note_that_reaches_it() {
    let at = |bar, beat| {
        let offset = LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap();
        MeasurePosition::new(MeasureId::new(bar).unwrap(), offset)
    };
    // A quarter on beat 4 ends at the bar line. One on beat 3 does not.
    let reaching = vec![quarter_note(1, at(1, 3)), quarter_note(2, at(2, 0))];
    assert!(two_bars(reaching, tie(1, 2)).is_ok());
    let short = vec![quarter_note(1, at(1, 2)), quarter_note(2, at(2, 0))];
    assert_eq!(
        two_bars(short, tie(1, 2)).unwrap_err(),
        StructureError::InvalidTieAdjacency {
            from: note_id(1),
            to: note_id(2),
        }
    );
}

#[test]
fn a_tie_joins_notes_of_one_octave() {
    // E4 on the open first string and E5 on its fret 12.
    let e5 = SpelledPitch::new(Step::E, Alteration::Natural, 5).unwrap();
    let stop = Fingering::new(StringNumber::new(1).unwrap(), Fret::new(12));
    let high = Note::fretted(note_id(2), e5, stop);
    let high = Event::new(EventId::new(2).unwrap(), beat(1), quarter(), high).unwrap();
    let part = guitar(1, vec![quarter_note(1, beat(0)), high], vec![]);
    assert_eq!(
        song(vec![part], vec![tie(1, 2)]).unwrap_err(),
        StructureError::TiePitchMismatch {
            from: note_id(1),
            to: note_id(2),
        }
    );
}

#[test]
fn a_missing_note_tied_to_itself_is_a_self_tie() {
    let part = guitar(1, two_quarters(), vec![]);
    assert_eq!(
        song(vec![part], vec![tie(7, 7)]).unwrap_err(),
        StructureError::SelfTie(note_id(7))
    );
}
