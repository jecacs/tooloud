//! Original fretted tones for snapshot, edit, and fingering regression checks.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService, CopyScope,
    EditError, Event, EventId, EventRef, Fingering, Fret, FrettedArticulation as Mark, FrettedBend,
    FrettedInstrument, FrettedNote, FrettedTransition, FrettedVibrato, GraceEvent, GraceEventId,
    GraceKind, HarmonicError, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId,
    MeasurePosition, MeasureRef, Note, NoteContent, NoteId, NoteRef, NoteValue, OperationId,
    OrdinaryLength, Outcome, Part, PartId, Playability, Project, ProjectId, Rational, Receipt,
    Rejection, Request, RetuneAmbiguity, RetuneChoice, RetunePolicy, Revision, Score, SessionId,
    SpelledPitch, Staff, StaffId, Step, StringNumber, StructureError, Tie, Timeline,
    TransitionKind, Transposition, Tuning, TupletRatio, Voice, VoiceNumber, VoiceSlot,
    WrittenPitchEdit, WrittenValue,
};

const MARKS: [Mark; 6] = [
    Mark::Ghost,
    Mark::NaturalHarmonic,
    Mark::ArtificialHarmonic,
    Mark::TremoloEighth,
    Mark::TremoloSixteenth,
    Mark::TremoloThirtySecond,
];

fn key() -> KeySignature {
    KeySignature::new(0).unwrap()
}

fn pitch(midi: u8) -> SpelledPitch {
    key().spell(midi).unwrap()
}

fn note_id(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}

fn event_id(id: u128) -> EventId {
    EventId::new(id).unwrap()
}

fn bar(id: u128) -> MeasureId {
    MeasureId::new(id).unwrap()
}

fn part_id() -> PartId {
    PartId::new(1).unwrap()
}

fn slot() -> VoiceSlot {
    VoiceSlot::new(StaffId::new(1).unwrap(), VoiceNumber::new(1).unwrap())
}

fn guitar() -> FrettedInstrument {
    FrettedInstrument::standard_guitar(Capo::NONE).unwrap()
}

fn electric(opens: &[u8], neck: u8, capo: u8) -> FrettedInstrument {
    FrettedInstrument::electric_guitar(
        Tuning::new(opens.iter().copied().map(pitch)).unwrap(),
        Fret::new(neck),
        Capo::at_fret(capo),
        Transposition::OCTAVE_DOWN,
    )
    .unwrap()
}

fn fret(string: u8, position: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(position))
}

fn offset(quarter: i64) -> LocalOffset {
    LocalOffset::new(Rational::new(quarter, 1).unwrap()).unwrap()
}

fn value(note: NoteValue) -> WrittenValue {
    WrittenValue::new(note, 0).unwrap()
}

fn quarter() -> WrittenValue {
    value(NoteValue::Quarter)
}

fn content(midi: u8, fingering: Fingering, mark: Option<Mark>) -> FrettedNote {
    FrettedNote::new(pitch(midi), fingering).with_articulation(mark)
}

fn note(id: u128, midi: u8, fingering: Fingering, mark: Option<Mark>) -> Note {
    Note::new(
        note_id(id),
        NoteContent::Fretted(content(midi, fingering, mark)),
    )
}

fn event(
    id: u128,
    beat: i64,
    duration: WrittenValue,
    notes: impl IntoIterator<Item = Note>,
) -> Event {
    Event::chord(
        event_id(id),
        MeasurePosition::new(bar(1), offset(beat)),
        duration,
        notes,
    )
    .unwrap()
}

fn score(instrument: InstrumentAssignment, events: Vec<Event>, graces: Vec<GraceEvent>) -> Score {
    let voice = Voice::new(slot().voice(), events)
        .unwrap()
        .with_grace_events(graces)
        .unwrap();
    let staff = Staff::new(slot().staff(), [voice]).unwrap();
    Score::new([Part::new(part_id(), instrument, [staff]).unwrap()]).unwrap()
}

fn project(score: Score) -> Result<Project, StructureError> {
    let whole = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
    let timeline =
        Timeline::new([Measure::new(bar(1), whole), Measure::new(bar(2), whole)]).unwrap();
    Project::new(ProjectId::new(1).unwrap(), timeline, Some(score))
}

fn song(instrument: FrettedInstrument, events: Vec<Event>) -> Result<Project, StructureError> {
    project(score(
        InstrumentAssignment::Fretted(instrument),
        events,
        vec![],
    ))
}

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

    fn request(&mut self, action: Action) -> Request {
        self.operation += 1;
        Request {
            project: self.service.snapshot().id(),
            session: self.service.session(),
            operation: OperationId::new(self.operation).unwrap(),
            expected: self.service.revision(),
            action,
        }
    }

    fn edit(
        &mut self,
        commands: impl IntoIterator<Item = Command>,
    ) -> Result<Receipt, CommandError> {
        let request = self.request(Action::Edit {
            commands: commands.into_iter().collect(),
            playability: Playability::Report,
        });
        self.service.submit(request)
    }

    fn describe(&self, id: u128) -> librecompose_project_core::NoteDescription {
        self.service.snapshot().describe_note(note_id(id)).unwrap()
    }
}

fn mark(id: u128, articulation: Mark, enabled: bool) -> Command {
    Command::SetArticulation {
        note: note_id(id),
        articulation,
        enabled,
    }
}

fn rejection(command: usize, reason: Rejection) -> CommandError {
    CommandError::Rejected { command, reason }
}

#[test]
fn harmonic_toggle_and_replay_keep_written_identity_and_a_same_key_chord_sibling() {
    let original = event(
        10,
        0,
        quarter(),
        [
            note(10, 71, fret(1, 7), None),
            note(11, 71, fret(2, 12), None),
        ],
    );
    let mut session = Session::open(song(guitar(), vec![original]).unwrap());
    let sibling = session.describe(11);
    let token = session.request(Action::Edit {
        commands: vec![mark(10, Mark::NaturalHarmonic, true)],
        playability: Playability::Require,
    });
    let ordinary = session.describe(10);
    let receipt = session.service.submit(token.clone()).unwrap();
    let harmonic = session.describe(10);
    assert!(
        matches!(receipt.outcome, Outcome::Edited { ref results, .. }
        if results == &[CommandResult::ArticulationChanged { note: note_id(10) }])
    );
    assert_eq!(harmonic.source(), ordinary.source());
    assert_eq!(harmonic.notation(), ordinary.notation());
    assert_eq!(harmonic.tablature(), ordinary.tablature());
    assert_eq!(harmonic.sounding(), Some(pitch(71)));
    assert_eq!(
        harmonic.written(),
        Some(SpelledPitch::new(Step::B, Alteration::Natural, 5).unwrap())
    );
    assert_eq!(harmonic.midi(), Some(71));
    assert_eq!(harmonic.attack().midi(), Some(83));
    assert_eq!(harmonic.harmonic().unwrap().touch(), Fret::new(7));
    assert_eq!(session.describe(11), sibling);
    assert_eq!(session.service.snapshot().playback_entries(), Some(2));
    assert_eq!(
        session
            .edit([mark(10, Mark::Ghost, false)])
            .unwrap()
            .outcome,
        Outcome::Unchanged
    );
    assert_eq!(session.service.submit(token.clone()), Ok(receipt.clone()));
    let undo = session.request(Action::Undo);
    session.service.submit(undo).unwrap();
    assert_eq!(session.describe(10).attack().midi(), Some(71));
    assert_eq!(session.service.submit(token), Ok(receipt));
    assert_eq!(session.describe(10), ordinary);
    let redo = session.request(Action::Redo);
    session.service.submit(redo).unwrap();
    assert_eq!(session.describe(10), harmonic);
    session
        .edit([mark(10, Mark::NaturalHarmonic, false)])
        .unwrap();
    assert_eq!(session.describe(10), ordinary);
}

#[test]
fn physical_harmonic_nodes_and_touch_limits_are_checked_in_reconstruction() {
    use Mark::{ArtificialHarmonic, NaturalHarmonic};
    let guitar24 = electric(&[64, 59, 55, 50, 45, 40], 24, 0);
    for (stop, base, expected) in [
        (5, 69, 88),
        (7, 71, 83),
        (12, 76, 76),
        (19, 83, 83),
        (24, 88, 88),
    ] {
        let project = song(
            guitar24.clone(),
            vec![event(
                10,
                0,
                quarter(),
                [note(10, base, fret(1, stop), Some(NaturalHarmonic))],
            )],
        )
        .unwrap();
        let note = project.describe_note(note_id(10)).unwrap();
        assert_eq!(
            note.harmonic().map(|h| (h.key(), h.touch().get())),
            Some((expected, stop))
        );
    }
    let bass = FrettedInstrument::standard_bass(Capo::NONE).unwrap();
    let bass_note = note(10, 35, fret(4, 7), Some(NaturalHarmonic));
    let project = song(bass, vec![event(10, 0, quarter(), [bass_note])]).unwrap();
    assert_eq!(
        project.describe_note(note_id(10)).unwrap().attack().midi(),
        Some(47)
    );
    let nine = electric(&[64, 59, 55, 50, 45, 40, 35, 30, 25], 24, 2);
    let low = content(30, fret(9, 3), Some(ArtificialHarmonic))
        .with_written_override(SpelledPitch::new(Step::G, Alteration::Flat, 2).unwrap());
    let project = song(
        nine,
        vec![event(
            10,
            0,
            quarter(),
            [Note::new(note_id(10), NoteContent::Fretted(low))],
        )],
    )
    .unwrap();
    let low_harmonic = project.describe_note(note_id(10)).unwrap();
    assert_eq!(
        low_harmonic.written().unwrap().alteration(),
        Alteration::Flat
    );
    assert_eq!(
        low_harmonic.harmonic().map(|h| (h.key(), h.touch().get())),
        Some((42, 15))
    );

    let standard = guitar();
    for (mark, midi, stop) in [
        (NaturalHarmonic, 64, 0),
        (NaturalHarmonic, 70, 6),
        (ArtificialHarmonic, 64, 0),
        (ArtificialHarmonic, 75, 11),
    ] {
        assert_eq!(
            standard.harmonic_projection(mark, midi, fret(1, stop)),
            Err(HarmonicError::InvalidTouch)
        );
    }
    for (instrument, mark, base, stop, error) in [
        (
            standard.clone(),
            NaturalHarmonic,
            70,
            6,
            StructureError::InvalidArticulationTarget(note_id(10)),
        ),
        (
            standard.clone(),
            Mark::Ghost,
            70,
            7,
            StructureError::InvalidArticulationTarget(note_id(10)),
        ),
        (
            FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap(),
            ArtificialHarmonic,
            76,
            10,
            StructureError::InvalidArticulationTarget(note_id(10)),
        ),
        (
            electric(&[104], 24, 0),
            NaturalHarmonic,
            109,
            5,
            StructureError::HarmonicPitchOutOfRange(note_id(10)),
        ),
    ] {
        assert_eq!(
            song(
                instrument,
                vec![event(
                    10,
                    0,
                    quarter(),
                    [note(10, base, fret(1, stop), Some(mark))]
                )]
            )
            .unwrap_err(),
            error
        );
    }
    for (stop, expected, touch) in [(3, 79, 15), (10, 86, 22)] {
        let harmonic = standard
            .harmonic_projection(ArtificialHarmonic, 64 + stop, fret(1, stop))
            .unwrap()
            .unwrap();
        assert_eq!((harmonic.key(), harmonic.touch().get()), (expected, touch));
    }
}

#[test]
fn tremolo_length_is_strict_for_raw_tones_placed_chords_and_duration_edits() {
    for (rate, interval, denominator) in [
        (Mark::TremoloEighth, NoteValue::Eighth, 2),
        (Mark::TremoloSixteenth, NoteValue::Sixteenth, 4),
        (Mark::TremoloThirtySecond, NoteValue::ThirtySecond, 8),
    ] {
        assert_eq!(
            rate.tremolo_interval(),
            Some(Rational::new(1, denominator).unwrap())
        );
        let picking = note(11, 67, fret(1, 3), Some(rate));
        let plain = note(10, 59, fret(2, 0), None);
        assert_eq!(
            song(
                guitar(),
                vec![event(
                    10,
                    0,
                    value(interval),
                    [plain.clone(), picking.clone()]
                )]
            )
            .unwrap_err(),
            StructureError::TremoloPickingTooShort(note_id(11))
        );
        let chord = event(10, 0, quarter(), [plain.clone(), picking.clone()]);
        let mut session = Session::open(song(guitar(), vec![chord]).unwrap());
        let short = Command::ChangeDuration {
            event: EventRef::Existing(event_id(10)),
            value: value(interval),
        };
        assert_eq!(
            session.edit([short]),
            Err(rejection(
                0,
                Rejection::Note(EditError::TremoloPickingTooShort(note_id(11)))
            ))
        );
        let place = Command::PlaceEvent {
            voice: slot(),
            measure: MeasureRef::Existing(bar(2)),
            offset: offset(0),
            value: value(interval),
            notes: vec![plain.content(), picking.content()],
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        };
        let watermark = session.service.snapshot().identity_watermark();
        assert_eq!(
            session.edit([mark(10, Mark::Ghost, true), place]),
            Err(rejection(1, Rejection::PlacedTremoloPickingTooShort))
        );
        assert_eq!(session.service.snapshot().identity_watermark(), watermark);
        assert_eq!(session.service.revision(), Revision::new(0));
        assert_eq!(session.describe(10).articulation(), None);
        assert_eq!(session.describe(11).articulation(), Some(rate));
        assert_eq!(session.service.undo_stack().len(), 0);
    }

    let triplet = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
    let mut session = Session::open(
        song(
            guitar(),
            vec![event(10, 0, triplet, [note(10, 67, fret(1, 3), None)])],
        )
        .unwrap(),
    );
    assert_eq!(
        session.edit([mark(10, Mark::TremoloEighth, true)]),
        Err(rejection(
            0,
            Rejection::Note(EditError::TremoloPickingTooShort(note_id(10)))
        ))
    );
    session
        .edit([mark(10, Mark::TremoloSixteenth, true)])
        .unwrap();
    assert_eq!(
        session.describe(10).length.value(),
        Rational::new(1, 3).unwrap()
    );
}

#[test]
fn competing_marks_shared_vibrato_and_ties_are_refused_in_both_edit_orders() {
    let shared = Command::SetTremoloBarVibrato {
        event: event_id(10),
        vibrato: Some(FrettedVibrato::Slight),
    };
    let tie = Tie::new(note_id(10), note_id(11));
    let add_tie = Command::AddTie {
        from: NoteRef::Existing(tie.from()),
        to: NoteRef::Existing(tie.to()),
    };
    let tied_error = Rejection::InvalidTie(Box::new(StructureError::ArticulationTie(note_id(10))));
    let tone = note(10, 71, fret(1, 7), None);
    let buddy = note(12, 59, fret(2, 0), None);
    let next = event(11, 1, quarter(), [note(11, 71, fret(1, 7), None)]);
    let chord = event(10, 0, quarter(), [tone, buddy]);
    let source = song(guitar(), vec![chord, next.clone()]).unwrap();
    let bend = FrettedBend::new(&[[0, 0], [100, 2]]).unwrap();
    let conflicts = [
        mark(10, Mark::Dead, true),
        Command::SetLetRing {
            note: note_id(10),
            enabled: true,
        },
        Command::SetPalmMute {
            note: note_id(10),
            enabled: true,
        },
        Command::SetVibrato {
            note: note_id(10),
            vibrato: Some(FrettedVibrato::Wide),
        },
        Command::SetBend {
            note: note_id(10),
            bend: Some(bend),
        },
    ];
    for technique in MARKS {
        let set = mark(10, technique, true);
        let mut session = Session::open(source.clone());
        for conflict in &conflicts {
            for commands in [
                [set.clone(), conflict.clone()],
                [conflict.clone(), set.clone()],
            ] {
                assert_eq!(
                    session.edit(commands),
                    Err(rejection(
                        1,
                        Rejection::Note(EditError::ConflictingFrettedMarks(note_id(10)))
                    ))
                );
            }
        }
        for commands in [[shared.clone(), set.clone()], [set.clone(), shared.clone()]] {
            assert_eq!(
                session.edit(commands),
                Err(rejection(1, Rejection::TremoloBarVibratoTarget))
            );
        }
        for commands in [
            [set.clone(), add_tie.clone()],
            [add_tie.clone(), set.clone()],
        ] {
            assert_eq!(
                session.edit(commands),
                Err(rejection(1, tied_error.clone()))
            );
        }
        assert_eq!(session.service.revision(), Revision::new(0));

        let marked = note(10, 71, fret(1, 7), Some(technique));
        let chord = event(10, 0, quarter(), [marked]);
        let assembly = InstrumentAssignment::Fretted(guitar());
        let tied = score(assembly.clone(), vec![chord.clone(), next.clone()], vec![])
            .with_ties([tie])
            .unwrap();
        assert_eq!(
            project(tied).unwrap_err(),
            StructureError::ArticulationTie(note_id(10))
        );
        let bad_bar = chord.with_tremolo_bar_vibrato(Some(FrettedVibrato::Slight));
        assert_eq!(
            song(guitar(), vec![bad_bar]).unwrap_err(),
            StructureError::InvalidTremoloBarVibrato(event_id(10))
        );
        let grace = GraceEvent::new(
            GraceEventId::new(10).unwrap(),
            MeasurePosition::new(bar(1), offset(0)),
            0,
            GraceKind::Acciaccatura,
            quarter(),
            note(10, 71, fret(1, 7), Some(technique)),
        )
        .unwrap();
        assert_eq!(
            project(score(assembly, vec![], vec![grace])).unwrap_err(),
            StructureError::ArticulationOnGrace(note_id(10))
        );
    }
    let mut session = Session::open(source);
    assert_eq!(
        session.edit([add_tie, mark(11, Mark::Ghost, true)]),
        Err(rejection(
            1,
            Rejection::InvalidTie(Box::new(StructureError::ArticulationTie(note_id(11))))
        ))
    );
    session
        .edit([mark(10, Mark::Ghost, true), mark(12, Mark::Dead, true)])
        .unwrap();
    assert_eq!(session.describe(10).articulation(), Some(Mark::Ghost));
    assert_eq!(session.describe(12).articulation(), Some(Mark::Dead));
}

#[test]
fn a_fretted_transition_and_a_new_mark_cannot_share_either_endpoint() {
    let edge = FrettedTransition::new(note_id(10), note_id(11), TransitionKind::ShiftSlide);
    let link = Command::SetTransition {
        from: NoteRef::Existing(edge.from()),
        to: NoteRef::Existing(edge.to()),
        kind: Some(edge.kind()),
    };
    let endpoints = |marked| {
        vec![
            event(
                10,
                0,
                quarter(),
                [note(
                    10,
                    71,
                    fret(1, 7),
                    (marked == Some(10)).then_some(Mark::NaturalHarmonic),
                )],
            ),
            event(
                11,
                1,
                quarter(),
                [note(
                    11,
                    76,
                    fret(1, 12),
                    (marked == Some(11)).then_some(Mark::NaturalHarmonic),
                )],
            ),
        ]
    };
    let mut session = Session::open(song(guitar(), endpoints(None)).unwrap());
    for endpoint in [10, 11] {
        let set = mark(endpoint, Mark::NaturalHarmonic, true);
        for commands in [[set.clone(), link.clone()], [link.clone(), set.clone()]] {
            assert_eq!(
                session.edit(commands),
                Err(rejection(1, Rejection::TransitionTarget))
            );
        }
        let source = score(
            InstrumentAssignment::Fretted(guitar()),
            endpoints(Some(endpoint)),
            vec![],
        )
        .with_transitions([edge])
        .unwrap();
        assert_eq!(
            project(source).unwrap_err(),
            StructureError::InvalidTransition
        );
    }
    session.edit([link]).unwrap();
    assert_eq!(
        session.service.snapshot().score().unwrap().transitions(),
        &[edge]
    );
}

#[test]
fn note_entry_filters_marked_staff_choices_and_preserves_a_same_base_harmonic_key() {
    let setup = electric(&[64, 61, 62, 68, 52], 24, 0);
    let original = event(
        10,
        0,
        quarter(),
        [note(10, 71, fret(1, 7), Some(Mark::NaturalHarmonic))],
    );
    let mut session = Session::open(song(setup, vec![original]).unwrap());
    let snapshot = session.service.snapshot();
    assert_eq!(
        snapshot
            .propose_fret_edit(note_id(10), fret(5, 19), key())
            .unwrap_err(),
        EditError::HarmonicKeyChanged(note_id(10))
    );
    assert_eq!(
        snapshot
            .propose_written_pitch_on(note_id(10), pitch(83), fret(5, 19).string())
            .unwrap_err(),
        EditError::HarmonicKeyChanged(note_id(10))
    );
    assert_eq!(
        snapshot
            .propose_written_pitch(note_id(10), pitch(85))
            .unwrap(),
        WrittenPitchEdit::ChooseString(vec![fret(2, 12), fret(4, 5)])
    );
    assert_eq!(
        snapshot
            .propose_written_pitch_on(note_id(10), pitch(85), fret(3, 11).string())
            .unwrap_err(),
        EditError::InvalidArticulationTarget(note_id(10))
    );
    assert_eq!(
        session.edit([Command::ChangeFret {
            note: note_id(10),
            fingering: fret(5, 19),
            key: key()
        }]),
        Err(rejection(
            0,
            Rejection::Note(EditError::HarmonicKeyChanged(note_id(10)))
        ))
    );
    let staff = |string| Command::ChangeWrittenPitch {
        note: note_id(10),
        written: pitch(85),
        string,
    };
    assert_eq!(
        session.edit([staff(None)]),
        Err(rejection(
            0,
            Rejection::ChooseString(vec![fret(2, 12), fret(4, 5)])
        ))
    );
    session.edit([staff(Some(fret(4, 5).string()))]).unwrap();
    assert_eq!(session.describe(10).midi(), Some(73));
    assert_eq!(session.describe(10).fingering(), Some(fret(4, 5)));
    assert_eq!(session.describe(10).attack().midi(), Some(92));
}

#[test]
fn retune_and_capo_preserve_the_performed_key_or_require_a_compatible_choice() {
    let setup = electric(&[64, 59], 24, 0);
    let tone = |midi, relative| {
        event(
            10,
            0,
            quarter(),
            [note(
                10,
                midi,
                fret(1, relative),
                Some(Mark::NaturalHarmonic),
            )],
        )
    };
    let mut session = Session::open(song(setup.clone(), vec![tone(69, 5)]).unwrap());
    let retune = |instrument, policy| Command::RetunePart {
        part: part_id(),
        instrument,
        policy,
    };
    let preserve = |string: Option<StringNumber>| RetunePolicy::PreservePitches {
        choices: string
            .into_iter()
            .map(|string| RetuneChoice {
                note: note_id(10),
                string,
            })
            .collect(),
    };
    let keep_frets = RetunePolicy::PreserveFrets {
        fallback_key: key(),
    };
    let lower = electric(&[62, 59], 24, 0);
    assert_eq!(
        session.edit([retune(lower.clone(), preserve(None))]),
        Err(rejection(
            0,
            Rejection::Note(EditError::HarmonicKeyChanged(note_id(10)))
        ))
    );
    assert_eq!(session.describe(10).attack().midi(), Some(88));
    session.edit([retune(lower, keep_frets.clone())]).unwrap();
    assert_eq!(
        (
            session.describe(10).midi(),
            session.describe(10).attack().midi()
        ),
        (Some(67), Some(86))
    );
    assert_eq!(session.describe(10).fingering(), Some(fret(1, 5)));

    let mut session = Session::open(song(setup.clone(), vec![tone(76, 12)]).unwrap());
    let alternative = electric(&[63, 57], 24, 0);
    let choice = RetuneAmbiguity {
        note: note_id(10),
        sounding: pitch(76),
        choices: vec![fret(2, 19)],
    };
    assert_eq!(
        session.edit([retune(alternative.clone(), preserve(None))]),
        Err(rejection(0, Rejection::RetuneChoices(vec![choice])))
    );
    assert_eq!(
        session.edit([retune(
            alternative.clone(),
            preserve(Some(fret(1, 13).string()))
        )]),
        Err(rejection(
            0,
            Rejection::Note(EditError::InvalidArticulationTarget(note_id(10)))
        ))
    );
    session
        .edit([retune(alternative, preserve(Some(fret(2, 19).string())))])
        .unwrap();
    let voiced = session.describe(10);
    assert_eq!(voiced.fingering(), Some(fret(2, 19)));
    assert_eq!(
        (voiced.midi(), voiced.attack().midi()),
        (Some(76), Some(76))
    );
    assert_eq!(voiced.harmonic().unwrap().touch().get(), 19);

    let artificial = event(
        10,
        0,
        quarter(),
        [note(10, 74, fret(1, 10), Some(Mark::ArtificialHarmonic))],
    );
    let mut session = Session::open(song(electric(&[64, 59], 22, 0), vec![artificial]).unwrap());
    assert_eq!(
        session.edit([retune(electric(&[64, 59], 22, 2), keep_frets)]),
        Err(rejection(
            0,
            Rejection::Note(EditError::InvalidArticulationTarget(note_id(10)))
        ))
    );
    assert_eq!(session.describe(10).capo(), Some(Capo::NONE));
    assert_eq!(session.describe(10).harmonic().unwrap().touch().get(), 22);
}

#[test]
fn marked_copy_and_placed_paste_preserve_marks_with_distinct_note_identities() {
    let harmonic = note(10, 74, fret(1, 10), Some(Mark::ArtificialHarmonic));
    let ghost = note(11, 62, fret(2, 3), Some(Mark::Ghost));
    let chord = event(10, 0, quarter(), [harmonic.clone(), ghost.clone()]);
    let mut source = Session::open(song(guitar(), vec![chord]).unwrap());
    source
        .edit([Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::AllParts,
        }])
        .unwrap();
    let copied: Vec<_> = source
        .service
        .snapshot()
        .describe_notes()
        .filter(|note| note.position.measure() == bar(2))
        .collect();
    assert_eq!(copied.len(), 2);
    assert_ne!(copied[0].note, note_id(10));
    assert_ne!(copied[1].note, note_id(11));
    assert_eq!(
        (copied[0].articulation(), copied[0].attack().midi()),
        (Some(Mark::ArtificialHarmonic), Some(86))
    );
    assert_eq!(
        (copied[1].articulation(), copied[1].attack().midi()),
        (Some(Mark::Ghost), Some(62))
    );
    let paste = Command::PlaceEvent {
        voice: slot(),
        measure: MeasureRef::Existing(bar(1)),
        offset: offset(0),
        value: quarter(),
        notes: vec![harmonic.content(), ghost.content()],
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    };
    let short = electric(&[64, 59], 21, 0);
    let mut destination = Session::open(song(short, vec![]).unwrap());
    assert_eq!(
        destination.edit([paste]),
        Err(rejection(0, Rejection::PlacedArticulationTarget))
    );
    assert_eq!(destination.service.snapshot().describe_notes().count(), 0);
    assert_eq!(destination.service.revision(), Revision::new(0));
}
